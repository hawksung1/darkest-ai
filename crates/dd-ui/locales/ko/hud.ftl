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
walk-reason-nearest = 가장 가까운 미탐색 구역, { $cost }칸 남음
walk-reason-final-room = 퀘스트 목표는 마지막 방, { $cost }칸 남음
walk-reason-longer = 돌아가는 길, { $cost }칸 남음
walk-na-in-battle = 이동 선택 없음: 교전 중
walk-na-position-unknown = 이동 선택 없음: 파티 위치를 읽을 수 없음
walk-na-map-unreadable = 이동 선택 없음: 지도를 읽을 수 없음
walk-na-nothing-to-do = 여기서 더 탐색할 곳 없음
walk-na-unreachable = 이동 선택 없음: 목표까지 보이는 길 없음
walk-na-no-save = 이동 선택 없음: 세이브 파일을 아직 읽을 수 없음
screen-na-unrecognised = 인식되지 않은 화면: 여기서는 클릭을 추천하지 않음
popup-dismiss-close = 팝업 닫기
popup-dismiss-continue = 계속
popup-reason-only = 이 팝업의 유일한 버튼
popup-na-no-button = 팝업이 떠 있음: 버튼을 식별하지 못해 클릭을 추천하지 않음
row-confirm = 먼저 확인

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

f10-ready = F10을 눌러 시작 ({ $slot })
f10-granted = F10 허용됨: 첫 클릭을 진행할 수 있습니다
f10-refused-expired = F10 거부됨: 시험 운용 기간이 끝났습니다
f10-refused-stop-file = F10 거부됨: STOP 파일이 있습니다
f10-refused-game-not-foreground = F10 거부됨: 게임 창이 앞에 있지 않습니다
f10-refused-not-profile-1 = F10 거부됨: 감시 중인 슬롯이 profile_1이 아닙니다
f10-refused-save-folder-not-detected = F10 거부됨: 저장 폴더를 찾지 못했습니다
f10-refused-uptime = F10 거부됨: 어드바이저가 30초 미만 실행되었습니다
f10-refused-no-game-identity = F10 거부됨: 게임 프로세스를 확인하지 못했습니다
f10-refused-not-a-start-screen = F10 거부됨: 교전 화면이 아닙니다
f10-refused-state-unknown = F10 거부됨: 화면 상태를 알 수 없습니다
f10-refused-screen-unstable = F10 거부됨: 화면이 10초 동안 안정적이지 않았습니다
f10-refused-other-slots-not-quiet-since-game-start = F10 거부됨: 게임 시작 후 다른 저장 슬롯이 변경되었습니다
f10-refused-popup-route-latched = F10 거부됨: 이 빌드에서는 팝업 경로가 꺼져 있습니다
f10-refused-battle-anchor-owns-the-popup = F10 거부됨: 이미 진행한 교전이 이 팝업을 담당합니다
f10-refused-popup-button-unknown-or-unverified = F10 거부됨: 팝업 버튼을 알 수 없거나 확인되지 않았습니다
f10-refused-raid-file-missing = F10 거부됨: profile_1에 원정 파일이 없습니다
f10-refused-raid-not-written-after-game-start = F10 거부됨: 게임 시작 후 profile_1이 기록되지 않았습니다
f10-refused-raid-not-within-30-min = F10 거부됨: 최근 30분 안에 profile_1이 기록되지 않았습니다
f10-refused-badge-not-shown = F10 거부됨: 배지가 1초 동안 표시되지 않았습니다
f10-refused-no-ranked-action = F10 거부됨: 순위가 매겨진 행동이 없습니다
f10-refused-first-click-gates-closed = F10 거부됨: 첫 클릭 안전 점검이 모두 열려 있지 않습니다
f10-refused-cancelled-by-stop-chord = F10 거부됨: 정지 키가 눌렸습니다. F10을 쓰려면 다시 시작하세요
f10-refused-press-stale = F10 거부됨: 키 입력이 너무 오래되었습니다
f10-refused-press-in-the-future = F10 거부됨: 키 입력 시각이 올바르지 않습니다
f10-refused-grant-already-live = F10 거부됨: F10이 이미 허용되었습니다
f10-refused-grant-expired = F10 거부됨: F10 허용 시간이 지났습니다
f10-refused-reading-changed = F10 거부됨: F10 이후 화면이 바뀌었습니다

