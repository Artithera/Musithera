"""Embedded entry point for the installed ACE Step 1.5 Python runtime."""
import time
STARTED = time.perf_counter()

import gc
import json
import math
import os
import queue
import re
import sys
import threading
import traceback
from pathlib import Path

import soundfile
import torch
from acestep.constants import TASK_INSTRUCTIONS
from acestep.handler import AceStepHandler
from acestep.inference import GenerationConfig, GenerationParams, generate_music


class Progress:
    def __init__(self, job):
        self.job = job
        self.previous = None
        self.started = time.perf_counter()

    def finish(self):
        if self.previous is not None:
            with (self.job / "timings.txt").open("a", encoding="utf-8") as f:
                f.write(f"{self.previous}\t{time.perf_counter() - self.started:.6f}\n")
            self.previous = None

    def set(self, message, timing=None):
        self.finish()
        self.previous = timing or message
        self.started = time.perf_counter()
        path = self.job / "progress"
        # A reader may have the previous file open on Windows. Retry replacement
        # briefly; the fallback still leaves the actual current phase visible.
        temp = self.job / "progress.tmp"
        temp.write_text(message, encoding="utf-8")
        for _ in range(3):
            try:
                os.replace(temp, path)
                return
            except PermissionError:
                time.sleep(0.01)
        path.write_text(message, encoding="utf-8")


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


def release_planner():
    global planner
    if planner is not None:
        current, planner = planner, None
        current.unload()
        del current
        gc.collect()


def release_audio():
    global audio_handler, audio_device
    audio_handler = None
    audio_device = None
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
    """Remove only explicit source-operation boilerplate, never musical constraints."""
    target = " ".join(query.split()).strip()
    target = re.sub(
        r"^(?:please\s+)?(?:remix|transform|convert|rework|reimagine)\s+"
        r"(?:(?:the|this|my|that|original|entire|whole|full|source|attached)\s+)*"
        r"(?:song|track|recording|audio|composition|piece)\s+(?:into|as|with)\s+",
        "", target, flags=re.I)
    if target != " ".join(query.split()).strip():
        target = re.sub(r"^an?\s+", "", target, flags=re.I)
    # Convert common preservation wording without removing the preservation itself.
    target = re.sub(r"(?<=\.\s)Preserve\s+", "Preserved ", target, flags=re.I)
    target = re.sub(r"\bwhile introducing\b", "with", target, flags=re.I)
    if target:
        target = target[0].upper() + target[1:]
    else:
        target = query.strip()
    if not target or len(target) > 512:
        raise ValueError("The complete remix or repaint direction must fit within 512 characters. Shorten the request without removing musical requirements.")
    return target


def style_tokens(text):
    """Conservative lexical check, not a claim of semantic understanding.

    Normalize only safe surface variations. Keep word order,
    negations, quantities and preservation/change verbs. Unknown additions,
    omissions and reordered requirements all trigger the request-derived fallback.
    """
    aliases = {"preserved": "preserve", "preserving": "preserve",
               "retained": "retain", "retaining": "retain",
               "melodies": "melody", "harmonies": "harmony",
               "synthesizers": "synthesizer", "synths": "synthesizer", "synth": "synthesizer",
               "rhythms": "rhythm", "drums": "drum", "vocals": "vocal"}
    # Keep punctuation that can change negation, numeric values, or grouping.
    words = re.findall(r"[^\W_]+(?:[#♯♭])?|[^\w\s]", text.casefold().strip().rstrip("."))
    return tuple(aliases.get(word, word) for word in words)


def faithful_target_caption(candidate, target):
    candidate = str(candidate or "").strip()
    if not candidate or len(candidate) > 512:
        return False
    # Reject added punctuation that may introduce ambiguity, multiple instructions,
    # or an alternative target. The accepted wording must preserve the ordered
    # content tokens rather than simply being different from the user request.
    return bool(style_tokens(target)) and style_tokens(candidate) == style_tokens(target)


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
        progress.set("Planner initialization failed; preserving requested target style")
        return "request_target"
    if not available:
        if mode == "text2music" or wants_lyrics:
            raise RuntimeError("This request requires the local ACE Step 0.6B LM checkpoint. Install it or use Manual settings.")
        progress.set("Planner unavailable; preserving requested target style")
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
        progress.set("Formatting requested target style")
        # format_sample takes a musical description, not a conversational
        # instruction prompt. Do not pass prior source captions or lyrics:
        # the source waveform already supplies audio conditioning.
        metadata = {"duration": request["duration"]}
        if tempo is not None:
            metadata["bpm"] = tempo
        if key:
            metadata["keyscale"] = key
        planner_lyrics = "[Instrumental]" if request["instrumental"] else ""
        try:
            result = format_sample(planner, target, planner_lyrics, user_metadata=metadata, temperature=0.2)
        except Exception:
            if wants_lyrics:
                raise
            progress.set("Planner formatting failed; preserving requested target style")
            return "request_target"
        candidate = str(getattr(result, "caption", "") or "").strip()
        accepted = result.success and faithful_target_caption(candidate, target)
        if not accepted:
            progress.set("Planner changed or omitted requested style; retaining target direction")
        # The request-derived target is always usable independently of the planner.
        # Never replace it with a speculative description of the source.
        request["caption"] = candidate if accepted else target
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


