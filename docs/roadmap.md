# 로드맵

전제: `docs/design.md` 0장(확정된 결정), `docs/adr/0001-language-and-architecture.md`.
자동 플레이 범위가 게임 전체이고 최종 목표가 클리어이므로, 단계는 "관측 → 조언 → 안전장치 → 전투 자동 → 던전 자동 → 마을 자동 → 무인 캠페인 → 클리어" 순으로 쌓는다. 실시간 판단은 로컬 추론(API 호출 없음)이 기본이다. 시뮬레이터 자기 학습은 병렬 핵심 트랙, LLM은 선택 트랙이다.
각 단계는 앞 단계의 완료 기준을 만족해야 시작한다 (단, 병렬 트랙과 배포 트랙은 예외).

## Phase 0 — 정찰과 결정
웹 조사 완료분은 `docs/phase0-recon.md`. 게임이 필요한 항목은 사용자 실험으로 분리했다.
- [x] DD1 데이터 파일 구조 조사 (웹 요약: 공식 모딩 가이드). 실제 설치 폴더 확인은 E1
- [x] 세이브 형식/디코더 조사 (DSON 명세, DarkestDungeonSaveEditor, ddsavelib)
- [x] Language/architecture ADR 0001 drafted (Rust for everything incl. training via burn; awaiting approval)
- [ ] 후속 웹 조사: R1 Orak의 DD1 상태 추출 방식, R2 `.darkest` 포맷. R3(ddsavelib)은 ADR 0001에서 "참고용, 자체 파서"로 정리됨 → recon 문서 갱신 필요
- [ ] (사용자 PC) E1 설치 폴더 목록
- [ ] (사용자 PC) E2 `persist.*` 디코딩 성공 여부
- [ ] (사용자 PC) E3 던전 진행 중 세이브 갱신 시점
- [ ] (사용자 PC) E4 전투 중 종료 후 재개 시 복원 지점
- [ ] (사용자 PC) E5 스크린샷 + 창 모드별 캡처/오버레이 표시 여부
- [ ] (사용자 PC) E6 SendInput 입력 수신 여부 (전경/백그라운드, 관리자 권한)
- **결과물:** 상태 읽기 방식 세부 확정 (A: 영속 상태, B: 화면 종류 + UI 위치는 필수, 전투 수치는 E3로 결정)

## Phase 1 — 기반 (Rust 전환, 읽기)
- [ ] 하네스 전환: cargo test/clippy/fmt, Windows CI, replace Java-based save-inspection procedure (ADR follow-ups 1, 2)
- [ ] Cargo workspace skeleton; port the Python draft schema to `dd-core` and delete the Python code (ADR follow-ups 3, 4)
- [ ] i18n scaffolding: message-key lookup + English default catalog; check that forbids hard-coded user-visible strings (ADR 4.8)
- [ ] **Rust ML PoC (top risk)**: small MLP CPU training on burn, masked PPO on a toy env, Rayon parallel env throughput, `flex` inference latency (ADR follow-up 7). Failure -> user picks an ADR 2.4 proposal
- [ ] 설정 파일, Steam/설치/세이브 경로 자동 탐지 + 수동 지정 (ADR follow-up 6)
- [ ] `dd-save`: read-only DSON parser (verified against spec + ported ddsavelib reference, no Java), save copy management, backup on start
- [ ] `dd-data`: `.darkest` data parser (heroes/monsters/skills/dungeons), keyed by internal IDs
- [ ] 로그 형식 (관측/판단/입력 + 조언 모드에서 사용자가 실제로 한 행동 추정) 정의. 학습 데이터 2순위의 원천
- **완료 기준:** 개발자 PC에서 exe 실행 시 경로를 찾고, 로스터/마을 상태를 세이브에서 읽어 콘솔에 출력한다. 게임 폴더에 쓰기가 0건임을 확인

