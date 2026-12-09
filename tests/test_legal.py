from dd_advisor.brain.base import enforce_legal
from dd_advisor.state import Action, RankedAction


def test_enforce_legal_drops_invented_actions():
    legal = [Action("skill", {"id": "smite", "target": 1})]
    ranked = [
        RankedAction(Action("skill", {"id": "smite", "target": 1}), 0.9),
        RankedAction(Action("skill", {"id": "smite", "target": 4}), 0.8),
    ]
    out = enforce_legal(ranked, legal)
    assert len(out) == 1
    assert out[0].action.params["target"] == 1