def validate_conditioning(request):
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
    maximum = 600 if request["task_type"] == "cover" else 240
    if not 10 <= request["duration"] <= maximum:
        raise ValueError(f"Invalid target duration for {request['task_type']}")
    for key in ("keyscale", "timesignature", "vocal_language"):
        value = str(request.get(key) or "").strip()
        request[key] = "" if value.lower() in ("none", "n/a", "auto", "unknown") and key != "vocal_language" else value
    if request["vocal_language"].lower() in ("", "none", "n/a", "auto"):
        request["vocal_language"] = "unknown"


def run(job, progress):
    global audio_handler, audio_device
    progress.set("Preparing generation request")
    request = json.loads((job / "request.json").read_text(encoding="utf-8"))
    cpu = request.pop("cpu") or not torch.cuda.is_available()
    takes = request.pop("takes")
    seed = request.pop("seed")
    mode = request["task_type"]
    auto_plan = request.pop("auto_plan", False)
    user_query = request.pop("user_query", "")
    source = request.pop("source_metadata", None)
    origin = plan_song(request, user_query, source, progress) if auto_plan else "manual"
    validate_conditioning(request)
    if mode != "text2music":
        request["src_audio"] = str(job / "source.wav")
    elif (job / "reference.wav").is_file():
        request["reference_audio"] = str(job / "reference.wav")
    device = "cpu" if cpu else "cuda"
    if not cpu:
        major, minor = torch.cuda.get_device_capability()
        progress.set(f"CUDA device capability {major}.{minor}")
    (job / "plan.json").write_text(json.dumps({
        **request, "caption_origin": origin, "device": device
    }, ensure_ascii=False), encoding="utf-8")
    if audio_handler is not None and audio_device != device:
        progress.set("Switching audio inference device")
        release_audio()
    if audio_handler is None:
        if planner is not None and memory()[1] < 6 * GIB:
            progress.set("Releasing planner before loading audio model")
            release_planner()
        progress.set("Loading local ACE Step audio generation model (" + ("CPU" if cpu else "CUDA with CPU offload") + ")")
        audio_handler = AceStepHandler()
        status, ready = audio_handler.initialize_service(
            project_root=os.getcwd(),
            config_path="acestep-v15-turbo",
            device=device,
            offload_to_cpu=not cpu,
            offload_dit_to_cpu=not cpu,
            use_flash_attention=False,
        )
        if not ready:
            raise RuntimeError(status)
        audio_device = device
    else:
        progress.set("Reusing warm ACE Step audio model")
    for i in range(takes):
        progress.set(str(i + 1), f"Rendering take {i + 1} of {takes}")
        params = GenerationParams(
            **request,
            seed=seed + i,
            instruction=TASK_INSTRUCTIONS[mode],
            thinking=False,
            use_cot_metas=False,
            use_cot_caption=False,
            use_cot_language=False,
            chunk_mask_mode="explicit" if mode == "repaint" else "auto",
        )
        config = GenerationConfig(batch_size=1, use_random_seed=False, seeds=[seed + i])
        result = generate_music(audio_handler, None, params, config)
        if not result.success or not result.audios:
            raise RuntimeError(result.error or result.status_message)
        audio = result.audios[0]
        progress.set(f"Saving rendered take {i + 1} of {takes}")
        tensor = audio["tensor"].detach().cpu().float()
        rate = int(audio["sample_rate"])
        if tensor.ndim != 2 or tensor.shape[0] not in (1, 2) or tensor.shape[1] == 0 or not 8000 <= rate <= 192000:
            raise RuntimeError("ACE Step returned invalid audio dimensions or sample rate")
        if not torch.isfinite(tensor).all().item():
            raise RuntimeError("ACE Step returned non-finite audio samples")
        if torch.max(torch.abs(tensor)).item() <= 0.0001:
            raise RuntimeError("ACE Step returned silent or near-silent audio")
        samples = tensor.numpy().T
        soundfile.write(str(job / f"{i}.wav"), samples, rate, subtype="PCM_24")
        actual_seed = audio.get("params", {}).get("seed")
        try:
            actual_seed = int(actual_seed)
            if not 0 <= actual_seed <= 2147483647:
                raise ValueError("Seed out of range")
        except (TypeError, ValueError, OverflowError):
            actual_seed = seed + i
        (job / f"{i}.json").write_text(json.dumps({"seed": actual_seed}), encoding="utf-8")
        del result, audio, samples, tensor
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
