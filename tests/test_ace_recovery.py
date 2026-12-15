import ast
import json
import sys
import tempfile
import threading
import time
import types
import unittest
from pathlib import Path

SOURCE = Path(__file__).resolve().parents[1] / "src" / "ace.py"
NAMES = {"Progress", "PrecisionHandler", "select_precision", "recovery_profiles",
         "ordered_profiles", "numerical_failure", "run"}
GIB = 1024 ** 3


class FakeHandler:
    def __init__(self):
        self.device = "cuda"
        self.dtype = "float16"

    def _load_main_model_from_checkpoint(self, *args, **kwargs):
        return self.dtype

    def _get_vae_dtype(self, *args, **kwargs):
        return "native"


class RecoveryTests(unittest.TestCase):
    def setUp(self):
        tree = ast.parse(SOURCE.read_text(encoding="utf-8"))
        subset = ast.Module(body=[node for node in tree.body
                                  if isinstance(node, (ast.FunctionDef, ast.ClassDef))
                                  and node.name in NAMES], type_ignores=[])
        self.vram = 8 * GIB
        self.cuda = types.SimpleNamespace(
            is_available=lambda: True, get_device_capability=lambda: (6, 1),
            current_device=lambda: 0,
            get_device_properties=lambda _: types.SimpleNamespace(total_memory=self.vram))
        self.loads, self.renders, self.releases = [], [], []
        self.errors = []
        self.cached = {}
        self.ns = dict(AceStepHandler=FakeHandler, GIB=GIB, json=json, sys=sys,
                       time=time, threading=threading,
                       torch=types.SimpleNamespace(cuda=self.cuda, float16="float16", float32="float32"),
                       validate_conditioning=lambda _: None,
                       plan_song=lambda *_: "planned",
                       memory=lambda: (32 * GIB, 16 * GIB),
                       release_planner=lambda: None,
                       release_audio=lambda: self.releases.append(True),
                       load_audio_model=self.load, render_take=self.render,
                       profile_key=lambda *_: "test-key", read_profiles=lambda: self.cached,
                       write_profile=self.save_profile)
        exec(compile(subset, str(SOURCE), "exec"), self.ns)

    def save_profile(self, key, profile):
        self.cached.pop(key, None)
        if profile:
            self.cached[key] = list(profile)

    def load(self, device, precision, progress, profile):
        self.loads.append((device, precision, profile))
        self.ns["audio_handler"] = types.SimpleNamespace(dtype=precision, musithera_applied_profile=profile)

    def render(self, job, request, mode, seed, index, takes, progress):
        self.renders.append((mode, seed, index, takes, dict(request)))
        if self.errors:
            error = self.errors.pop(0)
            if error:
                raise RuntimeError(error)

    def run_job(self, mode="auto", takes=2):
        with tempfile.TemporaryDirectory() as temp:
            job = Path(temp)
            payload = dict(precision=mode, takes=takes, seed=42, task_type="cover",
                           caption="Glitch hop with richer bass", duration=240, lyrics="test")
            (job / "request.json").write_text(json.dumps(payload), encoding="utf-8")
            progress = self.ns["Progress"](job)
            self.ns["run"](job, progress)
            progress.finish()
            return [json.loads(line) for line in (job / "progress.jsonl").read_text().splitlines()]

    def test_pascal_and_cpu_selection(self):
        select = self.ns["select_precision"]
        self.assertEqual(select("auto", True, (6, 1)), ("cuda", "float16"))
        self.assertEqual(select("auto", True, (8, 6)), ("cuda", "auto"))
        self.assertEqual(select("auto", False), ("cpu", "float32"))
        self.assertEqual(select("float32", True), ("cuda", "float32"))
        with self.assertRaises(RuntimeError):
            select("float16", False)

    def test_precision_hooks_before_checkpoint_load(self):
        handler = self.ns["PrecisionHandler"]("float32")
        self.assertEqual(handler._load_main_model_from_checkpoint(), "float32")
        self.assertEqual(handler._get_vae_dtype("cuda"), "float32")
        handler = self.ns["PrecisionHandler"]("float16")
        self.assertEqual(handler._load_main_model_from_checkpoint(), "float16")
        self.assertEqual(handler._get_vae_dtype("cpu"), "float32")
        self.assertEqual(handler._get_vae_dtype("cuda"), "float16")
        self.assertEqual(self.ns["PrecisionHandler"]("auto")._get_vae_dtype(), "native")

    def test_gpu_recovery_preserves_failed_take_and_conditioning(self):
        self.errors = [None, "Generation produced NaN or Inf latents"]
        events = self.run_job()
        self.assertEqual(self.loads, [("cuda", "float16", "lyric-tail"), ("cuda", "float16", "lyric-tail"),
                                      ("cuda", "float16", "lyric-full")])
        self.assertEqual(len(self.releases), 1)
        self.assertEqual([x[1] for x in self.renders], [42, 43, 43])
        self.assertEqual(self.renders[1], self.renders[2])
        self.assertEqual(self.renders[2][-1]["duration"], 240)
        self.assertIn("Retrying same take and seed: CUDA FLOAT16 (lyric-full)", events)
        self.assertIn("Recovered generation successfully", events)
        self.assertEqual(self.cached["test-key"], ["cuda", "float16", "lyric-full"])
        self.loads.clear()
        self.renders.clear()
        self.run_job(takes=1)
        self.assertEqual(self.loads, [("cuda", "float16", "lyric-full")])

    def test_cpu_only_after_two_failed_gpu_profiles(self):
        self.errors = ["NaN or Inf latents", "Non-finite tensor at lyric encoder"]
        self.run_job(takes=1)
        self.assertEqual(self.loads, [("cuda", "float16", "lyric-tail"), ("cuda", "float16", "lyric-full"),
                                      ("cpu", "float32", "native")])
        self.assertEqual(len(self.releases), 2)
        self.assertFalse(self.cached)
        self.assertEqual(self.renders[0], self.renders[2])

    def test_large_gpu_uses_cuda_fp32(self):
        self.vram = 16 * GIB
        self.errors = ["NaN or Inf latents"]
        self.run_job(takes=1)
        self.assertEqual(self.loads, [("cuda", "float16", "lyric-tail"), ("cuda", "float32", "native")])

    def test_recovery_is_bounded(self):
        self.errors = ["NaN or Inf latents"] * 3
        with self.assertRaisesRegex(RuntimeError, "NaN"):
            self.run_job(takes=1)
        self.assertEqual(len(self.renders), 3)
        self.assertEqual(len(self.loads), 3)

    def test_cuda_oom_skips_wider_guard(self):
        self.errors = ["CUDA out of memory"]
        self.run_job(takes=1)
        self.assertEqual(self.loads, [("cuda", "float16", "lyric-tail"), ("cpu", "float32", "native")])

    def test_explicit_precision_does_not_switch(self):
        self.errors = ["NaN or Inf latents"]
        with self.assertRaisesRegex(RuntimeError, "NaN"):
            self.run_job(mode="float16")
        self.assertEqual(self.loads, [("cuda", "float16", "lyric-tail")])

    def test_non_numeric_failure_does_not_retry(self):
        self.errors = ["Checkpoint file missing"]
        with self.assertRaisesRegex(RuntimeError, "Checkpoint"):
            self.run_job()
        self.assertEqual(len(self.loads), 1)
        self.assertFalse(self.releases)

    def test_invalid_cache_cannot_select_cpu(self):
        self.cached["test-key"] = ["cpu", "float32", "native"]
        self.run_job(takes=1)
        self.assertEqual(self.loads, [("cuda", "float16", "lyric-tail")])

    def test_stage_stream_preserves_rapid_events_without_fake_percentages(self):
        with tempfile.TemporaryDirectory() as temp:
            job = Path(temp)
            progress = self.ns["Progress"](job)
            progress.set("Preparing")
            progress.model_stage(0.52, desc="Rendering")
            progress.model_stage(0.68, desc="Rendering")
            progress.model_stage(0.8, desc="Decoding audio")
            progress.finish()
            self.assertEqual([json.loads(line) for line in
                              (job / "progress.jsonl").read_text().splitlines()],
                             ["Preparing", "Rendering", "Decoding audio"])
            self.assertEqual(len((job / "timings.txt").read_text().splitlines()), 3)


if __name__ == "__main__":
    unittest.main()
