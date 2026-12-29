"""Replay and late cancellation preserve call identities, ownership and cumulative spending."""

from __future__ import annotations

import asyncio
import json
from collections.abc import AsyncIterator, Callable
from dataclasses import replace
from pathlib import Path

import pytest

from clavilux.kernel import Context
from clavilux.llm import Usage
from clavilux.prices import Money
from clavilux.session import Committed
from clavilux.workflows.journal import (
    FinishedLine,
    JournalFile,
    JournalLine,
    Replay,
    read_journal,
)
from clavilux.workflows.pool import AgentPool, QuietHours
from clavilux.workflows.records import RunFiles, RunRecord, RunStoreError
from clavilux.workflows.script.values import Limits
from clavilux.workflows.spending import SpendScope
from clavilux.workflows.types import (
    AgentOrder,
    AgentResult,
    AgentRunner,
    RunContext,
    RunHandle,
    RunLimits,
    RunSource,
    WorktreeNote,
)
from support.workflows import FakeRunner, result, script
from workflows.test_ledger import header, reply
from workflows.test_primitives import Answers
from workflows.test_run import (
    GUARD_SECONDS,
    EventRunner,
    Factory,
    run_module,
    settle_usage,
    until,
)


@pytest.fixture
async def factory(ctx: Context, tmp_path: Path) -> AsyncIterator[Factory]:
    made = Factory(ctx, tmp_path)
    yield made
    await made.dispose()


async def replay_of(factory: Factory, body: str, *, runner: AgentRunner | None = None) -> Replay:
    run = factory.make(body, runner=runner)
    run.begin()
    await factory.finish(run)
    return read_journal(factory.files(run).journal, run.id)


async def test_recorded_budget_pair_is_identical_when_cached_results_are_replayed(
    factory: Factory,
) -> None:
    body = """
before = budget.spent()
a = await agent('a')
middle = budget.spent()
b = await agent('b')
return [a, b, before, middle, budget.spent(), budget.remaining()]
"""
    first_runner = Answers({"a": result("A", output=3), "b": result("B", output=5)})
    first = factory.make(body, runner=first_runner, spent0=7, budget=100)
    first.begin()
    original = await factory.finish(first)
    replay = read_journal(factory.files(first).journal, first.id)
    unused = Answers()
    factory.output = 100  # Live task check refuses new work; cached values still deliver.
    resumed = factory.make(body, replay=replay, runner=unused, spent0=7, budget=100)
    resumed.begin()
    end = await factory.finish(resumed)
    assert end.result == original.result == ["A", "B", 7, 10, 15, 85]
    assert end.status == "completed"
    assert unused.orders == []
    assert resumed.record.counts.cached == 2
    assert resumed.delivered_output == 8
    assert resumed.record.usage.runtime() == Usage()
    assert resumed.record.money == {}
    resumed_journal = read_journal(factory.files(resumed).journal, resumed.id)
    assert resumed_journal.order == replay.order
    for entry in resumed_journal.calls.values():
        assert entry.ended is not None
        assert entry.ended.taken_from == first.id


async def test_refused_changed_call_does_not_end_the_reusable_prefix(factory: Factory) -> None:
    replay = await replay_of(factory, "return await agent('same')")
    factory.output = 20
    runner = Answers()
    run = factory.make(
        "try:\n    await agent('changed')\nexcept BudgetExceeded:\n    log('refused')\n"
        "return await agent('same')",
        replay=replay,
        runner=runner,
        budget=20,
    )
    run.begin()
    end = await factory.finish(run)
    assert end.result == "same"
    assert runner.orders == []
    assert run.record.counts.cached == 1
    notice, caught, refusal = run.log_lines()
    assert notice.startswith("Resume keeps stricter tool and permission limits.")
    assert "Caught line 3" in caught
    assert "BudgetExceeded" in caught
    assert refusal == "refused"
    assert tuple(read_journal(factory.files(run).journal, run.id).calls) == tuple(replay.calls)


async def test_refused_occurrence_is_not_counted_before_a_later_admission(factory: Factory) -> None:
    calls = 0

    def output(_run: RunHandle) -> int:
        nonlocal calls
        calls += 1
        return 20 if calls == 1 else 0

    factory.output_at = output
    runner = Answers()
    run = factory.make(
        "try:\n    await agent('same')\nexcept BudgetExceeded:\n    pass\n"
        "return await agent('same')",
        runner=runner,
        budget=20,
    )
    run.begin()
    assert (await factory.finish(run)).result == "same"
    assert len(runner.orders) == 1
    assert runner.orders[0].key.endswith("#0")
    assert runner.orders[0].index == 0


