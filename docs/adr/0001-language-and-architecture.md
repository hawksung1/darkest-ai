# ADR 0001 — 구현 언어(단일 언어)와 런타임 구조

- 상태: 제안됨 (헤드/사용자 승인 대기). 승인되면 "채택됨"으로 바꾼다.
- 작성일: 2026-12-09
- 관련: `docs/design.md` 0장(확정된 결정), `docs/phase0-recon.md`, `docs/roadmap.md`

표기: [확인됨] 1차 출처(공식 문서, crate 메타데이터, 저장소 README)에서 직접 읽음. [부분] 2차 출처 또는 간접 근거. [미확인] 확인하지 못함. [추정] 일반 지식/경험에 기반한 판단. 웹 내용은 요약이며 인용하지 않았다. 버전/날짜는 2026-12 조사 시점 기준이며, 일부 페이지는 저장된 사본(2026-09~12 수집)으로 읽었다.

## 1. 맥락

사용자 확정 사항 (되돌리지 않음):
- 대상은 Steam으로 설치한 DD1을 그대로 실행하는 Windows 환경 (개발자 PC: `F:\steam\steamapps\common\DarkestDungeon`).
- 언어는 "가장 가볍고 최적화된 언어".
- **프로젝트 전체를 선택한 언어 한 가지로 통일한다.** 세이브 파서, 게임 데이터 파서, 상태 읽기, 오버레이, 입력, 시뮬레이터, 추론, 학습까지 모두. Java 같은 다른 런타임 의존성은 제품 의존성으로 두지 않는다 (개발 중 대조 도구로도 제품 의존성에 넣지 않음).
- 자동 플레이 범위는 게임 전체(마을, 던전, 전투). 최종 목표는 게임 클리어.
- 조언 모드와 자동 플레이 모드 둘 다.
- 다른 사람이 설치해 쓸 수 있어야 한다.
- 실시간 판단은 설치 파일 안의 로컬 추론이 기본이며 API 호출이 없다. LLM은 선택 기능 (API 비용을 원하지 않음).
- 학습용 로컬 GPU는 성능이 낮다 → 학습은 CPU 위주, 작은 모델.
- 플레이 기록은 직접 구하거나 스스로 학습해야 한다.

이 결정들에서 나오는 기술 요구:

| # | 요구 | 비고 |
|---|---|---|
| R0 | **단일 언어** (런타임 + 개발 도구 + 학습) | 이번 ADR의 가장 강한 제약 |
| R1 | 화면 캡처 (게임 창, 수~수십 fps) | 세이브만으로는 전투 중 상태가 부족할 가능성이 큼 (E3 미확인) |
| R2 | OS 입력 주입 (클릭/키) + 전역 단축키(비상 정지) | 게임 수정 없이 조작하는 유일한 경로 |
| R3 | 바이너리 세이브(DSON) 파싱 + `.darkest` 텍스트 데이터 파싱 | 읽기 전용 |
| R4 | 실시간 오버레이 (투명, 클릭 통과, 항상 위) 또는 별도 창 | 조언 표시 |
| R5 | 단일 실행파일 배포, 설치 의존성 최소 | 다른 사람이 설치해야 함 |
| R6 | 로컬 ML 추론 (화면 인식, 전투 정책), CPU, 네트워크 없음 | 작은 모델 |
| R7 | ML **학습** (CPU 위주, 작은 MLP/CNN, RL) | R0 때문에 같은 언어여야 함 |
| R8 | 전투 시뮬레이터, 병렬 대량 실행 | 자기 학습 데이터의 1순위 원천. 속도 = 학습량 |
| R9 | 에이전트 팀이 안정적으로 작성/테스트 가능 | 컴파일러/린터가 실수를 잡아 주는 쪽이 유리 |
| R10 | (선택) LLM 호출 | HTTPS + JSON, 기본 꺼짐 |

R0의 해석 (사용자 확인 권장):
- Windows OS API(Win32/WinRT: 캡처, SendInput, 내장 OCR)를 그 언어에서 호출하는 것은 "다른 런타임 의존성"이 아니라 OS 기능 사용으로 본다.
- 그 언어 생태계의 라이브러리라도 다른 언어의 큰 네이티브 런타임을 끌고 오는 것(예: ONNX Runtime C++ DLL, LibTorch)은 R0의 취지에 어긋나므로 피한다.
- 표준 빌드 도구(컴파일러, 링커)는 의존성으로 세지 않는다.

