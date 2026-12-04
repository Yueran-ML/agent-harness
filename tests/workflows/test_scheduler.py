"""Result delivery is serialized, durable and repeatable independently of agent arrival."""

from __future__ import annotations

import asyncio
import itertools
from dataclasses import replace
from pathlib import Path
from typing import Literal

import pytest

from columbina.kernel import Context
from columbina.llm import CallConfig
from columbina.workflows.journal import (
    DeliveredLine,
    EndedLine,
    Recorded,
    Replay,
    StartedLine,
)
from columbina.workflows.records import WorktreeLine
from columbina.workflows.scheduler import Decision, Scheduler, ScriptTask
from columbina.workflows.script import ScriptError, ScriptLimit, Where
from columbina.workflows.script.values import Limits
from columbina.workflows.types import (
    AgentOrder,
    Held,
    ParentInfo,
    RunContext,
    RunHandle,
    RunLimits,
    WorktreeNote,
)
from support.workflows import (
    FakeClock,
    FakeContext,
    FakeRunHandle,
    FakeRunner,
    journal_of,
    result,
    script,
)
from workflows.test_journal import ended
from workflows.test_records import lease, sample


def replay(*records: Recorded, order: tuple[str, ...] = ()) -> Replay:
    return Replay("previous", {record.key: record for record in records}, order, None)


def old(key: str, *, outcome: str = "done", index: int = 0, finished: bool = True) -> Recorded:
    start = StartedLine(
        key=key, session_id="old-child", cwd="old-cwd", worktree=None, model="m", at=1
    )
    return Recorded(
        key, index, key, None, start, ended(key, outcome=outcome) if finished else None, None
    )


async def settle(scheduler: Scheduler) -> None:
    scheduler.cancel()
    await asyncio.sleep(0)
    await asyncio.sleep(0)


def parent(path: Path) -> ParentInfo:
    return ParentInfo(
        "parent",
        path,
        CallConfig(provider="fake", model="m"),
        "",
        None,
        "default",
        "workspace-write",
        False,
        "test",
        1,
        path,
        path,
        lease(path),
        "base",
    )


@pytest.mark.parametrize("permutation", list(itertools.permutations(("a", "b", "c"))))
async def test_recorded_journal_replays_same_script_sequence_for_every_release_order(
    ctx: Context, tmp_path: Path, permutation: tuple[str, str, str]
) -> None:
    async def execute(
        released: tuple[str, str, str], prior: Replay | None
    ) -> tuple[list[str], list[Recorded], tuple[str, ...]]:
        journal = journal_of()
        scheduler = Scheduler(journal, prior, clock=FakeClock())
        runner = FakeRunner({key: result(key, output=1) for key in released})
        context = FakeContext(
            ctx, parent(tmp_path), RunLimits(3, 10, 10, 10, 30, 60, Limits()), tmp_path
        )
        calls: list[str] = []
        received = {key: asyncio.Event() for key in released}
        pumps: list[asyncio.Task[None]] = []

        async def agent(key: str, index: int) -> object:
            decision = scheduler.decide(key)
            scheduler.issue(key, index=index, label=key, phase=None, decision=decision)
            if decision.cached is None:
                order = AgentOrder(
                    "run",
                    key,
                    index,
                    key,
                    key,
                    None,
                    None,
                    None,
                    None,
                    None,
                    None,
                    (),
                    None,
                    False,
                    None,
                )

                async def complete() -> None:
                    scheduler.arrived(key, await runner.run(context, order))

                pumps.append(asyncio.create_task(complete()))
            answer = await scheduler.result(key)
            calls.append(str(answer.value))
            received[key].set()
            return answer.value

        async def main() -> object:
            tasks = [
                scheduler.spawn(agent(key, i), label=key) for i, key in enumerate(("a", "b", "c"))
            ]
            return [await scheduler.join(task) for task in tasks]

        run = asyncio.create_task(scheduler.run(main()))
        if prior is None:
            for _ in released:
                await runner.entered.get()
            for key in released:
                runner.release(key)
                # Wait until this result really reached the script before releasing another.
                await received[key].wait()
        else:
            for key in released:
                runner.release(key)
        assert await run == ["a", "b", "c"]
        await asyncio.gather(*pumps)
        assert scheduler.delivered_output == 3
        assert not scheduler.unfinished()
        records = [old(key, index=i) for i, key in enumerate(("a", "b", "c"))]
        endings = {line.key: line for line in journal.lines if isinstance(line, EndedLine)}
        records = [replace(record, ended=endings[record.key]) for record in records]
        order = tuple(line.key for line in journal.lines if isinstance(line, DeliveredLine))
        if prior is not None:
            assert runner.orders == []
            assert all(line.taken_from == "previous" for line in endings.values())
        return calls, records, order

    first, records, order = await execute(("b", "c", "a"), None)
    again, _, repeated = await execute(permutation, replay(*records, order=order))
    assert first == again == ["b", "c", "a"]
    assert repeated == order


