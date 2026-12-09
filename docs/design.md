# DD-Advisor 설계 문서

다키스트 던전 1(DD1)을 보고, 조언하고, 혼자서도 플레이하는 AI.
참고 모델: YuuLuo/spire-advisor (Slay the Spire 2용 모드 + 로컬 AI 서버 구조).

## 0. 확정된 결정

### 0.1 사용자가 확정한 것 (되돌리지 않는다)
| # | 결정 | 의미 |
|---|---|---|
| U1 | 대상은 **Steam으로 설치한 DD1을 그대로 실행하는 Windows 환경** (개발자 PC: `F:\steam\steamapps\common\DarkestDungeon`) | 게임 수정/모드 설치 없이 동작해야 한다. macOS/Linux, 비Steam 판은 대상 아님 |
| U2 | 언어는 **가장 가볍고 최적화된 언어** | ADR 0001에서 Rust로 제안 |
| U3 | 자동 플레이 범위는 **게임 전체** (마을 관리, 던전, 전투). **최종 목표는 게임 클리어** | 전투만이 아니라 원정 선택, 영웅 관리, 장기 계획까지 포함 |
| U4 | **조언 모드와 자동 플레이 모드 둘 다** 지원 | 같은 판단 파이프라인, 출력만 다름 |
| U5 | **다른 사람도 설치해 쓸 수 있어야** 한다 | README에 설치 가이드, 설치 경로 자동 탐지, 단일 실행파일 배포 |
| U6 | **실시간 판단은 로컬 추론이 기본, API 호출 없음.** LLM은 선택 기능 (API 비용을 원하지 않음) | 인터넷/API 키 없이 전체 기능이 동작해야 한다 |
| U7 | 학습용 로컬 GPU는 성능이 낮다 → **학습은 CPU 위주, 작은 모델** 기준 | 관측을 구조화된 특징으로 만들고 작은 모델 사용, 빠른 시뮬레이터 필요 |
| U8 | 플레이 기록은 직접 구하거나 스스로 학습해야 한다 | 데이터 우선순위: 시뮬레이터 자기 학습 > 사용자 본인 플레이 로그 > 영상 추출(후순위/선택). ADR 0001 4.7 |
| U9 | **One language for the whole project**: save parser, data parser, state reading, overlay, input, simulator, inference and training. No other runtime (e.g. Java) as a product dependency, not even as a dev-time comparison tool | ADR 0001 sections 2.3-2.4: training in that language is the main risk |
| U10 | **Working language is English**; i18n is deferred but set up from day one | All user-visible strings via message keys with an English default catalog; game entities identified by internal English IDs, never by displayed text (works with any game language, including Korean) |

### 0.2 ADR로 정한 것 (제안, 헤드/사용자 승인 대기)
`docs/adr/0001-language-and-architecture.md` 요약:
- Language: **Rust for everything** (runtime, parsers, simulator, training, inference, dev tools). Windows x64 only, single process (multi-threaded). Deliverable: `dd-advisor.exe` plus model weight files. Training runs as a separate Rust binary (`dd-train`) that is not shipped.
- ML: **burn** for both training and inference (same model code, no ONNX conversion). Shipped exe uses the pure-Rust `flex` CPU backend. No ONNX Runtime / LibTorch. RL (masked PPO) implemented on burn directly; young Rust RL crates are reference only. Biggest risk: maturity of Rust ML training -> early PoC; fallback options are listed in ADR 2.4 as proposals for the user (e.g. training-only Python exception), not adopted.
- Saves: own **read-only DSON parser in stable Rust**. ddsavelib (Rust, nightly-only, no release since 2020) is a reference only. No Java tool in any form.
- 화면: Windows Graphics Capture(`windows-capture`), 입력: SendInput(`enigo` 또는 `windows` crate 직접), 단축키: RegisterHotKey.
- 오버레이: 투명/클릭 통과/항상 위 창이 1안, 별도 창이 대체안.
- Decisions: rules + small burn models run on CPU inside the exe (no network calls). spire-advisor도 API가 아니라 로컬 RL 모델(SpireNet)로 돈다 [확인됨, README].
- LLM: 선택 기능, 기본 꺼짐 (사용자 API 키 또는 사용자가 따로 설치한 로컬 LLM). 자동 플레이 필수 경로에 두지 않는다.
- Training: Rust (`dd-train`), CPU-first, small models. Data priority: 1 self-play on the Rust combat simulator, 2 advice-mode logs of the user's own play, 3 video extraction (low priority/optional).
- i18n: message-key lookup with English default catalog from day one; game entities by internal IDs only; screen recognition must not read localized text (ADR 4.8).

