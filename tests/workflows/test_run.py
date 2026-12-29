"""Run control uses the real interpreter, scheduler, journal, pool and allowance store."""

from __future__ import annotations

import asyncio
import json
from collections.abc import AsyncIterator, Awaitable, Callable, Mapping
from contextlib import suppress
from dataclasses import replace
from pathlib import Path
from typing import Literal

import pytest
from pydantic import JsonValue

from clavilux.approval import ApprovalAskedEvent, ApprovalDecidedEvent
from clavilux.kernel import Context
from clavilux.kernel.fiber import Fiber
from clavilux.llm import AssistantMessage, LlmFailure, ToolMessage, Usage
from clavilux.places import Root
from clavilux.prices import Money, SpentElsewhereEvent
from clavilux.session import (
    CORE_EVENTS,
    AsideEvent,
    AssistantAttemptEvent,
    Committed,
    EventData,
    Session,
    StepStartEvent,
    ToolCallEvent,
    ToolResultEvent,
)
from clavilux.session.lock import FileLock
from clavilux.subagents.types import SubagentType
from clavilux.workflows import run as run_module
from clavilux.workflows.config import Config
from clavilux.workflows.events import RunAnswer, WorkflowUsageEvent
from clavilux.workflows.isolation import IsolationUsage
from clavilux.workflows.journal import (
    BegunLine,
    FinishedLine,
    JournalFile,
    JournalLine,
    Replay,
    read_journal,
)
from clavilux.workflows.pool import AgentPool
from clavilux.workflows.records import (
    PhaseRecord,
    RunFiles,
    RunRecord,
    RunStore,
    RunStoreError,
)
from clavilux.workflows.run import Run
from clavilux.workflows.script import Script
from clavilux.workflows.script.values import Limits
from clavilux.workflows.spending import SpendPermit, SpendScope, SpendSnapshot, TaskSpendStore
from clavilux.workflows.types import (
    LIVE,
    AgentOrder,
    AgentResult,
    AgentRunner,
    Held,
    ParentInfo,
    RunContext,
    RunDeps,
    RunEnd,
    RunError,
    RunHandle,
    RunLimits,
    RunSource,
    WorktreeNote,
)
from support.workflows import FakeClock, FakeRunner, result, script
from workflows.test_ledger import header, prices, reply
from workflows.test_primitives import Answers
from workflows.test_records import sample
from workflows.test_scheduler import parent

GUARD_SECONDS = 10
SOURCE = RunSource("inline", None, None, True)


# How long a wait looks away between two looks. Much of what is waited for is done in threads
# (the journal, the records, the spending store), and a loop that only yields keeps them from
# the interpreter: under coverage a wait of 10 ms took a second, and on a runner more than 10 s.
LOOK_SECONDS = 0.001


async def until(condition: Callable[[], bool]) -> None:
    """Bound a rendezvous, without relying on a particular number of scheduling turns."""
    async with asyncio.timeout(GUARD_SECONDS):
        while not condition():  # noqa: ASYNC110 - predicates observe independent real tasks
            await asyncio.sleep(LOOK_SECONDS)


async def soon(condition: Callable[[], bool]) -> None:
    """Catch a state that lasts only until another task's next turn, by yielding alone.

    Nothing that brings the state about may be done in a thread, which yielding alone holds up.
    """
    async with asyncio.timeout(GUARD_SECONDS):
        while not condition():  # noqa: ASYNC110 - the state is caught before it passes
            await asyncio.sleep(0)


class Factory:
    def __init__(self, ctx: Context, path: Path) -> None:
        self.ctx, self.path = ctx, path
        self.clock = FakeClock(1000)
        self.store = RunStore(path / "runs")
        self.spending = TaskSpendStore(path / "home")
        self.config = Config(home=path / "home")
        self.places = asyncio.Semaphore(32)
        self.output = 0
        self.output_at: Callable[[RunHandle], int] = lambda _run: self.output
        self.parent = parent(path)
        self.runs: list[Run] = []
        self.changed: list[tuple[str, str]] = []
        self.reads: list[str] = []
        self.denied: dict[str, str] = {}
        self.installed: list[Session] = []
        self.kinds_found: dict[str, SubagentType] = {}
        self.nested: dict[str, tuple[Script, RunSource]] = {}
        self.balance_calls: list[str] = []
        self.available: bool | None = False
        self.steered: list[tuple[str, str]] = []
        self.listening: set[str] = set()
        self.merging: Callable[[RunHandle, str, Path], Awaitable[RunAnswer | None]] | None = None

    def files(self, run: Run) -> RunFiles:
        return self.store.files(self.path, run.id)

    async def resolve(
        self, name: str | None, path: str | None, run: RunHandle
    ) -> tuple[Script, RunSource]:
        assert run in self.runs
        return self.nested[name or path or ""]

    async def kinds(self, cwd: Path) -> Mapping[str, SubagentType]:
        assert cwd == self.path
        return self.kinds_found

    async def readable(self, run: RunHandle, path: str) -> str | None:
        assert run in self.runs
        self.reads.append(path)
        return self.denied.get(path)

    async def origins(self, session: Session, captured: ParentInfo) -> Callable[[], None]:
        assert captured == self.parent
        self.installed.append(session)
        return lambda: None

    def steer(self, session_id: str, text: str) -> bool:
        self.steered.append((session_id, text))
        return session_id in self.listening

    async def balance(self, provider: str) -> bool | None:
        self.balance_calls.append(provider)
        return self.available

    def make(
        self,
        body: str,
        *,
        runner: AgentRunner | None = None,
        replay: Replay | None = None,
        budget: int | None = None,
        spent0: int = 0,
        limits: RunLimits | None = None,
        caps: Mapping[str, float] | None = None,
        chain: str = "chain",
        args: JsonValue = None,
        reuse_all: bool = False,
        ask_merge: bool = False,
        approvals: Literal["ask", "never"] = "ask",
    ) -> Run:
        parsed = script(body)
        record = sample(self.path, f"{len(self.runs):08x}").model_copy(
            update={
                "status": "starting",
                "task_seq": self.parent.task_seq,
                "chain_id": chain,
                "task_caps": dict(self.config.task_caps),
                "fallback_tokens": self.config.fallback_tokens,
                "resumed_from": None if replay is None else replay.run_id,
                "reuse_all": reuse_all,
                "ask_merge": ask_merge,
                "phases": tuple(
                    PhaseRecord(title=p.title, detail=p.detail, model=p.model)
                    for p in parsed.meta.phases
                ),
            }
        )
        files = self.store.create(record, parsed.source, args)
        lock = self.store.lock(files)
        assert lock is not None
        deps = RunDeps(
            runner or Answers(),
            self.store,
            self.places,
            prices(),
            self.clock,
            lambda run: self.changed.append((run.id, run.status)),
            self.resolve,
            lambda run: self.output_at(run),
            self.kinds,
            self.readable,
            self.origins,
            self.spending,
            self.balance,
            self.config,
            steer=self.steer,
            merging=self.merging,
        )
        run = Run(
            deps,
            record,
            parsed,
            SOURCE,
            args,
            self.parent,
            self.ctx.scope(record.id),
            JournalFile.create(files.journal),
            lock,
            replay,
            self.config.caps if caps is None else caps,
            budget,
            spent0,
            limits or RunLimits(3, 100, 4096, 300, 60, 120, Limits()),
            approvals,
        )
        self.runs.append(run)
        return run

    async def finish(self, run: Run) -> RunEnd:
        end = await asyncio.wait_for(run.ended(), GUARD_SECONDS)
        await asyncio.wait_for(run.cleaned(), GUARD_SECONDS)
        return end

    async def dispose(self) -> None:
        for run in self.runs:
            if run.status in LIVE and run.status != "stopping":
                run.stop("test cleanup")
            # Tests asserting storage failures observe their exceptions themselves too.
            await asyncio.wait_for(
                asyncio.gather(run.ended(), run.cleaned(), return_exceptions=True), GUARD_SECONDS
            )


@pytest.fixture
async def factory(ctx: Context, tmp_path: Path) -> AsyncIterator[Factory]:
    made = Factory(ctx, tmp_path)
    yield made
    await made.dispose()