@pytest.mark.parametrize("outcome", ["held", "stopped", "interrupted"])
def test_unfinished_results_resume_without_ending_the_reuse(outcome: str) -> None:
    prior = replay(old("a", outcome=outcome), old("b"))
    scheduler = Scheduler(journal_of(), prior, clock=FakeClock())
    decision = scheduler.decide("a")
    assert decision.cached is None
    assert not decision.diverges
    assert decision.resumption is not None
    assert decision.resumption.session_id == "s"
    assert scheduler.decide("b").cached is not None
    assert not scheduler.diverged


def test_started_only_worktree_survives_crash_and_missing_session_starts_fresh() -> None:
    original = old("a", finished=False)
    assert original.started is not None
    tree = WorktreeLine(name="n", branch="b", path="p", base="base", head="h", kept=True)
    started = original.started.model_copy(update={"worktree": tree})
    prior = replay(
        replace(original, started=started),
        old("b"),
        replace(old("c"), ended=ended("c", outcome="stopped", session_id=None, cwd=None)),
        replace(old("d", finished=False), started=None),
    )
    scheduler = Scheduler(journal_of(), prior, clock=FakeClock())
    resumption = scheduler.decide("a").resumption
    assert resumption is not None
    assert resumption.worktree == tree.runtime()
    assert scheduler.decide("c") == Decision(None, None, False)
    assert scheduler.decide("d") == Decision(None, None, False)
    assert scheduler.decide("b").cached is not None


@pytest.mark.parametrize("changed", ["missing", "failed"])
def test_first_new_or_failed_call_ends_all_later_reuse(changed: str) -> None:
    scheduler = Scheduler(
        journal_of(), replay(old("failed", outcome="failed"), old("cached")), clock=FakeClock()
    )
    assert scheduler.decide(changed) == Decision(None, None, True)
    assert scheduler.diverged
    assert scheduler.decide("cached") == Decision(None, None, False)
    assert scheduler.decide("another") == Decision(None, None, False)


@pytest.mark.parametrize("changed", ["missing", "failed"])
async def test_refused_live_work_does_not_discard_the_remaining_cached_prefix(
    changed: str,
) -> None:
    scheduler = Scheduler(
        journal_of(), replay(old("failed", outcome="failed"), old("cached")), clock=FakeClock()
    )
    assert scheduler.preview(changed).diverges
    assert not scheduler.diverged
    cached = scheduler.preview("cached")
    assert cached.cached is not None
    scheduler.issue("cached", index=0, label="cached", phase=None, decision=cached)
    assert not scheduler.diverged
    scheduler.issue(
        changed, index=1, label=changed, phase=None, decision=scheduler.preview(changed)
    )
    assert scheduler.diverged
    assert scheduler.preview("another") == Decision(None, None, False)


