"""Tasks that run at set times, while the program that holds conversations runs.

This module is a plugin. Loading it looks at the tasks of :mod:`.store` every so many seconds for
as long as the program runs, and runs each task when it is due: an agent of its own, in the
working directory of the task, with a session of its own, is asked the prompt of the task, and
the end of its turn is written down beside the task. :data:`SCHEDULE_DONE` is emitted then, for an
interface to tell the user. The session of the run is written down beside the task once the run
has begun, so that whoever lists the tasks can open it while it runs.

Loading it also provides :data:`RUNNER`, by which an interface runs a task at once when the user
asks for it: as when it is due, and written down in the same way.

Nobody watches such a run, so nobody is asked anything: a call that would need a yes does not
run, as where nobody answers. The sandbox and the rules hold as in any conversation, in the mode
of ``workspace-write``. A task that runs is not begun again before it has ended.

The desktop application runs the service, and so runs the tasks while it is open. Nothing runs
them while it is closed: a time that was missed is made up for, or passed over, as the task says,
the next time the application is open.
"""

import asyncio
import contextlib
import logging
import time
from dataclasses import dataclass
from pathlib import Path

from pydantic import BaseModel, Field

from clavilux.agent import AGENTS, Agents, AgentSpec
from clavilux.apps.common import DEFAULT_PROMPT
from clavilux.kernel import Context, EmitEvent, ServiceKey
from clavilux.llm import CallConfig
from clavilux.permissions import PERMISSIONS
from clavilux.schedules.store import Schedule, Schedules, SchedulesError, changed, due, read
from clavilux.session import ToolResultEvent, TurnEndEvent
from clavilux.session.lock import FileLock, acquire

__all__ = [
    "RUNNER",
    "SCHEDULE_DONE",
    "SCHEDULE_STARTED",
    "Config",
    "Done",
    "Runner",
    "Started",
    "TaskRunningError",
    "apply",
    "inject",
    "name",
]

name = "schedules"
inject = (AGENTS,)

logger = logging.getLogger("clavilux.schedules")


@dataclass(frozen=True, slots=True)
class Started:
    """A task opened its session and is about to begin work."""

    id: str
    name: str
    session_id: str


SCHEDULE_STARTED: EmitEvent[Started] = EmitEvent("schedules/started")


@dataclass(frozen=True, slots=True)
class Done:
    """A task that ran, or could not.

    Attributes:
        id: The task.
        name: What the user calls it.
        session_id: The session of the run, if there was one.
        end: How it ended: how its turn ended, or what kept it from running.
    """

    id: str
    name: str
    session_id: str | None
    end: str


SCHEDULE_DONE: EmitEvent[Done] = EmitEvent("schedules/done")
"""Emitted when a task has run, or could not."""


class TaskRunningError(Exception):
    """A task runs already. It is not begun again before it has ended."""


class Config(BaseModel):
    """The config of the plugin.

    Attributes:
        home: The home of the program, where the file of the tasks is.
        model: The model that a task asks.
        seconds: Every how many seconds the tasks are looked at.
    """

    home: Path
    model: CallConfig
    seconds: float = Field(default=30.0, gt=0)


def _now() -> int:
    return round(time.time() * 1000)


