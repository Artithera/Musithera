"""Numerical regression tests using small real torch tensors, not ACE checkpoints."""
import ast
import types
import unittest
from pathlib import Path

try:
    import torch
except ImportError:
    torch = None

SOURCE = Path(__file__).resolve().parents[1] / "src" / "ace.py"
NAMES = {"check_finite", "SafeLyricProjection", "normalize_lyric_output",
         "install_lyric_profile", "install_finite_boundaries"}


@unittest.skipIf(torch is None, "PyTorch is not installed")
class LyricPrecisionTests(unittest.TestCase):
    def setUp(self):
        tree = ast.parse(SOURCE.read_text(encoding="utf-8"))
        subset = ast.Module(body=[node for node in tree.body
                                  if isinstance(node, (ast.FunctionDef, ast.ClassDef))
                                  and node.name in NAMES], type_ignores=[])
        self.ns = {"torch": torch}
        exec(compile(subset, str(SOURCE), "exec"), self.ns)

    def model(self, early=False):
        class RMSNorm(torch.nn.Module):
            def __init__(self):
                super().__init__()
                self.weight = torch.nn.Parameter(torch.ones(2))

            def forward(self, x):
                dtype = x.dtype
                x = x.float()
                return (x * torch.rsqrt(x.square().mean(-1, keepdim=True) + 1e-6)).to(dtype) * self.weight

        class Layer(torch.nn.Module):
            def __init__(self, scale):
                super().__init__()
                self.mlp = torch.nn.Module()
                self.mlp.down_proj = torch.nn.Linear(2, 2, bias=False)
                with torch.no_grad():
                    self.mlp.down_proj.weight.fill_(scale)

            def forward(self, x):
                return x + self.mlp.down_proj(x)

        class AceStepLyricEncoder(torch.nn.Module):
            def __init__(self):
                super().__init__()
                self.layers = torch.nn.ModuleList([Layer(1000 if early else 1), Layer(1000)])
                self.norm = RMSNorm()
                self.config = types.SimpleNamespace(num_hidden_layers=2)

            def forward(self, inputs_embeds, attention_mask=None):
                assert attention_mask.dtype == torch.long
                x = inputs_embeds
                for layer in self.layers[:self.config.num_hidden_layers]:
                    x = layer(x)
                return types.SimpleNamespace(last_hidden_state=self.norm(x))

        model = torch.nn.Module()
        model.encoder = torch.nn.Module()
        model.encoder.lyric_encoder = AceStepLyricEncoder()
        return model.eval()

    def encode(self, model, dtype):
        return model.encoder.lyric_encoder(torch.full((1, 3, 2), 100., dtype=dtype),
                                         attention_mask=torch.ones((1, 3), dtype=torch.long)).last_hidden_state

    def test_tail_projection_prevents_actual_overflow(self):
        model = self.model()
        with torch.no_grad():
            reference = self.encode(model, torch.float32)
            model.half()
            self.assertFalse(torch.isfinite(self.encode(model, torch.float16)).all())
            self.assertTrue(self.ns["install_lyric_profile"](model, "lyric-tail"))
            output = self.encode(model, torch.float16)
        self.assertTrue(torch.isfinite(output).all())
        self.assertEqual(output.dtype, torch.float16)
        self.assertTrue(torch.allclose(output.float(), reference, atol=0.01))
        self.assertEqual(model.encoder.lyric_encoder.layers[-1].mlp.down_proj.weight.dtype, torch.float16)

    def test_full_encoder_guard_handles_earlier_overflow_and_restores_dtype(self):
        model = self.model(early=True)
        with torch.no_grad():
            reference = self.encode(model, torch.float32)
            model.half()
            self.assertTrue(self.ns["install_lyric_profile"](model, "lyric-full"))
            output = self.encode(model, torch.float16)
        self.assertTrue(torch.isfinite(output).all())
        self.assertTrue(torch.allclose(output.float(), reference, atol=0.01))
        self.assertEqual(output.dtype, torch.float16)
        self.assertTrue(all(p.dtype == torch.float16 for p in model.parameters()))

    def test_guards_survive_dtype_transfer_and_are_idempotent(self):
        model = self.model().half()
        install = self.ns["install_lyric_profile"]
        self.assertTrue(install(model, "lyric-tail"))
        self.assertTrue(install(model, "lyric-tail"))
        self.assertFalse(install(model, "lyric-full"))
        self.assertEqual(len(model.encoder.lyric_encoder.norm._forward_hooks), 1)
        model.float().half()
        with torch.no_grad():
            self.assertTrue(torch.isfinite(self.encode(model, torch.float16)).all())

    def test_unknown_model_does_not_get_patched(self):
        self.assertFalse(self.ns["install_lyric_profile"](torch.nn.Linear(2, 2), "lyric-tail"))
        model = self.model()
        class OtherLinear(torch.nn.Linear):
            pass
        model.encoder.lyric_encoder.layers[-1].mlp.down_proj = OtherLinear(2, 2)
        self.assertFalse(self.ns["install_lyric_profile"](model, "lyric-tail"))

    def test_boundary_check_identifies_first_observed_failure(self):
        with self.assertRaisesRegex(RuntimeError, "Non-finite tensor at lyric encoder"):
            self.ns["check_finite"](torch.tensor([float("inf")]), "lyric encoder")
        self.assertEqual(self.ns["check_finite"](torch.tensor([1], dtype=torch.long), "mask").item(), 1)

    def test_full_encoder_restores_dtype_after_exception(self):
        model = self.model().half()
        self.assertTrue(self.ns["install_lyric_profile"](model, "lyric-full"))
        with self.assertRaises(AssertionError):
            model.encoder.lyric_encoder(torch.ones(1, 2, 2, dtype=torch.float16),
                                       attention_mask=torch.ones(1, 2, dtype=torch.float16))
        self.assertTrue(all(p.dtype == torch.float16 for p in model.parameters()))


if __name__ == "__main__":
    unittest.main()
