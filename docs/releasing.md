# Releasing

Head only. Agents never push to `main` or create tags.

Versioning: semver. `0.y.z` until the first playable release (`0.y` minor bump for a milestone, `z` for fixes); `1.0.0` is the first playable release. The workspace version in the root `Cargo.toml` (`[workspace.package] version`) stays `0.0.1` until a release PR bumps it; feature PRs never change it.

Steps:
1. On a `feature/release-X.Y.Z` branch from `develop`: bump `[workspace.package] version` in `Cargo.toml` (and `Cargo.lock` via `cargo check`), move `CHANGELOG.md` "Unreleased" entries under `## [X.Y.Z] - date`, add the compare link. Merge into `develop` by PR.
2. Confirm CI is green on `develop`.
3. Open a PR `develop` -> `main`; merge with a merge commit.
4. Tag the merge commit: `git tag -a vX.Y.Z -m "vX.Y.Z" && git push publish vX.Y.Z`.
5. `.github/workflows/release.yml` (trigger: tag `v*`) builds the Windows release binaries and publishes a GitHub Release with `dd-advisor-X.Y.Z-windows-x64.zip` (dd-data-check, dd-save-dump, dd-hud-demo, dd-advisor when present) and `SHA256SUMS.txt`. Tags with a hyphen (e.g. `v0.1.0-rc1`) become pre-releases.
6. Check the Release page, then update `docs/HANDOFF.md`.
