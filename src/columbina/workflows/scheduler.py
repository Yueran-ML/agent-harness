"""Deterministic script wakeups over concurrently arriving agent results."""

from __future__ import annotations

import asyncio
from collections import deque
from collections.abc import Callable, Coroutine
from dataclasses import dataclass, field
from typing import Any

from columbina.prices import Money

from .journal import (
    DeliveredLine,
    EndedLine,
    IssuedLine,
    JournalFile,
    Recorded,
    Replay,
    StartedLine,
)
from .keys import MERGES
from .records import UsageRecord, WorktreeLine
from .script.errors import ScriptError, ScriptLimit
from .types import AgentResult, Resumption


@dataclass(frozen=True, slots=True)
class Decision:
    """Reuse a finished result, resume unfinished work, or issue fresh work."""

    cached: Recorded | None
    resumption: Resumption | None
    diverges: bool
    prompt: str | None = None
    """The prompt that a person gave this call in the run it resumes, if any (§17.4)."""


class ScriptTask:
    """A script task whose future, waiting flag and joiners are owned by its scheduler."""

    def __init__(self, label: str) -> None:
        self._label = label
        self.future: asyncio.Task[object] | None = None
        self.waiting = False
        self.joiners: list[ScriptTask] = []

    @property
    def label(self) -> str:
        """Read the label assigned when the script task was started."""
        return self._label

    @property
    def done(self) -> bool:
        """Whether the task returned, failed or was cancelled."""
        return self.future is not None and self.future.done()


@dataclass(slots=True)
class _Call:
    index: int
    cached: bool
    future: asyncio.Future[AgentResult]
    result: AgentResult | None = None
    delivered: bool = False
    waiters: list[ScriptTask] = field(default_factory=list[ScriptTask])


def _result(line: EndedLine) -> AgentResult:
    return AgentResult(
        line.outcome,
        line.value,
        line.usage.runtime(),
        tuple(Money(currency=k, amount=v) for k, v in line.money.items()),
        line.unpriced,
        line.steps,
        line.reason,
        line.session_id,
        line.cwd,
        None if line.worktree is None else line.worktree.runtime(),
        line.changed,
    )


