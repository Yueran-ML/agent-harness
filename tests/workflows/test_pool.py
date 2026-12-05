"""Live workflow agents take FIFO places and retain them through cancellation cleanup."""

from __future__ import annotations

import asyncio
from collections.abc import Callable
from contextlib import suppress
from dataclasses import replace
from pathlib import Path

import pytest

from columbina.kernel import Context
from columbina.llm import Usage
from columbina.workflows.pool import AgentPool
from columbina.workflows.script import NOWHERE, ScriptLimit
from columbina.workflows.script.values import Limits
from columbina.workflows.types import (
    AgentOrder,
    AgentResult,
    RunContext,
    RunError,
    RunLimits,
    WorktreeNote,
)
from support.workflows import FakeContext, FakeRunner, result
from workflows.test_scheduler import parent

# Test-harness guard only, not a measured performance expectation or a product limit.
GUARD_SECONDS = 5


def order(index: int) -> AgentOrder:
    return AgentOrder(
        "run",
        f"key-{index}",
        index,
        f"prompt-{index}",
        f"agent-{index}",
        None,
        None,
        None,
        None,
        None,
        None,
        (),
        None,
        True,
        None,
    )


class ObservedContext(FakeContext):
    def __init__(self, scope: Context, path: Path, concurrent: int) -> None:
        super().__init__(
            scope, parent(path), RunLimits(concurrent, 1000, 4096, 300, 3600, 43200, Limits()), path
        )
        self.gates: asyncio.Queue[str] = asyncio.Queue()
        self.gate_count = 0
        self.block_at: int | None = None

    async def gate(self, key: str) -> None:
        self.gate_count += 1
        if self.gate_count == self.block_at:
            self.block(key)
        self.gates.put_nowait(key)
        await super().gate(key)


class Harness:
    def __init__(
        self,
        scope: Context,
        path: Path,
        *,
        concurrent: int = 1,
        places: asyncio.Semaphore | None = None,
        runner: FakeRunner | None = None,
        stop_seconds: float = 15,
    ) -> None:
        self.context = ObservedContext(scope, path, concurrent)
        self.runner = runner or FakeRunner()
        self.places = places if places is not None else asyncio.Semaphore(32)
        self.answers: dict[str, AgentResult] = {}
        self.failures: list[BaseException] = []
        self.late_answers: list[tuple[str, AgentResult]] = []
        self.changes = 0
        self.updated = asyncio.Event()
        self.pool = AgentPool(
            self.context,
            self.runner,
            self.places,
            self.arrived,
            changed=self.changed,
            fatal=self.failed,
            late=lambda key, answer: self.late_answers.append((key, answer)),
            stop_seconds=stop_seconds,
        )

    def arrived(self, key: str, answer: AgentResult) -> None:
        assert key not in self.answers, "one live call must never arrive twice"
        self.answers[key] = answer

    def changed(self) -> None:
        self.changes += 1
        self.updated.set()

    def failed(self, error: BaseException) -> None:
        self.failures.append(error)
        self.updated.set()

    async def until(self, check: Callable[[], bool]) -> None:
        async with asyncio.timeout(GUARD_SECONDS):
            while not check():
                self.updated.clear()
                await self.updated.wait()

    async def entered(self) -> AgentOrder:
        return await asyncio.wait_for(self.runner.entered.get(), GUARD_SECONDS)


@pytest.mark.parametrize("concurrent", [0, -1])
def test_a_pool_requires_at_least_one_run_place(
    ctx: Context, tmp_path: Path, concurrent: int
) -> None:
    with pytest.raises(ValueError, match="at least one"):
        Harness(ctx, tmp_path, concurrent=concurrent)


@pytest.mark.parametrize("seconds", [-1, float("nan"), float("inf")])
def test_a_pool_requires_a_finite_nonnegative_stop_timeout(
    ctx: Context, tmp_path: Path, seconds: float
) -> None:
    with pytest.raises(ValueError, match="finite and nonnegative"):
        Harness(ctx, tmp_path, stop_seconds=seconds)