참고 [확인됨]: spire-advisor의 판단 서버는 LLM API가 아니라 로컬 강화학습 모델(SpireNet, PyTorch `.pt` 체크포인트)이며 API 키가 필요 없다. 서버는 Python + torch + numpy, 게임 모드는 C#(.NET 9)이다. 즉 spire-advisor 자체는 2개 언어 + 무거운 Python 런타임 구조다. 학습 방법/데이터는 별도 SpireNet 프로젝트에 있으며 이번에 [미확인].

게임 쪽 제약: DD1은 게임 안에서 코드를 돌리는 모드가 없다 [부분, phase0-recon 1장]. 따라서 외부 프로그램 하나가 세이브/화면을 읽고 OS 입력으로 조작하는 구조가 된다.

## 2. 후보 비교 (단일 언어 기준)

### 2.1 요구별 생태계 근거

| 요구 | Rust | Python | C++ | C# (.NET) | Go |
|---|---|---|---|---|---|
| R1 캡처 | `windows-capture` 2.0.1 (MIT, Windows Graphics Capture + DXGI 복제, 프레임 콜백) [확인됨] | 같은 라이브러리의 Python 바인딩 존재 [확인됨], mss/dxcam 등 | WGC/DXGI 직접 | WinRT 캡처 직접 [추정] | robotgo: cgo+MinGW 필요(순수 Go 백엔드는 실험적) [확인됨] |
| R2 입력/단축키 | `enigo` 0.6.1 (MIT, `windows` crate의 KeyboardAndMouse 기능 사용) [확인됨], `global-hotkey` 0.11 (Windows는 Win32 메시지 루프 필요) [확인됨], 또는 `windows` crate 직접 | pydirectinput 등 [추정] | 직접 | P/Invoke | robotgo (cgo) |
| R3 DSON | 자체 파서. `ddsavelib`(Rust, 참고 가능, 아래 2.3) | 자체 파서 | 자체 파서 | 자체 파서 | 자체 파서 |
| R4 오버레이 | `egui_overlay` 0.9.0 (MIT, 투명 + 필요 없을 때 마우스 통과, Windows 지원, 마지막 릴리스 2024-11) [확인됨] 또는 Win32 직접 | tkinter/Qt [추정] | Win32/D2D 직접 | WPF/WinForms 쉬움 [추정]. Native AOT는 내장 COM 불가 등 제약 [확인됨] | GUI 생태계 약함 [추정] |
| R5 단일 exe | 정적 링크 단일 exe가 일반적 [추정] | PyInstaller 등 번들, 수십~수백 MB, 시작 느림 [추정]. spire-advisor도 사용자에게 Python+torch 설치/동봉을 요구 [확인됨] | 가능, 빌드 체인 부담 | Native AOT 단일 파일, 런타임 포함으로 크기 증가 [확인됨] | 순수 Go면 단일 exe |
| R6 추론 (같은 언어) | burn: `flex`(순수 Rust, 네이티브 의존 없음) / `cpu`(CubeCL, LLVM JIT) 백엔드 [확인됨]. candle: 최적화된 CPU 백엔드, 추론 중심 [확인됨] | PyTorch/NumPy (C++ 네이티브 런타임 동반) | LibTorch C++ API (대형 DLL) [추정] | TorchSharp = LibTorch 래퍼 [확인됨] → R0 위반 소지 | 아래 R7 참고 |
| R7 학습 (같은 언어) | burn 0.22.1 (2026-10, MIT/Apache, autodiff, Learner, 활발히 개발 중이며 호환성 깨지는 변경 예고) [확인됨]. RL: thrust-rl 0.4.0 (2026-07, PPO/A2C/DQN/SAC 등, Burn 기반, Rayon/Tokio 환경 병렬) [확인됨], ember-rl 0.3.4 (2026-03, PPO/DQN 이산 행동, Burn 기반) [확인됨], rl4burn 0.1.1 (PPO/DQN/masked PPO 등) [확인됨]. 모두 초기 단계 | 최상 (PyTorch, SB3 등) [추정: 널리 알려짐] | LibTorch C++ (가능하나 무거움, 생태계 얇음) [추정] | TorchSharp (LibTorch 동반, CUDA 패키지는 매우 큼) [확인됨] | gorgonia: README가 API 불안정 표기, Go 1.13 기준 문서 → 사실상 정체로 보임 [부분] |
| R8 시뮬레이터 병렬 | 네이티브 속도 + Rayon 등 데이터 병렬 [추정: 널리 알려짐] | 느림. 병렬은 멀티프로세스 필요(GIL) [추정] | 최고 | 빠름 | 빠름 (goroutine) |
| R9 에이전트 작성 안정성 | 컴파일러가 타입/메모리 오류를 강하게 잡음. 컴파일 느림 | 빠르나 런타임 오류가 늦게 드러남 | 메모리 안전 위험, 빌드 설정 실수 잦음 | 안정적 | 단순 |

