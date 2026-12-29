"""Workflow ownership, exclusive resume and durable parent delivery."""

from __future__ import annotations

import asyncio
import json
import logging
import os
import time
import weakref
from collections.abc import Awaitable, Callable, Mapping, Sequence
from dataclasses import dataclass, replace
from pathlib import Path
from typing import TYPE_CHECKING, Literal, cast

from pydantic import JsonValue

from clavilux import programs, worktrees
from clavilux.agent import Agent, Agents
from clavilux.agent.inbox import InboxSplicedEvent
from clavilux.approval import ApprovalRequest
from clavilux.apps.effort import style_of
from clavilux.fs import FS, locate
from clavilux.hooks import MOMENT, Moment
from clavilux.kernel import Context, ServiceKey
from clavilux.llm import LLM, LlmError
from clavilux.llm.adapters.openai_chat import OpenAIChat
from clavilux.permissions import PERMISSIONS, Permissions, PolicyLease, RuleSet
from clavilux.plan import planning
from clavilux.prices import SPENDING, Money, Prices, SpentElsewhereEvent
from clavilux.project import root_of
from clavilux.project_policy import ORIGINS
from clavilux.sandbox import SANDBOX
from clavilux.session import (
    SESSION_EVENT,
    AsideEvent,
    AssistantAttemptEvent,
    AssistantMessageEvent,
    Committed,
    EventData,
    Session,
    SessionError,
    SessionEvent,
    Sessions,
    UserMessageEvent,
)
from clavilux.session.lock import FileLock
from clavilux.spelling import real
from clavilux.subagents import SUBAGENTS
from clavilux.subagents.types import SubagentType
from clavilux.tools import TOOLS, ToolFailure

from .agents import refused_service
from .config import SWITCHED_OFF, Config
from .directives import TASK, TaskState
from .events import (
    WORKFLOW_ASK,
    WORKFLOW_ASKABLE,
    WORKFLOW_ENDED,
    WORKFLOW_UPDATE,
    RunAnswer,
    RunEnded,
    RunPlace,
    RunQuestion,
    RunUpdate,
    WorkflowAgentEvent,
    WorkflowEndedEvent,
    WorkflowStartedEvent,
)
from .isolation import IsolationUsage
from .journal import JournalFile, Replay, read_journal
from .mode import Mode
from .records import (
    CallRecord,
    ConsentedRecord,
    CountsRecord,
    IsolationRecord,
    LimitsRecord,
    NoticeRecord,
    PhaseRecord,
    PolicyLeaseRecord,
    RunFiles,
    RunRecord,
    RunStore,
    RunStoreError,
    SourceRecord,
    new_run_id,
)
from .run import Run
from .saved import (
    NotSaved,
    SavedWorkflow,
    SavedWorkflowError,
    SavedWorkflows,
    SaveRefused,
    from_project,
    nested_names,
)
from .script import MAX_SOURCE, Script, parsed
from .script.values import Limits
from .spending import SpendScope, TaskSpendStore
from .types import (
    LIVE,
    RESUMABLE,
    AgentRef,
    Edit,
    EditsInvalid,
    ParentInfo,
    RunDeps,
    RunEnd,
    RunError,
    RunHandle,
    RunLimits,
    RunSource,
)
from .views import AgentRow, RunSummary, summary_of

if TYPE_CHECKING:
    from .agents import WorkflowAgents

logger = logging.getLogger(__name__)
WORKFLOWS = ServiceKey["Workflows"]("workflows")
CLEANUP_WARNING_SECONDS = 20
"""How long close waits for cleanup before it warns; it goes on waiting after the warning."""


@dataclass(frozen=True, slots=True)
class StartRequest:
    """The source already read and validated before consent, without a later reread."""

    script: Script
    source: RunSource
    args: JsonValue
    call_id: str | None = None
    ask_merge: bool = False
    """A person said yes to this run, so a merge into the parent checkout asks them too, where
    the frontend can put them the run's questions."""
    consented: tuple[ConsentedRecord, ...] | None = None
    """Where each saved workflow that the script names as text lay when the run was agreed to;
    ``None`` checks nothing."""


def _source(record: RunRecord) -> RunSource:
    source = record.source
    return RunSource(source.kind, source.path, source.name, source.may_choose_model)


def _args(path: Path) -> JsonValue:
    return cast(JsonValue, json.loads(path.read_text(encoding="utf-8")))


def _text(path: Path) -> str:
    with path.open("rb") as source:
        value = source.read(MAX_SOURCE + 1)
    if len(value) > MAX_SOURCE:
        raise RunStoreError(f"the script at {path} is longer than {MAX_SOURCE} bytes")
    return value.decode("utf-8")


def _rows(record: RunRecord) -> tuple[AgentRow, ...]:
    return tuple(
        AgentRow(
            key=row.key,
            index=row.index,
            label=row.label,
            phase=row.phase,
            state=row.state,
            model=row.model,
            session_id=row.session_id,
            cwd=row.cwd,
            worktree=row.worktree,
            steps=row.steps,
            calls=row.calls,
            tool=row.tool,
            doing=row.doing,
            queued_at=row.queued_at,
            started_at=row.started_at,
            ended_at=row.ended_at,
            usage=row.usage.runtime(),
            spent=tuple(Money(currency=k, amount=v) for k, v in row.spent.items()),
            result=row.result,
            why=row.why,
        )
        for row in record.agents
    )


def git_program(cwd: Path) -> str | None:
    """Return the git that workflows run: from the search path, never from the project."""
    return programs.found("git", os.environ.get("PATH", ""), outside=[cwd, root_of(cwd)])


def _checkout(cwd: Path) -> tuple[Path | None, Path | None, str | None]:
    top = root_of(cwd)
    if not (top / ".git").exists():
        return None, None, None
    git = git_program(cwd)
    try:
        common = worktrees.common_top(cwd)
        base = None if git is None else worktrees.head(git, top)
    except worktrees.WorktreeError:
        return top, None, None
    return top, common, base


def ceilings(
    config: Config, task: TaskState, previous: RunRecord | None = None
) -> tuple[dict[str, float], dict[str, float]]:
    """Return the chain and task spending ceilings that a start, or a resume of previous, applies.

    A resume keeps its chain's recorded ceilings; the configuration and the task's directives
    set the task's. A resume within the same task keeps each task ceiling that a person raised
    by continuing a run of the chain (``raised_task_caps``) where it is higher, so the resumed
    run does not stop again at once at the ceiling that it was continued past; a ceiling that
    the configuration lowered since is otherwise honoured. Another task starts afresh.
    """
    caps = dict(config.caps if previous is None else previous.caps)
    task_caps = dict(config.task_caps)
    # Directives come only from the original user event, never workflow followups.
    named = {money.currency: money.amount for money in task.caps}
    if previous is None:
        caps.update(named)
    task_caps.update(named)
    if previous is not None and previous.task_seq == task.begun_at:
        for currency, cap in previous.raised_task_caps.items():
            task_caps[currency] = max(cap, task_caps.get(currency, cap))
    return caps, task_caps


def token_ceiling(config: Config, task: TaskState, previous: RunRecord | None) -> int:
    """Use the current setting on resume, retaining explicit raises within the same task."""
    limit = config.fallback_tokens
    if previous is not None and previous.task_seq == task.begun_at:
        limit = max(limit, previous.raised_fallback_tokens or 0)
    return limit


def _told(place: str | None, path: str | None) -> str:
    if place is None:
        return "no saved workflow"
    return "the built-in one" if path is None else f"the {place} file {path}"


