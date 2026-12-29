"""What a person says of the stored sessions of a working directory: a title, a pin, the archive.

The log of a session is never changed, so what is said of it afterwards is kept beside the
sessions, in one small file of the directory that holds those of a working directory. Its name
cannot name a session. A session that nothing is said of has no entry, and the entry of one that
is no longer stored is dropped the next time the file is written.

What a newer program adds to the file is passed over, so that an older one still lists the
sessions. A file that cannot be read is said in the log, and counts as empty.
"""

import logging
from collections.abc import Callable
from pathlib import Path
from typing import Literal

from pydantic import BaseModel, ConfigDict, Field, ValidationError

from clavilux import files
from clavilux.session.errors import SessionStoreError

__all__ = ["MARKS_FILE", "TITLE_MOST", "Mark", "Marks", "marked", "read_marks", "titled"]

logger = logging.getLogger("clavilux.session")

MARKS_FILE = "_marks.json"
"""The file of what is said of the sessions, beside them. A session id cannot begin with ``_``."""

TITLE_MOST = 200
"""How many characters a title may have."""


class Mark(BaseModel):
    """What is said of one session.

    Attributes:
        title: What the person calls it, shown instead of what was said first in it.
        pinned: Whether it stands before those that are not.
        archived: Whether it is left out of the list unless the archived ones are asked for.
    """

    model_config = ConfigDict(extra="ignore", frozen=True)

    title: str | None = None
    pinned: bool = False
    archived: bool = False


class Marks(BaseModel):
    """What the file holds."""

    model_config = ConfigDict(extra="ignore")

    version: Literal[1] = 1
    sessions: dict[str, Mark] = Field(default_factory=dict[str, Mark])


def titled(title: str | None) -> str | None:
    """Return a title as it is kept: on one line, its spaces single. Nothing in it is no title.

    Raises:
        ValueError: It is longer than :data:`TITLE_MOST` characters.
    """
    if title is None:
        return None
    kept = " ".join(title.split())
    if len(kept) > TITLE_MOST:
        raise ValueError(f"a title has {TITLE_MOST} characters at most")
    return kept or None


def read_marks(directory: Path) -> Marks:
    """Return what is said of the sessions in the directory of a working directory."""
    path = directory / MARKS_FILE
    try:
        return Marks.model_validate_json(path.read_bytes())
    except FileNotFoundError:
        return Marks()
    except (OSError, ValidationError) as error:
        logger.warning("%s cannot be read, and nothing is said of the sessions: %s", path, error)
        return Marks()


def marked(directory: Path, session_id: str, change: Callable[[Mark], Mark]) -> Mark:
    """Change what is said of one session, write it down, and return it as it is now.

    Raises:
        SessionStoreError: The file cannot be written.
    """
    try:
        marks = Marks.model_validate_json((directory / MARKS_FILE).read_bytes())
    except FileNotFoundError:
        marks = Marks()
    except (OSError, ValidationError) as error:
        raise SessionStoreError(
            f"Cannot update {directory / MARKS_FILE} without reading it first: {error}"
        ) from None
    now = change(marks.sessions.get(session_id, Mark()))
    kept = {
        key: mark
        for key, mark in marks.sessions.items()
        if key != session_id and (directory / key).is_dir()
    }
    if now != Mark():
        kept[session_id] = now
    try:
        files.replaced(directory / MARKS_FILE, Marks(sessions=kept).model_dump_json(indent=2))
    except OSError as error:
        raise SessionStoreError(f"{directory / MARKS_FILE} cannot be written: {error}") from None
    return now