### 2.2 종합 평가

| 후보 | R0 충족 | 가벼움/배포 | Windows 통합 | 추론 | 학습 | 시뮬레이터 | 판정 |
|---|---|---|---|---|---|---|---|
| **Rust** | 충족 (OS API 외 외부 런타임 없음) | 상 | 상 | 상 (burn `flex`로 단일 exe) | 중 (burn은 실사용 가능, RL crate는 초기) | 상 | **추천** |
| Python | 충족하나 런타임 자체가 무거움 | 하 | 중 | 상 (torch 동반) | 최상 | 하 (병렬 비용) | "가장 가벼운" 기준과 배포 기준에서 탈락 |
| C++ | 충족 | 중 (빌드 부담) | 최상 | 중 (LibTorch는 무거움) | 중하 | 최상 | 학습/개발 비용과 안전성 위험이 큼 |
| C# | 학습에 LibTorch 필요 → 사실상 미충족 | 중 | 상 | 중 | 중 (TorchSharp) | 상 | 가볍지 않고 R0와 충돌 |
| Go | 충족하려면 캡처/입력/ML을 자체 구현해야 함 | 상 | 중하 | 하 | 하 | 상 | 핵심 요구 R1/R4/R7이 약함 |

### 2.3 Rust만으로 ML 학습/추론이 가능한가 (R0의 핵심 위험)

**확인된 사실**
- burn 0.22.1(2026-10-20 릴리스, MIT/Apache-2.0)은 autodiff, 학습 루프(`Learner` 또는 직접 루프), 가중치 저장/로드(`burn-store`)를 제공한다. CPU 백엔드는 `flex`(순수 Rust, 네이티브 의존 없음)와 `cpu`(CubeCL, LLVM JIT, 커널 퓨전)이다. LibTorch 백엔드는 0.22에서 폐기 예고되었다. ONNX는 가져오기(Rust 코드로 변환)만 있고 지원 연산자가 제한적이다. 저장소는 "활발히 개발 중, 호환성이 깨지는 변경이 있을 것"이라고 명시한다.
- candle(MIT/Apache)은 학습 기능을 목록에 두지만 초점은 추론이며, 옵티마이저는 별도 crate에 의존한다.
- Burn 기반 RL crate가 여러 개 있다: thrust-rl 0.4.0(PPO 계열, A2C, DQN, SAC, 행동 복제, 자기 대전용 다중 에이전트 기능 일부 실험적, Rayon/Tokio 환경 병렬, 기본은 순수 Rust CPU 백엔드라고 기술), ember-rl 0.3.4(PPO/DQN 이산 행동, 2026-03 첫 릴리스, AI 도움으로 개발됐다고 명시), rl4burn 0.1.1(PPO/DQN/masked PPO/행동 복제 등 목록, 라이선스 페이지 미표시).
- 데이터 병렬 실행용 Rayon은 Rust 표준적인 crate다 (rayon 1.12) [확인됨: docs.rs 존재, 세부 미열람].

