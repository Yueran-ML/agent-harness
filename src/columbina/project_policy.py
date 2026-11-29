"""The parent project whose policy a delegated session uses.

An isolated working directory contains editable copies of project files. Its
instructions and executable hooks must still come from the parent that handed
out the work, including the parent's uncommitted files. These origins name
paths, not a live parent session, so putting that parent away changes nothing.

Install into ``ORIGINS`` before the child's first context or tool call, and
attach the returned disposer to the child's owning scope. ``project``,
``hooks`` and ``context.instructions`` re-export this same registry; installing
once supplies all three. This changes policy lookup only, never source-file
access, a session's working directory, its permissions or its sandbox mode.
"""

from __future__ import annotations

import weakref
from collections.abc import Callable
from dataclasses import dataclass
from pathlib import Path
from typing import TYPE_CHECKING

if TYPE_CHECKING:
    from columbina.session import Session

__all__ = ["ORIGINS", "ProjectOriginRegistry", "ProjectOrigins"]


@dataclass(frozen=True, slots=True)
class ProjectOrigins:
    """The parent checkout and the directory in which its child works.

    ``parent_top`` is the actual parent checkout, including a linked checkout;
    ``common_top`` is its repository's shared storage root, not its policy root.
    ``parent_cwd`` keeps instruction precedence down to the parent's subdirectory.
    ``mapped_cwd`` is the child's source directory and grants no extra access.
    """

    parent_cwd: Path
    parent_top: Path
    common_top: Path
    mapped_cwd: Path


class ProjectOriginRegistry:
    """Origins keyed by child session identity, with a scoped, idempotent removal.

    Replacing an entry immediately supersedes it. A disposer from the earlier
    installation never removes its replacement. Neither the registry nor the
    disposer keeps a child session alive, and no parent session is stored.
    """

    def __init__(self) -> None:
        self._entries: weakref.WeakKeyDictionary[Session, tuple[object, ProjectOrigins]] = (
            weakref.WeakKeyDictionary()
        )

    def get(self, session: Session) -> ProjectOrigins | None:
        """Return installed origins, or ``None`` for an ordinary session."""
        entry = self._entries.get(session)
        return None if entry is None else entry[1]

    def install(self, session: Session, origins: ProjectOrigins) -> Callable[[], None]:
        """Install before child execution and return the owning scope's disposer."""
        entry = (object(), origins)
        self._entries[session] = entry
        child = weakref.ref(session)

        def remove() -> None:
            held = child()
            if held is not None and self._entries.get(held) is entry:
                del self._entries[held]

        return remove


ORIGINS = ProjectOriginRegistry()
"""The shared policy-origin registry; modules re-export it, never make copies."""
