"""Durable allowances retain identities and authority across replay, cancellation and restart."""

from __future__ import annotations

import asyncio
import json
import threading
from collections.abc import Sequence
from pathlib import Path
from typing import cast

import pytest

from clavilux.kernel import Context
from clavilux.llm import Usage
from clavilux.prices import Money, Prices, SpentElsewhereEvent
from clavilux.session import (
    CORE_EVENTS,
    AsideEvent,
    EventData,
    SessionEvent,
    SessionHeader,
    Sessions,
    StepEndEvent,
    StepStartEvent,
    encode_event,
    encode_header,
)
from clavilux.session.lock import FileLock, acquire
from clavilux.session.store import SESSION_FILE
from clavilux.workflows import spending
from clavilux.workflows.events import WorkflowUsageEvent
from clavilux.workflows.spending import (
    SpendHeld,
    SpendPermit,
    SpendScope,
    SpendSnapshot,
    TaskSpendStore,
)
from workflows.test_ledger import header, prices, reply

SCOPE = SpendScope("parent", 2, "chain-a")
CAPS = {"USD": 20.0}
# Requests have no timeout here. This timeout only catches a broken thread-test rendezvous.
RENDEZVOUS_SECONDS = 5


def usd(amount: float) -> tuple[Money, ...]:
    return (Money(currency="USD", amount=amount),)


def routes(ctx: Context, root: Path) -> Sessions:
    sessions = Sessions(root)
    sessions.declare(ctx, *CORE_EVENTS, SpentElsewhereEvent, WorkflowUsageEvent)
    return sessions


def write_log(sessions: Sessions, cwd: Path, identity: str, events: Sequence[EventData]) -> Path:
    directory = sessions.directory(cwd, identity)
    directory.mkdir(parents=True, exist_ok=True)
    start = SessionHeader(id=identity, cwd=str(cwd), created_at=0)
    lines = [encode_header(start)]
    lines += [encode_event(SessionEvent(seq, 0, event)) for seq, event in enumerate(events)]
    path = directory / SESSION_FILE
    path.write_text("\n".join(lines) + "\n", encoding="utf-8")
    return path


async def charge(
    store: TaskSpendStore,
    amount: float,
    *,
    scope: SpendScope = SCOPE,
    session_id: str = "child",
    seq: int = 0,
    usage: Usage | None = None,
    unknown: bool = False,
) -> None:
    await store.fold(
        scope,
        session_id,
        seq,
        Usage(output_tokens=1) if usage is None else usage,
        usd(amount),
        (),
        unknown,
    )


async def test_empty_snapshots_are_immutable_and_a_permit_releases_once(tmp_path: Path) -> None:
    store = TaskSpendStore(tmp_path)
    chain, task = await store.snapshot(SCOPE)
    assert chain == task == SpendSnapshot({}, Usage(), (), False)
    with pytest.raises(TypeError):
        cast(dict[str, float], chain.money)["USD"] = 2
    permit = await store.claim(SCOPE, CAPS, CAPS, 1_000_000)
    assert await permit.__aenter__() is permit
    await asyncio.gather(permit.release(), permit.release())
    await permit.__aexit__(None, None, None)
    state = json.loads((tmp_path / "workflow-spending" / "state.json").read_text(encoding="utf-8"))
    assert state["reservations"] == {}
    assert not list((tmp_path / "workflow-spending").glob("*.lease"))


@pytest.mark.parametrize("problem", [ValueError("failed"), asyncio.CancelledError()])
async def test_permit_context_does_not_suppress_errors_or_cancellation(
    problem: BaseException,
) -> None:
    calls: list[str] = []

    async def release() -> None:
        calls.append("released")

    permit = SpendPermit(release)
    with pytest.raises(type(problem)) as failure:
        async with permit:
            raise problem
    assert failure.value is problem
    await permit.release()
    assert calls == ["released"]


async def test_failing_release_is_still_invoked_once() -> None:
    calls: list[int] = []

    async def release() -> None:
        calls.append(1)
        raise ValueError("release failed")

    permit = SpendPermit(release)
    with pytest.raises(ValueError, match="release failed"):
        await permit.release()
    await permit.release()
    assert calls == [1]


async def test_release_accepts_a_callback_returning_any_awaitable() -> None:
    complete: asyncio.Future[None] = asyncio.get_running_loop().create_future()
    permit = SpendPermit(lambda: complete)
    task = asyncio.create_task(permit.release())
    await asyncio.sleep(0)
    complete.set_result(None)
    await task
    await permit.release()


