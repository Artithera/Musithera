# Architecture

## Source map

| Path | Responsibility |
| --- | --- |
| `src/main.rs` | Native eframe entry point and viewport |
| `src/studio.rs` | Shared Studio state, job lifecycle, playback, imports, project operations, undo and polling |
| `src/studio/create.rs` | Compose transcript and prompt, Songs, session navigation, generation settings and player |
| `src/studio/panels.rs` | Shared visual tokens, Editor layout, mixer, inspector and engine controls |
| `src/studio/timeline.rs`, `roll.rs`, `artwork.rs` (under `src/studio/`) | Timeline, piano roll and local artwork |
| `src/studio/preferences.rs` | Persistent playback monitor volume |
| `src/project.rs` | Project/recipe/asset/clip models, validation, decoding and portable media |
| `src/audio.rs`, `notes.rs`, `record.rs` | DSP, playback, note rendering and recording |
| `src/engine.rs`, `src/ace.py` | ACE Step process integration, local planning, inference and imported takes |
| `src/tests.rs` | Shared regression tests; module-local tests cover additional behaviors |
| `build.bat`, `build-run.bat` | Windows update, build and optional launch |

## State and persistence

Studio owns the live application and project state. Compose builds conversation lineages from generated assets and recipe parent IDs. Do not introduce a parallel session store or silently change project schemas. If a schema change is approved, support existing projects through explicit migration or compatible defaults and regression tests.

A project is a .muse file with adjacent .media content-addressed WAV files. Validate media IDs, bounds, indices and frame counts. Preserve data on failed saves and use atomic replacement for persisted preferences and project files. Recovery uses the shared local snapshot. Local app preferences live in the directory returned by `engine::home()` (%LOCALAPPDATA%\\Musithera on Windows); engine.txt and volume.txt are independent of project state. Monitor volume is separate from mix gain and exports.

## Jobs, audio and inference

Long-running operations use background jobs, progress events, and completion events. Keep rendering and project I/O off the UI thread; use cancellation where applicable, handle disconnected workers, and retain meaningful errors. Do not let unrelated status changes overwrite important generation feedback. UI progress must describe observed stages, not fabricated estimates.

Audio uses stereo 48 kHz project frames and decoded source media, with limits in project.rs. Preserve sample accuracy, export precision, mix semantics, and source audio outside repaint selections. Avoid copying full audio buffers unnecessarily. Do not trade fidelity for speed without approval.

The embedded Python adapter runs from a separately installed, trusted ACE Step 1.5 environment. Automatic Compose uses the local 0.6B planning model on CPU before Turbo audio generation; manual mode skips planning. Preserve the offline environment, model selection, source requirements, CPU fallback, CUDA offload and cancellation behavior. Verify dependency API compatibility before changing inference calls. Do not install packages, download weights or send audio to remote services without authorization.

## Build system

Rust 2024, eframe/egui 0.31.1, rodio and CPAL are the existing stack. Cargo.lock is retained. The Windows batch worker runs from a temporary snapshot because a Git update can replace the original scripts. Preserve fast-forward-only updates, tracked-change protection, dependency cache selection, incremental compilation, final exit status and a single default pause. `--no-pause` is for automation.
