"""Embedded entry point for the installed ACE Step 1.5 Python runtime."""
import time
STARTED = time.perf_counter()

import gc
import hashlib
import json
import math
import os
import queue
import re
import sys
import threading
import traceback
from pathlib import Path

# The adapter runs from a temporary script; import the selected installation.
sys.path.insert(0, os.getcwd())

import soundfile
import torch
from acestep.constants import TASK_INSTRUCTIONS
from acestep.handler import AceStepHandler
from acestep.inference import GenerationConfig, GenerationParams, generate_music


class Progress:
    def __init__(self, job):
        self.job = job
        self.previous = None
        self.last_message = None
        self.started = time.perf_counter()
        self.lock = threading.RLock()

    def finish(self):
        with self.lock:
            if self.previous is not None:
                with (self.job / "timings.txt").open("a", encoding="utf-8") as f:
                    f.write(f"{self.previous}\t{time.perf_counter() - self.started:.6f}\n")
                self.previous = None

    def set(self, message, timing=None):
        with self.lock:
            if message == self.last_message:
                return
            self.finish()
            self.previous = timing or message
            self.last_message = message
            self.started = time.perf_counter()
            # Append every distinct stage. Ignore incomplete lines until flushed.
            with (self.job / "progress.jsonl").open("a", encoding="utf-8") as stream:
                stream.write(json.dumps(message, ensure_ascii=False) + "\n")

    def model_stage(self, _estimate=None, desc=None, **_kwargs):
        # The upstream diffusion callback can report estimated percentages.
        # Record its phase descriptions only; do not invent measured progress.
        if isinstance(desc, str) and desc.strip():
            self.set(desc.strip())


def memory():
    """Total and available physical RAM (Windows), or conservative fallback."""
    if os.name == "nt":
        import ctypes
        class MemoryStatus(ctypes.Structure):
            _fields_ = [("length", ctypes.c_ulong), ("load", ctypes.c_ulong)] + [
                (name, ctypes.c_ulonglong) for name in (
                    "total_phys", "avail_phys", "total_page", "avail_page",
                    "total_virtual", "avail_virtual", "avail_extended"
                )
            ]
        status = MemoryStatus()
        status.length = ctypes.sizeof(status)
        if ctypes.windll.kernel32.GlobalMemoryStatusEx(ctypes.byref(status)):
            return status.total_phys, status.avail_phys
    return 0, 0


GIB = 1024 ** 3
planner = None
audio_handler = None
audio_device = None
audio_precision = None
audio_profile = None


def release_planner():
    global planner
    if planner is not None:
        current, planner = planner, None
        current.unload()
        del current
        gc.collect()


def release_audio():
    global audio_handler, audio_device, audio_precision, audio_profile
    audio_handler = None
    audio_device = None
    audio_precision = None
    audio_profile = None
    gc.collect()
    if torch.cuda.is_available():
        torch.cuda.empty_cache()


def bounded_text(value, limit):
    text = str(value or "").strip()
    if len(text) <= limit:
        return text
    cut = text[:limit]
    boundary = cut.rfind(" ")
    return cut[:boundary].rstrip() if boundary >= limit // 2 else cut


def explicit_bpm(query):
    match = re.search(r"\b(\d{2,3})\s*bpm\b|\bbpm\s*[:=]?\s*(\d{2,3})\b", query, re.I)
    if match:
        value = int(match.group(1) or match.group(2))
        if not 30 <= value <= 300:
            raise ValueError("Tempo must be between 30 and 300 BPM")
        return value
    return None


def vocal_intent(query):
    lower = query.lower()
    if re.search(r"\b(no|without|remove)\s+(?:all\s+)?(?:vocals?|singing|lyrics)\b|\binstrumental\s+only\b", lower):
        return True
    if re.search(r"\b(?:add|with|include|retain|preserve|keep)\s+(?:(?:male|female|original|the|existing|new)\s+)*(?:vocals?|singing|lyrics)\b|\bvocal(?:ist|s)\b", lower):
        return False
    return True if re.search(r"\binstrumental\b", lower) else None


def explicit_duration(query):
    match = re.search(r"\b(?:duration|length)\s*[:=]?\s*(\d+(?:\.\d+)?)\s*(seconds?|secs?|s|minutes?|mins?|m)\b|\b(\d+(?:\.\d+)?)\s*[- ]?\s*(seconds?|secs?|minutes?|mins?)\s+(?:long\s+)?(?:song|track|piece|instrumental)\b", query, re.I)
    if not match:
        return None
    amount = float(match.group(1) or match.group(3))
    unit = (match.group(2) or match.group(4)).lower()
    seconds = amount * 60 if unit.startswith("m") else amount
    if not 10 <= seconds <= 240:
        raise ValueError("New songs must be between 10 and 240 seconds")
    return round(seconds)


def explicit_key(query):
    match = re.search(r"\b(?:key(?:\s+of)?\s*[:=]?\s*|in\s+)([A-G])([#♯b♭]?)\s*(major|minor)\b", query, re.I)
    if not match:
        return ""
    accidental = match.group(2).replace("♯", "#").replace("♭", "b")
    return f"{match.group(1).upper()}{accidental} {match.group(3).lower().capitalize()}"