**미확인 / 위험**
- 위 RL crate들은 모두 1년 이내에 나온 초기 버전이고, 다운로드 수/실사용 사례/정확도 검증은 [미확인]. 특정 crate에 의존하기보다 **PPO(행동 마스킹 포함)를 burn 위에 직접 구현**하는 것을 기본안으로 하고, crate는 참고/대조용으로 쓴다. PPO 자체 구현량은 수백~천 줄 수준으로 본다 [추정].
- thrust-rl이 기본으로 쓴다는 NdArray CPU 백엔드와 burn 0.22의 `flex`/`cpu` 백엔드의 관계(버전 차이)는 [미확인].
- burn `cpu` 백엔드가 실행 시 LLVM 설치를 요구하는지, `flex` 대비 CPU 학습 속도가 얼마나 나은지 [미확인]. 배포 exe에는 `flex`(네이티브 의존 없음)를 우선 쓴다.
- burn의 잦은 호환성 변경: 버전을 고정하고(lockfile), 모델 저장 형식 변경 시 재학습/마이그레이션 비용을 감수한다 [확인됨: 저장소가 이전 레코드 형식 마이그레이션 경로를 언급].
- 작은 MLP/CNN을 CPU로 학습할 때 burn이 PyTorch CPU 대비 어느 정도 속도인지 [미확인] → PoC 필요 (후속 작업 7).
- 학습 결과 분석/시각화 도구(그래프, 노트북)는 Rust 생태계가 약하다 [추정]. 로그를 CSV/JSON으로 남기고 간단한 Rust 도구(egui 플롯 또는 HTML 리포트)로 본다.

**평가:** 이 프로젝트가 필요한 규모(구조화 특징 → 작은 MLP 정책, 화면 종류/아이콘 분류용 작은 CNN, CPU 학습)에서는 Rust 단일 언어 학습이 **가능하다고 판단하되, 생산성과 성숙도 위험이 실재한다** [추정 + 위 확인 사실]. 이 위험은 Phase 1 직후 PoC(후속 작업 7)로 조기에 검증한다. 같은 언어로 학습/추론하면 ONNX 변환 단계가 필요 없고(같은 모델 코드 + 저장된 가중치를 그대로 사용), 시뮬레이터와 학습 루프가 같은 프로세스에서 돌아 데이터 전달 비용이 없다는 이점도 있다.

### 2.4 대안 (사용자 선택용 "제안", 기본안 아님)

PoC에서 Rust 학습이 비현실적으로 판명되면 아래 중 하나를 사용자가 고른다. 지금 채택하지 않는다.

| 제안 | 내용 | 장점 | 비용 |
|---|---|---|---|
| P1 (기본안) | 전부 Rust, PPO 등은 burn 위에 직접 구현 | R0 완전 충족, 배포/개발 경계 단순 | 학습 쪽 생산성 낮음, burn 변경 추적 |
| P2 | 학습만 예외로 Python 허용 (배포물에는 미포함, 시뮬레이터는 Rust를 바인딩으로 사용, 모델은 파일로 전달) | 학습 생태계 최상 | R0 위반(학습 한정). 두 언어 유지, 모델 형식 변환(ONNX 등)과 Rust 쪽 추론기 필요 |
| P3 | 학습 모델 없이 규칙 + 탐색(시뮬레이터 기반 몬테카를로/트리 탐색)으로 전투 판단 | R0 충족, 학습 인프라 불필요, CPU 친화 | 판단 지연 증가, 마을/장기 계획은 규칙 의존. 클리어 성능 상한은 [미확인] |

참고: P3는 P1과 함께 쓸 수도 있다 (학습 정책 + 짧은 탐색). 이는 설계 선택지로 열어 둔다.

## 3. 결정 (제안)

**언어는 Rust 하나로 통일한다.** 런타임, 세이브/데이터 파서, 시뮬레이터, 학습, 추론, 개발 도구 모두. Windows x64 전용, 단일 프로세스. 배포물은 `dd-advisor.exe` 하나 + (필요 시) 모델 가중치 파일.

- 추론/학습: burn. 배포 exe는 `flex` 백엔드(순수 Rust). 학습은 CPU 백엔드 중 PoC에서 빠른 쪽. ONNX Runtime(`ort`), LibTorch 같은 외부 네이티브 런타임은 쓰지 않는다.
- RL: burn 위에 PPO(행동 마스킹) 직접 구현이 기본. 기존 RL crate는 참고/대조.
- 세이브: 자체 읽기 전용 DSON 파서. Java 도구는 어떤 형태로도 의존하지 않는다.
- Screen recognition must not depend on displayed game text (see 4.8). It relies on layout, icons, numbers and small classifiers. OCR is a last resort for digits only: Windows built-in OCR (OS API; recognizer languages depend on installed language packs [confirmed]) or a Rust implementation. `ocrs` (Rust) is an early Latin-only release [confirmed], acceptable at most for digits.

### 3.1 헤드 잠정 의견(Rust)과의 비교

동의: Rust가 단일 exe, 가벼움, Windows API 접근성, 시뮬레이터 속도를 만족하고, 단일 언어 제약 아래에서 학습까지 가능한 유일한 "가벼운" 후보다.

