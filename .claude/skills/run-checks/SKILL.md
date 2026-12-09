---
name: run-checks
description: DD-Advisor의 pytest, ruff check, ruff format --check를 실행해 통과를 확인하는 절차. 코드나 설정을 바꾼 뒤 커밋 전에 사용.
---
저장소 루트에서 순서대로 실행한다.

1. `python -m pytest tests -q`  (pyproject의 pythonpath=src 덕분에 설치 없이 동작)
2. `ruff check src tests`
3. `ruff format --check src tests`  (실패하면 `ruff format src tests` 후 diff 확인)

규칙:
- 셋 다 통과한 출력을 직접 본 뒤에만 "통과"라고 보고한다.
- 실패 시 테스트를 지우거나 약화하지 말고 원인을 고친다.
- dev 의존성(pytest, ruff)이 없으면 CLAUDE.md 규칙 5의 예외 범위 안에서만 pip 설치한다. 허용 명령은 `pip install -e ".[dev]"` 한 가지뿐이다. 그 외 외부 도구 설치는 사용자에게 묻는다.
