# 하네스 변경 이력

최신이 위. 절차는 `.claude/skills/harness-maintenance`. 의미 변경은 [의미]로 표시.

## 2026-12-09 하네스 점검 1차 (harness-manager)
- 점검: 에이전트 3개의 "하위 인력 고용 시 표를 따른다" 줄이 CLAUDE.md와 중복이라 삭제하고 CLAUDE.md 한 곳으로 모음. researcher의 규칙이 CLAUDE.md 규칙 4, 5와 중복이라 참조로 축약. 스킬 description에 "언제 쓰는지" 보강. CLAUDE.md의 확인 명령 중복 문장 축약.
- 모순 해소: researcher "지정된 docs 경로"와 dd1-data-research "phase0-recon.md에 추가"가 어긋나 기본 경로를 명시. 규칙 5(외부 도구 금지)와 run-checks의 pip 설치 허용 충돌은 규칙 5에 예외를 명시.
- [의미] 규칙 5에 "ruff/pytest pip 설치는 예외" 추가 (기존 run-checks 허용 범위를 규칙에 반영한 것).
- [의미] harness-manager 역할 추가 (sonnet/medium; 규칙/기준표 의미 변경은 opus/high 검토 대상으로 제안만).
- [의미] CLAUDE.md에 "하위 에이전트를 만들 수 없는 환경이면 담당자가 직접 수행하고 보고" 추가 (이전 팀장 보고에서 나온 환경 제약).
- 신규: harness-maintenance 스킬, 이 파일.
- 공식 문서 확인 시도: code.claude.com의 sub-agents, skills 문서를 읽으려 했으나 권한 요청에 응답이 없어 차단됨. 아래는 모두 미확인.
  - 미확인: 에이전트 frontmatter에서 `model`, `effort` 키 지원과 허용 값
  - 미확인: 스킬 frontmatter 지원 키와 description 길이 제한, 권장 구조
  - 미확인: 하위 에이전트가 다시 하위 에이전트를 만들 수 있는지 (환경 제약으로 현재는 불가로 운영)
  - 조치: `effort` 키는 제거하지 않고 유지(무시되어도 해가 없음). 다음 점검 때 공식 문서로 확인하고 이 항목을 갱신한다.