async def test_no_delivery_during_ticks_and_sync_precedes_wakeup() -> None:
    journal = journal_of()
    scheduler = Scheduler(journal, None, clock=FakeClock())
    synced: list[str] = []

    async def sync() -> None:
        assert isinstance(journal.lines[-1], DeliveredLine)
        assert scheduler.delivered_output == 0
        synced.append("disk")

    journal.before_sync = sync

    async def main() -> object:
        scheduler.issue("a", index=0, label="a", phase=None, decision=scheduler.decide("a"))
        scheduler.arrived("a", result("a", output=4))
        for _ in range(3):
            await scheduler.tick()
            assert not any(isinstance(line, DeliveredLine) for line in journal.lines)
        answer = await scheduler.result("a")
        assert synced == ["disk"]
        assert await scheduler.result("a") is answer
        return answer.value

    assert await scheduler.run(main()) == "a"
    assert scheduler.delivered_output == 4
    assert journal.syncs == 1


async def test_one_delivery_at_a_time_allows_new_script_calls_before_next_delivery() -> None:
    journal = journal_of()
    scheduler = Scheduler(journal, None, clock=FakeClock())
    seen: list[str] = []

    async def child(key: str) -> object:
        await scheduler.result(key)
        seen.append(key)
        assert sum(isinstance(line, DeliveredLine) for line in journal.lines) == len(seen)
        await scheduler.tick()
        return key

    async def main() -> object:
        for i, key in enumerate(("a", "b")):
            scheduler.issue(key, index=i, label=key, phase=None, decision=scheduler.decide(key))
            scheduler.arrived(key, result(key))
        tasks = [scheduler.spawn(child(key), label=key) for key in ("a", "b")]
        return [await scheduler.join(task) for task in tasks]

    assert await scheduler.run(main()) == ["a", "b"]
    assert seen == ["a", "b"]


async def test_missing_order_head_is_dropped_and_undelivered_tail_uses_issue_order() -> None:
    journal = journal_of()
    prior = replay(
        old("a", index=2),
        old("b", index=1),
        old("skip", outcome="skipped"),
        order=("absent", "skip"),
    )
    scheduler = Scheduler(journal, prior, clock=FakeClock())

    async def main() -> object:
        for i, key in enumerate(("b", "a", "skip")):
            scheduler.issue(key, index=i, label=key, phase=None, decision=scheduler.decide(key))
        return (await scheduler.result("a")).value

    assert await scheduler.run(main()) == "你好"
    assert [line.key for line in journal.lines if isinstance(line, DeliveredLine)] == [
        "skip",
        "b",
        "a",
    ]


async def test_live_rerun_drops_its_old_delivery_entry_and_does_not_block_cached_result() -> None:
    prior = replay(old("a", outcome="held"), old("b"), order=("a", "b"))
    journal = journal_of()
    scheduler = Scheduler(journal, prior, clock=FakeClock())

    async def main() -> object:
        for i, key in enumerate(("a", "b")):
            scheduler.issue(key, index=i, label=key, phase=None, decision=scheduler.decide(key))
        assert (await scheduler.result("b")).value == "你好"
        scheduler.arrived("a", result("fresh"))
        return (await scheduler.result("a")).value

    assert await scheduler.run(main()) == "fresh"
    assert [line.key for line in journal.lines if isinstance(line, DeliveredLine)] == ["b", "a"]


async def test_join_repeats_values_and_errors_and_orphan_limit_fails_run() -> None:
    scheduler = Scheduler(journal_of(), None, clock=FakeClock())

    async def fails() -> object:
        raise ScriptError("ValueError", "bad")

    async def main() -> object:
        task = scheduler.spawn(fails(), label="failed")
        assert task.label == "failed"
        for _ in range(2):
            with pytest.raises(ScriptError, match="bad"):
                await scheduler.join(task)
        return 1

    assert await scheduler.run(main()) == 1
    scheduler = Scheduler(journal_of(), None, clock=FakeClock())

    async def limited() -> object:
        raise ScriptLimit("steps", "no steps", Where(1, 1))

    async def orphan() -> object:
        scheduler.spawn(limited(), label="limited")
        await scheduler.tick()
        await scheduler.tick()
        return None

    with pytest.raises(ScriptLimit):
        await scheduler.run(orphan())
    await settle(scheduler)


