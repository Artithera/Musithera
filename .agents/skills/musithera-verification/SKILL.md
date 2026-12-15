---
name: musithera-verification
description: Verify Rust changes, investigate regressions, run tests and Windows builds, review diffs, and prepare reliable Musithera commits without changing unrelated behavior.
---

# Musithera verification

1. Check Git status and inspect the relevant implementation and existing tests. Never discard user changes.
2. Reproduce the issue where possible and add focused regression coverage. Prefer deterministic tests for file persistence, validation, audio operations, and project state.
3. Run `cargo check --locked` and relevant `cargo test --locked` tests. For broader changes, run the full suite and `cargo build --release --locked`. Use `build.bat --no-pull --test` for the Windows workflow; do not pull during verification.
4. Review the actual diff for unintended behavior, project compatibility, unnecessary dependencies, and error handling. Do not reformat unrelated code.
5. For UI and audio changes, smoke test the native application when available. For preference changes, verify startup restoration, changing and saving the value, invalid or missing settings, and independence from projects and exports.
6. State precisely which checks passed, failed, or could not run. Never report a successful build or runtime test without evidence.