## Phase 2 — 관측(화면)과 조언 MVP
- [ ] 캡처 PoC → `dd-vision`: 게임 창 추적, 화면 종류 분류
- [ ] 전투 화면 인식 (아군/적 위치, HP, 스트레스, 턴, 사용 가능한 스킬)
- [ ] 합법 행동 생성 (전투)
- [ ] 규칙 Brain: 전투 스킬 선택 + 퇴각 판단
- [ ] 오버레이 (1안) / 별도 창 (대체안)으로 상위 행동과 이유 출력, 조언 켜기/끄기 단축키
- [ ] 조언 모드 플레이 로그 수집 (사용자 동의 후, 로컬 저장만)
- **완료 기준:** 실제 전투 한 판에서 화면 종류 인식이 정확하고 추천이 합리적으로 나온다. 읽지 못한 값은 `None`으로 표시된다

## Phase 3 — 안전장치와 전투 자동 플레이
안전장치가 먼저다 (design 7장). 이 단계의 앞 절반은 입력을 넣지 않는다.
- [ ] 비상 정지 단축키, 사용자 개입 감지, 전경/화면 확인, 속도 제한, 결과 대조 후 정지
- [ ] 단일 스텝 모드, 연속 모드
- [ ] Actuator (SendInput) + 해상도/창 위치 좌표 보정
- [ ] 안전장치 테스트: 각 장치가 실제로 입력을 멈추는지 (모의 Actuator로 자동 테스트 + 사용자 PC 수동 확인)
- **완료 기준:** 전투 10회를 사람 개입 없이 끝내고(승리/퇴각), 비상 정지가 매번 1회 입력 이내에 멈춘다

## Phase 4 — 던전 자동 플레이
- [ ] 던전 지도/복도/방 인식, 이동 경로 선택
- [ ] 횃불, 보급품/아이템 사용, 함정, 골동품 상호작용(위험 목록은 확인 필요)
- [ ] 캠핑 스킬 선택, 퇴각 판단 (원정 단위)
- [ ] 보상 화면/전리품 정리
- **완료 기준:** 짧은 원정 1회를 입장부터 마을 복귀까지 사람 개입 없이 완료/퇴각

## Phase 5 — 마을 관리와 원정 준비 자동화
- [ ] 마을 화면(건물별) 인식, 합법 행동 생성 (금/유물/슬롯 제약)
- [ ] 영웅 영입/해고, 스트레스 치료, 질병/기벽 처리, 스킬/장비 업그레이드
- [ ] 건물 업그레이드 우선순위, 마을 이벤트 대응
- [ ] 원정 준비: 퀘스트 선택, 파티 구성/순서, 장신구, 보급품 구매
- [ ] 되돌릴 수 없는 행동 확인 흐름 (해고, 큰 지출)
- **완료 기준:** 마을 → 원정 → 마을을 3주차 연속 사람 개입 없이 반복 (되돌릴 수 없는 행동 확인은 사람이 눌러도 됨)

## Phase 6 — 무인 캠페인
- [ ] 캠페인(장기) Brain: 주차 계획, 레벨 구간별 육성, 보스 공략 순서
- [ ] 장시간 안정성: 인식 실패 복구, 예외 팝업, 게임 재시작 감지
- [ ] 평가 하네스: 아래 지표를 로그에서 자동 집계
- **완료 기준:** 새 캠페인에서 모든 지역 보스 1회 이상 처치까지 진행

## Phase 7 — 클리어 도전
- [ ] Darkest Dungeon 최종 원정 대비 로스터/장비 계획
- [ ] 최종 던전 원정 자동 플레이
- **완료 기준:** 사용자가 정한 난이도 모드에서 새 캠페인부터 게임 클리어 (사람 확인 입력 외 개입 없음)

