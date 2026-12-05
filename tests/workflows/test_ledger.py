"""A run's new event identities use the model and price at the time they were written."""

from datetime import UTC, datetime
from typing import cast

import pytest

from columbina.kernel import Context
from columbina.llm import AssistantMessage, CallConfig, LlmFailure, Usage
from columbina.prices import Money, Price, Prices, SpentElsewhereEvent
from columbina.session import (
    CORE_EVENTS,
    AsideEvent,
    AssistantAttemptEvent,
    AssistantMessageEvent,
    Committed,
    EventData,
    RequestHeaderEvent,
    Session,
    SessionEvent,
    TurnStartEvent,
)
from columbina.workflows.ledger import Ledger, told_money


def log(ctx: Context, name: str = "child") -> Session:
    kinds = {kind.event_type: kind for kind in (*CORE_EVENTS, SpentElsewhereEvent)}
    return Session(ctx, name, kinds, clock=lambda: 0)


def header(model: str = "m", provider: str = "p") -> RequestHeaderEvent:
    return RequestHeaderEvent(config=CallConfig(provider=provider, model=model), tools=())


def reply(output: int = 1) -> AssistantMessageEvent:
    return AssistantMessageEvent(
        message=AssistantMessage(content=()),
        usage=Usage(output_tokens=output),
        finish_reason="stop",
    )


def hear(ledger: Ledger, session: Session, data: EventData) -> bool:
    event = session.append(data)
    return ledger.heard(Committed(session, event))


def prices() -> Prices:
    return Prices(
        known=(
            Price(provider="p", model="m", input=1, output=2),
            Price(provider="p", model="other", input=3, output=4, currency="CNY"),
        )
    )


def test_usage_and_money_are_per_key_and_run_delta(ctx: Context) -> None:
    ledger = Ledger(prices())
    first, second = log(ctx), log(ctx, "second")
    ledger.watch(first.id, "a")
    ledger.watch(second.id, "b")
    assert hear(ledger, first, header())
    assert hear(ledger, first, reply(1_000_000))
    assert hear(
        ledger,
        first,
        AssistantAttemptEvent(
            message=AssistantMessage(content=()),
            usage=Usage(output_tokens=500_000),
            failure=LlmFailure(code="failed", message="failed"),
        ),
    )
    assert hear(ledger, second, header("other"))
    assert hear(ledger, second, AsideEvent(purpose="summary", usage=Usage(input_tokens=1_000_000)))
    assert ledger.output == 1_500_000
    assert ledger.usage == Usage(input_tokens=1_000_000, output_tokens=1_500_000)
    assert ledger.money == {"USD": 3, "CNY": 3}
    assert ledger.of("a") == (
        Usage(output_tokens=1_500_000),
        (Money(currency="USD", amount=3),),
        (),
    )
    assert ledger.of("missing") == (Usage(), (), ())
    assert not ledger.heard(Committed(first, first.events[-1]))
    assert not hear(ledger, log(ctx, "unwatched"), reply(1_000_000))


def test_watch_is_idempotent_but_cannot_reassign_an_existing_session() -> None:
    ledger = Ledger(None)
    ledger.watch("s", "k", after=2)
    ledger.watch("s", "k", after=2)
    with pytest.raises(ValueError, match="key and starting cursor"):
        ledger.watch("s", "other", after=2)
    with pytest.raises(ValueError, match="key and starting cursor"):
        ledger.watch("s", "k", after=3)
    with pytest.raises(ValueError, match="cursor"):
        ledger.watch("bad", "k", after=-2)


def test_resume_uses_old_headers_but_not_old_usage(ctx: Context) -> None:
    session = log(ctx)
    session.append(header())
    session.append(reply(1_000_000))
    ledger = Ledger(prices())
    ledger.watch(session.id, "resumed", after=1)
    assert not ledger.heard(Committed(session, session.events[1]))
    assert hear(ledger, session, reply(2_000_000))
    assert ledger.output == 2_000_000
    assert ledger.money == {"USD": 4}
    assert ledger.heard(Committed(session, session.events[0]))
    assert not hear(ledger, session, TurnStartEvent(turn=1))


def test_event_time_is_used_for_deepseek_peak_prices(ctx: Context) -> None:
    session = log(ctx)
    ledger = Ledger(
        Prices(known=(Price(provider="deepseek", model="m", input=1, output=1, peak="deepseek"),))
    )
    ledger.watch(session.id, "key")
    hear(ledger, session, header(provider="deepseek"))
    for seq, hour in [(1, 1), (2, 12)]:
        timestamp = int(datetime(2026, 10, 26, hour, tzinfo=UTC).timestamp() * 1000)
        ledger.heard(Committed(session, SessionEvent(seq, timestamp, reply(1_000_000))))
    assert ledger.money == {"USD": 3}


