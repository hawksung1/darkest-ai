---
name: dd1-save-inspection
description: DD1 세이브(profile_N, persist.*.json)를 복사본으로 디코딩하고 동작별 갱신 시점을 기록하는 절차. 게임이 있는 사용자 PC에서 사용자가 직접 하는 실험(E2~E4)에 사용.
---
안전 원칙: 원본은 열지 않는다. 항상 복사본으로 작업한다. 게임 실행 중 원본을 수정하지 않는다.

위치(Windows/Steam, 커뮤니티 보고): `...\Steam\userdata\<ID>\262060\remote\profile_N\` (N=슬롯). Steam Cloud 동기화에 주의.

절차:
1. 게임을 끈 상태에서 `profile_N` 폴더를 통째로 복사해 둔다 (백업).
2. 디코더(DarkestDungeonSaveEditor Java 도구 또는 ddsavelib)로 복사본을 JSON으로 디코딩한다. 이름 파일(`names` 명령으로 설치/모드 폴더에서 생성)을 쓰면 해시가 문자열로 보인다. 디코딩 결과를 다시 인코딩해 게임에 쓰지 않는다.
3. 갱신 시점 기록: 한 동작(방 이동, 전투 시작, 스킬 1회, 퇴각) 전후로 폴더의 파일 수정 시각과 크기를 기록하고, 바뀐 파일만 디코딩해 diff한다.
4. 기록 표: 시각 / 게임 내 동작 / 바뀐 파일 / 바뀐 필드.