## 핵심 병렬 트랙 S — 시뮬레이터와 자기 학습 (Phase 1 완료 후 시작)
학습 데이터 우선순위: 1 시뮬레이터 자기 학습, 2 조언 모드 로그(사용자 플레이), 3 영상 추출(후순위/선택). Training is CPU-first, small models, all in Rust (ADR 0001 2.3, 4.7).
- [ ] `dd-sim` 설계 문서 (재현 범위, 몬스터 desire 규칙, 검증 방법) (ADR follow-up 11)
- [ ] `dd-sim`: 게임 데이터 파일로 전투 규칙 재현 (Rust, 빠른 배치 실행)
- [ ] 실제 게임 로그(조언 모드 로그)와 대조 검증. 기준: 같은 상황에서 결과 분포가 맞는지
- [ ] 규칙 Brain 기록으로 초기 정책 사전학습 → 시뮬레이터 자기 학습(RL), CPU 병렬
- [ ] `dd-train` (Rust/burn, CPU): imitation pre-training + masked PPO self-play; weights loaded by the shipped exe via the `flex` backend (no ONNX)
- [ ] 실게임에서 규칙 Brain 대비 성능 비교 후 교체 (전투 → 원정 → 마을 순으로 확장)
- [ ] (선택, 후순위) 영상 기반 추출: 1·2로 데이터가 부족함이 확인될 때만, 약관/저작권 검토 후

## 선택 트랙 L — LLM (기본 꺼짐, 필요할 때만)
- [ ] 방식 결정: 사용자 API 키 / 사용자가 따로 설치한 로컬 LLM
- [ ] Observation → 프롬프트 변환, 응답 파싱, `enforce_legal` 결합
- [ ] 시간 제한, 비용 상한, 실패 시 로컬 Brain 대체
- [ ] 용도: 조언 설명문, 마을/장기 계획 실험 비교. 자동 플레이 필수 경로에는 넣지 않음

## 배포 트랙 D (Phase 1부터 계속)
- [ ] README 설치 가이드를 구현 상태에 맞춰 갱신 ("예정" 표시 제거는 구현 후에만)
- [ ] 릴리스 빌드 (exe, 필요 시 zip), 버전 표기, 변경 기록
- [ ] 다른 PC(개발자 PC가 아닌 설치 경로)에서 경로 탐지와 실행 확인

## 클리어 목표 평가 지표
로그에서 자동 집계한다 (Phase 6 평가 하네스).

| 지표 | 정의 | 용도 |
|---|---|---|
| 클리어 여부 / 소요 주차 | 최종 원정 완료 여부와 그때의 주차 | 최종 목표 |
| 진행도 | 처치한 보스 수, 최고 레벨 던전 | 클리어 전 중간 지표 |
| 원정 성공률 | 성공 / 전체 원정 (퇴각, 전멸 구분) | 던전/전투 품질 |
| 영웅 사망률 | 원정당 사망 수, 레벨별 사망 | 위험 관리 품질 |
| 스트레스 관리 | 원정 종료 시 평균 스트레스, 붕괴/각성 횟수 | 전투/캠핑/마을 품질 |
| 경제 | 주차별 금/유물 수입과 지출, 건물 업그레이드 진행 | 마을 관리 품질 |
| 개입 횟수 | 시간당 사람 개입(비상 정지, 수동 조작, 확인 입력 제외/포함 따로) | 자율성 |
| 인식 정확도 | 화면 종류/수치 인식 오류율 (수동 표본 검수) | 관측 품질 |
| 불법 행동 시도율 | Brain 제안 중 `enforce_legal`에 걸린 비율 | Brain 품질 |
| 안전 정지 | 안전장치가 멈춘 횟수와 원인 | 안정성 |
| 비용/지연 | 판단당 평균 지연(CPU), 메모리 사용, (LLM을 켠 경우) 비용 | 실사용 가능성 |
| 시뮬레이터 충실도 | 같은 상황에서 시뮬레이터와 실게임 결과 분포 차이 | 자기 학습 신뢰도 |
