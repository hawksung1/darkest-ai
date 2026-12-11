# Git workflow

Decided 2026-12-11 (D-045). Remote `publish` = `hawksung1/darkest-ai`.

## Branches
| Branch | Purpose | Who writes |
|---|---|---|
| `main` | Released versions only; every commit is a release, tagged `vX.Y.Z` | head, via release PR only |
| `develop` | Integration branch; always green | via PR from `feature/*` |
| `feature/<name>` | One feature or fix, branched from `develop` | the agent doing the work |

Agents never push to `main` or directly to `develop`.

## Daily flow
1. `git fetch publish && git worktree add /tmp/wt-<name> -b feature/<name> publish/develop` (a separate worktree keeps other agents' uncommitted work untouched; never stash or edit their files).
2. Commit in meaningful units, English messages, with the session trailers (Co-Authored-By, Claude-Session). Stage by explicit paths.
3. Before opening the PR run `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` (skill `run-checks`).
4. `git push publish feature/<name>` (add `-c push.negotiate=true` if the plain push fails).
5. Open a PR into `develop` with `gh pr create --base develop` using `.github/pull_request_template.md`. Agents do not merge; the head reviews and merges.
6. After merge, delete the feature branch and worktree (`git worktree remove`).
CI runs on pushes to `main`, `develop`, `feature/**` and on PRs to `develop`/`main`.

## Merge policy
- Messy branch (WIP, fixup, back-and-forth): squash merge, with a message that summarizes the feature.
- Clean branch (each commit is a meaningful, passing step): merge commit, which keeps the steps.
- Release PR `develop` -> `main`: merge commit, never squash, so `develop` and `main` share history.
- No force-push or rebase of `develop`/`main`. Feature branches may be rebased by their owner before review.

## Releases
Head only; see `docs/releasing.md`. Versions are semver `0.y.z` until the first playable release.

## Repository settings (admin only; agents cannot set these without admin token scope)
Settings -> Branches -> branch protection rules:
- `main`: require a pull request before merging; block force pushes; block deletions; restrict who can push (head only); optionally require status checks `check (ubuntu-latest)` and `check (windows-latest)`.
- `develop`: require a pull request before merging; require status checks to pass (`check (ubuntu-latest)`, `check (windows-latest)`) and branches up to date; block force pushes and deletions.
Settings -> General -> Default branch: `develop`. Settings -> General -> Pull Requests: allow merge commits and squash merging; enable "Automatically delete head branches".
