"""What a subagent cost, as its parent's log keeps it: money by the subagent's own models, once."""

import asyncio
import logging
from collections.abc import Callable
from pathlib import Path

import pytest

import columbina.agent
import columbina.agent_loop
import columbina.llm
import columbina.prices
import columbina.session
import columbina.subagents
import columbina.subagents.spawn
import columbina.tools
from columbina.agent import AGENTS, Agent, CancelCause
from columbina.kernel import Context
from columbina.llm import LLM, AssistantMessage, CallConfig, Usage
from columbina.llm.adapters.scripted import Reply, Scripted
from columbina.prices import SPENDING, Money, Prices, SpentElsewhereEvent, spent
from columbina.session import (
    SESSIONS,
    USAGE,
    AsideEvent,
    AssistantMessageEvent,
    EventData,
    RequestHeaderEvent,
    SessionEvent,
    TurnEndEvent,
    TurnStartEvent,
)
from columbina.stats import counted
from columbina.subagents import (
    SUBAGENTS,
    Child,
    Order,
    Outcome,
    Provider,
    SubagentEndedEvent,
    Subagents,
    SubagentStartedEvent,
    Task,
)
from columbina.tools import TOOLS
from support.loop import Harness, idle

# The prices of the scripted service that these tests write into prices.yml, per million tokens.
# The parent's model is priced in dollars and the kind's model in yuan, so that money priced by
# the wrong model shows up in the wrong currency.
PRICES = (
    "- provider: scripted\n  model: script\n  currency: USD\n  input: 1\n  output: 10\n"
    "- provider: scripted\n  model: small-model\n  currency: CNY\n  input: 2\n  output: 20\n"
)
PARENT_USED = Usage(output_tokens=1000)
PARENT_USD = 1000 * 10 / 1_000_000
CHILD_USED = Usage(input_tokens=1000, output_tokens=500)
CHILD_CNY = (1000 * 2 + 500 * 20) / 1_000_000
CHILD_AT_THE_PARENTS_PRICE = (1000 * 1 + 500 * 10) / 1_000_000


def task(kind: str | None = "counter") -> Task:
    return Task(call_id="call-1", description="count files", prompt="Count the files.", kind=kind)


def a_kind(root: Path, name: str, model: str) -> None:
    """Write a kind of subagent into the home of the program, where a kind may name its model."""
    root.mkdir(parents=True, exist_ok=True)
    text = f"---\nname: {name}\ndescription: The kind {name}.\nmodel: {model}\n---\nCount.\n"
    (root / f"{name}.md").write_text(text, encoding="utf-8")


def priced_home(tmp_path: Path) -> Path:
    home = tmp_path / "home"
    home.mkdir()
    (home / "prices.yml").write_text(PRICES, encoding="utf-8")
    return home


async def parent_that_spent(harness: Harness) -> Agent:
    """An agent of the model in dollars, which has made one request of its own."""
    parent = await harness.agent(Reply(text="I will hand it on.", usage=PARENT_USED))
    parent.followup("Count the files.")
    await idle(parent)
    return parent


async def with_subagents(harness: Harness, tmp_path: Path, model: str = "small-model") -> Subagents:
    kinds = tmp_path / "kinds"
    a_kind(kinds, "counter", model)
    await harness.ctx.plugin(columbina.subagents, {"home": kinds})
    await harness.ctx.plugin(columbina.subagents.spawn)
    return harness.ctx.use(SUBAGENTS)


def after(events: list[SessionEvent[EventData]], start: int) -> list[EventData]:
    return [event.data for event in events[start:]]


# The money of a subagent, priced by its own log


