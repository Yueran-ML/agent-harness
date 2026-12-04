"""Workflow session events and the kernel's live notifications and questions."""

from __future__ import annotations

from dataclasses import dataclass
from pathlib import Path
from typing import Literal

from columbina.approval import ApprovalRequest
from columbina.kernel import BailEvent, EmitEvent, SerialEvent
from columbina.llm import Usage
from columbina.prices import Money
from columbina.session import EventData

from .views import AgentRow, RunSummary


class WorkflowStartedEvent(EventData):
    """The parent has begun a workflow run."""

    event_type = "workflow/started"
    ignorable = True
    call_id: str | None
    run_id: str
    name: str
    description: str
    script: str
    resumed_from: str | None = None


class WorkflowEndedEvent(EventData):
    """The run has ended, with this run's usage delta and retained checkouts."""

    event_type = "workflow/ended"
    ignorable = True
    run_id: str
    name: str
    status: str
    detail: str | None
    agents: int
    done: int
    failed: int
    skipped: int
    cached: int
    duration_ms: int
    usage: Usage
    money: tuple[Money, ...]
    unpriced: tuple[str, ...]
    result: str | None
    kept: tuple[str, ...]


class WorkflowAgentEvent(EventData):
    """Identify an agent's workflow before its first request."""

    event_type = "workflow/agent"
    ignorable = True
    run_id: str
    key: str
    label: str
    phase: str | None


class WorkflowUsageEvent(EventData):
    """The next assistant message or attempt received a provider UsageChunk.

    The runner writes this once per request, before the assistant event, only in
    workflow-agent sessions. The consumer clears it on that event or a new step.
    An explicit zero is thus known after a crash, without changing older events.
    A marker without an assistant result does not settle an unfinished request.
    """

    event_type = "workflow/usage"
    ignorable = True


WORKFLOW_EVENTS: tuple[type[EventData], ...] = (
    WorkflowStartedEvent,
    WorkflowEndedEvent,
    WorkflowAgentEvent,
    WorkflowUsageEvent,
)


@dataclass(frozen=True, slots=True)
class RunUpdate:
    """A coalesced summary and its current rows."""

    summary: RunSummary
    rows: tuple[AgentRow, ...]


@dataclass(frozen=True, slots=True)
class RunEnded:
    """The final summary and the notice owed to the parent."""

    summary: RunSummary
    notice: str


@dataclass(frozen=True, slots=True)
class RunQuestion:
    """An agent's original approval request and its workflow context."""

    request: ApprovalRequest
    run_id: str
    run_name: str
    parent_session_id: str
    key: str
    label: str
    phase: str | None
    run_standing: str | None


@dataclass(frozen=True, slots=True)
class RunPlace:
    """Where a run would put its questions: the conversation that begins it, in its directory."""

    parent_session_id: str
    cwd: Path


RunAnswer = Literal["allowed-once", "allowed-for-run", "rejected"]
WORKFLOW_UPDATE: EmitEvent[RunUpdate] = EmitEvent("workflows/update")
WORKFLOW_ENDED: EmitEvent[RunEnded] = EmitEvent("workflows/ended")
WORKFLOW_ASK: SerialEvent[RunQuestion, RunAnswer] = SerialEvent("workflows/ask")
WORKFLOW_ASKABLE: BailEvent[RunPlace, bool] = BailEvent("workflows/askable")
"""Whether the questions of a run begun there reach a person: a frontend that puts the
questions of WORKFLOW_ASK to someone says True. Where none says so, nobody would be asked."""
