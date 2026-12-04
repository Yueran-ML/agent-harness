"""Deterministic workflow test services without model or network requests."""

from __future__ import annotations

import asyncio
import io
from collections.abc import Awaitable, Callable, Iterable, Mapping
from dataclasses import dataclass
from pathlib import Path
from typing import TYPE_CHECKING, BinaryIO, Literal, cast

from columbina.kernel import Context
from columbina.llm import Usage
from columbina.prices import Money
from columbina.project_policy import ORIGINS
from columbina.session import Session
from columbina.workflows.events import RunAnswer
from columbina.workflows.journal import JournalFile, JournalLine
from columbina.workflows.records import RunRecord
from columbina.workflows.script import Script, parsed
from columbina.workflows.script.values import Limits
from columbina.workflows.types import (
    AgentOrder,
    AgentResult,
    Held,
    ParentInfo,
    RunContext,
    RunLimits,
    RunStatus,
    WorktreeNote,
)
from columbina.workflows.views import AgentRow, RunSummary, summary_of

if TYPE_CHECKING:
    from columbina.workflows.spending import SpendPermit


@dataclass
class FakeClock:
    now: int = 0

    def __call__(self) -> int:
        return self.now

    def advance(self, milliseconds: int) -> None:
        self.now += milliseconds


class MemoryJournal(JournalFile):
    def __init__(self) -> None:
        super().__init__(Path("<memory>"), cast(BinaryIO, io.BytesIO()))
        self.lines: list[JournalLine] = []
        self.syncs = 0
        self.before_sync: Callable[[], Awaitable[None]] | None = None

    def append(self, line: JournalLine) -> None:
        super().append(line)
        self.lines.append(line)

    async def sync(self) -> None:
        if self.before_sync is not None:
            await self.before_sync()
        await asyncio.sleep(0)
        self.syncs += 1


def journal_of(lines: Iterable[JournalLine] = ()) -> MemoryJournal:
    journal = MemoryJournal()
    for line in lines:
        journal.append(line)
    return journal


def script(source: str) -> Script:
    prefix = 'META = {"name": "test", "description": "Run a deterministic test."}\n'
    return parsed(source if source.lstrip().startswith("META") else prefix + source)


def result(value: str = "done", *, output: int = 0) -> AgentResult:
    return AgentResult(
        "done", value, Usage(output_tokens=output), (), (), 1, None, "child", "cwd", None, ()
    )


class FakeRunner:
    def __init__(self, answers: Mapping[str | int, AgentResult] | None = None) -> None:
        self.answers = {} if answers is None else dict(answers)
        self.orders: list[AgentOrder] = []
        self.entered: asyncio.Queue[AgentOrder] = asyncio.Queue()
        self._released: dict[str, asyncio.Event] = {}

    def release(self, key: str) -> None:
        self._released.setdefault(key, asyncio.Event()).set()

    async def run(self, ctx: RunContext, order: AgentOrder) -> AgentResult:
        self.orders.append(order)
        self.entered.put_nowait(order)
        try:
            await ctx.gate(order.key)
            ctx.started(
                order.key, f"child-{order.index}", ctx.parent.cwd, None, order.model or "fake"
            )
            await self._released.setdefault(order.key, asyncio.Event()).wait()
            return self.answers.get(
                order.prompt, self.answers.get(order.index, result(order.prompt))
            )
        except asyncio.CancelledError:
            await asyncio.sleep(0)
            usage, money, unpriced = ctx.spent_of(order.key)
            return AgentResult(
                "stopped",
                None,
                usage,
                money,
                unpriced,
                0,
                "cancelled",
                f"child-{order.index}",
                str(ctx.parent.cwd),
                None,
                (),
            )