async def test_a_subagent_on_another_model_is_priced_by_its_own_model_before_its_tokens(
    harness: Harness, tmp_path: Path
) -> None:
    await harness.ctx.plugin(columbina.prices, {"home": str(priced_home(tmp_path))})
    subagents = await with_subagents(harness, tmp_path)
    parent = await parent_that_spent(harness)
    before = len(parent.session.events)
    harness.model.add(Reply(text="Three files.", usage=CHILD_USED))

    assert await subagents.run(parent, task()) == "Three files."

    started, ended, paid, aside = after(list(parent.session.events), before)
    assert isinstance(started, SubagentStartedEvent)
    assert isinstance(ended, SubagentEndedEvent)
    assert ended.session_id == started.session_id
    assert isinstance(paid, SpentElsewhereEvent)
    assert (paid.purpose, paid.unpriced) == ("subagent", ())
    assert [(money.currency, money.amount) for money in paid.amounts] == [
        ("CNY", pytest.approx(CHILD_CNY))
    ]
    assert aside == AsideEvent(purpose="subagent", usage=CHILD_USED)
    # The child's tokens cost yuan, once; the dollars are the parent's own request alone.
    spending = harness.ctx.use(SPENDING)
    assert spending.of(parent.session).money == {
        "USD": pytest.approx(PARENT_USD),
        "CNY": pytest.approx(CHILD_CNY),
    }
    assert spending.of(parent.session).unpriced == []
    assert USAGE.of(parent.session).usage == PARENT_USED + CHILD_USED


async def test_the_conversation_counts_its_subagent_once_and_the_subagent_its_turns(
    harness: Harness, tmp_path: Path
) -> None:
    await harness.ctx.plugin(columbina.prices, {"home": str(priced_home(tmp_path))})
    subagents = await with_subagents(harness, tmp_path)
    parent = await parent_that_spent(harness)
    harness.model.add(Reply(text="Three files.", usage=CHILD_USED))
    await subagents.run(parent, task())
    (started,) = (
        event.data
        for event in parent.session.events
        if isinstance(event.data, SubagentStartedEvent)
    )
    child = harness.sessions.read(harness.cwd, started.session_id)
    prices = harness.ctx.use(SPENDING).prices

    tally = counted(
        [(0, list(parent.session.events)), (child.header.delegation_depth, child.events)],
        since_ms=0,
        prices=prices,
    )

    assert (tally.sessions, tally.subagent_sessions) == (1, 1)
    assert dict(tally.subagent_turns) == {"completed": 1}
    assert tally.spent.money == {"USD": pytest.approx(PARENT_USD), "CNY": pytest.approx(CHILD_CNY)}
    # The parent's log says what its child's log says, no more and no less.
    assert spent(child.events, prices).money == {"CNY": pytest.approx(CHILD_CNY)}


async def test_a_subagent_whose_model_has_no_price_is_named_and_costs_the_parent_nothing(
    harness: Harness, tmp_path: Path
) -> None:
    await harness.ctx.plugin(columbina.prices, {"home": str(priced_home(tmp_path))})
    subagents = await with_subagents(harness, tmp_path, model="unknown-model")
    parent = await parent_that_spent(harness)
    harness.model.add(Reply(text="Three files.", usage=CHILD_USED))

    await subagents.run(parent, task())

    paid = [e.data for e in parent.session.events if isinstance(e.data, SpentElsewhereEvent)]
    assert paid == [
        SpentElsewhereEvent(purpose="subagent", amounts=(), unpriced=("scripted/unknown-model",))
    ]
    spending = harness.ctx.use(SPENDING).of(parent.session)
    assert spending.money == {"USD": pytest.approx(PARENT_USD)}
    assert spending.unpriced == ["scripted/unknown-model"]


async def test_prices_that_come_after_the_subagents_still_price_them(
    harness: Harness, tmp_path: Path
) -> None:
    subagents = await with_subagents(harness, tmp_path)
    await harness.ctx.plugin(columbina.prices, {"home": str(priced_home(tmp_path))})
    parent = await parent_that_spent(harness)
    harness.model.add(Reply(text="Three files.", usage=CHILD_USED))

    await subagents.run(parent, task())

    assert harness.ctx.use(SPENDING).of(parent.session).money == {
        "USD": pytest.approx(PARENT_USD),
        "CNY": pytest.approx(CHILD_CNY),
    }


async def test_without_prices_a_subagent_leaves_its_tokens_alone(
    harness: Harness, tmp_path: Path
) -> None:
    subagents = await with_subagents(harness, tmp_path)
    parent = await parent_that_spent(harness)
    before = len(parent.session.events)
    harness.model.add(Reply(text="Three files.", usage=CHILD_USED))

    await subagents.run(parent, task())

    assert [type(data) for data in after(list(parent.session.events), before)] == [
        SubagentStartedEvent,
        SubagentEndedEvent,
        AsideEvent,
    ]