def choose_source_vocals(request, query, source):
    # Source captions/lyrics are prior generation settings, never an audio analysis.
    intent = vocal_intent(query)
    known = source.get("instrumental") if source else None
    instrumental = intent if intent is not None else (known if isinstance(known, bool) else False)
    lyrics = (source.get("lyrics") or "") if source and not instrumental else ""
    # Unknown source vocals: don't invent words or force [Instrumental].
    request.update(instrumental=instrumental, lyrics="[Instrumental]" if instrumental else bounded_text(lyrics, 4096))
    request["vocal_language"] = (source.get("language") or "unknown") if source and not instrumental else "unknown"


def ensure_planner(progress):
    from acestep.llm_inference import LLMHandler

    checkpoints = Path.cwd() / "checkpoints"
    model = "acestep-5Hz-lm-0.6B"
    if not (checkpoints / model / "config.json").is_file():
        return False
    global planner
    if audio_handler is not None and memory()[1] < 6 * GIB:
        progress.set("Releasing audio model to make room for planning")
        release_audio()
    if planner is None:
        progress.set("Loading local song planning model on CPU")
        candidate = LLMHandler()
        status, ready = candidate.initialize(
            checkpoint_dir=str(checkpoints), lm_model_path=model,
            backend="pt", device="cpu", dtype=torch.float32,
        )
        if not ready:
            raise RuntimeError(status)
        planner = candidate
    else:
        progress.set("Reusing local song planning model")
    return True


def target_style(query):
    """Turn a conversational transformation request into a concise target brief."""
    original = " ".join(str(query or "").split()).strip()
    target = re.sub(
        r"^(?:please\s+)?(?:can\s+you|could\s+you|i\s+want(?:\s+you)?(?:\s+to)?|i'd\s+like(?:\s+you)?(?:\s+to)?)\s+",
        "", original, flags=re.I)
    target = re.sub(
        r"^(?:please\s+)?(?:remix|transform|convert|rework|reimagine)\s+"
        r"(?:(?:the|this|my|that|original|entire|whole|full|source|attached)\s+)*"
        r"(?:song|track|recording|audio|composition|piece)\s+(?:into|as|with|by)\s+",
        "", target, flags=re.I)
    target = re.sub(
        r"^(?:please\s+)?(?:make|turn|give)\s+"
        r"(?:(?:it|the\s+song|this\s+song|my\s+song|the\s+track|this\s+track|my\s+track|the\s+music|the\s+mix)\s+)",
        "", target, flags=re.I)
    target = re.sub(r"^an?\s+", "", target, flags=re.I)
    target = re.sub(r"(?<=\.\s)Preserve\s+", "Preserved ", target, flags=re.I)
    target = re.sub(r"\bwhile introducing\b", "with", target, flags=re.I)
    target = target.strip(" ,")
    if target:
        target = target[0].upper() + target[1:]
    else:
        target = original
    if not target or len(target) > 512:
        raise ValueError("The complete remix or repaint direction must fit within 512 characters. Shorten the request without removing musical requirements.")
    return target


REMIX_CONCEPTS = {
    "percussion": ("percussion", "percussionny", "percussiony", "drums", "drum kit", "drumkit"),
    "bass": ("bass", "sub bass", "sub-bass", "808", "low end", "low-end"),
    "guitar": ("guitar", "guitars"),
    "synth": ("synth", "synths", "synthesizer", "synthesizers"),
    "piano": ("piano", "pianos", "keyboard", "keyboards"),
    "strings": ("strings", "string section", "violin", "viola", "cello"),
    "brass": ("brass", "trumpet", "trombone", "horn section"),
    "woodwind": ("woodwind", "flute", "clarinet", "oboe", "saxophone", "sax"),
    "organ": ("organ", "hammond"),
    "choir": ("choir", "choral", "backing vocals"),
    "melody": ("melody", "melodies", "melodic", "lead motif", "main theme"),
    "harmony": ("harmony", "harmonies", "harmonic", "chords", "chord progression"),
    "rhythm": ("rhythm", "rhythmic", "groove", "beat", "syncopation"),
    "grandiosity": ("grandiose", "grandiosity", "epic", "majestic", "monumental", "anthemic", "triumphant"),
    "cinematic": ("cinematic", "soundtrack-like", "film score"),
    "ambient": ("ambient", "atmospheric", "textural"),
    "distortion": ("distortion", "distorted", "saturated", "overdrive", "fuzz"),
    "dynamic range": ("dynamic", "dynamics", "build", "crescendo", "impact"),
    "spatial production": ("spacious", "wide", "stereo", "reverb", "roomy", "expansive"),
    "structure": ("structure", "song form", "section order", "arrangement form"),
    "dark": ("dark", "brooding", "shadowy", "ominous", "moody"),
    "melancholic": ("melancholic", "melancholy", "wistful", "mournful", "somber"),
    "uplifting": ("uplifting", "hopeful", "inspiring", "optimistic", "triumphant"),
    "aggressive": ("aggressive", "fierce", "abrasive", "ferocious", "hard-hitting"),
    "gentle": ("gentle", "delicate", "soft", "subtle", "tender"),
    "dreamy": ("dreamy", "ethereal", "floating", "hazy"),
    "haunting": ("haunting", "eerie", "ghostly", "uncanny"),
    "romantic": ("romantic", "intimate", "tender"),
    "nostalgic": ("nostalgic", "retro", "reminiscent"),
    "playful": ("playful", "quirky", "whimsical"),
    "energetic": ("energetic", "high-energy", "driving", "forceful", "up-tempo"),
    "calm": ("calm", "peaceful", "serene", "relaxing", "tranquil"),
    "warm": ("warm", "warmth", "rounded", "analog warmth"),
    "cold": ("cold", "icy", "clinical"),
    "heavy": ("heavy", "massive", "crushing", "weighty"),
    "minimal": ("minimal", "minimalist", "sparse", "stripped-back"),
    "bright": ("bright", "sparkling", "shimmering", "luminous"),
    "emotional": ("emotional", "expressive", "heartfelt", "passionate"),
}

