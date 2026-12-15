# AGENTS.md

## Project

Musithera is a local Windows music creation application. Compose is the primary experience: a centered natural language composer, generation conversations, and a separate Songs library. The Editor is a secondary, fully functional audio workstation. Keep their visual language consistent without moving editor complexity onto the Compose home page.

## Repository map

- `src/main.rs`: native eframe application entry point.
- `src/studio.rs` and `src/studio/`: shared application state, Compose, library, Editor, timeline, and controls.
- `src/audio.rs`, `src/notes.rs`, `src/record.rs`: audio rendering, playback, notes, and recording.
- `src/project.rs`: portable .muse projects, media, validation, and recovery.
- `src/engine.rs`, `src/ace.py`: local ACE Step inference integration.
- `src/tests.rs`: core regression tests. Additional tests live alongside their implementations.
- `build.bat`, `build-run.bat`: Windows build and launch entry points.

## Engineering rules

- Inspect the current implementation and relevant tests before editing. Diagnose causes, not just symptoms.
- Preserve existing behavior and user work. Make coherent changes across affected views; avoid unrelated refactors and speculative features.
- Prefer Rust and existing dependencies. Keep Python confined to the local inference adapter. Do not introduce remote services, automatic model downloads, or new dependencies without a concrete need.
- Keep inference, long audio processing, and project I/O off the UI thread. Preserve cancellation, recovery, and error reporting.
- Keep app preferences separate from project content. Playback monitor volume must not affect the project mix, exports, undo history, or dirty state.
- Maintain the Compose visual design in the Editor, Songs, and settings. Avoid unnecessary controls, layout changes, and inconsistent styling.
- Preserve offline operation and portable project compatibility. Never expose private audio or credentials.

## Workflow

Read the applicable instructions before changing code. For work matching the following skills, read their SKILL.md and follow their workflow:

- UI, interaction, and visual consistency: `.agents/skills/musithera-ui/SKILL.md`
- Audio generation and engine integration: `.agents/skills/musithera-generation/SKILL.md`
- Regression testing, builds, and release verification: `.agents/skills/musithera-verification/SKILL.md`

Use the nearest applicable nested AGENTS.md if one exists. For nontrivial changes, identify affected components and acceptance criteria before implementation. Verify the actual result rather than assuming it works.

Run relevant tests and `cargo check --locked` before committing when the environment supports them; use `cargo test --locked` and `cargo build --release --locked` for broad changes. Use `build.bat --no-pull --test` on Windows to avoid updating the checkout mid-task. Do not claim tests, compilation, or runtime behavior were verified if they were not. Report blockers and remaining checks. Keep commits focused; do not force-push or trigger premature CI runs.