def _moved(name: str, workflow: SavedWorkflow, consented: ConsentedRecord | None) -> str | None:
    """Say how a saved workflow's name leads elsewhere than when its run was agreed to, if so.

    The consent showed each name's place and file (``nested_saved``), not its content, and
    the place and file are what must hold.
    """
    if consented is None:
        return None
    path = None if workflow.place == "builtin" else str(workflow.file)
    if (workflow.place, path) == (consented.place, consented.path):
        return None
    return (
        f"workflow({name!r}) was agreed to as {_told(consented.place, consented.path)} and now "
        f"leads to {_told(workflow.place, path)}: it is not run. Run the workflow again, "
        "so that the user is asked about what it runs now"
    )


def unreadable(workflow: SavedWorkflow, policy: PolicyLease, cwd: Path) -> str | None:
    """Say why a parent's rules forbid reading the file of a saved workflow, if they do.

    Its place is allowed by what saved workflows are (the project's root may lie
    above the working directory, the user's directory outside it), never against an
    explicit deny/ask rule of the parent for reading it. A built-in one is the
    program's own, and no rule of reading files speaks of it.
    """
    if workflow.place == "builtin":
        return None
    return Permissions.lease_readable(
        replace(policy, sandbox="danger-full-access"), cwd, str(workflow.file)
    )


def _narrow(current: PolicyLease, previous: RunRecord) -> PolicyLease:
    ranks = ("read-only", "workspace-write", "danger-full-access")
    sandbox = min((current.sandbox, previous.sandbox), key=ranks.index)
    rules = current.rules
    if previous.policy is not None:
        old = previous.policy.runtime()
        sandbox = min((sandbox, old.sandbox), key=ranks.index)
        rules = RuleSet(
            tuple(dict.fromkeys((*old.rules.deny, *rules.deny))),
            tuple(dict.fromkeys((*old.rules.ask, *rules.ask))),
            tuple(rule for rule in rules.allow if rule in old.rules.allow),
        )
    return replace(
        current,
        sandbox=sandbox,
        plan=current.plan
        or previous.plan
        or (previous.policy is not None and previous.policy.plan),
        rules=rules,
    )