Premise changes: the existing Python skeleton (`src/dd_advisor/`) is only a schema draft; it is ported to Rust and the Python code is removed (U9; ADR section 6 follow-ups). 8장의 "플레이 환경", "자동 플레이 범위", "세이브 디코더 방식", "LLM 기본 사용 여부" 질문은 닫혔다.

## 1. 목표 / 비목표

**목표**
- 조언 모드: 현재 상태에서 가능한 행동을 순위와 이유와 함께 보여준다. 전투, 던전, 마을 모든 화면에서.
- 자동 플레이 모드: 같은 판단기가 직접 입력을 넣어 혼자 진행한다. 범위는 게임 전체 (U3).
- 최종 목표: 사람 개입 없이 새 캠페인을 시작해 **Darkest Dungeon 최종 원정까지 완료(게임 클리어)**. 평가 지표는 로드맵의 "클리어 목표 평가 지표".
- 두 모드는 같은 "상태 읽기 → 판단 → 출력" 파이프라인을 공유하고, 마지막 출력부만 다르다.
- 다른 사용자가 exe를 내려받아 설정 없이(경로 자동 탐지) 실행할 수 있다.

**비목표**
- 게임 파일, 설치 폴더, 세이브를 수정하지 않는다 (읽기 전용. 세이브는 복사본만 읽고, 백업은 우리 폴더에 복사).
- 게임 프로세스에 코드/DLL을 주입하거나 메모리를 읽지 않는다 (방식 C 보류 유지).
- 첫 자동 플레이 버전에서 강화학습 모델을 만들지 않는다.
- macOS/Linux, 비Steam 판, 콘솔 판 지원.
- 온라인/멀티플레이 관련 기능은 없음 (DD1은 싱글 게임).

## 2. spire-advisor에서 가져오는 구조

spire-advisor는 게임 안의 C# 모드가 상태를 읽어 로컬 TCP로 Python 서버에 보내고, 서버가 순위를 매긴 행동을 돌려주면 HUD 표시나 클릭으로 연결한다. DD1은 게임 안에서 코드를 돌리는 모드가 없으므로 [부분] "게임 안의 모드"를 **외부 프로그램의 관측(세이브 + 화면)**으로 대체하고, 서버와 클라이언트를 한 프로세스에 합친다.

```
[DD1 (수정 안 함)]
   │ 세이브 파일(읽기 전용 복사)   │ 화면(캡처)
   ▼                               ▼
StateSource ──► Observation ──► 합법 행동 생성 ──► Brain(rules/burn model, optional LLM) ──► enforce_legal ──► RankedActions
                                                                                          ├ Overlay (조언)
                                                                                          └ 안전 게이트 → Actuator (자동 플레이, SendInput)
```

프로세스/스레드 구성, crate 구성은 ADR 0001 4장.
Training runs in a separate Rust binary (`dd-train`) that reuses the same model, simulator and legal-action code; there is no external-language Brain server (U9).

## 3. 핵심 위험: 상태를 어떻게 읽을 것인가

상세 근거와 출처 수준은 `docs/phase0-recon.md`. 여기서는 요약한다.