class EventRunner(FakeRunner):
    """A child which lets the test commit real session events before it finishes."""

    def __init__(
        self, ctx: Context, *, prefix: tuple[EventData, ...] = (), name: str = "child-events"
    ) -> None:
        super().__init__()
        kinds = {
            kind.event_type: kind
            for kind in (
                *CORE_EVENTS,
                WorkflowUsageEvent,
                SpentElsewhereEvent,
                ApprovalAskedEvent,
                ApprovalDecidedEvent,
            )
        }
        self.session = Session(ctx, name, kinds, clock=lambda: 0)
        for data in prefix:
            self.session.append(data)
        self.ready = asyncio.Event()
        self.release_child = asyncio.Event()

    def emit(self, run: Run, data: EventData) -> None:
        event = self.session.append(data)
        run.heard(Committed(self.session, event))

    async def run(self, ctx: RunContext, order: AgentOrder) -> AgentResult:
        self.orders.append(order)
        self.entered.put_nowait(order)
        await ctx.install_origins(self.session)
        ctx.started(order.key, self.session.id, ctx.parent.cwd, None, "p/m")
        self.ready.set()
        try:
            await self.release_child.wait()
            outcome: Literal["done", "stopped"] = "done"
        except asyncio.CancelledError:
            outcome = "stopped"
        usage, money, unpriced = ctx.spent_of(order.key)
        return AgentResult(
            outcome,
            "ok",
            usage,
            money,
            unpriced,
            1,
            None,
            self.session.id,
            str(ctx.parent.cwd),
            None,
            (),
        )


async def with_events(factory: Factory) -> tuple[Run, EventRunner, str]:
    runner = EventRunner(factory.ctx)
    run = factory.make("return await agent('work')", runner=runner)
    run.begin()
    await asyncio.wait_for(runner.ready.wait(), GUARD_SECONDS)
    return run, runner, runner.orders[0].key


async def settle_usage(run: Run, key: str) -> None:
    permit = await run.request_permit(key)
    await permit.release()


async def test_return_data_persists_result_summary_and_releases_lock(factory: Factory) -> None:
    run = factory.make("log('hello')\nphase('Review')\nreturn {'answer': args}", args=[1, True])
    assert run.id == run.run_id
    assert run.parent_session_id == "parent"
    assert run.name == "review"
    assert run.status == "starting"
    run.begin()
    assert factory.store.read(factory.files(run)).status == "running"
    end = await factory.finish(run)
    assert end.status == run.status == "completed"
    assert end.result == {"answer": [1, True]}
    assert end.result_path == factory.files(run).result
    assert json.loads(factory.files(run).result.read_text(encoding="utf-8")) == end.result
    record = factory.store.read(factory.files(run))
    assert record.returned
    assert record.ended_at == factory.clock()
    assert record.log_tail == ("hello",)
    assert record.phases[-1].title == "Review"
    assert record.detail is None
    assert run.rows() == ()
    assert run.spent_of("missing") == (Usage(), (), ())
    assert run.owns("unrelated") is None
    assert run.directory == factory.files(run).directory
    lock = factory.store.lock(factory.files(run))
    assert lock is not None
    lock.release()
    replay = read_journal(factory.files(run).journal, run.id)
    assert replay.run_id == run.id
    assert replay.finished == "completed"


@pytest.mark.parametrize(
    ("body", "reason"),
    [
        ("return 1 / 0", "division"),
        ("return lambda: 1", "data"),
        ("if args:\n    missing = 1\nreturn missing", "missing"),
    ],
)
async def test_script_error_and_nondata_result_fail_without_result_file(
    factory: Factory, body: str, reason: str
) -> None:
    run = factory.make(body)
    run.begin()
    end = await factory.finish(run)
    assert end.status == "failed"
    assert reason in (end.detail or "")
    assert run.record.stop_cause == "failure"
    assert not factory.files(run).result.exists()


@pytest.mark.parametrize("begun", [False, True])
async def test_stop_before_execution_first_turn_still_cleans(factory: Factory, begun: bool) -> None:
    runner = Answers()
    run = factory.make("return await agent('never')", runner=runner)
    if begun:
        run.begin()
    run.stop("requested", cause="process")
    assert run.status == "stopping"
    end = await factory.finish(run)
    assert end.status == "stopped"
    assert end.detail == "requested"
    assert run.record.stop_cause == "process"
    assert runner.orders == []
    assert read_journal(factory.files(run).journal, run.id).finished == "stopped"


async def test_control_rejects_wrong_states_and_unknown_agents(factory: Factory) -> None:
    run = factory.make("return 1")
    for control in (run.pause, run.proceed, lambda: run.skip("missing")):
        with pytest.raises(RunError) as caught:
            control()
        assert caught.value.code == "RUN_STATE"
    with pytest.raises(RunError, match="belongs"):
        await run.gate("missing")
    with pytest.raises(RunError, match="belongs"):
        await run.hold("missing", Held("limit", None, "wait", None))
    run.begin()
    with pytest.raises(RunError, match="begun"):
        run.begin()
    await factory.finish(run)
    for control in (run.pause, run.proceed, lambda: run.stop("late"), lambda: run.skip("missing")):
        with pytest.raises(RunError):
            control()


async def test_pause_blocks_first_admission_and_resumes_phase(factory: Factory) -> None:
    runner = Answers()
    run = factory.make("return await agent('work')", runner=runner)
    run.begin()
    run.phase("Main")
    run.pause()
    assert factory.store.read(factory.files(run)).status == "paused"
    await asyncio.sleep(0)
    assert runner.orders == []
    run.phase("Next")
    assert run.record.detail == "Main"
    run.proceed()
    assert run.record.detail == "Next"
    assert (await factory.finish(run)).result == "work"


async def test_pause_gates_next_request_and_foreign_sessions_do_not_own_rows(
    factory: Factory,
) -> None:
    run, runner, key = await with_events(factory)
    run.pause()
    gate = asyncio.create_task(run.gate(key))
    await asyncio.sleep(0)
    assert not gate.done()
    ref = run.owns(runner.session.id)
    assert ref is not None
    assert ref.run is run
    assert ref.key == key
    other = EventRunner(factory.ctx, name="foreign")
    run.heard(Committed(other.session, other.session.append(reply(999))))
    assert run.record.usage.output_tokens == 0
    run.proceed()
    await gate
    runner.release_child.set()
    assert (await factory.finish(run)).status == "completed"


async def test_holds_keep_first_reason_and_continue_clears_rows(factory: Factory) -> None:
    runner = FakeRunner()
    run = factory.make("return await parallel([agent('a'), agent('b')])", runner=runner)
    run.begin()
    await until(lambda: len(runner.orders) == 2)
    first, second = (order.key for order in runner.orders)
    run.phase("Build")
    holds = [
        asyncio.create_task(run.hold(first, Held("rate", "p", "first", None))),
        asyncio.create_task(run.hold(second, Held("limit", "q", "second", None))),
    ]
    await until(lambda: all(row.state == "held" for row in run.rows()))
    assert run.record.held is not None
    assert run.record.held.said == "first"
    assert run.record.detail is None
    run.phase("Later")
    assert run.record.detail is None
    run.proceed()
    assert run.record.held is None
    assert run.record.detail == "Later"
    await asyncio.gather(*holds)
    assert all(row.state == "running" for row in run.rows())
    for order in runner.orders:
        runner.release(order.key)
    assert (await factory.finish(run)).status == "completed"


async def test_foreground_hold_stops_and_retains_resume_reason(factory: Factory) -> None:
    factory.config = factory.config.model_copy(update={"background": False})
    run, _runner, key = await with_events(factory)
    with pytest.raises(asyncio.CancelledError):
        await run.hold(key, Held("limit", "p", "quota", 12345, "QUOTA"))
    end = await factory.finish(run)
    assert end.status == "stopped"
    assert end.detail == "held: quota"
    assert run.record.held is not None
    assert run.record.held.code == "QUOTA"
    assert run.rows()[0].state == "held"


@pytest.mark.parametrize("outcome", ["failed", "skipped", "done"])
async def test_agent_failure_changes_completion_but_skip_does_not(
    factory: Factory, outcome: Literal["failed", "skipped", "done"]
) -> None:
    runner = Answers({0: replace(result("answer"), outcome=outcome, reason="reason")})
    run = factory.make("await agent('one')\nreturn 7", runner=runner)
    run.begin()
    end = await factory.finish(run)
    assert end.status == ("completed-with-failures" if outcome == "failed" else "completed")
    assert end.result == 7
    assert run.rows()[0].state == outcome
    with pytest.raises(RunError):
        run.skip(run.rows()[0].key)


async def test_skip_running_and_queued_calls_remain_distinct(factory: Factory) -> None:
    runner = FakeRunner()
    limits = RunLimits(1, 10, 30, 20, 60, 120, Limits())
    run = factory.make(
        "return await parallel([agent('first'), agent('queued')])", runner=runner, limits=limits
    )
    run.begin()
    await until(lambda: len(run.rows()) == 2 and len(runner.orders) == 1)
    first, queued = (row.key for row in run.rows())
    run.skip(queued)
    with pytest.raises(RunError):
        run.skip(queued)
    run.skip(first)
    end = await factory.finish(run)
    assert end.status == "completed"
    assert len(runner.orders) == 1
    assert run.record.counts.skipped == 2