@pytest.mark.parametrize("prior", [None, replay(old("not-reissued"), order=("not-reissued",))])
async def test_self_join_is_a_reported_deadlock_and_cancellation_settles_tasks(
    prior: Replay | None,
) -> None:
    scheduler = Scheduler(journal_of(), prior, clock=FakeClock())
    handles: list[ScriptTask] = []

    async def child() -> object:
        return await scheduler.join(handles[0])

    async def main() -> object:
        handles.append(scheduler.spawn(child(), label="self"))
        return await scheduler.join(handles[0])

    with pytest.raises(ScriptError, match="waits for something that never comes"):
        await scheduler.run(main())
    assert scheduler.unfinished()
    await settle(scheduler)
    assert not scheduler.unfinished()


async def test_foreign_waits_and_duplicate_completions_are_refused() -> None:
    scheduler = Scheduler(journal_of(), None, clock=FakeClock())
    scheduler.issue("a", index=0, label="a", phase=None, decision=Decision(None, None, False))
    with pytest.raises(ScriptError, match="only a task"):
        await scheduler.result("a")
    with pytest.raises(ScriptError, match="belongs to no"):
        await scheduler.join(ScriptTask("foreign"))
    with pytest.raises(ScriptError, match="issued twice"):
        scheduler.issue("a", index=0, label="a", phase=None, decision=Decision(None, None, False))
    scheduler.started(
        StartedLine(key="a", session_id="s", cwd="cwd", worktree=None, model=None, at=0)
    )
    scheduler.arrived("a", result())
    with pytest.raises(ScriptError, match="returned twice"):
        scheduler.arrived("a", result())


async def test_started_worktree_and_money_are_kept_in_live_result() -> None:
    journal = journal_of()
    scheduler = Scheduler(journal, None, clock=FakeClock())
    note = WorktreeNote("n", "b", "p", "base", "head", True)
    answer = replace(result(), worktree=note)

    async def main() -> object:
        scheduler.issue("a", index=0, label="a", phase=None, decision=scheduler.decide("a"))
        scheduler.arrived("a", answer)
        return await scheduler.result("a")

    assert await scheduler.run(main()) is answer
    line = next(line for line in journal.lines if isinstance(line, EndedLine))
    assert line.worktree is not None
    assert line.worktree.runtime() == note


async def test_live_arrival_while_unissued_replay_head_waits_for_script_progress() -> None:
    prior = replay(old("future"), old("live", outcome="held"), order=("future",))
    journal = journal_of()
    scheduler = Scheduler(journal, prior, clock=FakeClock())
    issued_live = asyncio.Event()

    async def main() -> object:
        scheduler.issue(
            "live", index=0, label="live", phase=None, decision=scheduler.decide("live")
        )
        issued_live.set()
        live = await scheduler.result("live")
        scheduler.issue(
            "future", index=1, label="future", phase=None, decision=scheduler.decide("future")
        )
        cached = await scheduler.result("future")
        return live.value, cached.value

    task = asyncio.create_task(scheduler.run(main()))
    await issued_live.wait()
    await asyncio.sleep(0)
    assert scheduler.in_flight == 1
    scheduler.arrived("live", result("live"))
    assert await task == ("live", "你好")
    assert [line.key for line in journal.lines if isinstance(line, DeliveredLine)] == [
        "live",
        "future",
    ]


async def test_cancel_stops_delivery_driver_and_unstarted_coroutines() -> None:
    scheduler = Scheduler(journal_of(), None, clock=FakeClock())
    waiting = asyncio.Event()

    async def main() -> object:
        scheduler.issue(
            "live", index=0, label="live", phase=None, decision=scheduler.decide("live")
        )
        waiting.set()
        return await scheduler.result("live")

    run = asyncio.create_task(scheduler.run(main()))
    await waiting.wait()
    scheduler.cancel()
    with pytest.raises(asyncio.CancelledError):
        await run
    await settle(scheduler)
    assert not scheduler.unfinished()

    async def never_begun() -> object:
        pytest.fail("a task cancelled before its first step ran")

    handle = scheduler.spawn(never_begun(), label="never")
    assert not handle.done
    await settle(scheduler)
    assert handle.done