REMIX_GENRES = {
    "afrobeat": ("afrobeat", "afrobeats"),
    "afro house": ("afro house", "afro-house"),
    "alternative": ("alternative", "alt"),
    "alternative rock": ("alternative rock", "alt rock"),
    "ambient": ("ambient",),
    "baroque": ("baroque",),
    "bluegrass": ("bluegrass",),
    "bossa nova": ("bossa nova", "bossa-nova"),
    "breakbeat": ("breakbeat",),
    "chillout": ("chillout", "chill out"),
    "classical": ("classical",),
    "country": ("country",),
    "dancehall": ("dancehall",),
    "disco": ("disco",),
    "downtempo": ("downtempo", "down tempo"),
    "dream pop": ("dream pop",),
    "drill": ("drill",),
    "drum and bass": ("drum and bass", "drum & bass", "dnb"),
    "dubstep": ("dubstep",),
    "electronic": ("electronic", "electronica", "edm"),
    "flamenco": ("flamenco",),
    "folk": ("folk",),
    "funk": ("funk",),
    "future bass": ("future bass",),
    "garage": ("garage", "uk garage", "ukg"),
    "grunge": ("grunge",),
    "glitch hop": ("glitch hop", "glitch-hop"),
    "gospel": ("gospel",),
    "hardcore": ("hardcore",),
    "hip hop": ("hip hop", "hip-hop", "rap"),
    "industrial": ("industrial",),
    "house": ("house",),
    "indie": ("indie",),
    "jungle": ("jungle",),
    "jazz": ("jazz",),
    "latin": ("latin",),
    "melodic techno": ("melodic techno",),
    "metal": ("metal",),
    "neo soul": ("neo soul", "neosoul"),
    "new wave": ("new wave",),
    "orchestral": ("orchestral", "symphonic"),
    "pop": ("pop",),
    "post punk": ("post punk", "post-punk"),
    "post rock": ("post rock", "post-rock"),
    "progressive house": ("progressive house",),
    "progressive rock": ("progressive rock",),
    "psytrance": ("psytrance", "psy trance"),
    "punk": ("punk",),
    "reggae": ("reggae",),
    "reggaeton": ("reggaeton",),
    "salsa": ("salsa",),
    "shoegaze": ("shoegaze",),
    "ska": ("ska",),
    "swing": ("swing",),
    "tech house": ("tech house",),
    "rock": ("rock",),
    "soul": ("soul", "r&b", "r and b"),
    "synthwave": ("synthwave",),
    "techno": ("techno",),
    "trance": ("trance",),
    "trap": ("trap",),
    "trip hop": ("trip hop", "trip-hop"),
    "vaporwave": ("vaporwave",),
}

def _style_normalize(text):
    return " " + re.sub(r"[^a-z0-9+#]+", " ", str(text or "").casefold()).strip() + " "

def style_mentions(text, aliases):
    normalized = _style_normalize(text)
    return any(" " + _style_normalize(alias).strip() + " " in normalized for alias in aliases)

def style_negates(text, aliases):
    alternatives = "|".join(re.escape(" ".join(alias.casefold().split())) for alias in aliases)
    if not alternatives:
        return False
    prefix = r"(?:no|without|exclude|avoid|omit|remove|free of|lacking)"
    optional = r"(?:(?:any|all|the|added|new|additional)\s+)*"
    return bool(re.search(r"\b" + prefix + r"\s+" + optional + r"(?:" + alternatives + r")\b", text.casefold())
                or re.search(r"\b(?:vocal[- ]free|instrumental[- ]only)\b", text.casefold()))

def preserves_concept(text, aliases):
    """Check that a musical element is described as retained, not merely mentioned."""
    verbs = r"(?:preserv\w*|retain\w*|keep\w*|maintain\w*|leave|leaves|left|remain\w*|stay\w*)"
    concept = "|".join(re.escape(_style_normalize(alias).strip()) for alias in aliases)
    if not concept:
        return False
    forward = r"\b" + verbs + r"(?:\W+\w+){0,5}\W+(?:" + concept + r")\b"
    reverse = r"\b(?:" + concept + r")(?:\W+\w+){0,5}\W+(?:intact|unchanged|recognizable|preserved)\b"
    return bool(re.search(forward, _style_normalize(text)) or re.search(reverse, _style_normalize(text)))


def remix_caption_honors_request(candidate, target, instrumental=False):
    """Accept useful semantic expansion without losing user constraints or changing genre."""
    candidate = str(candidate or "").strip()
    target = str(target or "").strip()
    if not candidate or len(candidate) > 512 or not target:
        return False

    requested_genres = {genre for genre, aliases in REMIX_GENRES.items() if style_mentions(target, aliases)}
    generated_genres = {genre for genre, aliases in REMIX_GENRES.items() if style_mentions(candidate, aliases)}
    if not requested_genres.issubset(generated_genres) or generated_genres - requested_genres:
        return False

    for aliases in REMIX_CONCEPTS.values():
        if style_mentions(target, aliases) and not style_mentions(candidate, aliases):
            return False
        if style_negates(target, aliases) and style_mentions(candidate, aliases) and not style_negates(candidate, aliases):
            return False
        if preserves_concept(target, aliases) and not preserves_concept(candidate, aliases):
            return False

    vocal_terms = ("vocals", "vocal", "vocalist", "vocalists", "singing", "singer", "singers",
                   "lyrics", "voice", "voices", "choir", "choral", "a cappella")
    no_vocals = instrumental or style_negates(target, vocal_terms)
    if no_vocals and style_mentions(candidate, vocal_terms) and not style_negates(candidate, vocal_terms):
        return False
    if style_mentions(target, vocal_terms) and not style_negates(target, vocal_terms):
        if not style_mentions(candidate, vocal_terms) or style_negates(candidate, vocal_terms):
            return False
    if preserves_concept(target, vocal_terms) and not preserves_concept(candidate, vocal_terms):
        return False
    return True