async def test_abandoned_start_and_unawaited_pending_are_reported(factory: Factory) -> None:
    runner = FakeRunner()
    run = factory.make(
        "pending = agent('unawaited')\nstart(agent('unfinished'))\nreturn 9", runner=runner
    )
    run.begin()
    assert (await factory.finish(run)).result == 9
    assert any("started tasks" in line for line in run.log_lines())
    assert any("never awaited" in line for line in run.log_lines())


async def test_run_clock_excludes_paused_and_held_wall_time(factory: Factory) -> None:
    run, runner, key = await with_events(factory)
    for _ in range(2):
        factory.clock.advance(10_000)
        run.phase("working")
    run.pause()
    factory.clock.advance(500_000)
    run.proceed()
    hold = asyncio.create_task(run.hold(key, Held("rate", None, "wait", None)))
    await until(lambda: run.status == "held")
    factory.clock.advance(500_000)
    run.proceed()
    await hold
    for _ in range(11):
        factory.clock.advance(9000)
        run.phase("working")
    run.phase("still in time")
    await asyncio.sleep(0)
    assert run.status == "running"
    factory.clock.advance(2_000)
    run.phase("past limit")
    end = await factory.finish(run)
    assert end.status == "failed"
    assert "longer than 120" in (end.detail or "")
    assert runner.orders
    assert run.record.stop_cause == "failure"


class ClockSleep:
    def __init__(self, clock: FakeClock) -> None:
        self.clock = clock
        self.entered: asyncio.Queue[float] = asyncio.Queue()
        self.releases: asyncio.Queue[None] = asyncio.Queue()

    async def __call__(self, seconds: float) -> None:
        self.entered.put_nowait(seconds)
        await self.releases.get()
        self.clock.advance(int(seconds * 1000))


async def test_limit_reset_waits_thirty_seconds_then_continues(
    factory: Factory, monkeypatch: pytest.MonkeyPatch
) -> None:
    timer = ClockSleep(factory.clock)
    monkeypatch.setattr(run_module, "sleep", timer)
    run, runner, key = await with_events(factory)
    held = asyncio.create_task(run.hold(key, Held("limit", "p", "reset", factory.clock() + 60_000)))
    assert await asyncio.wait_for(timer.entered.get(), GUARD_SECONDS) == 90
    assert run.status == "held"
    timer.releases.put_nowait(None)
    await asyncio.wait_for(held, GUARD_SECONDS)
    assert run.status == "running"
    runner.release_child.set()
    await factory.finish(run)


async def test_far_reset_and_nonlimit_holds_wait_for_user(
    factory: Factory, monkeypatch: pytest.MonkeyPatch
) -> None:
    timer = ClockSleep(factory.clock)
    monkeypatch.setattr(run_module, "sleep", timer)
    run, runner, key = await with_events(factory)
    for held in (
        Held("limit", "unknown", "tomorrow", factory.clock() + 7 * 3600_000),
        Held("rate", None, "rate", factory.clock()),
    ):
        waiting = asyncio.create_task(run.hold(key, held))
        await until(lambda: run.status == "held")
        await asyncio.sleep(0)
        assert timer.entered.empty()
        run.proceed()
        await waiting
    runner.release_child.set()
    await factory.finish(run)


async def test_deepseek_balance_polls_without_raising_caps(
    factory: Factory, monkeypatch: pytest.MonkeyPatch
) -> None:
    timer = ClockSleep(factory.clock)
    monkeypatch.setattr(run_module, "sleep", timer)
    run, runner, key = await with_events(factory)
    waiting = asyncio.create_task(run.hold(key, Held("limit", "deepseek", "balance", None)))
    assert await asyncio.wait_for(timer.entered.get(), GUARD_SECONDS) == 600
    timer.releases.put_nowait(None)
    assert await asyncio.wait_for(timer.entered.get(), GUARD_SECONDS) == 600
    assert factory.balance_calls == ["deepseek"]
    assert run.status == "held"
    factory.available = True
    timer.releases.put_nowait(None)
    await asyncio.wait_for(waiting, GUARD_SECONDS)
    assert run.status == "running"
    assert run.record.caps == {"USD": 20}
    runner.release_child.set()
    await factory.finish(run)


@pytest.mark.parametrize("answer", ["allowed-once", "rejected", None])
async def test_equal_questions_serialize_but_never_share_once_answers(
    factory: Factory, answer: RunAnswer | None
) -> None:
    run = factory.make("return 1")
    entered: list[int] = []
    release = asyncio.Event()

    async def ask() -> RunAnswer | None:
        entered.append(len(entered))
        await release.wait()
        return answer

    first = asyncio.create_task(run.asked("read", "x", ask))
    second = asyncio.create_task(run.asked("read", "x", ask))
    await until(lambda: entered == [0])
    assert not run.granted("read", "x")
    release.set()
    assert await first == await second == answer
    assert entered == [0, 1]
    assert not run.granted("read", "x")


async def test_run_grant_is_exact_and_callback_decides_whether_reusable(factory: Factory) -> None:
    run = factory.make("return 1")
    called: list[str] = []

    async def authorize() -> RunAnswer:
        called.append("ask")
        return "allowed-for-run"

    assert await run.asked("read", "x", authorize) == "allowed-for-run"
    assert run.granted("read", "x")
    assert not run.granted("read", "X")
    assert not run.granted("read", None)

    async def no_standing() -> RunAnswer:
        called.append("no standing")
        return "allowed-once"

    assert await run.asked("read", "x", no_standing) == "allowed-once"
    assert called == ["ask", "no standing"]
    resumed = factory.make("return 1")
    assert not resumed.granted("read", "x")


async def test_cancelled_question_does_not_block_next_asker(factory: Factory) -> None:
    run = factory.make("return 1")
    entered = asyncio.Event()

    async def wait() -> RunAnswer:
        entered.set()
        await asyncio.Event().wait()
        return "rejected"

    async def answer() -> RunAnswer:
        return "allowed-once"

    first = asyncio.create_task(run.asked("shell", None, wait))
    await entered.wait()
    second = asyncio.create_task(run.asked("shell", None, answer))
    first.cancel()
    with pytest.raises(asyncio.CancelledError):
        await first
    assert await second == "allowed-once"


async def test_progress_approval_states_and_event_identity(factory: Factory) -> None:
    run, runner, key = await with_events(factory)
    runner.emit(run, StepStartEvent(turn=1, step=1))
    runner.emit(run, ToolCallEvent(call_id="c", name="read", arguments='{"path":"some-file"}'))
    assert run.rows()[0].steps == 1
    assert run.rows()[0].calls == 1
    assert run.rows()[0].doing == "read: some-file"
    runner.emit(run, ApprovalAskedEvent(call_id="c", tool="read", summary="Read file"))
    assert run.rows()[0].state == "waiting"
    runner.emit(run, ApprovalDecidedEvent(call_id="c", outcome="allowed-once"))
    assert run.rows()[0].state == "running"
    runner.emit(run, header())
    runner.emit(run, reply(1_000_000))
    run.heard(Committed(runner.session, runner.session.events[-1]))
    await settle_usage(run, key)
    assert run.spent_of(key) == (
        Usage(output_tokens=1_000_000),
        (Money(currency="USD", amount=2),),
        (),
    )
    assert run.record.chain_spent == run.record.task_spent == {"USD": 2}
    assert run.record.spend_cursors == {runner.session.id: len(runner.session.events) - 1}
    runner.release_child.set()
    await factory.finish(run)


@pytest.mark.parametrize("attempt", [False, True])
async def test_reported_zero_usage_is_known_but_legacy_zero_is_unknown(
    factory: Factory, attempt: bool
) -> None:
    run, runner, key = await with_events(factory)
    runner.emit(run, StepStartEvent(turn=1, step=1))
    runner.emit(run, WorkflowUsageEvent())
    zero = (
        AssistantAttemptEvent(
            message=AssistantMessage(content=()),
            usage=Usage(),
            failure=LlmFailure(code="failed", message="failed"),
        )
        if attempt
        else reply(0)
    )
    runner.emit(run, zero)
    await settle_usage(run, key)
    assert not run.record.fallback.unknown
    runner.emit(run, zero)
    await until(lambda: run.record.fallback.unknown)
    assert run.record.fallback.unknown
    run.stop("unknown usage")
    await factory.finish(run)


async def test_usage_marker_does_not_cross_step_or_apply_to_aside(factory: Factory) -> None:
    run, runner, _key = await with_events(factory)
    runner.emit(run, WorkflowUsageEvent())
    runner.emit(run, StepStartEvent(turn=1, step=2))
    runner.emit(run, reply(0))
    await until(lambda: run.record.fallback.unknown)
    runner.emit(run, WorkflowUsageEvent())
    runner.emit(run, AsideEvent(purpose="summary", usage=Usage()))
    runner.emit(run, reply(0))
    run.stop("finish")
    await factory.finish(run)
    chain, _task = await factory.spending.snapshot(SpendScope("parent", 1, "chain"))
    assert chain.unknown