@pytest.mark.parametrize("table", [None, Prices(known=())])
def test_unpriced_models_are_named_once_and_zero_usage_does_not_invent_a_cost(
    ctx: Context, table: Prices | None
) -> None:
    ledger = Ledger(table)
    session = log(ctx)
    ledger.watch(session.id, "key")
    hear(ledger, session, reply())
    hear(ledger, session, header())
    hear(ledger, session, reply())
    hear(ledger, session, reply())
    assert ledger.unpriced == ("unknown/unknown", "p/m")
    assert ledger.money == {}
    assert ledger.of("key")[2] == ledger.unpriced
    empty = Ledger(table)
    empty.watch(session.id, "key")
    assert empty.heard(Committed(session, SessionEvent(99, 0, reply(0))))
    assert empty.unpriced == ()


def test_parent_workflow_summary_is_not_charged_again(ctx: Context) -> None:
    ledger = Ledger(prices())
    session = log(ctx)
    ledger.watch(session.id, "key")
    hear(ledger, session, header())
    assert not hear(
        ledger,
        session,
        SpentElsewhereEvent(purpose="workflow", amounts=(Money(currency="USD", amount=20),)),
    )
    assert not hear(
        ledger, session, AsideEvent(purpose="workflow", usage=Usage(output_tokens=10_000_000))
    )
    assert ledger.usage == Usage()
    assert ledger.money == {}


def test_explicit_elsewhere_cost_prices_its_aside_once(ctx: Context) -> None:
    ledger = Ledger(prices())
    session = log(ctx)
    ledger.watch(session.id, "key")
    hear(ledger, session, header())
    hear(
        ledger,
        session,
        SpentElsewhereEvent(
            purpose="summary", amounts=(Money(currency="EUR", amount=5),), unpriced=("other/model",)
        ),
    )
    assert ledger.money == {"EUR": 5}
    hear(ledger, session, AsideEvent(purpose="summary", usage=Usage(output_tokens=1_000_000)))
    assert ledger.money == {"EUR": 5}
    assert ledger.unpriced == ("other/model",)
    assert ledger.output == 1_000_000


def test_caps_are_inclusive_in_the_callers_order_and_money_snapshots_do_not_change(
    ctx: Context,
) -> None:
    ledger = Ledger(prices())
    session = log(ctx)
    ledger.watch(session.id, "key")
    hear(ledger, session, header())
    before = ledger.money
    hear(ledger, session, reply(1_000_000))
    assert before == {}
    assert ledger.over({"CNY": 5, "USD": 2}) == ("USD", 2, 2)
    assert ledger.over({"USD": 3}) is None
    assert ledger.over({"EUR": 0}) == ("EUR", 0, 0)
    with pytest.raises(TypeError):
        cast(dict[str, float], ledger.money)["USD"] = 0
    assert told_money({"USD": 1.23, "CNY": 4.5}) == "¥4.50 + $1.23"
    assert told_money({"GBP": 2}) == "2.00 GBP"
    assert told_money({}) == ""


@pytest.mark.parametrize("replay_markers", [False, True])
def test_resume_between_spent_and_aside_never_reprices_the_previous_run(
    ctx: Context,
    replay_markers: bool,
) -> None:
    session = log(ctx)
    session.append(header())
    session.append(
        SpentElsewhereEvent(purpose="summary", amounts=(Money(currency="EUR", amount=3),))
    )
    ledger = Ledger(prices())
    ledger.watch(session.id, "key", after=1)
    if replay_markers:
        for event in session.events:
            ledger.heard(Committed(session, event))
    assert hear(
        ledger, session, AsideEvent(purpose="summary", usage=Usage(output_tokens=1_000_000))
    )
    assert ledger.usage == Usage(output_tokens=1_000_000)
    assert ledger.money == {}
    assert ledger.unpriced == ()


def test_replayed_old_aside_consumes_its_marker_before_the_next_aside(ctx: Context) -> None:
    session = log(ctx)
    session.append(header())
    session.append(
        SpentElsewhereEvent(purpose="summary", amounts=(Money(currency="EUR", amount=3),))
    )
    session.append(AsideEvent(purpose="summary", usage=Usage(output_tokens=1_000_000)))
    ledger = Ledger(prices())
    ledger.watch(session.id, "key", after=2)
    for event in session.events:
        ledger.heard(Committed(session, event))
    assert hear(
        ledger, session, AsideEvent(purpose="summary", usage=Usage(output_tokens=1_000_000))
    )
    assert ledger.money == {"USD": 2}


def test_replayed_aside_can_recover_its_marker_from_a_session_prefix(ctx: Context) -> None:
    session = log(ctx)
    session.append(header())
    session.append(
        SpentElsewhereEvent(purpose="summary", amounts=(Money(currency="EUR", amount=3),))
    )
    ledger = Ledger(prices())
    ledger.watch(session.id, "key", after=1)
    notification = Committed(
        session,
        SessionEvent(2, 0, AsideEvent(purpose="summary", usage=Usage(output_tokens=1_000_000))),
    )
    assert ledger.heard(notification)
    assert ledger.usage == Usage(output_tokens=1_000_000)
    assert ledger.money == {}
    assert not ledger.heard(notification)
    assert ledger.usage == Usage(output_tokens=1_000_000)