async def test_actual_changed_call_ends_prefix_even_if_later_content_matches(
    factory: Factory,
) -> None:
    replay = await replay_of(factory, "await agent('a')\nreturn await agent('b')")
    runner = Answers()
    run = factory.make(
        "await agent('changed')\nreturn await agent('b')", replay=replay, runner=runner
    )
    run.begin()
    assert (await factory.finish(run)).result == "b"
    assert [order.prompt for order in runner.orders] == ["changed", "b"]
    assert run.record.counts.cached == 0


async def test_labels_and_phases_can_change_without_invalidating_cached_work(
    factory: Factory,
) -> None:
    replay = await replay_of(factory, "return await agent('same', label='old', phase='A')")
    runner = Answers()
    run = factory.make(
        "return await agent('same', label='new', phase='B')", replay=replay, runner=runner
    )
    run.begin()
    assert (await factory.finish(run)).result == "same"
    assert runner.orders == []
    row = run.rows()[0]
    assert row.label == "new"
    assert row.phase == "B"
    assert row.state == "cached"


async def test_stopped_session_is_resumed_and_queued_call_has_no_invented_identity(
    factory: Factory,
) -> None:
    runner = FakeRunner()
    limits = RunLimits(1, 10, 30, 20, 60, 120, Limits())
    body = "return await parallel([agent('running'), agent('queued')])"
    first = factory.make(body, runner=runner, limits=limits)
    first.begin()
    await until(lambda: len(first.rows()) == 2 and first.rows()[0].session_id is not None)
    first.stop("user stop")
    await factory.finish(first)
    previous = read_journal(factory.files(first).journal, first.id)
    prior = list(previous.calls.values())
    assert prior[0].started is not None
    assert prior[0].ended is not None
    assert prior[0].ended.outcome == "stopped"
    assert prior[1].started is None
    assert prior[1].ended is None
    second_runner = Answers()
    second = factory.make(body, replay=previous, runner=second_runner, limits=limits)
    second.begin()
    assert (await factory.finish(second)).result == ["running", "queued"]
    first_order, second_order = second_runner.orders
    assert first_order.resumption is not None
    assert first_order.resumption.session_id == prior[0].started.session_id
    assert second_order.resumption is None
    assert [row.key for row in second.rows()] == [row.key for row in first.rows()]


async def test_cached_prefix_and_running_middle_keep_later_cached_prefix_reusable(
    factory: Factory,
) -> None:
    body = "return await parallel([agent('a'), agent('b'), agent('c')])"
    runner = FakeRunner()
    first = factory.make(body, runner=runner)
    first.begin()
    await until(lambda: len(runner.orders) == 3)
    runner.release(runner.orders[0].key)
    runner.release(runner.orders[2].key)
    await until(lambda: first.record.counts.done == 2)
    first.stop("stop b")
    await factory.finish(first)
    second_runner = Answers()
    resumed = factory.make(
        body, replay=read_journal(factory.files(first).journal, first.id), runner=second_runner
    )
    resumed.begin()
    assert (await factory.finish(resumed)).result == ["a", "b", "c"]
    assert [order.prompt for order in second_runner.orders] == ["b"]
    assert resumed.record.counts.cached == 2
    assert second_runner.orders[0].resumption is not None


async def test_old_session_prefix_is_not_charged_again_but_its_header_prices_new_suffix(
    factory: Factory,
) -> None:
    runner = EventRunner(factory.ctx, prefix=(header(), reply(2_000_000)))
    run = factory.make("return await agent('resumed')", runner=runner)
    run.begin()
    await asyncio.wait_for(runner.ready.wait(), GUARD_SECONDS)
    key = runner.orders[0].key
    for event in runner.session.events:
        run.heard(Committed(runner.session, event))
    runner.emit(run, reply(1_000_000))
    await settle_usage(run, key)
    assert run.record.usage.output_tokens == 1_000_000
    assert run.record.money == run.record.chain_spent == {"USD": 2}
    assert factory.installed == [runner.session]
    runner.release_child.set()
    await factory.finish(run)


async def test_existing_task_spend_holds_a_new_chain_before_any_agent_is_issued(
    factory: Factory,
) -> None:
    await factory.spending.fold(
        SpendScope("parent", 1, "older-chain"),
        "old-child",
        0,
        Usage(output_tokens=2),
        (Money(currency="USD", amount=20),),
        (),
        False,
    )
    runner = Answers()
    run = factory.make("return await agent('new chain')", runner=runner, chain="new-chain")
    run.begin()
    await until(lambda: run.status == "held")
    assert run.rows() == ()
    assert runner.orders == []
    assert run.record.chain_spent == {}
    assert run.record.task_spent == {"USD": 20}
    run.proceed({"USD": 21})
    assert (await factory.finish(run)).result == "new chain"


