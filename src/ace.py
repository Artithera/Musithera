"""Embedded entry point for the installed ACE Step 1.5 Python runtime."""
import time
STARTED = time.perf_counter()

import gc
import hashlib
import inspect
import json
import math
import os
import queue
import re
import sys
import threading
import traceback
from contextlib import nullcontext
from pathlib import Path

# The adapter runs from a temporary script; import the selected installation.
sys.path.insert(0, os.getcwd())

import soundfile
import torch


def configure_cpu_threads():
    requested = os.environ.get("MUSITHERA_CPU_THREADS", "").strip()
    try:
        count = max(1, min(32, int(requested))) if requested else max(1, min(4, (os.cpu_count() or 8) // 2))
    except ValueError:
        count = max(1, min(4, (os.cpu_count() or 8) // 2))
    try:
        torch.set_num_threads(count)
    except RuntimeError:
        pass
    try:
        torch.set_num_interop_threads(1)
    except RuntimeError:
        pass
    print(f"[Musithera runtime] PyTorch CPU threads: {torch.get_num_threads()}", flush=True)


configure_cpu_threads()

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
            # Rust redirects worker stderr to the persistent runtime.log.
            # Keep diagnostics available after the temporary job directory is removed.
            print(f"[Musithera progress] {message}", file=sys.stderr, flush=True)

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
planner_cuda_baseline = None
audio_handler = None
audio_device = None
audio_precision = None
audio_profile = None
audio_model_name = None


def cuda_allocated_bytes():
    if not torch.cuda.is_available():
        return None
    try:
        return int(torch.cuda.memory_allocated())
    except (RuntimeError, AttributeError):
        return None


def cuda_free_bytes():
    if not torch.cuda.is_available():
        return None
    try:
        free_bytes, _ = torch.cuda.mem_get_info()
        return int(free_bytes)
    except (RuntimeError, AttributeError):
        return None


def reclaim_cuda_memory():
    if not torch.cuda.is_available():
        return
    try:
        torch.cuda.synchronize()
    except RuntimeError:
        pass
    gc.collect()
    try:
        torch.cuda.empty_cache()
    except RuntimeError:
        pass
    gc.collect()


def release_planner(progress=None, strict=False):
    global planner, planner_cuda_baseline
    current, planner = planner, None
    baseline, planner_cuda_baseline = planner_cuda_baseline, None
    if current is None:
        reclaim_cuda_memory()
        return True
    before_allocated = cuda_allocated_bytes()
    try:
        current.unload()
    finally:
        for name in ("llm", "llm_tokenizer", "_hf_model_for_scoring",
                     "constrained_processor", "_mlx_model"):
            if hasattr(current, name):
                setattr(current, name, None)
        del current
        reclaim_cuda_memory()
    after_allocated = cuda_allocated_bytes()
    after_free = cuda_free_bytes()
    reclaimed = max(0, before_allocated - after_allocated) if before_allocated is not None and after_allocated is not None else 0
    verified = baseline is None or (
        isinstance(baseline, dict)
        and baseline.get("allocated") is not None
        and baseline.get("free") is not None
        and after_allocated is not None
        and after_free is not None
        and after_allocated <= baseline["allocated"] + 256 * 1024 ** 2
        and after_free >= baseline["free"] - 256 * 1024 ** 2
    )
    if progress is not None:
        progress.set(
            f"Planner unloaded; reclaimed {reclaimed / GIB:.2f} GiB CUDA allocation"
            + (" and verified VRAM release" if verified else "; VRAM release verification failed")
        )
    if strict and not verified:
        raise RuntimeError(
            "Planner unload did not return CUDA memory to its pre-load baseline "
            f"(allocated={after_allocated}, free={after_free}, baseline={baseline})"
        )
    return verified


def release_audio(progress=None, strict=False, baseline_bytes=None, label="ACE Step audio model"):
    global audio_handler, audio_device, audio_precision, audio_profile, audio_model_name
    current, audio_handler = audio_handler, None
    audio_device = None
    audio_precision = None
    audio_profile = None
    audio_model_name = None
    before = cuda_allocated_bytes()
    del current
    reclaim_cuda_memory()
    after = cuda_allocated_bytes()
    after_free = cuda_free_bytes()
    reclaimed = max(0, before - after) if before is not None and after is not None else 0
    if isinstance(baseline_bytes, dict):
        verified = (
            baseline_bytes.get("allocated") is not None
            and baseline_bytes.get("free") is not None
            and after is not None
            and after_free is not None
            and after <= baseline_bytes["allocated"] + 256 * 1024 ** 2
            and after_free >= baseline_bytes["free"] - 256 * 1024 ** 2
        )
    elif baseline_bytes is None or after is None:
        verified = True
    else:
        verified = after <= baseline_bytes + 128 * 1024 ** 2
    if progress is not None:
        progress.set(
            f"{label} unloaded; reclaimed {reclaimed / GIB:.2f} GiB CUDA allocation"
            + (" and verified VRAM release" if verified else "; VRAM release verification failed")
        )
    if strict and not verified:
        raise RuntimeError(
            f"{label} unload did not reclaim CUDA memory to its phase baseline "
            f"(baseline={baseline_bytes}, after={after})"
        )
    return verified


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
    if re.search(r"\b(?:no|without|remove|avoid|exclude|omit)\s+(?:(?:all|any|lead|backing|layered|male|female|new|added|additional)\s+)*(?:vocals?|singing|lyrics|singers?|voices?)\b|\b(?:vocal[- ]free|instrumental\s+only)\b", lower):
        return True
    if re.search(r"\b(?:add|with|include|retain|preserve|keep)\s+(?:(?:male|female|original|the|existing|new|lead|backing|layered|harmony|background)\s+)*(?:vocals?|singing|lyrics|singers?|voices?)\b|\b(?:vocal(?:ist|s)?|singers?|singing|voices?)\b", lower):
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


def local_checkpoint_ready(model_name):
    root = Path(os.environ.get("ACESTEP_CHECKPOINTS_DIR") or Path.cwd() / "checkpoints")
    directory = root / model_name
    weights = (
        (directory / "model.safetensors").is_file()
        or (directory / "model.safetensors.index.json").is_file()
        or any(directory.glob("*.safetensors"))
    )
    return (directory / "config.json").is_file() and weights


def module_tensors_on_device(module, device):
    if not isinstance(module, torch.nn.Module):
        return False
    tensors = list(module.parameters()) + list(module.buffers())
    return bool(tensors) and all(tensor.device.type == torch.device(device).type for tensor in tensors)


def ensure_planner(progress):
    from acestep.llm_inference import LLMHandler

    global planner, planner_cuda_baseline
    checkpoints = Path(os.environ.get("ACESTEP_CHECKPOINTS_DIR") or Path.cwd() / "checkpoints")
    model_name = "acestep-5Hz-lm-0.6B"
    # Planning owns the GPU phase even when its checkpoint is missing: clear the
    # previous phase first, then fail/fallback without leaving stale weights resident.
    release_audio(progress, label="Previous audio model")
    release_planner(progress, strict=True)
    if not local_checkpoint_ready(model_name):
        return False
    device = "cuda" if torch.cuda.is_available() else "cpu"
    baseline = None
    if device == "cuda":
        snapshot = {"allocated": cuda_allocated_bytes(), "free": cuda_free_bytes()}
        if snapshot["allocated"] is not None and snapshot["free"] is not None:
            baseline = snapshot
    progress.set(
        "Loading local 0.6B song planner fully onto CUDA FP32"
        if device == "cuda" else "Loading local 0.6B song planner on CPU FP32"
    )
    candidate = LLMHandler()
    try:
        status, ready = candidate.initialize(
            checkpoint_dir=str(checkpoints), lm_model_path=model_name,
            backend="pt", device=device, offload_to_cpu=False, dtype=torch.float32,
        )
        if not ready:
            raise RuntimeError(status)
        if (
            candidate.llm_backend != "pt"
            or candidate.device != device
            or candidate.offload_to_cpu
            or not module_tensors_on_device(candidate.llm, device)
        ):
            raise RuntimeError(
                f"Planner residency verification failed: expected every PyTorch model tensor on {device}"
            )
        if any(
            tensor.is_floating_point() and tensor.dtype != torch.float32
            for tensor in list(candidate.llm.parameters()) + list(candidate.llm.buffers())
        ):
            raise RuntimeError("Planner did not honor FP32 weights")
        planner = candidate
        planner_cuda_baseline = baseline
        if device == "cuda":
            progress.set("Planner fully resident on CUDA FP32")
    except Exception:
        try:
            candidate.unload()
        finally:
            for name in ("llm", "llm_tokenizer", "_hf_model_for_scoring",
                         "constrained_processor", "_mlx_model"):
                if hasattr(candidate, name):
                    setattr(candidate, name, None)
            del candidate
            reclaim_cuda_memory()
        raise
    return True


def prepare_source_audio_codes(source_audio_path, precision_setting, progress):
    """Encode a centered 30-second source excerpt into ACE Step semantic audio codes."""
    source_path = Path(source_audio_path)
    if not source_path.is_file():
        raise FileNotFoundError("The source recording is unavailable for musical analysis.")
    info = soundfile.info(str(source_path))
    if info.frames <= 0 or info.samplerate <= 0:
        raise ValueError("The source recording contains no analyzable audio.")

    excerpt_frames = min(info.frames, max(1, int(info.samplerate * 30)))
    start_frame = max(0, (info.frames - excerpt_frames) // 2)
    excerpt, sample_rate = soundfile.read(
        str(source_path), start=start_frame, frames=excerpt_frames,
        dtype="float32", always_2d=True,
    )
    if excerpt.size == 0:
        raise ValueError("The source recording's analysis excerpt is empty.")

    excerpt_path = source_path.with_name(f"{source_path.stem}-style-analysis.wav")
    baseline = None
    try:
        soundfile.write(str(excerpt_path), excerpt, sample_rate, subtype="PCM_24")
        release_planner(progress, strict=True)
        release_audio(progress)
        cuda = torch.cuda.is_available()
        capability = torch.cuda.get_device_capability() if cuda else None
        device, precision = select_precision(precision_setting, cuda, capability)
        if device == "cuda":
            snapshot = {"allocated": cuda_allocated_bytes(), "free": cuda_free_bytes()}
            if snapshot["allocated"] is not None and snapshot["free"] is not None:
                baseline = snapshot

        progress.set("Loading ACE Step audio model for source music analysis")
        load_audio_model(device, precision, progress, "native", "acestep-v15-turbo")
        converter = getattr(audio_handler, "convert_src_audio_to_codes", None)
        if not callable(converter):
            raise RuntimeError(
                "This ACE Step installation does not expose source audio semantic-code encoding."
            )

        progress.set("Encoding a representative source excerpt for musical analysis")
        started = time.perf_counter()
        codes = converter(str(excerpt_path))
        _append_timing(source_path.parent, "Source audio semantic encoding", time.perf_counter() - started)
        if not isinstance(codes, str) or not re.search(r"<\|audio_code_\d+\|>", codes):
            detail = str(codes or "No semantic audio codes returned").strip()
            raise RuntimeError(f"ACE Step could not encode the source audio: {detail[:240]}")
        return codes
    finally:
        try:
            release_audio(
                progress, strict=baseline is not None, baseline_bytes=baseline,
                label="Source analysis audio model",
            )
        finally:
            try:
                excerpt_path.unlink(missing_ok=True)
            except OSError:
                pass


def understand_source_music(audio_codes, progress, job_dir=None):
    """Describe source audio with ACE Step's local 0.6B music-understanding path."""
    if planner is None:
        raise RuntimeError("The local music planner is not loaded.")
    progress.set("Analyzing source musical identity with the local 0.6B model")
    started = time.perf_counter()
    try:
        from acestep.inference import understand_music
        result = understand_music(planner, audio_codes, temperature=0.35)
        if not getattr(result, "success", False):
            raise RuntimeError(
                getattr(result, "error", None)
                or getattr(result, "status_message", None)
                or "ACE Step returned no source music analysis"
            )
        caption = getattr(result, "caption", "")
    except ImportError:
        understand = getattr(planner, "understand_audio_from_codes", None)
        if not callable(understand):
            raise RuntimeError("This ACE Step installation does not expose local music understanding.")
        metadata, status = understand(audio_codes, temperature=0.35)
        if not isinstance(metadata, dict):
            raise RuntimeError(str(status or "ACE Step returned invalid source music metadata"))
        caption = metadata.get("caption", "")

    caption = str(caption or "").strip()
    if not caption or caption.casefold() in ("n/a", "unknown", "none"):
        raise RuntimeError("ACE Step did not identify the source recording's musical style.")
    if job_dir is not None:
        _append_timing(Path(job_dir), "Source audio music understanding", time.perf_counter() - started)
    return bounded_text(caption, 384)


def source_audio_analysis_path(job, mode, extension):
    """Return the original, unpadded source WAV used only for style analysis."""
    if mode not in ("cover", "repaint"):
        return None
    filename = "source-original.wav" if extension else "source.wav"
    return Path(job) / filename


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


def remix_caption_honors_request(candidate, target, instrumental=False, source_caption=""):
    """Accept semantic expansion while retaining requested changes and unmodified source genre."""
    candidate = str(candidate or "").strip()
    target = str(target or "").strip()
    source_caption = str(source_caption or "").strip()
    if not candidate or len(candidate) > 512 or not target:
        return False

    requested_genres = {genre for genre, aliases in REMIX_GENRES.items() if style_mentions(target, aliases)}
    source_genres = {genre for genre, aliases in REMIX_GENRES.items() if style_mentions(source_caption, aliases)}
    generated_genres = {genre for genre, aliases in REMIX_GENRES.items() if style_mentions(candidate, aliases)}
    # An explicit target genre replaces the source genre. Otherwise, the
    # analyzed source genre is the default identity and must survive formatting.
    expected_genres = requested_genres or source_genres
    if not expected_genres.issubset(generated_genres) or generated_genres - expected_genres:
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

def source_style_prompt(target, source_caption):
    """Combine analyzed source identity with the requested transformation, giving the user priority."""
    target = str(target or "").strip()
    source_caption = str(source_caption or "").strip()
    if not source_caption or source_caption.casefold() in ("n/a", "unknown", "none"):
        return target
    return (
        "Source audio analysis: " + bounded_text(source_caption, 384) + ". "
        "Preserve the source genre, characteristic instrumentation, groove, vocal character, "
        "mood and production identity wherever compatible. The user's requested changes take "
        "precedence over the source. Requested transformation: " + target
    )


def fallback_remix_caption(target, source_caption=""):
    """Build a grounded caption without truncating the user's complete transformation request."""
    target = str(target or "").strip()
    source_caption = str(source_caption or "").strip()
    suffix = ("Build a cohesive arrangement with distinct, complementary musical parts "
              "and balanced dynamics, keeping the mix clear and controlled.")
    target_genres = {genre for genre, aliases in REMIX_GENRES.items() if style_mentions(target, aliases)}
    source_genres = {genre for genre, aliases in REMIX_GENRES.items() if style_mentions(source_caption, aliases)}
    if source_caption and (not target_genres or source_genres.issubset(target_genres)):
        prefix = "Source style: " + bounded_text(source_caption, 180) + ". "
        if len(prefix) + len(target) <= 512:
            target = prefix + target
    if target and len(target) + 2 + len(suffix) <= 512:
        return target.rstrip(" .") + ". " + suffix
    return target


def plan_song(request, user_query, source, progress, source_audio_path=None, precision_setting="auto"):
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
    source_audio_codes = ""
    if mode != "text2music" and source_audio_path is not None:
        try:
            if local_checkpoint_ready("acestep-5Hz-lm-0.6B"):
                source_audio_codes = prepare_source_audio_codes(
                    source_audio_path, precision_setting, progress
                )
        except Exception as exc:
            print(
                f"[Musithera source analysis] Could not encode source audio: {exc}",
                file=sys.stderr, flush=True,
            )
            progress.set("Source audio analysis unavailable; continuing with the requested musical direction")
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
        source_style = ""
        if source_audio_codes:
            try:
                source_style = understand_source_music(
                    source_audio_codes, progress,
                    Path(source_audio_path).parent if source_audio_path is not None else None,
                )
                progress.set("Source musical identity analyzed")
            except Exception as exc:
                print(
                    f"[Musithera source analysis] Could not understand source music: {exc}",
                    file=sys.stderr, flush=True,
                )
                progress.set("Source music understanding unavailable; formatting from the requested direction")
        if mode == "text2music":
            progress.set("Planning musical description, lyrics, tempo and duration")
            vocal_request = vocal_intent(query)
            instrumental = bool(request.get("instrumental")) if vocal_request is None else vocal_request
            result = create_sample(planner, request["caption"], instrumental=instrumental)
            if not result.success or not (result.caption or "").strip():
                raise RuntimeError(result.error or result.status_message or "Song planning returned no caption")
            supplied_lyrics = str(request.get("lyrics") or "").strip()
            lyrics = supplied_lyrics if supplied_lyrics and supplied_lyrics.lower() != "[instrumental]" else (result.lyrics or "")
            if not instrumental and (not lyrics.strip() or lyrics.strip().lower() == "[instrumental]"):
                raise RuntimeError("The local planner returned no lyrics for a vocal song. Retry the request or provide lyrics manually.")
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
        formatting_prompt = source_style_prompt(target, source_style)
        try:
            result = format_sample(
                planner, formatting_prompt, planner_lyrics,
                user_metadata=metadata, temperature=0.45,
            )
        except Exception:
            if wants_lyrics:
                raise
            request["caption"] = fallback_remix_caption(target, source_style)
            progress.set("Planner formatting failed; using a structured remix fallback")
            return "request_target"
        candidate = str(getattr(result, "caption", "") or "").strip()
        accepted = bool(getattr(result, "success", False)) and remix_caption_honors_request(
            candidate, target, instrumental=request["instrumental"], source_caption=source_style)
        if not accepted:
            progress.set("AI caption failed musical constraint checks; using the grounded remix fallback")
        request["caption"] = candidate if accepted else fallback_remix_caption(target, source_style)
        if wants_lyrics:
            lyrics = bounded_text(getattr(result, "lyrics", ""), 4096) if accepted else ""
            if not lyrics or lyrics.lower() == "[instrumental]":
                raise RuntimeError("The planner did not return reliable requested lyrics. Use Manual settings to enter the lyrics explicitly.")
            request["lyrics"] = lyrics
            request["vocal_language"] = result.language or request["vocal_language"]
        return "formatted" if accepted and candidate != target else "request_target"
    finally:
        progress.set("Unloading song planner before audio model initialization")
        release_planner(progress, strict=True)


STEM_TRACKS = (
    "vocals", "backing_vocals", "drums", "bass", "guitar", "keyboard",
    "percussion", "strings", "synth", "fx", "brass", "woodwinds",
)

STEM_ALIASES = {
    "vocals": ("vocals", "lead vocal", "lead vocals", "singing", "singer", "voice"),
    "backing_vocals": ("backing vocals", "background vocals", "harmony vocals", "choir", "chorus vocals"),
    "drums": ("drums", "drum kit", "drumkit", "kick", "snare", "hi-hats", "hi hats"),
    "bass": ("bass", "sub bass", "sub-bass", "808", "bassline", "low end"),
    "guitar": ("guitar", "guitars", "electric guitar", "acoustic guitar", "lead guitar", "rhythm guitar"),
    "keyboard": ("keyboard", "keyboards", "piano", "pianos", "electric piano", "rhodes", "organ"),
    "percussion": ("percussion", "percussionny", "percussiony", "timpani", "cymbals", "shaker", "tambourine", "conga", "bongo"),
    "strings": ("strings", "string section", "violin", "viola", "cello", "orchestral strings"),
    "synth": ("synth", "synths", "synthesizer", "synthesizers", "synthesised", "synthesized"),
    "fx": ("sound effects", "fx", "risers", "impacts", "transitions", "textures", "sound design"),
    "brass": ("brass", "trumpet", "trombone", "french horn", "horn section"),
    "woodwinds": ("woodwinds", "woodwind", "flute", "clarinet", "oboe", "saxophone", "sax"),
}

STEM_ROLES = {
    "vocals": "Perform the lead vocal line with clear phrasing, expressive dynamics and natural breaths. Follow the supplied lyrics and the source song's phrasing and section changes.",
    "backing_vocals": "Perform supportive backing vocals and harmonies that complement, rather than duplicate, the lead vocal. Follow the source phrasing and section changes.",
    "drums": "Perform a complete, tightly controlled drum kit part. Lock the kick and snare to the source groove, use purposeful hi-hat detail and musical fills, and follow every section change.",
    "bass": "Perform a distinct, melodic bass part locked to the source groove and harmony. Support the kick without masking it, and vary the line meaningfully across sections.",
    "guitar": "Perform a distinct guitar arrangement that supports the song's harmony and melody. Use the requested guitar character, articulate the part clearly, and follow the source's dynamics and section changes.",
    "keyboard": "Perform a harmonically useful keyboard part with clear voicing and voice leading. Support the arrangement without competing with the lead melody.",
    "percussion": "Perform an independent percussion part with complementary rhythmic detail, accents and transitions. Do not simply duplicate the main drum kit.",
    "strings": "Perform an expressive string arrangement with coherent voicing, melodic movement and section-aware dynamics. Build intensity where the source arrangement builds.",
    "synth": "Perform a coherent synthesizer part with a distinct musical role, intentional sound design and evolving movement that follows the source arrangement.",
    "fx": "Perform musical sound-design elements, transitions and impacts that reinforce the existing arrangement without obscuring its rhythm or melody.",
    "brass": "Perform a coherent brass arrangement with musical voicing, accents and phrase-aware dynamics that complement the harmony.",
    "woodwinds": "Perform a coherent woodwind arrangement with expressive phrasing, melodic counterlines and dynamics that complement the source.",
}


def _mentions_any(text, aliases):
    normalized = " " + re.sub(r"[^a-z0-9+#]+", " ", str(text or "").casefold()).strip() + " "
    return any(" " + re.sub(r"[^a-z0-9+#]+", " ", alias.casefold()).strip() + " " in normalized
               for alias in aliases)


def _negates_any(text, aliases):
    normalized = str(text or "").casefold()
    for alias in aliases:
        escaped = re.escape(alias.casefold()).replace(r"\ ", r"[\s-]+")
        if re.search(r"\b(?:no|without|exclude|avoid|omit|remove|free of|lacking)\s+(?:(?:any|the|added|new|additional)\s+)*" + escaped + r"\b", normalized):
            return True
    return False


def plan_stem_tracks(caption, user_query, instrumental, lyrics):
    text = " ".join((str(caption or ""), str(user_query or "")))
    lower = text.casefold()
    selected = {
        name for name, aliases in STEM_ALIASES.items()
        if _mentions_any(text, aliases) and not _negates_any(text, aliases)
    }

    # Genre priors supply a coherent ensemble only when the prompt does
    # not already define the instrumentation. Explicit track mentions and
    # exclusions always win over these defaults.
    genre_defaults = set()
    if any(word in lower for word in ("techno", "house", "trance", "dubstep", "electronic", "edm", "synthwave", "drum and bass")):
        genre_defaults.update(("drums", "bass", "synth", "fx"))
    if any(word in lower for word in ("rock", "metal", "punk", "grunge", "indie rock")):
        genre_defaults.update(("drums", "bass", "guitar"))
    if any(word in lower for word in ("jazz", "funk", "soul", "r&b", "hip hop", "hip-hop", "trap", "drill")):
        genre_defaults.update(("drums", "bass", "keyboard", "guitar"))
    if any(word in lower for word in ("folk", "country", "bluegrass", "acoustic folk", "acoustic rock")):
        genre_defaults.update(("guitar", "bass", "strings", "drums"))
    if any(word in lower for word in ("orchestral", "symphonic", "classical", "cinematic score")):
        genre_defaults.update(("strings", "brass", "woodwinds", "percussion"))
    if any(word in lower for word in ("pop", "dance", "disco")):
        genre_defaults.update(("drums", "bass", "keyboard", "synth"))
    if any(word in lower for word in ("reggae", "dancehall", "afrobeat", "afro house")):
        genre_defaults.update(("drums", "bass", "guitar", "percussion", "keyboard"))
    if any(word in lower for word in ("ambient", "drone", "soundscape")):
        genre_defaults.update(("keyboard", "synth", "strings", "fx"))
        if not any(word in lower for word in ("beat", "drum", "percussion", "rhythm section")):
            genre_defaults.discard("drums")
    if re.search(r"\bsolo\b", lower) and selected:
        genre_defaults.clear()
    if not genre_defaults and not selected:
        genre_defaults.update(("drums", "bass", "guitar", "keyboard", "synth"))
    for track in genre_defaults:
        if not _negates_any(text, STEM_ALIASES[track]):
            selected.add(track)
    if instrumental or not str(lyrics or "").strip() or str(lyrics).strip().lower() == "[instrumental]":
        selected.discard("vocals")
        selected.discard("backing_vocals")
    else:
        if not _negates_any(text, STEM_ALIASES["vocals"]):
            selected.add("vocals")
        if (_mentions_any(text, STEM_ALIASES["backing_vocals"])
                or any(word in lower for word in ("gospel", "choir", "harmonized vocals", "layered vocals"))):
            if not _negates_any(text, STEM_ALIASES["backing_vocals"]):
                selected.add("backing_vocals")


    if "orchestral" in lower or "symphonic" in lower:
        for track in ("strings", "brass"):
            if not _negates_any(text, STEM_ALIASES[track]):
                selected.add(track)
    if not selected:
        selected.update(("keyboard", "strings"))
    return [name for name in STEM_TRACKS if name in selected]


def stem_track_caption(global_caption, track):
    return bounded_text(
        STEM_ROLES[track]
        + " Keep the performance musically coherent with the full song description and supplied audio context. "
        + "Generate this instrument part as an independent stem, with no unrelated instruments.",
        512,
    )


def lego_instruction(track):
    if track not in STEM_TRACKS:
        raise ValueError(f"Unsupported instrument track: {track}")
    return f"Generate the {track.upper()} track based on the audio context:"


def _seed_for_stem(seed, take, track_index):
    return (int(seed) + take * 257 + track_index * 17) % 2147483647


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
    maximum = 600 if request["task_type"] in ("cover", "lego", "extract") or (extension and request["task_type"] == "repaint") else 240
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


def install_finite_boundaries(handler, decoder_diagnostics=False):
    # Decoder boundary hooks identify the first transformer block that emits a
    # non-finite value. Masks and caches are never inspected.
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
    ):
        if isinstance(module, torch.nn.Module):
            module.register_forward_hook(hook(stage))
    decoder = getattr(model, "decoder", None)
    if isinstance(decoder, torch.nn.Module):
        if decoder_diagnostics:
            # Validate each transformer block boundary, not every internal
            # operation. Each check synchronizes CUDA; nested hooks made every
            # diffusion step pay hundreds of synchronization points.
            layers = getattr(decoder, "layers", None)
            if isinstance(layers, torch.nn.ModuleList):
                for index, layer in enumerate(layers):
                    layer.register_forward_hook(hook(f"diffusion decoder.layers.{index}"))
        decoder.register_forward_hook(hook("diffusion decoder step"))



def _map_tensors_to_device_dtype(value, device, dtype, cache=None):
    """Move nested tensors with memoized pinned CPU-to-CUDA staging where useful."""
    if torch.is_tensor(value):
        key = (id(value), str(device), dtype)
        if cache is not None and key in cache:
            return cache[key]
        target = torch.device(device)
        target_dtype = dtype if value.is_floating_point() else value.dtype
        source = value
        if target.type == "cuda" and value.device.type == "cpu":
            try:
                if value.numel() * value.element_size() >= 1024 * 1024 and not value.is_pinned():
                    source = value.pin_memory()
                    if cache is not None:
                        cache[("pinned", key)] = source
            except (RuntimeError, NotImplementedError):
                source = value
        moved = source.to(
            device=target, dtype=target_dtype,
            non_blocking=target.type == "cuda" and source.device.type == "cpu" and source.is_pinned(),
        )
        if cache is not None:
            cache[key] = moved
        return moved
    if isinstance(value, tuple):
        return tuple(_map_tensors_to_device_dtype(x, device, dtype, cache) for x in value)
    if isinstance(value, list):
        return [_map_tensors_to_device_dtype(x, device, dtype, cache) for x in value]
    if isinstance(value, dict):
        return {k: _map_tensors_to_device_dtype(v, device, dtype, cache) for k, v in value.items()}
    return value


def _module_tensor_bytes(module, dtype=None):
    if torch.is_tensor(module):
        target_dtype = dtype if dtype is not None and module.is_floating_point() else module.dtype
        return module.numel() * torch.empty((), dtype=target_dtype).element_size()
    if not isinstance(module, torch.nn.Module):
        return 0
    tensors = list(module.parameters()) + list(module.buffers())
    seen = set()
    total = 0
    for tensor in tensors:
        if id(tensor) not in seen:
            seen.add(id(tensor))
            target_dtype = dtype if dtype is not None and tensor.is_floating_point() else tensor.dtype
            total += tensor.numel() * torch.empty((), dtype=target_dtype).element_size()
    return total


def _module_needs_placement(module, device, dtype=torch.float32):
    target = torch.device(device)
    return any(
        tensor.device.type != target.type
        or (tensor.is_floating_point() and tensor.dtype != dtype)
        for tensor in list(module.parameters()) + list(module.buffers())
    )


def plan_cuda_layer_prefix(layer_sizes, free_bytes, reserve_bytes, max_layers=None):
    """Choose the largest contiguous decoder prefix while preserving memory headroom."""
    limit = len(layer_sizes) if max_layers is None else min(len(layer_sizes), max(0, int(max_layers)))
    used = 0
    count = 0
    for size in layer_sizes[:limit]:
        size = max(0, int(size))
        if free_bytes - used < reserve_bytes + size:
            break
        used += size
        count += 1
    return count, used


def decoder_vram_reserve(total_vram, transient_bytes=0, target_gib=7.0):
    """Reserve enough free memory to cap all GPU use at the configured target."""
    target = min(int(target_gib * GIB), int(total_vram * 0.875))
    headroom = max(0, int(total_vram) - target)
    transient_reserve = int(transient_bytes) + 512 * 1024 ** 2 if transient_bytes else 512 * 1024 ** 2
    return max(headroom, transient_reserve)


def _clear_cross_attention_cache(past_key_values, layer_indices):
    """Invalidate only cache entries belonging to decoder layers being migrated."""
    if past_key_values is None:
        return True
    cross_cache = getattr(past_key_values, "cross_attention_cache", None)
    updated = getattr(past_key_values, "is_updated", None)
    layers = getattr(cross_cache, "layers", None)
    if layers is None or updated is None or not hasattr(updated, "__setitem__"):
        return False
    indices = tuple(dict.fromkeys(int(i) for i in layer_indices))
    for index in indices:
        if index < 0:
            return False
        if index < len(layers):
            layer_cache = layers[index]
            if layer_cache is not None and (
                not hasattr(layer_cache, "keys") or not hasattr(layer_cache, "values")
            ):
                return False
    for index in indices:
        if index < len(layers) and layers[index] is not None:
            layer_cache = layers[index]
            layer_cache.keys = None
            layer_cache.values = None
            if hasattr(layer_cache, "is_initialized"):
                layer_cache.is_initialized = False
        updated[index] = False
    return True


def _is_cuda_oom(error):
    oom_type = getattr(torch.cuda, "OutOfMemoryError", None)
    return (
        (oom_type is not None and isinstance(error, oom_type))
        or "out of memory" in str(error).casefold()
    )


def _offload_mixed_decoder_suffix_to_cpu(handler, start_index, past_key_values=None):
    state = getattr(handler, "_musithera_mixed_device_map", None)
    if not isinstance(state, dict):
        return 0
    devices = state["layer_devices"]
    indices = [i for i in range(max(0, int(start_index)), len(devices)) if devices[i] == "cuda"]
    if not indices or state["gpu_layer_count"] - len(indices) < 1:
        return 0

    required_bytes = sum(state["cpu_layer_bytes"][i] for i in indices)
    total_ram, available_ram = memory()
    ram_reserve = max(GIB, int(total_ram * 0.08)) + 512 * 1024 ** 2 if total_ram else 0
    if total_ram and available_ram < required_bytes + ram_reserve:
        return 0
    if not _clear_cross_attention_cache(past_key_values, indices):
        return 0

    try:
        torch.cuda.synchronize()
    except RuntimeError:
        pass

    moved = []
    cpu_dtype = state["cpu_dtype"]
    for index in indices:
        try:
            state["layers"][index].to(device="cpu", dtype=cpu_dtype)
        except Exception:
            break
        devices[index] = "cpu"
        moved.append(index)
    if not moved:
        return 0

    try:
        torch.cuda.empty_cache()
    except RuntimeError:
        pass
    state["gpu_layer_count"] = sum(device == "cuda" for device in devices)
    handler.musithera_applied_profile = f"{state['profile_name']}:{state['gpu_layer_count']}"
    state["progress"].set(
        f"VRAM pressure: moved {len(moved)} decoder layer(s) to CPU "
        f"{str(cpu_dtype).removeprefix('torch.').upper()}; "
        f"{state['gpu_layer_count']} remain on CUDA"
    )
    return len(moved)


def offload_last_mixed_decoder_layer(handler):
    """Free one more GPU layer after an OOM outside a decoder block."""
    state = getattr(handler, "_musithera_mixed_device_map", None)
    if not isinstance(state, dict) or state["gpu_layer_count"] <= 1:
        return False
    indices = [i for i, device in enumerate(state["layer_devices"]) if device == "cuda"]
    if not indices:
        return False
    return bool(_offload_mixed_decoder_suffix_to_cpu(handler, indices[-1]))


def install_decoder_layer_dispatch(decoder, state):
    """Dispatch transformer blocks to persistent, dtype-specific CPU/GPU placement."""
    if getattr(decoder, "_musithera_layer_dispatch", False):
        return False
    layers = state["layers"]
    local = threading.local()
    original_decoder_forward = decoder.forward
    original_layer_forwards = [layer.forward for layer in layers]

    def dtype_for(device):
        return state.get("cuda_dtype", torch.float32) if torch.device(device).type == "cuda" else state.get("cpu_dtype", torch.float32)

    for index, layer in enumerate(layers):
        original_layer_forward = original_layer_forwards[index]

        def forward_on_resident_device(*args, _index=index, _forward=original_layer_forward, **kwargs):
            cache = getattr(local, "tensor_cache", None)
            if cache is None:
                cache = {}
            target = state["layer_devices"][_index]
            target_dtype = dtype_for(target)
            mapped_args = tuple(
                _map_tensors_to_device_dtype(value, target, target_dtype, cache)
                for value in args
            )
            mapped_kwargs = {
                key: _map_tensors_to_device_dtype(value, target, target_dtype, cache)
                for key, value in kwargs.items()
            }
            try:
                with torch.autocast(device_type=torch.device(target).type, enabled=False):
                    outputs = _forward(*mapped_args, **mapped_kwargs)
            except Exception as exc:
                if target != "cuda" or not _is_cuda_oom(exc):
                    raise
                past = kwargs.get("past_key_value")
                if past is None and len(args) > 5:
                    past = args[5]
                if not _offload_mixed_decoder_suffix_to_cpu(state["handler"], _index, past):
                    raise
                target = state["layer_devices"][_index]
                target_dtype = dtype_for(target)
                mapped_args = tuple(
                    _map_tensors_to_device_dtype(value, target, target_dtype, cache)
                    for value in args
                )
                mapped_kwargs = {
                    key: _map_tensors_to_device_dtype(value, target, target_dtype, cache)
                    for key, value in kwargs.items()
                }
                with torch.autocast(device_type="cpu", enabled=False):
                    outputs = _forward(*mapped_args, **mapped_kwargs)

            next_device = (
                state["layer_devices"][_index + 1]
                if _index + 1 < len(state["layer_devices"])
                else getattr(local, "output_device", state["output_device"])
            )
            next_dtype = (
                dtype_for(next_device)
                if _index + 1 < len(state["layer_devices"])
                else getattr(local, "output_dtype", state.get("cuda_dtype", torch.float32))
            )
            return _map_tensors_to_device_dtype(outputs, next_device, next_dtype, cache)

        layer.forward = forward_on_resident_device

    def forward_with_mixed_layers(*args, **kwargs):
        hidden = kwargs.get("hidden_states")
        if hidden is None and args and torch.is_tensor(args[0]):
            hidden = args[0]
        previous_cache = getattr(local, "tensor_cache", None)
        previous_output = getattr(local, "output_device", None)
        previous_dtype = getattr(local, "output_dtype", None)
        local.tensor_cache = {}
        local.output_device = hidden.device if torch.is_tensor(hidden) else torch.device(state["output_device"])
        local.output_dtype = hidden.dtype if torch.is_tensor(hidden) else state.get("cuda_dtype", torch.float32)
        try:
            with torch.autocast(device_type=local.output_device.type, enabled=False):
                return original_decoder_forward(*args, **kwargs)
        finally:
            local.tensor_cache = previous_cache
            local.output_device = previous_output
            local.output_dtype = previous_dtype

    decoder.forward = forward_with_mixed_layers
    decoder._musithera_layer_dispatch = True
    state["original_decoder_forward"] = original_decoder_forward
    state["original_layer_forwards"] = original_layer_forwards
    return True


def restore_decoder_layer_dispatch(decoder, state):
    if not getattr(decoder, "_musithera_layer_dispatch", False):
        return
    decoder.forward = state["original_decoder_forward"]
    for layer, original in zip(state["layers"], state["original_layer_forwards"]):
        layer.forward = original
    delattr(decoder, "_musithera_layer_dispatch")


def install_mixed_decoder_offload(
    handler, progress, max_cuda_layers=None, *,
    cuda_dtype=torch.float32, cpu_dtype=torch.float32,
    model_cpu_dtype=torch.float32, condition_cpu_dtype=torch.float32,
    profile_name="mixed-cpu-fp32", target_vram_gib=7.0,
):
    """Keep a budgeted decoder prefix on CUDA and execute remaining layers in system RAM."""
    if handler.device != "cuda" or not torch.cuda.is_available():
        return None
    model = getattr(handler, "model", None)
    decoder = getattr(model, "decoder", None)
    layers = getattr(decoder, "layers", None)
    if (
        not isinstance(model, torch.nn.Module)
        or not isinstance(decoder, torch.nn.Module)
        or not isinstance(layers, torch.nn.ModuleList)
        or not len(layers)
        or not callable(getattr(model, "prepare_condition", None))
    ):
        return None

    names = (
        "proj_in", "time_embed", "time_embed_r", "condition_embedder",
        "rotary_emb", "norm_out", "proj_out",
    )
    auxiliary = [getattr(decoder, name, None) for name in names]
    scale_shift = getattr(decoder, "scale_shift_table", None)
    null_condition = getattr(model, "null_condition_emb", None)
    condition_modules = [getattr(model, name, None) for name in ("encoder", "tokenizer", "detokenizer")]
    if (
        any(not isinstance(module, torch.nn.Module) for module in auxiliary)
        or not all(isinstance(module, torch.nn.Module) for module in condition_modules)
        or not torch.is_tensor(scale_shift)
        or not torch.is_tensor(null_condition)
    ):
        return None
    try:
        signature = inspect.signature(layers[0].forward)
        if not {"hidden_states", "position_embeddings", "past_key_value"}.issubset(signature.parameters):
            return None
    except (TypeError, ValueError):
        return None

    model.to(device="cpu", dtype=model_cpu_dtype)
    for module in condition_modules:
        module.to(device="cpu", dtype=condition_cpu_dtype)

    gpu_layer_bytes = [_module_tensor_bytes(layer, cuda_dtype) for layer in layers]
    cpu_layer_bytes = [_module_tensor_bytes(layer, cpu_dtype) for layer in layers]
    auxiliary_bytes = (
        sum(_module_tensor_bytes(module, cuda_dtype) for module in auxiliary)
        + _module_tensor_bytes(scale_shift, cuda_dtype)
        + _module_tensor_bytes(null_condition, cuda_dtype)
    )
    transient_bytes = 0
    for module in (getattr(handler, "text_encoder", None), getattr(handler, "vae", None)):
        if isinstance(module, torch.nn.Module):
            try:
                first = next(module.parameters())
            except StopIteration:
                first = None
            if first is not None and first.device.type == "cpu":
                transient_bytes = max(transient_bytes, _module_tensor_bytes(module))

    try:
        free_bytes, total_vram = torch.cuda.mem_get_info()
    except (RuntimeError, AttributeError):
        return None
    reserve_bytes = decoder_vram_reserve(total_vram, transient_bytes, target_vram_gib)
    if free_bytes < auxiliary_bytes + reserve_bytes:
        progress.set("Insufficient VRAM headroom for mixed decoder placement")
        return None

    moved_auxiliary = []
    try:
        for module in auxiliary:
            module.to(device="cuda", dtype=cuda_dtype)
            moved_auxiliary.append(module)
        with torch.no_grad():
            scale_shift.data = scale_shift.data.to(device="cuda", dtype=cuda_dtype)
            null_condition.data = null_condition.data.to(device="cuda", dtype=cuda_dtype)
        free_after_auxiliary, _ = torch.cuda.mem_get_info()
        planned_count, _ = plan_cuda_layer_prefix(gpu_layer_bytes, free_after_auxiliary, reserve_bytes, max_cuda_layers)
        gpu_count = 0
        for index in range(planned_count):
            try:
                layers[index].to(device="cuda", dtype=cuda_dtype)
                free_after_layer, _ = torch.cuda.mem_get_info()
                if free_after_layer < reserve_bytes:
                    layers[index].to(device="cpu", dtype=cpu_dtype)
                    break
                gpu_count += 1
            except Exception as exc:
                layers[index].to(device="cpu", dtype=cpu_dtype)
                try:
                    torch.cuda.empty_cache()
                except RuntimeError:
                    pass
                progress.set(f"Stopped GPU layer placement at layer {index}: {str(exc).splitlines()[0][:120]}")
                break
    except Exception:
        for layer in layers:
            layer.to(device="cpu", dtype=cpu_dtype)
        for module in moved_auxiliary:
            module.to(device="cpu", dtype=model_cpu_dtype)
        with torch.no_grad():
            scale_shift.data = scale_shift.data.to(device="cpu", dtype=model_cpu_dtype)
            null_condition.data = null_condition.data.to(device="cpu", dtype=model_cpu_dtype)
        reclaim_cuda_memory()
        return None

    if gpu_count == 0:
        for module in moved_auxiliary:
            module.to(device="cpu", dtype=model_cpu_dtype)
        with torch.no_grad():
            scale_shift.data = scale_shift.data.to(device="cpu", dtype=model_cpu_dtype)
            null_condition.data = null_condition.data.to(device="cpu", dtype=model_cpu_dtype)
        reclaim_cuda_memory()
        progress.set("No complete decoder layer fits within the reserved VRAM budget")
        return None

    state = {
        "handler": handler,
        "layers": layers,
        "layer_bytes": gpu_layer_bytes,
        "cpu_layer_bytes": cpu_layer_bytes,
        "layer_devices": ["cuda"] * gpu_count + ["cpu"] * (len(layers) - gpu_count),
        "gpu_layer_count": gpu_count,
        "cuda_dtype": cuda_dtype,
        "cpu_dtype": cpu_dtype,
        "profile_name": profile_name,
        "auxiliary": auxiliary,
        "condition_modules": condition_modules,
        "scale_shift": scale_shift,
        "null_condition": null_condition,
        "progress": progress,
        "output_device": "cuda",
    }
    original_prepare = model.prepare_condition
    original_load_context = handler._load_model_context
    original_verifier = getattr(handler, "_verify_decoder_device_dtype", None)

    def restore_mixed_placement():
        for index, layer in enumerate(layers):
            target = state["layer_devices"][index]
            dtype = cuda_dtype if target == "cuda" else cpu_dtype
            if _module_needs_placement(layer, target, dtype):
                layer.to(device=target, dtype=dtype)
        for module in auxiliary:
            if _module_needs_placement(module, "cuda", cuda_dtype):
                module.to(device="cuda", dtype=cuda_dtype)
        for module in condition_modules:
            if _module_needs_placement(module, "cpu", condition_cpu_dtype):
                module.to(device="cpu", dtype=condition_cpu_dtype)
        if scale_shift.device.type != "cuda" or scale_shift.dtype != cuda_dtype:
            with torch.no_grad():
                scale_shift.data = scale_shift.data.to(device="cuda", dtype=cuda_dtype)
        if null_condition.device.type != "cuda" or null_condition.dtype != cuda_dtype:
            with torch.no_grad():
                null_condition.data = null_condition.data.to(device="cuda", dtype=cuda_dtype)
        state["gpu_layer_count"] = sum(device == "cuda" for device in state["layer_devices"])
        handler.musithera_applied_profile = f"{profile_name}:{state['gpu_layer_count']}"

    try:
        if not install_decoder_layer_dispatch(decoder, state):
            raise RuntimeError("ACE decoder forward is already wrapped")

        def prepare_condition_on_cpu(*args, **kwargs):
            cpu_args = _map_tensors_to_device_dtype(args, "cpu", condition_cpu_dtype)
            cpu_kwargs = {
                key: _map_tensors_to_device_dtype(value, "cpu", condition_cpu_dtype)
                for key, value in kwargs.items()
            }
            with torch.autocast(device_type="cpu", enabled=False):
                output = original_prepare(*cpu_args, **cpu_kwargs)
            return _map_tensors_to_device_dtype(output, "cuda", cuda_dtype)

        def mixed_model_context(model_name):
            if model_name == "model":
                return nullcontext()
            return original_load_context(model_name)

        model.prepare_condition = prepare_condition_on_cpu
        handler._load_model_context = mixed_model_context
        handler._verify_decoder_device_dtype = restore_mixed_placement
        handler._musithera_mixed_device_map = state
        model._musithera_mixed_device_map = state
        restore_mixed_placement()
        used_gib = (total_vram - torch.cuda.mem_get_info()[0]) / GIB
        progress.set(
            f"{str(cuda_dtype).removeprefix('torch.').upper()} mixed decoder active: "
            f"{gpu_count}/{len(layers)} layers on CUDA, {len(layers) - gpu_count} on CPU; "
            f"GPU usage {used_gib:.2f} GiB, target <= {target_vram_gib:.1f} GiB"
        )
        return state
    except Exception:
        model.prepare_condition = original_prepare
        handler._load_model_context = original_load_context
        if original_verifier is not None:
            handler._verify_decoder_device_dtype = original_verifier
        elif hasattr(handler, "_verify_decoder_device_dtype"):
            delattr(handler, "_verify_decoder_device_dtype")
        restore_decoder_layer_dispatch(decoder, state)
        for layer in layers:
            layer.to(device="cpu", dtype=cpu_dtype)
        for module in auxiliary:
            module.to(device="cpu", dtype=model_cpu_dtype)
        with torch.no_grad():
            scale_shift.data = scale_shift.data.to(device="cpu", dtype=model_cpu_dtype)
            null_condition.data = null_condition.data.to(device="cpu", dtype=model_cpu_dtype)
        reclaim_cuda_memory()
        return None


def decoder_profile_family(profile):
    for family in ("mixed-cpu-fp32", "mixed-cpu-fp16"):
        if str(profile).startswith(family):
            return family
    return profile


def stem_generation_settings(mode):
    if mode == "fast":
        return 16, 1.0
    if mode == "quality":
        return 32, 7.0
    raise ValueError("Stem mode must be 'fast' or 'quality'")


def profile_needs_decoder_diagnostics(profile):
    return profile == "lyric-tail"


def recovery_profiles(device, precision, capability, total_vram, task_type=None, model_name="acestep-v15-turbo"):
    if model_name == "acestep-v15-xl-turbo":
        if device == "cuda" and precision == "float16":
            return [("cuda", "float16", "mixed-cpu-fp16")]
        return [(device, precision, "native")]
    if device != "cuda":
        return [(device, precision, "native")]
    if task_type in ("lego", "extract", "complete") and capability is not None and capability[0] < 8:
        return [("cuda", "float32", "mixed-cpu-fp32"), ("cpu", "float32", "native")]
    # Pascal cannot reliably execute Base's diffusion decoder in FP16.
    # Prefer the complete CUDA FP32 model, then retry the task wholly in
    # system RAM/CPU FP32 if the GPU cannot fit its weights or activations.
    legacy = capability is not None and capability[0] < 8 and precision == "float16"
    if legacy:
        if task_type in ("lego", "extract", "complete"):
            return [("cuda", "float32", "native"), ("cpu", "float32", "native")]
        # Turbo retains its guarded lyric-encoder recovery.
        second = ("cuda", "float32", "native") if total_vram >= 12 * GIB else ("cuda", "float16", "lyric-full")
        return [("cuda", "float16", "lyric-tail"), second, ("cpu", "float32", "native")]
    if precision == "float32":
        return [(device, precision, "native"), ("cpu", "float32", "native")]
    second = [("cuda", "float32", "native")] if total_vram >= 12 * GIB else []
    return [(device, precision, "native"), *second, ("cpu", "float32", "native")]


def profile_key(request, capability, total_vram, model_name="acestep-v15-turbo"):
    # Scope learned GPU choices to the runtime, checkpoints and similar work.
    # Store only a hash, not user captions or lyrics. Cache misses are harmless.
    try:
        root = Path(os.environ.get("ACESTEP_CHECKPOINTS_DIR") or Path.cwd() / "checkpoints")
        files = []
        for component in (model_name, "Qwen3-Embedding-0.6B", "vae"):
            for file in sorted((root / component).iterdir()):
                if file.is_file() and file.suffix in (".json", ".safetensors", ".pt", ".py", ".bin"):
                    st = file.stat()
                    files.append((component, file.name, st.st_size, st.st_mtime_ns))
        gpu = torch.cuda.get_device_properties(torch.cuda.current_device())
        identity = [10, model_name, str(root.resolve()), files, sys.version, str(torch.__version__), str(torch.version.cuda),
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


def write_profile(key, profile, allow_cpu=False):
    path = os.environ.get("MUSITHERA_PROFILE_CACHE")
    if not path or not key:
        return
    data = read_profiles()
    data.pop(key, None)
    if profile and (
        profile[0] == "cuda"
        or (allow_cpu and profile == ("cpu", "float32", "native"))
    ):
        data[key] = list(profile)
    file = Path(path)
    temp = file.with_suffix(".tmp")
    try:
        temp.write_text(json.dumps(dict(list(data.items())[-64:])), encoding="utf-8")
        os.replace(temp, file)
    except OSError as exc:
        print(f"Could not save inference profile: {exc}", file=sys.stderr)


def ordered_profiles(profiles, cached, allow_cpu=False):
    # Use a cached CPU fallback only for workloads that explicitly permit it.
    for i, profile in enumerate(profiles):
        preferred_backend = profile[0] == "cuda" or (allow_cpu and profile[0] == "cpu")
        if preferred_backend and list(profile) == cached:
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


def load_audio_model(device, precision, progress, profile="native", model_name="acestep-v15-turbo"):
    global audio_handler, audio_device, audio_precision, audio_profile, audio_model_name
    normalized_profile = decoder_profile_family(profile)
    if audio_handler is not None and (audio_device, audio_precision, audio_profile, audio_model_name) != (device, precision, normalized_profile, model_name):
        progress.set("Releasing previous inference configuration")
        release_audio()
    if audio_handler is not None:
        progress.set("Reusing warm ACE Step audio model")
        return
    if planner is not None and (model_name != "acestep-v15-turbo" or device == "cpu" or profile != "native" or memory()[1] < 6 * GIB):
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
            config_path=model_name,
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
        if profile == "lyric-tail":
            if actual == "float16" and install_lyric_profile(candidate.model, profile):
                progress.set("FP32 lyric projection active")
            else:
                # Newer upstream versions may already contain their own guard.
                applied = "native"
                progress.set("Local lyric projection guard unavailable; using installed model implementation")
        elif profile == "lyric-full":
            if actual != "float16" or not install_lyric_profile(candidate.model, profile):
                raise RuntimeError("Requested lyric precision guard unavailable for this checkpoint layout")
            progress.set("Full lyric encoder FP32 active")
        elif decoder_profile_family(profile) in ("mixed-cpu-fp32", "mixed-cpu-fp16"):
            family = decoder_profile_family(profile)
            expected = "float32" if family == "mixed-cpu-fp32" else "float16"
            if device != "cuda" or actual != expected:
                raise RuntimeError(f"{family} decoder offload requires CUDA {expected.upper()} model weights")
            max_cuda_layers = None
            if ":" in profile:
                try:
                    max_cuda_layers = int(profile.rsplit(":", 1)[1])
                except ValueError as exc:
                    raise RuntimeError("Invalid cached mixed decoder layer count") from exc
            dtype = torch.float32 if expected == "float32" else torch.float16
            if install_mixed_decoder_offload(
                candidate, progress, max_cuda_layers,
                cuda_dtype=dtype, cpu_dtype=dtype, model_cpu_dtype=dtype,
                condition_cpu_dtype=torch.float32, profile_name=family,
                target_vram_gib=7.0,
            ) is None:
                raise RuntimeError(f"{family} decoder placement unavailable under the current memory budget")
            applied = candidate.musithera_applied_profile
        elif profile != "native":
            raise RuntimeError(f"Unknown numerical stability profile: {profile}")
        if profile != "native":
            install_finite_boundaries(
                candidate,
                decoder_diagnostics=profile_needs_decoder_diagnostics(profile),
            )
        candidate.musithera_applied_profile = applied
        audio_handler = candidate
        audio_device, audio_precision, audio_profile, audio_model_name = device, precision, normalized_profile, model_name
        progress.set(f"Initialized {device.upper()} inference with {actual.upper()} weights")
    finally:
        if previous is None:
            os.environ.pop("ACESTEP_DTYPE", None)
        else:
            os.environ["ACESTEP_DTYPE"] = previous


def render_take(job, request, mode, seed, index, takes, progress, track_name=None,
                output_name=None, metadata_name=None):
    progress.set(f"Rendering take {index + 1} of {takes}")
    instruction = TASK_INSTRUCTIONS[mode]
    if mode in ("lego", "extract"):
        instruction = instruction.format(TRACK_NAME=track_name.upper())
    parameters = dict(request)
    if mode == "lego" and "global_caption" not in inspect.signature(GenerationParams).parameters:
        raise RuntimeError("The installed ACE Step runtime does not expose global_caption for Lego.")
    params = GenerationParams(
        **parameters,
        seed=seed,
        instruction=instruction,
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
                    subject = track_name or "arrangement guide"
                    stream.write(
                        f"ACE Step {name} ({audio_model_name}, {subject}, take {index + 1})\t{value:.6f}\n"
                    )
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
    audio_path = job / (output_name or f"{index}.wav")
    soundfile.write(str(audio_path), tensor.numpy().T, rate, subtype="PCM_24")
    actual_seed = audio.get("params", {}).get("seed")
    try:
        actual_seed = int(actual_seed)
        if not 0 <= actual_seed <= 2147483647:
            raise ValueError("Seed out of range")
    except (TypeError, ValueError, OverflowError):
        actual_seed = seed
    metadata_path = job / (metadata_name or f"{index}.json")
    duration = tensor.shape[-1] / rate
    metadata_path.write_text(json.dumps({
        "seed": actual_seed, "device": audio_device,
        "precision": str(audio_handler.dtype).removeprefix("torch."),
        "stability_profile": audio_handler.musithera_applied_profile,
        "model_name": audio_model_name,
        "duration": duration,
        "track_name": track_name,
        "caption": request.get("caption", ""),
    }), encoding="utf-8")
    return duration


def render_with_recovery(job, request, mode, seed, index, total, progress, setting,
                         initial_device, initial_precision, capability, total_vram,
                         model_name, track_name=None, output_name=None, metadata_name=None):
    profiles = recovery_profiles(
        initial_device, initial_precision, capability, total_vram, mode, model_name=model_name
    )
    pascal_base_task = (
        initial_device == "cuda" and capability is not None
        and capability[0] < 8 and mode in ("lego", "extract", "complete")
    )
    xl_guide = model_name == "acestep-v15-xl-turbo"
    recovery_enabled = setting == "auto" or pascal_base_task or xl_guide
    key = profile_key(request, capability, total_vram, model_name) if initial_device == "cuda" and (setting == "auto" or pascal_base_task or xl_guide) else None
    if setting == "auto" or pascal_base_task or xl_guide:
        cached = read_profiles().get(key)
        cached_mixed = (
            isinstance(cached, (list, tuple)) and len(cached) == 3
            and cached[0] == "cuda"
            and cached[1] == ("float16" if xl_guide else "float32")
            and isinstance(cached[2], str)
            and cached[2].startswith("mixed-cpu-fp16:" if xl_guide else "mixed-cpu-fp32:")
        )
        if cached_mixed:
            profiles = [tuple(cached), *[item for item in profiles if item[0] == "cpu"]]
        else:
            profiles = ordered_profiles(profiles, cached, allow_cpu=pascal_base_task)
    else:
        profiles = profiles[:1]
    last_error = None
    position = 0
    while position < len(profiles):
        device, precision, profile = profiles[position]
        try:
            load_audio_model(device, precision, progress, profile, model_name)
            duration = render_take(job, request, mode, seed, index, total, progress,
                                   track_name, output_name, metadata_name)
            if key and (device == "cuda" or pascal_base_task):
                actual_profile = audio_handler.musithera_applied_profile
                if decoder_profile_family(profile).startswith("mixed-cpu-") and actual_profile.startswith("mixed-cpu-"):
                    write_profile(key, (device, precision, actual_profile), allow_cpu=pascal_base_task)
                elif profile in ("native", "lyric-tail", "lyric-full") and actual_profile == profile:
                    write_profile(key, (device, precision, profile), allow_cpu=pascal_base_task)
            return duration, device, precision, audio_handler.musithera_applied_profile
        except Exception as exc:
            message = str(exc)
            lowered = message.casefold()
            out_of_memory = "out of memory" in lowered
            unavailable_guard = (
                "requested lyric precision guard unavailable" in lowered
            )
            retryable = numerical_failure(message) or out_of_memory or unavailable_guard
            unavailable_mixed = "mixed fp32 decoder placement unavailable" in lowered or "mixed-cpu-fp16 decoder placement unavailable" in lowered
            retryable = retryable or unavailable_mixed
            if (out_of_memory and decoder_profile_family(profile).startswith("mixed-cpu-")
                    and audio_handler is not None and offload_last_mixed_decoder_layer(audio_handler)):
                progress.set("VRAM pressure: offloaded another FP32 decoder layer to CPU; retrying the same take and seed")
                continue
            next_position = position + 1
            # CUDA OOM cannot be fixed by another GPU precision profile.
            if out_of_memory and device == "cuda":
                while next_position < len(profiles) and profiles[next_position][0] == "cuda":
                    next_position += 1
            if not recovery_enabled or not retryable or next_position >= len(profiles):
                if key and retryable:
                    write_profile(key, None)
                raise
            last_error = message
            print(
                f"[Musithera recovery] {model_name} {profile} on "
                f"{device}/{precision} failed: {message}",
                file=sys.stderr,
                flush=True,
            )
            traceback.print_exc()
            if key:
                write_profile(key, None)
            release_audio()
            next_device, next_precision, _ = profiles[next_position]
            reason = message.splitlines()[0][:160]
            if out_of_memory and device == "cuda" and profiles[next_position][0] == "cpu":
                progress.set("CUDA VRAM exhausted; releasing GPU weights and retrying with CPU FP32 in system RAM")
            progress.set(
                f"{model_name} {profile} failed ({reason}); releasing model before retry"
            )
            progress.set(
                f"Retrying the same audio task on {next_device.upper()} {next_precision.upper()}"
            )
            position = next_position
    raise RuntimeError(last_error or f"Could not initialize {model_name}")


def lyrics_for_stem(track, lyrics):
    """Only pass lyric conditioning to tracks that actually contain vocals."""
    return (lyrics or "") if track in ("vocals", "backing_vocals") else ""


def _append_timing(job, label, seconds):
    if not math.isfinite(seconds) or seconds < 0:
        return
    with (job / "timings.txt").open("a", encoding="utf-8") as stream:
        stream.write(f"{label}\t{seconds:.6f}\n")


def run_stem_generation(job, request, setting, takes, seed, stem_mode,
                        auto_plan, user_query, source, progress):
    if request.get("task_type") != "text2music":
        raise ValueError("Automatic stem generation is currently for new compositions. Use the dedicated source-edit tasks for existing audio.")
    if not local_checkpoint_ready("acestep-v15-base"):
        raise RuntimeError("Stem-native generation requires the local ACE Step 1.5 Base checkpoint. Automatic downloads are disabled.")
    if "global_caption" not in inspect.signature(GenerationParams).parameters:
        raise RuntimeError("This ACE Step installation lacks global_caption support for synchronized Lego stem generation. Update the local ACE Step 1.5 runtime.")

    origin = plan_song(request, user_query, source, progress) if auto_plan else "manual"
    validate_conditioning(request)
    if (job / "reference.wav").is_file():
        request["reference_audio"] = str(job / "reference.wav")
    tracks = plan_stem_tracks(request["caption"], user_query, request["instrumental"], request["lyrics"])
    stem_steps, stem_guidance = stem_generation_settings(stem_mode)
    global_caption = bounded_text(
        "User direction: " + bounded_text(user_query, 180) + ". Composition: " + request["caption"],
        512,
    )
    if not tracks:
        raise RuntimeError("The composition planner did not identify any instruments to generate.")
    duration = float(request["duration"])
    if duration * len(tracks) * takes > 3600:
        raise ValueError(
            f"This composition requires {len(tracks)} stems x {takes} takes x {duration:.0f} seconds, "
            "which exceeds Musithera's one-hour project media limit. Reduce the duration or number of takes."
        )

    cuda = torch.cuda.is_available()
    capability = torch.cuda.get_device_capability() if cuda else None
    initial_device, initial_precision = select_precision(setting, cuda, capability)
    total_vram = torch.cuda.get_device_properties(torch.cuda.current_device()).total_memory if initial_device == "cuda" else 0
    if initial_device == "cuda":
        progress.set(f"CUDA compute capability {capability[0]}.{capability[1]}")

    # Planning has finished; do not initialize any audio checkpoint until the planner is gone.
    release_planner(progress, strict=True)
    release_audio(progress, label="Previous audio model")

    guide_paths = []
    guide_durations = []
    guide_baseline = None
    guide_request = dict(request)
    guide_request["task_type"] = "text2music"
    guide_request.pop("global_caption", None)
    guide_request["inference_steps"] = 8
    guide_request["guidance_scale"] = 1.0
    guide_request["shift"] = 1.0

    def render_guides(model_name, precision):
        nonlocal guide_paths, guide_durations, guide_baseline
        guide_paths = []
        guide_durations = []
        guide_baseline = (
            {"allocated": cuda_allocated_bytes(), "free": cuda_free_bytes()}
            if initial_device == "cuda" else None
        )
        for take in range(takes):
            guide_started = time.perf_counter()
            guide_path = f"guide-{take}.wav"
            metadata_path = f"guide-{take}.json"
            guide_seed = _seed_for_stem(seed, take, 0)
            guide_duration, _, _, _ = render_with_recovery(
                job, guide_request, "text2music", guide_seed, take, takes, progress,
                setting, initial_device, precision, capability, total_vram,
                model_name, output_name=guide_path, metadata_name=metadata_path,
            )
            _append_timing(
                job, f"Arrangement guide {model_name} total (take {take + 1})",
                time.perf_counter() - guide_started,
            )
            if abs(guide_duration - duration) > max(2.0, duration * 0.08):
                raise RuntimeError(
                    f"The arrangement guide rendered {guide_duration:.1f}s instead of the requested {duration:.1f}s. "
                    "The guide was rejected rather than generating stems from a truncated composition."
                )
            guide_paths.append(job / guide_path)
            guide_durations.append(guide_duration)
        release_audio(
            progress, strict=True, baseline_bytes=guide_baseline,
            label=f"{model_name} arrangement guide model",
        )

    guide_model_name = "acestep-v15-turbo"
    xl_ready = (
        initial_device == "cuda"
        and setting in ("auto", "float16")
        and local_checkpoint_ready("acestep-v15-xl-turbo")
    )
    if xl_ready:
        guide_model_name = "acestep-v15-xl-turbo"
        try:
            progress.set("Using local ACE Step XL Turbo for native eight-step arrangement guides")
            render_guides(guide_model_name, "float16")
        except Exception as exc:
            reason = str(exc).splitlines()[0][:180]
            del exc
            # A complete guide set must come from one model. Remove any partial XL output.
            release_audio(
                progress, strict=True, baseline_bytes=guide_baseline,
                label="Failed XL Turbo guide attempt",
            )
            reclaim_cuda_memory()
            for take in range(takes):
                for suffix in ("wav", "json"):
                    try:
                        (job / f"guide-{take}.{suffix}").unlink()
                    except FileNotFoundError:
                        pass
            progress.set(f"XL Turbo could not sustain inference ({reason}); falling back to standard Turbo")
            print(
                f"[Musithera fallback] XL Turbo guide failed: {reason}; using standard ACE Step Turbo",
                file=sys.stderr, flush=True,
            )
            guide_model_name = "acestep-v15-turbo"
            render_guides(guide_model_name, initial_precision)
    else:
        if not local_checkpoint_ready("acestep-v15-xl-turbo"):
            progress.set("XL Turbo checkpoint is not installed locally; using standard Turbo (downloads disabled)")
        elif initial_device != "cuda" or setting not in ("auto", "float16"):
            progress.set("XL Turbo mixed CUDA FP16 placement is unavailable for the selected engine mode; using standard Turbo")
        render_guides(guide_model_name, initial_precision)

    group_ids = [
        hashlib.sha256(path.read_bytes()).hexdigest()[:20]
        for path in guide_paths
    ]
    output_index = 0
    total_stems = len(tracks) * takes
    for take, guide_path in enumerate(guide_paths):
        expected_duration = guide_durations[take]
        for track_index, track in enumerate(tracks):
            progress.set(f"Generating {track.replace('_', ' ')} stem {track_index + 1} of {len(tracks)} · take {take + 1} of {takes}")
            stem_started = time.perf_counter()
            vocal_track = track in ("vocals", "backing_vocals")
            stem_request = dict(request)
            stem_request.pop("reference_audio", None)
            stem_request.update(
                task_type="lego",
                src_audio=str(guide_path),
                caption=stem_track_caption(request["caption"], track),
                global_caption=global_caption,
                lyrics=lyrics_for_stem(track, request["lyrics"]),
                instrumental=not vocal_track,
                vocal_language=request.get("vocal_language", "unknown") if vocal_track else "unknown",
                duration=expected_duration,
                inference_steps=stem_steps,
                guidance_scale=stem_guidance,
                shift=3.0,
                repainting_start=0.0,
                repainting_end=-1.0,
                audio_cover_strength=1.0,
            )
            stem_seed = _seed_for_stem(seed, take, track_index + 1)
            audio_name = f"{output_index}.wav"
            metadata_name = f"{output_index}.json"
            rendered_duration, device, precision, profile = render_with_recovery(
                job, stem_request, "lego", stem_seed, output_index, total_stems, progress,
                setting, initial_device, initial_precision, capability, total_vram,
                "acestep-v15-base", track_name=track, output_name=audio_name,
                metadata_name=metadata_name,
            )
            _append_timing(job, f"Stem {track} total (take {take + 1})", time.perf_counter() - stem_started)
            if abs(rendered_duration - expected_duration) > 0.5:
                raise RuntimeError(
                    f"ACE Step generated a {track} stem of {rendered_duration:.1f}s for a "
                    f"{expected_duration:.1f}s guide. The incomplete stem set was rejected."
                )
            sidecar = job / metadata_name
            metadata = json.loads(sidecar.read_text(encoding="utf-8"))
            metadata.update(
                stem_track=track,
                stem_group=group_ids[take],
                stem_take=take,
                source_duration=expected_duration,
                track_caption=stem_request["caption"],
                model_name="acestep-v15-base",
                precision=precision,
                stability_profile=profile,
                device=device,
                stem_mode=stem_mode,
                stem_steps=stem_steps,
                stem_guidance_scale=stem_guidance,
            )
            sidecar.write_text(json.dumps(metadata, ensure_ascii=False), encoding="utf-8")
            output_index += 1

    (job / "plan.json").write_text(json.dumps({
        **request,
        "caption_origin": origin,
        "device": initial_device,
        "duration": guide_durations[0],
        "stem_generation": True,
        "stem_tracks": tracks,
        "stem_count": output_index,
        "stem_groups": group_ids,
        "stem_mode": stem_mode,
        "stem_steps": stem_steps,
        "stem_guidance_scale": stem_guidance,
        "guide_model": guide_model_name,
        "stem_model": "acestep-v15-base",
    }, ensure_ascii=False), encoding="utf-8")
    progress.set(f"Generated {total_stems} independent instrument stems")


def run_source_track(job, request, setting, takes, seed, auto_plan, source, progress):
    mode = request["task_type"]
    track = str(request.pop("track_name", "drums" if mode == "lego" else "vocals")).lower()
    if track not in STEM_TRACKS:
        raise ValueError(f"Unsupported instrument track: {track}")
    base_checkpoint = Path.cwd() / "checkpoints" / "acestep-v15-base"
    if not (base_checkpoint / "model.safetensors").is_file() or not (base_checkpoint / "config.json").is_file():
        raise RuntimeError(f"{mode.title()} requires the ACE Step 1.5 Base checkpoint at checkpoints/acestep-v15-base/")
    source_audio = job / "source.wav"
    if not source_audio.is_file():
        raise ValueError("Select a source recording before generating an instrument track.")
    if mode == "lego" and "global_caption" not in inspect.signature(GenerationParams).parameters:
        raise RuntimeError("This ACE Step installation lacks global_caption support for Lego stem conditioning. Update the local ACE Step 1.5 runtime.")
    if mode == "extract":
        extraction_brief = f"Isolate the {track.replace('_', ' ')} performance as a clean, independent stem with minimal bleed from other instruments."
        request["caption"] = bounded_text(extraction_brief + " " + request.get("caption", ""), 512)
        request["instrumental"] = track not in ("vocals", "backing_vocals")
        request["lyrics"] = (source or {}).get("lyrics", "")
    elif mode == "lego":
        original_caption = request.get("caption", "")
        request["global_caption"] = (source or {}).get("caption") or original_caption
        request["caption"] = bounded_text(STEM_ROLES[track] + " " + original_caption, 512)
        request["instrumental"] = track not in ("vocals", "backing_vocals")
    validate_conditioning(request)
    # Shared validation restores "[Instrumental]" for instrumental requests;
    # Base/Lego/Extract must receive no lyric text for non-vocal tracks.
    request["lyrics"] = lyrics_for_stem(track, request["lyrics"])
    request["src_audio"] = str(source_audio)
    request["duration"] = float(request["duration"])
    cuda = torch.cuda.is_available()
    capability = torch.cuda.get_device_capability() if cuda else None
    device, precision = select_precision(setting, cuda, capability)
    total_vram = torch.cuda.get_device_properties(torch.cuda.current_device()).total_memory if device == "cuda" else 0
    caption_origin = "manual" if not auto_plan else "request_target"
    request["inference_steps"] = int(request.get("inference_steps", 32))
    if mode == "lego":
        request["global_caption"] = request.get("global_caption") or request["caption"]
    group_id = (source or {}).get("stem_group") or hashlib.sha256(source_audio.read_bytes()).hexdigest()[:20]
    for take in range(takes):
        take_seed = _seed_for_stem(seed, take, 1)
        rendered_duration, actual_device, actual_precision, profile = render_with_recovery(
            job, request, mode, take_seed, take, takes, progress, setting, device, precision,
            capability, total_vram, "acestep-v15-base", track_name=track,
            output_name=f"{take}.wav", metadata_name=f"{take}.json",
        )
        if abs(rendered_duration - request["duration"]) > 0.5:
            raise RuntimeError(f"The generated {track} track does not cover the complete source recording.")
        metadata_path = job / f"{take}.json"
        metadata = json.loads(metadata_path.read_text(encoding="utf-8"))
        metadata.update(
            stem_track=track,
            stem_group=group_id,
            stem_take=take,
            source_duration=request["duration"],
            track_caption=request["caption"],
            model_name="acestep-v15-base",
            precision=actual_precision,
            stability_profile=profile,
            device=actual_device,
        )
        metadata_path.write_text(json.dumps(metadata, ensure_ascii=False), encoding="utf-8")
    (job / "plan.json").write_text(json.dumps({
        **request, "caption_origin": caption_origin, "device": device,
        "duration": request["duration"], "stem_count": takes, "stem_track": track,
        "stem_generation": False, "stem_model": "acestep-v15-base",
    }, ensure_ascii=False), encoding="utf-8")
    progress.set(f"Generated {takes} independent {track.replace('_', ' ')} track take(s)")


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
    stem_generation = request.pop("stem_generation", False)
    legacy_stem_steps = request.pop("stem_steps", 32)
    stem_mode = request.pop("stem_mode", None)
    if stem_mode is None:
        stem_mode = "fast" if int(legacy_stem_steps) <= 16 else "quality"
    stem_steps, stem_guidance = stem_generation_settings(stem_mode)
    selected_track = request.pop("track_name", None)
    if extension and auto_plan and source:
        source = {**source, "lyrics": ""}
    if stem_generation:
        if extension or mode != "text2music":
            raise ValueError("Stem-native generation applies only to new music compositions.")
        if not 8 <= int(stem_steps) <= 100:
            raise ValueError("Base stem inference steps must be between 8 and 100")
        run_stem_generation(job, request, setting, takes, seed, stem_mode,
                            auto_plan, user_query, source, progress)
        return
    if mode in ("lego", "extract"):
        request["track_name"] = selected_track or ("drums" if mode == "lego" else "vocals")
        request["inference_steps"] = stem_steps
        request["guidance_scale"] = stem_guidance
        request["shift"] = 3.0
        run_source_track(job, request, setting, takes, seed, auto_plan, source, progress)
        return
    source_audio_path = source_audio_analysis_path(job, mode, extension)
    origin = plan_song(
        request, user_query, source, progress,
        source_audio_path=source_audio_path, precision_setting=setting,
    ) if auto_plan else "manual"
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
