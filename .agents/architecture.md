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

The embedded Python adapter runs from a separately installed, trusted ACE Step 1.5 environment. New compositions default to stem-native production: the local 0.6B planner creates the song caption, lyrics and metadata; Turbo renders a temporary arrangement guide; the adapter selects musical parts and invokes Base/Lego once per instrument using the full song description as `global_caption` and an instrument-specific instruction/caption. The guide is temporary and never becomes the finished song. The generated stem files are the deliverable assets. Each variation gets a distinct stem-group ID, and the Rust engine imports each stem as a synchronized, independently editable Editor track. Tracks are rendered sequentially and duration checked against their guide; failed or incomplete stem sets are rejected rather than replaced with the mixed guide.

The Base model is optional for ordinary stereo generation and required for stem generation and source Lego/Extract. Model loading is switched by checkpoint directory; the runtime releases a prior incompatible model and uses separate GPU profile-cache identities for Turbo and Base. Base tasks prefer CUDA and fall back to CPU FP32 for numerical or memory failures when Automatic precision is selected. The local runtime must expose ACE Step 1.5's `global_caption` parameter for Lego. Manual and AI composition settings both preserve the stem-generation flag; legacy project fields deserialize with defaults. The existing single-mix Turbo path remains available by disabling stem generation.

Existing recordings can use Base/Lego to generate a selected instrument or Base/Extract to isolate one. Generated stem assets retain their source group, instrument type, take index, model, and performance settings in the existing .muse recipe metadata. Conversational follow-ups can identify an instrument by name, rebuild the active arrangement from its available stems, and generate a replacement with Lego while preserving other instruments. Keep alternate stem takes muted for A/B comparison. Group-context renders honor existing mute states and omit the target instrument being regenerated.

Automatic text-to-music creation uses the local 0.6B planner on CPU: `create_sample` for text-to-music and `format_sample` for source transformations. Manual mode skips planning. Source transformation formatting receives only the request-derived target caption, never source captions or lyrics. A semantic constraint check preserves recognized genre, instrument, mood, structure, vocal and preservation requirements while allowing useful caption expansion; genre substitutions and unsupported vocal conflicts are rejected. A deterministic fallback retains the complete request if planning is unavailable or fails validation. Do not silently truncate long source requests or conflate target conditioning with source audio analysis. Source transformation formatting cannot change the source duration or task, and unknown tempo/key are not treated as measured properties. Preserve the user request separately from final conditioning. Record effective settings, actual rendered duration, per-take seed, model, precision and device; old recipes remain compatible. Historical unformatted captions remain compatible. Preserve the selected task mode. Full-song remix uses native cover with complete source audio and source duration, accepts 10–600 seconds subject to the installed runtime, and rejects unexpectedly shortened output. Style references remain separate with a 30-second conditioning excerpt. Extension uses native repaint with explicitly padded source audio, a 150 ms overlap and a nonnegative mask. Preserve the original asset and retained source samples outside repaint selections; reject silent or incomplete continuation. Extension length is 10–240 seconds and combined length at most 600 seconds. Launch the embedded adapter via a temporary script file, not inline command-line source, to avoid Windows error 206. A persistent Python worker handles one generation at a time; retain models only when memory allows, release them on idle or memory pressure and restart after cancellation or failure. Preserve the offline environment, model selection, source requirements, CPU fallback, CUDA offload and cancellation behavior. Legacy FP16 CUDA protects the final lyric MLP projection with temporary FP32 computation and casts only after normalization. Automatic Turbo recovery tries at most two later profiles per request, preserving parameters and failed seed: whole lyric encoder FP32 with FP16 resident weights on smaller GPUs or CUDA FP32 on GPUs with at least 12 GiB, then CPU FP32 if necessary. On CUDA OOM skip wider GPU attempts. If the optional projection guard cannot be installed for a newer checkpoint layout, keep native behavior. Inspect finite conditioning and diffusion boundaries on guarded runs and record native timings and peak CUDA allocation. Do not install packages, download weights or send audio to remote services without authorization.

## Build system

Rust 2024, eframe/egui 0.31.1, rodio and CPAL are the existing stack. Cargo.lock is retained. The Windows batch worker runs from a temporary snapshot because a Git update can replace the original scripts. Preserve fast-forward-only updates, tracked-change protection, dependency cache selection, incremental compilation, final exit status and a single default pause. `--no-pause` is for automation.