async def test_chain_spend_survives_switching_to_a_new_task(factory: Factory) -> None:
    await factory.spending.fold(
        SpendScope("parent", 1, "chain"),
        "old-child",
        0,
        Usage(output_tokens=2),
        (Money(currency="USD", amount=20),),
        (),
        False,
    )
    factory.parent = replace(factory.parent, task_seq=8)
    run = factory.make("return await agent('same chain')")
    run.begin()
    await until(lambda: run.status == "held")
    assert run.record.chain_spent == {"USD": 20}
    assert run.record.task_spent == {}
    run.proceed({"USD": 21})
    assert (await factory.finish(run)).status == "completed"


@pytest.mark.parametrize(
    ("call", "reason"),
    [
        ("agent('work', agent_type='unknown')", "no usable agent type"),
        ("agent('work', read=['private'])", "cannot read"),
        ("agent('work', isolation='worktree')", "no repository"),
    ],
)
async def test_runtime_authority_is_checked_at_begin_not_pending_construction(
    factory: Factory, call: str, reason: str
) -> None:
    factory.denied["private"] = "private policy"
    factory.parent = replace(factory.parent, top=None, base=None)
    runner = Answers()
    lazy = factory.make(f"pending = {call}\nreturn 1", runner=runner)
    lazy.begin()
    assert (await factory.finish(lazy)).result == 1
    assert runner.orders == []
    live = factory.make(f"return await {call}", runner=runner)
    live.begin()
    end = await factory.finish(live)
    assert end.status == "failed"
    assert reason in (end.detail or "")
    assert live.rows() == ()
    assert runner.orders == []


async def test_agent_count_is_shared_by_nested_workflows_and_refusal_can_be_caught(
    factory: Factory,
) -> None:
    factory.nested["child"] = (
        script("phase('Nested')\nreturn await agent('first')"),
        RunSource("file", "child.py", None, False),
    )
    runner = Answers()
    run = factory.make(
        "a = await workflow('child')\ntry:\n    await agent('second')\n"
        "except WorkflowError:\n    return a",
        runner=runner,
        limits=RunLimits(2, 1, 30, 20, 60, 120, Limits()),
    )
    run.begin()
    assert (await factory.finish(run)).result == "first"
    assert [order.prompt for order in runner.orders] == ["first"]
    assert run.rows()[0].phase == "▸ test / Nested"
    assert any("log what was left out" in line for line in run.log_lines())


class DeadlinePool(AgentPool):
    """Exercise the documented deadline with no fifteen-second test delay."""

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
        quiet: QuietHours | None = None,
        resting: Callable[[bool], None] | None = None,
    ) -> None:
        super().__init__(
            ctx,
            runner,
            places,
            arrived,
            changed=changed,
            fatal=fatal,
            late=late,
            stop_seconds=0,
            quiet=quiet,
            resting=resting,
        )


class LateRunner:
    def __init__(self, cwd: Path) -> None:
        self.note = WorktreeNote("kept", "branch", str(cwd / "worktree"), "base", None, False)
        self.started = asyncio.Event()
        self.cancelled = asyncio.Event()
        self.release = asyncio.Event()
        self.order: AgentOrder | None = None

    async def run(self, ctx: RunContext, order: AgentOrder) -> AgentResult:
        self.order = order
        ctx.started(order.key, "late-session", Path(self.note.path), self.note, "p/m")
        self.started.set()
        while not self.release.is_set():
            try:
                await self.release.wait()
            except asyncio.CancelledError:
                self.cancelled.set()
        return AgentResult(
            "stopped",
            "must not deliver",
            Usage(output_tokens=999),
            (Money(currency="USD", amount=99),),
            (),
            10,
            "cleaned",
            "late-session",
            self.note.path,
            replace(self.note, kept=True),
            ("changed.txt",),
        )


async def test_deadline_keeps_public_run_live_locked_and_process_place_occupied_until_late_cleanup(
    factory: Factory, monkeypatch: pytest.MonkeyPatch
) -> None:
    monkeypatch.setattr(run_module, "AgentPool", DeadlinePool)
    factory.places = asyncio.Semaphore(1)
    runner = LateRunner(factory.path)
    run = factory.make("return await agent('late')", runner=runner)
    run.begin()
    await asyncio.wait_for(runner.started.wait(), GUARD_SECONDS)
    run.stop("leave")
    internal = await asyncio.wait_for(run.ended(), GUARD_SECONDS)
    clean = asyncio.create_task(run.cleaned())
    try:
        assert internal.status == "stopped"
        assert run.status == run.summary().status == "stopping"
        assert run.record.ended_at is None
        assert factory.store.read(factory.files(run)).status == "stopping"
        assert factory.store.lock(factory.files(run)) is None
        assert factory.places.locked()
        assert not clean.done()
        row = run.rows()[0]
        assert row.state == "stopped"
        assert row.session_id == "late-session"
        assert row.cwd == runner.note.path
        assert row.worktree == runner.note.path
        before = read_journal(factory.files(run).journal, run.id)
        assert before.finished is None
        assert before.order == ()
        assert before.calls[row.key].ended is not None
    finally:
        runner.release.set()
        await asyncio.wait_for(clean, GUARD_SECONDS)
    assert run.status == "stopped"
    assert run.record.ended_at is not None
    assert not factory.places.locked()
    assert run.record.usage.runtime() == Usage()
    assert run.record.money == {}
    assert run.record.kept[0].path == runner.note.path
    after = read_journal(factory.files(run).journal, run.id)
    assert after.finished == "stopped"
    ended = after.calls[row.key].ended
    assert ended is not None
    assert ended.outcome == "stopped"
    assert ended.value is None
    assert ended.usage.runtime() == Usage()
    assert ended.worktree is not None
    assert ended.worktree.kept
    assert ended.changed == ("changed.txt",)
    assert after.order == ()
    lock = factory.store.lock(factory.files(run))
    assert lock is not None
    lock.release()


