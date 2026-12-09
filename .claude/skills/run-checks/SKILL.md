---
name: run-checks
description: Procedure for running DD-Advisor's cargo fmt --check, cargo clippy, and cargo test and confirming they pass. Use after changing code or config, before committing.
---
Run in order from the repository root.

1. `cargo fmt --all --check`  (if it fails, run `cargo fmt --all` and review the diff)
2. `cargo clippy --workspace --all-targets -- -D warnings`
3. `cargo test --workspace`

Rules:
- Report "pass" only after seeing the output of all three passing yourself.
- On failure, fix the cause; do not delete or weaken tests, and do not silence clippy with `allow` attributes unless the reason is written next to them.
- The toolchain comes from `rust-toolchain.toml`; cargo fetches only the crates already declared in the workspace (CLAUDE.md rule 5 exception). Do not install other tools without asking the user.
- Windows-only code (`#[cfg(windows)]`) is not compiled on Linux; the Windows CI job covers it. Say so in the report when a change touches Windows-only code and was checked only on Linux.
