"""Contracts between workflow runs, agent runners and their service."""

from __future__ import annotations

import asyncio
from collections.abc import Awaitable, Callable, Mapping
from dataclasses import dataclass
from pathlib import Path
from typing import TYPE_CHECKING, Literal, Protocol

from pydantic import JsonValue

if TYPE_CHECKING:
    from columbina.kernel import Context
    from columbina.llm import CallConfig, Usage
    from columbina.permissions import PolicyLease
    from columbina.prices import Money, Prices
    from columbina.sandbox import Mode
    from columbina.session import Session
    from columbina.subagents.types import SubagentType

    from .config import Config
    from .events import RunAnswer
    from .records import RunRecord, RunStore
    from .script import Script
    from .script.values import Limits
    from .spending import SpendPermit, TaskSpendStore
    from .views import AgentRow, RunSummary

RunStatus = Literal[
    "starting",
    "running",
    "paused",
    "held",
    "stopping",
    "completed",
    "completed-with-failures",
    "failed",
    "stopped",
    "interrupted",
]
LIVE: frozenset[RunStatus] = frozenset({"starting", "running", "paused", "held", "stopping"})
ENDED: frozenset[RunStatus] = frozenset(
    {"completed", "completed-with-failures", "failed", "stopped", "interrupted"}
)
RESUMABLE: frozenset[RunStatus] = ENDED
AgentState = Literal[
    "queued",
    "starting",
    "running",
    "waiting",
    "held",
    "done",
    "failed",
    "skipped",
    "stopped",
    "cached",
    "interrupted",
]
Outcome = Literal["done", "failed", "skipped", "held", "stopped", "interrupted"]
Effort = Literal["off", "low", "medium", "high", "xhigh", "max"]
HeldWhy = Literal["limit", "spend", "rate"]
StopCause = Literal["user", "process", "spend", "failure", "crash"]


@dataclass(frozen=True, slots=True)
class Held:
    """A provider or spending condition that suspends work."""

    why: HeldWhy
    service: str | None
    said: str
    resets_at: int | None
    code: str | None = None


@dataclass(frozen=True, slots=True)
class WorktreeNote:
    """Identity and retention status of an isolated checkout."""

    name: str
    branch: str
    path: str
    base: str
    head: str | None
    kept: bool
    ref: str | None = None
    """For a script's worktree, the base as the script named it: a ref may move later."""


@dataclass(frozen=True, slots=True)
class Resumption:
    """The session and checkout of an unfinished earlier call."""

    session_id: str
    cwd: str
    worktree: WorktreeNote | None


@dataclass(frozen=True, slots=True)
class AgentOrder:
    """Everything the runner needs to begin or resume one agent."""

    run_id: str
    key: str
    index: int
    prompt: str
    label: str
    phase: str | None
    schema: Mapping[str, JsonValue] | None
    model: str | None
    effort: Effort | None
    agent_type: str | None
    isolation: Literal["worktree"] | None
    read: tuple[str, ...]
    cwd: str | None
    may_choose_model: bool
    resumption: Resumption | None


@dataclass(frozen=True, slots=True)
class AgentResult:
    """The outcome of one agent and the usage attributable to its work."""

    outcome: Outcome
    value: JsonValue
    usage: Usage
    money: tuple[Money, ...]
    unpriced: tuple[str, ...]
    steps: int
    reason: str | None
    session_id: str | None
    cwd: str | None
    worktree: WorktreeNote | None
    changed: tuple[str, ...]


@dataclass(frozen=True, slots=True)
class RunLimits:
    """The fixed scheduling, execution and language limits of a run."""

    concurrent: int
    agents: int
    items: int
    agent_steps: int
    agent_seconds: float
    run_seconds: float
    script: Limits


@dataclass(frozen=True, slots=True)
class Edit:
    """One exact source substitution made before validating a resumed script."""

    old: str
    new: str


@dataclass(frozen=True, slots=True)
class RunSource:
    """Where a script came from and whether it may select models."""

    kind: Literal["inline", "file", "saved", "resumed"]
    path: str | None
    name: str | None
    may_choose_model: bool


@dataclass(frozen=True, slots=True)
class ParentInfo:
    """The parent's configuration and captured policy, without a live parent reference."""

    session_id: str
    cwd: Path
    call: CallConfig
    system_prompt: str
    tools: frozenset[str] | None
    loop: str
    sandbox: Mode
    plan: bool
    request: str
    task_seq: int
    top: Path | None
    common_top: Path | None
    policy: PolicyLease
    base: str | None