async def test_pricing_is_per_event_and_old_unpriced_usage_does_not_taint_new_model(
    factory: Factory,
) -> None:
    run, runner, key = await with_events(factory)
    runner.emit(run, header("unlisted"))
    runner.emit(run, reply(11))
    runner.emit(run, header())
    runner.emit(run, reply(1_000_000))
    await settle_usage(run, key)
    assert run.record.money == {"USD": 2}
    assert run.record.unpriced == ("p/unlisted",)
    assert run.record.fallback.chain_used == 11
    assert run.record.fallback.task_used == 11
    runner.release_child.set()
    await factory.finish(run)


async def test_spent_elsewhere_and_aside_pair_charge_once_ignore_workflow_summary(
    factory: Factory,
) -> None:
    run, runner, key = await with_events(factory)
    runner.emit(run, header("other"))
    runner.emit(
        run,
        SpentElsewhereEvent(
            purpose="summary", amounts=(Money(currency="USD", amount=3),), unpriced=()
        ),
    )
    await until(lambda: run.record.fallback.unknown)
    runner.emit(run, AsideEvent(purpose="summary", usage=Usage(output_tokens=99)))
    runner.emit(
        run,
        SpentElsewhereEvent(
            purpose="workflow", amounts=(Money(currency="USD", amount=100),), unpriced=()
        ),
    )
    runner.emit(run, AsideEvent(purpose="workflow", usage=Usage(output_tokens=1_000_000)))
    await until(lambda: not run.record.fallback.unknown)
    await settle_usage(run, key)
    assert run.record.money == run.record.chain_spent == {"USD": 3}
    assert run.record.usage.output_tokens == 99
    assert run.record.fallback.chain_used == 0
    runner.release_child.set()
    await factory.finish(run)


async def test_permit_release_waits_for_durable_charge(
    factory: Factory, monkeypatch: pytest.MonkeyPatch
) -> None:
    run, runner, key = await with_events(factory)
    permit = await run.request_permit(key)
    original = factory.spending.fold
    entered, release = asyncio.Event(), asyncio.Event()

    async def fold(
        scope: SpendScope,
        session_id: str,
        seq: int,
        usage: Usage,
        money: tuple[Money, ...],
        unpriced: tuple[str, ...],
        unknown: bool,
    ) -> None:
        entered.set()
        await release.wait()
        return await original(scope, session_id, seq, usage, money, unpriced, unknown)

    monkeypatch.setattr(factory.spending, "fold", fold)
    runner.emit(run, header())
    runner.emit(run, reply(1_000_000))
    await entered.wait()
    releasing = asyncio.create_task(permit.release())
    await asyncio.sleep(0)
    assert not releasing.done()
    release.set()
    await asyncio.wait_for(releasing, GUARD_SECONDS)
    assert run.record.chain_spent == {"USD": 2}
    runner.release_child.set()
    await factory.finish(run)


async def test_event_arriving_during_snapshot_is_not_left_in_charge_queue(
    factory: Factory, monkeypatch: pytest.MonkeyPatch
) -> None:
    run, runner, key = await with_events(factory)
    original = factory.spending.allowance
    entered, release = asyncio.Event(), asyncio.Event()
    paused = False

    async def snapshot(
        scope: SpendScope, caps: Mapping[str, float], task_caps: Mapping[str, float]
    ) -> tuple[SpendSnapshot, SpendSnapshot, tuple[int, int]]:
        nonlocal paused
        if not paused:
            paused = True
            entered.set()
            await release.wait()
        return await original(scope, caps, task_caps)

    monkeypatch.setattr(factory.spending, "allowance", snapshot)
    runner.emit(run, header())
    runner.emit(run, reply(1_000_000))
    await entered.wait()
    runner.emit(run, reply(2_000_000))
    release.set()
    await settle_usage(run, key)
    assert run.record.chain_spent == {"USD": 6}
    runner.release_child.set()
    await factory.finish(run)


async def test_raise_caps_is_user_only_above_both_cumulative_totals(factory: Factory) -> None:
    run, runner, key = await with_events(factory)
    runner.emit(run, header())
    runner.emit(run, reply(10_000_000))
    await until(lambda: run.record.chain_spent == {"USD": 20})
    request = asyncio.create_task(run.request_permit(key))
    await until(lambda: run.status == "held")
    assert run.record.held is not None
    assert run.record.held.why == "spend"
    for caps in (None, {"USD": 20}, {"USD": 19}, {"USD": -1}, {"USD": float("nan")}, {"": 30}):
        with pytest.raises(RunError):
            run.proceed(caps)
    run.proceed({"USD": 25})
    assert run.record.caps == run.record.task_caps == {"USD": 25}
    permit = await asyncio.wait_for(request, GUARD_SECONDS)
    await permit.release()
    runner.release_child.set()
    await factory.finish(run)


async def test_empty_rate_limit_rejection_does_not_poison_later_requests(factory: Factory) -> None:
    run, runner, key = await with_events(factory)
    runner.emit(
        run,
        AssistantAttemptEvent(
            message=AssistantMessage(content=()),
            usage=Usage(),
            failure=LlmFailure(code="RATE_LIMIT", status=429, message="retry later"),
        ),
    )
    await asyncio.wait_for(settle_usage(run, key), GUARD_SECONDS)
    assert not run.record.fallback.unknown
    runner.release_child.set()
    await factory.finish(run)


async def test_unknown_confirmation_exposes_actual_token_ceiling(factory: Factory) -> None:
    factory.config = factory.config.model_copy(update={"fallback_tokens": 10})
    run, runner, key = await with_events(factory)
    runner.emit(run, header("unlisted"))
    runner.emit(run, reply(10))
    runner.emit(run, reply(0))
    await until(lambda: run.record.fallback.unknown)
    request = asyncio.create_task(run.request_permit(key))
    await until(lambda: run.status == "held")
    held = run.record.held
    assert held is not None
    assert held.code == "SPEND_UNKNOWN"
    await run.acknowledge_unknown()
    with pytest.raises(RunError, match="fallback"):
        run.proceed()
    after = run.record.held
    assert after is not None
    assert after.code == "SPEND_TOKENS"
    assert not request.done()
    run.proceed(fallback_tokens=11)
    permit = await asyncio.wait_for(request, GUARD_SECONDS)
    await permit.release()
    assert run.record.fallback_tokens == 11
    assert run.record.fallback.chain_used == 10
    runner.release_child.set()
    await factory.finish(run)


async def test_unknown_usage_refuses_continue_even_with_higher_cap(factory: Factory) -> None:
    run, runner, key = await with_events(factory)
    runner.emit(run, reply(0))
    await until(lambda: run.record.fallback.unknown)
    request = asyncio.create_task(run.request_permit(key))
    await until(lambda: run.status == "held")
    with pytest.raises(RunError, match="unreconciled"):
        run.proceed({"USD": 100})
    run.stop("reconcile")
    with pytest.raises(asyncio.CancelledError):
        await request
    await factory.finish(run)


async def test_unpriced_token_allowance_is_not_replenished_by_a_money_raise(
    factory: Factory,
) -> None:
    factory.config = factory.config.model_copy(update={"fallback_tokens": 10})
    run, runner, key = await with_events(factory)
    runner.emit(run, header("unlisted"))
    runner.emit(run, reply(10))
    await until(lambda: run.record.fallback.chain_used == 10)
    request = asyncio.create_task(run.request_permit(key))
    await until(lambda: run.status == "held")
    with pytest.raises(RunError, match="fallback"):
        run.proceed({"USD": 100})
    run.stop("fallback exhausted")
    with pytest.raises(asyncio.CancelledError):
        await request
    await factory.finish(run)


async def test_adding_a_priced_currency_recounts_fallback_before_a_new_request(
    factory: Factory,
) -> None:
    factory.config = factory.config.model_copy(update={"fallback_tokens": 10})
    run, runner, key = await with_events(factory)
    runner.emit(run, header("other"))
    runner.emit(run, reply(10))
    await until(lambda: run.record.fallback.chain_used == 10)
    request = asyncio.create_task(run.request_permit(key))
    await until(lambda: run.status == "held")
    run.proceed({"CNY": 1})
    permit = await asyncio.wait_for(request, GUARD_SECONDS)
    assert run.record.fallback.chain_used == 0
    assert run.record.fallback.task_used == 0
    await permit.release()
    runner.release_child.set()
    await factory.finish(run)


