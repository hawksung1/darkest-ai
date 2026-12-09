# 하네스 변경 이력

최신이 위. 절차는 `.claude/skills/harness-maintenance`. 의미 변경은 [의미]로 표시.

## 2026-12-09 A~E 반영 독립 검토 (검토 담당)
- 대상: 커밋 86aa62c. 승인 범위(A~E, ci 주석)와 실제 변경 일치, 범위 초과 없음. frontmatter YAML 파싱 정상, 지원 키만 사용, 스킬 name=디렉터리. pytest/ruff 통과.
- 사실 확인 (code.claude.com/docs/en/sub-agents, 확인됨): 기본 중첩 깊이 3단. 하위 에이전트 정의의 `tools`에서 `Agent(타입)` 괄호 안 타입 목록은 무시됨(`claude --agent` 주 스레드에서만 유효). 즉 team-lead는 정의된 역할 외의 타입(general-purpose 등)도 고용할 수 있음.
- 수정 (의미 변경 없음): team-lead의 기준표 사본에 CLAUDE.md 표의 "상태 읽기 방식 비교" 누락을 채우고 원본이 CLAUDE.md임을 표시. team-lead의 승인 주체 표현을 다른 파일과 같게 "헤드(또는 사용자)"로 맞춤. ci.yml 첫 줄 주석의 "초안" 중복 표현 정리. 위 "독립 검토"의 결정 필요 목록에 해소 표시.
- 제안(미반영, [의미] 후보): team-lead가 고용할 수 있는 타입을 정의된 역할(researcher, implementer, qa-reviewer, harness-manager)로 지시문에서 제한.

## 2026-12-09 검토 제안 A~E 반영 (실무 담당, sonnet)
사용자가 채팅에서 "모두 채택"이라고 직접 승인한 의미 변경 5건과 ci 주석 정리. 아래 A~E는 모두 [의미], 승인 주체는 사용자.
- [의미][사용자 승인] A: 의미 변경은 "제안 -> 헤드(또는 사용자) 승인 -> 반영"으로 통일. harness-manager.md와 harness-maintenance(변경 처리)의 모순 제거, opus/high 검토는 담당자가 직접 하지 않고 헤드에게 고용 요청. CLAUDE.md에도 한 줄 명시.
- [의미][사용자 승인] B: "고용 불가 시 직접 수행" 예외를 기준표상 같거나 낮은 등급(sonnet 이하)의 일로 제한. QA와 opus 등급은 헤드에게 돌려보내 고용 요청. 구현자의 자기 QA 금지 명시.
- [의미][사용자 승인] C: .claude/agents/team-lead.md 추가 (tools에 Agent 포함, sonnet/high; high는 헤드 판단). 지시문에 고용 기준표, 구역 규칙, 재고용 시 model/effort 명시, 팀원 결과 직접 검증, 의미 변경은 제안만. CLAUDE.md 역할 목록, 구조(헤드->팀장->팀원), 재고용 가능 역할 문장 갱신. 다른 역할의 tools는 변경 없음.
- [의미][사용자 승인] D: CLAUDE.md 규칙 5 예외를 "pyproject의 dev 의존성(pytest, ruff)과 그 빌드/전이 의존성의 PyPI pip 설치"로 명확화. run-checks가 이 예외 범위를 참조하도록 수정.
- [의미][사용자 승인] E: researcher tools에 Edit 추가, 덧붙일 때 Edit 사용 지침 추가. 그 외 권한 변경 없음.
- 의미 변경 아님: .github/workflows/ci.yml 첫 줄 주석의 "GitHub 계정 미연결"을 "푸시 권한 확인 전까지 초안"으로 사실에 맞게 수정.
- 미해결: 팀장이 실제로 팀원을 재고용하는지는 환경(실행 환경의 깊이 제한)에서 첫 사용 때 확인 필요 (미확인).