**확인됨**
- 세이브는 `.json` 확장자의 바이너리(DSON)이고, DarkestDungeonSaveEditor(Java, MIT)와 ddsavelib(Rust)가 JSON으로 디코딩한다. 명세(`docs/dson.md`)가 공개되어 있다.
- ddsavelib 0.1.1은 nightly Rust 전용이고 2020-07 이후 릴리스가 없으며 crate 메타데이터에 라이선스가 없다 (상위 저장소는 MIT). → 자체 파서 구현의 근거 (ADR 0001).
- 필드 이름 해시는 이름 파일로 복원한다 (설치/모드 폴더에서 `names`로 생성).
- 데이터 모딩은 `*.info.darkest` 등 텍스트 데이터 파일 기반이다. 스킬은 launch/target 랭크, dmg, move, effect 같은 필드를 가지므로 합법 행동 필터의 재료가 된다.
- DD1 모드는 데이터/에셋 수준이라 게임 안에서 코드를 돌리는 spire-advisor식 모드는 만들 수 없는 것으로 보인다 [부분].

**미확인 (사용자 PC 실험 E2~E6로 확인)**
- 던전 안 전투 중 상태(적 위치, 스트레스, 턴 순서)가 세이브에 언제, 어떤 필드로 기록되는가.
- 각 `persist.*` 파일의 정확한 필드 의미 (대부분 커뮤니티 추정).
- DD1이 SendInput 입력을 받는지, 창/테두리 없는/전체화면 모드에서 캡처와 오버레이가 정상인지.

| 방식 | 장점 | 단점 / 현실성 |
|---|---|---|
| A. 세이브 파일 읽기 | 정확, 안전, 명세 존재 | 전투 중 갱신 시점 미확인. 마을/영속 상태에는 현실적 |
| B. 화면 캡처 + 비전(템플릿 매칭/작은 모델/OCR) | 게임을 건드리지 않음, 모든 화면에 적용. **자동 플레이에는 "지금 어느 화면인가"를 알아야 하므로 사실상 필수** | 해상도/UI/언어 의존, 오인식 가능 |
| C. 프로세스 메모리/DLL 주입 | 실시간 가능성 | 공식 경로 없음, 불안정, 업데이트에 취약. 비목표 |

**결정 (방향 확정, 세부는 실험 후):** 읽기 방식은 StateSource 인터페이스 뒤에 숨긴다.
- A(세이브 + 정적 데이터 파일)로 마을/로스터/업그레이드/원정 진행 같은 영속 상태를 읽는다.
- B는 자동 플레이 범위가 전체로 바뀌면서 **보완이 아니라 필수**가 됐다. 최소한 "현재 화면 종류"(마을 건물, 원정 준비, 던전 지도, 복도/방, 전투, 캠핑, 보상, 팝업)와 클릭할 UI 요소 위치는 화면에서 얻는다. 전투 수치는 E3 결과가 "충분히 자주 갱신됨"이면 A, 아니면 B.
- 두 출처가 어긋나면 해당 값은 `None`으로 두고 자동 플레이는 멈춘다 (추측 금지, CLAUDE.md 규칙 3).
- C는 사용하지 않는다.

Save decoder: **own read-only Rust parser** (ADR 0001). No Java tool, not even for dev-time comparison (U9); verification uses the spec, a ported ddsavelib reference in tests, and values visible in-game.

## 4. 판단기(Brain) 접근

| 접근 | 장점 | 단점 |
|---|---|---|
| 규칙/휴리스틱 | 빠르고 설명 가능, 바로 시작 가능 | 상한이 낮음 |
| 학습 모델 (burn, 로컬 CPU) | 전투 자동 플레이 상한이 가장 높음, API 비용 없음 | 시뮬레이터가 필요함. DD1은 공식 시뮬레이터가 없음 |
| LLM 에이전트 (선택) | 맥락 이해, 설명 생성, 마을/장기 계획 실험에 유리. 연구에서 DD1을 LLM 에이전트 벤치마크 과제로 쓴 사례가 있음 (Orak) | API 비용(사용자가 원치 않음) 또는 로컬 LLM 설치 부담, 느림, 규칙 위반 가능 → 기본 경로에서 제외 |

