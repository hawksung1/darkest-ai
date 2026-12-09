---
name: run-checks
description: Procedure for running DD-Advisor's pytest, ruff check, and ruff format --check and confirming they pass. Use after changing code or config, before committing.
---
Run in order from the repository root.

1. `python -m pytest tests -q`  (works without install thanks to pythonpath=src in pyproject)
2. `ruff check src tests`
3. `ruff format --check src tests`  (if it fails, run `ruff format src tests` and review the diff)

Rules:
- Report "pass" only after seeing the output of all three passing yourself.
- On failure, fix the cause; do not delete or weaken tests.
- If the dev dependencies (pytest, ruff) are missing, pip-install only within the exception scope of CLAUDE.md rule 5. The only allowed command is `pip install -e ".[dev]"`. Ask the user before installing any other external tool.