## 2026-12-09 하네스 독립 검토 (검토 담당, opus)
- 사실 확인 (공식 문서 code.claude.com/docs/en/sub-agents, /skills, agentskills.io/specification을 직접 읽음, 확인됨):
  - 에이전트 frontmatter: 필수 `name`, `description`. 선택 `tools`, `disallowedTools`, `model`, `effort`, `permissionMode`, `maxTurns`, `skills`, `mcpServers`, `hooks`, `memory`, `background`, `isolation`, `color` 등. 모르는 키는 조용히 무시됨.
  - `model`: sonnet/opus/haiku 등 별칭, 전체 모델 ID, `inherit`. 생략 시 상속 순서로 결정. 호출 시 model 인자(별칭만)가 frontmatter보다 우선.
  - `effort`: low/medium/high/xhigh/max, 모델에 따라 가능 수준이 다름. 호출 시 effort 인자가 frontmatter보다 우선(v2.1.292 이상, 현재 CLI 2.1.340), 환경변수 `CLAUDE_CODE_EFFORT_LEVEL`이 둘 다보다 우선.
  - 중첩 고용: 하위 에이전트는 `tools`에 `Agent`가 있거나 `tools`를 생략하면 다시 고용 가능, 기본 깊이 제한 3단(`CLAUDE_CODE_MAX_SUBAGENT_SPAWN_DEPTH`, 1이면 끔). 현재 4개 역할은 `tools`에 `Agent`가 없어 고용 불가.
  - 스킬 frontmatter: Claude Code에서는 모두 선택(description 권장). `name`, `description`, `when_to_use`, `allowed-tools`, `disable-model-invocation`, `user-invocable`, `model`, `effort`, `context`, `agent`, `paths` 등 지원. description+when_to_use는 목록에서 1,536자에서 잘림. Agent Skills 규격: name 64자 이하 소문자/숫자/하이픈, 디렉터리 이름과 일치, description 1024자 이하. 본문 500줄 미만 권장.
  - 현재 파일 대조: 에이전트 4개, 스킬 4개 모두 지원 키만 쓰고 YAML 파싱 정상, name=디렉터리, description 55~163자. 지원되지 않는 키 없음.
  - 미확인: haiku에서 지원되는 effort 수준.
- 위 "하네스 점검 1차"의 미확인 3건은 이 항목으로 해소. "하위 에이전트가 다시 고용 불가"는 Claude Code의 일반 제약이 아니라 `tools`에 `Agent`가 없거나 실행 환경이 막은 경우의 제약임.
- 수정 (의미 변경 없음):
  - CLAUDE.md: effort "미확인" 문장을 확인된 사실(호출 값 우선, 허용 값)로 교체. 중첩 고용 조건과 현재 역할이 고용할 수 없다는 사실을 한 줄 추가. 표 제목 "기본값 금지"가 바로 아래 "역할별 기본값"과 헷갈려 "상속값에 맡기지 않음"으로 표현 정리.
  - run-checks: pip 허용 범위가 "ruff만"으로 규칙 5 예외(ruff/pytest)와 어긋나 규칙 5 예외를 참조하도록 맞춤.
  - dd1-save-inspection: "게임 실행 중 원본을 수정하지 않는다"가 규칙 1(항상 수정/삭제 금지)보다 약하게 읽히고, "원본은 열지 않는다"가 1단계(원본 복사)와 어긋나 규칙 1 표현에 맞춤. 디코더(내려받은 외부 도구)는 사용자가 직접 실행하고 에이전트는 허락 없이 실행하지 않는다는 규칙 5 적용을 명시.
  - harness-maintenance 체크리스트 5: 확인된 name/description 제한 추가.
- 결정 필요(미반영): harness-manager.md("의미 변경은 제안만")와 harness-maintenance("의미 변경은 표시하고 보고", 즉 반영 후 보고)의 모순, opus/high 검토 주체, 직접 수행 예외의 범위(QA 독립성), 팀장 역할 정의, 규칙 5 예외 범위 명확화. 상세는 검토 보고. (해소: 위 "검토 제안 A~E 반영" 항목)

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

## 2026-12-09 team-lead/run-checks 권한 좁히기 3건 (헤드 승인)
- [의미][헤드 승인] team-lead가 고용할 수 있는 대상을 researcher, implementer, qa-reviewer, harness-manager로 제한하고 general-purpose 등은 고용 금지로 명시. 서브에이전트 tools의 Agent(타입) 제한이 무시되므로 지시문 규칙으로 둠(tools 목록은 불변).
- [의미][헤드 승인] team-lead의 고용 기준표 사본을 삭제하고 "CLAUDE.md의 고용 기준표를 따른다" 참조로 대체(표 어긋남 방지).
- [의미][헤드 승인] run-checks의 pip 허용 명령을 `pip install -e ".[dev]"` 한 가지로 확정("등" 삭제, 규칙 5 예외 범위와 일치).
- 다음 하네스 검토 때 확인 필요: 이 3건은 아직 opus/high 검토를 받지 않았음.