수정이 필요한 근거:
1. **ddsavelib는 그대로 의존할 수 없다.** nightly Rust 전용, 2020-07(0.1.1) 이후 릴리스 없음, crate 메타데이터에 라이선스 없음 (상위 저장소 DarkestDungeonSaveEditor는 MIT) [확인됨]. 같은 Rust라 R0와는 충돌하지 않지만, stable Rust로 읽기 전용 파서를 새로 쓰고 ddsavelib 코드는 참고(필요 시 MIT 고지와 함께 일부 이식)로만 쓴다. Rust 선택 근거로서 ddsavelib의 비중은 낮다.
2. **진짜 근거는 "단일 언어로 학습까지"와 "시뮬레이터 속도"다.** CPU 위주 자기 학습에서는 시뮬레이터 처리량이 곧 학습량이며, 시뮬레이터·학습 루프·추론을 한 언어/한 프로세스에 두면 변환 단계가 사라진다.
3. **최대 위험은 학습 생태계 성숙도다** (2.3). 처음 잠정 의견에는 없던 위험이며 PoC로 조기 검증하고, 실패 시 2.4의 제안을 사용자에게 올린다.
4. **크로스플랫폼은 목표가 아니다.** Windows 전용이므로 Win32/WinRT를 직접 쓴다.

## 4. 런타임 구조

### 4.1 프로세스

단일 프로세스, 스레드 분리. 게임 프로세스에는 아무것도 주입하지 않는다.

```
dd-advisor.exe
 ├─ [UI 스레드]       Win32 메시지 루프: 오버레이 창, 트레이 아이콘, 전역 단축키(RegisterHotKey)
 ├─ [관측 스레드]     세이브 감시(파일 변경 알림 → 복사본 디코딩) + 화면 캡처(WGC 프레임 콜백) → Observation
 ├─ [판단 스레드]     Observation → 합법 행동 생성 → Brain(규칙 / burn 모델 / 선택:LLM) → enforce_legal → RankedActions
 └─ [실행 스레드]     자동 플레이일 때만: 안전 게이트 → Actuator(SendInput) → 결과 확인(다음 관측과 대조)
        채널(mpsc)로 연결. 비상 정지 플래그는 원자 변수로 모든 스레드가 매 단계 확인.
```

- 비상 정지는 UI 스레드의 단축키에서 즉시 원자 플래그를 세우고, 실행 스레드는 입력 한 번마다 플래그를 본다. 판단이 오래 걸려도 입력은 멈춘다.
- 기본 구성의 판단 스레드는 로컬 추론만 한다(네트워크 없음). LLM을 켠 경우에만 시간 제한을 둔 호출을 하고, 실패/시간 초과 시 로컬 Brain으로 대체.
- 학습은 같은 워크스페이스의 별도 바이너리(`dd-train`)로 실행한다. 배포물에는 넣지 않는다.

### 4.2 Cargo 워크스페이스 (제안)

| crate | 역할 |
|---|---|
| `dd-core` | Observation/Action/RankedAction 타입, `enforce_legal`, 특징 벡터 변환, 공통 오류 |
| `dd-data` | `.darkest`/`.json` 게임 데이터 파서 (스킬 launch/target 등), 설치 경로 탐지 |
| `dd-save` | DSON 읽기 전용 파서, 이름 해시 복원, 세이브 폴더 탐지와 복사본/백업 관리 |
| `dd-vision` | 캡처, 화면 종류 분류, 전투/던전/마을 화면 요소 인식 |
| `dd-brain` | 규칙 Brain, 모델 Brain(burn 추론), 선택 LLM Brain, 장기 전략 |
| `dd-act` | Actuator(SendInput), 좌표 보정, 안전 게이트 |
| `dd-sim` | 전투 시뮬레이터 (`dd-data`의 규칙 재사용), Rayon 병렬 배치 실행 |
| `dd-train` (bin) | 자기 학습(PPO 등), 모방 학습, 평가. `dd-sim`과 같은 프로세스 |
| `dd-tools` (bin) | 세이브 덤프, 데이터 덤프, 화면 라벨링, 로그 리포트 등 개발 도구 |
| `dd-advisor` (bin) | 배포 exe: 설정, 오버레이, 단축키, 스레드 조립, 로그 |

### 4.3 오버레이