class Scheduler:
    """Let one durable result wake script tasks only when every script task is blocked."""

    def __init__(
        self,
        journal: JournalFile,
        replay: Replay | None,
        *,
        clock: Callable[[], int],
        reuse_all: bool = False,
    ) -> None:
        self._journal = journal
        self._replay = replay
        self._clock = clock
        self._reuse_all = reuse_all
        """Reuse every done or skipped call whose key comes again, wherever it stands."""
        self._calls: dict[str, _Call] = {}
        self._tasks: dict[asyncio.Task[object], ScriptTask] = {}
        self._order = deque(() if replay is None else replay.order)
        self._arrivals: deque[str] = deque()
        self._changed = asyncio.Event()
        self._diverged = False
        self._output = 0
        self._delivered = 0
        self._fatal: ScriptLimit | None = None
        self._driver: asyncio.Task[object] | None = None

    @property
    def in_flight(self) -> int:
        """Count live calls issued but not yet arrived."""
        return sum(not call.cached and call.result is None for call in self._calls.values())

    @property
    def delivered_output(self) -> int:
        """Count recorded output only when it has been handed to script code."""
        return self._output

    @property
    def diverged(self) -> bool:
        """Whether changed or failed work has ended reuse for this run."""
        return self._diverged

    def decide(self, key: str) -> Decision:
        """Apply replay-prefix rules before a call is issued."""
        decision = self.preview(key)
        if decision.diverges:
            self._diverged = True
        return decision

    def preview(self, key: str) -> Decision:
        """Check reuse without ending it for a call that admission may refuse.

        A call that a person gave a new prompt in the resumed run runs with that prompt
        again, also once reuse has ended. With reuse_all nothing ends reuse: a failed or
        new call runs, and every later done or skipped one is still taken from the record,
        except a merge(): calls run again or new may have committed work in its worktrees
        since, which a recorded merge would never bring over, so it is always done again.
        """
        if self._replay is None or (self._reuse_all and key.startswith(MERGES)):
            return Decision(None, None, False)
        old = self._replay.calls.get(key)
        prompt = None if old is None else old.prompt
        if self._diverged:
            return Decision(None, None, False, prompt)
        if old is None or (old.ended is not None and old.ended.outcome == "failed"):
            return Decision(None, None, not self._reuse_all, prompt)
        if old.ended is not None and old.ended.outcome in {"done", "skipped"}:
            return Decision(old, None, False)
        prior = old.ended if old.ended is not None else old.started
        if prior is not None and prior.session_id is not None and prior.cwd is not None:
            note = None if prior.worktree is None else prior.worktree.runtime()
            return Decision(None, Resumption(prior.session_id, prior.cwd, note), False, prompt)
        return Decision(None, None, False, prompt)

    def issue(
        self, key: str, *, index: int, label: str, phase: str | None, decision: Decision
    ) -> None:
        """Journal a call, copying cached results into this run's independent history."""
        if key in self._calls:
            raise ScriptError("WorkflowError", f"the call {key} was issued twice")
        self._journal.append(
            IssuedLine(
                key=key,
                index=index,
                label=label,
                phase=phase,
                cached=decision.cached is not None,
                at=self._clock(),
            )
        )
        call = _Call(index, decision.cached is not None, asyncio.get_running_loop().create_future())
        self._calls[key] = call
        if decision.diverges:
            self._diverged = True
        if decision.cached is not None:
            ended = decision.cached.ended
            assert ended is not None
            assert self._replay is not None
            copied = ended.model_copy(
                update={
                    "key": key,
                    "taken_from": self._replay.run_id,
                    "at": self._clock(),
                }
            )
            self._journal.append(copied)
            call.result = _result(copied)
        self._changed.set()

    def started(self, line: StartedLine) -> None:
        """Record full checkout identity before an agent begins its effects."""
        self._journal.append(line)

    def arrived(self, key: str, result: AgentResult) -> None:
        """Record a live completion and queue it in arrival order."""
        call = self._calls[key]
        if call.result is not None:
            raise ScriptError("WorkflowError", f"the call {key} returned twice")
        self._journal.append(
            EndedLine(
                key=key,
                outcome=result.outcome,
                value=result.value,
                usage=UsageRecord.of(result.usage),
                money={amount.currency: amount.amount for amount in result.money},
                unpriced=result.unpriced,
                steps=result.steps,
                reason=result.reason,
                session_id=result.session_id,
                cwd=result.cwd,
                worktree=None if result.worktree is None else WorktreeLine.of(result.worktree),
                changed=result.changed,
                taken_from=None,
                at=self._clock(),
            )
        )
        call.result = result
        self._arrivals.append(key)
        self._changed.set()

    def _current(self) -> ScriptTask:
        current = asyncio.current_task()
        if current not in self._tasks:
            raise ScriptError("WorkflowError", "only a task of the script can wait for its results")
        return self._tasks[current]

    async def result(self, key: str) -> AgentResult:
        """Block a script task until this call's delivery is durable."""
        call = self._calls[key]
        if call.delivered:
            assert call.result is not None
            return call.result
        current = self._current()
        current.waiting = True
        call.waiters.append(current)
        self._changed.set()
        try:
            return await asyncio.shield(call.future)
        finally:
            current.waiting = False
            call.waiters.remove(current)
            self._changed.set()

    def spawn(self, coroutine: Coroutine[Any, Any, object], *, label: str) -> ScriptTask:
        """Make a runnable script task, inheriting the caller's context variables."""
        handle = ScriptTask(label)
        began = False

        async def invoke() -> object:
            nonlocal began
            began = True
            try:
                return await coroutine
            except ScriptLimit as error:
                self._fatal = error
                raise
            finally:
                for waiter in handle.joiners:
                    waiter.waiting = False
                self._changed.set()

        task = asyncio.create_task(invoke(), name=label)
        handle.future = task
        self._tasks[task] = handle

        def finished(done: asyncio.Task[object]) -> None:
            if not began:
                coroutine.close()
            # Retrieve orphan errors; awaiting a task later still raises the same error.
            if not done.cancelled():
                done.exception()
            self._changed.set()

        task.add_done_callback(finished)
        self._changed.set()
        return handle

    async def join(self, task: ScriptTask) -> object:
        """Join a script task repeatedly, preserving both values and errors."""
        actual = task.future
        if actual is None or actual not in self._tasks:
            raise ScriptError("TypeError", "the task belongs to no script run")
        if actual.done():
            return actual.result()
        current = self._current()
        current.waiting = True
        task.joiners.append(current)
        self._changed.set()
        try:
            return await asyncio.shield(actual)
        finally:
            current.waiting = False
            task.joiners.remove(current)
            self._changed.set()

    async def tick(self) -> None:
        """Yield CPU without making the script task blocked for result delivery."""
        await asyncio.sleep(0)

    def _next(self) -> str | None:
        while self._order:
            key = self._order[0]
            call = self._calls.get(key)
            if call is not None:
                self._order.popleft()
                if call.cached and not call.delivered:
                    return key
                continue
            if self._arrivals:
                return self._arrivals.popleft()
            if self.in_flight:
                return None
            if any(call.cached and not call.delivered for call in self._calls.values()):
                self._order.popleft()
                continue
            return None
        if self._arrivals:
            return self._arrivals.popleft()
        waiting = [
            (call.index, key)
            for key, call in self._calls.items()
            if call.cached and not call.delivered
        ]
        return min(waiting)[1] if waiting else None

    async def _deliver(self, key: str) -> None:
        call = self._calls[key]
        assert call.result is not None
        self._journal.append(DeliveredLine(key=key, order=self._delivered, at=self._clock()))
        await self._journal.sync()
        self._delivered += 1
        self._output += call.result.usage.output_tokens
        call.delivered = True
        for waiter in call.waiters:
            waiter.waiting = False
        call.future.set_result(call.result)

    async def run(self, main: Coroutine[Any, Any, object]) -> object:
        """Run the main script and deliver one result per fully blocked script turn."""
        self._driver = asyncio.current_task()
        first = self.spawn(main, label="main")
        assert first.future is not None
        try:
            while True:
                self._changed.clear()
                if self._fatal is not None:
                    raise self._fatal
                if first.done:
                    return first.future.result()
                runnable = any(not task.done and not task.waiting for task in self._tasks.values())
                if not runnable:
                    key = self._next()
                    if key is not None:
                        await self._deliver(key)
                        continue
                    if not self.in_flight:
                        raise ScriptError(
                            "WorkflowError",
                            "the script waits for something that never comes: "
                            "a task that waits for itself, or for one that waits for it",
                        )
                await self._changed.wait()
        finally:
            self._driver = None

    def unfinished(self) -> tuple[ScriptTask, ...]:
        """Return still-running script tasks for the caller to report and stop."""
        return tuple(task for task in self._tasks.values() if not task.done)

    def cancel(self) -> None:
        """Cancel every script task and the delivery loop."""
        for task in self._tasks:
            task.cancel()
        if self._driver is not None:
            self._driver.cancel()
