# Development workflow

## Phase 1: Planning

Translate the request into explicit acceptance criteria. Identify what is reported versus what has been verified. When repository access is available, read the latest relevant files and existing tests without changing remote state. For bug reports, trace the failure from the visible symptom through the state and execution path. Form competing explanations when the cause is uncertain; reproduce with a minimal case if practical.

Present the intended behavior, likely root cause, affected files, approach, compatibility risks, and verification. State assumptions explicitly. End ChatGPT planning responses with an Approve button that submits an approval message when interactive response controls are available, with ordinary text approval as a fallback. Do not edit until the user approves; apply any amendments to the plan first. A routine implementation decision that fits the approved scope is not a new approval gate.

## Phase 2: Implementation

- Read the current HEAD and applicable instructions, including the approved plan. Check for changes since planning. On a local checkout, inspect Git status and do not touch unrelated changes.
- Inspect definitions and call sites, including failure and cancellation paths. Do not invent API parameters or assume a feature exists. Verify upstream APIs against the relevant dependency or installed model revision when needed.
- Implement a coherent fix across affected components. Reuse existing abstractions where appropriate. Prefer simple, maintainable code over speculative infrastructure. Do not reformat unrelated files.
- Add focused regression tests where meaningful. For performance work, measure the bottleneck and preserve audio quality and UI responsiveness.
- Review the complete intended diff before publishing. If a material deviation from the approved plan becomes necessary, explain the evidence and obtain approval first.

## Verification

Choose checks based on the affected behavior. For Rust code, run targeted tests and `cargo check --locked` when a compatible toolchain and dependencies are available. For broad changes, run `cargo test --locked` and `cargo build --release --locked`. On Windows, `build.bat --no-pull --test --no-pause` tests and builds without updating the checkout or blocking on input. Clippy can identify lint regressions; distinguish pre-existing warnings from new ones.

For batch changes, examine success, failure, help, update, no-pull, offline, --no-pause and wrapper paths; preserve exit codes and the snapshot-worker design. Execute in cmd.exe on Windows when possible. For UI changes, test long text, the minimum supported window, busy states, normal interactions and errors. For generation, use deterministic tests first; only run the optional local model test when checkpoints and sufficient resources are available.

If the environment lacks a Windows runtime, compiler, dependencies or model, perform available static checks and explicitly report what remains unverified. A source review is not a passing test or successful build.

## Publishing

When the approved task includes repository implementation, use the authorized repository tool and commit only intended changes. Default destination is the current `main` branch unless the user requests another branch. Fetch the latest HEAD, use a non-forced update with an expected-head check where supported, and stop on conflicts rather than overwriting concurrent work. Verify the resulting branch head and changed files after publication.

Report the concrete changes, commit link, tests actually executed and any blockers or decisions that need user verification. Give the appropriate local update/build command. Do not claim future work or background activity.
