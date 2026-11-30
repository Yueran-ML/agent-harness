"""Only original user input establishes directives; queued turns cannot replace it early."""

import pytest

from columbina.agent.inbox import InboxItem, InboxSplicedEvent, enqueue
from columbina.kernel import Context
from columbina.llm import AssistantMessage, LlmFailure, TextBlock, Usage, UserMessage
from columbina.prices import Money
from columbina.session import (
    CORE_EVENTS,
    AsideEvent,
    AssistantAttemptEvent,
    AssistantMessageEvent,
    Session,
    TurnEndEvent,
    TurnStartEvent,
    UserMessageEvent,
)
from columbina.workflows.directives import (
    TASK,
    Directives,
    TaskState,
    directives,
    keyword_on,
    pending_task,
)
from columbina.workflows.events import WORKFLOW_EVENTS, WorkflowEndedEvent


def session(ctx: Context) -> Session:
    kinds = {kind.event_type: kind for kind in (*CORE_EVENTS, *WORKFLOW_EVENTS, InboxSplicedEvent)}
    return Session(ctx, "parent", kinds)


def said(text: str, source: str = "user") -> UserMessageEvent:
    return UserMessageEvent(message=UserMessage(content=(TextBlock(text=text),)), source=source)


def ended(output: int) -> WorkflowEndedEvent:
    return WorkflowEndedEvent(
        run_id="run",
        name="test",
        status="completed",
        detail=None,
        agents=1,
        done=1,
        failed=0,
        skipped=0,
        cached=0,
        duration_ms=1,
        usage=Usage(output_tokens=output),
        money=(),
        unpriced=(),
        result=None,
        kept=(),
    )


@pytest.mark.parametrize(
    ("text", "expected"),
    [
        ("+500k", 500_000),
        ("+2m tokens", 2_000_000),
        ("+1.5M", 1_500_000),
        ("+50万", 500_000),
        ("+3千", 3000),
        ("+5千万", 50_000_000),
        ("+500 tokens", 500),
        ("+2百万", 2_000_000),
        ("+1亿", 100_000_000),
        ("花+500k做", 500_000),
        ("+1.999 token", 1),
        ("+0.001k", 1),
        ("+1k +2k", 2000),
        ("+0 tokens", 0),
        ("+5", None),
        ("a+500k", None),
        ("+500kb", None),
        ("x.+500k", None),
        ("++500k", None),
        ("_+2k", None),
        ("+5ktokens_more", None),
        ("+1.5mores", None),
    ],
)
def test_token_examples_and_ascii_boundaries(text: str, expected: int | None) -> None:
    assert directives(text).tokens == expected


@pytest.mark.parametrize(
    ("text", "currency", "amount"),
    [
        ("+¥30", "CNY", 30),
        ("+￥30", "CNY", 30),
        ("+30元", "CNY", 30),
        ("+30 CNY", "CNY", 30),
        ("+$5", "USD", 5),
        ("+5 USD", "USD", 5),
        ("+5美元", "USD", 5),
        ("+US$2.50", "USD", 2.5),
        ("+€2", "EUR", 2),
        ("+2 eur", "EUR", 2),
        ("+4 rMb", "CNY", 4),
    ],
)
def test_money_examples(text: str, currency: str, amount: float) -> None:
    assert directives(text).caps == (Money(currency=currency, amount=amount),)


def test_last_currency_amount_wins_without_changing_first_named_order() -> None:
    assert directives("+€2 +$3 +¥4 +$5 +€6").caps == (
        Money(currency="EUR", amount=6),
        Money(currency="USD", amount=5),
        Money(currency="CNY", amount=4),
    )
    assert directives("a+$5 ++5USD +5usd_extra").caps == ()


@pytest.mark.parametrize(
    "text", ["ultracode", "能不能加ultracode的功能", "用ULTRACODE做", ".ultracode."]
)
def test_keyword_boundaries_accept_chinese(text: str) -> None:
    assert directives(text).ultracode


@pytest.mark.parametrize(
    "text", ["ultracodes", "my_ultracode", "ultracode1", "xultracode", "ordinary"]
)
def test_keyword_does_not_match_inside_an_ascii_identifier(text: str) -> None:
    assert not directives(text).ultracode