def fallback_remix_caption(target):
    """Build a grounded, mix-aware caption when local AI formatting is unavailable."""
    target = str(target or "").strip()
    suffix = ("Build a cohesive arrangement with distinct, complementary musical parts "
              "and balanced dynamics, keeping the mix clear and controlled.")
    if target and len(target) + 2 + len(suffix) <= 512:
        return target.rstrip(" .") + ". " + suffix
    return target


def plan_song(request, user_query, source, progress):
    from acestep.inference import create_sample, format_sample

    query = (user_query or request["caption"]).strip()
    mode = request["task_type"]
    tempo = explicit_bpm(query)
    key = explicit_key(query)
    duration = explicit_duration(query) if mode == "text2music" else None
    if tempo is not None:
        request["bpm"] = tempo
    if mode != "text2music":
        choose_source_vocals(request, query, source)
        request.update(keyscale=key, timesignature="")
        target = target_style(query)
        request["caption"] = target
    wants_lyrics = mode != "text2music" and not request["instrumental"] and bool(re.search(
        r"\b(?:add|write|new|change|replace)\s+(?:(?:the|some|new)\s+)?lyrics\b", query, re.I))
    try:
        available = ensure_planner(progress)
    except Exception:
        if mode == "text2music" or wants_lyrics:
            raise
        request["caption"] = fallback_remix_caption(target)
        progress.set("Planner initialization failed; using a structured remix fallback")
        return "request_target"
    if not available:
        if mode == "text2music" or wants_lyrics:
            raise RuntimeError("This request requires the local ACE Step 0.6B LM checkpoint. Install it or use Manual settings.")
        request["caption"] = fallback_remix_caption(target)
        progress.set("Planner unavailable; using a structured remix fallback")
        return "request_target"
    try:
        if mode == "text2music":
            progress.set("Planning musical description, lyrics, tempo and duration")
            instrumental = vocal_intent(query) is True
            result = create_sample(planner, request["caption"], instrumental=instrumental)
            if not result.success or not (result.caption or "").strip():
                raise RuntimeError(result.error or result.status_message or "Song planning returned no caption")
            lyrics = result.lyrics or ""
            instrumental = instrumental or result.instrumental or not lyrics.strip() or lyrics.strip().lower() == "[instrumental]"
            request.update(
                caption=bounded_text(result.caption, 512),
                lyrics="[Instrumental]" if instrumental else bounded_text(lyrics, 4096),
                instrumental=bool(instrumental),
                bpm=tempo if tempo is not None else valid_bpm(result.bpm),
                keyscale=key or result.keyscale or "",
                vocal_language=result.language or "unknown",
                timesignature=result.timesignature or "",
            )
            if duration is not None:
                request["duration"] = duration
            elif result.duration is not None and math.isfinite(result.duration):
                request["duration"] = max(10, min(240, round(result.duration)))
            return "planned"
        progress.set("Expanding the requested musical direction")
        # format_sample receives only the request-derived target brief. Source
        # captions and lyrics are deliberately excluded; the waveform remains
        # the actual audio conditioning for ACE Step's cover/repaint task.
        metadata = {"duration": request["duration"]}
        if tempo is not None:
            metadata["bpm"] = tempo
        if key:
            metadata["keyscale"] = key
        planner_lyrics = "[Instrumental]" if request["instrumental"] else ""
        try:
            result = format_sample(planner, target, planner_lyrics, user_metadata=metadata, temperature=0.45)
        except Exception:
            if wants_lyrics:
                raise
            request["caption"] = fallback_remix_caption(target)
            progress.set("Planner formatting failed; using a structured remix fallback")
            return "request_target"
        candidate = str(getattr(result, "caption", "") or "").strip()
        accepted = bool(getattr(result, "success", False)) and remix_caption_honors_request(
            candidate, target, instrumental=request["instrumental"])
        if not accepted:
            progress.set("AI caption failed musical constraint checks; using the grounded remix fallback")
        request["caption"] = candidate if accepted else fallback_remix_caption(target)
        if wants_lyrics:
            lyrics = bounded_text(getattr(result, "lyrics", ""), 4096) if accepted else ""
            if not lyrics or lyrics.lower() == "[instrumental]":
                raise RuntimeError("The planner did not return reliable requested lyrics. Use Manual settings to enter the lyrics explicitly.")
            request["lyrics"] = lyrics
            request["vocal_language"] = result.language or request["vocal_language"]
        return "formatted" if accepted and candidate != target else "request_target"
    finally:
        total, available = memory()
        if total < 24 * GIB or available < 6 * GIB:
            progress.set("Releasing song planning model")
            release_planner()


