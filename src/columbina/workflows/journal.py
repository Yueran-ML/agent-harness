"""Append-only workflow history and recovery from its last complete record."""

from __future__ import annotations

import asyncio
import logging
from collections.abc import Mapping
from dataclasses import dataclass, replace
from pathlib import Path
from typing import BinaryIO, Literal, cast

from pydantic import JsonValue, ValidationError

from columbina.files import synced

from .records import DiskRecord, UsageRecord, WorktreeLine
from .types import Outcome, RunStatus

logger = logging.getLogger(__name__)


class JournalLine(DiskRecord, frozen=True):
    """The common envelope, also sufficient for skipping future line types."""

    type: str
    at: int


class BegunLine(JournalLine, frozen=True):
    """The run owning this independent journal."""

    type: Literal["begun"] = "begun"
    v: Literal[1] = 1
    run: str
    resumed_from: str | None


class IssuedLine(JournalLine, frozen=True):
    """A call in deterministic issue order."""

    type: Literal["issued"] = "issued"
    key: str
    index: int
    label: str
    phase: str | None
    cached: bool


class StartedLine(JournalLine, frozen=True):
    """The agent and full checkout identity, durable before side effects."""

    type: Literal["started"] = "started"
    key: str
    session_id: str
    cwd: str
    worktree: WorktreeLine | None
    model: str | None


class EndedLine(JournalLine, frozen=True):
    """The final or interrupted result of a call, including recorded cost."""

    type: Literal["ended"] = "ended"
    key: str
    outcome: Outcome
    value: JsonValue
    usage: UsageRecord
    money: dict[str, float]
    unpriced: tuple[str, ...]
    steps: int
    reason: str | None
    session_id: str | None
    cwd: str | None
    worktree: WorktreeLine | None
    changed: tuple[str, ...]
    taken_from: str | None


class RepromptedLine(JournalLine, frozen=True):
    """A queued call's new prompt, given before it began; its key stays the script's."""

    type: Literal["reprompted"] = "reprompted"
    key: str
    prompt: str


class DeliveredLine(JournalLine, frozen=True):
    """A result handed to script code after syncing this line."""

    type: Literal["delivered"] = "delivered"
    key: str
    order: int


class FinishedLine(JournalLine, frozen=True):
    """The last recorded state of the run."""

    type: Literal["finished"] = "finished"
    status: RunStatus


_LINES: Mapping[str, type[JournalLine]] = {
    "begun": BegunLine,
    "issued": IssuedLine,
    "started": StartedLine,
    "ended": EndedLine,
    "reprompted": RepromptedLine,
    "delivered": DeliveredLine,
    "finished": FinishedLine,
}


class JournalError(Exception):
    """A journal cannot be read, created, appended or synced."""


class JournalFile:
    """One open journal; every append is flushed before returning."""

    def __init__(self, path: Path, output: BinaryIO) -> None:
        self.path = path
        self._output = output

    @classmethod
    def create(cls, path: Path) -> JournalFile:
        """Create a new file, never overwriting an existing run's history."""
        try:
            return cls(path, path.open("xb"))
        except OSError as error:
            raise JournalError(f"cannot create journal {path}: {error}") from error

    def append(self, line: JournalLine) -> None:
        """Append one complete UTF-8 line and flush its Python buffer."""
        try:
            self._output.write((line.model_dump_json() + "\n").encode("utf-8"))
            self._output.flush()
        except (OSError, ValueError) as error:
            raise JournalError(f"cannot append journal {self.path}: {error}") from error

    async def sync(self) -> None:
        """Sync in a worker and retain its file until even cancelled syncing finishes."""
        try:
            descriptor = self._output.fileno()
            worker = asyncio.create_task(asyncio.to_thread(synced, descriptor))
            cancelled = False
            while not worker.done():
                try:
                    await asyncio.shield(worker)
                except asyncio.CancelledError:
                    cancelled = True
            worker.result()
            if cancelled:
                raise asyncio.CancelledError
        except (OSError, ValueError) as error:
            raise JournalError(f"cannot sync journal {self.path}: {error}") from error

    def close(self) -> None:
        """Close the file after the run has waited for its final sync."""
        try:
            self._output.close()
        except OSError as error:
            raise JournalError(f"cannot close journal {self.path}: {error}") from error


@dataclass(frozen=True, slots=True)
class Recorded:
    """The latest known progress and delivery of one issued call."""

    key: str
    index: int
    label: str
    phase: str | None
    started: StartedLine | None
    ended: EndedLine | None
    order: int | None
    prompt: str | None = None
    """The prompt that a person gave the call before it began, which a resume gives it again."""


@dataclass(frozen=True, slots=True)
class Replay:
    """A self-contained prior run, in its durable result delivery order."""

    run_id: str
    calls: Mapping[str, Recorded]
    order: tuple[str, ...]
    finished: RunStatus | None


def _read(line: bytes) -> JournalLine:
    envelope = JournalLine.model_validate_json(line)
    model = _LINES.get(envelope.type)
    return envelope if model is None else model.model_validate_json(line)


def read_journal(path: Path, run_id: str) -> Replay:
    """Recover a valid prefix, skipping future types and dropping an unfinished final line."""
    calls: dict[str, Recorded] = {}
    finished: RunStatus | None = None
    try:
        with path.open("rb") as source:
            for number, raw in enumerate(source, 1):
                if not raw.endswith(b"\n"):
                    break
                try:
                    line = _read(raw)
                    if isinstance(line, BegunLine):
                        if line.run != run_id:
                            raise ValueError("the journal belongs to another run")
                    elif isinstance(line, IssuedLine):
                        if line.key in calls:
                            raise ValueError("a call key was issued twice")
                        calls[line.key] = Recorded(
                            line.key, line.index, line.label, line.phase, None, None, None
                        )
                    elif isinstance(line, StartedLine | EndedLine | DeliveredLine | RepromptedLine):
                        previous = calls.get(line.key)
                        if previous is None:
                            raise ValueError("a call was not issued before its progress")
                        if isinstance(line, StartedLine):
                            calls[line.key] = replace(previous, started=line)
                        elif isinstance(line, EndedLine):
                            calls[line.key] = replace(previous, ended=line)
                        elif isinstance(line, RepromptedLine):
                            calls[line.key] = replace(previous, prompt=line.prompt)
                        else:
                            if previous.ended is None:
                                raise ValueError("a call was delivered before its result")
                            calls[line.key] = replace(previous, order=line.order)
                    elif isinstance(line, FinishedLine):
                        finished = line.status
                except (ValidationError, ValueError) as error:
                    logger.warning("journal %s stops at line %s: %s", path, number, error)
                    break
    except OSError as error:
        raise JournalError(f"cannot read journal {path}: {error}") from error
    delivered = sorted(
        (call for call in calls.values() if call.order is not None),
        key=lambda call: cast(int, call.order),
    )
    return Replay(run_id, calls, tuple(call.key for call in delivered), finished)
