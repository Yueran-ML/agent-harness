"""Files that are written whole or not at all, and what is written kept through a crash.

A file is written beside its place and then moved there, so that whoever reads it finds the
one before or the one after, and never half of one. ``apps/setup.py``, ``apps/hooks.py`` and
``llm/credentials.py`` write their files this way too, each with words of its own for what
went wrong.

What has to outlast a crash of the machine is synced with :func:`synced`. On Windows and on
Linux ``os.fsync`` has the disk put what it holds in its cache on the medium itself. On macOS
it only hands the data to the disk, which may keep it in its cache, write it in another order,
and lose it when the power goes. There the disk is asked to empty its cache too, as the manual
page of ``fsync`` advises, and as libuv does, and Node with it.
"""

import errno
import os
import secrets
import sys
from pathlib import Path

__all__ = ["replaced", "synced"]

_UNSUPPORTED = frozenset({errno.ENOTSUP, errno.EOPNOTSUPP, errno.EINVAL, errno.ENOTTY})
"""What macOS answers where the file system of a file cannot sync it in the way that is asked."""

_BARRIER = 85
"""``F_BARRIERFSYNC`` of macOS, which the module ``fcntl`` of Python does not name."""


def replaced(path: Path, content: str | bytes, *, private: bool = False) -> None:
    """Put a file of this content in the place of the one that is there, whole or not at all.

    Args:
        path: The file. Where it is a link, the file that it leads to is
            written: put in the place of the link, the new file would leave
            the old one lying where it was.
        content: What the file is to hold: text, which is written as UTF-8
            with line feeds, or bytes.
        private: Whether the file is made for its user alone, with the mode
            600 where files have modes, before anything is written into it.

    Raises:
        OSError: The file cannot be written. The one that was there is as it
            was.
    """
    target = path.resolve()
    beside = target.with_name(f".{target.name}.{secrets.token_hex(8)}.tmp")
    target.parent.mkdir(parents=True, exist_ok=True)
    descriptor = os.open(beside, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600 if private else 0o666)
    try:
        with os.fdopen(descriptor, "wb") as file:
            file.write(content.encode() if isinstance(content, str) else content)
        beside.replace(target)
    finally:
        beside.unlink(missing_ok=True)


def synced(descriptor: int) -> None:
    """Put what was written to an open file on the disk, safe from a crash of the machine.

    On macOS the disk is asked to put what it holds in its cache on the medium
    (``F_FULLFSYNC``). Where the file system of the file cannot ask that, it is asked for a
    barrier, after which nothing that is written later reaches the medium before what was
    written so far (``F_BARRIERFSYNC``). Where it cannot ask that either, the file is synced as
    ``fsync`` syncs it. Any other failure is raised as it comes. Elsewhere ``os.fsync`` does all
    of it.

    Args:
        descriptor: The open file, or a directory whose entries are to be kept.

    Raises:
        OSError: What was written cannot be synced.
    """
    if sys.platform == "darwin":  # pragma: macos only
        import fcntl

        for command in (fcntl.F_FULLFSYNC, _BARRIER):
            try:
                fcntl.fcntl(descriptor, command)
            except OSError as error:
                if error.errno not in _UNSUPPORTED:
                    raise
            else:
                return
    os.fsync(descriptor)