def valid_bpm(value):
    try:
        bpm = int(value)
    except (TypeError, ValueError, OverflowError):
        return None
    return bpm if 30 <= bpm <= 300 else None


def validate_conditioning(request, extension=False):
    caption = request["caption"].strip()
    lyrics = request["lyrics"].strip()
    if not caption or len(caption) > 512:
        raise ValueError("Music caption must contain 1–512 characters. Use AI formatting or shorten the manual description.")
    if len(lyrics) > 4096:
        raise ValueError("Lyrics exceed the ACE Step 4096 character limit")
    if request["instrumental"]:
        lyrics = "[Instrumental]"
    elif lyrics.lower() == "[instrumental]":
        lyrics = ""
    request.update(caption=caption, lyrics=lyrics)
    if request["bpm"] is not None and valid_bpm(request["bpm"]) is None:
        raise ValueError("Tempo must be between 30 and 300 BPM")
    maximum = 600 if request["task_type"] == "cover" or (extension and request["task_type"] == "repaint") else 240
    if not 10 <= request["duration"] <= maximum:
        raise ValueError(f"Invalid target duration for {request['task_type']}")
    for key in ("keyscale", "timesignature", "vocal_language"):
        value = str(request.get(key) or "").strip()
        request[key] = "" if value.lower() in ("none", "n/a", "auto", "unknown") and key != "vocal_language" else value
    if request["vocal_language"].lower() in ("", "none", "n/a", "auto"):
        request["vocal_language"] = "unknown"


def check_finite(value, stage):
    if torch.is_tensor(value) and value.is_floating_point() and not torch.isfinite(value).all().item():
        raise RuntimeError(f"Non-finite tensor at {stage} (shape={tuple(value.shape)}, dtype={value.dtype}, device={value.device})")
    return value


class SafeLyricProjection(torch.nn.Linear):
    """FP32 projection with FP16 resident weights; leave the residual in FP32."""
    def forward(self, x):
        with torch.autocast(device_type=x.device.type, enabled=False):
            check_finite(x, "lyric tail projection input")
            bias = self.bias.float() if self.bias is not None else None
            return check_finite(torch.nn.functional.linear(x.float(), self.weight.float(), bias),
                                "FP32 lyric tail projection")


def normalize_lyric_output(module, _args, output):
    # The upstream encoder adds the last MLP residual, then RMS-normalizes.
    # Cast only after normalization, never truncate or clamp the large residual.
    check_finite(output, "lyric final normalization")
    return check_finite(output.to(module.weight.dtype), "normalized lyric output cast")


def install_lyric_profile(model, profile):
    """Patch only the recognized ACE Step lyric encoder; never modify checkpoint files."""
    encoder = getattr(getattr(model, "encoder", None), "lyric_encoder", None)
    if not isinstance(encoder, torch.nn.Module) or type(encoder).__name__ != "AceStepLyricEncoder":
        return False
    existing = getattr(encoder, "_musithera_profile", None)
    if existing is not None:
        return existing == profile
    layers = getattr(encoder, "layers", None)
    used = getattr(getattr(encoder, "config", None), "num_hidden_layers", None)
    norm = getattr(encoder, "norm", None)
    if not isinstance(layers, torch.nn.ModuleList) or not isinstance(used, int) or used <= 0 or not len(layers):
        return False
    projection = getattr(getattr(layers[min(used, len(layers)) - 1], "mlp", None), "down_proj", None)
    if not isinstance(norm, torch.nn.Module) or not torch.is_tensor(getattr(norm, "weight", None)):
        return False
    if profile == "lyric-tail":
        # Upstream PR #1352 describes the final down-projection overflow.
        # Do not replace custom/quantized/newer upstream linear subclasses.
        if type(projection) is not torch.nn.Linear:
            return False
        projection.__class__ = SafeLyricProjection
        norm.register_forward_hook(normalize_lyric_output)
    elif profile == "lyric-full":
        # Wider recovery based on upstream PR #1377. Only this encoder is
        # upcast temporarily, and offload cannot undo the precision guard.
        original = encoder.forward
        def forward_fp32(*args, **kwargs):
            dtype = encoder.norm.weight.dtype
            device = encoder.norm.weight.device.type
            def cast(value):
                return value.float() if torch.is_tensor(value) and value.is_floating_point() else value
            try:
                encoder.to(dtype=torch.float32)
                with torch.autocast(device_type=device, enabled=False):
                    output = original(*(cast(x) for x in args), **{k: cast(v) for k, v in kwargs.items()})
                    hidden = check_finite(output.last_hidden_state, "FP32 lyric encoder")
                    output.last_hidden_state = check_finite(hidden.to(dtype), "FP32 lyric encoder output cast")
                return output
            finally:
                encoder.to(dtype=dtype)
        encoder.forward = forward_fp32
    else:
        return False
    encoder._musithera_profile = profile
    return True


def install_finite_boundaries(handler):
    # Only inspect real-valued activations, never masks (which may contain
    # intentional -inf) or the attention/KV cache. Abort at first observed failure.
    def hook(stage):
        def validate(_module, _args, output):
            value = getattr(output, "last_hidden_state", output)
            if isinstance(value, (tuple, list)) and value:
                value = value[0]
            check_finite(value, stage)
        return validate
    model = handler.model
    encoder = getattr(model, "encoder", None)
    for stage, module in (
        ("text encoder", getattr(handler, "text_encoder", None)),
        ("lyric encoder", getattr(encoder, "lyric_encoder", None)),
        ("packed conditioning encoder", encoder),
        ("diffusion decoder step", getattr(model, "decoder", None)),
    ):
        if isinstance(module, torch.nn.Module):
            module.register_forward_hook(hook(stage))