class Runner:
    """Looks at the tasks, and runs those that are due."""

    def __init__(self, ctx: Context, config: Config, agents: Agents) -> None:
        self._ctx = ctx
        self._config = config
        self._agents = agents
        self._running: dict[str, asyncio.Task[None]] = {}
        self._sessions: dict[str, str] = {}
        self._stopping: set[str] = set()
        self.clock = _now

    async def look(self) -> None:
        """Run what is due now, and pass over what is to be passed over."""
        try:
            schedules = await asyncio.to_thread(read, self._config.home)
        except SchedulesError as error:
            logger.warning("the tasks cannot be looked at: %s", error)
            return
        now = self.clock()
        for schedule in schedules.schedules:
            if schedule.id in self._running:
                continue
            what = due(schedule, now)
            if what == "skip":
                await self._noted(schedule.id, now, None, "passed over: its time was missed")
            elif what == "run":
                try:
                    lock = self._lock(schedule)
                except TaskRunningError:
                    continue
                try:
                    if not await self._noted(schedule.id, now, None, "running"):
                        lock.release()
                        continue
                    self._start(schedule, now, lock)
                except BaseException:
                    lock.release()
                    raise

    def _lock(self, schedule: Schedule) -> FileLock:
        path = self._config.home / f"schedule-{schedule.id}.lock"
        try:
            held = acquire(path)
        except OSError as error:
            raise TaskRunningError(f"Cannot lock task {schedule.id}: {error}") from error
        if held is None:
            raise TaskRunningError(f"the task {schedule.id} runs already")
        return held

    def running(self, key: str) -> bool:
        """Tell whether a task runs now."""
        return key in self._running

    def owns(self, session_id: str) -> bool:
        """A live schedule's session cannot be opened by another agent."""
        return session_id in self._sessions.values()

    async def stop_one(self, key: str) -> bool:
        """Stop a started task, waiting for its session and history to close."""
        task = self._running.get(key)
        if task is None or key not in self._sessions:
            return False
        if key not in self._stopping:
            self._stopping.add(key)
            task.cancel()
        await asyncio.shield(asyncio.gather(task, return_exceptions=True))
        return True

    async def run_now(self, key: str) -> str | None:
        """Run a task once now, whatever its times say and whether or not it is enabled.

        It runs as when it is due, and how it ends is written down and emitted in the same way.

        Returns:
            The session of the run, once it has begun, or ``None`` where it could not begin.
            :data:`SCHEDULE_DONE` says why.

        Raises:
            SchedulesError: The tasks cannot be read.
            LookupError: There is no such task.
            TaskRunningError: The task runs already.
        """
        schedules = await asyncio.to_thread(read, self._config.home)
        schedule = next((one for one in schedules.schedules if one.id == key), None)
        if schedule is None:
            raise LookupError(f"there is no task {key}")
        if key in self._running:
            raise TaskRunningError(f"the task {key} runs already")
        return await self._start(schedule, self.clock(), self._lock(schedule))

    def _start(self, schedule: Schedule, at: int, lock: FileLock) -> "asyncio.Future[str | None]":
        """Begin a run, and return what gives its session once it has begun."""
        began: asyncio.Future[str | None] = asyncio.get_running_loop().create_future()
        task = asyncio.ensure_future(self._run(schedule, at, began))
        self._running[schedule.id] = task

        def finished(done: asyncio.Task[None]) -> None:
            lock.release()
            self._running.pop(schedule.id, None)
            if not began.done():
                began.set_result(None)

        task.add_done_callback(finished)
        return began

    async def _noted(self, key: str, at: int, session_id: str | None, end: str) -> bool:
        recorded = False

        def note(schedules: Schedules) -> Schedules:
            nonlocal recorded
            for schedule in schedules.schedules:
                if schedule.id == key:
                    if end == "running" and session_id is None and due(schedule, at) != "run":
                        break
                    recorded = True
                    schedule.last = at
                    schedule.last_session = session_id
                    schedule.last_end = end
            return schedules

        try:
            await asyncio.to_thread(changed, self._config.home, note)
        except SchedulesError as error:
            logger.warning("what became of the task %s cannot be written down: %s", key, error)
            return False
        return recorded

    async def _run(self, schedule: Schedule, at: int, began: "asyncio.Future[str | None]") -> None:
        """Run a task: an agent of its own is asked its prompt, and how that ended is noted.

        The session is written down beside the task, and given to ``began``, before the agent
        is asked anything.
        """
        session_id = None
        end = "it did not end"
        try:
            spec = AgentSpec(
                cwd=schedule.cwd, model=self._config.model, system_prompt=DEFAULT_PROMPT
            )
            agent = await self._agents.create(self._ctx, spec)
            session_id = agent.id
            try:
                permissions = self._ctx.get(PERMISSIONS)
                if permissions is not None:
                    permissions.set_preset(agent.session, "workspace-write")
                if not await self._noted(schedule.id, at, session_id, "running"):
                    raise SchedulesError("the start of the task could not be recorded")
                self._sessions[schedule.id] = session_id
                self._ctx.emit(SCHEDULE_STARTED, Started(schedule.id, schedule.name, session_id))
                began.set_result(session_id)
                first = len(agent.session.events)
                agent.followup(schedule.prompt)
                await agent.when_idle()
            finally:
                await agent.close()
            ended = [
                event.data.reason
                for event in agent.session.events[first:]
                if isinstance(event.data, TurnEndEvent)
            ]
            end = next(reversed(ended), end)
            if end == "completed" and any(
                isinstance(event.data, ToolResultEvent)
                and event.data.error is not None
                and event.data.error.code
                in {"DENIED", "APPROVAL_UNAVAILABLE", "APPROVAL_REJECTED", "APPROVAL_CANCELLED"}
                for event in agent.session.events[first:]
            ):
                end = "blocked"
        except asyncio.CancelledError:
            end = "stopped" if schedule.id in self._stopping else "stopped: the program ended"
            raise
        except Exception as error:
            logger.warning("the task %s could not run: %s", schedule.id, error)
            end = f"it could not run: {error}"
        finally:
            self._sessions.pop(schedule.id, None)
            self._stopping.discard(schedule.id)
            if not began.done():
                began.set_result(None)
            with contextlib.suppress(Exception):
                await asyncio.shield(self._noted(schedule.id, self.clock(), session_id, end))
            self._ctx.emit(SCHEDULE_DONE, Done(schedule.id, schedule.name, session_id, end))

    async def run_forever(self) -> None:
        """Look at the tasks every so many seconds, until the program ends."""
        while True:
            await self.look()
            await asyncio.sleep(self._config.seconds)

    async def settled(self) -> None:
        """Wait until what runs has ended."""
        await asyncio.gather(*self._running.values(), return_exceptions=True)

    async def stop(self) -> None:
        """Stop what runs."""
        for task in list(self._running.values()):
            task.cancel()
        await asyncio.gather(*self._running.values(), return_exceptions=True)


RUNNER = ServiceKey[Runner]("schedules")
"""What runs the tasks, and runs one at once when it is asked to."""


def apply(ctx: Context, config: Config) -> None:
    """Look at the tasks and run them, for as long as the program runs."""
    runner = Runner(ctx, config, ctx.use(AGENTS))
    ctx.provide(RUNNER, runner)
    looking = asyncio.ensure_future(runner.run_forever())

    async def stopped() -> None:
        looking.cancel()
        with contextlib.suppress(asyncio.CancelledError):
            await looking
        await runner.stop()

    ctx.effect(lambda: stopped)
