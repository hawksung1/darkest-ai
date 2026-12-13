# Korean catalog. Same keys and placeholders as locales/en/hud.ftl (enforced by
# the tests in src/i18n.rs); wording is game-UI Korean. The fallback chain
# (ko -> en -> key) still applies if a key is ever missing.
# Rendering Hangul needs a fallback font (the embedded Inter has no Hangul);
# see docs/design/dd-hud.md section 7.

hud-title = DD-Advisor
hud-section-headline = 클리어 승률
headline-expedition = 원정 승률
headline-campaign = 캠페인 승률
hud-section-actions = 추천 행동
hud-actions-hint = 정책 확률 %
hud-actions-hint-rule = 규칙 점수
hud-actions-hint-rank = 순위만 표시
hud-actions-hint-best = 지금 누를 확률
hud-actions-empty = 가능한 행동 없음
hud-pct = { $value }%
hud-pct-above = >{ $value }%
hud-pct-below = <{ $value }%
hud-pct-other = 기타: { $value }%
hud-score = { $value }

scope-expedition = 원정 승률
scope-campaign = 캠페인 승률

win-na = 알 수 없음
headline-na-expedition = 해당 없음: 원정 시뮬레이션 없음
headline-na-campaign = 해당 없음: 캠페인 시뮬레이션 없음
badge-uncalibrated = 미보정
source-value-head = 가치 헤드
source-sim-rollout = 시뮬레이션 { $n }회, { $policy } 정책
source-sim-rollout-invalid = 시뮬레이션 { $n }회 중 { $invalid }회 무효(정지 또는 실패), { $policy } 정책
source-ci = 95% 신뢰구간 { $low }–{ $high }%
source-sample = 샘플 데이터
source-combat-value = 전투 단위 평가, 시뮬레이션 { $n }회

action-skill = { $skill }
action-skill-target = { $skill } → { $rank }번 위치
action-skill-enemy = { $skill } → 적 { $rank }번
action-skill-ally = { $skill } → 아군 { $rank }번
action-move = { $rank }번 위치로 이동
action-pass = 턴 넘기기
action-retreat = 후퇴
action-use-item = { $item } 사용 (인벤토리 { $slot }번 칸)
action-use-item-on = { $item } 사용 (인벤토리 { $slot }번 칸) → 영웅 { $rank }번
action-other = { $kind }

brain-rule = 규칙형 AI
brain-model = 모델형 AI

status-value = 가치 { $value }
status-heuristic = 휴리스틱 { $value }
status-latency = { $ms } ms
status-na = 알 수 없음

mode-advice = 조언
mode-single-step = 한 단계씩
mode-auto = 자동 플레이
mode-stopped = 정지됨

note-save-only = 세이브 기반 조언만 제공 (화면 인식 없음)
note-demo = 데모: 가상 장면, 규칙형 AI
note-demo-anchors = 데모 강조 위치 (보정되지 않음)
live-actor = 현재 턴: { $class } ({ $rank }번 위치)
live-not-in-battle = 교전 중 아님: 교전을 기다리는 중
live-waiting = 몬스터 턴: 다음 세이브를 기다리는 중
live-hero-stunned = 행동 영웅이 기절함: 이번 턴은 선택 불가
live-unreadable = 세이브 상태를 읽을 수 없어 조언 불가 (로그 확인)
live-plan-two = 계획: { $first } → { $second }
live-plan-one = 계획: { $first }
live-plan-two-pct = 계획: { $first } → { $second } ({ $pct }%)
live-plan-one-pct = 계획: { $first } ({ $pct }%)
live-near-tie = 선택지가 거의 비슷함
live-estimate-invalid = 일부 행동은 시뮬레이션할 수 없어 n/a로 표시됨
live-switch-sums = 다른 스킬은 해당 스킬의 전체 확률을 표시
live-badge-unconfirmed = 최선의 클릭({ $clickable })을 표시하지 않음: 위치 미확인
live-items-excluded = 일부 소지품은 규칙 미확인으로 시뮬레이션에서 제외됨
live-items-state-unread = 일부 치료·강화 아이템은 의존하는 영웅 상태(출혈·중독·버프)를 세이브에서 다 읽지 못해 추천하지 않음
live-inventory-unreadable = 소지품을 읽지 못함: 아이템 조언 없음
live-item-turn-unverified = 아이템 조언은 잠정적임: 턴 소모 여부와 인벤토리 칸 번호를 아직 측정하지 못함
live-simplified-short = 단순화된 시뮬레이션: 몬스터 버프, 쿨다운, 지속 피해 미반영
note-emergency-stop = 긴급 정지: 모든 자동화 중단
walk-to = { $area }(으)로 이동
walk-note-rule = 이동 규칙 v0: 가장 가까운 미탐색 구역, 시뮬레이션 아님
walk-note-unmodeled = 지원하지 않는 퀘스트 유형: 대신 탐색
walk-none-done = 여기서 더 탐색할 곳 없음
walk-none-other = 지금은 이동 선택 없음 (로그 확인)

gate-needs-confirm = 실행 전 확인 필요: { $action } ({ $details }), 상태 #{ $version }
gate-needs-confirm-auto = 자동 플레이를 시작하려면 확인하세요
gate-denied-preconditions = 안전 점검이 준비되지 않음: { $reason }
gate-denied-mode = 이 모드에서는 입력이 꺼져 있음
gate-denied-unknown = 알 수 없는 행동 종류: { $kind }
gate-denied-stopped = 긴급 정지가 활성화됨
gate-denied-stale-state = 게임 상태가 바뀜: 새 조언을 기다리는 중
gate-denied-foreign-state = 이 세션에서 관찰한 상태에서 나온 행동이 아님
gate-denied-already-acted = 이 게임 상태에서는 이미 행동이 실행됨
gate-denied-already-permitted = 이 게임 상태에서는 이미 행동이 허용됨
safety-stop-actuator-failed = 정지됨: 입력 전송 실패
safety-stop-actuator-panic = 정지됨: 입력 스레드가 중단됨
safety-stop-deadline = 정지됨: 행동이 너무 오래 걸림
safety-stop-forbidden-input = 정지됨: 금지된 키를 누르려는 시도
safety-stop-slot = 정지됨: 테스트 슬롯이 아닌 세이브 슬롯이 변경됨 ({ $detail })

hotkey-toggle-hud = HUD 표시/숨기기 (F8)
hotkey-settings = 설정 (F11)
hotkey-assist-mode = 자동 플레이 켜기/끄기 (F10, 켜려면 F9 필요)
hotkey-move-overlay = HUD 패널 이동 (F7)
hotkey-confirm = 한 단계씩: 추천 행동을 한 번 확인하고 실행 (F9)
hotkey-emergency-stop = 긴급 정지

setting-headline = 상단 수치
setting-headline-both = 둘 다
setting-headline-expedition = 원정만
setting-headline-campaign = 캠페인만
