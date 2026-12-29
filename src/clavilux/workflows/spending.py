"""Durable task and resume-chain allowances, reconciled from request identities."""

from __future__ import annotations

import asyncio
import math
import os
import tempfile
import uuid
from collections.abc import Awaitable, Callable, Mapping, Sequence
from dataclasses import dataclass
from pathlib import Path
from types import MappingProxyType, TracebackType
from typing import TYPE_CHECKING, Self, TypeVar, cast

from pydantic import BaseModel, ConfigDict, Field, ValidationError, model_validator

from clavilux.files import synced
from clavilux.llm import Usage
from clavilux.prices import Money, SpentElsewhereEvent
from clavilux.session import (
    AsideEvent,
    AssistantAttemptEvent,
    AssistantMessageEvent,
    EventData,
    RequestHeaderEvent,
    SessionEvent,
    Sessions,
    StepStartEvent,
    UnreadableSessionError,
)
from clavilux.session.lock import FileLock, acquire

from .events import WorkflowUsageEvent
from .ledger import priced
from .types import Held

if TYPE_CHECKING:
    from clavilux.prices import Prices

_T = TypeVar("_T")
_BUSY = object()
# This is only retry pacing for a short OS transaction lock, not a deadline or a spending limit.
_LOCK_RETRY_SECONDS = 0.01


@dataclass(frozen=True, slots=True)
class SpendScope:
    """The original user task receiving new work and its unchanged resume chain."""

    parent_session_id: str
    task_seq: int
    chain_id: str


@dataclass(frozen=True, slots=True)
class SpendSnapshot:
    """An immutable cumulative total, with unknown usage explicitly distinguished."""

    money: Mapping[str, float]
    usage: Usage
    unpriced: tuple[str, ...]
    unknown: bool
    damaged: str | None = None

    def __post_init__(self) -> None:
        object.__setattr__(self, "money", MappingProxyType(dict(self.money)))


class SpendHeld(Exception):  # noqa: N818 - public contract names the held condition.
    """A durable allowance or unresolved request prevents another request."""

    def __init__(self, held: Held) -> None:
        self.held = held
        super().__init__(held.said)


class SpendPermit:
    """A request reservation released exactly once, including context-manager exits."""

    def __init__(self, release: Callable[[], Awaitable[None]]) -> None:
        self.allowance: tuple[SpendSnapshot, SpendSnapshot, tuple[int, int]] | None = None
        self._release = release
        self._lock = asyncio.Lock()
        self._released = False

    async def release(self) -> None:
        """Release once even if several request cleanup paths arrive together."""
        async with self._lock:
            if not self._released:
                self._released = True

                async def complete() -> None:
                    await self._release()

                cleanup = asyncio.create_task(complete())
                try:
                    await asyncio.shield(cleanup)
                except asyncio.CancelledError as cancelled:
                    try:
                        await _settled(cleanup)
                    except BaseException as error:
                        raise cancelled from error
                    raise

    async def __aenter__(self) -> Self:
        return self

    async def __aexit__(
        self,
        kind: type[BaseException] | None,
        error: BaseException | None,
        traceback: TracebackType | None,
    ) -> None:
        await self.release()


class _Disk(BaseModel):
    model_config = ConfigDict(frozen=True, extra="forbid")


class _Entry(_Disk):
    scope: SpendScope
    usage: Usage
    money: tuple[Money, ...] = ()
    unpriced: tuple[str, ...] = ()
    unknown: bool = False
    acknowledged: bool = Field(default=False, exclude_if=lambda value: not value)

    @model_validator(mode="after")
    def nonnegative(self) -> Self:
        if (
            min(
                self.usage.input_tokens,
                self.usage.output_tokens,
                self.usage.cache_read_tokens,
                self.usage.cache_write_tokens,
            )
            < 0
        ):
            raise ValueError("usage counters cannot be negative")
        if any(not math.isfinite(amount.amount) or amount.amount < 0 for amount in self.money):
            raise ValueError("spent amounts must be finite and nonnegative")
        return self


class _Mark(_Disk):
    owner: SpendScope
    cursor: int = -1


class _Gap(_Disk):
    scope: SpendScope
    sessions: tuple[str, ...]
    reason: str
    acknowledged: bool = Field(default=False, exclude_if=lambda value: not value)


