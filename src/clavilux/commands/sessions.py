"""The command that lists the sessions of the working directory.

This module is a plugin. Loading it registers the command ``/sessions``.
"""

import asyncio
import time
from collections.abc import Mapping

from clavilux.agent import Agent
from clavilux.commands import COMMANDS, Command
from clavilux.kernel import Context
from clavilux.session import SESSIONS, Listed, Sessions
from clavilux.session.marks import Mark

__all__ = ["apply", "inject", "listed", "name"]

name = "command-sessions"
inject = (COMMANDS, SESSIONS)

_MOST = 20


def _when(modified_ms: int) -> str:
    """Write a moment the way the clock of this machine shows it."""
    return time.strftime("%Y-%m-%d %H:%M", time.localtime(modified_ms / 1000))


def listed(
    stored: list[Listed], current: str | None = None, *, marks: Mapping[str, Mark] | None = None
) -> str:
    """List sessions, the one used last first.

    Args:
        stored: The sessions.
        current: The session that is open in the conversation that asks. It
            is marked with a star. ``None`` where no conversation asks.
        marks: Pin and archive states of saved sessions.
    """
    labels = marks or {}
    stored = [s for s in stored if not labels.get(s.id, Mark()).archived or s.id == current]
    stored.sort(key=lambda s: not labels.get(s.id, Mark()).pinned)
    if not stored:
        return "No session of this directory is stored."
    width = max(len(session.id) for session in stored[:_MOST])
    lines: list[str] = []
    for session in stored[:_MOST]:
        mark = "" if current is None else "* " if session.id == current else "  "
        label = labels.get(session.id, Mark())
        said = label.title or session.first_input or "(nothing said yet)"
        if label.pinned:
            said = "[pinned] " + said
        if label.archived:
            said = "[archived] " + said
        lines.append(f"{mark}{session.id.ljust(width)}  {_when(session.modified_ms)}  {said}")
    if len(stored) > _MOST:
        lines.append(f"... and {len(stored) - _MOST} older ones")
    if current is None:
        lines.append("A session is taken up with --session-id.")
    else:
        lines.append("The star marks the current session.")
    return "\n".join(lines)


def apply(ctx: Context, config: object) -> None:
    """Register the command that lists the sessions."""
    sessions: Sessions = ctx.use(SESSIONS)

    async def run(agent: Agent, rest: str) -> str:
        stored = await asyncio.to_thread(sessions.stored, agent.cwd)
        marks = await asyncio.to_thread(sessions.marks, agent.cwd)
        return listed(stored, agent.id, marks=marks)

    told = "List the sessions of this directory."
    ctx.use(COMMANDS).registry.add(ctx, "sessions", Command(run, told))