class FakeContext:
    def __init__(
        self,
        scope: Context,
        parent: ParentInfo,
        limits: RunLimits,
        directory: Path,
        *,
        run_id: str = "fake-run",
        approvals: Literal["ask", "never"] = "ask",
    ) -> None:
        self.scope = scope
        self.parent = parent
        self.limits = limits
        self.directory = directory
        self.run_id = run_id
        self.approvals: Literal["ask", "never"] = approvals
        self.logs: list[str] = []
        self.starts: list[tuple[str, str, Path, WorktreeNote | None, str]] = []
        self.holds: list[tuple[str, Held]] = []
        self.spending: dict[str, tuple[Usage, tuple[Money, ...], tuple[str, ...]]] = {}
        self.permits = 0
        self.releases = 0
        self.installed: list[Session] = []
        self.waited: list[tuple[str, str | None]] = []
        self._gates: dict[str, asyncio.Event] = {}

    def started(
        self, key: str, session_id: str, cwd: Path, worktree: WorktreeNote | None, model: str
    ) -> None:
        self.starts.append((key, session_id, cwd, worktree, model))

    def log(self, text: str) -> None:
        self.logs.append(text)

    def _gate(self, key: str) -> asyncio.Event:
        if key not in self._gates:
            self._gates[key] = asyncio.Event()
            self._gates[key].set()
        return self._gates[key]

    def block(self, key: str) -> None:
        self._gate(key).clear()

    def unblock(self, key: str) -> None:
        self._gate(key).set()

    async def gate(self, key: str) -> None:
        await self._gate(key).wait()

    async def hold(self, key: str, held: Held) -> None:
        self.holds.append((key, held))
        self.block(key)
        await self.gate(key)

    def waits(self, key: str, why: str | None) -> None:
        self.waited.append((key, why))

    def spent_of(self, key: str) -> tuple[Usage, tuple[Money, ...], tuple[str, ...]]:
        return self.spending.get(key, (Usage(), (), ()))

    async def request_permit(self, key: str) -> SpendPermit:
        from columbina.workflows.spending import SpendPermit

        self.permits += 1

        async def release() -> None:
            self.permits -= 1
            self.releases += 1

        return SpendPermit(release)

    async def install_origins(self, child: Session) -> Callable[[], None]:
        self.installed.append(child)
        return ORIGINS.install(child, self.parent.policy.origins)


class FakeRunHandle(FakeContext):
    def __init__(
        self, scope: Context, parent: ParentInfo, record: RunRecord, directory: Path
    ) -> None:
        limits = record.limits
        super().__init__(
            scope,
            parent,
            RunLimits(
                limits.concurrent,
                limits.agents,
                limits.items,
                limits.agent_steps,
                limits.agent_seconds,
                limits.run_seconds,
                Limits(),
            ),
            directory,
            run_id=record.id,
            approvals=record.approvals,
        )
        self.record = record
        self._grants: set[tuple[str, str | None]] = set()
        self._questions: dict[tuple[str, str | None], asyncio.Lock] = {}

    @property
    def id(self) -> str:
        return self.run_id

    @property
    def name(self) -> str:
        return self.record.name

    @property
    def parent_session_id(self) -> str:
        return self.record.parent_session

    @property
    def status(self) -> RunStatus:
        return self.record.status

    def summary(self) -> RunSummary:
        return summary_of(self.record, here=True)

    def rows(self) -> tuple[AgentRow, ...]:
        return tuple(
            AgentRow(
                row.key,
                row.index,
                row.label,
                row.phase,
                row.state,
                row.model,
                row.session_id,
                row.cwd,
                row.worktree,
                row.steps,
                row.calls,
                row.tool,
                row.doing,
                row.queued_at,
                row.started_at,
                row.ended_at,
                row.usage.runtime(),
                tuple(Money(currency=k, amount=v) for k, v in row.spent.items()),
                row.result,
                row.why,
            )
            for row in self.record.agents
        )

    def granted(self, tool: str, target: str | None) -> bool:
        return (tool, target) in self._grants

    def grant(self, tool: str, target: str | None) -> None:
        self._grants.add((tool, target))

    async def asked(
        self, tool: str, target: str | None, ask: Callable[[], Awaitable[RunAnswer | None]]
    ) -> RunAnswer | None:
        async with self._questions.setdefault((tool, target), asyncio.Lock()):
            answer = await ask()
            if answer == "allowed-for-run":
                self.grant(tool, target)
            return answer