async def test_event_identity_survives_restart_and_never_moves_to_a_new_task(
    tmp_path: Path,
) -> None:
    store = TaskSpendStore(tmp_path)
    await charge(store, 3)
    await charge(store, 3)
    restarted = TaskSpendStore(tmp_path)
    later = SpendScope("parent", 9, "chain-a")
    await charge(restarted, 100, scope=later)
    chain, task = await restarted.snapshot(later)
    assert chain.money == {"USD": 3}
    assert task.money == {}
    assert (await restarted.snapshot(SCOPE))[1].money == {"USD": 3}
    await charge(restarted, 4, scope=later, seq=1)
    chain, task = await restarted.snapshot(later)
    assert chain.money == {"USD": 7}
    assert task.money == {"USD": 4}


async def test_compaction_retains_identity_price_basis_and_owner(tmp_path: Path) -> None:
    store = TaskSpendStore(tmp_path)
    for index in range(32):
        await charge(store, 0.25, seq=index)
    await charge(store, 0, seq=32, unknown=True)
    state = tmp_path / "workflow-spending" / "state.json"
    data = json.loads(state.read_text(encoding="utf-8"))
    assert len(data["events"]["child"]) == 2
    assert len(data["compacted"]["child"]) == 31
    restarted = TaskSpendStore(tmp_path)
    later = SpendScope("parent", 5, "chain-a")
    await charge(restarted, 100, scope=later, seq=19)
    assert (await restarted.snapshot(later))[1].money == {}
    assert (await restarted.snapshot(SCOPE))[0].unknown
    await charge(restarted, 1, scope=later, seq=32)
    chain, task, fallback = await restarted.allowance(SCOPE, CAPS, {})
    assert not chain.unknown
    assert chain.money == task.money == {"USD": 9.0}
    assert fallback == (0, 33)
    async with await restarted.claim(SCOPE, CAPS, {}, 100) as permit:
        assert permit.allowance == (chain, task, fallback)


async def test_task_caps_span_new_runs_and_chains_while_chain_caps_span_new_tasks(
    tmp_path: Path,
) -> None:
    store = TaskSpendStore(tmp_path)
    other_chain = SpendScope("parent", 2, "chain-b")
    other_parent = SpendScope("unrelated", 2, "unrelated-chain")
    await charge(store, 12)
    await charge(store, 8, scope=other_chain, session_id="second")
    await charge(store, 100, scope=other_parent, session_id="third")
    chain, task = await store.snapshot(SCOPE)
    assert chain.money == {"USD": 12}
    assert task.money == {"USD": 20}
    with pytest.raises(SpendHeld, match="task USD ceiling") as held:
        await store.claim(SCOPE, CAPS, CAPS, 1_000_000)
    assert held.value.held.why == "spend"
    assert held.value.held.resets_at is None
    later = SpendScope("parent", 99, "chain-a")
    with pytest.raises(SpendHeld, match="chain USD ceiling"):
        await store.claim(later, {"USD": 12}, CAPS, 1_000_000)


async def test_fallback_counts_four_disjoint_counters_only_where_money_is_uncapped(
    tmp_path: Path,
) -> None:
    store = TaskSpendStore(tmp_path)
    usage = Usage(input_tokens=1, output_tokens=2, cache_read_tokens=3, cache_write_tokens=4)
    await store.fold(SCOPE, "priced", 0, usage, usd(1), (), False)
    await store.fold(SCOPE, "unpriced", 0, usage, (), ("p/new",), False)
    await store.fold(SCOPE, "eur", 0, usage, (Money(currency="EUR", amount=1),), (), False)
    assert (await store.snapshot(SCOPE))[0].usage == Usage(
        input_tokens=3, output_tokens=6, cache_read_tokens=9, cache_write_tokens=12
    )
    assert await store.fallback_used(SCOPE, CAPS, {"USD": 20, "EUR": 20}) == (20, 10)
    with pytest.raises(SpendHeld, match="chain fallback ceiling") as failure:
        await store.claim(SCOPE, CAPS, CAPS, 20)
    assert failure.value.held.code == "SPEND_TOKENS"
    async with await store.claim(SCOPE, CAPS, CAPS, 21):
        pass


