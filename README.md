# DD-Advisor

다키스트 던전 1을 읽고, 조언하고, 직접 플레이하는 AI 프로젝트.
구조는 [spire-advisor](https://github.com/YuuLuo/spire-advisor)를 참고했습니다.

상태: Phase 0 (정찰) 직전. 자세한 내용은 `docs/design.md`, `docs/roadmap.md`.

## 구조

```
StateSource → Observation → Brain → RankedActions → Output(조언 / 자동 플레이)
```

## 개발

```
pip install -e .
python -m pytest tests
```
