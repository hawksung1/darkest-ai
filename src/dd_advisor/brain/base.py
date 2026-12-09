from __future__ import annotations

from typing import Protocol

from ..state import Action, Observation, RankedAction


class Brain(Protocol):
    def rank(self, obs: Observation, legal: list[Action]) -> list[RankedAction]: ...


def enforce_legal(ranked: list[RankedAction], legal: list[Action]) -> list[RankedAction]:
    """Drop anything a Brain proposes that is not currently legal.

    Applies to every Brain, including an LLM that may invent actions.
    """
    legal_keys = {(a.kind, tuple(sorted(a.params.items()))) for a in legal}
    return [
        r
        for r in ranked
        if (r.action.kind, tuple(sorted(r.action.params.items()))) in legal_keys
    ]
