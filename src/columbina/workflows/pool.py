"""FIFO admission and bounded cancellation of one run's live agents, and the quiet hours."""

from __future__ import annotations

import asyncio
import heapq
import math
from collections.abc import Awaitable, Callable
from dataclasses import dataclass, field, replace
from datetime import datetime, timedelta
from typing import Literal

from .config import quiet_minutes
from .script.errors import ScriptLimit
from .types import AgentOrder, AgentResult, AgentRunner, AgentState, RunContext, RunError

_Cancelled = Literal["skipped", "held", "stopped"]

QUIET_WAIT = "waiting for the quiet hours to end"
"""What the row of an agent says while it waits to begin until the quiet hours are over."""

LOOK_AGAIN_SECONDS = 60.0
"""The longest that a wait for the end of the quiet hours sleeps before it reads the clock again.

The clock of the wall may be set, or jump with summer time, or the machine may sleep: what is
left is worked out again from the local time, at least this often, and never by asking it
without a pause.
"""


def _local_now() -> datetime:
    return datetime.now()


@dataclass(frozen=True, slots=True)
class QuietHours:
    """A daily period of local time in which no agent of a workflow begins.

    Attributes:
        start: Its first minute after midnight, which is in it.
        end: Its last minute after midnight, which is not; before ``start`` where the period
            goes on over midnight.
        now: The local time, as the wall clock says it.
        sleep: Waits for a number of seconds.
    """

    start: int
    end: int
    now: Callable[[], datetime] = field(default=_local_now)
    sleep: Callable[[float], Awaitable[None]] = field(default=asyncio.sleep)

    @classmethod
    def of(
        cls,
        text: str | None,
        *,
        now: Callable[[], datetime] = _local_now,
        sleep: Callable[[float], Awaitable[None]] = asyncio.sleep,
    ) -> QuietHours | None:
        """Read quiet hours written ``HH:MM-HH:MM``, or None for none.

        Raises:
            ValueError: The text is not of that form, or begins where it ends.
        """
        if text is None:
            return None
        start, end = quiet_minutes(text)
        return cls(start, end, now, sleep)

    def left(self, at: datetime) -> float:
        """Return how many seconds of the quiet hours are left at a local time, 0 outside them."""
        minute = at.hour * 60 + at.minute
        inside = (
            self.start <= minute < self.end
            if self.start < self.end
            else minute >= self.start or minute < self.end
        )
        if not inside:
            return 0.0
        ends = at.replace(hour=self.end // 60, minute=self.end % 60, second=0, microsecond=0)
        if ends <= at:
            ends += timedelta(days=1)
        return (ends - at).total_seconds()

    async def over(self) -> None:
        """Return once the quiet hours are over, at once outside them."""
        while (left := self.left(self.now())) > 0:
            await self.sleep(min(left, LOOK_AGAIN_SECONDS))


@dataclass(slots=True)
class _Job:
    order: AgentOrder
    state: AgentState = "queued"
    began: bool = False
    place: bool = False
    ended: bool = False
    cancelled: _Cancelled | None = None


class AgentPool:
    """Take a run slot before a process slot, keeping both until the runner exits.

    A timed-out cancellation is reported, but its process place remains occupied
    until the actual runner finishes: a late cleanup never creates spare capacity.
    Cached calls never enter this pool; their accounting belongs to the scheduler.

    ``resting`` is told True once an agent waits for the quiet hours to end while no other
    agent of the run works, and False once that is no longer so.
    """

    def __init__(
        self,
        ctx: RunContext,
        runner: AgentRunner,
        places: asyncio.Semaphore,
        arrived: Callable[[str, AgentResult], None],
        *,
        changed: Callable[[], None],
        fatal: Callable[[BaseException], None],
        late: Callable[[str, AgentResult], None] | None = None,
        stop_seconds: float = 15.0,
        quiet: QuietHours | None = None,
        resting: Callable[[bool], None] | None = None,
    ) -> None:
        if ctx.limits.concurrent < 1:
            raise ValueError("a pool needs at least one run place")
        if not math.isfinite(stop_seconds) or stop_seconds < 0:
            raise ValueError("the stop timeout must be finite and nonnegative")
        self._ctx = ctx
        self._runner = runner
        self._places = places
        self._arrived = arrived
        self._changed = changed
        self._fatal = fatal
        self._late = late
        self._stop_seconds = stop_seconds
        self._quiet = quiet
        self._resting = resting
        self._calming = False
        self._jobs: dict[str, _Job] = {}
        self._queue: list[tuple[int, str]] = []
        self._active: set[str] = set()
        self._tasks: dict[str, asyncio.Task[None]] = {}
        self._wake = asyncio.Event()
        self._driver: asyncio.Task[None] | None = None
        self._preparing: tuple[str, asyncio.Task[None]] | None = None
        self._stopping = False
        self._shutdown: asyncio.Task[None] | None = None

    @property
    def queued(self) -> tuple[AgentOrder, ...]:
        """Read queued orders by issue index, including admission waiting on a gate."""
        return tuple(
            job.order
            for job in sorted(self._jobs.values(), key=lambda one: one.order.index)
            if job.state == "queued" and not job.ended
        )

    @property
    def running(self) -> tuple[AgentOrder, ...]:
        """Read runners that have begun and not actually exited, including cleanup."""
        return tuple(
            self._jobs[key].order
            for key in self._tasks
            if self._jobs[key].began and not self._tasks[key].done()
        )

    def state(self, key: str) -> AgentState | None:
        """Read the pool state, or None for a key it has never admitted."""
        job = self._jobs.get(key)
        return None if job is None else job.state

    def submit(self, order: AgentOrder) -> None:
        """Enqueue an already issued live order without awaiting agent execution."""
        if self._stopping:
            raise RunError("RUN_STATE", "the run is stopping; no agent can be queued")
        if order.key in self._jobs or any(
            job.order.index == order.index for job in self._jobs.values()
        ):
            raise RunError("RUN_STATE", "this agent key or issue index was queued already")
        self._jobs[order.key] = _Job(order)
        heapq.heappush(self._queue, (order.index, order.key))
        self._wake.set()
        self._changed()
        if self._driver is None:
            self._driver = asyncio.create_task(self._dispatch(), name="workflow-pool")

    def _release(self, job: _Job) -> None:
        if job.place:
            job.place = False
            self._places.release()
        self._active.discard(job.order.key)
        self._wake.set()

    def _empty(self, job: _Job, outcome: _Cancelled, reason: str) -> AgentResult:
        usage, money, unpriced = self._ctx.spent_of(job.order.key)
        return AgentResult(outcome, None, usage, money, unpriced, 0, reason, None, None, None, ())

    def _finish(self, job: _Job, result: AgentResult) -> None:
        if job.ended:
            return
        job.ended = True
        job.state = result.outcome
        self._arrived(job.order.key, result)
        self._changed()

    async def _prepare(self, job: _Job) -> None:
        ready = False
        try:
            await self._ctx.gate(job.order.key)
            await self._calm(job)
            await self._places.acquire()
            job.place = True
            # A pause may arrive while this run was waiting for a process place.
            await self._ctx.gate(job.order.key)
            ready = True
        finally:
            if not ready:
                self._release(job)

    async def _calm(self, job: _Job) -> None:
        """Wait, before the agent takes a place, until the quiet hours are over."""
        quiet = self._quiet
        if quiet is None or quiet.left(quiet.now()) == 0:
            return
        key = job.order.key
        self._ctx.waits(key, QUIET_WAIT)
        self._calming = True
        self._rest()
        try:
            await quiet.over()
        finally:
            self._calming = False
            self._rest()
            self._ctx.waits(key, None)

    def _rest(self) -> None:
        """Tell the run whether nothing but the end of the quiet hours keeps its agents waiting.

        The one agent that waits for it is the next to begin; the others queue behind it.
        """
        if self._resting is not None:
            working = any(not task.done() for task in self._tasks.values())
            self._resting(self._calming and not working)

    async def _dispatch(self) -> None:
        try:
            while not self._stopping:
                self._wake.clear()
                if not self._queue or len(self._active) >= self._ctx.limits.concurrent:
                    await self._wake.wait()
                    continue
                _, key = heapq.heappop(self._queue)
                job = self._jobs[key]
                if job.ended:
                    continue
                self._active.add(key)
                prepare = asyncio.create_task(self._prepare(job), name=f"admit:{key}")
                self._preparing = key, prepare
                launched = False
                try:
                    await prepare
                    if self._stopping or job.ended:
                        continue
                    job.state = "starting"
                    task = asyncio.create_task(self._execute(job), name=f"agent:{key}")
                    self._tasks[key] = task
                    task.add_done_callback(lambda done, job=job: self._exited(job, done))
                    launched = True
                    self._changed()
                except asyncio.CancelledError:
                    if self._stopping:
                        return
                    if not job.ended:
                        raise
                finally:
                    self._preparing = None
                    if not launched:
                        self._release(job)
        except (Exception, ScriptLimit) as error:
            self._fatal(error)

    async def _execute(self, job: _Job) -> None:
        try:
            # Check again in the new task, immediately before invoking the runner.
            await self._ctx.gate(job.order.key)
            job.began = True
            job.state = "running"
            self._changed()
            result = await self._runner.run(self._ctx, job.order)
            if job.cancelled is not None:
                result = replace(result, outcome=job.cancelled, value=None)
            if job.ended:
                if self._late is not None:
                    self._late(job.order.key, result)
            else:
                self._finish(job, result)
        except asyncio.CancelledError:
            if job.began or job.cancelled == "skipped":
                outcome = job.cancelled or "stopped"
                self._finish(job, self._empty(job, outcome, "the agent was cancelled"))
        except (Exception, ScriptLimit) as error:
            self._fatal(error)

    def _exited(self, job: _Job, task: asyncio.Task[None]) -> None:
        # This callback also runs when cancellation happened before _execute began.
        try:
            if task.cancelled():
                if job.cancelled == "skipped":
                    self._finish(job, self._empty(job, "skipped", "the agent was skipped"))
            else:
                error = task.exception()
                if error is not None:
                    self._fatal(error)
        finally:
            self._tasks.pop(job.order.key, None)
            self._release(job)
            if self._calming:
                # The last agent that worked has ended while the next waits for the quiet hours.
                self._rest()
            self._changed()

    def skip(self, key: str) -> None:
        """Skip one queued or live agent, preserving its actual cleanup lifetime."""
        job = self._jobs.get(key)
        if self._stopping or job is None or job.ended or job.cancelled is not None:
            raise RunError("RUN_STATE", "this agent is not queued or running")
        job.cancelled = "skipped"
        task = self._tasks.get(key)
        if task is not None:
            task.cancel()
        else:
            self._finish(job, self._empty(job, "skipped", "the agent was skipped"))
            if self._preparing is not None and self._preparing[0] == key:
                self._preparing[1].cancel()
        self._wake.set()

    def reprompt(self, key: str, prompt: str, journaled: Callable[[], None]) -> AgentOrder:
        """Give a queued agent another prompt before its runner reads its order.

        journaled records the change durably once the agent is known not to have begun;
        the order changes only after it returned.
        """
        job = self._jobs.get(key)
        if self._stopping or job is None or job.began or job.ended or job.cancelled is not None:
            raise RunError("RUN_STATE", "this agent is not queued: it has begun or ended")
        journaled()
        job.order = replace(job.order, prompt=prompt)
        return job.order

    async def _stop(self, held: bool) -> None:
        self._stopping = True
        outcome: _Cancelled = "held" if held else "stopped"
        self._queue.clear()
        for job in self._jobs.values():
            if not job.ended and job.cancelled is None:
                job.cancelled = outcome
        tasks = list(self._tasks.values())
        if self._driver is not None:
            tasks.append(self._driver)
        for task in tasks:
            task.cancel()
        if tasks:
            _, pending = await asyncio.wait(tasks, timeout=self._stop_seconds)
            for task in pending:
                task.cancel()
            if pending:
                self._ctx.log(
                    f"some agents did not finish stopping within {self._stop_seconds:g} seconds"
                )
                for key, task in tuple(self._tasks.items()):
                    job = self._jobs[key]
                    if task in pending and job.began:
                        self._finish(
                            job,
                            self._empty(job, job.cancelled or outcome, "agent cleanup timed out"),
                        )
        # Queued calls deliberately have no arrived/ended record: resume runs them.
        for job in self._jobs.values():
            if not job.ended and not job.began:
                job.state = "held" if held else "stopped"
        self._changed()

    async def stop(self, *, held: bool = False) -> None:
        """Cancel runners together and wait for the configured deadline (default 15 seconds)."""
        if self._shutdown is None:
            self._stopping = True
            self._shutdown = asyncio.create_task(self._stop(held), name="stop-workflow-pool")
        await asyncio.shield(self._shutdown)
