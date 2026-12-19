# Architecture

## Source map

| Path | Responsibility |
| --- | --- |
| `src/main.rs` | Native eframe entry point and viewport |
| `src/studio.rs` | Shared Studio state, job lifecycle, playback, imports, project operations, undo and polling |
| `src/studio/create.rs` | Compose transcript and prompt, Songs, session navigation, generation settings and player |
| `src/studio/theme.rs`, `icons.rs` (under `src/studio/`) | Shared palette, widgets and vector glyphs |
| `src/studio/home.rs` | Centered Home composer and saved activity |
| `src/studio/music.rs` | Shared music cards, derived waveform metadata and action routing |
| `src/studio/panels.rs` | Editor layout, mixer, inspector and engine controls |
| `src/studio/timeline.rs`, `roll.rs`, `artwork.rs` (under `src/studio/`) | Timeline, piano roll and local artwork |
| `src/studio/preferences.rs` | Persistent playback monitor volume |
| `src/studio/storage.rs` | Managed project catalog, autosave, active project and Trash |
| `src/project.rs` | Project/recipe/asset/clip models, validation, decoding and portable media |
| `src/audio.rs`, `notes.rs`, `record.rs` | DSP, playback, note rendering and recording |
| `src/engine.rs`, `src/ace.py` | ACE Step process integration, local planning, inference and imported takes |
| `src/tests.rs` | Shared regression tests; module-local tests cover additional behaviors |
| `build.bat`, `build-run.bat` | Windows update, build and optional launch |

## State and persistence

Studio owns the live application and project state. Compose conversations and turns live in the existing .muse schema, with compatible defaults and a one-time migration from legacy recipe lineages. Managed projects are stored separately under the local Projects directory; portable Save as remains available. Share transcript snapshots with copy-on-write storage and preserve result indices when forgetting assets.

A project is a .muse file with adjacent .media content-addressed WAV files. Validate media IDs, bounds, indices and frame counts. Preserve data on failed saves and use atomic replacement for persisted preferences and project files. Managed projects autosave incrementally; legacy recovery remains importable. Local app preferences live in the directory returned by `engine::home()` (%LOCALAPPDATA%\\Musithera on Windows); engine.txt and volume.txt are independent of project state. Monitor volume is separate from mix gain and exports.

## Jobs, audio and inference

Long-running operations use background jobs, progress events, and completion events. Keep rendering and project I/O off the UI thread; use cancellation where applicable, handle disconnected workers, and retain meaningful errors. Do not let unrelated status changes overwrite important generation feedback. UI progress must describe observed stages, not fabricated estimates. Generation jobs own the originating chat/turn indices; keep chat mutation and project replacement locked while generating. Append distinct runtime phase descriptions to a JSONL stream and drain complete lines before handling job completion. The saved turn is the source of truth for both live and historical feedback, with conversation-specific scroll identity.

Audio uses stereo 48 kHz project frames and decoded source media, with limits in project.rs. Preserve sample accuracy, export precision, mix semantics, and source audio outside repaint selections. Avoid copying full audio buffers unnecessarily. Do not trade fidelity for speed without approval.

The embedded Python adapter runs from a separately installed, trusted ACE Step 1.5 environment. Automatic Compose uses the local 0.6B planner on CPU: create_sample for text-to-music and format_sample for source transformations. Manual mode skips planning. Source transformation formatting receives only the request-derived target caption, never the source caption or source lyrics. A semantic constraint check preserves recognized genre, instrument, mood, structure, vocal and preservation requirements while allowing useful caption expansion; genre substitutions and unsupported vocal conflicts are rejected. A deterministic mix-aware fallback retains the complete request if planning is unavailable or fails validation. Do not silently truncate long source requests or conflate target conditioning with source audio analysis. Source transformation formatting cannot change the source duration or task, and unknown tempo/key are not treated as measured properties. Preserve the user request separately from the final conditioning. Record effective settings, actual rendered duration, per-take seed and device; old recipes remain compatible. If the optional planner is unavailable or changes the requested direction, identify the request-derived target fallback honestly. Historical unformatted captions remain compatible. Preserve the selected task mode. Full-song remix uses native cover with complete source audio and source duration, accepts 10–600 seconds subject to the installed runtime, and rejects unexpectedly shortened output. Style references remain separate with a 30-second conditioning excerpt. Extension uses native repaint with explicitly padded source audio, a 150 ms overlap and a nonnegative mask. Preserve the original asset and retained source samples outside the join; reject silent or incomplete continuation. Extension length is 10–240 seconds and combined length at most 600 seconds. Launch the embedded adapter via a temporary script file, not inline command-line source, to avoid Windows error 206. A persistent Python worker handles one generation at a time; retain models only when memory allows, release them on idle or memory pressure and restart after cancellation or failure. Preserve the offline environment, model selection, source requirements, CPU fallback, CUDA offload and cancellation behavior. Legacy FP16 CUDA protects the final lyric MLP projection with temporary FP32 computation and casts only after normalization. Automatic recovery tries at most two later profiles per request, preserving parameters and failed seed: whole lyric encoder FP32 with FP16 resident weights on smaller GPUs or full CUDA FP32 at >=12 GiB, then CPU FP32. On CUDA OOM skip wider GPU profiles. Cache only successful finite CUDA audio inference profiles keyed by checkpoint/runtime/GPU/workload; invalidate on failure. If a new checkpoint layout cannot accept the tail guard, retain native behavior and report the missing guard. Inspect finite conditioning and diffusion boundaries on guarded runs and record native timings and peak CUDA allocation. Preserve CPU offloading for constrained GPUs; no fidelity or duration changes. Explicit modes are not silently changed. The local adapter sets dtype before checkpoint loading via the pinned handler hooks and checks the effective main weight precision; keep per-take device and dtype metadata. Retain failed runtime diagnostics locally. Validate audio dimensions, finite samples, non-silence and entire repaint coverage before accepting output. Verify dependency API compatibility before changing inference calls. Do not install packages, download weights or send audio to remote services without authorization.

## Build system

Rust 2024, eframe/egui 0.31.1, rodio and CPAL are the existing stack. Cargo.lock is retained. The Windows batch worker runs from a temporary snapshot because a Git update can replace the original scripts. Preserve fast-forward-only updates, tracked-change protection, dependency cache selection, incremental compilation, final exit status and a single default pause. `--no-pause` is for automation.