def recovery_profiles(device, precision, capability, total_vram):
    if device != "cuda":
        return [(device, precision, "native")]
    legacy = capability is not None and capability[0] < 8 and precision == "float16"
    if legacy:
        # The first attempt is already guarded. The wider encoder-only
        # recovery is memory-compatible in principle, not guaranteed to fit.
        second = ("cuda", "float32", "native") if total_vram >= 12 * GIB else ("cuda", "float16", "lyric-full")
        return [("cuda", "float16", "lyric-tail"), second, ("cpu", "float32", "native")]
    if precision == "float32":
        return [(device, precision, "native"), ("cpu", "float32", "native")]
    second = [("cuda", "float32", "native")] if total_vram >= 12 * GIB else []
    return [(device, precision, "native"), *second, ("cpu", "float32", "native")]


def profile_key(request, capability, total_vram):
    # Scope learned GPU choices to the runtime, checkpoints and similar work.
    # Store only a hash, not user captions or lyrics. Cache misses are harmless.
    try:
        root = Path(os.environ.get("ACESTEP_CHECKPOINTS_DIR") or Path.cwd() / "checkpoints")
        files = []
        for component in ("acestep-v15-turbo", "Qwen3-Embedding-0.6B", "vae"):
            for file in sorted((root / component).iterdir()):
                if file.is_file() and file.suffix in (".json", ".safetensors", ".pt", ".py", ".bin"):
                    st = file.stat()
                    files.append((component, file.name, st.st_size, st.st_mtime_ns))
        gpu = torch.cuda.get_device_properties(torch.cuda.current_device())
        identity = [4, str(root.resolve()), files, sys.version, str(torch.__version__), str(torch.version.cuda),
                    os.environ.get("ACESTEP_VAE_CHECKPOINT"),
                    gpu.name, capability, total_vram, request["task_type"],
                    math.ceil(request["duration"] / 30), math.ceil(len(request["lyrics"]) / 128),
                    request.get("instrumental"), request.get("inference_steps"), request.get("shift"),
                    bool(request.get("src_audio")), bool(request.get("reference_audio"))]
        return hashlib.sha256(json.dumps(identity, sort_keys=True).encode()).hexdigest()
    except (OSError, AttributeError, TypeError, ValueError, KeyError):
        return None


def read_profiles():
    path = os.environ.get("MUSITHERA_PROFILE_CACHE")
    if path:
        try:
            file = Path(path)
            if file.stat().st_size <= 65536:
                value = json.loads(file.read_text(encoding="utf-8"))
                if isinstance(value, dict):
                    return value
        except (OSError, ValueError):
            pass
    return {}


def write_profile(key, profile):
    path = os.environ.get("MUSITHERA_PROFILE_CACHE")
    if not path or not key:
        return
    data = read_profiles()
    data.pop(key, None)
    if profile and profile[0] == "cuda":
        data[key] = list(profile)
    file = Path(path)
    temp = file.with_suffix(".tmp")
    try:
        temp.write_text(json.dumps(dict(list(data.items())[-64:])), encoding="utf-8")
        os.replace(temp, file)
    except OSError as exc:
        print(f"Could not save GPU profile: {exc}", file=sys.stderr)


def ordered_profiles(profiles, cached):
    # Prefer a successful GPU configuration; never make CPU the learned default.
    for i, profile in enumerate(profiles):
        if profile[0] == "cuda" and list(profile) == cached:
            return profiles[i:]
    return profiles


class PrecisionHandler(AceStepHandler):
    """Use the pinned ACE Step loader hooks to set precision before loading weights.

    The upstream orchestrator selects dtype itself. This local subclass changes
    only the loader entry and VAE dtype resolver, never the installed checkout.
    """
    def __init__(self, precision):
        self.requested_precision = precision
        super().__init__()

    def _load_main_model_from_checkpoint(self, *args, **kwargs):
        if self.requested_precision != "auto":
            self.dtype = getattr(torch, self.requested_precision)
        return super()._load_main_model_from_checkpoint(*args, **kwargs)

    def _get_vae_dtype(self, *args, **kwargs):
        if self.requested_precision == "float32":
            return torch.float32
        if self.requested_precision == "float16":
            device = args[0] if args else kwargs.get("device", self.device)
            return torch.float16 if str(device).startswith("cuda") else torch.float32
        return super()._get_vae_dtype(*args, **kwargs)


def select_precision(mode, cuda_available, capability=None):
    if mode not in ("auto", "float16", "float32", "cpu"):
        raise ValueError("Unknown inference precision")
    if mode == "cpu" or (mode == "auto" and not cuda_available):
        return "cpu", "float32"
    if not cuda_available:
        raise RuntimeError("CUDA is unavailable. Choose Automatic or CPU FP32.")
    if mode == "auto":
        return "cuda", "float16" if capability and capability[0] < 8 else "auto"
    return "cuda", mode


def numerical_failure(message):
    text = str(message).lower()
    return ("nan or inf latent" in text or "non-finite" in text
            or "nonfinite" in text or "nan/inf" in text
            or "non-finite audio" in text or "non-finite latent" in text)