- 1안: 게임 창 위에 투명, 항상 위, 클릭 통과 창 (`egui_overlay` 또는 Win32 layered window 직접). 게임 창 위치를 따라간다.
- 2안(대체): 별도 일반 창 (보조 모니터용). 전체화면 독점 모드에서 오버레이가 가려지는 경우를 위한 경로.
- DD1의 전체화면 방식, 창/테두리 없는 창 모드에서 오버레이와 캡처가 정상인지는 [미확인] → 실험 E5에 추가 필요. 우선 권장 설정은 창 모드 또는 테두리 없는 창 모드.

### 4.4 ML 추론과 모델 파일

- 모델 코드는 `dd-core`/`dd-brain`에 한 번 정의하고 학습(`dd-train`)과 추론(`dd-advisor`)이 같은 정의를 쓴다. 가중치는 burn 저장 형식 파일.
- 추론 백엔드: `flex`(순수 Rust). 목표: CPU 한 코어에서 판단 1회 수십 ms 이내 [추정: PoC로 확정].
- 모델 파일은 exe에 포함(작을 때) 또는 exe 옆 `models/` 폴더. burn 버전 변경으로 형식이 바뀌면 모델과 exe를 같이 배포한다.

### 4.5 판단 실행 위치: 로컬 기본, LLM은 선택

- **기본 구성은 네트워크 호출이 전혀 없다.** 인터넷이나 API 키 없이 조언/자동 플레이 전체가 동작해야 한다.
- LLM은 선택 기능, 기본 꺼짐. 켜는 경우 (a) 사용자가 넣은 API 키 또는 (b) 사용자가 따로 설치한 로컬 LLM 서버. 어느 쪽도 배포물에 포함하지 않는다. 로컬 LLM 서버 호환성은 [미확인].
- LLM 사용 시: 호출당 시간 제한, 세션 비용 상한, 실패 시 로컬 Brain 대체, 출력은 반드시 `enforce_legal` 통과. 키를 저장소/로그에 남기지 않는다.
- 용도는 조언 설명문과 실험 비교로 한정하고 자동 플레이 필수 경로에 두지 않는다.

### 4.6 읽기 전용과 안전 원칙의 구현 위치

- 세이브는 게임 폴더에서 직접 열지 않고, 변경 감지 후 앱 데이터 폴더로 복사한 뒤 복사본을 파싱한다 (CLAUDE.md 규칙 1).
- 자동 플레이 시작 시와 원정 복귀 시 세이브 폴더 전체를 앱 데이터 폴더에 타임스탬프 백업한다.
- 실행 스레드는 "게임 창이 전경인가, 인식된 화면 종류가 예상과 같은가"를 매 입력 전에 확인하고, 아니면 멈춘다.
- DSON 파서 검증은 Java 도구 없이 한다: (1) 공개 명세 기준 단위 테스트, (2) 같은 언어인 ddsavelib의 디코딩 로직을 테스트 전용 참고 구현으로 이식해 대조(MIT 고지), (3) 게임 화면에 보이는 값(금, 영웅 이름/레벨)과 대조.

### 4.7 학습 방식과 데이터 확보

학습은 `dd-train`(Rust, CPU 위주, 작은 모델)에서 하고, 결과 가중치를 배포 exe가 읽는다.

| 순위 | 데이터 원천 | 얻는 것 | 장점 | 단점/위험 | 판정 |
|---|---|---|---|---|---|
| 1 | **시뮬레이터 기반 자기 학습(RL)** | 전투 정책/가치 함수, 이후 원정 단위로 확장 | 데이터 무제한, 사람 데이터 불필요, Rayon으로 CPU 코어 수만큼 병렬. 초당 수천 전투 이상도 가능할 것으로 봄 [추정] | 시뮬레이터 충실도가 상한 (몬스터 desire 규칙, 확률, 상태 이상 재현). 실제 로그로 검증 필수. 마을/장기 계획은 시뮬레이션 범위가 커서 후순위 | **1순위** |
| 2 | **사용자 본인 플레이 기록 (조언 모드 로그)** | (관측, 사용자가 실제로 한 행동, 결과) 쌍. 모방 학습, 시뮬레이터 검증, 평가 | 실제 게임 분포, 추가 구현은 로그 기록뿐 | 양이 적고 느림, 사용자 수준이 상한. 사용자 행동은 관측 차이로 추론해야 함(정확도 미확인) | **2순위.** 동의 후 로컬 저장만 |
| 3 | 영상 기반 추출 (YouTube 등) | 다른 사람의 행동 시퀀스 | 고수 플레이 다양성 | 구현 비용 큼(해상도/UI/언어/모드 차이, 행동 추론, 편집 영상). 내려받기는 플랫폼 약관/저작권 문제 가능 [미확인: 약관 미검토]. 품질 불균일 | **후순위/선택** |
| - | 규칙 Brain 자기 데이터 | 시뮬레이터/실게임에서 규칙 Brain의 기록 | 초기 정책 사전학습(모방)에 값쌈 | 규칙 수준을 넘지 못함 | 1순위의 초기값 |