async def test_live_calls_begin_in_issue_order_and_release_both_places(
    ctx: Context, tmp_path: Path
) -> None:
    places = asyncio.Semaphore(1)
    h = Harness(ctx, tmp_path, concurrent=2, places=places)
    for index in (2, 0, 1):
        h.pool.submit(order(index))
    assert h.pool.queued == (order(0), order(1), order(2))
    assert h.pool.state("absent") is None
    for index in range(3):
        current = await h.entered()
        assert current == order(index)
        assert h.pool.state(current.key) == "running"
        assert h.pool.running == (current,)
        h.runner.release(current.key)
        await h.until(lambda current=current: current.key in h.answers)
        assert h.answers[current.key].value == current.prompt
    await h.until(lambda: not h.pool.running)
    assert h.pool.queued == ()
    assert h.pool.state("key-0") == "done"
    assert h.changes > 3
    assert h.failures == []
    await h.pool.stop()
    await asyncio.wait_for(places.acquire(), GUARD_SECONDS)
    assert places.locked()
    places.release()


async def test_sixteen_places_per_run_and_thirty_two_per_process_are_shared(
    ctx: Context, tmp_path: Path
) -> None:
    places = asyncio.Semaphore(32)
    first = Harness(ctx, tmp_path, concurrent=16, places=places)
    second = Harness(ctx, tmp_path, concurrent=16, places=places)
    third = Harness(ctx, tmp_path, concurrent=16, places=places)
    for h in (first, second):
        for index in range(17):
            h.pool.submit(order(index))
        for _ in range(16):
            await h.entered()
        assert len(h.pool.running) == 16
        assert h.pool.queued == (order(16),)
    third.pool.submit(order(0))
    await third.context.gates.get()
    assert third.pool.running == ()
    assert places.locked()
    first.runner.release("key-0")
    assert await third.entered() == order(0)
    assert len(first.pool.running) <= 16
    await asyncio.gather(first.pool.stop(), second.pool.stop(), third.pool.stop())
    for _ in range(32):
        await asyncio.wait_for(places.acquire(), GUARD_SECONDS)
    assert places.locked()
    for _ in range(32):
        places.release()


@pytest.mark.parametrize("at", [1, 2, 3])
async def test_every_admission_gate_can_pause_a_call_without_starting_the_runner(
    ctx: Context, tmp_path: Path, at: int
) -> None:
    h = Harness(ctx, tmp_path)
    h.context.block_at = at
    h.pool.submit(order(0))
    for _ in range(at):
        assert await asyncio.wait_for(h.context.gates.get(), GUARD_SECONDS) == "key-0"
    assert h.runner.orders == []
    assert h.pool.running == ()
    h.context.unblock("key-0")
    assert await h.entered() == order(0)
    h.runner.release("key-0")
    await h.until(lambda: "key-0" in h.answers)
    await h.pool.stop()


async def test_a_pause_while_waiting_for_a_process_place_is_rechecked(
    ctx: Context, tmp_path: Path
) -> None:
    places = asyncio.Semaphore(0)
    h = Harness(ctx, tmp_path, places=places)
    h.pool.submit(order(0))
    assert await h.context.gates.get() == "key-0"
    h.context.block("key-0")
    places.release()
    assert await h.context.gates.get() == "key-0"
    assert h.runner.orders == []
    h.pool.skip("key-0")
    await asyncio.wait_for(places.acquire(), GUARD_SECONDS)
    places.release()
    assert h.answers["key-0"].outcome == "skipped"
    h.pool.submit(order(1))
    assert await h.entered() == order(1)
    await h.pool.stop()


async def test_skipping_a_queued_call_does_not_bypass_or_cancel_its_neighbor(
    ctx: Context, tmp_path: Path
) -> None:
    h = Harness(ctx, tmp_path)
    h.pool.submit(order(0))
    await h.entered()
    h.pool.submit(order(1))
    h.pool.submit(order(2))
    h.pool.skip("key-1")
    assert h.answers["key-1"].outcome == "skipped"
    assert h.answers["key-1"].value is None
    assert h.pool.queued == (order(2),)
    h.runner.release("key-0")
    assert await h.entered() == order(2)
    assert [one.index for one in h.runner.orders] == [0, 2]
    await h.pool.stop()