async def test_isolation_reservations_are_saved_before_the_callback_returns(
    factory: Factory,
) -> None:
    run = factory.make("return 1")
    note = WorktreeNote("one", "branch", str(factory.path / "tree"), "base", None, False)
    run.isolation_changed(IsolationUsage(2, 120, (note,)))
    stored = factory.store.read(factory.files(run))
    assert stored.isolation.calls == 2
    assert stored.isolation.copied_bytes == 120
    assert stored.isolation.kept[0].runtime() == note
    run.isolation_changed(IsolationUsage(2, 120, (replace(note, kept=True),)))
    assert factory.store.read(factory.files(run)).isolation.kept[0].kept


async def test_log_is_bounded_on_disk_and_overflow_uses_one_replaceable_tail(
    factory: Factory,
) -> None:
    run = factory.make("return 1")
    run.log("x" * 3000)
    for index in range(10_010):
        run.log(str(index))
    lines = run.log_lines()
    assert len(lines) == 10_001
    assert len(lines[0]) == 2000
    assert lines[0].endswith("…")
    assert lines[-1] == "the log is full: 11 more lines were dropped"
    assert run.log_lines(1) == (lines[-1],)
    assert run.log_lines(0) == ()
    with pytest.raises(ValueError, match="negative"):
        run.log_lines(-1)
    disk = factory.files(run).log.read_text(encoding="utf-8").splitlines()
    assert len(disk) == 10_001
    assert sum("the log is full" in line for line in disk) == 1
    assert disk[-1].endswith(lines[-1])
    assert len(run.record.log_tail) == 200


async def test_replace_log_tail_truncates_previous_summary_and_rejects_bad_offsets(
    factory: Factory,
) -> None:
    run = factory.make("return 1")
    files = factory.files(run)
    factory.store.log(files, "retained")
    prefix = files.log.read_bytes()
    after = factory.store.replace_log_tail(files, "long summary" * 50)
    assert after == len(prefix)
    assert factory.store.replace_log_tail(files, "short", after=after) == after
    content = files.log.read_bytes()
    assert content.startswith(prefix)
    assert content.endswith(b" short\n")
    assert b"long summary" not in content
    for bad in (-1, len(content) + 1):
        with pytest.raises(RunStoreError, match="outside"):
            factory.store.replace_log_tail(files, "bad", after=bad)
    assert files.log.read_bytes() == content


async def test_result_write_failure_is_reported_and_unlocks_after_cleanup(
    factory: Factory, monkeypatch: pytest.MonkeyPatch
) -> None:
    run = factory.make("return 1")

    def fail(files: RunFiles, value: JsonValue) -> None:
        raise RunStoreError("cannot write result")

    monkeypatch.setattr(factory.store, "result", fail)
    run.begin()
    with pytest.raises(RunStoreError, match="cannot write result"):
        await run.ended()
    with pytest.raises(RunStoreError, match="cannot write result"):
        await run.cleaned()
    lock = factory.store.lock(factory.files(run))
    assert lock is not None
    lock.release()


async def test_interpreter_limit_is_uncatchable_and_marks_run_failed(factory: Factory) -> None:
    run = factory.make(
        "try:\n    while True:\n        pass\nexcept Exception:\n    return 'caught'",
        limits=RunLimits(2, 10, 30, 20, 60, 120, Limits(steps=1000, yield_every=20)),
    )
    run.begin()
    end = await factory.finish(run)
    assert end.status == "failed"
    assert "limit of the interpreter" in (end.detail or "")
    assert end.result_path is None
    assert run.record.stop_cause == "failure"


class BrokenRunner:
    async def run(self, ctx: RunContext, order: AgentOrder) -> AgentResult:
        ctx.started(order.key, "broken", ctx.parent.cwd, None, "p/m")
        raise RuntimeError("internal runner fault")


async def test_internal_runner_fault_cancels_script_and_finishes_failed(factory: Factory) -> None:
    run = factory.make("return await agent('broken')", runner=BrokenRunner())
    run.begin()
    end = await factory.finish(run)
    assert end.status == "failed"
    assert end.detail == "internal runner fault"
    assert run.record.stop_cause == "failure"


class BreaksWhenStopped(FakeRunner):
    """An agent whose runner fails while the run is being stopped."""

    async def run(self, ctx: RunContext, order: AgentOrder) -> AgentResult:
        self.entered.put_nowait(order)
        ctx.started(order.key, "breaks", ctx.parent.cwd, None, "p/m")
        with suppress(asyncio.CancelledError):
            await asyncio.Event().wait()
        raise RuntimeError("the runner broke while it stopped")


@pytest.mark.parametrize("fault", ["runner", "journal", "record"])
@pytest.mark.parametrize("cause", ["user", "process", "spend"])
async def test_a_fault_during_a_stop_never_relabels_who_stopped_the_run(
    factory: Factory,
    monkeypatch: pytest.MonkeyPatch,
    fault: str,
    cause: Literal["user", "process", "spend"],
) -> None:
    runner = BreaksWhenStopped() if fault == "runner" else FakeRunner()
    run = factory.make("return await agent('wait')", runner=runner)
    if fault == "journal":
        append = JournalFile.append

        def failing(journal: JournalFile, line: JournalLine) -> None:
            if isinstance(line, FinishedLine) and line.status == "stopped":
                raise OSError("the journal could not be finished")
            append(journal, line)

        monkeypatch.setattr(JournalFile, "append", failing)
    elif fault == "record":
        write = factory.store.write

        def refused(files: RunFiles, record: RunRecord) -> None:
            if record.status == "stopped":
                raise RunStoreError("the record could not be written")
            write(files, record)

        monkeypatch.setattr(factory.store, "write", refused)
    run.begin()
    await asyncio.wait_for(runner.entered.get(), GUARD_SECONDS)
    run.stop("stopped on purpose", cause=cause)
    await asyncio.wait_for(
        asyncio.gather(run.ended(), run.cleaned(), return_exceptions=True), GUARD_SECONDS
    )
    assert run.status == "failed"
    assert run.record.stop_cause == cause
    assert factory.store.read(factory.files(run)).stop_cause == cause


async def test_multiple_approval_questions_remain_waiting_until_all_answers_arrive(
    factory: Factory,
) -> None:
    run, runner, key = await with_events(factory)
    runner.emit(run, ApprovalAskedEvent(call_id="one", tool="read", summary="one"))
    runner.emit(run, ApprovalAskedEvent(call_id="two", tool="read", summary="two"))
    runner.emit(run, ApprovalDecidedEvent(call_id="one", outcome="allowed-once"))
    assert run.rows()[0].state == "waiting"
    waiting = asyncio.create_task(run.hold(key, Held("rate", None, "hold", None)))
    await until(lambda: run.status == "held")
    run.proceed()
    await waiting
    assert run.rows()[0].state == "waiting"
    runner.emit(run, ApprovalDecidedEvent(call_id="two", outcome="rejected"))
    assert run.rows()[0].state == "running"
    runner.release_child.set()
    await factory.finish(run)


@pytest.mark.parametrize(
    "arguments",
    ["not json", "[]", '{"timeout":5}', '{"query":"find"}', '{"command":"' + "x" * 200 + '"}'],
)
async def test_tool_progress_is_bounded_and_cleared_by_result(
    factory: Factory, arguments: str
) -> None:
    run, runner, _key = await with_events(factory)
    runner.emit(run, ToolCallEvent(call_id="tool", name="shell", arguments=arguments))
    row = run.rows()[0]
    assert row.tool == "shell"
    assert row.doing is not None
    assert len(row.doing) <= 80
    if arguments == '{"query":"find"}':
        assert row.doing == "shell: find"
    elif arguments in {"[]", "not json", '{"timeout":5}'}:
        assert row.doing == "shell"
    runner.emit(run, ToolResultEvent(message=ToolMessage(call_id="tool", content=())))
    assert run.rows()[0].doing is None
    assert run.rows()[0].tool is None
    runner.release_child.set()
    await factory.finish(run)


async def test_auto_reset_never_grants_an_exhausted_money_allowance(
    factory: Factory, monkeypatch: pytest.MonkeyPatch
) -> None:
    timer = ClockSleep(factory.clock)
    monkeypatch.setattr(run_module, "sleep", timer)
    run, runner, key = await with_events(factory)
    runner.emit(run, header())
    runner.emit(run, reply(10_000_000))
    await until(lambda: run.record.chain_spent == {"USD": 20})
    waiting = asyncio.create_task(run.hold(key, Held("limit", "p", "reset", factory.clock())))
    assert await asyncio.wait_for(timer.entered.get(), GUARD_SECONDS) == 30
    timer.releases.put_nowait(None)
    await until(lambda: factory.clock() >= 31_000)
    await asyncio.sleep(0)
    assert run.status == "held"
    assert run.record.caps == {"USD": 20}
    run.proceed({"USD": 21})
    await waiting
    runner.release_child.set()
    await factory.finish(run)