async def test_task_fallback_and_unknown_hold_are_checked_even_after_raising_money_caps(
    tmp_path: Path,
) -> None:
    store = TaskSpendStore(tmp_path)
    second = SpendScope("parent", 2, "chain-b")
    await store.fold(second, "other", 0, Usage(input_tokens=10), (), ("p/m",), False)
    with pytest.raises(SpendHeld, match="task fallback ceiling"):
        await store.claim(SCOPE, CAPS, CAPS, 10)
    await store.fold(SCOPE, "unknown", 0, Usage(), (), (), True)
    with pytest.raises(SpendHeld, match="unreconciled"):
        await store.claim(SCOPE, {"USD": 1000}, {"USD": 1000}, 10_000_000)
    await store.fold(SCOPE, "unknown", 0, Usage(output_tokens=5), usd(2), (), False)
    await store.fold(SCOPE, "unknown", 0, Usage(), (), (), True)
    assert not (await store.snapshot(SCOPE))[0].unknown
    assert (await store.snapshot(SCOPE))[0].money == {"USD": 2}


async def test_concurrent_claims_and_folds_share_one_durable_transaction_lock(
    tmp_path: Path,
) -> None:
    left, right = TaskSpendStore(tmp_path), TaskSpendStore(tmp_path)
    first, second = await asyncio.gather(
        left.claim(SCOPE, CAPS, CAPS, 1_000_000), right.claim(SCOPE, CAPS, CAPS, 1_000_000)
    )
    await asyncio.gather(
        charge(left, 12, seq=0), charge(right, 12, seq=1), charge(right, 12, seq=0)
    )
    assert (await left.snapshot(SCOPE))[0].money == {"USD": 24}
    # Work already in flight can cross the ceiling; no further request is admitted.
    with pytest.raises(SpendHeld, match="24 spent"):
        await right.claim(SCOPE, CAPS, CAPS, 1_000_000)
    await asyncio.gather(first.release(), second.release())


async def test_reconcile_requires_a_bound_readable_actual_session_route(
    ctx: Context, tmp_path: Path
) -> None:
    store = TaskSpendStore(tmp_path / "home")
    await store.reconcile(SCOPE, ["child"])
    assert (await store.snapshot(SCOPE))[0].unknown
    with pytest.raises(SpendHeld):
        await store.claim(SCOPE, CAPS, CAPS, 1_000_000)
    service = routes(ctx, tmp_path / "configured-session-root")
    cwd = tmp_path / "project"
    store.bind_sessions(service, cwd, prices())
    await store.reconcile(SCOPE, ["child"])
    assert (await store.snapshot(SCOPE))[0].unknown
    write_log(service, cwd, "child", [header(), reply(1_000_000)])
    await store.reconcile(SCOPE, ["child", "child"])
    chain, task = await store.snapshot(SCOPE)
    assert not chain.unknown
    assert chain.money == task.money == {"USD": 2}
    await store.reconcile(SCOPE, ["child"])
    assert (await store.snapshot(SCOPE))[0].money == {"USD": 2}


async def test_a_session_kept_under_another_working_directory_is_read_there(
    ctx: Context, tmp_path: Path
) -> None:
    service = routes(ctx, tmp_path / "sessions")
    cwd, worktree = tmp_path / "project", tmp_path / "worktree"
    store = TaskSpendStore(tmp_path)
    store.bind_sessions(service, cwd, prices())
    write_log(service, worktree, "apart", [header(), reply(1_000_000)])
    write_log(service, cwd, "child", [header(), reply(1_000_000)])

    await store.reconcile(SCOPE, [("apart", worktree), "child"])

    chain, task = await store.snapshot(SCOPE)
    assert not chain.unknown
    assert chain.money == task.money == {"USD": 4}


async def test_reconstruction_preserves_old_owner_but_adopts_new_future_events(
    ctx: Context, tmp_path: Path
) -> None:
    service = routes(ctx, tmp_path / "sessions")
    cwd = tmp_path / "project"
    store = TaskSpendStore(tmp_path)
    store.bind_sessions(service, cwd, prices())
    write_log(service, cwd, "child", [header()])
    await store.reconcile(SCOPE, ["child"])
    write_log(service, cwd, "child", [header(), reply(1_000_000)])
    later = SpendScope("parent", 8, "chain-a")
    await store.reconcile(later, ["child"])
    assert (await store.snapshot(later))[1].money == {}
    assert (await store.snapshot(SCOPE))[1].money == {"USD": 2}
    write_log(service, cwd, "child", [header(), reply(1_000_000), reply(2_000_000)])
    await store.reconcile(later, ["child"])
    assert (await store.snapshot(later))[1].money == {"USD": 4}
    assert (await store.snapshot(later))[0].money == {"USD": 6}


