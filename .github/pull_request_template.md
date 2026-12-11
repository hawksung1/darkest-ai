## Summary
<!-- What changed and why. Link the decision-log/ADR/roadmap item if any. -->

## Tests
<!-- Commands run and results, e.g. cargo fmt --all --check / cargo clippy --workspace --all-targets -- -D warnings / cargo test --workspace -->
- [ ] fmt, clippy (-D warnings) and tests pass locally
- [ ] New or changed behavior has tests

## Unverified
<!-- Anything not run or not confirmed (Windows build, real game data, user PC experiments). Say "none" if none. Mark guesses as guesses. -->

## Safety checklist (input-related changes only; delete if not applicable)
- [ ] Emergency-stop key and single-step mode still work
- [ ] Every Brain output still passes `enforce_legal`; no bypass path
- [ ] No writes to game files or saves; `profile_0` untouched
- [ ] Held keys/buttons are released on every exit path, including panic

## Docs
- [ ] `docs/HANDOFF.md` updated
- [ ] Decision log / roadmap / `CHANGELOG.md` (Unreleased) updated where relevant
- [ ] `docs/harness-changelog.md` updated if a harness file changed

## i18n
- [ ] New user-visible strings go through message keys with English defaults in the catalog (list added keys below, or "none")