async def test_skipping_an_admission_waiter_releases_it_and_dispatches_the_next_call(
    ctx: Context, tmp_path: Path
) -> None:
    h = Harness(ctx, tmp_path)
    h.context.block("key-0")
    h.pool.submit(order(0))
    h.pool.submit(order(1))
    await h.context.gates.get()
    h.pool.skip("key-0")
    assert await h.entered() == order(1)
    assert h.pool.state("key-0") == "skipped"
    assert len(h.answers) == 1
    await h.pool.stop()


async def test_skipping_a_running_call_keeps_the_runners_known_usage_and_identity(
    ctx: Context, tmp_path: Path
) -> None:
    h = Harness(ctx, tmp_path)
    h.context.spending["key-0"] = Usage(output_tokens=13), (), ()
    h.pool.submit(order(0))
    await h.entered()
    h.pool.skip("key-0")
    with pytest.raises(RunError, match="not queued or running"):
        h.pool.skip("key-0")
    await h.until(lambda: "key-0" in h.answers)
    answer = h.answers["key-0"]
    assert answer.outcome == "skipped"
    assert answer.usage.output_tokens == 13
    assert answer.session_id == "child-0"
    assert answer.value is None
    await h.pool.stop()


@pytest.mark.parametrize("held", [False, True])
async def test_stop_drops_queued_calls_and_changes_only_running_outcomes(
    ctx: Context, tmp_path: Path, held: bool
) -> None:
    h = Harness(ctx, tmp_path)
    h.pool.submit(order(0))
    await h.entered()
    h.pool.submit(order(1))
    await h.pool.stop(held=held)
    await h.pool.stop(held=not held)
    assert set(h.answers) == {"key-0"}
    assert h.answers["key-0"].outcome == ("held" if held else "stopped")
    assert h.answers["key-0"].session_id == "child-0"
    assert h.pool.state("key-1") == ("held" if held else "stopped")
    assert h.pool.queued == ()
    assert h.pool.running == ()
    with pytest.raises(RunError, match="stopping"):
        h.pool.submit(order(2))
    with pytest.raises(RunError, match="not queued or running"):
        h.pool.skip("key-1")


async def test_an_idle_pool_can_be_stopped_without_starting_a_dispatcher(
    ctx: Context, tmp_path: Path
) -> None:
    h = Harness(ctx, tmp_path)
    await h.pool.stop()
    assert h.answers == {}
    assert h.pool.running == ()


async def test_stop_before_the_dispatcher_gets_a_turn_drops_every_queued_call(
    ctx: Context, tmp_path: Path
) -> None:
    h = Harness(ctx, tmp_path)
    h.pool.submit(order(0))
    await h.pool.stop()
    assert h.runner.orders == []
    assert h.answers == {}
    assert h.pool.state("key-0") == "stopped"
    assert h.pool.queued == ()


async def test_skip_between_task_creation_and_its_first_turn_still_arrives_once(
    ctx: Context, tmp_path: Path
) -> None:
    context = ObservedContext(ctx, tmp_path, 1)
    runner = FakeRunner()
    places = asyncio.Semaphore(1)
    answers: list[tuple[str, AgentResult]] = []
    ended = asyncio.Event()
    failures: list[BaseException] = []
    skipped = False

    def changed() -> None:
        nonlocal skipped
        if pool.state("key-0") == "starting" and not skipped:
            skipped = True
            pool.skip("key-0")
        if answers:
            ended.set()

    pool = AgentPool(
        context,
        runner,
        places,
        lambda key, answer: answers.append((key, answer)),
        changed=changed,
        fatal=failures.append,
    )
    pool.submit(order(0))
    await asyncio.wait_for(ended.wait(), GUARD_SECONDS)
    await pool.stop()
    assert runner.orders == []
    assert len(answers) == 1
    assert answers[0][0] == "key-0"
    assert answers[0][1].outcome == "skipped"
    assert not places.locked()
    assert failures == []


