# Risk register

Owner of scores: CEO (re-scored at each weekly-style review, `docs/company.md`). Format kept by `docs-lead`. Likelihood (L) and impact (I) 1-3; score = L x I. Initial scores 2026-12-12 are a **draft** for the CEO to confirm. Newest changes noted in the Status column.

| ID | Risk | L | I | Score | Owner | Mitigation | Trigger / status |
|---|---|---|---|---|---|---|---|
| R-01 | Antivirus/SmartScreen false positive on the unsigned exe (overlay, global hotkeys, later low-level hooks and SendInput look like cheat/malware behaviour) | 3 | 2 | 6 | eng-release | No packers; reproducible builds with checksums; ship advice-only build first; README section on SmartScreen; submit false-positive reports to vendors; evaluate code signing cost (investor decision) | First report from the investor's PC; open |
| R-02 | Game build drift: data or save format changes between builds (profile_0 saves are 25688, profile_1 28385) | 2 | 3 | 6 | eng-core | Version detection in `dd-data`/`dd-save`; strict parsing reports unknown fields; probe tool; fixtures per build | Unknown field or parse error on the investor's PC; open |
| R-03 | Usage limits (Claude, Codex) stall work mid-item | 3 | 2 | 6 | CEO | Sonnet by default, opus only on approval; small PRs; HANDOFF current so a fresh session resumes; Codex only above break-even | Usage-limit error; note in HANDOFF |
| R-04 | Advice latency too high for the 3 s bar (save written late or not during battle; rollouts slow) | 2 | 3 | 6 | eng-ai / qa-lead | E3/E4 save timing; screen recognition fallback; bounded rollouts; measure p95 on the investor's PC | E3/E4 results; open |
| R-05 | Windows behaviour unverified (overlay, DPI, fullscreen) because development runs on Linux and CI | 3 | 2 | 6 | eng-ui / playtest-runner | `docs/windows-verification.md` procedures; Windows CI; investor runs demos | Investor's demo results; open |
| R-06 | Damage to the real campaign (permadeath, autosave) through a wrong slot, a write, or input | 1 | 3 | 3 | security-reviewer | Rule 1 (`profile_0` never selected), read-only crates, spare-slot rule, ConfirmGate, no input before Phase 3 approval | Any write path or slot-selection change; standing |
| R-07 | Secrets or personal data leak (Steam IDs, user/PC names, paths) into the repo, logs, prompts or Codex | 2 | 3 | 6 | security-reviewer | Redaction in tools; placeholders in docs; Codex prompt rules and audit; review greps | Any hit in review greps; standing |
| R-08 | Simulator infidelity makes trained models useless in the real game | 2 | 3 | 6 | eng-sim | Fidelity ledger; strict mode; validation against real logs (B8) before trusting training | Real-log mismatch; open |
| R-09 | ML on CPU too slow (burn flex) for useful training | 2 | 2 | 4 | eng-ai | B3/B4 benchmarks on the investor's PC; P1b hand-written path | Benchmarks; open |
| R-10 | Investor time for PC-side runs is the bottleneck | 3 | 2 | 6 | CEO | Batch PC requests; one-command tools with paste-back summaries; only presentable milestones reported | Pending user actions pile up in HANDOFF |
| R-11 | GitHub token or repo settings block PRs/CI (token was invalid on 2026-12-11; branch protection not set) | 2 | 2 | 4 | eng-release | Check `gh auth` at session start; investor sets branch protection per `docs/git-workflow.md` | PR creation failure |
| R-12 | Game assets or copyrighted text end up in the repo or release | 1 | 3 | 3 | security-reviewer | Synthetic fixtures only; data read from the user's install at runtime; review greps | Any game file in a diff |