def load_audio_model(device, precision, progress, profile="native"):
    global audio_handler, audio_device, audio_precision, audio_profile
    if audio_handler is not None and (audio_device, audio_precision, audio_profile) != (device, precision, profile):
        progress.set("Releasing previous inference configuration")
        release_audio()
    if audio_handler is not None:
        progress.set("Reusing warm ACE Step audio model")
        return
    if planner is not None and (device == "cpu" or profile != "native" or memory()[1] < 6 * GIB):
        progress.set("Releasing planner before loading audio model")
        release_planner()
    progress.set(f"Loading ACE Step audio model: {device.upper()} {precision.upper()}")
    # Some newer upstream revisions also accept this environment variable.
    # The verified loader hook handles the documented revision which does not.
    previous = os.environ.get("ACESTEP_DTYPE")
    if precision == "auto":
        os.environ.pop("ACESTEP_DTYPE", None)
    else:
        os.environ["ACESTEP_DTYPE"] = precision
    try:
        candidate = PrecisionHandler(precision)
        status, ready = candidate.initialize_service(
            project_root=os.getcwd(),
            config_path="acestep-v15-turbo",
            device=device,
            offload_to_cpu=device == "cuda",
            offload_dit_to_cpu=device == "cuda",
            use_flash_attention=False,
        )
        if not ready:
            raise RuntimeError(status)
        actual = str(candidate.dtype).removeprefix("torch.")
        if precision != "auto" and actual != precision:
            raise RuntimeError(f"Installed ACE Step did not honor {precision}: got {actual}. Choose a supported mode or CPU.")
        if precision == "float32" and candidate._get_vae_dtype(device) != torch.float32:
            raise RuntimeError("Installed ACE Step did not honor FP32 VAE precision")
        # Verify the main weights, not only the dtype attribute.
        weight = next((p for p in candidate.model.parameters() if p.is_floating_point()), None)
        if weight is None or str(weight.dtype).removeprefix("torch.") != actual:
            raise RuntimeError("ACE Step main model weight precision does not match the requested runtime precision")
        applied = profile
        if profile != "native":
            if actual == "float16" and install_lyric_profile(candidate.model, profile):
                progress.set("FP32 lyric projection active" if profile == "lyric-tail" else "Full lyric encoder FP32 active")
            elif profile == "lyric-tail":
                # Newer upstream versions may already contain their own guard.
                # Do not overwrite their custom projections or reject native inference.
                applied = "native"
                progress.set("Local lyric projection guard unavailable; using installed model implementation")
            else:
                raise RuntimeError("Requested lyric precision guard unavailable for this checkpoint layout")
            install_finite_boundaries(candidate)
        candidate.musithera_applied_profile = applied
        audio_handler = candidate
        audio_device, audio_precision, audio_profile = device, precision, profile
        progress.set(f"Initialized {device.upper()} inference with {actual.upper()} weights")
    finally:
        if previous is None:
            os.environ.pop("ACESTEP_DTYPE", None)
        else:
            os.environ["ACESTEP_DTYPE"] = previous


def render_take(job, request, mode, seed, index, takes, progress):
    progress.set(f"Rendering take {index + 1} of {takes}")
    params = GenerationParams(
        **request,
        seed=seed,
        instruction=TASK_INSTRUCTIONS[mode],
        thinking=False,
        use_cot_metas=False,
        use_cot_caption=False,
        use_cot_language=False,
        chunk_mask_mode="explicit" if mode == "repaint" else "auto",
    )
    config = GenerationConfig(batch_size=1, use_random_seed=False, seeds=[seed])
    if audio_device == "cuda":
        try:
            torch.cuda.reset_peak_memory_stats()
        except (RuntimeError, AttributeError):
            pass
    result = generate_music(audio_handler, None, params, config, progress=progress.model_stage)
    if not result.success or not result.audios:
        raise RuntimeError(result.error or result.status_message or "No audio returned")
    costs = (getattr(result, "extra_outputs", None) or {}).get("time_costs", {})
    if isinstance(costs, dict):
        with (job / "timings.txt").open("a", encoding="utf-8") as stream:
            for name in ("dit_encoder_time_cost", "dit_diffusion_time_cost", "dit_vae_decode_time_cost", "dit_offload_time_cost"):
                value = costs.get(name)
                if isinstance(value, (int, float)) and math.isfinite(value) and value >= 0:
                    stream.write(f"ACE Step {name} (take {index + 1})\t{value:.6f}\n")
    if audio_device == "cuda":
        try:
            print(f"CUDA peak allocated {torch.cuda.max_memory_allocated() / GIB:.2f} GiB; reserved {torch.cuda.max_memory_reserved() / GIB:.2f} GiB", flush=True)
        except (RuntimeError, AttributeError):
            pass
    audio = result.audios[0]
    tensor = audio["tensor"].detach().cpu().float()
    rate = int(audio["sample_rate"])
    if tensor.ndim != 2 or tensor.shape[0] not in (1, 2) or tensor.shape[1] == 0 or not 8000 <= rate <= 192000:
        raise RuntimeError("ACE Step returned invalid audio dimensions or sample rate")
    if not torch.isfinite(tensor).all().item():
        raise RuntimeError("ACE Step returned non-finite audio samples")
    if torch.max(torch.abs(tensor)).item() <= 0.0001:
        raise RuntimeError("ACE Step returned silent or near-silent audio")
    progress.set(f"Saving rendered take {index + 1} of {takes}")
    soundfile.write(str(job / f"{index}.wav"), tensor.numpy().T, rate, subtype="PCM_24")
    actual_seed = audio.get("params", {}).get("seed")
    try:
        actual_seed = int(actual_seed)
        if not 0 <= actual_seed <= 2147483647:
            raise ValueError("Seed out of range")
    except (TypeError, ValueError, OverflowError):
        actual_seed = seed
    (job / f"{index}.json").write_text(json.dumps({
        "seed": actual_seed, "device": audio_device,
        "precision": str(audio_handler.dtype).removeprefix("torch."),
        "stability_profile": audio_handler.musithera_applied_profile,
    }), encoding="utf-8")


