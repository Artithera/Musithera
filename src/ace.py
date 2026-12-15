"""Embedded entry point for the installed ACE Step 1.5 Python runtime."""
import json
import os
import sys
from pathlib import Path

import soundfile
import torch
from acestep.constants import TASK_INSTRUCTIONS
from acestep.handler import AceStepHandler
from acestep.inference import GenerationConfig, GenerationParams, generate_music


def run(job):
    request = json.loads((job / "request.json").read_text(encoding="utf-8"))
    cpu = request.pop("cpu") or not torch.cuda.is_available()
    takes = request.pop("takes")
    seed = request.pop("seed")
    mode = request["task_type"]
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
        samples = audio["tensor"].detach().cpu().float().numpy().T
        soundfile.write(str(job / f"{i}.wav"), samples, audio["sample_rate"], subtype="PCM_24")
        del result, audio, samples


if __name__ == "__main__":
    run(Path(sys.argv[1]))
