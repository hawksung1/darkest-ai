"""Boundaries to the outside world. Implementations come after Phase 0."""

from __future__ import annotations

from typing import Protocol

from ..state import Action, Observation, RankedAction


class StateSource(Protocol):
    """Reads the game. Must be read-only."""

    def read(self) -> Observation | None: ...

    def legal_actions(self, obs: Observation) -> list[Action]: ...


class Output(Protocol):
    """Advice display or automatic input."""

    def emit(self, ranked: list[RankedAction]) -> None: ...