def run(job, progress):
    progress.set("Preparing generation request")
    request = json.loads((job / "request.json").read_text(encoding="utf-8"))
    setting = request.pop("precision", "cpu" if request.pop("cpu", False) else "auto")
    takes = request.pop("takes")
    seed = request.pop("seed")
    mode = request["task_type"]
    auto_plan = request.pop("auto_plan", False)
    user_query = request.pop("user_query", "")
    source = request.pop("source_metadata", None)
    extension = request.pop("extension", False)
    if extension and auto_plan and source:
        source = {**source, "lyrics": ""}
    origin = plan_song(request, user_query, source, progress) if auto_plan else "manual"
    if extension:
        if mode != "repaint":
            raise ValueError("Extension requires the native repaint task")
        validate_conditioning(request, extension=True)
    else:
        validate_conditioning(request)
    if mode != "text2music":
        request["src_audio"] = str(job / "source.wav")
    elif (job / "reference.wav").is_file():
        request["reference_audio"] = str(job / "reference.wav")
    cuda = torch.cuda.is_available()
    capability = torch.cuda.get_device_capability() if cuda else None
    device, precision = select_precision(setting, cuda, capability)
    total_vram = torch.cuda.get_device_properties(torch.cuda.current_device()).total_memory if device == "cuda" else 0
    if device == "cuda":
        progress.set(f"CUDA compute capability {capability[0]}.{capability[1]}")
    (job / "plan.json").write_text(json.dumps({
        **request, "caption_origin": origin, "device": device
    }, ensure_ascii=False), encoding="utf-8")
    profiles = recovery_profiles(device, precision, capability, total_vram)
    key = profile_key(request, capability, total_vram) if setting == "auto" and device == "cuda" else None
    if setting == "auto":
        ordered = ordered_profiles(profiles, read_profiles().get(key))
        if ordered != profiles:
            progress.set(f"Reusing previously successful GPU profile: {ordered[0][1]} ({ordered[0][2]})")
        profiles = ordered
    else:
        profiles = profiles[:1]
    position = 0
    for i in range(takes):
        retried = False
        while True:
            device, precision, profile = profiles[position]
            failure = None
            try:
                load_audio_model(device, precision, progress, profile)
                render_take(job, request, mode, seed + i, i, takes, progress)
            except Exception as exc:
                message = str(exc)
                out_of_memory = "out of memory" in message.lower()
                unsupported = "lyric precision guard unavailable" in message.lower()
                retryable = numerical_failure(message) or out_of_memory or unsupported
                if setting != "auto" or position + 1 >= len(profiles) or not retryable:
                    if setting == "auto" and key and retryable:
                        write_profile(key, None)
                    raise
                failure = message
            if failure is None:
                if device == "cuda" and key and audio_handler.musithera_applied_profile == profile:
                    write_profile(key, (device, precision, profile))
                if retried:
                    progress.set("Recovered generation successfully")
                break
            print(f"Generation failure in {device}/{precision}/{profile}: {failure}", file=sys.stderr, flush=True)
            if key:
                write_profile(key, None)
            progress.set(f"{profile} failed; releasing model before retry")
            release_audio()
            position += 1
            retried = True
            # A wider FP32 encoder cannot solve CUDA OOM. Skip to CPU.
            if "out of memory" in failure.lower():
                while position + 1 < len(profiles) and profiles[position][0] == "cuda":
                    position += 1
            next_device, next_precision, next_profile = profiles[position]
            progress.set(f"Retrying same take and seed: {next_device.upper()} {next_precision.upper()} ({next_profile})")
    if memory()[1] < 2 * GIB:
        progress.set("Releasing models under memory pressure")
        release_planner()
        release_audio()


def serve(runtime):
    (runtime / "ready").write_text(str(time.perf_counter() - STARTED), encoding="utf-8")
    requests = queue.Queue()

    def reader():
        for line in sys.stdin:
            requests.put(line)
        requests.put(None)

    threading.Thread(target=reader, daemon=True).start()
    while True:
        try:
            line = requests.get(timeout=180)
        except queue.Empty:
            release_planner()
            release_audio()
            continue
        if line is None:
            break
        job = Path(json.loads(line))
        progress = Progress(job)
        try:
            run(job, progress)
            result = {"success": True}
        except Exception as exc:
            traceback.print_exc()
            message = str(exc)
            if "out of memory" in message.lower():
                message += " | Local memory exhausted. Try fewer takes or a shorter source; CPU-only mode is available. No source was truncated."
            result = {"success": False, "error": message[:1600]}
        finally:
            progress.finish()
        temp = job / "result.tmp"
        temp.write_text(json.dumps(result), encoding="utf-8")
        os.replace(temp, job / "result.json")
        # A failure can leave the Python/model state inconsistent; let Rust restart it.
        if not result["success"]:
            break


if __name__ == "__main__":
    if sys.argv[1] == "--worker":
        serve(Path(sys.argv[2]))
    else:
        job = Path(sys.argv[1])
        progress = Progress(job)
        try:
            run(job, progress)
        finally:
            progress.finish()
