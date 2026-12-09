# 설치된 게임 폴더 조사 (읽기 전용)

조사일 2026-12-09. 대상: 사용자 PC `F:\steam\steamapps\common\DarkestDungeon` (Windows x64, 장치명 <PC>).
방법: device_request_folder_access로 이 폴더 하나만 승인받은 뒤, device_bash(ls/find/grep/head)로 읽기만 했다. 사용자 PC에 쓰기/삭제 없음. 파일을 stage하지 않고 필요한 부분만 텍스트로 읽었다. 세이브 폴더는 요청하지 않았다.
표기: [직접 봄] 이번에 파일에서 직접 확인, [추측] 근거 부족.

## 1. 최상위 구조 [직접 봄]
- 전체 파일 12,489개. 확장자별: png 6402, skel 1863, atlas 1863, **darkest 1178**, json 326, loc2 306, tga 142, bank 64, hlsl 41, xbc 36, wbc 34, fnt 30, dll 29, xml 26, times 25, glsl 19, csv 16, txt 15, exe 13, loc 12 등.
- 폴더: `heroes`(15개 직업), `monsters`(101개 폴더, info.darkest 254개), `campaign`(estate, heirloom_exchange, progression, provision, quest, roster, town, town_events), `raid`(`raid/ai/base.monster_brains.json` 등), `shared`(rules.json, buffs, quirk, trait 등), `effects`(base.effects.darkest, mode.effects.darkest), `inventory`, `dungeons`, `curios`, `trinkets`, `loot`, `upgrades`, `localization`, `scripts`, `dlc`, `mods`, `addons`, `tools`, `_windows`, `_windowsnosteam` 등.
- 최상위 파일: `steam_appid.txt`(262060), `manifest.json`, `pin`(내용 `#root folder#`), `svn_revision.txt`, `DD1 Mod Manager.exe`, `DD1 Mod Manager Desktop.exe`.

## 2. 버전 정보
- `svn_revision.txt`는 16바이트 이진 값이라 텍스트 리비전 번호를 읽지 못했다. [직접 봄: 이진, 의미 미확인]
- 게임 빌드 번호는 이 폴더만으로 확정 못 함. 필요하면 Steam 앱 정보나 게임 내 버전 표기 필요.
- `shared/compromised.json`은 빌드 중간 산출물 파일명 -> 해시 맵으로 보인다(무결성/변조 검사용 추정). [추측] 데이터 파일을 수정하면 게임이 반응할 수 있으니 우리는 읽기만 한다.

## 3. DLC/모드 흔적
- `dlc/` 아래 5개 [직접 봄]: `1117860_arena_mp`(아레나), `445700_musketeer`(머스킷병), `580100_crimson_court`, `702540_shieldbreaker`, `735730_color_of_madness`. 즉 이 PC에는 DLC 5종 데이터가 모두 있다(소유/활성 여부는 별개, 미확인).
- 크림슨 코트는 `dlc/580100_crimson_court/features/crimson_court/` 하위에 던전/인벤토리/raid/ai(`crimson_court.monster_brains.json`)가 있다. 영웅 폴더는 이 DLC 안에서 못 봤다(광신자 등 위치 미확인).
- 영웅 info.darkest는 본체+DLC 합쳐 146개(아레나 사본 포함이라 중복 있음), 몬스터 DLC는 shieldbreaker(뱀 2종) 등 예시 확인. 본체 영웅 15종: abomination, antiquarian, arbalest, bounty_hunter, crusader, grave_robber, hellion, highwayman, houndmaster, jester, leper, man_at_arms, occultist, plague_doctor, vestal. DLC 영웅: musketeer, shieldbreaker. 아레나 폴더에는 flagellant, corpse 폴더 등도 있다.
- **모드 관리자 설치됨** [직접 봄]: `DD1 Mod Manager(.exe)`, `tools/mod_manager/addons/{archive_extractor,dson_converter,steam_cloud_register,steam_workshop}`, `addons/conflict_analyzer`. `manifest.json`에 `dson_converter_gdextension.dll` 등 컴포넌트가 나열됨(DSON 변환기 포함, 출처/라이선스 미확인).
- `mods/`에는 `preview_icon.png` 하나뿐 -> 설치된 모드는 없어 보인다. 단 본체 파일이 모드로 변경됐는지는 비교 기준이 없어 알 수 없다. [미확인]

