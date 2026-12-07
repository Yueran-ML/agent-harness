"""Syncs of files that are written down instead of done, as one platform or another asks for them.

On macOS a file is synced through the module ``fcntl``, and elsewhere through ``os.fsync``
(:func:`columbina.files.synced`). A test says which platform it plays, and the module ``fcntl``
of macOS is stood in for, so that a test of macOS runs on every system. What either is asked
is written down, and nothing reaches the disk.
"""

import os
import sys
from dataclasses import dataclass
from types import ModuleType

import pytest

__all__ = ["BARRIER", "FULL", "Asked", "watched"]

FULL = 51
"""``F_FULLFSYNC`` of macOS: the disk puts what it holds in its cache on the medium."""

BARRIER = 85
"""``F_BARRIERFSYNC`` of macOS: what was written reaches the medium before what comes later."""


@dataclass(frozen=True, slots=True)
class Asked:
    """One sync that was asked for.

    Attributes:
        how: ``"fcntl"`` or ``"fsync"``.
        descriptor: The file.
        command: What ``fcntl`` was asked to do, or ``None`` for ``fsync``.
    """

    how: str
    descriptor: int
    command: int | None = None


def watched(
    monkeypatch: pytest.MonkeyPatch, platform: str, refused: dict[int, int] | None = None
) -> list[Asked]:
    """Play a platform and write its syncs down, in the list that is returned.

    Args:
        monkeypatch: Undoes all of it when the test ends.
        platform: What ``sys.platform`` says meanwhile.
        refused: The commands of ``fcntl`` that fail, each with the number of its error.
    """
    asked: list[Asked] = []
    failing = refused or {}

    def fcntl(descriptor: int, command: int, argument: int = 0) -> int:
        asked.append(Asked("fcntl", descriptor, command))
        if command in failing:
            raise OSError(failing[command], os.strerror(failing[command]))
        return 0

    def fsync(descriptor: int) -> None:
        asked.append(Asked("fsync", descriptor))

    stand_in = ModuleType("fcntl")
    vars(stand_in).update(F_FULLFSYNC=FULL, fcntl=fcntl)
    monkeypatch.setattr(sys, "platform", platform)
    monkeypatch.setitem(sys.modules, "fcntl", stand_in)
    monkeypatch.setattr(os, "fsync", fsync)
    return asked
