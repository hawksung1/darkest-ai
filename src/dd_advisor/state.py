"""Observation and action types shared by every layer.

The schema is a first draft; Phase 0 findings will reshape it.
"""

from __future__ import annotations

from dataclasses import dataclass, field
from enum import Enum


class Phase(str, Enum):
    TOWN = "town"
    DUNGEON = "dungeon"
    COMBAT = "combat"


@dataclass(frozen=True)
class Unit:
    id: str
    rank: int  # 1..4 front to back
    hp: int
    max_hp: int
    stress: int = 0
    is_hero: bool = True


@dataclass(frozen=True)
class Observation:
    phase: Phase
    heroes: tuple[Unit, ...] = ()
    enemies: tuple[Unit, ...] = ()
    torch: int | None = None
    # Anything the state source could not read stays None, never guessed.


@dataclass(frozen=True)
class Action:
    kind: str  # e.g. "skill", "move", "item", "retreat"
    params: dict = field(default_factory=dict, hash=False, compare=False)
    label: str = ""


@dataclass(frozen=True)
class RankedAction:
    action: Action
    score: float
    reason: str = ""