@pytest.mark.parametrize("block_at", [1, 3])
async def test_stop_drops_admission_and_pre_runner_waits_without_an_ended_record(
    ctx: Context, tmp_path: Path, block_at: int
) -> None:
    h = Harness(ctx, tmp_path, places=asyncio.Semaphore(1))
    h.context.block_at = block_at
    h.pool.submit(order(0))
    for _ in range(block_at):
        await h.context.gates.get()
    await h.pool.stop()
    assert h.runner.orders == []
    assert h.answers == {}
    assert not h.places.locked()


async def test_duplicate_keys_and_indices_and_unknown_skips_are_refused(
    ctx: Context, tmp_path: Path
) -> None:
    h = Harness(ctx, tmp_path)
    h.pool.submit(order(0))
    with pytest.raises(RunError, match="queued already"):
        h.pool.submit(order(0))
    with pytest.raises(RunError, match="queued already"):
        h.pool.submit(replace(order(0), key="other"))
    with pytest.raises(RunError, match="not queued or running"):
        h.pool.skip("unknown")
    h.pool.skip("key-0")
    with pytest.raises(RunError, match="not queued or running"):
        h.pool.skip("key-0")
    await h.pool.stop()


class CancelledRunner(FakeRunner):
    async def run(self, ctx: RunContext, order: AgentOrder) -> AgentResult:
        self.entered.put_nowait(order)
        raise asyncio.CancelledError


async def test_a_runner_that_propagates_cancellation_returns_known_spending(
    ctx: Context, tmp_path: Path
) -> None:
    h = Harness(ctx, tmp_path, runner=CancelledRunner(), places=asyncio.Semaphore(1))
    h.context.spending["key-0"] = Usage(output_tokens=3), (), ("unpriced",)
    h.pool.submit(order(0))
    await h.until(lambda: "key-0" in h.answers)
    assert h.answers["key-0"].outcome == "stopped"
    assert h.answers["key-0"].usage.output_tokens == 3
    assert h.answers["key-0"].unpriced == ("unpriced",)
    await h.until(lambda: not h.places.locked())
    await h.pool.stop()


class FailingRunner(FakeRunner):
    def __init__(self, error: BaseException) -> None:
        super().__init__()
        self.error = error

    async def run(self, ctx: RunContext, order: AgentOrder) -> AgentResult:
        raise self.error


class Interrupted(BaseException):
    """Neither an error nor a script limit, as an interruption of the process is."""


@pytest.mark.parametrize("kind", ["error", "limit", "interruption"])
async def test_runner_internal_faults_are_reported_to_the_run_and_release_places(
    ctx: Context, tmp_path: Path, kind: str
) -> None:
    error: BaseException = {
        "error": RuntimeError("runner failed"),
        "limit": ScriptLimit("steps", "test limit", NOWHERE),
        "interruption": Interrupted("runner interrupted"),
    }[kind]
    h = Harness(ctx, tmp_path, runner=FailingRunner(error), places=asyncio.Semaphore(1))
    h.pool.submit(order(0))
    await h.until(lambda: bool(h.failures))
    assert h.failures == [error]
    await h.until(lambda: not h.places.locked())
    await h.pool.stop()
    assert h.answers == {}