async def test_missing_usage_is_unknown_until_online_evidence_resolves_the_identity(
    ctx: Context, tmp_path: Path
) -> None:
    service = routes(ctx, tmp_path / "sessions")
    cwd = tmp_path / "project"
    store = TaskSpendStore(tmp_path)
    store.bind_sessions(service, cwd, prices())
    write_log(service, cwd, "child", [header(), reply(0)])
    await store.reconcile(SCOPE, ["child"])
    assert (await store.snapshot(SCOPE))[0].unknown
    await store.fold(SCOPE, "child", 1, Usage(), (), (), False)
    await store.reconcile(SCOPE, ["child"])
    assert not (await store.snapshot(SCOPE))[0].unknown
    async with await store.claim(SCOPE, CAPS, CAPS, 1_000_000):
        pass


async def test_reported_zero_survives_a_crash_before_its_online_spend_fold(
    ctx: Context, tmp_path: Path
) -> None:
    service = routes(ctx, tmp_path / "sessions")
    cwd = tmp_path / "project"
    write_log(
        service,
        cwd,
        "child",
        [header(), StepStartEvent(turn=1, step=1), WorkflowUsageEvent(), reply(0)],
    )
    # Neither this store nor the restarted one has received an online fold.
    for store in (TaskSpendStore(tmp_path), TaskSpendStore(tmp_path)):
        store.bind_sessions(service, cwd, prices())
        await store.reconcile(SCOPE, ["child"])
        chain, task = await store.snapshot(SCOPE)
        assert not chain.unknown
        assert not task.unknown
        assert chain.usage == Usage()
        async with await store.claim(SCOPE, CAPS, CAPS, 1_000_000):
            pass


@pytest.mark.parametrize(
    "events",
    [
        [WorkflowUsageEvent(), reply(0), reply(0)],
        [WorkflowUsageEvent(), StepStartEvent(turn=1, step=2), reply(0)],
        [StepStartEvent(turn=1, step=1), WorkflowUsageEvent()],
        [WorkflowUsageEvent(), AsideEvent(purpose="summary", usage=Usage())],
    ],
)
async def test_a_usage_marker_cannot_settle_another_or_unfinished_request(
    ctx: Context, tmp_path: Path, events: list[EventData]
) -> None:
    service = routes(ctx, tmp_path / "sessions")
    cwd = tmp_path / "project"
    store = TaskSpendStore(tmp_path)
    store.bind_sessions(service, cwd, prices())
    write_log(service, cwd, "child", [header(), *events])
    await store.reconcile(SCOPE, ["child"])
    assert (await store.snapshot(SCOPE))[0].unknown
    with pytest.raises(SpendHeld, match="unreconciled"):
        await store.claim(SCOPE, CAPS, CAPS, 1_000_000)


async def test_a_request_with_no_result_remains_unknown_after_crash_repair(
    ctx: Context, tmp_path: Path
) -> None:
    service = routes(ctx, tmp_path / "sessions")
    cwd = tmp_path / "project"
    store = TaskSpendStore(tmp_path)
    store.bind_sessions(service, cwd, prices())
    events = [header(), StepStartEvent(turn=1, step=1), StepEndEvent(turn=1, step=1)]
    write_log(service, cwd, "child", events)
    await store.reconcile(SCOPE, ["child"])
    assert (await store.snapshot(SCOPE))[0].unknown
    write_log(service, cwd, "child", [*events, reply(1_000_000)])
    await store.reconcile(SCOPE, ["child"])
    assert not (await store.snapshot(SCOPE))[0].unknown
    assert (await store.snapshot(SCOPE))[0].money == {"USD": 2}


async def test_explicit_spent_aside_and_parent_workflow_notifications_are_not_double_charged(
    ctx: Context, tmp_path: Path
) -> None:
    service = routes(ctx, tmp_path / "sessions")
    cwd = tmp_path / "project"
    store = TaskSpendStore(tmp_path)
    store.bind_sessions(service, cwd, prices())
    override = SpentElsewhereEvent(purpose="summary", amounts=usd(3))
    events = [header(), override]
    write_log(service, cwd, "child", events)
    await store.reconcile(SCOPE, ["child"])
    assert (await store.snapshot(SCOPE))[0].unknown
    assert (await store.snapshot(SCOPE))[0].money == {"USD": 3}
    write_log(
        service,
        cwd,
        "child",
        [
            *events,
            AsideEvent(purpose="summary", usage=Usage(output_tokens=1_000_000)),
            SpentElsewhereEvent(purpose="workflow", amounts=usd(99)),
            AsideEvent(purpose="workflow", usage=Usage(output_tokens=99_000_000)),
        ],
    )
    await store.reconcile(SCOPE, ["child"])
    total = (await store.snapshot(SCOPE))[0]
    assert not total.unknown
    assert total.money == {"USD": 3}
    assert total.usage.output_tokens == 1_000_000
    assert await store.fallback_used(SCOPE, CAPS, CAPS) == (0, 0)