async def test_storage_failure_during_stop_cannot_release_lock_before_real_runner_exits(
    factory: Factory, monkeypatch: pytest.MonkeyPatch
) -> None:
    monkeypatch.setattr(run_module, "AgentPool", DeadlinePool)
    runner = LateRunner(factory.path)
    run = factory.make("return await agent('late')", runner=runner)
    run.begin()
    await runner.started.wait()
    original = factory.store.write
    broken = True

    def write(files: RunFiles, record: RunRecord) -> None:
        if broken and record.status == "stopping":
            raise RunStoreError("disk temporarily unavailable")
        original(files, record)

    monkeypatch.setattr(factory.store, "write", write)
    with pytest.raises(RunStoreError, match="disk temporarily unavailable"):
        run.stop("stop")
    # A state-write failure must still start cancellation and own cleanup.
    await asyncio.wait_for(runner.cancelled.wait(), GUARD_SECONDS)
    assert factory.store.lock(factory.files(run)) is None
    broken = False
    runner.release.set()
    await asyncio.wait_for(
        asyncio.gather(run.ended(), run.cleaned(), return_exceptions=True), GUARD_SECONDS
    )
    lock = factory.store.lock(factory.files(run))
    assert lock is not None
    lock.release()


async def test_waiter_cancellation_does_not_cancel_the_run_or_its_cleanup(factory: Factory) -> None:
    runner = FakeRunner()
    run = factory.make("return await agent('one')", runner=runner)
    run.begin()
    await until(lambda: len(runner.orders) == 1)
    waiter = asyncio.create_task(run.ended())
    waiter.cancel()
    with pytest.raises(asyncio.CancelledError):
        await waiter
    cleaner = asyncio.create_task(run.cleaned())
    cleaner.cancel()
    with pytest.raises(asyncio.CancelledError):
        await cleaner
    runner.release(runner.orders[0].key)
    assert (await factory.finish(run)).status == "completed"


async def test_stop_does_not_leave_an_appendable_journal_after_cleaned(factory: Factory) -> None:
    run = factory.make("return 1")
    run.begin()
    await factory.finish(run)
    lines = [
        json.loads(line)
        for line in factory.files(run).journal.read_text(encoding="utf-8").splitlines()
    ]
    assert lines[0]["type"] == "begun"
    assert lines[-1] == {"type": "finished", "at": factory.clock(), "status": "completed"}


async def test_a_journal_that_cannot_be_finished_after_the_internal_end_fails_only_cleanup(
    factory: Factory, monkeypatch: pytest.MonkeyPatch
) -> None:
    monkeypatch.setattr(run_module, "AgentPool", DeadlinePool)
    runner = LateRunner(factory.path)
    run = factory.make("return await agent('late')", runner=runner)
    append = JournalFile.append

    def unfinishable(journal: JournalFile, line: JournalLine) -> None:
        if isinstance(line, FinishedLine):
            raise OSError("the journal could not be finished")
        append(journal, line)

    monkeypatch.setattr(JournalFile, "append", unfinishable)
    run.begin()
    await asyncio.wait_for(runner.started.wait(), GUARD_SECONDS)
    run.stop("leave")
    # The internal end was given while the late runner still cleaned up.
    assert (await asyncio.wait_for(run.ended(), GUARD_SECONDS)).status == "stopped"
    runner.release.set()
    with pytest.raises(OSError, match="could not be finished"):
        await asyncio.wait_for(run.cleaned(), GUARD_SECONDS)
    assert (await run.ended()).status == "stopped"
    assert run.status == "failed"
    assert factory.store.read(factory.files(run)).status == "failed"
    assert read_journal(factory.files(run).journal, run.id).finished is None
    lock = factory.store.lock(factory.files(run))
    assert lock is not None
    lock.release()