class _State(_Disk):
    version: int = Field(default=1, ge=1, le=1)
    events: dict[str, dict[str, _Entry]] = Field(default_factory=dict)
    sessions: dict[str, _Mark] = Field(default_factory=dict)
    reservations: dict[str, SpendScope] = Field(default_factory=dict)
    gaps: dict[str, _Gap] = Field(default_factory=dict)
    # Exact event identities still matter when an old session is adopted by another task.
    compacted: dict[str, set[int]] = Field(default_factory=dict, exclude_if=lambda x: not x)

    def compact(self, session: str) -> None:
        """Fold settled charges only, retaining the original scope and fallback price basis."""
        entries = self.events.get(session)
        if not entries or len(entries) < 32:
            return
        heads: dict[tuple[SpendScope, str, tuple[str, ...]], str] = {}
        for seq, entry in tuple(entries.items()):
            # Paired asides carry zero amounts and can still gain currencies at reconciliation.
            if entry.unknown or len(entry.money) != 1 or entry.money[0].amount <= 0:
                continue
            amount = entry.money[0]
            key = (entry.scope, amount.currency, entry.unpriced)
            head = heads.setdefault(key, seq)
            if head == seq:
                continue
            earlier = entries[head]
            total = earlier.money[0].amount + amount.amount
            if not math.isfinite(total):
                continue
            entries[head] = earlier.model_copy(
                update={
                    "usage": earlier.usage + entry.usage,
                    "money": (Money(currency=amount.currency, amount=total),),
                }
            )
            self.compacted.setdefault(session, set()).add(int(seq))
            del entries[seq]


@dataclass(slots=True)
class _Lease:
    identity: str
    lock: FileLock


@dataclass(frozen=True, slots=True)
class _Read:
    session_id: str
    events: Sequence[SessionEvent[EventData]] | None
    reason: str = ""


def _held(said: str, code: str = "SPEND_HELD") -> SpendHeld:
    return SpendHeld(Held("spend", None, said, None, code))


def refused_before_generation(data: EventData) -> bool:
    """An explicit rejection before generation has no model output to account for."""
    return (
        isinstance(data, AssistantAttemptEvent)
        and not data.message.content
        and data.failure.status in {400, 401, 403, 404, 413, 422, 429}
    )


def _tokens(usage: Usage) -> int:
    return (
        usage.input_tokens
        + usage.output_tokens
        + usage.cache_read_tokens
        + usage.cache_write_tokens
    )


def _same_chain(left: SpendScope, right: SpendScope) -> bool:
    return left.chain_id == right.chain_id


def _same_task(left: SpendScope, right: SpendScope) -> bool:
    return left.parent_session_id == right.parent_session_id and left.task_seq == right.task_seq


def _totals(state: _State, scope: SpendScope, *, chain: bool) -> SpendSnapshot:
    matches = _same_chain if chain else _same_task
    usage = Usage()
    money: dict[str, float] = {}
    unpriced: dict[str, None] = {}
    damaged = None
    unknown = False
    for identity, gap in state.gaps.items():
        if not matches(gap.scope, scope):
            continue
        if identity.startswith("session:"):
            damaged = f"Cannot account for {identity}: {gap.reason}. Restore the log and resume."
            unknown = True
        elif not gap.acknowledged:
            unknown = True
    for entries in state.events.values():
        for entry in entries.values():
            if not matches(entry.scope, scope):
                continue
            usage += entry.usage
            unknown |= entry.unknown and not entry.acknowledged
            for amount in entry.money:
                money[amount.currency] = money.get(amount.currency, 0.0) + amount.amount
            unpriced.update(dict.fromkeys(entry.unpriced))
    return SpendSnapshot(money, usage, tuple(unpriced), unknown, damaged)


def _fallback(state: _State, scope: SpendScope, caps: Mapping[str, float], *, chain: bool) -> int:
    matches = _same_chain if chain else _same_task
    return sum(
        _tokens(entry.usage)
        for entries in state.events.values()
        for entry in entries.values()
        if matches(entry.scope, scope)
        and (entry.unpriced or not entry.money or any(m.currency not in caps for m in entry.money))
    )