def test_large_decimal_token_counts_are_rounded_down_exactly() -> None:
    assert (
        directives("+123456789012345678901234567890.999 tokens").tokens
        == 123456789012345678901234567890
    )
    assert directives("") == Directives(False, None, ())


def test_task_projection_counts_attempts_and_asides_but_workflow_only_once(ctx: Context) -> None:
    log = session(ctx)
    log.append(AsideEvent(purpose="summary", usage=Usage(output_tokens=99)))
    assert TASK.of(log) == TaskState()
    log.append(said("用ultracode做 +500k +$3"))
    begun = TASK.of(log)
    assert begun.begun_at == 1
    assert begun.tokens == 500_000
    assert begun.caps == (Money(currency="USD", amount=3),)
    log.append(
        AssistantMessageEvent(
            message=AssistantMessage(content=()), usage=Usage(output_tokens=2), finish_reason="stop"
        )
    )
    log.append(
        AssistantAttemptEvent(
            message=AssistantMessage(content=()),
            usage=Usage(output_tokens=3),
            failure=LlmFailure(code="failed", message="failed"),
        )
    )
    log.append(AsideEvent(purpose="summary", usage=Usage(output_tokens=4)))
    log.append(ended(5))
    log.append(AsideEvent(purpose="workflow", usage=Usage(output_tokens=5)))
    log.append(said("+1 token", "steer"))
    log.append(said("ordinary", "workflow"))
    assert TASK.of(log).output == 9
    assert TASK.of(log).runs == 5
    assert TASK.of(log).tokens == 500_000
    assert begun.output == 0
    log.append(said("next"))
    assert TASK.of(log).output == TASK.of(log).runs == 0
    assert not TASK.of(log).ultracode
    assert TASK.of(log).tokens is None


def test_task_text_joins_blocks_and_cuts_only_the_display(ctx: Context) -> None:
    log = session(ctx)
    text = "x" * 20_000
    log.append(
        UserMessageEvent(
            message=UserMessage(content=(TextBlock(text=text), TextBlock(text="ultracode +1k")))
        )
    )
    task = TASK.of(log)
    assert task.request == "x" * 19_999 + "…"
    assert len(task.request) == 20_000
    assert task.ultracode
    assert task.tokens == 1000


def test_pending_task_is_the_first_next_turn_item_only(ctx: Context) -> None:
    log = session(ctx)
    assert pending_task(log) is None
    enqueue(log, "next-step", InboxItem(message=said("ultracode").message))
    assert pending_task(log) is None
    enqueue(log, "next-turn", InboxItem(message=said("workflow").message, source="workflow"))
    enqueue(log, "next-turn", InboxItem(message=said("ultracode").message))
    assert pending_task(log) is None
    log.append(InboxSplicedEvent(queue="next-turn", removed=1))
    assert pending_task(log) == "ultracode"


@pytest.mark.parametrize("source", ["user", "steer", "workflow"])
def test_current_turn_claim_blocks_a_queued_keyword_of_any_source(
    ctx: Context, source: str
) -> None:
    log = session(ctx)
    log.append(said("ordinary"))
    log.append(TurnEndEvent(turn=1, reason="completed"))
    enqueue(log, "next-turn", InboxItem(message=said("ultracode").message))
    assert keyword_on(log)
    log.append(TurnStartEvent(turn=2))
    assert keyword_on(log)
    log.append(said("current", source))
    assert not keyword_on(log)


def test_queued_ordinary_text_can_turn_off_keyword_only_before_input_is_claimed(
    ctx: Context,
) -> None:
    log = session(ctx)
    log.append(said("ultracode"))
    assert keyword_on(log)
    enqueue(log, "next-turn", InboxItem(message=said("ordinary").message))
    assert keyword_on(log)
    log.append(TurnEndEvent(turn=1, reason="completed"))
    assert not keyword_on(log)
    log.append(InboxSplicedEvent(queue="next-turn", removed=1))
    assert keyword_on(log)


def test_empty_session_has_no_keyword(ctx: Context) -> None:
    assert not keyword_on(session(ctx))