# dd-bgprobe (진단 도구, docs/design/background-input.md)
bgprobe-no-game = dd-bgprobe: Darkest Dungeon을 찾을 수 없습니다. --game-dir를 주거나 DD_GAME_DIR를 설정하세요
bgprobe-bad-out-dir = dd-bgprobe: { $error }
bgprobe-expired = dd-bgprobe: 시험 규칙이 만료되었습니다 (2026-12-26). 갱신된 결정이 필요합니다
bgprobe-not-spare = dd-bgprobe: --save-dir는 예비 슬롯 profile_1이어야 합니다 (profile_0 불가)
bgprobe-no-position = dd-bgprobe: 대상에 검증된 위치가 없습니다
bgprobe-no-window = dd-bgprobe: 창이 있는 Darkest Dungeon 프로세스가 하나만 실행 중이어야 합니다
bgprobe-no-identity = dd-bgprobe: 게임 프로세스 신원을 읽을 수 없습니다
bgprobe-other-listener = dd-bgprobe: 다른 F10 수신기(dd-advisor 또는 두 번째 dd-bgprobe)가 실행 중입니다. 먼저 닫으세요. 아무것도 보내지 않았습니다
bgprobe-hook-failed = dd-bgprobe: F10 수신기를 설치하지 못했습니다 ({ $error }). 아무것도 보내지 않습니다
bgprobe-instructions = dd-bgprobe { $step } ({ $note }): 1) 게임을 맨 앞으로 가져와 F10을 한 번 누르세요. 2) { $secs }초 안에 다른 창을 게임 앞에 놓으세요(최소화 금지). 마우스 포인터를 게임 밖에 두고 마우스에 손대지 마세요. { $step } 한 번만 보냅니다. 언제든 중지: Ctrl+C, Ctrl+Shift+Backspace, Pause 또는 STOP 파일 만들기.
bgprobe-f10-accepted = dd-bgprobe: F10 확인됨. 이제 다른 창을 게임 앞에 놓으세요
bgprobe-timeout = dd-bgprobe: F10과 백그라운드 상태를 기다리다 시간이 초과되었습니다. 아무것도 보내지 않았습니다
bgprobe-hook-stopped = dd-bgprobe: 키 수신기가 멈췄습니다. 아무것도 보내지 않았습니다
bgprobe-stop-chord = dd-bgprobe: 중지 키가 눌렸습니다. 아무것도 보내지 않았습니다
bgprobe-stop-file = dd-bgprobe: STOP 파일이 있습니다. 아무것도 보내지 않았습니다
bgprobe-bg-timeout = dd-bgprobe: 게임이 제때 백그라운드로 가지 않았습니다. 아무것도 보내지 않았습니다
bgprobe-window-gone = dd-bgprobe: 게임 창이 없습니다. 아무것도 보내지 않았습니다
bgprobe-stopped-early = dd-bgprobe: 보내기 전에 중지되었습니다. 아무것도 보내지 않았습니다
bgprobe-blocked = dd-bgprobe: 아무것도 보내지 않았습니다. 막은 조건: { $list }
bgprobe-no-permit = dd-bgprobe: 허가를 만들 수 없습니다 ({ $error }). 아무것도 보내지 않았습니다
bgprobe-target-unverified = dd-bgprobe: 대상 위치가 검증되지 않았습니다. 아무것도 보내지 않았습니다
bgprobe-log-failed = dd-bgprobe: 로그를 쓸 수 없습니다: { $error }
bgprobe-result = dd-bgprobe { $step }: 메시지 { $count }개 전송 ({ $result }), 판정 { $verdict } ({ $reason }), 로그 { $log }
bgprobe-windows-only = dd-bgprobe는 Windows에서만 실행됩니다
