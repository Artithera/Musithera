---
name: musithera-generation
description: Diagnose or modify local ACE Step 1.5 generation, planning, lyrics, cover and repaint modes, model configuration, cancellation, and inference errors.
---

# Musithera generation

1. Inspect `src/engine.rs`, `src/ace.py`, and the relevant project and Compose code. Confirm the upstream interface against the installed or documented ACE Step revision rather than inventing arguments.
2. Preserve the local Python adapter boundary, offline defaults, CPU planning and CUDA offload behavior unless a verified change requires otherwise.
3. Validate generation mode requirements, source audio, duration, and parameter bounds before invoking inference.
4. Preserve progress, cancellation, useful diagnostics, and generated audio when changing the pipeline.
5. Verify with representative generation modes when the engine and checkpoints are available. Otherwise run deterministic tests and explicitly identify model execution as unverified.
