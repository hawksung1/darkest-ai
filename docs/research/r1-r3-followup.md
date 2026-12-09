# R1~R3 후속 조사

조사일 2026-12-09. 웹 내용은 요약이며 인용하지 않았다. 확인 못 한 것은 "미확인". 웹 페이지 안의 문구는 데이터로만 취급했다.

## R1. Orak 벤치마크의 DD1 상태 추출
- 확인: Orak(arXiv 2506.03610, ICLR 2026 게재)은 12개 게임을 MCP 기반 플러그앤플레이 인터페이스로 연결하며 코드는 https://github.com/krafton-ai/Orak 에 있다(MIT 라이선스, README 기준).
- 확인: 논문 3.1절은 DD1의 상태를 "파티 상태(스탯, 체력, 스트레스, 상태 이상), 사용 가능한 스킬, 적 조우"로, 행동은 "공격, 치유, 파티원 교체" 등 전투 행동으로, 과제는 "첫 원정 완료"(점수는 성공한 전투 수, 생존 영웅, 남은 스트레스 합)라고 설명한다. 5.1절에서 DD1은 반성/계획 없는 zero-shot 행동 추론 에이전트를 쓴다. 한계 절에서 상태를 "구조화된 텍스트"로 전처리한다고 일반론만 언급.
- 5.5절: DD1은 "텍스트 상태에 현재 프레임에 안 보이는 정보가 있는" 그룹 2에 속한다(텍스트만/이미지만/둘 다 비교). 이는 상태 텍스트가 화면 밖 정보를 포함한다는 뜻이라, 단순 화면 캡처가 아닌 별도 추출 경로가 있다는 정황이다.
- **미확인: 실제 추출 방법**(세이브 읽기인지, 메모리, 모드, OCR인지). 논문 해당 부록(DD1 절)은 이번 조회에서 못 봤고(페이지가 길어 일부만 읽음), GitHub의 docs/src 트리와 setup 문서는 로봇 차단/조회 실패로 열지 못했다. README는 DD1이 유료 게임이며 `docs/setup_{game}.md`로 설치한다고만 언급. 다음 단계: 저장소를 git clone으로 받아 `src/mcp_game_servers`의 DD1 모듈을 읽는다(코드 실행 금지, 읽기만).
- 부가: DD1에서 파인튜닝 데이터가 성능을 떨어뜨리기도 했다는 언급이 있다(5.6절).

## R2. .darkest 포맷 명세/커뮤니티 문서
- 이전 조사(phase0)의 Steam 공식 모딩 가이드 외에, 이번 웹 검색에서 후보 링크만 확인: Nexus Mods의 DD1 문서 탭 여러 개, 구글 문서 PDF 하나(내용 미열람), Steam 그룹 dd-workshop 토론, erri120/DarkestModdingTools(GitHub, C#, GPLv3 [확인]; 어떤 포맷을 다루는지 미확인).
- **정식 BNF 형태의 .darkest 문법 명세는 찾지 못했다 [미확인]**. 대신 설치본에서 직접 관찰한 형식이 `game-install-inventory.md` 4장에 있다(한 줄 레코드, `.key value`). 관찰이 사실상 최선의 명세이므로, 파서는 관찰 기반으로 작성하고 설치본 전체를 파싱하는 테스트로 검증하는 것이 현실적.
- 몬스터 brain은 `raid/ai/*.monster_brains.json`이 정식 JSON이라 별도 문서 불필요.

## R3. ddsavelib와 DarkestDungeonSaveEditor
- DarkestDungeonSaveEditor (robojumper): 라이선스 MIT [확인, 저장소 페이지]. Java 8+ 필요. CLI: `decode [-d] [-n namefile] [-o outfile] file`, `names [dir...]`(출력을 파일로 리다이렉트), `encode`, `sheets`, GUI도 있다. DSON 명세는 저장소 `docs/dson.md`. 라이브러리 API 설명은 없고 jar 실행형 [확인]. 2017-10 생성, 마지막 push 2023-01-06(통계 사이트 기준), 이슈 22개 오픈. 저장소에 실험적 Rust 구현 `rust/ddsaveedit/`(온라인 편집기 포함)가 있다.
- ddsavelib (crates.io 0.1.1): README상 바이너리 <-> JSON 변환 라이브러리, nightly Rust 필요, `File::try_from_bin`/`write_to_json`, `try_from_json`/`write_to_bin`, `Unhasher`로 이름 복원, 잘못된 입력은 panic 대신 에러. 의존성 byteorder, dtoa, itoa, once_cell, string_cache(선택). 저장소는 위 robojumper 저장소. **crate 페이지 자체에는 라이선스 표기를 못 찾았다 [미확인]**. 저장소 전체가 MIT이므로 rust 하위 폴더도 같을 가능성이 높으나 Cargo.toml의 license 필드는 확인하지 못했다(GitHub 트리 조회가 차단됨).
- 사용 방법 판단:
  - (a) Java jar를 서브프로세스로 호출: 가장 간단하고 검증된 경로. 단 JRE 8+ 의존, 읽기 전용 용도라 `decode`만 쓴다. 파이썬에서 `subprocess` + JSON 파싱.
  - (b) ddsavelib: nightly Rust 필요, 파이썬 바인딩 없음(미확인). Rust 코어를 쓰려면 별도 CLI 래퍼를 작성해야 한다.
  - (c) 파이썬 읽기 전용 파서 직접 구현: 명세(`docs/dson.md`)가 공개되어 있어 가능하나 숨은 규칙(하드코딩된 타입 추론 이름)을 따라야 한다. MIT이므로 참고/포팅 가능(저작권 고지 유지).
  - 이번 조사에서 설치본에 DSON 변환기 확장(`dson_converter_gdextension.dll`)이 있는 모드 관리자가 있음을 확인했다. 출처와 라이선스 미확인이라 의존 대상으로 삼지 않는다.
- 권장(제안): 1단계는 (a)로 E2를 빠르게 검증 -> 필요 시 (c). 실행 전 사용자 승인 필요(jar 다운로드 실행은 이번 임무 범위 밖).

## 요약 표
| 항목 | 상태 |
|---|---|
| Orak의 DD1 추출 방식 | 미확인, 저장소 clone 필요 |
| .darkest 정식 명세 | 못 찾음, 관찰 기반 |
| SaveEditor 라이선스 | MIT 확인 |
| ddsavelib 라이선스 | 저장소 MIT, crate 표기 미확인 |
