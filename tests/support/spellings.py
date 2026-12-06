"""Whether a disk takes two spellings of a name for one, as the disk itself answers it.

The disks of Windows take a name in another case for the same name. So does the disk that
macOS comes with, which also takes an accent for the same whichever way it is stored. A disk
of Linux tells every spelling from every other, and so does a disk of macOS that was made to.
So what a test expects of a name in another spelling goes by what the disk does, which is
asked of the disk here, and not by the system that runs the test.
"""

import tempfile
import unicodedata
from pathlib import Path

import pytest

__all__ = ["ignores_accents", "ignores_case", "needs_accents_ignored", "needs_case_ignored"]

_COMPOSED = "caf" + chr(0xE9)
"""A name with an accent that is stored as a letter of its own."""


def _one_name(directory: Path, made: str, asked: str) -> bool:
    """Tell whether the disk finds a name that was made in a directory under another spelling."""
    with tempfile.TemporaryDirectory(dir=directory) as probe:
        (Path(probe) / made).touch()
        return (Path(probe) / asked).exists()


def ignores_case(directory: Path) -> bool:
    """Tell whether the disk takes a name in another case for the same name, in a directory."""
    return _one_name(directory, "Probe", "pROBE")


def ignores_accents(directory: Path) -> bool:
    """Tell whether the disk takes an accent for the same however it is stored, in a directory.

    An accent is stored either as a letter of its own or as a letter with a mark after it.
    """
    return _one_name(directory, _COMPOSED, unicodedata.normalize("NFD", _COMPOSED))


_TEMPORARY = Path(tempfile.gettempdir())
"""Where the temporary directories of the tests are made."""

needs_case_ignored = pytest.mark.skipif(
    not ignores_case(_TEMPORARY),
    reason="the disk of the temporary folder tells upper case from lower",
)
"""Marks a test of a name in another case, which is the same name only where the disk says so."""

needs_accents_ignored = pytest.mark.skipif(
    not ignores_accents(_TEMPORARY),
    reason="the disk of the temporary folder tells apart the two ways of storing an accent",
)
"""Marks a test of an accent stored another way, which is the same only where the disk says so."""