class Workflows:
    """Own live runs and finish their durable work before handing out results."""

    def __init__(
        self,
        ctx: Context,
        config: Config,
        *,
        agents: Agents,
        sessions: Sessions,
        runner: WorkflowAgents,
        mode: Mode,
        store: RunStore,
    ) -> None:
        self._ctx = ctx
        self._config = config
        self._agents = agents
        self._sessions = sessions
        self._runner = runner
        self._mode = mode
        self._store = store
        self.saved = SavedWorkflows(config.saved)
        """The saved workflows: looked for anew for each run, list and save."""
        self._live: dict[str, Run] = {}
        self._finishing: dict[str, asyncio.Task[None]] = {}
        self._adopted: weakref.WeakValueDictionary[str, Agent] = weakref.WeakValueDictionary()
        self._adoptions: set[asyncio.Task[None]] = set()
        self._ready: weakref.WeakKeyDictionary[Agent, asyncio.Task[None]] = (
            weakref.WeakKeyDictionary()
        )
        self._prepared_ready: set[str] = set()
        self._owners: weakref.WeakKeyDictionary[Session, AgentRef] = weakref.WeakKeyDictionary()
        self._places = asyncio.Semaphore(config.concurrent_all)
        self._starting = asyncio.Lock()
        self._delivering: dict[str, asyncio.Lock] = {}
        self._dirty: set[str] = set()
        self._status: dict[str, str] = {}
        self._written: dict[str, float] = {}
        self._task_seq: dict[str, int] = {}
        self._task_cursor: dict[str, int] = {}
        self._output: dict[tuple[str, int], int] = {}
        self._usage: dict[str, tuple[str, int, int]] = {}
        self._ticker: asyncio.Task[None] | None = None
        self._moments: dict[str, asyncio.Task[None]] = {}
        """The last hooks told of a moment of each run, while they run (§17.10 C2)."""
        self._optional: Callable[[], None] | None = None
        self._binding = False
        self._closing = False
        ctx.on(SESSION_EVENT, self._heard)

    @property
    def config(self) -> Config:
        """Read the service's configured limits."""
        return self._config

    @property
    def mode(self) -> Mode:
        """Read the parent workflow mode."""
        return self._mode

    def live(self) -> tuple[Run, ...]:
        """List this process's runs until their cleanup and delivery finish."""
        return tuple(self._live.values())

    def run(self, run_id: str) -> Run | None:
        """Find a run owned by this process."""
        return self._live.get(run_id)

    def owner(self, session: Session) -> AgentRef | None:
        """Identify a child even before its started callback fills its row."""
        found = self._owners.get(session)
        if found is not None and found.run.id in self._live:
            return found
        for run in self._live.values():
            if (found := run.owns(session.id)) is not None:
                return found
        return None

    def set_optional(self, callback: Callable[[], None]) -> None:
        """Install the plugin's idempotent optional-registry binder."""
        self._optional = callback

    def bind_optional(self) -> None:
        """Bind currently available optional registries without recursive installation."""
        if self._binding or self._closing:
            return
        self._binding = True
        try:
            self._runner.install(self._ctx, self.owner)
            if self._optional is not None:
                self._optional()
        finally:
            self._binding = False

    def _eligible(self, parent: Agent) -> None:
        if not self._config.enabled:
            # Also what a frontend asks: the user switched the workflows off, not the model.
            raise RunError("RUN_STATE", SWITCHED_OFF)
        if self._closing:
            raise RunError("RUN_STATE", "The workflow service is closing.")
        if self._adopted.get(parent.id) is not parent or parent.session.closed:
            raise RunError(
                "RUN_STATE",
                "Adopt this conversation in a frontend before starting a workflow.",
                tool_code="WORKFLOW_FRONTEND",
            )
        if parent.session.delegation_depth != 0:
            raise RunError("RUN_STATE", "Only the agent that the user talks to starts a workflow.")

    def _room(self, parent: Agent) -> None:
        self._eligible(parent)
        if (
            sum(run.parent_session_id == parent.id for run in self._live.values())
            >= self.config.live_runs_per_parent
        ):
            raise RunError("RUN_STATE", "This conversation already has its maximum live workflows.")

    async def _parent(self, agent: Agent, previous: RunRecord | None = None) -> ParentInfo:
        self._eligible(agent)
        permissions = self._ctx.get(PERMISSIONS)
        tools = self._ctx.get(TOOLS)
        if permissions is None or self._ctx.get(FS) is None or tools is None:
            raise RunError(
                "RUN_STATE",
                "Workflows need permissions, files and tools to capture authority.",
                tool_code="WORKFLOW_UNAVAILABLE",
            )
        try:
            lease = await permissions.lease(agent.session)
        except (ToolFailure, worktrees.WorktreeError) as error:
            # A damaged checkout marker leaves the parent's project origins unknown.
            raise RunError("RUN_STATE", str(error), tool_code="WORKFLOW_UNAVAILABLE") from error
        sandbox = self._ctx.get(SANDBOX)
        lease = replace(
            lease,
            sandbox="read-only" if sandbox is None else sandbox.mode(agent.session),
            plan=planning(agent.session),
        )
        visible = (
            tools.visible()
            if agent.spec.tools is None
            else agent.spec.tools & frozenset(tools.registry)
        )
        if previous is not None:
            lease = _narrow(lease, previous)
            if previous.tools is not None:
                visible &= frozenset(previous.tools)
        top, common, base = await asyncio.to_thread(_checkout, agent.cwd)
        self._eligible(agent)
        task = TASK.of(agent.session)
        return ParentInfo(
            agent.id,
            agent.cwd,
            self.mode.call_of(agent),
            agent.spec.system_prompt,
            visible,
            agent.spec.loop,
            lease.sandbox,
            lease.plan,
            task.request,
            task.begun_at,
            top,
            common,
            lease,
            base,
        )

    def _prices(self) -> Prices | None:
        spending = self._ctx.get(SPENDING)
        return None if spending is None else spending.prices

    def _spending(self, cwd: Path) -> TaskSpendStore:
        # Binding belongs to this workspace; separate instances share the durable store lock.
        store = TaskSpendStore(self.config.home)
        store.bind_sessions(self._sessions, cwd, self._prices())
        return store

    def _record(
        self,
        parent: Agent,
        info: ParentInfo,
        request: StartRequest,
        previous: RunRecord | None = None,
        *,
        reuse_all: bool = False,
    ) -> RunRecord:
        if TASK.of(parent.session).begun_at != info.task_seq:
            raise RunError("RUN_STATE", "The conversation moved to another task. Start again.")
        now = time.time_ns() // 1_000_000
        id = new_run_id(now)
        task = TASK.of(parent.session)
        caps, task_caps = ceilings(self.config, task, previous)
        meta = request.script.meta
        approvals: Literal["ask", "never"] = (
            "never"
            if self.config.approvals == "never"
            or (previous is not None and previous.approvals == "never")
            else "ask"
        )
        return RunRecord(
            id=id,
            name=meta.name,
            description=meta.description,
            when_to_use=meta.when_to_use,
            phases=tuple(
                PhaseRecord(title=p.title, detail=p.detail, model=p.model) for p in meta.phases
            ),
            status="starting",
            parent_session=info.session_id,
            call_id=request.call_id,
            cwd=str(info.cwd),
            top=None if info.top is None else str(info.top),
            common_top=None if info.common_top is None else str(info.common_top),
            policy=PolicyLeaseRecord.of(info.policy),
            base=info.base,
            task_seq=info.task_seq,
            request=info.request,
            source=SourceRecord(
                kind=request.source.kind,
                path=request.source.path,
                name=request.source.name,
                may_choose_model=request.source.may_choose_model,
            ),
            chain_id=id if previous is None else previous.chain_id,
            task_caps=task_caps,
            # What continuing raised stays with the chain while its task lasts.
            raised_task_caps=previous.raised_task_caps
            if previous is not None and previous.task_seq == task.begun_at
            else {},
            fallback_tokens=token_ceiling(self.config, task, previous),
            raised_fallback_tokens=previous.raised_fallback_tokens
            if previous is not None and previous.task_seq == task.begun_at
            else None,
            delivery="background" if self.config.background else "foreground",
            resumed_from=None if previous is None else previous.id,
            reuse_all=reuse_all,
            created_at=now,
            call=CallRecord.of(info.call),
            system_prompt=info.system_prompt,
            tools=None if info.tools is None else tuple(sorted(info.tools)),
            loop=info.loop,
            sandbox=info.sandbox,
            plan=info.plan,
            approvals=approvals,
            ask_merge=request.ask_merge and approvals == "ask" and self._askable(info),
            consented=request.consented,
            limits=LimitsRecord(
                concurrent=self.config.concurrent or max(1, min(16, (os.cpu_count() or 1) - 2)),
                agents=self.config.agents,
                items=self.config.items,
                agent_steps=self.config.agent_steps,
                agent_seconds=self.config.agent_seconds,
                run_seconds=self.config.run_seconds,
            ),
            budget_total=task.tokens if previous is None else previous.budget_total,
            spent0=task.output + task.runs if previous is None else previous.spent0,
            caps=caps,
            isolation=previous.isolation if previous is not None else IsolationRecord(),
        )

    def _askable(self, info: ParentInfo) -> bool:
        """Whether the questions of a run of this conversation would reach a person.

        A frontend that puts no question of a run to anyone (an editor over ACP, an interface
        that never asked about workflows, a headless run) leaves a merge into the parent
        checkout as its preview says, unasked: a question there would only go unanswered.
        """
        place = RunPlace(info.session_id, info.cwd)
        return self._ctx.bail(WORKFLOW_ASKABLE, place) is True

    async def start(self, parent: Agent, request: StartRequest) -> Run:
        """Start a frozen prepared source after adoption and durable reconciliation."""
        self.bind_optional()
        await self._adoption_ready(parent)
        info = await self._parent(parent)
        # Copy JSON input now, so a caller cannot mutate execution after consent.
        request = replace(
            request, args=cast(JsonValue, json.loads(json.dumps(request.args, allow_nan=False)))
        )
        async with self._starting:
            self._room(parent)
            record = self._record(parent, info, request)
            files = self._store.create(record, request.script.source, request.args)
            lock = self._store.lock(files)
            if lock is None:
                raise RunError("RUN_ELSEWHERE", "Another process took this workflow's lock.")
            return self._activate(record, files, lock, request, info, None)

    def _activate(
        self,
        record: RunRecord,
        files: RunFiles,
        lock: FileLock,
        request: StartRequest,
        info: ParentInfo,
        replay: Replay | None,
    ) -> Run:
        journal: JournalFile | None = None
        scope: Context | None = None
        began = False
        try:
            if files.journal.exists():
                # Recovery reaches here only for a linked, never-started successor.
                recorded = read_journal(files.journal, record.id)
                if record.started_at is not None or recorded.calls:
                    raise RunError("RUN_STATE", "This successor has already executed.")
                journal = JournalFile(files.journal, files.journal.open("wb"))
            else:
                journal = JournalFile.create(files.journal)
            scope = self._ctx.scope(("run", record.id))
            usage = IsolationUsage(
                record.isolation.calls,
                record.isolation.copied_bytes,
                tuple(one.runtime() for one in record.isolation.kept),
            )

            def isolation_changed(next_usage: IsolationUsage) -> None:
                run.isolation_changed(next_usage)

            bound = self._runner.for_run(
                record.id, usage=usage, changed=isolation_changed, name=record.name
            )
            limits = RunLimits(
                **record.limits.model_dump(), script=Limits(steps=self.config.script_steps)
            )
            deps = RunDeps(
                runner=bound,
                store=self._store,
                places=self._places,
                prices=self._prices(),
                clock=lambda: time.time_ns() // 1_000_000,
                changed=self._changed,
                resolve=self._resolver(request),
                task_output=self._task_output,
                kinds=self._kinds,
                readable=self._readable,
                origins=self._origins,
                spending=self._spending(info.cwd),
                balance=self._balance,
                config=self.config,
                services=lambda run, model: refused_service(self._ctx, self.config, run, model),
                steer=self._steer_agent,
                merging=self._merging_asked,
            )
            run = Run(
                deps,
                record,
                request.script,
                request.source,
                request.args,
                info,
                scope,
                journal,
                lock,
                replay,
                record.caps,
                record.budget_total,
                record.spent0,
                limits,
                record.approvals,
            )
            self._live[run.id] = run
            parent = self._adopted.get(info.session_id)
            if (
                parent is not None
                and not parent.session.closed
                and not any(
                    isinstance(event.data, WorkflowStartedEvent) and event.data.run_id == run.id
                    for event in parent.session.events
                )
            ):
                parent.session.append(
                    WorkflowStartedEvent(
                        call_id=record.call_id,
                        run_id=run.id,
                        name=run.name,
                        description=record.description,
                        script=str(files.script),
                        resumed_from=record.resumed_from,
                    )
                )
                # Told where the mark is written, so once for each run.
                self._moment(parent, run.id, "WorkflowStart", {"run_id": run.id, "name": run.name})
            finishing = asyncio.create_task(self._finished(run))
            self._finishing[run.id] = finishing
            finishing.add_done_callback(lambda task: self._finished_task(run.id, task))
            began = True
            run.begin()
            return run
        except BaseException:
            if began:
                # begin's failure path owns a cleaner. Its journal/lock remain with Run.
                raise
            self._live.pop(record.id, None)
            if journal is not None:
                journal.close()
            lock.release()
            if scope is not None:
                task = asyncio.create_task(scope.fiber.dispose())
                self._adoptions.add(task)
                task.add_done_callback(self._adoption_finished)
            raise

    def _heard(self, committed: Committed) -> None:
        if committed.session.id in self._task_seq:
            self._observe(committed.session)
        data = committed.event.data
        if isinstance(data, WorkflowAgentEvent) and data.run_id in self._live:
            self._owners[committed.session] = AgentRef(
                self._live[data.run_id],
                data.key,
                data.label,
                data.phase,
            )
        owner = self.owner(committed.session)
        if owner is not None:
            # An owner is found only among live runs, so its run is still here.
            self._live[owner.run.id].heard(committed)

    def _changed(self, run: RunHandle) -> None:
        self._remember_usage(run.record)
        if self._status.get(run.id) != run.status:
            self._status[run.id] = run.status
            # Run persists state transitions while it still owns the exclusive lock.
            self._written[run.id] = time.monotonic()
            self._ctx.emit(WORKFLOW_UPDATE, RunUpdate(run.summary(), run.rows()))
            self._dirty.discard(run.id)
        elif run.status in LIVE:
            self._dirty.add(run.id)
            if self._ticker is None or self._ticker.done():
                self._ticker = asyncio.create_task(self._tick())

    async def _tick(self) -> None:
        while self._dirty:
            await asyncio.sleep(0.5)
            for id in tuple(self._dirty):
                run = self._live.get(id)
                if run is None or run.status not in LIVE:
                    # A run that left this process or its live states has no progress to show.
                    self._dirty.discard(id)
                    continue
                self._ctx.emit(WORKFLOW_UPDATE, RunUpdate(run.summary(), run.rows()))
                if time.monotonic() - self._written.get(id, 0) >= 1:
                    self._dirty.discard(id)
                    try:
                        self._store.write(self._store.files(run.parent.cwd, id), run.record)
                        self._written[id] = time.monotonic()
                    except Exception:
                        logger.exception("Could not persist workflow %s progress", id)
                        if run.status != "stopping":
                            try:
                                run.stop("Workflow progress could not be saved.", cause="failure")
                            except Exception:
                                logger.exception("Could not persist workflow %s stop", id)

    def _controlled(self, run_id: str) -> Run:
        run = self._live.get(run_id)
        if run is None:
            raise RunError("NO_RUN", f"There is no live workflow {run_id} in this process.")
        return run

    def stop(self, run_id: str) -> None:
        """Request a user stop; wait_cleaned waits for its actual completion."""
        self._controlled(run_id).stop("The user stopped this run.", cause="user")

    async def wait_cleaned(self, run_id: str) -> None:
        """Wait for a stop's full cleanup, including late runners and durable records."""
        # A run is live only while its finishing task is there, so that task covers cleanup.
        finishing = self._finishing.get(run_id)
        if finishing is not None:
            await asyncio.shield(finishing)

    def _finished_task(self, run_id: str, task: asyncio.Task[None]) -> None:
        self._finishing.pop(run_id, None)
        if not task.cancelled():
            # _finished logs failures; retrieve them even when no frontend is waiting.
            task.exception()

    def pause(self, run_id: str) -> None:
        """Pause a run at its next agent boundary."""
        self._controlled(run_id).pause()

    async def acknowledge_unknown(self, run_id: str) -> None:
        """Record explicit consent to proceed with the run's unreported usage."""
        await self._controlled(run_id).acknowledge_unknown()

    def proceed(
        self,
        run_id: str,
        caps: Mapping[str, float] | None = None,
        *,
        fallback_tokens: int | None = None,
    ) -> None:
        """Continue a local run, with ceilings explicitly supplied by a frontend."""
        self._controlled(run_id).proceed(caps, fallback_tokens=fallback_tokens)

    def skip(self, run_id: str, key: str) -> None:
        """Skip one unfinished agent of a local run."""
        self._controlled(run_id).skip(key)

    def steer(self, run_id: str, key: str, text: str) -> None:
        """Give a running agent of a local run words from the user."""
        self._controlled(run_id).steer(key, text)

    def reprompt(self, run_id: str, key: str, prompt: str) -> None:
        """Give a queued call of a local run another prompt before it begins."""
        self._controlled(run_id).reprompt(key, prompt)

    def _steer_agent(self, session_id: str, text: str) -> bool:
        agent = self._agents.live.get(session_id)
        if agent is None or agent.session.closed or not self._runner.hears(agent.session):
            return False
        # Nothing is awaited between the check and the words: no turn can end in between.
        agent.steer(text, source="user")
        return True

    async def agent_events(
        self, cwd: Path, run_id: str, key: str
    ) -> Sequence[SessionEvent[EventData]]:
        """Read the events of one agent of a run of this workspace, for showing only.

        Only the session that the run itself records for that key is read: the live one
        where the run's agent works in this process, otherwise the stored one, which must
        be a delegated session of the run's own conversation. An agent that has not begun
        has none.

        Raises:
            RunError: NO_RUN where the run is not one of this workspace; RUN_STATE where
                it has no agent of that key or the agent's session cannot be read.
        """
        files, record = self._read(cwd, run_id)
        run = self._live.get(run_id)
        rows = _rows(record) if run is None else run.rows()
        row = next((row for row in rows if row.key == key), None)
        if row is None:
            raise RunError("RUN_STATE", f"Workflow {run_id} has no agent {key}.")
        if row.session_id is None or row.cwd is None:
            return ()
        agent = self._agents.live.get(row.session_id)
        if run is not None and agent is not None and run.owns(row.session_id) is not None:
            return tuple(agent.session.events)
        try:
            stored = await asyncio.to_thread(self._sessions.read, row.cwd, row.session_id)
        except (SessionError, OSError, ValueError) as error:
            raise RunError(
                "RUN_STATE", f"The session of {row.label} cannot be read: {error}"
            ) from error
        header = stored.header
        if header.parent_session != record.parent_session or header.delegation_depth < 1:
            raise RunError(
                "RUN_STATE",
                f"The session of {row.label} is no agent of workflow {files.directory.name}.",
            )
        return tuple(stored.events)

    def _remember_usage(self, record: RunRecord) -> None:
        self._usage[record.id] = (
            record.parent_session,
            record.task_seq,
            record.usage.output_tokens,
        )

    def _observe(self, session: Session) -> None:
        """Keep original task attribution even after the parent closes or changes task."""
        task = self._task_seq.get(session.id, -1)
        cursor = self._task_cursor.get(session.id, -1)
        for event in session.events[cursor + 1 :]:
            data = event.data
            if isinstance(data, UserMessageEvent) and data.source == "user":
                task = event.seq
            elif isinstance(data, AssistantMessageEvent | AssistantAttemptEvent | AsideEvent):
                if not isinstance(data, AsideEvent) or data.purpose != "workflow":
                    key = (session.id, task)
                    self._output[key] = self._output.get(key, 0) + data.usage.output_tokens
            elif isinstance(data, WorkflowEndedEvent):
                # Known records retain their original task, even when delivery was delayed.
                self._usage.setdefault(data.run_id, (session.id, task, data.usage.output_tokens))
            cursor = event.seq
        self._task_seq[session.id] = task
        self._task_cursor[session.id] = cursor

    def _output_of(self, parent: str, task: int) -> int:
        return self._output.get((parent, task), 0) + sum(
            output for owner, seq, output in self._usage.values() if owner == parent and seq == task
        )

    def _task_output(self, handle: RunHandle) -> int:
        self._remember_usage(handle.record)
        return self._output_of(handle.parent_session_id, handle.record.task_seq)

    async def _kinds(self, cwd: Path) -> Mapping[str, SubagentType]:
        service = self._ctx.get(SUBAGENTS)
        return {} if service is None else (await service.found(cwd)).types

    async def _balance(self, provider: str) -> bool | None:
        llm = self._ctx.get(LLM)
        adapter = None if llm is None else llm.adapters.get(provider)
        if style_of(self._ctx, provider) != "deepseek" or not isinstance(adapter, OpenAIChat):
            return None
        try:
            return (await adapter.balance()).available
        except LlmError:
            return None

    async def _readable(self, run: RunHandle, written: str) -> str | None:
        return Permissions.lease_readable(run.parent.policy, run.parent.cwd, written)

    async def _merging_asked(self, run: RunHandle, worktree: str, top: Path) -> RunAnswer | None:
        """Put one merge into the parent checkout to the user, as the questions of agents go.

        It is asked in the run's own conversation, once it is adopted; nobody answers before.
        """
        parent = self._adopted.get(run.parent_session_id)
        if parent is None or parent.session.closed:
            return None
        label = f"merge:{worktree}"
        target = f"merge the worktree {worktree} into the parent checkout {top}"
        request = ApprovalRequest(
            session=parent.session,
            call_id=f"{run.id}:{label}",
            tool="workflow",
            summary=f"workflow: {target}",
            reason=(
                f"The workflow {run.name} commits the work of its worktree {worktree} into the "
                f"branch of the parent checkout {top}. Nothing is merged without a yes."
            ),
            target=target,
        )
        # No agent asks: the key is empty, and no yes for the rest of the run is offered.
        question = RunQuestion(
            request, run.id, run.name, run.parent_session_id, "", label, None, None
        )
        return await self._ctx.serial(WORKFLOW_ASK, question)

    async def _origins(self, child: Session, parent: ParentInfo) -> Callable[[], None]:
        permissions = self._ctx.get(PERMISSIONS)
        agent = self._agents.live.get(child.id)
        if permissions is None or agent is None:
            raise RunError(
                "RUN_STATE",
                "The child's policy cannot be installed.",
                tool_code="WORKFLOW_UNAVAILABLE",
            )
        origins = replace(parent.policy.origins, mapped_cwd=agent.cwd)
        drop_origins = ORIGINS.install(child, origins)
        drop_lease = permissions.install_lease(child, replace(parent.policy, origins=origins))

        def remove() -> None:
            drop_lease()
            drop_origins()

        return remove

    def _resolver(
        self, request: StartRequest
    ) -> Callable[[str | None, str | None, RunHandle], Awaitable[tuple[Script, RunSource]]]:
        """Resolve the nested workflows of one run's script.

        The names that the script writes as text were shown, with the places
        that they reach, when the run was agreed to; only these reach the
        project's saved workflows, unless the run is itself one of them.
        """
        shown = frozenset(nested_names(request.script)[0])
        own = from_project(request.source)
        agreed = {one.name: one for one in request.consented or ()}

        async def resolve(
            name: str | None, path: str | None, run: RunHandle
        ) -> tuple[Script, RunSource]:
            consented = None if name is None else agreed.get(name)
            return await self._resolve(
                name, path, run, project=own or name in shown, consented=consented
            )

        return resolve

    async def _resolve(
        self,
        name: str | None,
        path: str | None,
        run: RunHandle,
        *,
        project: bool,
        consented: ConsentedRecord | None = None,
    ) -> tuple[Script, RunSource]:
        if name is not None:
            try:
                workflow, passed = await self.saved.chosen(run.parent.cwd, name, project=project)
                moved = _moved(name, workflow, consented)
                if moved is not None:
                    run.log(moved)
                    raise OSError(moved)
                if passed is not None:
                    run.log(
                        f"workflow({name!r}) runs the {workflow.place} one and not the "
                        f"project's {passed.file}: the script does not write that name as text"
                    )
                refusal = unreadable(workflow, run.parent.policy, run.parent.cwd)
                if refusal is not None:
                    raise OSError(refusal)
                return await self.saved.script(workflow)
            except (NotSaved, SavedWorkflowError) as error:
                # The script meets a saved workflow it cannot use as one it cannot read.
                raise OSError(str(error)) from error
        if path is None:
            raise OSError("A nested workflow needs a script path.")
        where = locate(run.parent.cwd, path)
        source = RunSource("file", str(where.path), None, False)
        try:
            files = self._store.files(run.parent.cwd, where.path.parent.name)
            # The script is found as the home of the runs is written; the path was located as
            # the disk spells it, every link on the way followed.
            script = await asyncio.to_thread(real, files.script)
            owned = self._store.read(files) if where.path == script else None
        except RunStoreError:
            owned = None
        if owned is not None and owned.parent_session == run.parent_session_id:
            # Ownership permits this artifact's location, never an explicit deny/ask rule.
            refusal = Permissions.lease_readable(
                replace(run.parent.policy, sandbox="danger-full-access"), run.parent.cwd, path
            )
            if refusal is not None:
                raise OSError(refusal)
            source = _source(owned)
        elif (refusal := await self._readable(run, path)) is not None:
            raise OSError(refusal)
        try:
            text = await asyncio.to_thread(_text, where.path)
        except RunStoreError as error:
            # The script meets an over-long nested source as one it cannot read.
            raise OSError(str(error)) from error
        return parsed(text, path=str(where.path)), source

    def _read(self, cwd: Path, run_id: str) -> tuple[RunFiles, RunRecord]:
        try:
            files = self._store.files(cwd, run_id)
            record = self._store.read(files)
        except RunStoreError as error:
            raise RunError("NO_RUN", str(error)) from error
        if Path(record.cwd).resolve() != cwd.resolve():
            raise RunError("NO_RUN", f"Workflow {run_id} does not belong to this workspace.")
        return files, record

    def _abandoned(self, files: RunFiles, record: RunRecord) -> RunRecord:
        """Repair while the caller holds the exclusive run lock."""
        if record.status not in LIVE:
            return record
        now = time.time_ns() // 1_000_000
        rows = tuple(
            row.model_copy(update={"state": "interrupted", "ended_at": now})
            if row.state in {"queued", "starting", "running", "waiting", "held"}
            else row
            for row in record.agents
        )
        counts = dict.fromkeys(CountsRecord.model_fields, 0)
        for row in rows:
            counts[row.state] += 1
        record = record.model_copy(
            update={
                "status": "interrupted",
                # A run that a person or the program was stopping stays theirs.
                "stop_cause": record.stop_cause or "crash",
                "ended_at": now,
                "held": None,
                "agents": rows,
                "counts": CountsRecord(**counts),
            }
        )
        self._store.write(files, record)
        return record

    async def resume(
        self,
        cwd: Path,
        run_id: str,
        *,
        parent: Agent | None = None,
        edits: Sequence[Edit] = (),
        script: Script | None = None,
        source: RunSource | None = None,
        args: JsonValue | None = None,
        args_given: bool = False,
        user_requested: bool = False,
        call_id: str | None = None,
        reuse_all: bool = False,
        ask_merge: bool = False,
        consented: tuple[ConsentedRecord, ...] | None = None,
    ) -> Run:
        """Claim one ended run and durably link its sole successor before executing it.

        call_id names the tool call that resumes it, so its progress is shown under that call.
        reuse_all reuses every done or skipped call whose key comes again, wherever it stands
        (§17.4), except a merge(), which is performed again; the successor's record keeps it,
        so a recovered successor reuses alike. A merge into the parent checkout asks the user
        where a person said yes to this resume (ask_merge), asked for it in a frontend
        (user_requested), or agreed to the run that it takes up, where the frontend can ask
        them (_askable). consented holds where the saved workflows that the script names lay
        when the resume was agreed to; without it, the successor holds to the places that its
        run was agreed to with.
        """
        self.bind_optional()
        if parent is None:
            raise RunError(
                "RUN_STATE", "Adopt the original conversation before resuming this workflow."
            )
        if await asyncio.to_thread(parent.cwd.resolve) != await asyncio.to_thread(cwd.resolve):
            raise RunError("RUN_STATE", "Resume this workflow in its own workspace.")
        await self._adoption_ready(parent)
        # Capture fresh authority before taking the old record's exclusive claim.
        info = await self._parent(parent)
        async with self._starting:
            self._room(parent)
            files, _ = self._read(cwd, run_id)
            lock = self._store.lock(files)
            if lock is None:
                raise RunError("RUN_ELSEWHERE", f"Workflow {run_id} is held by another process.")
            try:
                previous = self._store.read(files)
                if previous.parent_session != parent.id:
                    raise RunError(
                        "RUN_STATE", "Resume this workflow in its original conversation."
                    )
                if previous.resumed_by is not None:
                    raise RunError(
                        "RUN_STATE", f"Workflow {run_id} already resumes as {previous.resumed_by}."
                    )
                previous = self._abandoned(files, previous)
                # Repair leaves no live status, but only an ended run may ever be resumed.
                if previous.status not in RESUMABLE:
                    raise RunError("RUN_STATE", f"Workflow {run_id} cannot be resumed.")
                if previous.stop_cause in {"user", "process"} and not user_requested:
                    raise RunError(
                        "RUN_STATE",
                        "The user or program stopped this run. "
                        "Only an explicit frontend request may resume it.",
                    )
                await self._reconcile(previous)
                self._eligible(parent)
                if edits and script is not None:
                    raise EditsInvalid(1, "edits cannot accompany a replacement script")
                if script is None:
                    text = _text(files.script)
                    for index, edit in enumerate(edits, 1):
                        count = text.count(edit.old) if edit.old else 0
                        if count != 1:
                            raise EditsInvalid(
                                index,
                                f"the old text stands {count} times in the script; "
                                "give more of the text around it",
                            )
                        text = text.replace(edit.old, edit.new, 1)
                    script = parsed(text, path=str(files.script))
                selected = source or _source(previous)
                # An edited local script does not gain model-selection authority.
                if source is None:
                    selected = replace(selected, kind="resumed")
                chosen_args = args if args_given else _args(files.args)
                chosen_args = cast(JsonValue, json.loads(json.dumps(chosen_args, allow_nan=False)))
                request = StartRequest(
                    script,
                    selected,
                    chosen_args,
                    call_id,
                    ask_merge=ask_merge or user_requested or previous.ask_merge,
                    consented=previous.consented if consented is None else consented,
                )
                lease = _narrow(info.policy, previous)
                visible = info.tools
                if previous.tools is not None:
                    visible = (
                        frozenset(previous.tools)
                        if visible is None
                        else visible & frozenset(previous.tools)
                    )
                info = replace(
                    info, sandbox=lease.sandbox, plan=lease.plan, tools=visible, policy=lease
                )
                record = self._record(parent, info, request, previous, reuse_all=reuse_all)
                replay = read_journal(files.journal, previous.id)
                successor = self._store.create(record, script.source, chosen_args)
                successor_lock = self._store.lock(successor)
                if successor_lock is None:
                    raise RunError("RUN_ELSEWHERE", "Another process took the prepared successor.")
                try:
                    # No Run.begin, journal issuance or agent may precede this durable link.
                    self._store.write(files, previous.model_copy(update={"resumed_by": record.id}))
                except BaseException:
                    successor_lock.release()
                    self._discard_prepared(successor, record)
                    raise
                return self._activate(record, successor, successor_lock, request, info, replay)
            finally:
                lock.release()

    @staticmethod
    def _prepared(record: RunRecord) -> bool:
        return (
            record.status == "starting"
            and record.started_at is None
            and record.resumed_from is not None
        )

    def _discard_prepared(self, files: RunFiles, record: RunRecord) -> None:
        # Both callers discard only a successor that they know has never started.
        assert self._prepared(record)
        if files.journal.exists() and read_journal(files.journal, record.id).calls:
            raise RunError("RUN_STATE", "This successor has already issued work; it is retained.")
        allowed = {
            files.record,
            files.script,
            files.args,
            files.journal,
            files.lock,
            files.record.with_name("run.json.tmp"),
        }
        if any(
            path not in allowed or path.is_symlink() or path.is_dir()
            for path in files.directory.iterdir()
        ):
            raise RunError(
                "RUN_STATE", "The prepared directory contains other files; it is retained."
            )
        for path in allowed:
            path.unlink(missing_ok=True)
        files.directory.rmdir()

    def _scan(self, cwd: Path) -> list[tuple[RunFiles, RunRecord]]:
        found: list[tuple[RunFiles, RunRecord]] = []
        for path in self._store.workspace(cwd).glob("*/run.json"):
            try:
                found.append(self._read(cwd, path.parent.name))
            except RunError as error:
                logger.warning("%s", error)
        found.sort(key=lambda pair: (pair[1].created_at, pair[1].id), reverse=True)
        return found

    async def _recovered(self, cwd: Path) -> list[tuple[RunFiles, RunRecord]]:
        async with self._starting:
            found = await asyncio.to_thread(self._scan, cwd)
            kept: list[tuple[RunFiles, RunRecord]] = []
            for files, record in found:
                if record.id in self._live:
                    kept.append((files, self._live[record.id].record))
                    continue
                try:
                    if self._prepared(record):
                        recovered = await self._prepared_again(files, record)
                        if recovered is None:
                            continue
                    else:
                        recovered = await asyncio.to_thread(self._store.interrupted, files, record)
                except Exception:
                    # One record that cannot be recovered is listed as it stands on disk,
                    # and never keeps the others from being listed or adopted.
                    logger.exception("Could not recover workflow %s", record.id)
                    run = self._live.get(record.id)
                    recovered = record if run is None else run.record
                kept.append((files, recovered))
            return kept

    async def _prepared_again(self, files: RunFiles, record: RunRecord) -> RunRecord | None:
        assert record.resumed_from is not None
        try:
            old_files, _ = self._read(Path(record.cwd), record.resumed_from)
        except RunError:
            logger.warning(
                "Prepared run %s has no readable ancestor; retained without execution", record.id
            )
            return record
        old_lock = self._store.lock(old_files)
        if old_lock is None:
            return record
        lock: FileLock | None = None
        try:
            lock = self._store.lock(files)
            if lock is None:
                return record
            record = self._store.read(files)
            old = self._store.read(old_files)
            if not self._prepared(record):
                return record
            if old.resumed_by != record.id:
                lock.release()
                lock = None
                self._discard_prepared(files, record)
                return None
            parent = self._adopted.get(record.parent_session)
            if (
                parent is None
                or parent.session.closed
                or self._closing
                or not self._config.enabled
                or parent.id not in self._prepared_ready
            ):
                # Kept as it was prepared; switched on again, the next adoption begins it.
                return record
            self._room(parent)
            info = await self._parent(parent, record)
            info = replace(info, task_seq=record.task_seq, request=record.request)
            # Fresh policy is always narrower; execution keeps the already linked identity.
            record = record.model_copy(
                update={
                    "sandbox": info.sandbox,
                    "plan": info.plan,
                    "policy": PolicyLeaseRecord.of(info.policy),
                    "tools": None if info.tools is None else tuple(sorted(info.tools)),
                    "call": CallRecord.of(info.call),
                }
            )
            self._store.write(files, record)
            script = parsed(_text(files.script), path=str(files.script))
            request = StartRequest(
                script,
                _source(record),
                _args(files.args),
                record.call_id,
                consented=record.consented,
            )
            replay = read_journal(old_files.journal, old.id)
            taken = lock
            lock = None
            run = self._activate(record, files, taken, request, info, replay)
            return run.record
        finally:
            if lock is not None:
                lock.release()
            old_lock.release()

    async def archive(self, cwd: Path, run_id: str, archived: bool = True) -> None:
        """Hide an ended run without removing history, results or worktrees."""

        def update() -> None:
            files, _ = self._read(cwd, run_id)
            lock = self._store.lock(files)
            if lock is None:
                raise RunError("RUN_STATE", "Wait for the workflow to finish before archiving it.")
            try:
                _, record = self._read(cwd, run_id)
                if record.status in LIVE:
                    raise RunError("RUN_STATE", "This workflow has not finished yet.")
                self._store.write(files, record.model_copy(update={"archived": archived}))
            finally:
                lock.release()

        await asyncio.to_thread(update)

    async def listed(
        self, cwd: Path, *, superseded: bool = False, archived: bool = False
    ) -> tuple[RunSummary, ...]:
        """List live and stored runs, repairing abandoned records without forking resumes."""
        found = await self._recovered(cwd)
        return tuple(
            self._live[record.id].summary()
            if record.id in self._live
            else summary_of(record, here=False)
            for _, record in found
            if (superseded or record.resumed_by is None) and (archived or not record.archived)
        )

    async def result_preview(self, cwd: Path, run_id: str) -> str | None:
        """Read a bounded preview of a returned value without changing the stored result."""
        files, record = self._read(cwd, run_id)
        if not record.returned:
            return None

        def preview() -> str | None:
            try:
                with files.result.open(encoding="utf-8") as source:
                    data = source.read(65537)
                if len(data) > 65536:
                    return data[:65536] + "…"
                return json.dumps(json.loads(data), ensure_ascii=False, indent=2)[:65536]
            except (OSError, ValueError, RecursionError):
                return None

        return await asyncio.to_thread(preview)

    async def detail(
        self, cwd: Path, run_id: str
    ) -> tuple[RunSummary, tuple[AgentRow, ...], tuple[str, ...], str, JsonValue]:
        """Read a complete run view, its final 200 log lines, source and arguments."""
        await self._recovered(cwd)
        files, record = self._read(cwd, run_id)
        run = self._live.get(run_id)

        def read() -> tuple[tuple[str, ...], str, JsonValue]:
            from collections import deque

            lines: tuple[str, ...] = ()
            if files.log.exists():
                with files.log.open(encoding="utf-8") as log:
                    lines = tuple(line.rstrip("\n") for line in deque(log, maxlen=200))
            return lines, _text(files.script), _args(files.args)

        lines, source, args = await asyncio.to_thread(read)
        return (
            summary_of(record, here=False) if run is None else run.summary(),
            _rows(record) if run is None else run.rows(),
            lines,
            source,
            args,
        )

    async def save(
        self, cwd: Path, run_id: str, name: str, *, home: bool = False, replace: bool = False
    ) -> Path:
        """Save the script of a run as a workflow of the project, or of the user with ``home``.

        Only a person asks this, through a frontend; no tool of a model can.

        Raises:
            RunError: The run is not one of this workspace.
            SaveRefused: The script cannot be read, or the name or the place does not allow it.
        """
        files, _ = self._read(cwd, run_id)
        try:
            text = await asyncio.to_thread(_text, files.script)
        except (OSError, UnicodeDecodeError, RunStoreError) as error:
            raise SaveRefused(
                "script", f"The script of workflow {run_id} cannot be read: {error}"
            ) from error
        return await self.saved.save(cwd, name, text, home=home, replace=replace)

    def adopted(self, agent: Agent) -> None:
        """Remember explicit frontend ownership and start recovery/delivery in the background."""
        if self._closing:
            return
        previous = self._ready.get(agent)
        if self._adopted.get(agent.id) is agent and previous is not None and not previous.done():
            return
        self._adopted[agent.id] = agent
        self._prepared_ready.discard(agent.id)
        # Recovery is owed before binding, so a failed binding cannot leave an adopted
        # conversation that starts workflows without it.
        self._adopting(agent)
        self.bind_optional()

    def _adopting(self, agent: Agent) -> asyncio.Task[None]:
        task = asyncio.create_task(self._adopt(agent))
        self._ready[agent] = task
        self._adoptions.add(task)
        task.add_done_callback(self._adoption_finished)
        return task

    def _adoption_finished(self, task: asyncio.Task[None]) -> None:
        self._adoptions.discard(task)
        if not task.cancelled() and (error := task.exception()) is not None:
            logger.error("Workflow adoption or scope cleanup failed: %s", error)

    async def _adoption_ready(self, parent: Agent) -> None:
        self._eligible(parent)
        # Adoption owes a recovery task before it makes a conversation eligible.
        task = self._ready[parent]
        try:
            await asyncio.shield(task)
        except Exception:
            # A failed recovery is not remembered: it is tried again now, and
            # again at the next start if it fails once more.
            self._eligible(parent)
            again = self._ready[parent]
            if again is task:
                again = self._adopting(parent)
            try:
                await asyncio.shield(again)
            except Exception as error:
                raise RunError(
                    "RUN_STATE", f"Workflow recovery has not completed: {error}"
                ) from error
        self._eligible(parent)

    async def _adopt(self, agent: Agent) -> None:
        try:
            records = await asyncio.to_thread(self._scan, agent.cwd)
            for _, record in records:
                if record.parent_session != agent.id:
                    continue
                self._remember_usage(record)
                await self._reconcile(record)
            self._observe(agent.session)
            if self._adopted.get(agent.id) is not agent or agent.session.closed:
                return
            self._prepared_ready.add(agent.id)
            await self._recovered(agent.cwd)
            await self._deliver_parent(agent)
        except Exception:
            logger.exception("Could not recover workflows for conversation %s", agent.id)
            raise

    async def _reconcile(self, record: RunRecord) -> None:
        cwd = Path(record.cwd)
        # An agent that worked elsewhere, as in a worktree, kept its session under that place.
        await self._spending(cwd).reconcile(
            SpendScope(record.parent_session, record.task_seq, record.chain_id),
            tuple(
                (row.session_id, cwd if row.cwd is None else Path(row.cwd))
                for row in record.agents
                if row.session_id is not None
            ),
        )

    def _end_from_record(self, files: RunFiles, record: RunRecord) -> RunEnd:
        result = _args(files.result) if record.returned else None
        return RunEnd(
            record.status,
            record.detail,
            result,
            files.result if record.returned else None,
            summary_of(record, here=False),
        )

    def _notice(self, files: RunFiles, record: RunRecord, end: RunEnd | None = None) -> str:
        from .notices import notice_of

        return notice_of(record, self._end_from_record(files, record) if end is None else end)

    async def _finished(self, run: Run) -> None:
        end: RunEnd | None = None
        failure: Exception | None = None
        try:
            try:
                end = await run.ended()
            except Exception as error:
                failure = error
            finally:
                # ended() may report its result before a slow runner releases its resources.
                try:
                    await run.cleaned()
                except Exception as error:
                    failure = error
            record = run.record
            files = self._store.files(run.parent.cwd, run.id)
            self._dirty.discard(run.id)
            if end is not None:
                end = replace(
                    end, status=record.status, detail=record.detail, summary=run.summary()
                )
            notice = self._notice(files, record, end)
            lock = self._store.lock(files)
            if lock is not None:
                try:
                    # A resume may have added resumed_by since cleaned released the run lock.
                    current = self._store.read(files)
                    self._store.write(
                        files,
                        current.model_copy(
                            update={
                                "notice": current.notice
                                or NoticeRecord(text=notice, delivered=False),
                            }
                        ),
                    )
                finally:
                    lock.release()
            self._ctx.emit(WORKFLOW_ENDED, RunEnded(run.summary(), notice))
            parent = self._adopted.get(run.parent_session_id)
            if parent is not None and not parent.session.closed:
                await self._deliver_parent(parent)
            if failure is not None:
                raise failure
        except Exception:
            logger.exception(
                "Could not finish workflow %s; its record remains available for recovery", run.id
            )
            raise
        finally:
            self._live.pop(run.id, None)
            self._dirty.discard(run.id)
            self._status.pop(run.id, None)
            self._written.pop(run.id, None)

    @staticmethod
    def _ended_event(record: RunRecord, files: RunFiles) -> WorkflowEndedEvent:
        return WorkflowEndedEvent(
            run_id=record.id,
            name=record.name,
            status=record.status,
            detail=record.detail,
            agents=len(record.agents),
            done=record.counts.done,
            failed=record.counts.failed,
            skipped=record.counts.skipped,
            cached=record.counts.cached,
            duration_ms=max(
                0, (record.ended_at or record.created_at) - (record.started_at or record.created_at)
            ),
            usage=record.usage.runtime(),
            money=tuple(Money(currency=k, amount=v) for k, v in record.money.items()),
            unpriced=record.unpriced,
            result=str(files.result) if record.returned else None,
            kept=tuple(item.path for item in record.all_kept),
        )

    def _accounted(self, parent: Agent, files: RunFiles, record: RunRecord, text: str) -> None:
        """Complete a partial delivery from its durable log marker without charging twice."""
        session = parent.session
        marker = next(
            (
                event.seq
                for event in session.events
                if isinstance(event.data, WorkflowEndedEvent) and event.data.run_id == record.id
            ),
            None,
        )
        if marker is None:
            ended = self._ended_event(record, files)
            marker = session.append(ended).seq
            # Told where the mark is written: a delivery completed after a crash finds it.
            told: dict[str, JsonValue] = {
                "run_id": record.id,
                "name": record.name,
                "status": record.status,
            }
            if ended.result is not None:
                told["result"] = ended.result
            self._moment(parent, record.id, "WorkflowEnd", told)
        after: list[EventData] = []
        for event in session.events[marker + 1 :]:
            if isinstance(event.data, WorkflowEndedEvent):
                break
            after.append(event.data)
        has_aside = any(
            isinstance(data, AsideEvent) and data.purpose == "workflow" for data in after
        )
        has_spent = any(
            isinstance(data, SpentElsewhereEvent) and data.purpose == "workflow" for data in after
        )
        if not has_aside:
            if (
                not has_spent
                and self._sessions.kinds.get(SpentElsewhereEvent.event_type) is SpentElsewhereEvent
            ):
                session.append(
                    SpentElsewhereEvent(
                        purpose="workflow",
                        amounts=tuple(Money(currency=k, amount=v) for k, v in record.money.items()),
                        unpriced=record.unpriced,
                    )
                )
            session.append(AsideEvent(purpose="workflow", usage=record.usage.runtime()))
        if record.delivery != "background":
            return
        delivered = any(
            isinstance(event.data, InboxSplicedEvent)
            and any(
                item.source == "workflow"
                and "\n".join(block.text for block in item.message.content) == text
                for item in event.data.added
            )
            for event in session.events[marker + 1 :]
        )
        if not delivered:
            if record.stop_cause in {"user", "process"}:
                parent.inject(text, source="workflow")
            else:
                parent.followup(text, source="workflow")

    def _moment(
        self, parent: Agent, run_id: str, event: str, told: Mapping[str, JsonValue]
    ) -> None:
        """Run the hooks of a moment of a run for its conversation, after those of its start.

        Neither the run nor what its conversation is told waits for them, and nobody is given
        what they write. The service waits for them when it closes.
        """
        before = self._moments.get(run_id)
        moment = Moment(parent.session, parent.cwd, event, dict(told))

        async def tell() -> None:
            if before is not None:
                # The hooks of a start finish before those of the end of that run begin.
                await asyncio.wait((before,))
            await self._ctx.parallel(MOMENT, moment)

        task = asyncio.create_task(tell())
        self._moments[run_id] = task
        task.add_done_callback(lambda done: self._moment_told(run_id, done))

    def _moment_told(self, run_id: str, task: asyncio.Task[None]) -> None:
        # The kernel logs a listener that fails, so nothing of a hook ends this task with it.
        if self._moments.get(run_id) is task:
            del self._moments[run_id]

    async def _deliver_parent(self, parent: Agent) -> None:
        # A partial delivery is completed before the next workflow's marker is appended.
        async with self._delivering.setdefault(parent.id, asyncio.Lock()):
            if parent.session.closed or self._adopted.get(parent.id) is not parent:
                return
            found = await asyncio.to_thread(self._scan, parent.cwd)
            for files, record in reversed(found):
                if record.parent_session != parent.id or record.status in LIVE:
                    continue
                if record.notice is not None and record.notice.delivered:
                    continue
                lock = self._store.lock(files)
                if lock is None:
                    # Preserve order for retry; another process may be linking a resume.
                    return
                try:
                    current = self._store.read(files)
                    if current.notice is not None and current.notice.delivered:
                        continue
                    notice = current.notice or NoticeRecord(
                        text=self._notice(files, current), delivered=False
                    )
                    current = current.model_copy(update={"notice": notice})
                    self._store.write(files, current)
                    self._accounted(parent, files, current, notice.text)
                    await parent.session.flush()
                    self._store.write(
                        files,
                        current.model_copy(
                            update={
                                "notice": notice.model_copy(update={"delivered": True}),
                            }
                        ),
                    )
                finally:
                    lock.release()

    async def close(self) -> None:
        """Stop the service and wait through real cleanup, even beyond the warning deadline."""
        self._closing = True
        for run in self._live.values():
            if run.status in LIVE and run.status != "stopping":
                try:
                    run.stop("The program ended.", cause="process")
                except Exception:
                    # A failed disk write must not prevent the other runs from being stopped.
                    logger.exception("Could not request workflow %s to stop", run.id)
        tasks = tuple(self._finishing.values()) + tuple(self._adoptions)
        if tasks:
            _, pending = await asyncio.wait(tasks, timeout=CLEANUP_WARNING_SECONDS)
            if pending:
                logger.warning(
                    "Still waiting for %s workflow cleanup tasks after %s seconds",
                    len(pending),
                    CLEANUP_WARNING_SECONDS,
                )
            results = await asyncio.gather(*tasks, return_exceptions=True)
            for result in results:
                if isinstance(result, BaseException):
                    logger.error("Workflow cleanup reported: %s", result)
        # The ends of the runs that were stopped above are told to the hooks as well.
        warned = False
        while telling := [task for task in self._moments.values() if not task.done()]:
            _, pending = await asyncio.wait(
                telling, timeout=None if warned else CLEANUP_WARNING_SECONDS
            )
            if pending and not warned:
                warned = True
                logger.warning(
                    "Still waiting for the hooks of %s workflows after %s seconds",
                    len(pending),
                    CLEANUP_WARNING_SECONDS,
                )
        if self._ticker is not None:
            self._dirty.clear()
            await self._ticker
        self._finishing.clear()
        self._adopted.clear()