async def test_automatic_balance_errors_are_logged_and_leave_the_run_held(
    factory: Factory, monkeypatch: pytest.MonkeyPatch
) -> None:
    timer = ClockSleep(factory.clock)
    monkeypatch.setattr(run_module, "sleep", timer)

    async def broken_balance(provider: str) -> bool | None:
        raise OSError("balance unavailable")

    monkeypatch.setattr(factory, "balance", broken_balance)
    run, runner, key = await with_events(factory)
    waiting = asyncio.create_task(run.hold(key, Held("limit", "deepseek", "balance", None)))
    assert await asyncio.wait_for(timer.entered.get(), GUARD_SECONDS) == 600
    timer.releases.put_nowait(None)
    await until(lambda: any("balance unavailable" in line for line in run.log_lines()))
    assert run.status == "held"
    run.proceed()
    await waiting
    runner.release_child.set()
    await factory.finish(run)


async def test_begin_write_failure_still_owns_and_completes_cleanup(
    factory: Factory, monkeypatch: pytest.MonkeyPatch
) -> None:
    run = factory.make("return 1")
    original = factory.store.write

    def write(files: RunFiles, record: RunRecord) -> None:
        if record.status == "running":
            raise RunStoreError("cannot start record")
        original(files, record)

    monkeypatch.setattr(factory.store, "write", write)
    with pytest.raises(RunStoreError, match="cannot start record"):
        run.begin()
    end = await factory.finish(run)
    assert end.status == "failed"
    assert end.detail == "cannot start record"
    assert run.record.stop_cause == "failure"
    assert factory.store.read(factory.files(run)).status == "failed"


async def test_accounting_failure_does_not_release_an_unobserved_background_writer(
    factory: Factory, monkeypatch: pytest.MonkeyPatch
) -> None:
    run, runner, key = await with_events(factory)
    permit = await run.request_permit(key)

    async def fold(
        scope: SpendScope,
        session_id: str,
        seq: int,
        usage: Usage,
        money: tuple[Money, ...],
        unpriced: tuple[str, ...],
        unknown: bool,
    ) -> None:
        raise OSError("accounting unavailable")

    monkeypatch.setattr(factory.spending, "fold", fold)
    runner.emit(run, reply(10))
    with pytest.raises(OSError, match="accounting unavailable"):
        await permit.release()
    with pytest.raises(OSError, match="accounting unavailable"):
        await run.ended()
    with pytest.raises(OSError, match="accounting unavailable"):
        await run.cleaned()
    assert run.status == "failed"
    lock = factory.store.lock(factory.files(run))
    assert lock is not None
    lock.release()


async def test_journal_close_error_resolves_cleanup_future_and_releases_lock(
    factory: Factory, monkeypatch: pytest.MonkeyPatch
) -> None:
    run = factory.make("return 1")
    original = JournalFile.close

    def close(journal: JournalFile) -> None:
        original(journal)
        raise OSError("close failed")

    monkeypatch.setattr(JournalFile, "close", close)
    run.begin()
    assert (await run.ended()).status == "completed"
    with pytest.raises(OSError, match="close failed"):
        await asyncio.wait_for(run.cleaned(), GUARD_SECONDS)
    assert run.status == "failed"
    lock = factory.store.lock(factory.files(run))
    assert lock is not None
    lock.release()


async def test_final_journal_sync_keeps_public_and_durable_status_live_until_cleanup(
    factory: Factory, monkeypatch: pytest.MonkeyPatch
) -> None:
    run = factory.make("return 1")
    entered, release = asyncio.Event(), asyncio.Event()
    original = JournalFile.sync

    async def sync(journal: JournalFile) -> None:
        if read_journal(journal.path, run.id).finished is not None:
            entered.set()
            await release.wait()
        await original(journal)

    monkeypatch.setattr(JournalFile, "sync", sync)
    run.begin()
    cleaning = asyncio.create_task(run.cleaned())
    try:
        await asyncio.wait_for(entered.wait(), GUARD_SECONDS)
        assert run.status == "stopping"
        assert run.record.status == "stopping"
        assert run.record.ended_at is None
        assert factory.store.read(factory.files(run)).status == "stopping"
        assert factory.store.lock(factory.files(run)) is None
        assert not cleaning.done()
        assert all(status in LIVE for _, status in factory.changed)
    finally:
        release.set()
    await asyncio.wait_for(cleaning, GUARD_SECONDS)
    assert (await run.ended()).status == "completed"
    assert run.record.status == "completed"
    assert factory.changed[-1] == (run.id, "completed")
    lock = factory.store.lock(factory.files(run))
    assert lock is not None
    lock.release()


def task_named(name: str) -> asyncio.Task[object]:
    return next(task for task in asyncio.all_tasks() if task.get_name() == name)


async def test_a_usable_agent_type_is_passed_on_to_the_agent(factory: Factory) -> None:
    root = Root(factory.path / "kinds", "home", own=True)
    factory.kinds_found["reviewer"] = SubagentType(
        "reviewer", "Reviews.", None, None, None, None, root.path / "reviewer.md", root
    )
    runner = Answers()
    run = factory.make("return await agent('work', agent_type='reviewer')", runner=runner)
    run.begin()
    assert (await factory.finish(run)).result == "work"
    assert [order.agent_type for order in runner.orders] == ["reviewer"]


@pytest.mark.parametrize(
    "resume_after_release", [False, True], ids=["during claim", "after release"]
)
async def test_output_delivered_while_a_call_waits_out_a_pause_counts_before_it_is_issued(
    factory: Factory, monkeypatch: pytest.MonkeyPatch, resume_after_release: bool
) -> None:
    runner = Answers()
    run = factory.make("return await agent('late')", runner=runner, budget=10)
    original = factory.spending.claim
    claims = 0
    released: list[int] = []

    async def claim(
        scope: SpendScope,
        caps: Mapping[str, float],
        task_caps: Mapping[str, float],
        fallback_tokens: int,
    ) -> SpendPermit:
        nonlocal claims
        claims += 1
        permit = await original(scope, caps, task_caps, fallback_tokens)
        taken = claims
        if claims == 1:
            # The run is paused while the call holds its permit, and the task's
            # other work spends the rest of the budget in the meantime.
            run.pause()
            factory.output = 10
            if not resume_after_release:
                run.proceed()

        async def release() -> None:
            await permit.release()
            released.append(taken)

        return SpendPermit(release)

    monkeypatch.setattr(factory.spending, "claim", claim)
    run.begin()
    if resume_after_release:
        # The first permit has been given back, so admission would retry the claim.
        await until(lambda: released == [1])
        assert claims == 1
        assert run.status == "paused"
        assert runner.orders == []
        run.proceed()
    end = await factory.finish(run)
    assert end.status == "failed"
    assert "output budget is spent" in (end.detail or "")
    # The permit taken while paused was given back, and none was taken once the
    # budget was spent.
    assert claims == 1
    assert released == [1]
    assert runner.orders == []


async def test_a_permit_claimed_as_the_run_is_paused_is_given_back_and_claimed_again(
    factory: Factory, monkeypatch: pytest.MonkeyPatch
) -> None:
    runner = Answers()
    run = factory.make("return await agent('late')", runner=runner)
    original = factory.spending.claim
    claims = 0
    released: list[int] = []

    async def claim(
        scope: SpendScope,
        caps: Mapping[str, float],
        task_caps: Mapping[str, float],
        fallback_tokens: int,
    ) -> SpendPermit:
        nonlocal claims
        claims += 1
        permit = await original(scope, caps, task_caps, fallback_tokens)
        taken = claims
        if claims == 1:
            run.pause()

        async def release() -> None:
            released.append(taken)
            await permit.release()

        return SpendPermit(release)

    monkeypatch.setattr(factory.spending, "claim", claim)
    run.begin()
    await until(lambda: released == [1])
    assert run.status == "paused"
    assert runner.orders == []
    run.proceed()
    end = await factory.finish(run)
    assert end.result == "late"
    assert claims == 2
    assert released[0] == 1
    assert [order.prompt for order in runner.orders] == ["late"]


async def test_a_path_the_parent_may_read_is_passed_on_to_the_agent(factory: Factory) -> None:
    runner = Answers()
    run = factory.make("return await agent('work', read=['notes.txt'])", runner=runner)
    run.begin()
    assert (await factory.finish(run)).result == "work"
    assert factory.reads == ["notes.txt"]
    assert [order.read for order in runner.orders] == [("notes.txt",)]