class RunContext(Protocol):
    """What the runner of an agent is told of its run."""

    @property
    def run_id(self) -> str:
        """Identify this run."""
        ...

    @property
    def scope(self) -> Context:
        """Own the agents and effects of this run."""
        ...

    @property
    def parent(self) -> ParentInfo:
        """Read the captured parent configuration and authority."""
        ...

    @property
    def limits(self) -> RunLimits:
        """Read the fixed execution limits."""
        ...

    @property
    def directory(self) -> Path:
        """Locate the files of this run."""
        ...

    @property
    def approvals(self) -> Literal["ask", "never"]:
        """Read whether agent questions are allowed."""
        ...

    def started(
        self, key: str, session_id: str, cwd: Path, worktree: WorktreeNote | None, model: str
    ) -> None:
        """Record the session, checkout and resolved model of an agent."""
        ...

    def log(self, text: str) -> None:
        """Append a line to the run log."""
        ...

    async def gate(self, key: str) -> None:
        """Wait until this agent may take another step."""
        ...

    async def hold(self, key: str, held: Held) -> None:
        """Suspend this agent for the named condition."""
        ...

    def waits(self, key: str, why: str | None) -> None:
        """Show what this agent waits for on the machine, or with None that it no longer does."""
        ...

    def spent_of(self, key: str) -> tuple[Usage, tuple[Money, ...], tuple[str, ...]]:
        """Read usage and money attributed to this agent."""
        ...

    async def request_permit(self, key: str) -> SpendPermit:
        """Reserve allowance around an actual model request."""
        ...

    async def install_origins(self, child: Session) -> Callable[[], None]:
        """Install parent policy origins and return their disposer."""
        ...


class AgentRunner(Protocol):
    """Start or resume agents, stopping and cleaning them up on cancellation."""

    async def run(self, ctx: RunContext, order: AgentOrder) -> AgentResult:
        """Return known work after cancellation; a second cancellation may propagate."""
        ...


@dataclass(frozen=True, slots=True)
class RunDeps:
    """Services supplied by the workflow plugin to each concrete run."""

    runner: AgentRunner
    store: RunStore
    places: asyncio.Semaphore
    prices: Prices | None
    clock: Callable[[], int]
    changed: Callable[[RunHandle], None]
    resolve: Callable[[str | None, str | None, RunHandle], Awaitable[tuple[Script, RunSource]]]
    task_output: Callable[[RunHandle], int]
    kinds: Callable[[Path], Awaitable[Mapping[str, SubagentType]]]
    readable: Callable[[RunHandle, str], Awaitable[str | None]]
    origins: Callable[[Session, ParentInfo], Awaitable[Callable[[], None]]]
    spending: TaskSpendStore
    balance: Callable[[str], Awaitable[bool | None]]
    config: Config
    services: Callable[[RunHandle, str], Awaitable[str | None]] | None = None
    """Why a model that a script names for an agent cannot be asked, or ``None`` if it can."""
    steer: Callable[[str, str], bool] = lambda _session_id, _text: False
    """Give the live agent of a session words from the user; False where none is live here."""
    merging: Callable[[RunHandle, str, Path], Awaitable[RunAnswer | None]] | None = None
    """Ask the user whether the run's worktree (by name) may be merged into the parent checkout
    (by path); ``None`` where nobody answered. Without it, nobody can be asked."""


@dataclass(frozen=True, slots=True)
class RunEnd:
    """The final value, saved result and visible state of a run."""

    status: RunStatus
    detail: str | None
    result: JsonValue
    result_path: Path | None
    summary: RunSummary


@dataclass(frozen=True, slots=True)
class AgentRef:
    """Locate an agent within the run that owns it."""

    run: RunHandle
    key: str
    label: str
    phase: str | None


class EditsInvalid(Exception):  # noqa: N818 - published API
    """A source edit did not match exactly once."""

    def __init__(self, index: int, message: str) -> None:
        self.index = index
        self.message = message
        super().__init__(f"edit {index}: {message}")


RunErrorCode = Literal["NO_RUN", "RUN_STATE", "RUN_ELSEWHERE"]
ToolErrorCode = Literal["WORKFLOW_FRONTEND", "WORKFLOW_UNAVAILABLE", "WORKFLOW_SERVICE_DENIED"]


class RunError(Exception):
    """A workflow control operation cannot be performed in the current state."""

    def __init__(
        self, code: RunErrorCode, message: str, *, tool_code: ToolErrorCode | None = None
    ) -> None:
        self.code: RunErrorCode = code
        self.tool_code: ToolErrorCode | None = tool_code
        super().__init__(message)


class RunHandle(RunContext, Protocol):
    """The stable run interface used by service callbacks."""

    @property
    def id(self) -> str:
        """Identify this run to service callers."""
        ...

    @property
    def name(self) -> str:
        """Read the script name shown to the user."""
        ...

    @property
    def parent_session_id(self) -> str:
        """Identify the parent conversation."""
        ...

    @property
    def status(self) -> RunStatus:
        """Read the current run state."""
        ...

    @property
    def record(self) -> RunRecord:
        """Take the current persistent snapshot."""
        ...

    def summary(self) -> RunSummary:
        """Take a snapshot for the protocol."""
        ...

    def rows(self) -> tuple[AgentRow, ...]:
        """Take the current agent rows."""
        ...

    def granted(self, tool: str, target: str | None) -> bool:
        """Check an explicit grant for this run and exact target."""
        ...

    def grant(self, tool: str, target: str | None) -> None:
        """Keep an explicit user grant for this run."""
        ...

    async def asked(
        self, tool: str, target: str | None, ask: Callable[[], Awaitable[RunAnswer | None]]
    ) -> RunAnswer | None:
        """Serialize questions without sharing once-only answers; keep a yes for the run."""
        ...