class _Elsewhere:
    """A subagent that runs in no agent of this process: nothing here holds its log."""

    session_id = "far-away"

    async def ended(self) -> Outcome:
        return Outcome(reason="completed", detail=None, text="Done.", steps=1, usage=CHILD_USED)

    def stop(self, cause: str) -> None:
        raise AssertionError("nothing stops it here")

    async def close(self) -> None:
        return None


class _Far:
    async def start(self, parent: Agent, order: Order) -> _Elsewhere:
        return _Elsewhere()


async def test_a_subagent_whose_log_is_not_here_is_priced_as_before_by_its_parent(
    harness: Harness, tmp_path: Path
) -> None:
    await harness.ctx.plugin(columbina.prices, {"home": str(priced_home(tmp_path))})
    await harness.ctx.plugin(columbina.subagents, {"provider": "far"})
    subagents = harness.ctx.use(SUBAGENTS)
    subagents.providers.add(harness.ctx, "far", _Far())
    parent = await parent_that_spent(harness)
    before = len(parent.session.events)

    assert await subagents.run(parent, task(kind=None)) == "Done."

    assert [type(data) for data in after(list(parent.session.events), before)] == [
        SubagentStartedEvent,
        SubagentEndedEvent,
        AsideEvent,
    ]
    assert harness.ctx.use(SPENDING).of(parent.session).money == {
        "USD": pytest.approx(PARENT_USD + CHILD_AT_THE_PARENTS_PRICE)
    }


# Logs written before this round


def _log(*happened: EventData) -> list[SessionEvent[EventData]]:
    return [SessionEvent(seq, 1_800_000_000_000 + seq, data) for seq, data in enumerate(happened)]


def _header(model: str) -> RequestHeaderEvent:
    return RequestHeaderEvent(config=CallConfig(provider="scripted", model=model), tools=())


def _replied(usage: Usage) -> AssistantMessageEvent:
    return AssistantMessageEvent(
        message=AssistantMessage(content=()), usage=usage, finish_reason="stop"
    )


def test_a_log_from_before_prices_its_subagent_by_the_parents_model_and_counts_it_once(
    tmp_path: Path,
) -> None:
    prices = Prices.load(priced_home(tmp_path))
    parent = _log(
        _header("script"),
        TurnStartEvent(turn=1),
        _replied(PARENT_USED),
        AsideEvent(purpose="subagent", usage=CHILD_USED),
        TurnEndEvent(turn=1, reason="completed"),
    )
    child = _log(
        _header("small-model"),
        TurnStartEvent(turn=1),
        _replied(CHILD_USED),
        TurnEndEvent(turn=1, reason="completed"),
    )

    as_before = {"USD": pytest.approx(PARENT_USD + CHILD_AT_THE_PARENTS_PRICE)}
    assert spent(parent, prices).money == as_before
    tally = counted([(0, parent), (1, child)], since_ms=0, prices=prices)
    assert tally.spent.money == as_before
    assert dict(tally.subagent_turns) == {"completed": 1}


def test_a_log_that_mixes_asides_with_and_without_their_money_prices_each_as_written(
    tmp_path: Path,
) -> None:
    prices = Prices.load(priced_home(tmp_path))
    log = _log(
        _header("script"),
        AsideEvent(purpose="subagent", usage=CHILD_USED),
        SpentElsewhereEvent(purpose="subagent", amounts=(Money(currency="CNY", amount=CHILD_CNY),)),
        AsideEvent(purpose="subagent", usage=CHILD_USED),
        AsideEvent(purpose="subagent", usage=CHILD_USED),
    )

    assert spent(log, prices).money == {
        "USD": pytest.approx(2 * CHILD_AT_THE_PARENTS_PRICE),
        "CNY": pytest.approx(CHILD_CNY),
    }


# The composition of a program