@pytest.mark.parametrize(
    "prefix", ["none", "marker-unknown", "marker-known", "both-known", "both-priced"]
)
@pytest.mark.parametrize(
    ("currency", "unpriced", "fallback"),
    [("USD", (), 0), ("EUR", (), 10), ("USD", ("other/model",), 10)],
)
async def test_spent_aside_crash_prefixes_preserve_money_owner_and_fallback(
    ctx: Context,
    tmp_path: Path,
    prefix: str,
    currency: str,
    unpriced: tuple[str, ...],
    fallback: int,
) -> None:
    service = routes(ctx, tmp_path / "sessions")
    cwd = tmp_path / "project"
    store = TaskSpendStore(tmp_path)
    store.bind_sessions(service, cwd, prices())
    write_log(service, cwd, "child", [header()])
    await store.reconcile(SCOPE, ["child"])
    amounts = (Money(currency=currency, amount=3),)
    usage = Usage(input_tokens=1, output_tokens=2, cache_read_tokens=3, cache_write_tokens=4)
    if prefix != "none":
        await store.fold(SCOPE, "child", 1, Usage(), amounts, unpriced, prefix == "marker-unknown")
    if prefix == "both-known":
        # A token-only online fold may predate recovery of its pricing metadata.
        await store.fold(SCOPE, "child", 2, usage, (), (), False)
    if prefix == "both-priced":
        await store.fold(
            SCOPE, "child", 2, usage, (Money(currency=currency, amount=0),), unpriced, False
        )
    write_log(
        service,
        cwd,
        "child",
        [
            header(),
            SpentElsewhereEvent(purpose="summary", amounts=amounts, unpriced=unpriced),
            AsideEvent(purpose="summary", usage=usage),
        ],
    )
    adopted = SpendScope("parent", 9, SCOPE.chain_id)
    restarted = TaskSpendStore(tmp_path)
    restarted.bind_sessions(service, cwd, prices())
    for _ in range(2):
        await restarted.reconcile(adopted, ["child"])
        chain, old_task = await restarted.snapshot(SCOPE)
        assert not chain.unknown
        assert chain.money == old_task.money == {currency: 3}
        assert chain.usage == old_task.usage == usage
        assert chain.unpriced == unpriced
        assert (await restarted.snapshot(adopted))[1].usage == Usage()
        assert await restarted.fallback_used(SCOPE, CAPS, CAPS) == (fallback, fallback)


async def test_log_truncation_or_invalid_records_cannot_turn_spending_into_zero(
    ctx: Context, tmp_path: Path
) -> None:
    service = routes(ctx, tmp_path / "sessions")
    cwd = tmp_path / "project"
    store = TaskSpendStore(tmp_path)
    store.bind_sessions(service, cwd, prices())
    path = write_log(service, cwd, "child", [header(), reply(1_000_000)])
    await store.reconcile(SCOPE, ["child"])
    write_log(service, cwd, "child", [header()])
    await store.reconcile(SCOPE, ["child"])
    assert (await store.snapshot(SCOPE))[0].unknown
    assert (await store.snapshot(SCOPE))[0].money == {"USD": 2}
    path.write_text("not a session\n", encoding="utf-8")
    await store.reconcile(SCOPE, ["child"])
    assert (await store.snapshot(SCOPE))[0].unknown
    record = tmp_path / "workflow-spending" / "state.json"
    record.write_text("not JSON", encoding="utf-8")
    with pytest.raises(SpendHeld, match="records cannot be read"):
        await store.claim(SCOPE, CAPS, CAPS, 1_000_000)


async def test_binding_can_change_and_concurrent_rebuilds_do_not_duplicate_usage(
    ctx: Context, tmp_path: Path
) -> None:
    old = routes(ctx, tmp_path / "old")
    new = routes(ctx, tmp_path / "new")
    cwd = tmp_path / "project"
    store = TaskSpendStore(tmp_path)
    store.bind_sessions(old, cwd, prices())
    await store.reconcile(SCOPE, ["child"])
    write_log(new, cwd, "child", [header(), reply(1_000_000)])
    store.bind_sessions(new, cwd, prices())
    await asyncio.gather(store.reconcile(SCOPE, ["child"]), store.reconcile(SCOPE, ["child"]))
    assert (await store.snapshot(SCOPE))[0].money == {"USD": 2}
    assert not (await store.snapshot(SCOPE))[0].unknown