CPU 학습 전제의 설계 결과: 관측을 이미지가 아니라 구조화된 특징 벡터(유닛 랭크/HP/스트레스/상태 이상/스킬 사용 가능 여부 등)로 만들어 작은 MLP로 학습하고, 불법 행동은 마스킹한다(합법 행동 필터와 같은 규칙 사용). 화면 인식 모델은 정책 모델과 분리해 작게 유지한다.

### 4.8 i18n (English, added 2026-12-09 by user decision)

Localization is deferred, but the mechanism exists from day one.
- **Tool UI strings**: every user-visible string (overlay, tray menu, dialogs, log messages shown to users, README-referenced messages) goes through a message-key lookup. English is the default catalog compiled into the exe; locale files (e.g. `locales/<lang>.ftl` or similar) can be added later without code changes. Crate choice (e.g. a Fluent-based crate vs. a small in-house key/value catalog) is [unverified] and left to implementation; a small in-house catalog is acceptable to keep dependencies minimal.
- **Game-side identity**: heroes, classes, skills, monsters, items, quirks, dungeons and buildings are identified by the game's **internal English IDs** (as found in the data files and save fields), never by displayed text. Display names, if shown, are looked up from the game's own localization files by ID [unverified: location/format of DD1 string tables, to be checked in E1].
- **Consequence for vision**: recognizers must not read localized text to decide state or targets. Use positions, icons, colors, digits and IDs from saves. This keeps the tool working with any game language (the game ships many languages, including Korean). Templates containing text are not allowed as the only signal.
- **Logs and training data** store internal IDs only, so data collected on one game language is reusable on another.
- Advice explanations are generated from message keys + parameters (IDs, numbers), not free text, so they can be localized later. Optional LLM explanations are the exception and are labeled as such.

## 5. 결과와 위험

좋은 점: 언어 하나로 전 구간 유지, 배포 단순(설치 프로그램 없이 exe), API 비용 없는 로컬 판단, 빠른 캡처/인식 루프, CPU 자기 학습에 필요한 시뮬레이터 속도, 학습/추론 간 모델 변환 불필요, 강한 타입으로 합법 행동 필터 같은 불변식을 강제하기 쉬움.

위험 (높은 순):
1. **Rust ML 학습 생태계 성숙도** (2.3): burn의 호환성 변경, RL crate 초기 단계, CPU 학습 속도 미확인. 완화: 버전 고정, PPO 직접 구현, 조기 PoC, 실패 시 2.4 제안 상정.
2. **화면 인식/입력 미확인** (E5/E6): SendInput 수신 여부, 오버레이 표시 여부. 게임이 관리자 권한으로 실행되면 일반 권한 프로그램의 입력이 막히는 Windows 동작(UIPI)이 있다 [추정: 일반 Windows 지식, 이 게임에서 미검증].
3. **시뮬레이터 충실도**: 자기 학습 1순위의 상한. 실게임 로그 대조가 필수.
4. 개발 속도: Python보다 느리다. 컴파일러 검사로 에이전트 실수를 줄이는 이점과 상쇄.
5. `egui_overlay` 마지막 릴리스가 2024-11 [확인됨]. 유지 중단 시 Win32 layered window 직접 구현.
6. Windows Graphics Capture의 최소 Windows 버전 [미확인] (Windows 10 후기 빌드 이상으로 알려짐 [부분]).
7. 사용자 PC에는 Rust 툴체인이 필요 없다(배포 exe). 개발자/CI는 Windows MSVC 툴체인 필요.

## 6. 후속 작업 (이 ADR 범위 밖, 담당 팀이 처리)

