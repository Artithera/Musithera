<div align="center">
<h3>Musithera</h3>

![Rust](https://img.shields.io/badge/Rust-18181b?style=flat-square&logo=rust&logoColor=white)
![Windows](https://img.shields.io/badge/Windows-18181b?style=flat-square&logo=windows&logoColor=white)

![Local AI](https://img.shields.io/badge/AI-Local-7c3aed?style=flat-square)
![CUDA](https://img.shields.io/badge/CUDA-76B900?style=flat-square&logo=nvidia&logoColor=white)
![ACE Step](https://img.shields.io/badge/ACE_Step-1.5-7c3aed?style=flat-square)

Musithera is a native Windows AI music creation application written in Rust. Describe a song, generate it locally, refine it through conversation, and edit or arrange the resulting audio in the integrated workstation. The application does not require an account, web server or API key.

</div>

<hr>
<img width="1920" height="1009" alt="Musithera_SCCjikooEn" src="https://github.com/user-attachments/assets/15e69c9d-9970-455d-8a70-29f04a5711de" />

https://github.com/user-attachments/assets/e16d2110-e30e-46d5-9d5a-09f461762d3d

## Workspaces

| Workspace | Purpose |
| --- | --- |
| **Home** | Centered music prompt and recent activity. Submitting starts a new chat in the current project. |
| **Chat** | Natural language song creation, local musical planning, reference audio, generation progress and follow-up prompts. |
| **Songs** | Browse generated tracks, search, favorite, preview, inspect, download, reuse or refine songs. |
| **Editor** | Record, import, arrange, trim, mix, process and export audio; sketch notes using the piano roll. |

## Build and run on Windows

Install a current stable Rust MSVC toolchain, Visual Studio C++ build tools, and Git if you want automatic updates. From the repository directory, run:

```bat
build-run.bat
```

This updates the local main branch, builds a release executable, and launches Musithera. Run `build.bat` to update and compile without launching. Both scripts keep the console open after success or failure by default; press a key to close it. A launch returns control to the build console without waiting for the application to exit.

| Command | Behavior |
| --- | --- |
| `build.bat` | Update and compile |
| `build-run.bat` | Update, compile and launch |
| `build.bat --no-pull` | Build the current checkout without updating |
| `build.bat --offline` | Skip Git updates and use only cached Cargo dependencies |
| `build.bat --online` | Allow Cargo network access |
| `build-run.bat --test` | Run release tests before building and launching |
| `build.bat --no-pause` | Return the exit code without waiting for input |
| `build.bat --help` | Show all supported flags |

Automatic updates use `git pull --ff-only origin main`. The scripts refuse to update a different branch or a checkout with modified tracked files. They reuse Cargo's existing build artifacts and prefer cached dependencies when available. To compile directly without the batch scripts:

```bat
cargo build --release --locked
```

Launch `target\release\musithera.exe`; you may pass a project or audio file as its first argument.

## Local AI engine

Audio editing and playback work without a model. To generate music, select **Set up engine** or **ACE Step 1.5 · Local** in the navigation area and choose a trusted [ACE Step 1.5](https://github.com/ACE-Music/ACE-Step-1.5) installation. Install Python dependencies and checkpoints using the upstream instructions. The adapter targets the upstream [Python inference interface](https://github.com/ACE-Music/ACE-Step-1.5/blob/main/docs/en/INFERENCE.md); its previously documented tested revision is `2e59c9d`.

The engine directory must contain:

```text
.venv/Scripts/python.exe
acestep/inference.py
checkpoints/acestep-v15-turbo/model.safetensors
checkpoints/acestep-v15-xl-turbo/config.json       # optional XL Turbo arrangement guide
checkpoints/acestep-v15-xl-turbo/model.safetensors # optional; no automatic download
checkpoints/acestep-v15-base/config.json           # required for Base model discovery
checkpoints/acestep-v15-base/model.safetensors   # required for stem generation and Base instrument tasks
checkpoints/Qwen3-Embedding-0.6B/model.safetensors
checkpoints/vae/diffusion_pytorch_model.safetensors
```

New compositions default to **Generate as stems**. The 0.6B planner is loaded fully onto CUDA in FP32 for composition planning, verified as GPU-resident, then explicitly unloaded before audio generation. Musithera next uses the optional XL Turbo checkpoint for its native eight-step, no-CFG arrangement guide when it is installed locally and CUDA FP16 mixed placement is viable. All guide variations are generated before XL Turbo is explicitly unloaded and VRAM reclamation is verified. If XL Turbo is absent or cannot sustain inference, Musithera logs the reason and regenerates the complete guide set with standard Turbo. Checkpoints are never downloaded automatically. The temporary guide is not imported as the finished song; only the independently generated Base/Lego instrument stems become synchronized Editor tracks. Each song variation receives its own stem group, and alternative variations are muted so the first arrangement can be auditioned without stacking every take. The internal instrument planner selects stems from the prompt, lyrics and vocal intent, while allowing requested instrumentation and exclusions to influence the selection.

Stem generation requires the optional Base checkpoint at `checkpoints/acestep-v15-base/model.safetensors` and its `config.json`. Base is loaded once and retained across sequential stems. Its FP32 decoder uses a contiguous CUDA prefix with a CPU suffix, targeting at most 7 GiB total VRAM while reserving headroom for activations and transient components. OOM recovery spills additional layers to system RAM and retries the same stem with the same seed. **Fast** mode uses 16 Base steps with guidance disabled; **Quality** uses 32 steps and guidance scale 7.0. Both retain FP32 Base weights and Shift 3.0. CPU thread count defaults to physical-core scale (capped at four) and can be overridden with `MUSITHERA_CPU_THREADS`. Per-guide and per-instrument encoder, diffusion, VAE, offload and total render times are recorded in `timings.txt`. **Generate as stems** can be turned off to use the original single-mix Turbo workflow. The Editor and existing project format remain compatible with older sessions. Song action menus and the audio attachment picker also expose Base/Lego instrument generation and Base/Extract separation for existing audio. These operations create independent tracks; Extract is not used to create the stems of newly generated songs.

Automatic text-to-music creation also uses the local planning checkpoint at `checkpoints/acestep-5Hz-lm-0.6B`. The planner turns a natural language request into a generation caption, lyrics and music metadata. Automatic Remix and Repaint first encode a centered 30-second excerpt of the original, unpadded source recording into ACE Step semantic audio codes, then use the planner's local `understand_music` path to identify its musical style. The same planner formats that audio-derived source identity together with the user's requested transformation into the final STYLE OF MUSIC caption. An explicit target genre overrides the source genre; otherwise the source genre is retained. Source lyrics and prior generation prompts are not used as substitutes for listening to the recording. The semantic constraint check preserves requested instrumentation, mood, structure and vocal constraints, and rejects genre substitutions. If the installed ACE Step runtime cannot encode or understand source audio, Musithera reports the failure and falls back to the complete request without inventing source properties. Choose **Manual** in creation Settings to generate without the planner.

Engine Settings offers Automatic, CUDA FP16, CUDA FP32 and CPU FP32. CUDA uses CPU offloading. On legacy CUDA, FP16 keeps resident model weights small while the final lyric encoder projection and residual run in FP32 until normalization (see upstream [PR #1352](https://github.com/ACE-Music/ACE-Step-1.5/pull/1352)). Automatic recovery can retry with the entire lyric encoder temporarily in FP32 on smaller GPUs, or CUDA FP32 on GPUs with at least 12 GiB, followed by CPU FP32 if necessary. Base/Lego uses a separate CUDA-to-CPU fallback. Recovery preserves the same conditioning and seed; CUDA OOM skips wider GPU attempts. Successful GPU inference profiles are cached locally per runtime, checkpoint and workload class in gpu-profiles.json; CPU is never learned as a permanent default. If a newer checkpoint layout cannot accept the local projection guard, use its installed native implementation rather than overwrite custom layers. Explicit precision modes do not silently switch devices. Full precision can require substantially more memory or time. Hardware and checkpoint compatibility affect generation speed and feasibility.

ACE Step Base/Lego produces one track per inference, so Musithera queues tracks sequentially. Independent stems are not guaranteed to be perfectly isolated, phase coherent or musically successful. The original guide is not delivered as a fallback stem set if Base generation fails; the task fails visibly rather than silently substituting a mixed song. Actual sound quality must be auditioned on the installed checkpoint and hardware. Fast mode is the default at 16 Base steps; Quality mode uses 32 steps and additional classifier-free guidance. More inference work does not guarantee a better sounding arrangement, so compare both modes on the rendered stems.

Engine discovery checks `MUSITHERA_ACE`, then the saved path in `%LOCALAPPDATA%\Musithera\engine.txt`, then the ACE-Step-1.5 directory beside the source checkout at build time. The application launches the selected installation's Python interpreter with offline Hugging Face and Transformers settings. It does not install packages or download models automatically.

## Performance

Song artwork is prepared in the background and cached locally. A persistent Python worker imports the ACE Step runtime ahead of generation when the engine is configured. The worker reuses loaded models when memory permits, releases them under memory pressure and after three minutes of inactivity, and restarts on cancellation or runtime errors. The planner runs in FP32; arrangement guide selection prefers the locally installed XL Turbo checkpoint and falls back to standard Turbo when necessary. Automatic source transformations include a source-audio understanding pass followed by caption formatting. The runtime reports CUDA capability, effective weight precision, active stability guard, real inference stages, first observed nonfinite conditioning/decoder boundary and CUDA peak allocation. It records native encoder, diffusion, VAE decode and offload timings when available. The latest runtime log is stored in `%LOCALAPPDATA%\\Musithera\\runtime.log`; the last failed worker log is retained separately as `last-failed-runtime.log`.

Timings are recorded in `%LOCALAPPDATA%\Musithera\performance.log` for runtime imports, planning, model loading, guide and stem rendering, audio import, startup artwork and project storage. Actual performance depends on hardware, memory, model initialization and generation settings.

## Interface

Musithera uses one charcoal and violet design system across Home, Chat, Songs, Editor and Settings. Home opens by default with the centered music composer and recent saved activity underneath. Submitting a Home prompt creates a new chat while preserving other conversation drafts. The shared sidebar contains expandable projects and their saved chats. Select a chat directly to open its project. Chat has a bottom composer, inline take cards, actual generation progress and a collapsible overview on wide windows. Now Playing is anchored at the bottom of the central workspace, between the sidebars, and expands when the right panel is hidden. The Editor retains its arrangement transport and shows the same song player for song previews. A shared song card across the interface shows artwork, duration, BPM and key when available, real audio waveforms, playback, seeking and an actions menu. Waveforms are derived from cached peaks; older inactive project catalogs show unavailable waveforms until the project is opened and saved. The Editor offers arrangement, piano roll, mixer and master views with an optional inspector. All editing remains local.

## Creating music

1. Open **Home** to start a new conversation or **Chat** to continue one, describe the music you want, and press the send button or Ctrl+Enter. Include genre, mood, instruments, vocals, structure, tempo and intended duration where useful.
2. Follow the Musithera response in the conversation. It displays a spinner, elapsed time and all distinct reported stages, including model loading, rendering, VAE decoding, numerical recovery and importing audio. Events belong to the originating chat turn and persist after completion; chat selection remains locked during an active generation. Cancel when needed. Errors appear in the conversation, and failed prompts remain available to edit or retry.
3. Preview generated audio, open **Songs** to browse your library, or choose **Refine** to continue a song's musical direction. Use **New session** to clear the creation draft without deleting existing audio.
4. Use **Settings → Manual** to control generation mode, instrumental/vocal settings, reference audio, duration, tempo, key, takes, seed, steps and shift directly.

AI creation uses a local language model to plan the musical description, lyrics, tempo, key and duration. Generation parameters guide the model but do not guarantee exact musical results. Song Details keeps the original request separate from the actual conditioning caption, distinguishes target tempo/key from measured audio properties, records target and rendered lengths and the inference device, and displays the actual per-take seed when reported. Automatic source transformations preserve known source vocal conditioning and avoid forcing imported songs to instrumental. Unknown BPM and key remain automatic unless explicitly requested. Remix captions combine a locally analyzed source-audio description with the user's musical direction and are validated against requested genres, instrument families, mood and preservation constraints. The source waveform remains the audio and structural conditioning for generation; musical style is inferred separately from a representative source excerpt using ACE Step's audio understanding path. Older songs retain their original recorded prompts; duplicate historical instructions are not presented as an independently inferred style. New request-derived fallback captions are identified as such and show the exact conditioning used. Manual captions are limited to 512 characters and lyrics to 4096 characters. New tracks support 10–240 seconds and one to four takes per request. Use the square **+** beside the prompt, select **Remix**, then **Import from computer** or choose a song from session audio. Remix passes the complete source song to ACE Step cover mode, matches its duration and formats the requested musical style without changing the task or source length. Sources of 10–600 seconds are accepted; actual runtime and hardware limits may be lower, and unexpectedly shortened results are rejected. Style reference is separate and uses the first 30 seconds for style conditioning; repaint remains a selected-range operation. **Extend song** in the song menu or audio attachment picker adds 10–240 seconds before or after a source, up to 600 seconds combined (hardware limits apply). Use a trimmed editor clip to choose a different starting boundary. Native repaint conditions the new region on the original padded waveform, while style analysis reads a separate unpadded copy; Musithera preserves the retained recording except for a 150 ms blend at the join and saves a separate extended take. Manual mode lets you enter continuation lyrics instead of repeating the source lyrics.

Playback continues when switching Home, Chat, Songs and Editor within a project. Opening a different project stops the current transport. Playback monitor volume is shared across workspaces, remembered in `%LOCALAPPDATA%\Musithera\volume.txt`, and independent of mixing and export gain.

## Editing audio

Import or drop audio files, or use **Rec** to record the Windows default input. The import picker supports WAV, MP3, OGG, FLAC, M4A, AAC and AIFF; actual decoding depends on the file and codec. Imported sources in Editor become tracks at the playhead.

- **Arrangement:** Seek, select regions, loop, move clips between tracks, trim, change source offset, adjust gain and fades, reverse, change playback speed and pitch. Hold Alt to bypass beat snapping.
- **Mixer:** Mute, solo, adjust channel level, pan, bass, treble, compression and echo. Watch master levels to avoid clipping.
- **Piano roll:** Enter notes, adjust length and octave, preview the sketch, export standard format 0 MIDI, or render it to the timeline.
- **Remix and repaint:** Remix accepts source audio between 10 and 600 seconds (subject to runtime memory limits); repaint accepts sources between 10 and 240 seconds. Repaint reconstructs a marked passage of at least half a second while retaining the source outside it. Editor alternatives are added muted for comparison.
- **Processing:** Repair isolated clicks, remove DC offset, normalize a copy, or split stereo into center and side signals. Center/side processing is not instrument or vocal stem separation.
- **Export:** Render the mix, marked range or individual tracks to stereo 24-bit WAV at 48 kHz. Track exports include channel settings but bypass mute, solo and master gain.

## Projects and recovery

Projects and their Chat conversations are saved automatically under `%LOCALAPPDATA%\Musithera\Projects`. The last active project is restored on startup. Create or switch projects from the navigation, rename them using their project menu, and manage saved conversations within expandable project folders. Deleting a session leaves its audio in Songs; inactive projects can be moved to the local Trash. Use **Save as** to export a portable `.muse` project and keep its adjacent `.media` directory with it. The project stores arrangement, media references, mixer state, generation settings and the piano roll sketch. Media is stored as float WAV with content hashes. Move both together to keep a portable project without needing the original imported files.

Autosave runs in the background after a short idle period and completes before closing or switching projects. Existing media files are reused rather than rewritten. Legacy recovery snapshots remain importable through **Project → Recover last session**. Interrupted requests are marked as interrupted on restore. Save portable copies for separate backups. Media and undo history can consume significant disk space and memory.

## Keyboard shortcuts

| Keys | Action |
| --- | --- |
| Ctrl+Enter | Submit a Chat prompt |
| Space | Play, pause or stop a preview |
| Home | Return to the start in Editor |
| S | Split selected clip |
| Ctrl+D | Duplicate selected clip after itself |
| Delete | Remove selected clip |
| Ctrl+Z / Ctrl+Y | Undo / redo |
| Ctrl+I | Import audio |
| Ctrl+S / Ctrl+Shift+S | Save / save as |

## Troubleshooting

| Issue | What to check |
| --- | --- |
| Update blocked by local modifications | Commit or stash your changes, or use `--no-pull`. Do not discard work just to update. |
| Build cannot find Cargo | Install the Rust MSVC toolchain and reopen the terminal. |
| Offline dependency cache incomplete | Use the default build or `--online` to permit dependency retrieval. |
| Engine not found | Select the ACE Step root containing its Python environment and required checkpoints. Check whether `MUSITHERA_ACE` overrides the saved path. |
| Planner checkpoint missing | Install the local 0.6B checkpoint or switch to Manual. |
| Generation stalls or runs out of memory | Observe the current stage, try a shorter duration or fewer takes, use CPU mode if appropriate, and inspect the reported error. |

## Limitations

Decoded media is held in memory. Individual sources are limited to 30 minutes and a session to one hour of source media. Recording stops at ten minutes. The piano roll contains one sketch of up to 16 bars in 4/4 and has two basic synthesized timbres. Playback speed changes pitch; separate grain-based pitch shifting can introduce artifacts. Master peaks above full scale clip.

Musithera does not currently host VST plugins, import MIDI, compensate recording latency or automatically isolate vocal stems. Model quality and exact adherence to instructions are not guaranteed.

## Architecture and development

Rust owns the native UI, shared state, project storage, audio rendering and playback. A small embedded Python adapter interfaces with the local ACE Step runtime.

```text
src/
  main.rs              Native app entry point
  studio.rs            Shared application state and background jobs
  studio/              Home, Chat, Songs, Editor UI, timeline and preferences
  project.rs           Project storage, assets and validation
  audio.rs             Audio rendering and playback
  notes.rs             Piano roll synthesis and MIDI export
  record.rs            Recording
  engine.rs            Local inference process integration
  ace.py               Embedded ACE Step adapter
  tests.rs             Shared regression tests
AGENTS.md              Agent entry point and approval workflow
.agents/               Flat workflow, architecture and design guidance
```

Development follows a two phase process: review and approve the implementation plan, then modify and verify the repository. See [AGENTS.md](AGENTS.md) for repository instructions.

```bat
cargo check --locked
cargo test --release --locked
cargo clippy --release --all-targets --locked -- -D warnings
```

Run `python -m unittest discover -s tests -p "test_ace*.py"` for mocked conditioning and recovery tests plus optional real PyTorch numerical tests (skipped if PyTorch is unavailable). The numerical tests use synthetic tensors, not ACE model weights or GPU inference.

The optional `cargo test --release --locked local_round_trip -- --ignored --nocapture` runs actual local generation, remix and reconstruction when the engine and checkpoints are available. It checks nonempty output and duration, not subjective musical quality.
