"""How the disk spells a path.

A disk may take two spellings of a name for one: the name in another case, or with an accent
that is stored another way, as a letter of its own or as a letter with a mark after it. The
disks of Windows take a name in another case for the same name. So does the disk that macOS
comes with, which also takes an accent for the same whichever way it is stored. Two paths
that are spelled differently can then lead to one place, and whoever compares them letter by
letter takes them for two.

Lowering the case of both does not settle it. No two systems lower a letter alike, and a disk
of macOS can be made to tell the cases apart, and then two names that differ in case are two
files. Which names are one, only the disk knows. So the disk is asked how it spells the names
that it holds, and paths are compared in that spelling.

Windows gives a path that spelling where it resolves it. On macOS ``realpath`` of the C library
gives it, which asks the disk for the name of every entry on the way. The function of Python
that has that name does not: it follows the links, and keeps the spelling that it was given.
Linux takes every spelling for a name of its own, and is asked nothing.
"""

import os
import stat
import sys
from pathlib import Path

__all__ = ["real", "spelled"]

if sys.platform == "darwin":  # pragma: macos only
    import ctypes

    _libc = ctypes.CDLL(None)
    _libc.realpath.argtypes = (ctypes.c_char_p, ctypes.c_char_p)
    _libc.realpath.restype = ctypes.c_char_p

    _LONGEST = 1024
    """How many bytes a path may have on macOS, the zero at its end counted."""

    def _asked(path: Path) -> Path | None:
        """Ask the disk how it spells a path that is there, or return ``None`` if it cannot say."""
        answer = ctypes.create_string_buffer(_LONGEST)
        if _libc.realpath(os.fsencode(path), answer) is None:
            return None
        return Path(os.fsdecode(answer.value))


def spelled(path: Path) -> Path:
    """Return a path with the names on it that the disk holds, spelled the way the disk spells them.

    Nothing on the way is followed. The names are spelled as far as the first link, or the first
    name that is not there, and from there on the path is kept as it is written. So the path that
    comes back leads where the path leads, through the same entries. A name that no disk can hold,
    such as one with a zero character in it, is not there either. A path that is not whole is
    given back as it is, and so is one that the disk says nothing about.

    This asks the disk on macOS only, and then it takes the time that takes. Windows has given a
    path the spelling of its disk where it resolved the path, and on Linux every spelling is a
    name of its own.
    """
    if sys.platform == "darwin":  # pragma: macos only
        if not path.is_absolute():
            return path
        names = path.parts
        reached = Path(names[0])
        held = 1
        for name in names[1:]:
            here = reached / name
            try:
                status = here.lstat()
            except (OSError, ValueError):
                break
            if stat.S_ISLNK(status.st_mode):
                break
            reached, held = here, held + 1
        answer = _asked(reached)
        # A way that was changed after it was looked at may lead elsewhere, by more names or fewer.
        if answer is None or len(answer.parts) != held:
            return path
        return answer.joinpath(*names[held:])
    return path


def real(path: Path | str, *, strict: bool = False) -> Path:
    """Return where a path leads, every link on the way followed, spelled as the disk spells it.

    That is what ``realpath`` of Python gives on Windows. On macOS it keeps the spelling that it
    was given, and so there the disk is asked for its own, see :func:`spelled`.

    Raises:
        OSError: ``strict`` is set, and nothing is there or the links on the way go in a circle.
    """
    return spelled(Path(os.path.realpath(path, strict=strict)))
