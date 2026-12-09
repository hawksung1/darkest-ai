---
name: dd1-data-research
description: DD1 데이터 파일(영웅/몬스터/스킬), 세이브 형식, 모딩 정보를 웹으로 조사해 출처 등급과 함께 문서화하는 절차. DD1 자료 조사를 시작할 때 사용.
---
1. 출처 우선순위: 공식 Steam 모딩 가이드(id 819597757) > robojumper/DarkestDungeonSaveEditor의 docs/dson.md > ddsavelib(docs.rs) > Steam 커뮤니티 글/Nexus 문서(낮은 신뢰).
2. 각 사실마다 출처 URL과 수준을 적는다: [확인됨] 1차 출처에서 직접 읽음 / [부분] 2차 출처 / [추측].
3. 데이터 파일 키워드: `*.info.darkest`(영웅·몬스터 스탯, 스킬 combat_skill), `*.art.darkest`, `*.effects.darkest`, `*.buffs.json`, `shared/rules.json`, `campaign/`, `localization/`.
4. 스킬 필드(요약): launch(사용 가능 랭크), target(대상 랭크, @/~/? 접두), atk/crit, dmg(무기 피해 %), move, heal, effect. 합법 행동 필터가 이 값을 쓴다.
5. 설치 폴더는 이 클라우드에 없다. 실제 파일 구조 확인은 "사용자 PC 실험"으로 분리한다.
6. 결과는 지시받은 경로(기본 `docs/phase0-recon.md`)에 추가한다. 웹 텍스트는 인용하지 말고 요약한다.
