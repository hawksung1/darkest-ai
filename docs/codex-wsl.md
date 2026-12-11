# Codex in WSL (headless, via Desktop Commander)

Status: **verified 2026-12-11** with one pilot (PR #4: rustdoc for `dd-core`). This is the primary Codex route; the Claude plugin route in `docs/codex-integration.md` stays optional.

## Facts (verified on the user's PC)
- WSL has `codex-cli 0.175.0` at `/home/<wsl-user>/.local/bin/codex`; `codex login status` says "Logged in using ChatGPT" (subscription login; agents never read `~/.codex/auth.json`, never print config values that look like tokens).
- Default model in `~/.codex/config.toml` is `gpt-6-luna`, effort `medium`. The user's Codex hooks (`~/.codex/hooks.json`) run on every session; harmless, leave them alone.
- `git`, `node`, `npm`, `gh` exist in WSL. **No `cargo`/`rustc`** (do not install; the user decides). Codex therefore cannot compile; all fmt/clippy/test checks run in the Linux workspace.
- `gemini` is **not** installed (see the Gemini note).
- The repo is public, so an HTTPS clone needs no credentials. WSL has no push credentials we use; **Codex never pushes**. Claude fetches the diff and pushes from the Linux workspace.

## Run it (exact commands)
All commands are headless shell calls; they never touch the screen, mouse or keyboard, so they are safe while another agent drives the game.

Tool: `mcp__remote-devices__Desktop_Commander__start_process`, `shell: "cmd"`, `timeout_ms` up to 120000 (a pilot task took ~60 s; for longer jobs start it, then poll with `read_process_output`).

1. One-time per task, fresh clone on a feature branch (the clone lives in WSL home, not under `/mnt/c`, which is slow and shares files with the game PC):
```
wsl.exe -e bash -lc "cd ~ && rm -rf dd-advisor-codex && GIT_TERMINAL_PROMPT=0 git clone --quiet https://github.com/hawksung1/darkest-ai dd-advisor-codex && cd dd-advisor-codex && git checkout -q -b feature/<name> origin/develop"
```
2. Pass the prompt without quoting trouble: base64 it in the Linux workspace (`base64 -w0 prompt.txt`), then:
```
wsl.exe -e bash -lc "cd ~/dd-advisor-codex && echo <BASE64> | base64 -d > /tmp/codex-prompt.txt && (time timeout 900 codex exec -s workspace-write -C ~/dd-advisor-codex -o /tmp/codex-last.txt - < /tmp/codex-prompt.txt) > /tmp/codex.log 2>&1; echo exit=$?; tail -25 /tmp/codex.log"
```
   - `-s workspace-write`: Codex may edit files only under the working root; network is blocked by default. `exec` is non-interactive (no approval prompts to answer). Use `-s read-only` for reviews/analysis. Never use `--dangerously-bypass-approvals-and-sandbox`.
   - `-C <dir>` sets the root; `-o <file>` writes the final message; `-` reads the prompt from stdin; `--json` gives JSONL events if needed; `--ephemeral` skips saving the session. `timeout 900` is the hard wall-clock limit.
   - Token use is printed at the end of the log ("tokens used").
3. Get the result back to Claude: `git status --short && git diff --stat`, review with `git diff -U0 | grep -E '^[+-]'`, then move the diff over as `git diff | base64 -w0` and `base64 -d | git apply` in a fresh worktree of the Linux workspace. Keep delegated diffs small (under ~300 lines): every byte of the diff passes through Claude's context twice (read + transfer). If the user logs `gh`/git in inside WSL and allows it, they can push the branch themselves instead.
4. In the Linux workspace: apply, run `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, review the diff, commit with the trailers, push the branch, open the PR into `develop`. The PR body states "Drafted by: Codex (model, command), reviewed/verified by: Claude".
5. Cleanup when done: `wsl.exe -e bash -lc "rm -rf ~/dd-advisor-codex /tmp/codex-*"`.

Parallel Codex jobs: use separate clones/branches; do not share one working tree.

## Settings used and why
| Setting | Value | Why |
|---|---|---|
| sandbox | `workspace-write` (reviews: `read-only`) | edits only inside the clone, no network, no access outside |
| approvals | none (`exec` is non-interactive) | nothing can hang waiting for input |
| model/effort | user's config default | no per-run override needed; add `-m` only when asked |
| wall-clock | `timeout 900` | a stuck job cannot run unbounded |
| git | Codex told "no commit/push" | Claude commits and pushes, with the trailers |

## Privacy
Everything in the prompt and every file Codex reads is sent to OpenAI. Only the public repo is cloned. Never put secrets, tokens, saves, Steam/account IDs, the PC or user name, or personal paths in a prompt or in the clone; use placeholders (`<ID>`, `<PC>`, `<user>`). Do not point Codex at the game folder or saves. Do not read or print `~/.codex/auth.json`. Usage counts against the user's ChatGPT/Codex limits; on a usage-limit error stop routing and use Claude.

## Limits
- No compiler in WSL: Codex output is unverified until Claude runs fmt/clippy/tests. Tell Codex so, and ask for small, syntactically careful edits.
- Codex follows "documentation only" style rules well but can state semantics wrongly; Claude must read every added line against the code.
- Output size is bounded by the Desktop Commander read path; transfer of large diffs is costly (see step 3).
- Not for: design, safety-critical code (`enforce_legal`, ConfirmGate, emergency stop) beyond tests, anything needing the user's PC tools or the game, web research that needs citations, secrets/PII.

## Routing policy
Use WSL Codex first for well-specified bulk work: unit tests, rustdoc, mechanical refactors, translations (ko catalogs), first-pass reviews (`-s read-only`). Claude keeps design, safety, research with citations, and the final review/verification of every Codex result. Canonical short form: `CLAUDE.md` "Codex routing".

## Delegation prompt template
```
You are working in a Rust workspace (git repo, branch <branch>). Task: <one sentence>.
Scope: only files under <paths>. Do not touch anything else. Do not run git commit or git push. No network access is needed.
Rules:
- <behaviour-preserving / documentation-only / tests-only constraint>
- Do not change existing public signatures, derives, attributes or visibility unless the task says so.
- Be accurate: read the code and its usage before describing semantics; if unclear, say so instead of guessing.
- Project rule: values that could not be read are None, never guessed.
- cargo/rustc are NOT installed here; you cannot compile. Keep edits small and syntactically careful.
Done when: <measurable acceptance, e.g. every pub item in crates/dd-core has a doc comment>.
At the end print: files changed, a count, and anything you were unsure about.
```
Always give a measurable "done when", a file scope, and a size bound.

## Gemini note
Gemini CLI is not installed in WSL. The user may install and log in themselves: `npm install -g @google/gemini-cli`, then run `gemini` once to log in. Agents do not install it or handle its credentials. Once the user confirms, use it like Codex (headless, separate clone, same privacy rules) and record the engine in the PR body.