**Choice:** start with a rule Brain, then train a small combat model by self-play on the Rust simulator, then replace expedition/town decisions rule -> learned model in that order. Default configuration is fully local inference (U6). LLM is optional, only for advice explanations and experiments. Training and inference are both Rust/burn (U9). If Rust training proves impractical in the PoC, a combined rule + simulator search approach (no learned model) is the single-language fallback (ADR 2.4 P3).

학습 데이터 우선순위 (상세 비교표는 ADR 0001 4.7):
1. 시뮬레이터 기반 자기 학습(RL): 데이터 무제한, CPU 병렬. 시뮬레이터 충실도가 상한이므로 실제 로그 대조 검증 필수.
2. 사용자 본인 플레이 기록(조언 모드 로그): 실제 분포, 모방 학습과 시뮬레이터 검증용. 로컬 저장, 동의 후 수집.
3. 영상 기반 추출(YouTube 등): 구현 비용과 약관/저작권 확인 부담이 커서 후순위/선택.

판단 대상은 층이 다르고, 자동 플레이 범위가 전체이므로 모두 구현 대상이다:
1. 전투: 스킬 선택, 대상, 위치 이동, 스트레스 관리, 시체/횃불 고려
2. 던전: 방/복도 이동, 횃불, 아이템/보급품 사용, 함정/골동품 처리, 캠핑 스킬, 퇴각 시점
3. 원정 준비: 던전/퀘스트 선택, 파티 구성과 순서, 장신구, 보급품 구매량
4. 마을: 영웅 영입/해고, 스트레스 치료(수도원/주점), 질병/기벽 처리(요양원), 스킬/장비 업그레이드, 건물 업그레이드 우선순위, 마을 이벤트 대응
5. 캠페인(장기): 주차 계획, 레벨 구간별 로스터 육성, 보스 공략 순서, 최종 던전 진입 시점

층마다 Brain을 분리하되 같은 인터페이스(`rank(obs, legal) -> RankedActions`)를 쓴다. 5는 상위 계획을 만들고 1~4가 그 계획을 제약 조건으로 받는다.

## 5. 출력

- 조언: 기본 켜짐. 상위 N개 행동과 이유 (오버레이 또는 별도 창).
- 자동 플레이: 기본 꺼짐. 단축키로 켜고 끈다. 단일 스텝 모드(행동 하나마다 확인)와 연속 모드를 둔다.
- 입력은 OS 수준 클릭/키 입력(SendInput)으로만 한다. 게임 파일/메모리는 건드리지 않는다.

## 6. 합법 행동 필터

어떤 Brain이든 출력은 "현재 가능한 행동 목록"에 속해야 한다. 스킬 사용 가능 위치, 대상 가능 범위 같은 규칙은 게임 데이터 파일에서 읽어 구현한다. 마을/던전 행동도 같은 방식으로 "현재 화면에서 가능한 행동"을 열거한다 (예: 금이 부족한 업그레이드, 빈 슬롯이 없는 영입은 목록에서 제외). LLM이 불가능한 행동을 내놓으면 필터가 걸러낸다.

## 7. 자동 플레이 안전장치

자동 플레이 범위가 게임 전체이고 DD1은 영구 사망과 자동 저장이 있어 실수를 되돌리기 어렵다. 따라서 Actuator보다 안전장치를 먼저 만든다 (CLAUDE.md 규칙 6).