## 4. 데이터 파일 형식 (합법 행동 필터 재료)
### 4.1 영웅 `heroes/<class>/<class>.info.darkest` [직접 봄: crusader 전체]
CRLF 텍스트, 한 줄에 한 레코드, `레코드명: .키 값 .키 값 ...` 형식. 56줄.
- `resistances`, `crit`, `weapon`(5단계, .atk .dmg lo hi .crit .spd), `armour`(5단계, .def .prot .hp .spd).
- `combat_skill`: `.id .level(0~4) .type(melee/ranged) .atk .dmg .crit .launch .target .is_crit_valid .effect "이름..." .per_battle_limit .move a b .heal lo hi .is_stall_invalidating .generation_guaranteed`
- `combat_move_skill`: `.id "move" .type "move" .move 1 1 .launch 4321`
- `launch`: 시전 가능한 **본인 랭크** 숫자 나열(예: `21`=2,1랭크, `4321`=전체). `target`: 대상 랭크 숫자 나열. 접두 `@`=아군 대상, `~`=전체 대상(광역). 대상이 빈 값이면 자신(예: bulwark_of_faith). 랭크 숫자 방향(1=맨 앞)은 이름/스킬 예시와 일치하나 정의 문서 확인은 못 함. [추측 약함]
- `tag`, `deaths_door`, `controlled`, `skill_selection`(.number_of_selected_combat_skills_max 4), `generation`(퀴크/캠핑 스킬 수) 등.
- 스킬 레벨 5개 행 -> 현재 스킬 레벨에 맞는 행을 골라야 한다.
- 캠핑 스킬은 이 파일 55~56줄에서는 못 찾았다(`camping_skill` 줄 없음). 캠핑 정의는 다른 파일일 가능성. [미확인]
### 4.2 몬스터 `monsters/<id>/<id>_A/<id>_A.info.darkest` [직접 봄: skeleton_common_A]
- `display .size`, `enemy_type .id`, `stats .hp .def .prot .spd .stun_resist ...`, `skill: .id .type .atk .dmg lo hi .crit .launch .target [.move] [.is_crit_valid]`, `monster_brain: .id <brain>`, `loot`, `initiative`, `death_class`, `life_link`, `battle_modifier`, `wave_spawning`. 몬스터 변종은 _A/_B/_C 폴더.
### 4.3 몬스터 AI `raid/ai/base.monster_brains.json` [직접 봄]
- 진짜 JSON. brain id 165개(파일 내 `"id":` 수). 각 brain: `skill_cooldowns`, `skill_selection_desires`, `target_selection_desires`. 확인한 desire type과 개수: specific_skill 331, random_target 183, marked_target 91, performing_turn_skill 53, resistance_target 51, stun_skill 29, stunned_target 28, stress_target 24, ally_alive_skill 17, health_target 16, ally_class_target 13, heal_skill 10, guaranteed 10, random_skill 7, ally_dead_skill 7, ally_actor_class_count 7, effect_key_status_skill 6, rank_target 4, preferred_skill 4, last_skill 3. 적 행동 예측기에 쓸 수 있다.
- DLC별로 brains 파일이 따로 있다(arena, crimson_court, shieldbreaker, color_of_madness 2개).
### 4.4 효과 `effects/base.effects.darkest` [직접 봄]
`effect: .name "..." .target "target|performer" .chance .on_hit .on_miss .duration .combat_stat_buff .pull .riposte ...` 형식. 스킬의 `.effect "이름"`이 이 이름을 참조한다. 버프는 `shared/buffs/base.buffs.json`.
### 4.5 전역 규칙 `shared/rules.json` [직접 봄: 앞부분]
순수 JSON(17KB). 명중 상하한(cutoffAlwaysHit 0.95 등), 치명타 배율 표, 치명타 스트레스 수치, 퇴각 확률(`combat_retreat_chance` 0.70, 시도당 +0.05, 퇴각 스트레스 20), `passed_turn_stress_dmg` 등. 시뮬레이션/평가에 쓸 상수.
### 4.6 캠페인 JSON [직접 봄: 파일 목록만]
`campaign/estate`, `quest/*.json`(퀘스트 생성/종류), `roster/*.json`, `town_events/*.json`, `progression.json`, `provision.json`. 내용 분석은 이번엔 안 함.

## 5. 한국어 로컬라이제이션 [직접 봄]
- `localization/koreana.loc2`(약 1MB, 이진)와 언어별 `.loc2`(english, french, german, italian, japanese, polish, russian, schinese, spanish, brazilian, czech). 같은 폴더에 원본 `*.string_table.xml`(heroes, curios, journal, names, dialogue 등)이 있다.
- XML은 `<entry id="...">` 아래 언어별 `<language id="koreana">` 블록에 CDATA 문자열이 들어 있다(예: `hero_class_name_crusader` -> 한국어 직업명, 스킬명은 `combat_skill_name_<직업>_<스킬>` 키). 영어 문자열 id로 한국어 표시명을 매핑 가능. 이 XML에서 koreana 블록이 모든 키에 완전한지는 확인 못 함.
- DLC별 로컬라이제이션도 `dlc/*/localization`에 있다. 게임 UI 언어가 한국어인지는 이 폴더만으로 알 수 없다(설정은 세이브/설정 파일 쪽, 미확인). 폰트 폴더에 중문 폰트 등이 보인다.

## 6. 설계에 대한 시사점
- 합법 행동 필터: 영웅 `launch`(본인 랭크) + `target`(대상 랭크, @/~ 규칙) + `per_battle_limit`/스킬 선택(4개)/스킬 레벨 행 선택 + 이동 스킬 `.move`. 이 파일들을 파싱하면 정적 필터 가능. 단 기절, 표식, 스턴된 적 등 동적 조건은 세이브/화면 상태가 필요.
- 파서는 `.darkest`(한 줄 레코드, 점 접두 키, 따옴표 문자열, % 값, 숫자열)와 JSON 두 종류면 충분해 보인다. 이 크기의 정의는 순수 파이썬으로 쉽게 읽을 수 있다.
- 설치 폴더에 DSON 변환기가 포함된 모드 관리자가 있다는 사실은 세이브 디코딩 경로 후보이나 라이선스/재사용 여부는 미확인(R3 참고).

## 7. 다음 요청 (이번엔 하지 않음)
- 세이브 폴더: `<Steam>\userdata\<ID>\262060\remote\` (F:가 아니라 Steam이 설치된 드라이브일 가능성, 사용자가 확인 필요). 이유: E2~E4(디코딩, 던전 중 갱신 시점). 복사본으로 작업하고 읽기 전용으로만 접근.
- 게임 빌드 번호 확인(Steam 라이브러리 속성 또는 게임 메인 화면 표기).
- 게임 UI 언어 설정이 한국어인지 확인.