async def test_a_program_that_loads_the_prices_before_the_sessions_prices_its_subagents(
    ctx: Context, tmp_path: Path
) -> None:
    # As in the bundles: prices stands before the agent and the subagents, and needs the
    # sessions, which come later here; it loads once they are there.
    prices = ctx.plugin(columbina.prices, {"home": str(priced_home(tmp_path))})
    await ctx.plugin(columbina.session, {"root": tmp_path / "sessions"})
    await prices
    await ctx.plugin(columbina.llm, {"idle_timeout_seconds": 5})
    await ctx.plugin(columbina.tools)
    await ctx.plugin(columbina.agent)
    await ctx.plugin(columbina.agent_loop)
    model = Scripted()
    ctx.use(LLM).adapters.add(ctx, "scripted", model)
    kinds = tmp_path / "kinds"
    a_kind(kinds, "counter", "small-model")
    await ctx.plugin(columbina.subagents, {"home": kinds})
    await ctx.plugin(columbina.subagents.spawn)
    work = tmp_path / "work"
    work.mkdir()
    program = Harness(ctx, ctx.use(AGENTS), ctx.use(SESSIONS), ctx.use(TOOLS), model, work)
    parent = await program.agent()
    model.add(Reply(text="Three files.", usage=CHILD_USED))

    await ctx.use(SUBAGENTS).run(parent, task())

    assert ctx.use(SESSIONS).kinds.get(SpentElsewhereEvent.event_type) is SpentElsewhereEvent
    assert ctx.use(SPENDING).of(parent.session).money == {"CNY": pytest.approx(CHILD_CNY)}


# A subagent whose end nobody saw, and one whose parent had ended


LATE = Usage(output_tokens=100)
"""What a request of a subagent cost that ended while the subagent was being closed."""
LATE_CNY = 100 * 20 / 1_000_000


class _Unseen:
    """A subagent of this process whose end nobody sees: asking fails, or is never answered."""

    def __init__(self, inner: Child, how: str, closing: Callable[[str], None]) -> None:
        self.inner = inner
        self.how = how
        self.closing = closing
        self.reached = asyncio.Event()

    @property
    def session_id(self) -> str:
        return self.inner.session_id

    async def ended(self) -> Outcome:
        await self.inner.ended()
        self.reached.set()
        if self.how == "hangs":
            await asyncio.Event().wait()
        raise RuntimeError("how it ended cannot be read")

    def stop(self, cause: CancelCause) -> None:
        self.inner.stop(cause)

    async def close(self) -> None:
        self.closing(self.session_id)
        await self.inner.close()


class _Unseeing:
    """Starts subagents of this process, the first few of which nobody sees end."""

    def __init__(self, spawn: Provider, *hows: str) -> None:
        self.spawn = spawn
        self.hows = list(hows)
        self.closing: Callable[[str], None] = self.nothing
        self.children: list[_Unseen] = []
        self.started = asyncio.Event()

    def nothing(self, session_id: str) -> None:
        return None

    async def start(self, parent: Agent, order: Order) -> Child:
        child = await self.spawn.start(parent, order)
        if not self.hows:
            return child
        unseen = _Unseen(child, self.hows.pop(0), self.closing)
        self.children.append(unseen)
        self.started.set()
        return unseen


async def unseeing(harness: Harness, tmp_path: Path, *hows: str) -> tuple[Subagents, _Unseeing]:
    kinds = tmp_path / "kinds"
    a_kind(kinds, "counter", "small-model")
    await harness.ctx.plugin(columbina.subagents, {"home": kinds, "provider": "unseeing"})
    await harness.ctx.plugin(columbina.subagents.spawn)
    subagents = harness.ctx.use(SUBAGENTS)
    spawn = subagents.providers.get("spawn")
    assert spawn is not None
    provider = _Unseeing(spawn, *hows)
    subagents.providers.add(harness.ctx, "unseeing", provider)
    return subagents, provider


def started_in(parent: Agent) -> SubagentStartedEvent:
    (started,) = (
        event.data
        for event in parent.session.events
        if isinstance(event.data, SubagentStartedEvent)
    )
    return started


def money_once(harness: Harness, parent: Agent) -> dict[str, float]:
    """What the stored logs of a parent and its subagent cost, as the stats count it."""
    child = harness.sessions.read(harness.cwd, started_in(parent).session_id)
    tally = counted(
        [(0, list(parent.session.events)), (child.header.delegation_depth, child.events)],
        since_ms=0,
        prices=harness.ctx.use(SPENDING).prices,
    )
    return tally.spent.money


def charged(paid: EventData) -> list[tuple[str, float]]:
    assert isinstance(paid, SpentElsewhereEvent)
    assert (paid.purpose, paid.unpriced) == ("subagent", ())
    return [(money.currency, money.amount) for money in paid.amounts]