def _fold(state: _State, scope: SpendScope, session_id: str, seq: int, entry: _Entry) -> None:
    if seq in state.compacted.get(session_id, ()):
        return
    entries = state.events.setdefault(session_id, {})
    before = entries.get(str(seq))
    if before is None:
        entries[str(seq)] = entry
    elif before.unknown and not entry.unknown:
        # A reconciled identity can gain known usage, but can never be reassigned to a new task.
        entries[str(seq)] = entry.model_copy(update={"scope": before.scope})
    mark = state.sessions.get(session_id)
    cursor = max(seq, -1 if mark is None else mark.cursor)
    owner = scope if mark is None or (before is None and seq >= mark.cursor) else mark.owner
    state.sessions[session_id] = _Mark(owner=owner, cursor=cursor)


async def _settled(task: asyncio.Task[_T]) -> _T:
    while True:
        try:
            return await asyncio.shield(task)
        except asyncio.CancelledError:
            if task.cancelled():
                raise


class TaskSpendStore:
    """Share durable event accounting across runs, processes, restarts and resume chains."""

    def __init__(self, home: Path) -> None:
        self._directory = home / "workflow-spending"
        self._binding: tuple[Sessions, Path, Prices | None] | None = None

    def bind_sessions(self, sessions: Sessions, cwd: Path, prices: Prices | None) -> None:
        """Bind the actual configured session route and prices before reconciliation."""
        self._binding = sessions, cwd, prices

    def _read_state(self) -> _State:
        try:
            return _State.model_validate_json((self._directory / "state.json").read_bytes())
        except FileNotFoundError:
            return _State()
        except (OSError, ValidationError) as error:
            raise _held(f"spending records cannot be read: {error}", "SPEND_UNKNOWN") from error

    def _write_state(self, state: _State) -> None:
        # A same-directory replace leaves either complete version after a process interruption.
        descriptor, name = tempfile.mkstemp(prefix="state-", suffix=".tmp", dir=self._directory)
        temporary = Path(name)
        try:
            with os.fdopen(descriptor, "w", encoding="utf-8", newline="\n") as file:
                file.write(state.model_dump_json())
                file.flush()
                synced(file.fileno())
            temporary.replace(self._directory / "state.json")
        finally:
            temporary.unlink(missing_ok=True)

    def _lease_path(self, identity: str) -> Path:
        # Lease names come from our UUIDs; reject a corrupt record trying to name another file.
        if len(identity) != 32 or any(char not in "0123456789abcdef" for char in identity):
            raise _held("a spending reservation has an invalid identity", "SPEND_UNKNOWN")
        return self._directory / (identity + ".lease")

    def _sweep(self, state: _State) -> None:
        for identity, scope in tuple(state.reservations.items()):
            lock = acquire(self._lease_path(identity))
            if lock is None:
                continue
            lock.release()
            del state.reservations[identity]
            sessions = tuple(sid for sid, mark in state.sessions.items() if mark.owner == scope)
            state.gaps["lease:" + identity] = _Gap(
                scope=scope,
                sessions=sessions,
                reason="a request owner ended before releasing its reservation",
            )
            self._lease_path(identity).unlink(missing_ok=True)

    def _attempt(self, operation: Callable[[_State], _T], read: bool = False) -> _T | object:
        self._directory.mkdir(parents=True, exist_ok=True)
        lock = acquire(self._directory / "lock")
        if lock is None:
            return _BUSY
        result: _T | None = None
        try:
            state = self._read_state()
            pending = len(state.reservations)
            self._sweep(state)
            changed = (
                not read
                or pending != len(state.reservations)
                or not (self._directory / "state.json").exists()
            )
            try:
                result = operation(state)
            except SpendHeld:
                if changed:
                    self._write_state(state)
                raise
            if changed:
                self._write_state(state)
            return result
        except BaseException:
            if isinstance(result, _Lease):
                result.lock.release()
                self._lease_path(result.identity).unlink(missing_ok=True)
            raise
        finally:
            lock.release()

    async def _operate(self, operation: Callable[[_State], _T], *, read: bool = False) -> _T:
        while True:
            task = asyncio.create_task(asyncio.to_thread(self._attempt, operation, read))
            try:
                result = await asyncio.shield(task)
            except asyncio.CancelledError as cancelled:
                try:
                    result = await _settled(task)
                except BaseException as error:
                    raise cancelled from error
                if isinstance(result, _Lease):
                    try:
                        await _settled(asyncio.create_task(self._release(result)))
                    except BaseException as error:
                        raise cancelled from error
                raise
            if result is not _BUSY:
                # The private sentinel is the only result outside the operation's type.
                return cast(_T, result)
            await asyncio.sleep(_LOCK_RETRY_SECONDS)

    async def fold(
        self,
        scope: SpendScope,
        session_id: str,
        seq: int,
        usage: Usage,
        money: tuple[Money, ...],
        unpriced: tuple[str, ...],
        unknown: bool,
    ) -> None:
        """Persist one event, or resolve its previously unknown usage exactly once.

        An aside priced by request/spent supplies zero amounts for those currencies,
        plus its unpriced models. The actual amounts stay on the request/spent identity;
        the zero amounts tell fallback accounting which of the aside's tokens are capped.
        """
        if type(seq) is not int or seq < 0 or not session_id:
            raise ValueError("an accounting identity needs a session and nonnegative sequence")
        entry = _Entry(scope=scope, usage=usage, money=money, unpriced=unpriced, unknown=unknown)

        def record(state: _State) -> None:
            _fold(state, scope, session_id, seq, entry)
            state.compact(session_id)

        await self._operate(record)

    async def allowance(
        self, scope: SpendScope, caps: Mapping[str, float], task_caps: Mapping[str, float]
    ) -> tuple[SpendSnapshot, SpendSnapshot, tuple[int, int]]:
        """Read expenditure and fallback allowances in one operation."""
        return await self._operate(
            lambda state: (
                _totals(state, scope, chain=True),
                _totals(state, scope, chain=False),
                (
                    _fallback(state, scope, caps, chain=True),
                    _fallback(state, scope, task_caps, chain=False),
                ),
            ),
            read=True,
        )

    async def snapshot(self, scope: SpendScope) -> tuple[SpendSnapshot, SpendSnapshot]:
        """Read cumulative chain and task totals under the same store lock."""
        return await self._operate(
            lambda state: (_totals(state, scope, chain=True), _totals(state, scope, chain=False)),
            read=True,
        )

    async def fallback_used(
        self,
        scope: SpendScope,
        caps: Mapping[str, float],
        task_caps: Mapping[str, float],
    ) -> tuple[int, int]:
        """Read fallback-only token totals without confusing them with all-model usage."""
        chain_caps, parent_caps = dict(caps), dict(task_caps)
        return await self._operate(
            lambda state: (
                _fallback(state, scope, chain_caps, chain=True),
                _fallback(state, scope, parent_caps, chain=False),
            ),
            read=True,
        )

    async def acknowledge(self, scope: SpendScope) -> None:
        """Accept only existing uncertain requests. Never waive unreadable logs or future gaps."""

        def accept(state: _State) -> None:
            # A dead request owner can leave no session log to reconcile. Its
            # reservation, unlike a damaged log, is one identifiable request.
            for identity, gap in state.gaps.items():
                if identity.startswith("lease:") and (
                    _same_chain(gap.scope, scope) or _same_task(gap.scope, scope)
                ):
                    state.gaps[identity] = gap.model_copy(update={"acknowledged": True})
            for entries in state.events.values():
                for seq, entry in entries.items():
                    if entry.unknown and (
                        _same_chain(entry.scope, scope) or _same_task(entry.scope, scope)
                    ):
                        entries[seq] = entry.model_copy(update={"acknowledged": True})

        await self._operate(accept)

    async def claim(
        self,
        scope: SpendScope,
        caps: Mapping[str, float],
        task_caps: Mapping[str, float],
        fallback_tokens: int,
    ) -> SpendPermit:
        """Atomically check both ceilings and reserve one live request until release."""
        if type(fallback_tokens) is not int or fallback_tokens < 0:
            raise ValueError("fallback_tokens must be a nonnegative integer")
        if any(not math.isfinite(cap) or cap < 0 for cap in (*caps.values(), *task_caps.values())):
            raise ValueError("spending caps must be finite and nonnegative")
        # Copy caller-owned policy before awaiting the shared transaction.
        chain_caps, parent_caps = dict(caps), dict(task_caps)

        snapshots: list[SpendSnapshot] = []
        tokens: list[int] = []

        def reserve(state: _State) -> _Lease:
            for name, ceiling, is_chain in (
                ("chain", chain_caps, True),
                ("task", parent_caps, False),
            ):
                total = _totals(state, scope, chain=is_chain)
                if total.damaged:
                    raise _held(total.damaged, "SPEND_RECORDS")
                if total.unknown:
                    raise _held(f"the {name} has unreconciled request usage", "SPEND_UNKNOWN")
                for currency, cap in ceiling.items():
                    spent = total.money.get(currency, 0.0)
                    if spent >= cap:
                        raise _held(f"the {name} {currency} ceiling is {cap:g}; {spent:g} spent")
                used = _fallback(state, scope, ceiling, chain=is_chain)
                snapshots.append(total)
                tokens.append(used)
                if used >= fallback_tokens:
                    raise _held(
                        f"the {name} fallback ceiling is {fallback_tokens} tokens; {used} used",
                        "SPEND_TOKENS",
                    )
            identity = uuid.uuid4().hex
            lock = acquire(self._lease_path(identity))
            if lock is None:
                raise _held("the request reservation could not be acquired", "SPEND_UNKNOWN")
            state.reservations[identity] = scope
            return _Lease(identity, lock)

        lease = await self._operate(reserve)
        permit = SpendPermit(lambda: self._release(lease))
        permit.allowance = snapshots[0], snapshots[1], (tokens[0], tokens[1])
        return permit

    async def _release(self, lease: _Lease) -> None:
        def remove(state: _State) -> None:
            state.reservations.pop(lease.identity, None)

        try:
            await self._operate(remove)
        finally:
            lease.lock.release()
            await asyncio.to_thread(self._lease_path(lease.identity).unlink, missing_ok=True)

    def _read_sessions(
        self,
        sessions: Sequence[str | tuple[str, Path]],
        binding: tuple[Sessions, Path, Prices | None] | None,
    ) -> list[_Read]:
        where: dict[str, Path | None] = {}
        for one in sessions:
            session_id, cwd = (one, None) if isinstance(one, str) else one
            where.setdefault(session_id, cwd)
        read: list[_Read] = []
        for session_id, cwd in where.items():
            if binding is None:
                read.append(_Read(session_id, None, "the session service is not bound"))
                continue
            service, bound, _ = binding
            try:
                events = service.read(bound if cwd is None else cwd, session_id).events
            except (OSError, UnreadableSessionError, ValueError) as error:
                read.append(_Read(session_id, None, str(error)))
            else:
                read.append(_Read(session_id, events))
        return read

    def _reconcile_one(
        self, state: _State, scope: SpendScope, read: _Read, prices: Prices | None
    ) -> bool:
        session_id = read.session_id
        mark = state.sessions.get(session_id, _Mark(owner=scope))
        state.sessions.setdefault(session_id, mark)
        if read.events is None:
            state.gaps["session:" + session_id] = _Gap(
                scope=mark.owner,
                sessions=(session_id,),
                reason=read.reason,
            )
            return False
        if len(read.events) <= mark.cursor:
            state.gaps["session:" + session_id] = _Gap(
                scope=mark.owner,
                sessions=(session_id,),
                reason="the session log lost recorded events",
            )
            return False
        model: tuple[str, str] | None = None
        elsewhere: dict[str, list[tuple[int, SpentElsewhereEvent]]] = {}
        waiting: int | None = None
        reported = False
        entries = state.events.get(session_id, {})
        for event in read.events:
            data = event.data
            if isinstance(data, RequestHeaderEvent):
                model = (data.config.provider, data.config.model)
            elif isinstance(data, StepStartEvent):
                if waiting is not None:
                    self._unfinished(state, mark.owner, session_id, waiting)
                waiting = event.seq
                reported = False
            elif isinstance(data, WorkflowUsageEvent):
                reported = True
            elif isinstance(data, SpentElsewhereEvent):
                if data.purpose != "workflow":
                    elsewhere.setdefault(data.purpose, []).append((event.seq, data))
                    _fold(
                        state,
                        mark.owner,
                        session_id,
                        event.seq,
                        _Entry(
                            scope=mark.owner,
                            usage=Usage(),
                            money=data.amounts,
                            unpriced=data.unpriced,
                            unknown=True,
                        ),
                    )
            elif isinstance(data, AssistantMessageEvent | AssistantAttemptEvent | AsideEvent):
                if isinstance(data, AsideEvent) and data.purpose == "workflow":
                    continue
                paired = isinstance(data, AsideEvent) and bool(elsewhere.get(data.purpose))
                if paired:
                    assert isinstance(data, AsideEvent)
                    override_seq, override = elsewhere[data.purpose].pop(0)
                    usage = data.usage
                    # The amount belongs to request/spent even when a crash split its
                    # online fold from this aside. Zero amounts retain the priced
                    # currencies of these tokens without charging the amount again.
                    money = tuple(Money(currency=m.currency, amount=0) for m in override.amounts)
                    unpriced = override.unpriced
                    _fold(
                        state,
                        mark.owner,
                        session_id,
                        override_seq,
                        _Entry(
                            scope=mark.owner,
                            usage=Usage(),
                            money=override.amounts,
                            unpriced=unpriced,
                            unknown=False,
                        ),
                    )
                else:
                    usage, money, unpriced = priced(event, model, prices)
                known = entries.get(str(event.seq))
                # The marker settles explicit zero even if the process crashed before
                # the online fold. It applies to one assistant request, never an aside.
                assistant = isinstance(data, AssistantMessageEvent | AssistantAttemptEvent)
                certain = (assistant and reported) or refused_before_generation(data)
                if assistant:
                    reported = False
                uncertain = _tokens(usage) == 0 and not certain and (known is None or known.unknown)
                _fold(
                    state,
                    mark.owner,
                    session_id,
                    event.seq,
                    _Entry(
                        scope=mark.owner,
                        usage=usage,
                        money=money,
                        unpriced=unpriced,
                        unknown=uncertain,
                    ),
                )
                if paired and event.seq not in state.compacted.get(session_id, ()):
                    saved = state.events[session_id][str(event.seq)]
                    currencies = {amount.currency for amount in saved.money}
                    state.events[session_id][str(event.seq)] = saved.model_copy(
                        update={
                            "money": saved.money
                            + tuple(
                                amount for amount in money if amount.currency not in currencies
                            ),
                            "unpriced": tuple(dict.fromkeys((*saved.unpriced, *unpriced))),
                        }
                    )
                if (
                    isinstance(data, AssistantMessageEvent | AssistantAttemptEvent)
                    and waiting is not None
                ):
                    _fold(
                        state,
                        mark.owner,
                        session_id,
                        waiting,
                        _Entry(scope=mark.owner, usage=Usage(), unknown=False),
                    )
                    waiting = None
        if waiting is not None:
            self._unfinished(state, mark.owner, session_id, waiting)
        state.compact(session_id)
        state.gaps.pop("session:" + session_id, None)
        state.sessions[session_id] = _Mark(owner=scope, cursor=len(read.events) - 1)
        return True

    def _unfinished(self, state: _State, scope: SpendScope, session_id: str, seq: int) -> None:
        _fold(state, scope, session_id, seq, _Entry(scope=scope, usage=Usage(), unknown=True))

    async def reconcile(
        self, scope: SpendScope, sessions: Sequence[str | tuple[str, Path]]
    ) -> None:
        """Rebuild unseen usage before adoption, retaining every identity's original owner.

        Each session is named by its id, and read under the bound working directory, or by its
        id and the working directory that it was kept under, such as the checkout of a worktree.
        """
        requested = tuple(sessions)
        while True:
            binding = self._binding
            read = await asyncio.to_thread(self._read_sessions, requested, binding)
            if self._binding is binding:
                break
        prices = None if binding is None else binding[2]

        def reconcile_all(state: _State) -> None:
            complete = {
                one.session_id for one in read if self._reconcile_one(state, scope, one, prices)
            }
            for identity, gap in tuple(state.gaps.items()):
                if (
                    identity.startswith("lease:")
                    and _same_chain(gap.scope, scope)
                    and complete
                    and set(gap.sessions) <= complete
                ):
                    del state.gaps[identity]

        await self._operate(reconcile_all)
