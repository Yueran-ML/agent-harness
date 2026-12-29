"""Immutable snapshots shared by the kernel, protocol and desktop."""

from __future__ import annotations

from dataclasses import asdict, dataclass
from typing import TYPE_CHECKING, cast

from pydantic import JsonValue

from .types import AgentState, HeldWhy, RunStatus

if TYPE_CHECKING:
    from clavilux.llm import Usage
    from clavilux.prices import Money

    from .records import RunRecord


@dataclass(frozen=True, slots=True)
class Counts:
    """Agent counts by displayed state; starting belongs to running."""

    queued: int = 0
    running: int = 0
    waiting: int = 0
    held: int = 0
    done: int = 0
    failed: int = 0
    skipped: int = 0
    stopped: int = 0
    cached: int = 0
    interrupted: int = 0


@dataclass(frozen=True, slots=True)
class PhaseView:
    """Progress of a declared or dynamically named phase."""

    title: str
    detail: str
    total: int
    done: int
    running: int
    failed: int
    queued: int
    stopped: int = 0
    interrupted: int = 0


@dataclass(frozen=True, slots=True)
class HeldView:
    """A hold with provider details and a possible reset time."""

    why: HeldWhy
    service: str | None
    said: str
    resets_at: int | None
    code: str | None


@dataclass(frozen=True, slots=True)
class BudgetView:
    """The deterministic script budget, distinct from live spending ceilings."""

    total: int | None
    spent: int


@dataclass(frozen=True, slots=True)
class FallbackView:
    """Token allowances for unpriced or uncapped-currency usage."""

    limit: int
    chain_used: int
    task_used: int
    unknown: bool


@dataclass(frozen=True, slots=True)
class RunSummary:
    """One complete run snapshot, including durable chain and task totals."""

    run_id: str
    session_id: str
    call_id: str | None
    name: str
    description: str
    status: RunStatus
    held: HeldView | None
    detail: str | None
    started_at: int
    ended_at: int | None
    phases: tuple[PhaseView, ...]
    counts: Counts
    agents: int
    usage: Usage
    spent: tuple[Money, ...]
    unpriced: tuple[str, ...]
    caps: tuple[Money, ...]
    chain_spent: tuple[Money, ...]
    task_spent: tuple[Money, ...]
    task_caps: tuple[Money, ...]
    fallback: FallbackView
    budget: BudgetView
    log: tuple[str, ...]
    here: bool
    resumed_from: str | None
    resumed_by: str | None
    script: str
    archived: bool = False
    cause: str | None = None

    def to_json(self) -> dict[str, JsonValue]:
        """Use currency maps and JSON arrays, preserving every protocol field."""
        result = asdict(self)
        result["usage"] = self.usage.model_dump(mode="json")
        for key in ("spent", "caps", "chain_spent", "task_spent", "task_caps"):
            result[key] = {money.currency: money.amount for money in result[key]}
        result["phases"] = list(result["phases"])
        result["unpriced"] = list(self.unpriced)
        result["log"] = list(self.log)
        return cast(dict[str, JsonValue], result)


@dataclass(frozen=True, slots=True)
class AgentRow:
    """Progress of a single scheduled agent, independent of its live session."""

    key: str
    index: int
    label: str
    phase: str | None
    state: AgentState
    model: str | None
    session_id: str | None
    cwd: str | None
    worktree: str | None
    steps: int
    calls: int
    tool: str | None
    doing: str | None
    queued_at: int
    started_at: int | None
    ended_at: int | None
    usage: Usage
    spent: tuple[Money, ...]
    result: str | None
    why: str | None

    def to_json(self) -> dict[str, JsonValue]:
        """Make the exact agent-row protocol shape."""
        result = asdict(self)
        result["usage"] = self.usage.model_dump(mode="json")
        result["spent"] = {money.currency: money.amount for money in self.spent}
        return cast(dict[str, JsonValue], result)


def summary_of(record: RunRecord, *, here: bool) -> RunSummary:
    """Build a disk summary without mistaking in-flight usage for delivered script output."""
    from clavilux.prices import Money

    details = {phase.title: phase.detail for phase in record.phases}
    for row in record.agents:
        if row.phase is not None:
            details.setdefault(row.phase, "")
    if any(row.phase is None for row in record.agents):
        details.setdefault("Agents", "")
    phases: list[PhaseView] = []
    for title, detail in details.items():
        states = [row.state for row in record.agents if (row.phase or "Agents") == title]
        phases.append(
            PhaseView(
                title,
                detail,
                len(states),
                sum(state in {"done", "cached", "skipped"} for state in states),
                sum(state in {"starting", "running", "waiting", "held"} for state in states),
                states.count("failed"),
                states.count("queued"),
                states.count("stopped"),
                states.count("interrupted"),
            )
        )
    held = record.held
    return RunSummary(
        run_id=record.id,
        session_id=record.parent_session,
        call_id=record.call_id,
        name=record.name,
        description=record.description,
        status=record.status,
        held=None
        if held is None
        else HeldView(held.why, held.service, held.said, held.resets_at, held.code),
        detail=record.detail,
        cause=record.stop_cause,
        started_at=record.created_at if record.started_at is None else record.started_at,
        ended_at=record.ended_at,
        phases=tuple(phases),
        counts=Counts(**record.counts.model_dump()),
        agents=len(record.agents),
        usage=record.usage.runtime(),
        spent=tuple(Money(currency=k, amount=v) for k, v in record.money.items()),
        unpriced=record.unpriced,
        caps=tuple(Money(currency=k, amount=v) for k, v in record.caps.items()),
        chain_spent=tuple(Money(currency=k, amount=v) for k, v in record.chain_spent.items()),
        task_spent=tuple(Money(currency=k, amount=v) for k, v in record.task_spent.items()),
        task_caps=tuple(Money(currency=k, amount=v) for k, v in record.task_caps.items()),
        fallback=FallbackView(
            record.fallback_tokens,
            record.fallback.chain_used,
            record.fallback.task_used,
            record.fallback.unknown,
        ),
        budget=BudgetView(record.budget_total, record.spent0 + record.delivered_output),
        log=record.log_tail[-50:],
        here=here,
        resumed_from=record.resumed_from,
        resumed_by=record.resumed_by,
        archived=record.archived,
        script=record.script,
    )
