# Musithera

Musithera is a Windows audio workstation written in Rust. The desktop app handles recording, arrangement, editing, playback, projects and export. Generation uses a separate local ACE Step 1.5 Turbo installation through a small embedded Python adapter. No web server, account or API key is required.

## Start

Launch `target\release\musithera.exe`. You can pass a project or audio file as the first argument. To build from source, install a current stable Rust MSVC toolchain and the Visual Studio C++ build tools, then run `build.bat` to update and compile, `build-run.bat` to update, compile and launch, or `cargo build --release --locked` to compile directly. By default, the batch script updates the local `main` branch using `git pull --ff-only origin main`, then checks the Rust toolchain and dependency cache and reuses Cargo's existing build artifacts. It refuses to update a different branch or a working tree with modified tracked files. Use `build.bat --no-pull` to build without updating Git, `build.bat --offline` to skip Git updates and use cached dependencies only, `build.bat --test --run` to test, build and launch, or `build.bat --help` for all options.

Audio editing works without a model. To enable generation, select **Set up engine** or **ACE Step 1.5** at the top right. Locate a trusted [ACE Step 1.5 installation](https://github.com/ACE-Music/ACE-Step-1.5) with its Python dependencies and local checkpoints. The adapter was tested with upstream revision `2e59c9d`. It uses the [Python inference interface](https://github.com/ACE-Music/ACE-Step-1.5/blob/main/docs/en/INFERENCE.md). The following files must be present.

```text
.venv/Scripts/python.exe
acestep/inference.py
checkpoints/acestep-v15-turbo/model.safetensors
checkpoints/Qwen3-Embedding-0.6B/model.safetensors
checkpoints/vae/diffusion_pytorch_model.safetensors
```

Musithera checks `MUSITHERA_ACE` first, then the folder saved in `%LOCALAPPDATA%\Musithera\engine.txt`, then the `ACE-Step-1.5` folder beside the source checkout at build time. The workstation runs the Python interpreter in that folder and imports its code. Projects cannot specify the interpreter. It sets Hugging Face and Transformers offline mode and requests CPU offloading on CUDA. Use **CPU only** if CUDA is unavailable or memory is constrained. The app does not install Python packages or download weights. Default AI creation additionally requires the ACE Step 5Hz language model in `checkpoints/acestep-5Hz-lm-0.6B`. It runs with the PyTorch CPU backend before audio generation so the planner and diffusion model do not compete for GPU memory. Install the checkpoint using the upstream ACE Step instructions if it is absent, or select Manual in creation Settings for direct generation.

## Make a session

1. On the **Compose** home page, type a natural language request in the centered composer and press the send button (or Ctrl+Enter). The local language model plans the musical description, lyrics, tempo, key and duration before the diffusion model renders audio. Generated songs appear in a conversation with a follow-up composer. The left navigation lists existing generation lineages as sessions; **New session** clears the creation draft without deleting songs or the arrangement. Open **Songs** for the searchable library, favorites and song details. Choose **Refine** on a song to continue from its musical description and lyrics. Choose **Manual** in **Settings** to set generation parameters yourself, including instrumental mode, reference audio, duration, tempo, key, takes, seed, diffusion steps and shift. The creation page shows planning, loading, take progress and cancellation. Playback volume is independent of the mix and WAV exports. The last monitor volume is restored on startup from `%LOCALAPPDATA%\Musithera\volume.txt`.
2. Use **Import**, drop audio files or choose **Rec** to record the Windows default input. Press the recording control again to finish. Each source becomes a track at the playhead. Use **Library** to preview takes, recall generation settings or insert another copy. Additional takes start muted.
3. Select **Piano roll** to enter notes on a sixteenth note grid. Drag horizontally to set length. Click a note to remove it. Change the octave to reach other pitches. **Preview** auditions the current sketch. **MIDI** saves a standard format 0 file. **Add to timeline** renders the sketch at the project tempo. The editable sketch remains in the session. Later changes require another render.
4. Click the ruler to seek or drag across it to mark a range. **Loop** repeats the range. Move clips between tracks, drag their edges inward to trim, or use the inspector for precise source offset, duration, gain, fades, reverse, playback speed and pitch. Hold Alt to bypass beat snapping. Changing tempo adjusts the grid, echo time, sketch and future generation. Existing audio keeps its timing.
5. Choose **Remix** to reinterpret a selected clip or **Repaint** to reconstruct the marked passage. Use a source between 10 and 240 seconds and mark at least half a second inside it. These operations use the edited clip before channel effects. Repaint keeps the source outside the selection and blends the edges inside it. Results appear muted alongside the original. Preview them in **Library** or switch the track mute buttons to compare.
6. The inspector can also repair isolated clicks, remove DC offset and normalize a copy, or split stereo into center and side signals. These operations add audible tracks. Mute the original when auditioning the processed mix. Center and side processing does not isolate individual instruments.
7. Use **M** for mute and **S** for solo. Select a channel for bass, treble, compression and echo. Watch the master meter and leave headroom. Export a full mix, marked range or individual tracks as stereo 24 bit WAV at 48 kHz. Track exports include channel settings, ignore mute and solo, and bypass master gain. Choose a fresh folder for track exports.

## Projects and recovery

Save the `.muse` file and keep the adjacent `.media` directory with it. The project holds edit decisions, generation settings, the sketch and mixer state. Media is stored as float WAV with content hashes. Moving both together preserves the project without the original files. The library can forget unused items. Existing files on disk remain untouched.

After three seconds without edits, a background worker writes a recovery snapshot and its media under `%LOCALAPPDATA%\Musithera`. Use **File** then **Recover last session** to open it. This is one shared snapshot. Save named projects to retain earlier versions. Recovery media and project media can consume substantial disk space.

## Shortcuts

| Keys | Action |
| --- | --- |
| Space | Play, pause or stop a preview |
| Home | Return to start |
| S | Split the selected clip at the playhead |
| Ctrl D | Duplicate after the selected clip |
| Delete | Remove the selected clip |
| Ctrl Z / Ctrl Y | Undo / redo |
| Ctrl I | Import audio |
| Ctrl S / Ctrl Shift S | Save / save as |

## Limits

The app holds decoded audio in memory. A source may contain up to 30 minutes and a session up to one hour of source media. Recording stops at ten minutes. Undo history may keep earlier audio in memory. The mixer uses the Windows default devices. The project contains one piano roll sketch of up to 16 bars in 4/4. Its synthesizer offers two basic timbres. Playback speed also changes pitch. The separate grain based pitch control can introduce artifacts. Master peaks above full scale clip.

The generation adapter uses the Turbo diffusion model with a separate optional planning language model in AI creation mode. Manual mode can run without the planning model. The controls guide generation and cannot guarantee exact musical timing, lyrics or key. Generation from a description supports 10 to 240 seconds per take. Available memory can limit long jobs. The app does not host VST plugins, import MIDI, compensate recording latency or provide automatic vocal stem extraction.

## Verification

Run `cargo test --release --locked` for local tests and `cargo clippy --release --all-targets --locked -- -D warnings` for lint checks. The optional `cargo test --release --locked local_round_trip -- --ignored --nocapture` invokes the installed ACE Step model three times. It checks generation, remixing and reconstruction for nonempty output and duration. It does not rate musical quality.