async def test_main_return_leaves_started_tasks_to_caller() -> None:
    scheduler = Scheduler(journal_of(), None, clock=FakeClock())

    async def child() -> object:
        scheduler.issue("a", index=0, label="a", phase=None, decision=scheduler.decide("a"))
        return await scheduler.result("a")

    async def main() -> object:
        scheduler.spawn(child(), label="left")
        await scheduler.tick()
        return "returned"

    assert await scheduler.run(main()) == "returned"
    assert [task.label for task in scheduler.unfinished()] == ["left"]
    await settle(scheduler)


async def test_limit_also_propagates_through_a_join() -> None:
    scheduler = Scheduler(journal_of(), None, clock=FakeClock())
    observed = asyncio.Event()

    async def child() -> object:
        raise ScriptLimit("allocation", "full", Where(1, 1))

    async def main() -> object:
        try:
            return await scheduler.join(scheduler.spawn(child(), label="limited"))
        except ScriptLimit:
            observed.set()
            raise

    with pytest.raises(ScriptLimit):
        await scheduler.run(main())
    await observed.wait()
    assert observed.is_set()
    await settle(scheduler)


async def test_public_fakes_implement_protocols_keyed_gates_and_question_scoping(
    ctx: Context,
    tmp_path: Path,
) -> None:
    clock = FakeClock(10)
    clock.advance(5)
    assert clock() == 15
    assert script("return 1").meta.name == "test"
    assert script('META = {"name":"given","description":"d"}\nreturn 1').meta.name == "given"
    fake = FakeRunHandle(ctx, parent(tmp_path), sample(tmp_path), tmp_path)
    contract: RunHandle = fake
    context: RunContext = fake
    assert contract.id == context.run_id
    assert contract.name == "review"
    assert contract.parent_session_id == "parent"
    assert contract.status == "running"
    assert contract.rows() == ()
    assert contract.summary().here
    fake.log("line")
    assert fake.logs == ["line"]
    fake.block("a")
    waiting = asyncio.create_task(fake.gate("a"))
    await fake.gate("b")
    assert not waiting.done()
    fake.unblock("a")
    await waiting
    hold = Held("rate", "fake", "wait", None)
    held = asyncio.create_task(fake.hold("a", hold))
    await asyncio.sleep(0)
    assert fake.holds == [("a", hold)]
    fake.unblock("a")
    await held
    assert fake.spent_of("missing")[0].output_tokens == 0
    permit = await fake.request_permit("a")
    async with permit:
        assert fake.permits == 1
    await permit.release()
    assert fake.permits == 0
    assert fake.releases == 1
    answers: list[str] = []

    async def once() -> Literal["allowed-once"]:
        answers.append("asked")
        await asyncio.sleep(0)
        return "allowed-once"

    assert await asyncio.gather(fake.asked("read", "x", once), fake.asked("read", "x", once)) == [
        "allowed-once",
        "allowed-once",
    ]
    assert answers == ["asked", "asked"]

    async def standing() -> Literal["allowed-for-run"]:
        return "allowed-for-run"

    assert await fake.asked("read", "x", standing) == "allowed-for-run"
    assert fake.granted("read", "x")
    # As in Run.asked, the callback decides whether a run grant applies (§13.5): it is asked.
    assert await fake.asked("read", "x", once) == "allowed-once"
    assert answers == ["asked", "asked", "asked"]
    assert not fake.granted("read", "y")


async def test_fake_runner_can_be_cancelled_with_known_usage(ctx: Context, tmp_path: Path) -> None:
    context = FakeContext(
        ctx, parent(tmp_path), RunLimits(1, 10, 10, 10, 30, 60, Limits()), tmp_path
    )
    runner = FakeRunner()
    order = AgentOrder(
        "run", "key", 0, "p", "l", None, None, None, None, None, None, (), None, False, None
    )
    task = asyncio.create_task(runner.run(context, order))
    await runner.entered.get()
    task.cancel()
    assert (await task).outcome == "stopped"
    assert context.starts[0][0] == "key"
