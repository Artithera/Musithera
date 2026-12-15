"""Embedded entry point for the installed ACE Step 1.5 Python runtime."""
import json
import math
import os
import sys
from pathlib import Path

import soundfile
import torch
from acestep.constants import TASK_INSTRUCTIONS
from acestep.handler import AceStepHandler
from acestep.inference import GenerationConfig, GenerationParams, generate_music


def plan_song(job, request, user_query):
    from acestep.inference import create_sample
    from acestep.llm_inference import LLMHandler

    checkpoints = Path.cwd() / "checkpoints"
    model = "acestep-5Hz-lm-0.6B"
    if not (checkpoints / model / "config.json").is_file():
        raise RuntimeError("Automatic creation requires the local ACE Step 0.6B LM checkpoint. Install it or use manual mode in Advanced settings.")
    (job / "progress").write_text("Loading local song planning model on CPU", encoding="utf-8")
    lm = LLMHandler()
    try:
        status, ready = lm.initialize(
            checkpoint_dir=str(checkpoints), lm_model_path=model,
            backend="pt", device="cpu", dtype=torch.float32,
        )
        if not ready:
            raise RuntimeError(status)
        query = request["caption"]
        lower = (user_query or query).lower()
        instrumental = any(word in lower for word in ("instrumental", "no vocals", "without vocals", "no singing"))
        (job / "progress").write_text("Planning musical description, lyrics, tempo and duration", encoding="utf-8")
        result = create_sample(lm, query, instrumental=instrumental)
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
        (job / "progress").write_text("Releasing song planning model", encoding="utf-8")
        lm.unload()


def run(job):
    request = json.loads((job / "request.json").read_text(encoding="utf-8"))
    cpu = request.pop("cpu") or not torch.cuda.is_available()
    takes = request.pop("takes")
    seed = request.pop("seed")
    mode = request["task_type"]
    auto_plan = request.pop("auto_plan", False)
    user_query = request.pop("user_query", "")
    if auto_plan and mode == "text2music":
        plan_song(job, request, user_query)
    (job / "progress").write_text("Loading local ACE Step audio generation model (" + ("CPU" if cpu else "CUDA with CPU offload") + ")", encoding="utf-8")
    if mode != "text2music":
        request["src_audio"] = str(job / "source.wav")
    elif (job / "reference.wav").is_file():
        request["reference_audio"] = str(job / "reference.wav")
    handler = AceStepHandler()
    status, ready = handler.initialize_service(
        project_root=os.getcwd(),
        config_path="acestep-v15-turbo",
        device="cpu" if cpu else "cuda",
        offload_to_cpu=not cpu,
        offload_dit_to_cpu=not cpu,
        use_flash_attention=False,
    )
    if not ready:
        raise RuntimeError(status)
    for i in range(takes):
        (job / "progress").write_text(str(i + 1), encoding="ascii")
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
        result = generate_music(handler, None, params, config)
        if not result.success or not result.audios:
            raise RuntimeError(result.error or result.status_message)
        audio = result.audios[0]
        (job / "progress").write_text(f"Saving rendered take {i + 1} of {takes}", encoding="utf-8")
        samples = audio["tensor"].detach().cpu().float().numpy().T
        soundfile.write(str(job / f"{i}.wav"), samples, audio["sample_rate"], subtype="PCM_24")
        del result, audio, samples


if __name__ == "__main__":
    run(Path(sys.argv[1]))
