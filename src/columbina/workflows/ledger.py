"""Usage and event-time prices attributable to the new work of one workflow run."""

from __future__ import annotations

from collections.abc import Mapping
from dataclasses import dataclass, field
from types import MappingProxyType

from columbina.llm import Usage
from columbina.prices import Money, Prices, Spent, SpentElsewhereEvent
from columbina.session import (
    AsideEvent,
    AssistantAttemptEvent,
    AssistantMessageEvent,
    Committed,
    EventData,
    RequestHeaderEvent,
    SessionEvent,
)


@dataclass(slots=True)
class _Account:
    usage: Usage = field(default_factory=Usage)
    money: dict[str, float] = field(default_factory=dict[str, float])
    unpriced: dict[str, None] = field(default_factory=dict[str, None])

    def add(self, usage: Usage, money: tuple[Money, ...], unpriced: tuple[str, ...]) -> None:
        self.usage += usage
        for amount in money:
            self.money[amount.currency] = self.money.get(amount.currency, 0.0) + amount.amount
        self.unpriced.update(dict.fromkeys(unpriced))


@dataclass(slots=True)
class _Session:
    key: str
    after: int
    headers: dict[int, tuple[str, str]] = field(default_factory=dict[int, tuple[str, str]])
    seen: set[int] = field(default_factory=set[int])
    elsewhere: dict[str, list[SpentElsewhereEvent]] = field(
        default_factory=dict[str, list[SpentElsewhereEvent]]
    )


def priced(
    event: SessionEvent[EventData],
    model: tuple[str, str] | None,
    prices: Prices | None,
) -> tuple[Usage, tuple[Money, ...], tuple[str, ...]]:
    """Price one usage event at its own timestamp, never at the time of replay."""
    data = event.data
    assert isinstance(data, AssistantMessageEvent | AssistantAttemptEvent | AsideEvent)
    usage = data.usage
    if not any(
        (usage.input_tokens, usage.output_tokens, usage.cache_read_tokens, usage.cache_write_tokens)
    ):
        return usage, (), ()
    provider, name = model if model is not None else ("unknown", "unknown")
    price = None if prices is None or model is None else prices.of(provider, name)
    if price is None:
        return usage, (), (f"{provider}/{name}",)
    return usage, (Money(currency=price.currency, amount=price.of(usage, event.time)),), ()


class Ledger:
    """What the agents of one run have cost, kept up as their logs grow."""

    def __init__(self, prices: Prices | None) -> None:
        self._prices = prices
        self._sessions: dict[str, _Session] = {}
        self._keys: dict[str, _Account] = {}
        self._total = _Account()

    def watch(self, session_id: str, key: str, *, after: int = -1) -> None:
        """Track usage after a durable cursor, retaining older headers for pricing."""
        if after < -1:
            raise ValueError("a usage cursor cannot precede -1")
        previous = self._sessions.get(session_id)
        if previous is not None:
            if previous.key != key or previous.after != after:
                raise ValueError("a watched session already has its key and starting cursor")
            return
        self._sessions[session_id] = _Session(key, after)
        self._keys.setdefault(key, _Account())

    def heard(self, committed: Committed) -> bool:
        """Fold a new event identity once; old headers may still supply its model."""
        watched = self._sessions.get(committed.session.id)
        if watched is None:
            return False
        event = committed.event
        if event.seq in watched.seen:
            return False
        watched.seen.add(event.seq)
        data = event.data
        if isinstance(data, RequestHeaderEvent):
            watched.headers[event.seq] = (data.config.provider, data.config.model)
            return True
        # Workflow notifications summarize children already accounted under their own identities.
        if isinstance(data, SpentElsewhereEvent):
            if data.purpose == "workflow":
                return False
            watched.elsewhere.setdefault(data.purpose, []).append(data)
            if event.seq <= watched.after:
                return False
            self._keys[watched.key].add(Usage(), data.amounts, data.unpriced)
            self._total.add(Usage(), data.amounts, data.unpriced)
            return True
        if not isinstance(data, AssistantMessageEvent | AssistantAttemptEvent | AsideEvent):
            return False
        if isinstance(data, AsideEvent) and data.purpose == "workflow":
            return False
        if isinstance(data, AsideEvent) and not watched.elsewhere.get(data.purpose):
            # A resumed subscriber may start between request/spent and its token-only aside.
            pending: list[SpentElsewhereEvent] = []
            for earlier in committed.session.events:
                if earlier.seq >= event.seq:
                    break
                previous = earlier.data
                if isinstance(previous, SpentElsewhereEvent) and previous.purpose == data.purpose:
                    pending.append(previous)
                elif (
                    isinstance(previous, AsideEvent)
                    and previous.purpose == data.purpose
                    and pending
                ):
                    pending.pop(0)
            watched.elsewhere[data.purpose] = pending
        override = isinstance(data, AsideEvent) and bool(watched.elsewhere.get(data.purpose))
        if override:
            assert isinstance(data, AsideEvent)
            watched.elsewhere[data.purpose].pop(0)
        if event.seq <= watched.after:
            return False
        if override:
            entry = (data.usage, (), ())
        else:
            for earlier in committed.session.events:
                if earlier.seq >= event.seq:
                    break
                if isinstance(earlier.data, RequestHeaderEvent):
                    config = earlier.data.config
                    watched.headers[earlier.seq] = (config.provider, config.model)
            # Replayed headers can arrive before the live suffix; a later header must never
            # price an earlier usage event that a subscriber delivers again out of order.
            preceding = [seq for seq in watched.headers if seq < event.seq]
            model = watched.headers[max(preceding)] if preceding else None
            entry = priced(event, model, self._prices)
        self._keys[watched.key].add(*entry)
        self._total.add(*entry)
        return True

    @property
    def usage(self) -> Usage:
        """The four counters of this run's newly observed agent usage."""
        return self._total.usage

    @property
    def output(self) -> int:
        """This run's output-token delta."""
        return self.usage.output_tokens

    @property
    def money(self) -> Mapping[str, float]:
        """A read-only snapshot of the run's monetary delta."""
        return MappingProxyType(self._total.money.copy())

    @property
    def unpriced(self) -> tuple[str, ...]:
        """Models with usage but no price, in their first observed order."""
        return tuple(self._total.unpriced)

    def of(self, key: str) -> tuple[Usage, tuple[Money, ...], tuple[str, ...]]:
        """Read one agent key, including any of its resumed sessions."""
        account = self._keys.get(key, _Account())
        return (
            account.usage,
            tuple(Money(currency=k, amount=v) for k, v in account.money.items()),
            tuple(account.unpriced),
        )

    def over(self, caps: Mapping[str, float]) -> tuple[str, float, float] | None:
        """Find the first cap whose spent amount has reached its ceiling."""
        for currency, cap in caps.items():
            spent = self._total.money.get(currency, 0.0)
            if spent >= cap:
                return currency, spent, cap
        return None


def told_money(money: Mapping[str, float]) -> str:
    """Render a monetary total with the same currency signs as the prices plugin."""
    return Spent(money=dict(money)).told()