async def test_an_agent_that_has_finished_cannot_pass_the_gate_again(factory: Factory) -> None:
    runner = FakeRunner()
    run = factory.make("await agent('first')\nreturn await agent('second')", runner=runner)
    run.begin()
    await until(lambda: len(runner.orders) == 1)
    first = runner.orders[0].key
    runner.release(first)
    await until(lambda: len(runner.orders) == 2)
    assert run.status == "running"
    with pytest.raises(asyncio.CancelledError):
        await run.gate(first)
    runner.release(runner.orders[1].key)
    assert (await factory.finish(run)).result == "second"


async def test_a_hold_asked_for_while_the_run_stops_records_no_hold(factory: Factory) -> None:
    run, _runner, key = await with_events(factory)
    run.stop("stopped first")
    with pytest.raises(asyncio.CancelledError):
        await run.hold(key, Held("limit", "p", "late quota", None))
    assert run.record.held is None
    end = await factory.finish(run)
    assert end.status == "stopped"
    assert end.detail == "stopped first"
    assert run.record.held is None


async def test_a_run_cannot_continue_while_its_latest_usage_is_being_recorded(
    factory: Factory, monkeypatch: pytest.MonkeyPatch
) -> None:
    run, runner, _key = await with_events(factory)
    original = factory.spending.fold
    entered, release = asyncio.Event(), asyncio.Event()

    async def fold(
        scope: SpendScope,
        session_id: str,
        seq: int,
        usage: Usage,
        money: tuple[Money, ...],
        unpriced: tuple[str, ...],
        unknown: bool,
    ) -> None:
        entered.set()
        await release.wait()
        return await original(scope, session_id, seq, usage, money, unpriced, unknown)

    monkeypatch.setattr(factory.spending, "fold", fold)
    run.pause()
    runner.emit(run, header())
    runner.emit(run, reply(1_000_000))
    await asyncio.wait_for(entered.wait(), GUARD_SECONDS)
    with pytest.raises(RunError, match="still being recorded"):
        run.proceed()
    assert run.status == "paused"
    release.set()
    await until(lambda: run.record.chain_spent == {"USD": 2})
    run.proceed()
    assert run.status == "running"
    runner.release_child.set()
    assert (await factory.finish(run)).status == "completed"


async def test_a_stop_before_begin_whose_journal_cannot_begin_still_cleans_up(
    factory: Factory, monkeypatch: pytest.MonkeyPatch
) -> None:
    run = factory.make("return 1")
    append = JournalFile.append

    def failing(journal: JournalFile, line: JournalLine) -> None:
        if isinstance(line, BegunLine):
            raise OSError("the journal could not be begun")
        append(journal, line)

    monkeypatch.setattr(JournalFile, "append", failing)
    with pytest.raises(OSError, match="could not be begun"):
        run.stop("before it began")
    end = await factory.finish(run)
    assert end.status == "failed"
    assert end.detail == "the journal could not be begun"
    assert run.record.stop_cause == "user"
    lock = factory.store.lock(factory.files(run))
    assert lock is not None
    lock.release()


class FaultsTogether(FakeRunner):
    """Agents that wait for each other, then fail one after the other."""

    def __init__(self) -> None:
        super().__init__()
        self.both = asyncio.Event()
        self.raised: list[str] = []

    async def run(self, ctx: RunContext, order: AgentOrder) -> AgentResult:
        self.orders.append(order)
        ctx.started(order.key, f"faulty-{order.index}", ctx.parent.cwd, None, "p/m")
        if len(self.orders) == 2:
            self.both.set()
        await self.both.wait()
        self.raised.append(f"{order.prompt} broke")
        raise RuntimeError(self.raised[-1])


async def test_a_second_fault_keeps_the_first_as_the_reason(factory: Factory) -> None:
    runner = FaultsTogether()
    run = factory.make("return await parallel([agent('one'), agent('two')])", runner=runner)
    run.begin()
    end = await factory.finish(run)
    assert len(runner.raised) == 2
    assert end.status == "failed"
    assert end.detail == runner.raised[0]
    assert run.record.stop_cause == "failure"


async def test_a_fault_whose_stop_cannot_be_written_still_ends_the_run(
    factory: Factory, monkeypatch: pytest.MonkeyPatch
) -> None:
    run = factory.make("return await agent('broken')", runner=BrokenRunner())
    write = factory.store.write

    def refused(files: RunFiles, record: RunRecord) -> None:
        if record.status == "stopping":
            raise RunStoreError("the stop could not be written")
        write(files, record)

    monkeypatch.setattr(factory.store, "write", refused)
    run.begin()
    await asyncio.wait_for(
        asyncio.gather(run.ended(), run.cleaned(), return_exceptions=True), GUARD_SECONDS
    )
    assert run.status == "failed"
    assert run.record.stop_cause == "failure"
    assert factory.store.read(factory.files(run)).status == "failed"
    lock = factory.store.lock(factory.files(run))
    assert lock is not None
    lock.release()


async def test_a_run_cancelled_as_the_program_ends_is_stopped_by_the_process(
    factory: Factory,
) -> None:
    run, _runner, _key = await with_events(factory)
    # The event loop cancels every task this way when the program ends.
    task_named(f"workflow:{run.id}").cancel()
    end = await factory.finish(run)
    assert end.status == "stopped"
    assert end.detail == "the program ended"
    assert run.record.stop_cause == "process"


class StopsOnce(AgentPool):
    """A pool that stops once, and cannot stop again after the run has failed."""

    stopped = False

    async def stop(self, *, held: bool = False) -> None:
        await super().stop(held=held)
        if self.stopped:
            raise RuntimeError("the pool could not stop again")
        self.stopped = True


@pytest.mark.parametrize("part", ["pool", "scope"])
async def test_a_cleanup_part_that_fails_after_a_failure_is_reported_by_cleaned(
    factory: Factory, monkeypatch: pytest.MonkeyPatch, part: str
) -> None:
    if part == "pool":
        monkeypatch.setattr(run_module, "AgentPool", StopsOnce)
    run = factory.make("return 1")

    def unwritable(files: RunFiles, value: JsonValue) -> None:
        raise RunStoreError("cannot write result")

    monkeypatch.setattr(factory.store, "result", unwritable)
    dispose = Fiber.dispose

    async def unclosable(fiber: Fiber) -> None:
        await dispose(fiber)
        if part == "scope" and fiber is run.scope.fiber:
            raise OSError("the run's scope could not be closed")

    monkeypatch.setattr(Fiber, "dispose", unclosable)
    run.begin()
    with pytest.raises(RunStoreError, match="cannot write result"):
        await asyncio.wait_for(run.ended(), GUARD_SECONDS)
    reason = "the pool could not stop again" if part == "pool" else "the run's scope"
    with pytest.raises((RuntimeError, OSError), match=reason):
        await asyncio.wait_for(run.cleaned(), GUARD_SECONDS)
    assert run.status == "failed"
    assert reason in (factory.store.read(factory.files(run)).detail or "")
    lock = factory.store.lock(factory.files(run))
    assert lock is not None
    lock.release()


async def test_a_lock_that_cannot_be_given_up_is_reported_by_cleaned(
    factory: Factory, monkeypatch: pytest.MonkeyPatch
) -> None:
    taken: list[FileLock] = []
    take = factory.store.lock

    def taking(files: RunFiles) -> FileLock | None:
        lock = take(files)
        assert lock is not None
        taken.append(lock)
        return lock

    monkeypatch.setattr(factory.store, "lock", taking)
    run = factory.make("return 1")
    (owned,) = taken
    release = FileLock.release

    def stuck(lock: FileLock) -> None:
        release(lock)
        if lock is owned:
            raise OSError("the lock could not be given up")

    monkeypatch.setattr(FileLock, "release", stuck)
    run.begin()
    assert (await asyncio.wait_for(run.ended(), GUARD_SECONDS)).status == "completed"
    with pytest.raises(OSError, match="could not be given up"):
        await asyncio.wait_for(run.cleaned(), GUARD_SECONDS)
    assert factory.store.read(factory.files(run)).status == "completed"
    # The lock was given up all the same, so it can be taken again.
    again = factory.store.lock(factory.files(run))
    assert again is not None
    again.release()


class Untold(list[tuple[str, str]]):
    """A frontend that cannot be told that a run has ended."""

    def append(self, item: tuple[str, str]) -> None:
        if item[1] not in LIVE:
            raise RuntimeError("the frontend could not be told")
        super().append(item)


async def test_a_frontend_that_cannot_be_told_of_the_end_is_reported_by_cleaned(
    factory: Factory,
) -> None:
    factory.changed = Untold()
    run = factory.make("return 1")
    run.begin()
    assert (await asyncio.wait_for(run.ended(), GUARD_SECONDS)).status == "completed"
    with pytest.raises(RuntimeError, match="could not be told"):
        await asyncio.wait_for(run.cleaned(), GUARD_SECONDS)
    assert factory.store.read(factory.files(run)).status == "completed"
    lock = factory.store.lock(factory.files(run))
    assert lock is not None
    lock.release()


