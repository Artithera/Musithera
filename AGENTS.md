# AGENTS.md

## Authority and workflow

Musithera is maintained through a two phase workflow. The user's latest explicit instructions take precedence over repository guidance.

1. **Plan:** Understand the request, inspect the relevant source read-only when useful, identify the root cause or requirements, and propose a focused plan with affected components, tradeoffs and verification. Distinguish facts from hypotheses. Do not modify files, create commits, or change remote state until the user approves.
2. **Implement:** Once approved, execute the approved scope using the GitHub connector or the available repository checkout. Follow the supporting instructions below, review the actual diff, verify what the environment permits, and report results. Do not substitute a prompt for repository work when direct access is available. If new evidence requires a material change of scope, return to planning before making that change.

An approval with edits authorizes only the amended plan. Do not ask for repeated approval for routine implementation details within scope. Do not modify unrelated features.

## Product direction

Musithera is a native, local-first Windows AI music creation application written in Rust. Home is the dashboard, Chat is the primary music creation experience, Songs is the library, and Editor is the audio workstation. Follow the approved charcoal and violet visual references through the shared theme. Keep existing editing capabilities while making music creation simple and visually coherent. No web server or account is required.

## Load relevant context

Read the following flat documents according to the task. They are repository guidance, not auto-discovered Codex skills.

- [.agents/workflow.md](.agents/workflow.md): approval, investigation, implementation, commits, verification and reporting. Read for every implementation task.
- [.agents/architecture.md](.agents/architecture.md): source map, application state, persistence, audio and inference invariants. Read for application code or build changes.
- [.agents/design.md](.agents/design.md): Home, Chat, Songs, Editor, interaction and progress feedback conventions. Read for UI or UX changes.

Inspect the current branch and actual source before changing code. Treat documentation as orientation, not proof of the current implementation. Follow any more specific nested AGENTS.md when present.

## Non-negotiable engineering rules

- Correctness and verified behavior take priority over speed, minimal line counts, or completing a task at all costs. Diagnose root causes instead of accumulating speculative patches.
- Preserve existing user work and project compatibility. Never reset, discard, force-push or overwrite unrelated changes.
- Prefer existing Rust dependencies and native egui components; keep Python confined to the local ACE Step adapter. Do not add remote services, automatic downloads, or dependencies without justification.
- Keep long-running work off the UI thread, preserve cancellation and diagnostics, and avoid fake progress. Separate app preferences from project and export state.
- Do not claim a build, test, model run, visual check, or successful push without evidence. Report exact blockers and residual risks. Never trigger CI prematurely or promise later work.
- Keep README documentation consistent with implemented behavior; do not advertise hypothetical features.