async def test_dead_request_lease_holds_until_its_registered_logs_are_reconciled(
    ctx: Context, tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    service = routes(ctx, tmp_path / "sessions")
    cwd = tmp_path / "project"
    store = TaskSpendStore(tmp_path)
    store.bind_sessions(service, cwd, prices())
    write_log(service, cwd, "child", [header(), reply(1)])
    await store.reconcile(SCOPE, ["child"])
    captured: list[FileLock] = []
    original = acquire

    def capture(path: Path) -> FileLock | None:
        lock = original(path)
        if path.suffix == ".lease" and lock is not None:
            captured.append(lock)
        return lock

    monkeypatch.setattr(spending, "acquire", capture)
    permit = await store.claim(SCOPE, CAPS, CAPS, 1_000_000)
    captured[0].release()  # The OS does this when a request owner process dies.
    assert (await TaskSpendStore(tmp_path).snapshot(SCOPE))[0].unknown
    with pytest.raises(SpendHeld, match="unreconciled"):
        await store.claim(SCOPE, CAPS, CAPS, 1_000_000)
    await store.reconcile(SCOPE, [])
    assert (await store.snapshot(SCOPE))[0].unknown
    await store.reconcile(SCOPE, ["child"])
    assert not (await store.snapshot(SCOPE))[0].unknown
    await permit.release()


async def test_cancellation_after_a_reservation_commits_releases_its_os_lease(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    store = TaskSpendStore(tmp_path)
    entered, finish = threading.Event(), threading.Event()
    original = store._write_state  # pyright: ignore[reportPrivateUsage]
    first = True

    def held_write(state: object) -> None:
        nonlocal first
        if first:
            first = False
            entered.set()
            assert finish.wait(RENDEZVOUS_SECONDS)
        original(cast(spending._State, state))  # pyright: ignore[reportPrivateUsage]

    monkeypatch.setattr(store, "_write_state", held_write)
    pending = asyncio.create_task(store.claim(SCOPE, CAPS, CAPS, 1_000_000))
    assert await asyncio.to_thread(entered.wait, RENDEZVOUS_SECONDS)
    pending.cancel()
    finish.set()
    with pytest.raises(asyncio.CancelledError):
        await pending
    assert not (await store.snapshot(SCOPE))[0].unknown
    assert not list((tmp_path / "workflow-spending").glob("*.lease"))
    async with await store.claim(SCOPE, CAPS, CAPS, 1_000_000):
        pass


async def test_cancellation_of_fold_waits_for_atomic_commit(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    store = TaskSpendStore(tmp_path)
    entered, finish = threading.Event(), threading.Event()
    original = store._write_state  # pyright: ignore[reportPrivateUsage]

    def held_write(state: object) -> None:
        entered.set()
        assert finish.wait(RENDEZVOUS_SECONDS)
        original(cast(spending._State, state))  # pyright: ignore[reportPrivateUsage]

    monkeypatch.setattr(store, "_write_state", held_write)
    pending = asyncio.create_task(charge(store, 3))
    assert await asyncio.to_thread(entered.wait, RENDEZVOUS_SECONDS)
    pending.cancel()
    finish.set()
    with pytest.raises(asyncio.CancelledError):
        await pending
    assert (await TaskSpendStore(tmp_path).snapshot(SCOPE))[0].money == {"USD": 3}


async def test_failed_atomic_replace_keeps_the_previous_complete_state(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    store = TaskSpendStore(tmp_path)
    await charge(store, 3)

    def fail(self: Path, target: str | Path) -> Path:
        raise OSError("replace failed")

    with monkeypatch.context() as scoped:
        scoped.setattr(Path, "replace", fail)
        with pytest.raises(OSError, match="replace failed"):
            await charge(store, 4, seq=1)
        with pytest.raises(OSError, match="replace failed"):
            await store.claim(SCOPE, CAPS, CAPS, 1_000_000)
    assert (await store.snapshot(SCOPE))[0].money == {"USD": 3}
    assert not list((tmp_path / "workflow-spending").glob("*.tmp"))
    assert not list((tmp_path / "workflow-spending").glob("*.lease"))


@pytest.mark.parametrize("bad", [-1, float("inf"), float("nan")])
async def test_invalid_money_cannot_reduce_or_disable_a_ceiling(tmp_path: Path, bad: float) -> None:
    store = TaskSpendStore(tmp_path)
    with pytest.raises(ValueError, match="finite and nonnegative"):
        await store.claim(SCOPE, {"USD": bad}, CAPS, 1_000_000)
    with pytest.raises(ValueError, match="finite and nonnegative"):
        await charge(store, bad)


@pytest.mark.parametrize("bad", [-1, True, 1.5])
async def test_invalid_fallback_ceiling_is_refused(tmp_path: Path, bad: object) -> None:
    with pytest.raises(ValueError, match="nonnegative integer"):
        await TaskSpendStore(tmp_path).claim(SCOPE, CAPS, CAPS, cast(int, bad))


async def test_invalid_event_identity_and_negative_usage_are_refused(tmp_path: Path) -> None:
    store = TaskSpendStore(tmp_path)
    with pytest.raises(ValueError, match="identity"):
        await charge(store, 1, seq=-1)
    with pytest.raises(ValueError, match="identity"):
        await charge(store, 1, session_id="")
    with pytest.raises(ValueError, match="negative"):
        await charge(store, 1, usage=Usage(input_tokens=-1))


async def test_cancelled_release_finishes_cleanup_and_propagates_cancellation() -> None:
    entered, finish = asyncio.Event(), asyncio.Event()
    called: list[str] = []

    async def release() -> None:
        entered.set()
        await finish.wait()
        called.append("released")

    permit = SpendPermit(release)
    cleanup = asyncio.create_task(permit.release())
    await entered.wait()
    cleanup.cancel()
    await asyncio.sleep(0)
    assert not cleanup.done()
    cleanup.cancel()
    await asyncio.sleep(0)
    assert not cleanup.done()
    finish.set()
    with pytest.raises(asyncio.CancelledError):
        await cleanup
    assert called == ["released"]
    await permit.release()


async def test_cancelled_release_reports_a_cleanup_failure_as_its_cause() -> None:
    entered, finish = asyncio.Event(), asyncio.Event()

    async def release() -> None:
        entered.set()
        await finish.wait()
        raise OSError("release failed")

    permit = SpendPermit(release)
    cleanup = asyncio.create_task(permit.release())
    await entered.wait()
    cleanup.cancel()
    finish.set()
    with pytest.raises(asyncio.CancelledError) as failure:
        await cleanup
    assert isinstance(failure.value.__cause__, OSError)


async def test_a_release_callback_that_is_cancelled_still_has_only_one_invocation() -> None:
    calls: list[int] = []

    async def release() -> None:
        calls.append(1)
        raise asyncio.CancelledError

    permit = SpendPermit(release)
    with pytest.raises(asyncio.CancelledError):
        await permit.release()
    await permit.release()
    assert calls == [1]


async def test_store_lock_contention_retries_without_losing_the_transaction(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    original = acquire
    busy = True

    def once(path: Path) -> FileLock | None:
        nonlocal busy
        if path.name == "lock" and busy:
            busy = False
            return None
        return original(path)

    monkeypatch.setattr(spending, "acquire", once)
    store = TaskSpendStore(tmp_path)
    await charge(store, 3)
    assert (await store.snapshot(SCOPE))[0].money == {"USD": 3}


async def test_a_failed_reservation_acquisition_never_issues_a_permit(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    original = acquire

    def deny_lease(path: Path) -> FileLock | None:
        return None if path.suffix == ".lease" else original(path)

    monkeypatch.setattr(spending, "acquire", deny_lease)
    store = TaskSpendStore(tmp_path)
    with pytest.raises(SpendHeld, match="reservation could not be acquired"):
        await store.claim(SCOPE, CAPS, CAPS, 1_000_000)
    assert (await store.snapshot(SCOPE))[0].usage == Usage()


@pytest.mark.parametrize("identity", ["../elsewhere", "g" * 32])
async def test_corrupt_lease_identity_cannot_name_a_path_outside_the_store(
    tmp_path: Path, identity: str
) -> None:
    store = TaskSpendStore(tmp_path)
    await store.snapshot(SCOPE)
    path = tmp_path / "workflow-spending" / "state.json"
    state = cast(dict[str, object], json.loads(path.read_text(encoding="utf-8")))
    state["reservations"] = {
        identity: {"parent_session_id": "parent", "task_seq": 2, "chain_id": "chain-a"}
    }
    path.write_text(json.dumps(state), encoding="utf-8")
    with pytest.raises(SpendHeld, match="invalid identity"):
        await store.snapshot(SCOPE)


async def test_unknown_usage_on_another_chain_holds_the_shared_task(tmp_path: Path) -> None:
    store = TaskSpendStore(tmp_path)
    other = SpendScope("parent", 2, "chain-b")
    await store.fold(other, "child", 0, Usage(), (), (), True)
    with pytest.raises(SpendHeld, match="task has unreconciled"):
        await store.claim(SCOPE, CAPS, CAPS, 1_000_000)


async def test_unreported_steps_are_not_erased_by_later_successes(
    ctx: Context, tmp_path: Path
) -> None:
    service = routes(ctx, tmp_path / "sessions")
    cwd = tmp_path / "project"
    store = TaskSpendStore(tmp_path)
    store.bind_sessions(service, cwd, prices())
    write_log(
        service,
        cwd,
        "child",
        [header(), StepStartEvent(turn=1, step=1), StepStartEvent(turn=1, step=2), reply(10)],
    )
    await store.reconcile(SCOPE, ["child"])
    assert (await store.snapshot(SCOPE))[0].unknown
    await store.fold(SCOPE, "child", 1, Usage(), (), (), False)
    await store.reconcile(SCOPE, ["child"])
    assert not (await store.snapshot(SCOPE))[0].unknown


async def test_rebinding_during_read_restarts_using_the_new_session_route(
    ctx: Context, tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    old = routes(ctx, tmp_path / "old")
    new = routes(ctx, tmp_path / "new")
    cwd = tmp_path / "project"
    write_log(new, cwd, "child", [header(), reply(10)])
    store = TaskSpendStore(tmp_path)
    store.bind_sessions(old, cwd, prices())
    original = store._read_sessions  # pyright: ignore[reportPrivateUsage]
    rebound = False

    def change(sessions: Sequence[str], binding: object) -> object:
        nonlocal rebound
        if not rebound:
            rebound = True
            store.bind_sessions(new, cwd, prices())
        return original(sessions, cast(tuple[Sessions, Path, Prices | None] | None, binding))

    monkeypatch.setattr(store, "_read_sessions", change)
    await store.reconcile(SCOPE, ["child"])
    assert not (await store.snapshot(SCOPE))[0].unknown
    assert (await store.snapshot(SCOPE))[0].usage.output_tokens == 10


async def test_a_new_online_identity_updates_the_owner_of_future_reconstruction(
    ctx: Context, tmp_path: Path
) -> None:
    service = routes(ctx, tmp_path / "sessions")
    cwd = tmp_path / "project"
    store = TaskSpendStore(tmp_path)
    store.bind_sessions(service, cwd, prices())
    await charge(store, 2, seq=1)
    later = SpendScope("parent", 7, "chain-a")
    await charge(store, 2, scope=later, seq=2)
    write_log(service, cwd, "child", [header(), reply(1), reply(1), reply(1_000_000)])
    await store.reconcile(later, ["child"])
    assert (await store.snapshot(SCOPE))[1].money == {"USD": 2}
    assert (await store.snapshot(later))[1].money == {"USD": 4}


@pytest.mark.parametrize("failure_at", [1, 2])
async def test_cancelled_claim_keeps_io_failure_as_cause_and_does_not_leave_a_locked_lease(
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
    failure_at: int,
) -> None:
    store = TaskSpendStore(tmp_path)
    entered, finish = threading.Event(), threading.Event()
    original = store._write_state  # pyright: ignore[reportPrivateUsage]
    writes = 0

    def fail_write(state: object) -> None:
        nonlocal writes
        writes += 1
        if writes == 1:
            entered.set()
            assert finish.wait(RENDEZVOUS_SECONDS)
        if writes == failure_at:
            raise OSError("commit failed")
        original(cast(spending._State, state))  # pyright: ignore[reportPrivateUsage]

    monkeypatch.setattr(store, "_write_state", fail_write)
    pending = asyncio.create_task(store.claim(SCOPE, CAPS, CAPS, 1_000_000))
    assert await asyncio.to_thread(entered.wait, RENDEZVOUS_SECONDS)
    pending.cancel()
    finish.set()
    with pytest.raises(asyncio.CancelledError) as failure:
        await pending
    assert isinstance(failure.value.__cause__, OSError)
    assert not list((tmp_path / "workflow-spending").glob("*.lease"))
    assert (await TaskSpendStore(tmp_path).snapshot(SCOPE))[0].unknown == (failure_at == 2)


async def test_chain_ancestors_remain_charged_when_the_adopted_parent_changes(
    tmp_path: Path,
) -> None:
    store = TaskSpendStore(tmp_path)
    await charge(store, 20)
    adopted = SpendScope("new-parent", 9, "chain-a")
    chain, task = await store.snapshot(adopted)
    assert chain.money == {"USD": 20}
    assert task.money == {}
    with pytest.raises(SpendHeld, match="chain USD ceiling"):
        await store.claim(adopted, CAPS, CAPS, 1_000_000)