async def test_an_admission_fault_reaches_the_run_without_leaking_its_place(
    ctx: Context, tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    h = Harness(ctx, tmp_path, places=asyncio.Semaphore(1))
    error = RuntimeError("gate failed")

    async def gate(key: str) -> None:
        raise error

    monkeypatch.setattr(h.context, "gate", gate)
    h.pool.submit(order(0))
    await h.until(lambda: bool(h.failures))
    assert h.failures == [error]
    assert not h.places.locked()
    await h.pool.stop()


class SlowStopRunner(FakeRunner):
    def __init__(self) -> None:
        super().__init__()
        self.leave = asyncio.Event()
        self.cancellations = 0
        self.cancelled = asyncio.Event()
        self.answer = result("late result", output=7)

    async def run(self, ctx: RunContext, order: AgentOrder) -> AgentResult:
        self.entered.put_nowait(order)
        while not self.leave.is_set():
            try:
                await self.leave.wait()
            except asyncio.CancelledError:
                self.cancellations += 1
                self.cancelled.set()
        return self.answer


async def test_timed_out_cleanup_keeps_its_place_until_the_actual_runner_exits(
    ctx: Context, tmp_path: Path
) -> None:
    runner = SlowStopRunner()
    note = WorktreeNote("late", "work-branch", str(tmp_path / "kept"), "base", "head", True)
    runner.answer = replace(
        runner.answer,
        session_id="late-child",
        cwd=note.path,
        worktree=note,
        reason="kept changes after cleanup",
        changed=("edited.py",),
    )
    h = Harness(ctx, tmp_path, runner=runner, places=asyncio.Semaphore(1), stop_seconds=0)
    h.pool.submit(order(0))
    await h.entered()
    await h.pool.stop(held=True)
    assert h.answers["key-0"].outcome == "held"
    assert h.answers["key-0"].reason == "agent cleanup timed out"
    assert h.places.locked()
    assert h.context.logs == ["some agents did not finish stopping within 0 seconds"]
    runner.leave.set()
    await h.until(lambda: not h.places.locked())
    assert len(h.answers) == 1
    assert h.answers["key-0"].value is None
    assert runner.cancellations >= 1
    assert len(h.late_answers) == 1
    assert h.late_answers[0][0] == "key-0"
    assert h.late_answers[0][1].usage.output_tokens == 7
    assert h.late_answers[0][1].session_id == "late-child"
    assert h.late_answers[0][1].cwd == note.path
    assert h.late_answers[0][1].worktree == note
    assert h.late_answers[0][1].changed == ("edited.py",)
    assert h.late_answers[0][1].reason == "kept changes after cleanup"


async def test_cancelling_the_stop_waiter_does_not_cancel_the_cleanup_task(
    ctx: Context, tmp_path: Path
) -> None:
    runner = SlowStopRunner()
    h = Harness(ctx, tmp_path, runner=runner, places=asyncio.Semaphore(1))
    h.pool.submit(order(0))
    await h.entered()
    stopping = asyncio.create_task(h.pool.stop())
    await asyncio.wait_for(runner.cancelled.wait(), GUARD_SECONDS)
    stopping.cancel()
    with pytest.raises(asyncio.CancelledError):
        await stopping
    runner.leave.set()
    await h.pool.stop()
    assert not h.places.locked()
    assert h.answers["key-0"].outcome == "stopped"


async def test_late_result_without_a_callback_releases_capacity_without_redelivery(
    ctx: Context, tmp_path: Path
) -> None:
    context = ObservedContext(ctx, tmp_path, 1)
    runner = SlowStopRunner()
    places = asyncio.Semaphore(1)
    answers: list[AgentResult] = []
    failures: list[BaseException] = []
    pool = AgentPool(
        context,
        runner,
        places,
        lambda _key, answer: answers.append(answer),
        changed=lambda: None,
        fatal=failures.append,
        stop_seconds=0,
    )
    pool.submit(order(0))
    await asyncio.wait_for(runner.entered.get(), GUARD_SECONDS)
    await pool.stop()
    assert len(answers) == 1
    assert places.locked()
    runner.leave.set()
    await asyncio.wait_for(places.acquire(), GUARD_SECONDS)
    places.release()
    assert len(answers) == 1
    assert failures == []


class CancelledAfterCleanupRunner(SlowStopRunner):
    """A runner whose late end, after the stop timed out, is a cancellation."""

    async def run(self, ctx: RunContext, order: AgentOrder) -> AgentResult:
        await super().run(ctx, order)
        raise asyncio.CancelledError


async def test_a_cancellation_after_timed_out_cleanup_does_not_arrive_a_second_time(
    ctx: Context, tmp_path: Path
) -> None:
    runner = CancelledAfterCleanupRunner()
    h = Harness(ctx, tmp_path, runner=runner, places=asyncio.Semaphore(1), stop_seconds=0)
    h.pool.submit(order(0))
    await h.entered()
    await h.pool.stop()
    assert h.answers["key-0"].reason == "agent cleanup timed out"
    runner.leave.set()
    await h.until(lambda: not h.places.locked())
    # Harness.arrived refuses a second arrival of the same call.
    assert list(h.answers) == ["key-0"]
    assert h.answers["key-0"].outcome == "stopped"
    assert h.late_answers == []
    assert h.failures == []


async def test_a_call_skipped_once_admitted_but_before_its_dispatch_never_starts(
    ctx: Context, tmp_path: Path
) -> None:
    h = Harness(ctx, tmp_path, places=asyncio.Semaphore(1))
    h.pool.submit(order(0))
    # Both admission gates are passed: the call holds its places, and the dispatcher
    # has not yet taken its turn to start the agent.
    assert await h.context.gates.get() == "key-0"
    assert await h.context.gates.get() == "key-0"
    assert h.places.locked()
    h.pool.skip("key-0")
    await asyncio.wait_for(h.places.acquire(), GUARD_SECONDS)
    h.places.release()
    assert h.answers["key-0"].outcome == "skipped"
    h.pool.submit(order(1))
    assert await h.entered() == order(1)
    assert [one.index for one in h.runner.orders] == [1]
    await h.pool.stop()


def task_named(name: str) -> asyncio.Task[object]:
    return next(task for task in asyncio.all_tasks() if task.get_name() == name)


async def test_cancelling_the_dispatcher_from_outside_propagates_and_leaks_no_place(
    ctx: Context, tmp_path: Path
) -> None:
    h = Harness(ctx, tmp_path, places=asyncio.Semaphore(1))
    h.context.block_at = 2
    h.pool.submit(order(0))
    for _ in range(2):
        await h.context.gates.get()
    # The event loop cancels every task this way when the process ends.
    dispatcher = task_named("workflow-pool")
    dispatcher.cancel()
    with pytest.raises(asyncio.CancelledError):
        await dispatcher
    assert dispatcher.cancelled()
    assert not h.places.locked()
    assert h.failures == []
    assert h.answers == {}
    assert h.runner.orders == []
    await h.pool.stop()


async def test_an_agent_cancelled_from_outside_before_its_first_turn_leaves_no_record(
    ctx: Context, tmp_path: Path
) -> None:
    context = ObservedContext(ctx, tmp_path, 1)
    runner = FakeRunner()
    places = asyncio.Semaphore(1)
    answers: list[tuple[str, AgentResult]] = []
    failures: list[BaseException] = []
    exited = asyncio.Event()
    cancelled: list[asyncio.Task[object]] = []

    def changed() -> None:
        if pool.state("key-0") == "starting" and not cancelled:
            # As the event loop does when the process ends.
            agent = task_named("agent:key-0")
            agent.cancel()
            cancelled.append(agent)
        elif cancelled and cancelled[0].done():
            exited.set()

    pool = AgentPool(
        context,
        runner,
        places,
        lambda key, answer: answers.append((key, answer)),
        changed=changed,
        fatal=failures.append,
    )
    pool.submit(order(0))
    await asyncio.wait_for(exited.wait(), GUARD_SECONDS)
    assert cancelled[0].cancelled()
    assert runner.orders == []
    assert answers == []
    assert failures == []
    assert not places.locked()
    await pool.stop()


async def test_an_agent_still_at_its_gate_when_cleanup_times_out_has_no_ended_record(
    ctx: Context, tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    h = Harness(ctx, tmp_path, places=asyncio.Semaphore(1), stop_seconds=0)
    entered, release = asyncio.Event(), asyncio.Event()
    gates = 0

    async def slow_gate(key: str) -> None:
        nonlocal gates
        gates += 1
        if gates < 3:
            return
        # The gate in the new agent task is slow to notice that the run stops.
        entered.set()
        while not release.is_set():
            with suppress(asyncio.CancelledError):
                await release.wait()
        raise asyncio.CancelledError

    monkeypatch.setattr(h.context, "gate", slow_gate)
    h.pool.submit(order(0))
    await asyncio.wait_for(entered.wait(), GUARD_SECONDS)
    await h.pool.stop()
    assert h.context.logs == ["some agents did not finish stopping within 0 seconds"]
    # The runner never began, so resume runs the call again.
    assert h.answers == {}
    assert h.pool.state("key-0") == "stopped"
    assert h.places.locked()
    release.set()
    await h.until(lambda: not h.places.locked())
    assert h.answers == {}
    assert h.runner.orders == []
    assert h.failures == []
