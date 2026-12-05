"""The current user task, its keyword and the ceilings named in its message."""

from __future__ import annotations

import re
from dataclasses import dataclass
from decimal import Decimal, localcontext

from columbina.agent.inbox import INBOX
from columbina.data import Data
from columbina.prices import Money
from columbina.session import (
    AsideEvent,
    AssistantAttemptEvent,
    AssistantMessageEvent,
    EventData,
    Projection,
    Session,
    SessionEvent,
    TurnEndEvent,
    TurnStartEvent,
    UserMessageEvent,
)

from .events import WorkflowEndedEvent

_BEFORE = r"(?<![A-Za-z0-9_.+])"
_AFTER = r"(?![A-Za-z0-9_])"
KEYWORD = re.compile(r"(?<![A-Za-z0-9_])ultracode(?![A-Za-z0-9_])", re.IGNORECASE)
TOKENS = re.compile(
    _BEFORE + r"\+(\d+(?:\.\d+)?)\s?(?:(千万|百万|千|万|亿|k|m)(?:\s?tokens?)?|tokens?)" + _AFTER,
    re.IGNORECASE,
)
MONEY = re.compile(
    _BEFORE
    + r"\+(?:(US\$|\$|¥|￥|€)\s?(\d+(?:\.\d+)?)|(\d+(?:\.\d+)?)\s?(美元|元|usd|cny|rmb|eur))"
    + _AFTER,
    re.IGNORECASE,
)
UNITS = {
    "k": 1000,
    "m": 1_000_000,
    "千": 1000,
    "万": 10_000,
    "百万": 1_000_000,
    "千万": 10_000_000,
    "亿": 100_000_000,
}
CURRENCIES = {
    "us$": "USD",
    "$": "USD",
    "usd": "USD",
    "美元": "USD",
    "¥": "CNY",
    "￥": "CNY",
    "元": "CNY",
    "cny": "CNY",
    "rmb": "CNY",
    "€": "EUR",
    "eur": "EUR",
}


@dataclass(frozen=True, slots=True)
class Directives:
    """The keyword, last token target and last cap of each named currency."""

    ultracode: bool
    tokens: int | None
    caps: tuple[Money, ...]


def directives(text: str) -> Directives:
    """Read ASCII-bounded directives, including those touching Chinese words.

    Without regard to case, ``re`` matches the long s (U+017F) where an s stands and the Kelvin
    sign (U+212A) where a k does. ``str.lower`` keeps the long s, and a unit or currency matched
    with it would be found in no table; ``str.casefold`` makes each the letter it stands for.
    """
    tokens: int | None = None
    for match in TOKENS.finditer(text):
        number, unit = match.groups()
        with localcontext() as context:
            context.prec = len(number) + 10
            tokens = int(Decimal(number) * UNITS.get((unit or "").casefold(), 1))
    caps: dict[str, Money] = {}
    for match in MONEY.finditer(text):
        prefix, first, second, suffix = match.groups()
        currency = CURRENCIES[(prefix or suffix).casefold()]
        caps[currency] = Money(currency=currency, amount=float(first or second))
    return Directives(KEYWORD.search(text) is not None, tokens, tuple(caps.values()))


class TaskState(Data):
    """What the current original user request named and has spent in output tokens."""

    begun_at: int = -1
    request: str = ""
    ultracode: bool = False
    tokens: int | None = None
    caps: tuple[Money, ...] = ()
    output: int = 0
    runs: int = 0


def _fold(state: TaskState, event: SessionEvent[EventData]) -> TaskState:
    data = event.data
    if isinstance(data, UserMessageEvent) and data.source == "user":
        text = "\n".join(block.text for block in data.message.content)
        named = directives(text)
        return TaskState(
            begun_at=event.seq,
            request=text if len(text) <= 20_000 else text[:19_999] + "…",
            ultracode=named.ultracode,
            tokens=named.tokens,
            caps=named.caps,
        )
    if state.begun_at < 0:
        return state
    if isinstance(data, AssistantMessageEvent | AssistantAttemptEvent | AsideEvent):
        if isinstance(data, AsideEvent) and data.purpose == "workflow":
            return state
        return state.model_copy(update={"output": state.output + data.usage.output_tokens})
    if isinstance(data, WorkflowEndedEvent):
        return state.model_copy(update={"runs": state.runs + data.usage.output_tokens})
    return state


TASK = Projection("workflow-task", TaskState(), _fold)
"""The task starts only at user input, never at steering or workflow followups."""


def pending_task(session: Session) -> str | None:
    """Read the first queued next-turn input, only if it came from the person."""
    waiting = INBOX.of(session).next_turn
    if waiting and waiting[0].source == "user":
        return "\n".join(block.text for block in waiting[0].message.content)
    return None


def keyword_on(session: Session) -> bool:
    """Use pending input only before this turn claims any user-role input."""
    for event in reversed(session.events):
        if isinstance(event.data, TurnEndEvent | TurnStartEvent):
            break
        if isinstance(event.data, UserMessageEvent):
            return TASK.of(session).ultracode
    pending = pending_task(session)
    return TASK.of(session).ultracode if pending is None else KEYWORD.search(pending) is not None