| 장치 | 내용 |
|---|---|
| 비상 정지 | 전역 단축키 하나로 즉시 입력 중단. 실행 스레드는 입력 한 번마다 정지 플래그를 확인. LLM 응답 대기 중에도 동작 |
| 사용자 개입 감지 | 자동 플레이 중 사용자가 마우스/키보드를 움직이면 즉시 일시 정지 |
| 단일 스텝 모드 | 행동 하나마다 사용자가 확인 키를 눌러야 실행 |
| 전경/화면 확인 | 매 입력 전 게임 창이 전경인지, 인식한 화면 종류가 예상과 같은지 확인. 아니면 정지 |
| 결과 대조 | 입력 후 다음 관측이 예상 결과와 다르면 재시도하지 않고 정지 (N회 연속 인식 실패 포함) |
| 속도 제한 | 초당 입력 수 상한, 입력 사이 최소 간격 |
| 되돌릴 수 없는 행동 확인 | 영웅 해고, 큰 금액 지출, 보스/최종 던전 진입, 위험한 골동품 상호작용은 설정에 따라 사람 확인을 요구 (기본: 확인 필요) |
| 자원 상한 | 세션당 금/유물 지출 상한, (LLM을 켠 경우) 비용 상한 |
| 세이브 백업 | 자동 플레이 시작 시와 매 원정 복귀 시 세이브 폴더를 우리 데이터 폴더에 타임스탬프 백업 (게임 폴더에는 쓰지 않음) |
| 기록 | 모든 관측/판단/입력을 로그로 남겨 재현과 평가에 사용 |

## 8. 아직 사용자 결정이 필요한 것

- (낮은 우선순위) 선택 기능 LLM을 나중에 쓸 경우 방식: 본인 API 키 / 로컬 LLM / 사용 안 함
- 조언 모드 로그를 학습 데이터로 수집하는 것에 대한 동의 (로컬 저장만)
- 사용자 PC 실험 E1~E6를 직접 해 줄 수 있는지 (`docs/phase0-recon.md`), 특히 E5/E6에 오버레이/입력 PoC 추가 항목
- DLC 보유 여부 (Crimson Court, Shieldbreaker, Color of Madness)와 클리어 목표에 DLC 콘텐츠를 포함할지
- 클리어 목표의 난이도 모드 (Radiant / Darkest / Stygian). Stygian은 주차 제한과 사망 제한이 있어 목표 난도가 크게 다르다 [부분: 일반 게임 지식, 이 문서에서 출처 미확인]
- Play resolution, windowed/borderless availability, mods in use (game UI language matters less now: recognition must not depend on displayed text)
- Confirm the interpretation of U9 in ADR 0001 section 1: calling Windows OS APIs (capture, SendInput, built-in OCR) counts as OS use, not another runtime; large native runtimes from other languages (ONNX Runtime, LibTorch) are excluded
- If the Rust ML PoC fails: choose among ADR 2.4 proposals (P2 training-only Python exception / P3 rules + simulator search)
- 자동 플레이에서 "되돌릴 수 없는 행동"을 사람 확인 없이 실행해도 되는 수준 (기본은 확인 필요)
- Approval of ADR 0001 (Rust only, burn for ML)

## 9. 접근 방식 비교 요약

| | 규칙 | 학습 모델 (로컬) | LLM (선택) |
|---|---|---|---|
| 시작 속도 | 빠름 | 느림 (시뮬레이터 선행) | 빠름 |
| 자동 플레이 상한 | 낮음 | 높음 (전투부터) | 중간 |
| 설명력 | 높음 | 낮음 | 높음 |
| 실행 비용 | 없음 | 없음 (CPU 추론) | API 비용 또는 로컬 LLM 설치 |
| 적합한 층 | 전투 기본, 안전 규칙, 마을 초기 | 전투 → 원정 | 조언 설명문, 실험 비교 |

권장: 규칙 → Rust 전투 시뮬레이터 → 자기 학습 전투 모델 → 원정/마을로 확장. LLM은 기본 경로 밖.

## 10. i18n and game-language independence

- Every user-visible string in the tool goes through a message-key lookup; English is the default catalog built into the exe; locale files can be added later without code changes.
- Game entities (hero classes, skills, monsters, items, quirks, trinkets, dungeons, buildings) are identified by the game's internal English IDs from data files and saves, never by displayed text. Display names, when shown, are looked up by ID from the game's own localization files [unverified: their location/format, check in E1].
- Screen recognition must not depend on reading localized text; it uses layout, icons, colors, digits and save data. Logs and training data store IDs only, so data is reusable across game languages.
- Advice text is built from message keys + parameters so it can be localized later (optional LLM explanations excepted and labeled).