async def test_a_subagent_whose_end_cannot_be_read_is_priced_by_its_log_and_the_next_as_ever(
    harness: Harness, tmp_path: Path
) -> None:
    await harness.ctx.plugin(columbina.prices, {"home": str(priced_home(tmp_path))})
    subagents, _ = await unseeing(harness, tmp_path, "fails")
    parent = await parent_that_spent(harness)
    before = len(parent.session.events)
    harness.model.add(Reply(text="Three files.", usage=CHILD_USED))

    with pytest.raises(RuntimeError, match="how it ended cannot be read"):
        await subagents.run(parent, task())

    started, ended, paid, aside = after(list(parent.session.events), before)
    assert isinstance(started, SubagentStartedEvent)
    assert ended == SubagentEndedEvent(
        call_id="call-1", session_id=started.session_id, reason="unknown", detail=None, steps=0
    )
    assert charged(paid) == [("CNY", pytest.approx(CHILD_CNY))]
    assert aside == AsideEvent(purpose="subagent", usage=CHILD_USED)
    both = {"USD": pytest.approx(PARENT_USD), "CNY": pytest.approx(CHILD_CNY)}
    assert money_once(harness, parent) == both

    # The next subagent is priced as ever: nothing is left over that would swallow its aside.
    middle = len(parent.session.events)
    harness.model.add(Reply(text="Two files.", usage=CHILD_USED))
    assert await subagents.run(parent, task()) == "Two files."

    assert [type(data) for data in after(list(parent.session.events), middle)] == [
        SubagentStartedEvent,
        SubagentEndedEvent,
        SpentElsewhereEvent,
        AsideEvent,
    ]
    assert harness.ctx.use(SPENDING).of(parent.session).money == {
        "USD": pytest.approx(PARENT_USD),
        "CNY": pytest.approx(2 * CHILD_CNY),
    }


async def test_a_subagent_that_is_given_up_is_priced_once_nothing_more_is_written_into_it(
    harness: Harness, tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    monkeypatch.setattr(columbina.subagents, "STOP_SECONDS", 0.05)
    await harness.ctx.plugin(columbina.prices, {"home": str(priced_home(tmp_path))})
    subagents, provider = await unseeing(harness, tmp_path, "hangs")

    def late(session_id: str) -> None:
        # A request of its own subagent, say, is written down while it is being closed.
        harness.agents.live[session_id].session.append(AsideEvent(purpose="summary", usage=LATE))

    provider.closing = late
    parent = await parent_that_spent(harness)
    before = len(parent.session.events)
    harness.model.add(Reply(text="Three files.", usage=CHILD_USED))

    run = asyncio.ensure_future(subagents.run(parent, task()))
    await asyncio.wait_for(provider.started.wait(), timeout=5)
    (child,) = provider.children
    await asyncio.wait_for(child.reached.wait(), timeout=5)
    run.cancel()
    with pytest.raises(asyncio.CancelledError):
        await asyncio.wait_for(run, timeout=5)

    _, ended, paid, aside = after(list(parent.session.events), before)
    assert isinstance(ended, SubagentEndedEvent)
    assert ended.reason == "unknown"
    assert charged(paid) == [("CNY", pytest.approx(CHILD_CNY + LATE_CNY))]
    assert aside == AsideEvent(purpose="subagent", usage=CHILD_USED + LATE)
    assert money_once(harness, parent) == {
        "USD": pytest.approx(PARENT_USD),
        "CNY": pytest.approx(CHILD_CNY + LATE_CNY),
    }


async def test_a_subagent_whose_parent_has_ended_is_said_to_be_counted_nowhere(
    harness: Harness, tmp_path: Path, caplog: pytest.LogCaptureFixture
) -> None:
    await harness.ctx.plugin(columbina.prices, {"home": str(priced_home(tmp_path))})
    subagents = await with_subagents(harness, tmp_path)
    parent = await parent_that_spent(harness)
    before = len(parent.session.events)
    harness.model.add(Reply(text="Three files.", usage=CHILD_USED, hold=True))

    run = asyncio.ensure_future(subagents.run(parent, task()))
    await asyncio.wait_for(harness.model.held(), timeout=5)
    parent.session.close()
    harness.model.release()
    with caplog.at_level(logging.WARNING, logger="columbina.subagents"):
        assert await asyncio.wait_for(run, timeout=5) == "Three files."

    # Nothing breaks, and the money that no log counts is not lost without a word.
    started = started_in(parent)
    assert after(list(parent.session.events), before) == [started]
    assert f"what the subagent {started.session_id} cost is counted nowhere" in caplog.text
