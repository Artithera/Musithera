"""Embedded entry point for the installed ACE Step 1.5 Python runtime."""
import time
STARTED = time.perf_counter()

import gc
import json
import math
import os
import queue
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


def plan_song(job, request, user_query, progress):
    from acestep.inference import create_sample
    from acestep.llm_inference import LLMHandler

    checkpoints = Path.cwd() / "checkpoints"
    model = "acestep-5Hz-lm-0.6B"
    if not (checkpoints / model / "config.json").is_file():
        raise RuntimeError("Automatic creation requires the local ACE Step 0.6B LM checkpoint. Install it or use manual mode in Advanced settings.")
    global planner
    if audio_handler is not None and memory()[1] < 6 * GIB:
        progress.set("Releasing audio model to make room for planning")
        release_audio()
    if planner is None:
        progress.set("Loading local song planning model on CPU")
        lm = LLMHandler()
        status, ready = lm.initialize(
            checkpoint_dir=str(checkpoints), lm_model_path=model,
            backend="pt", device="cpu", dtype=torch.float32,
        )
        if not ready:
            raise RuntimeError(status)
        planner = lm
    else:
        progress.set("Reusing local song planning model")
    try:
        query = request["caption"]
        lower = (user_query or query).lower()
        instrumental = any(word in lower for word in ("instrumental", "no vocals", "without vocals", "no singing"))
        progress.set("Planning musical description, lyrics, tempo and duration")
        result = create_sample(planner, query, instrumental=instrumental)
        if not result.success or not result.caption.strip():
            raise RuntimeError(result.error or result.status_message or "Song planning returned no caption")
        lyrics = result.lyrics or ""
        instrumental = instrumental or result.instrumental or not lyrics.strip() or lyrics.strip().lower() == "[instrumental]"
        request.update(
            caption=result.caption[:512],
            lyrics="[Instrumental]" if instrumental else lyrics[:4096],
            instrumental=bool(instrumental),
            bpm=max(30, min(300, int(result.bpm or request["bpm"]))),
            keyscale=result.keyscale or "",
            vocal_language=result.language or "unknown",
            timesignature=result.timesignature or "",
        )
        if result.duration is not None and math.isfinite(result.duration):
            request["duration"] = max(10, min(240, round(result.duration)))
        (job / "plan.json").write_text(json.dumps(request, ensure_ascii=False), encoding="utf-8")
    finally:
        total, available = memory()
        if total < 24 * GIB or available < 6 * GIB:
            progress.set("Releasing song planning model")
            release_planner()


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
    if auto_plan and mode == "text2music":
        plan_song(job, request, user_query, progress)
    if mode != "text2music":
        request["src_audio"] = str(job / "source.wav")
    elif (job / "reference.wav").is_file():
        request["reference_audio"] = str(job / "reference.wav")
    device = "cpu" if cpu else "cuda"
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
        samples = audio["tensor"].detach().cpu().float().numpy().T
        soundfile.write(str(job / f"{i}.wav"), samples, audio["sample_rate"], subtype="PCM_24")
        del result, audio, samples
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
            result = {"success": False, "error": str(exc)[:1200]}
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