async def test_the_run_clock_is_read_again_when_its_wait_runs_out(factory: Factory) -> None:
    runner = EventRunner(factory.ctx)
    limits = RunLimits(3, 100, 4096, 300, 60, 0.05, Limits())
    run = factory.make("return await agent('work')", runner=runner, limits=limits)
    run.begin()
    await asyncio.wait_for(runner.ready.wait(), GUARD_SECONDS)
    # Nothing tells the run that time went by: only its own wait running out finds it.
    factory.clock.advance(100)
    end = await factory.finish(run)
    assert end.status == "failed"
    assert "longer than 0.05 seconds" in (end.detail or "")


async def test_a_reset_that_comes_after_the_run_was_stopped_does_not_continue_it(
    factory: Factory, monkeypatch: pytest.MonkeyPatch
) -> None:
    timer = ClockSleep(factory.clock)
    monkeypatch.setattr(run_module, "sleep", timer)
    run, _runner, key = await with_events(factory)
    held = asyncio.create_task(run.hold(key, Held("limit", "p", "reset", factory.clock() + 60_000)))
    assert await asyncio.wait_for(timer.entered.get(), GUARD_SECONDS) == 90
    timer.releases.put_nowait(None)
    run.stop("stopped while waiting for the reset")
    end = await factory.finish(run)
    assert end.status == "stopped"
    assert end.detail == "stopped while waiting for the reset"
    with pytest.raises(asyncio.CancelledError):
        await held


async def test_a_balance_wait_does_not_begin_for_a_run_already_stopped(
    factory: Factory, monkeypatch: pytest.MonkeyPatch
) -> None:
    timer = ClockSleep(factory.clock)
    monkeypatch.setattr(run_module, "sleep", timer)
    run, _runner, key = await with_events(factory)
    held = asyncio.create_task(run.hold(key, Held("limit", "deepseek", "balance", None)))
    await soon(lambda: run.status == "held")
    run.stop("stopped before the balance was asked for")
    end = await factory.finish(run)
    assert end.status == "stopped"
    assert timer.entered.empty()
    assert factory.balance_calls == []
    with pytest.raises(asyncio.CancelledError):
        await held


async def test_a_balance_found_after_the_run_was_stopped_does_not_continue_it(
    factory: Factory, monkeypatch: pytest.MonkeyPatch
) -> None:
    timer = ClockSleep(factory.clock)
    monkeypatch.setattr(run_module, "sleep", timer)

    async def balance(provider: str) -> bool | None:
        run.stop("stopped while the balance was asked for")
        return True

    monkeypatch.setattr(factory, "balance", balance)
    run, _runner, key = await with_events(factory)
    held = asyncio.create_task(run.hold(key, Held("limit", "deepseek", "balance", None)))
    assert await asyncio.wait_for(timer.entered.get(), GUARD_SECONDS) == 600
    timer.releases.put_nowait(None)
    end = await factory.finish(run)
    assert end.status == "stopped"
    assert end.detail == "stopped while the balance was asked for"
    with pytest.raises(asyncio.CancelledError):
        await held


async def test_continuing_by_hand_ends_the_wait_for_a_reset(
    factory: Factory, monkeypatch: pytest.MonkeyPatch
) -> None:
    timer = ClockSleep(factory.clock)
    monkeypatch.setattr(run_module, "sleep", timer)
    run, runner, key = await with_events(factory)
    held = asyncio.create_task(run.hold(key, Held("limit", "p", "reset", factory.clock() + 60_000)))
    assert await asyncio.wait_for(timer.entered.get(), GUARD_SECONDS) == 90
    waiting = task_named(f"continue:{run.id}")
    before = factory.clock()
    run.proceed()
    await asyncio.wait_for(waiting, GUARD_SECONDS)
    # The wait ended quietly and never ran its course.
    assert not waiting.cancelled()
    assert factory.clock() == before
    await asyncio.wait_for(held, GUARD_SECONDS)
    assert run.status == "running"
    runner.release_child.set()
    assert (await factory.finish(run)).status == "completed"


async def test_a_permit_whose_allowance_cannot_be_read_is_given_back(
    factory: Factory, monkeypatch: pytest.MonkeyPatch
) -> None:
    run, runner, key = await with_events(factory)
    claim, snapshot = factory.spending.claim, factory.spending.allowance
    given_back: list[str] = []
    claimed = False
    broken = True

    async def claiming(
        scope: SpendScope,
        caps: Mapping[str, float],
        task_caps: Mapping[str, float],
        fallback_tokens: int,
    ) -> SpendPermit:
        nonlocal claimed
        permit = await claim(scope, caps, task_caps, fallback_tokens)
        claimed = True

        async def release() -> None:
            given_back.append("permit")
            await permit.release()

        return SpendPermit(release)

    async def unreadable(
        scope: SpendScope, caps: Mapping[str, float], task_caps: Mapping[str, float]
    ) -> tuple[SpendSnapshot, SpendSnapshot, tuple[int, int]]:
        # The allowance can be read until a permit has been claimed.
        if broken and claimed:
            raise OSError("the allowance could not be read")
        return await snapshot(scope, caps, task_caps)

    monkeypatch.setattr(factory.spending, "claim", claiming)
    monkeypatch.setattr(factory.spending, "allowance", unreadable)
    with pytest.raises(OSError, match="could not be read"):
        await run.request_permit(key)
    assert given_back == ["permit"]
    broken = False
    permit = await asyncio.wait_for(run.request_permit(key), GUARD_SECONDS)
    await permit.release()
    assert given_back == ["permit", "permit"]
    runner.release_child.set()
    assert (await factory.finish(run)).status == "completed"


async def test_an_aside_after_a_settled_pair_is_priced_as_any_other(factory: Factory) -> None:
    run, runner, key = await with_events(factory)
    runner.emit(run, header())
    runner.emit(
        run,
        SpentElsewhereEvent(
            purpose="summary", amounts=(Money(currency="USD", amount=3),), unpriced=()
        ),
    )
    runner.emit(run, AsideEvent(purpose="summary", usage=Usage(output_tokens=99)))
    await until(lambda: not run.record.fallback.unknown)
    # The summary's own cost was paid elsewhere once; this second one is priced.
    runner.emit(run, AsideEvent(purpose="summary", usage=Usage(output_tokens=1_000_000)))
    await settle_usage(run, key)
    assert run.record.money == {"USD": 5}
    runner.release_child.set()
    await factory.finish(run)


async def test_events_of_a_skipped_agent_leave_its_row_as_it_ended(factory: Factory) -> None:
    run, runner, key = await with_events(factory)
    run.skip(key)
    await until(lambda: run.rows()[0].state == "skipped")
    before = run.rows()[0]
    runner.emit(run, StepStartEvent(turn=1, step=1))
    runner.emit(run, ToolCallEvent(call_id="late", name="read", arguments="{}"))
    assert run.rows()[0] == before
    await factory.finish(run)


class Interrupted(BaseException):
    """An interruption that is no error, as KeyboardInterrupt is."""


class InterruptedOnStop(AgentPool):
    """A pool whose agents stop, after which the cleanup is interrupted."""

    async def stop(self, *, held: bool = False) -> None:
        await super().stop(held=held)
        raise Interrupted("the cleanup was interrupted")


async def test_a_cleanup_interrupted_before_the_run_ended_keeps_the_record_last_written(
    factory: Factory, monkeypatch: pytest.MonkeyPatch
) -> None:
    monkeypatch.setattr(run_module, "AgentPool", InterruptedOnStop)
    run, _runner, _key = await with_events(factory)
    run.stop("by hand")
    # The run keeps its cleanup task: it may have ended, and left the loop's tasks, before a look.
    await until(lambda: run._cleaner is not None)  # pyright: ignore[reportPrivateUsage]
    cleaner = run._cleaner  # pyright: ignore[reportPrivateUsage]
    assert cleaner is not None
    assert cleaner.get_name() == f"finish:{run.id}"
    with pytest.raises(Interrupted):
        await asyncio.wait_for(cleaner, GUARD_SECONDS)
    await asyncio.wait_for(run.cleaned(), GUARD_SECONDS)
    # No terminal record was formed, so none is invented: a restart reconciles this one.
    stored = factory.store.read(factory.files(run))
    assert (stored.status, stored.detail, stored.stop_cause) == ("stopping", "by hand", "user")
    assert stored.ended_at is None
    lock = factory.store.lock(factory.files(run))
    assert lock is not None
    lock.release()
    # The script never reached its end, so nothing waits on ended() past this test.
    factory.runs.remove(run)