1. 하네스 전환: `pyproject.toml` 제거, `CLAUDE.md` 명령어(pytest/ruff → `cargo test`/`cargo clippy`/`cargo fmt --check`)와 규칙 5의 예외 문구(pip → cargo crates.io), `.github/workflows/ci.yml`(windows-latest 빌드 + 순수 로직 테스트), `run-checks` 스킬, `harness-changelog.md`. (하네스 팀, 의미 변경이므로 헤드 승인 절차)
2. `.claude/skills/dd1-save-inspection` 등 Java 도구(DarkestDungeonSaveEditor)를 쓰는 절차를 "Rust `dd-tools` 세이브 덤프"로 교체 (도구가 생기기 전까지는 실험 E2를 보류 또는 '디코딩 없이 파일 수정 시각/크기만 기록'으로 축소). (하네스 팀)
3. `src/dd_advisor/`의 Python 초안 스키마(state/brain/io)와 `tests/test_legal.py`를 `dd-core`로 이식하고 Python 코드는 삭제 (R0). (구현 팀)
4. Cargo 워크스페이스 골격(4.2), MSRV/edition, 릴리스 빌드 설정(정적 CRT, LTO), burn 버전 고정. (구현 팀)
5. `dd-save` 읽기 전용 DSON 파서 + ddsavelib 참고 구현 이식 대조 테스트(MIT 고지). (구현 팀)
6. 설치/세이브 경로 탐지: 레지스트리의 Steam 경로 → `libraryfolders.vdf` → app 262060 → 설치 폴더, `userdata\<id>\262060\remote\profile_N`. `steamlocate` 2.0.1(MIT로 보임 [부분]) 사용 또는 직접 구현. (구현 팀)
7. **ML PoC (최우선 위험 검증)**: burn `flex`/`cpu`로 (a) 작은 MLP를 CPU 학습, (b) 마스킹 PPO를 장난감 환경에서 직접 구현해 수렴 확인, (c) Rayon 병렬 환경 실행 처리량 측정, (d) `flex` 추론 지연 측정. 실패 기준과 결과를 ADR 보완으로 기록. (구현 팀 + opus 검토)
8. 캡처/입력/오버레이 PoC: `windows-capture`로 DD1 창 캡처, SendInput 클릭 수신, 창 모드별 오버레이 표시. 사용자 PC 필요 → `docs/phase0-recon.md` E5/E6에 항목 추가. (조사 팀 + 사용자)
9. `docs/phase0-recon.md` 갱신: R3를 "ddsavelib: nightly/2020/라이선스 메타데이터 없음 → 참고용, 자체 파서"로, E2 절차에서 Java 도구 의존 제거. (조사 팀)
10. 로그 형식에 "사용자 행동 추정" 필드 포함 (4.7의 2순위 데이터). 로컬 전용, 동의 후 켬. (구현 팀)
11. `dd-sim` 설계 문서: 재현 범위(전투 → 원정), 몬스터 desire 규칙, 실게임 로그 대조 방법, 학습 루프 인터페이스. (설계 팀)
12. SpireNet 학습 방식 조사(시뮬레이터 구조, CPU/GPU 요구) — 우리 학습 설계 참고. (조사 팀)
13. i18n scaffolding (4.8): message-key lookup + English default catalog in `dd-core` or a small `dd-i18n` crate; lint/test that forbids hard-coded user-visible strings outside the catalog. (implementation team)
14. Locate DD1 string tables (localization files) in the install folder and confirm they map internal IDs to display names; add to E1. (research team + user)

## 7. 확인 출처 (요약, 2026-12 조회)
- docs.rs: `ddsavelib` 0.1.1, `windows-capture` 2.0.1, `ort` 2.0.0-rc.15(비교용), `enigo` 0.6.1(Cargo.toml), `global-hotkey` 0.11.0, `burn` 0.22.1, `thrust-rl` 0.4.0, `ember-rl` 0.3.4, `rl4burn` 0.1.1, `rayon` 1.12
- lib.rs: `egui_overlay` 0.9.0, `steamlocate` 2.0.1
- GitHub README: `robojumper/DarkestDungeonSaveEditor`, `tracel-ai/burn`, `huggingface/candle`, `robertknight/ocrs`, `pykeio/ort`, `go-vgo/robotgo`, `gorgonia/gorgonia`, `dotnet/TorchSharp`, `YuuLuo/spire-advisor`
- Microsoft Learn: `OcrEngine.AvailableRecognizerLanguages`, .NET Native AOT 배포 문서
