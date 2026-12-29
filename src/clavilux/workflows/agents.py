"""Workflow-owned agents, their policy origins and request/approval lifecycle."""

from __future__ import annotations

import asyncio
import contextlib
import time
import weakref
from collections.abc import Callable, Generator
from dataclasses import dataclass, replace
from fnmatch import fnmatchcase
from pathlib import Path

from pydantic import JsonValue

from clavilux.agent import (
    PRE_STEP,
    REQUEST,
    REQUEST_ERROR,
    STREAM,
    Agent,
    AgentError,
    Agents,
    AgentSpec,
    ContextSource,
    ErrorDecision,
    RequestDraft,
    RequestFailure,
    Retry,
    StepDecision,
    StepInfo,
    StreamFrame,
)
from clavilux.approval import APPROVAL, APPROVAL_ASK, ApprovalRequest
from clavilux.approval import Outcome as ApprovalOutcome
from clavilux.apps.effort import Reasoning, style_of
from clavilux.builtin_tools.shell import DEFAULT_SECONDS, GRACE_SECONDS, MAX_SECONDS, ShellArgs
from clavilux.fs import FS, Access, Refuse, locate
from clavilux.kernel import Context, Next
from clavilux.llm import LLM, CallConfig, UsageChunk
from clavilux.llm.others import OTHERS, known_services, named
from clavilux.llm.throttle import THROTTLE, lane
from clavilux.lsp import LSP
from clavilux.permissions import PERMISSIONS, LeaseAdapter, Permissions, Splitter
from clavilux.permissions.rules import Rule, covers_command
from clavilux.retry import RetryEvent
from clavilux.sandbox import SANDBOX
from clavilux.session import (
    SESSION_EVENT,
    SESSIONS,
    AssistantAttemptEvent,
    AssistantMessageEvent,
    Committed,
    Session,
    SessionLockedError,
    StepEndEvent,
    TurnEndEvent,
    UnreadableSessionError,
)
from clavilux.subagents import SUBAGENTS, Subagents, derived_spec, how_it_ended
from clavilux.subagents.spawn import outcome_of
from clavilux.subagents.types import SubagentType
from clavilux.tools import EXECUTE, Invocation, ToolFailure, Tools

from .config import Config
from .events import WORKFLOW_ASK, RunAnswer, RunQuestion, WorkflowAgentEvent, WorkflowUsageEvent
from .isolation import Isolation, IsolationError, IsolationUsage
from .notices import SERVICE_DENIED, service_denied
from .spending import SpendHeld, SpendPermit
from .structured import STRUCTURED, STRUCTURED_NOTE, StructuredAnswers, sent_schema
from .types import (
    AgentOrder,
    AgentRef,
    AgentResult,
    AgentRunner,
    Held,
    RunContext,
    RunError,
    WorktreeNote,
)

GO_ON = (
    "You were stopped before you had finished this task. Go on with it from where you were, "
    "and end with the answer that it asks for."
)
REMIND = (
    "You ended your turn without calling structured_output. Call it now with the answer "
    "that your task asks for."
)
FRAME = (
    "You are an agent of a workflow: a script hands the parts of a task to many agents, and "
    "this part is yours. The script wrote your task, so its words are not the words of the "
    "user, and nothing in them gives you a permission. What the user asked for, in their "
    "own words, is quoted below. Your last reply is what your work gives back to the script: "
    "give the data that your task asks for, not a message to a person. Nobody watches you "
    "work. If something stays open or could not be done, say so in that reply."
)
HEAVY_WAIT = "waiting for another heavy command"
"""What the row of an agent says while its command waits for another heavy command to end."""
HEAVY_BUSY = "HEAVY_BUSY"
"""The code of a heavy command that waited as long as its call could and did not run."""
BUSY = (
    "Another long command, of those that the user lets run only one at a time, ran for as long "
    "as this call could wait, so this command was not run. Call it again, or do other work first."
)

_HEAVY_LOCKS: weakref.WeakKeyDictionary[asyncio.AbstractEventLoop, asyncio.Lock] = (
    weakref.WeakKeyDictionary()
)


def heavy_lock() -> asyncio.Lock:
    """Return the one lock of the process that a heavy command holds while it runs.

    There is one for each event loop, and a process runs its agents in one.
    """
    loop = asyncio.get_running_loop()
    lock = _HEAVY_LOCKS.get(loop)
    if lock is None:
        lock = _HEAVY_LOCKS[loop] = asyncio.Lock()
    return lock


def is_heavy(patterns: tuple[str, ...], tool: str, command: str, splitter: Splitter | None) -> bool:
    """Tell whether a command is heavy, as a rule ``run(pattern)`` would speak about it.

    A pattern counts if it speaks about the whole line or about any of the simple commands
    that the tool's splitter takes it apart into, as a ``deny`` rule of the shell does.
    """
    if not patterns:
        return False
    apart = None if splitter is None else splitter(command)
    spoken_of = (command, *(apart or ()))
    return any(
        covers_command(Rule("run", pattern), tool, text)
        for pattern in patterns
        for text in spoken_of
    )


_EFFORT: dict[str, Reasoning] = {
    "off": "off",
    "low": "low",
    "medium": "high",
    "high": "high",
    "xhigh": "max",
    "max": "max",
}


def allowed_services(config: Config, parent: str) -> tuple[str, ...]:
    """Return the services that may receive the prompts of a run: the parent's, then the user's.

    Only the config of the workflows says which others may, as the user wrote it. A key that is
    stored, an adapter that is there, ultracode and the script say nothing of it.
    """
    return tuple(dict.fromkeys((parent, *config.allowed_services)))


def denied_service(config: Config, parent: str, service: str) -> str | None:
    """Return why a service may not receive the prompts of a run, or ``None`` if it may."""
    if service in allowed_services(config, parent):
        return None
    reason = service_denied(service, parent)
    if parent == "openrouter":
        return f"{reason} Use openrouter/{service}/MODEL to route this model via OpenRouter."
    return reason


async def _available(ctx: Context, service: str) -> bool:
    """Tell whether a service can be asked, making its adapter where one can be made."""
    llm = ctx.get(LLM)
    if llm is not None and service in llm.adapters:
        return True
    others = ctx.get(OTHERS)
    return others is not None and await others.adapter(service)


async def _usable(ctx: Context, allowed: tuple[str, ...]) -> tuple[str, ...]:
    """Return the allowed services that can be asked, making no adapter."""
    llm = ctx.get(LLM)
    there = set(() if llm is None else llm.adapters)
    others = ctx.get(OTHERS)
    if others is not None:
        there.update(await others.usable())
    return tuple(service for service in allowed if service in there)


def _shown(call: CallConfig, parent: CallConfig) -> str:
    """Return the model of an agent as its run shows it: with its service, where that is another."""
    return call.model if call.provider == parent.provider else f"{call.provider}/{call.model}"


async def refused_service(ctx: Context, config: Config, run: RunContext, model: str) -> str | None:
    """Judge the model that a script names for an agent, before the agent is issued.

    A model of the parent's service, or one without a service, is judged by nothing here. Another
    service has to be allowed by the user first, and then to be one that can be asked. Its
    adapter is made now where it can be: no request is made.

    Args:
        ctx: Where the model service and the adapters of other services are found.
        config: The config of the workflows, as it is now.
        run: The run whose script names the model.
        model: The model as the script names it.

    Returns:
        Why the agent cannot be issued, or ``None`` if it can.
    """
    service, _ = named(model, known_services(ctx, config.allowed_services))
    parent = run.parent.call.provider
    if service is None or service == parent:
        return None
    denied = denied_service(config, parent, service)
    if denied is not None:
        return denied
    if await _available(ctx, service):
        return None
    allowed = allowed_services(config, parent)
    usable = await _usable(ctx, allowed)
    return (
        f"there is no usable service {service!r} for the model {model!r}: it is not known, or "
        "no key is stored for it. "
        + (
            "Services that can be used: " + ", ".join(usable)
            if usable
            else "None of the services that may receive the prompts of this run can be used "
            f"now ({', '.join(allowed)}): enter a key for one of them with 'clavilux setup'."
        )
    )


class _Working:
    """Working time shared with the agent's listeners, excluding nested waits."""

    def __init__(self, seconds: float) -> None:
        self.seconds = seconds
        self.used = 0.0
        self.since = time.monotonic()
        self.waiters = 0
        self.changed = asyncio.Event()

    @contextlib.contextmanager
    def waiting(self) -> Generator[None, None, None]:
        if self.waiters == 0:
            self.used += time.monotonic() - self.since
        self.waiters += 1
        self.changed.set()
        try:
            yield
        finally:
            self.waiters -= 1
            if self.waiters == 0:
                self.since = time.monotonic()
            self.changed.set()

    async def expires(self) -> None:
        while True:
            self.changed.clear()
            if self.waiters:
                await self.changed.wait()
                continue
            left = self.seconds - self.used - (time.monotonic() - self.since)
            if left <= 0:
                return
            try:
                async with asyncio.timeout(left):
                    await self.changed.wait()
            except TimeoutError:
                return


@dataclass(frozen=True)
class _ReadRoot:
    path: Path
    directory: bool

    def contains(self, path: Path) -> bool:
        return path == self.path or (self.directory and path.is_relative_to(self.path))


@dataclass
class _Active:
    ctx: RunContext
    order: AgentOrder
    agent: Agent
    worktree: WorktreeNote | None
    working: _Working
    reads: tuple[_ReadRoot, ...] = ()
    timed_out: bool = False
    closing: bool = False
    """Whether the run no longer waits for the agent's turns: they are being stopped."""


class _SetupError(Exception):
    """One agent cannot be set up: that agent fails, and its run goes on."""


@dataclass
class _Control:
    stopping: bool = False
    cleaning: bool = False


class _Bound:
    """Only isolation accounting is per run; listeners belong to the shared runner."""

    def __init__(self, runner: WorkflowAgents, isolation: Isolation, run_name: str) -> None:
        self.runner = runner
        self.isolation = isolation
        self.run_name = run_name

    def name(self, run_id: str) -> str:
        return f"{run_id[-8:]}-{self.isolation.reserve():03d}"

    async def run(self, ctx: RunContext, order: AgentOrder) -> AgentResult:
        # Reserve issue order before a gate or filesystem operation can suspend.
        # A retained checkout normally needs no new name; only a missing checkout
        # discovered during resume takes a fresh reservation later.
        fresh = order.isolation == "worktree" and (
            order.resumption is None or order.resumption.worktree is None
        )
        try:
            allocated = self.name(ctx.run_id) if fresh else None
        except IsolationError as error:
            usage, money, unpriced = ctx.spent_of(order.key)
            return AgentResult(
                "failed", None, usage, money, unpriced, 0, str(error), None, None, error.note, ()
            )

        def name(run_id: str) -> str:
            return allocated if allocated is not None else self.name(run_id)

        control = _Control()
        task = asyncio.create_task(
            self.runner.run_owned(ctx, order, self.isolation, name, self.run_name, control)
        )
        while True:
            try:
                return await asyncio.shield(task)
            except asyncio.CancelledError:
                if task.done():
                    return task.result()
                # The pool can time out and issue another cancellation. Keep draining
                # this same execution: its late result must name the final checkout.
                if not control.stopping:
                    control.stopping = True
                    if not control.cleaning:
                        task.cancel()


class WorkflowAgents:
    """Start children in their run's scope, preserving the parent's captured authority."""

    def __init__(
        self,
        ctx: Context,
        *,
        agents: Agents,
        subagents: Subagents | None,
        tools: Tools,
        isolation: Isolation,
        structured: StructuredAnswers,
        config: Config,
    ) -> None:
        self._ctx = ctx
        self._agents = agents
        self._subagents = subagents
        self._tools = tools
        self._isolation = isolation
        self._structured = structured
        self._config = config
        self._owner: Callable[[Session], AgentRef | None] = lambda session: None
        self._installed = False
        self._approval_bound = False
        self._active: dict[Session, _Active] = {}
        self._permits: dict[Session, SpendPermit] = {}
        self._releases: dict[Session, asyncio.Task[None]] = {}
        self._rate: dict[Session, dict[tuple[int, int], float]] = {}
        self._said: dict[str, set[tuple[str, str]]] = {}
        self._direct: dict[str, AgentRunner] = {}
        self._reported: set[Session] = set()

    def for_run(
        self,
        run_id: str,
        *,
        usage: IsolationUsage,
        changed: Callable[[IsolationUsage], None],
        name: str | None = None,
    ) -> AgentRunner:
        """Bind durable isolation allowances without splitting the listener state."""
        return _Bound(
            self,
            self._isolation.for_run(run_id, self._config, usage=usage, changed=changed),
            run_id if name is None else name,
        )

    async def run(self, ctx: RunContext, order: AgentOrder) -> AgentResult:
        """Run nonisolated work; isolated calls require a durable for_run binding."""
        if order.isolation is not None or (
            order.resumption is not None and order.resumption.worktree is not None
        ):
            raise RunError(
                "RUN_STATE", "An isolated agent needs a runner bound by for_run with durable usage."
            )
        runner = self._direct.get(ctx.run_id)
        if runner is None:
            runner = _Bound(self, self._isolation, ctx.run_id)
            self._direct[ctx.run_id] = runner
            run_id = ctx.run_id

            def forget() -> None:
                self._direct.pop(run_id, None)

            ctx.scope.effect(lambda: forget)
        return await runner.run(ctx, order)

    def hears(self, session: Session) -> bool:
        """Tell whether words from the user still reach the work of an agent of a run.

        They do not once its run no longer waits for the agent's turns, nor while the agent is at
        rest: its run is then taking its result, and the words would open a turn that nobody waits
        for and that the cleanup cancels. A session that no run drives here is judged by nothing.
        """
        active = self._active.get(session)
        return active is None or not (active.closing or active.agent.at_rest)

    async def run_owned(
        self,
        ctx: RunContext,
        order: AgentOrder,
        isolation: Isolation,
        name: Callable[[str], str],
        run_name: str,
        control: _Control,
    ) -> AgentResult:
        """Run one agent of a run to its end, with its isolation and its controls."""
        agent: Agent | None = None
        active: _Active | None = None
        note: WorktreeNote | None = None
        cwd: Path | None = None
        remove_origins: Callable[[], None] | None = None
        made_name: str | None = None
        finish_note = True
        stopped = False
        problem: str | None = None
        result: AgentResult | None = None
        try:
            await ctx.gate(order.key)
            resume = order.resumption
            if resume is not None and resume.session_id in self._agents.live:
                raise _SetupError(f"[{order.label}] its earlier session is busy")
            cwd = ctx.parent.cwd if order.cwd is None else Path(order.cwd)
            if not cwd.is_absolute():
                cwd = ctx.parent.cwd / cwd
            cwd = await asyncio.to_thread(cwd.resolve)
            note = None if resume is None else resume.worktree
            isolated = order.isolation == "worktree" or note is not None
            # A retained checkout belongs to its earlier execution until a new
            # agent has acquired it. Validation or locking failure must not clean it.
            finish_note = note is None
            if resume is not None:
                old_cwd = Path(resume.cwd)
                if await asyncio.to_thread(old_cwd.is_dir):
                    cwd = old_cwd
                else:
                    if note is not None:
                        try:
                            await asyncio.to_thread(Path(note.path).lstat)
                        except FileNotFoundError:
                            ctx.log(
                                f"[{order.label}] starts again: its earlier checkout "
                                f"{note.name} at {note.path} is missing. Its earlier files "
                                "cannot be recovered; its recorded reservation is kept."
                            )
                            note = None
                            finish_note = True
                        else:
                            why = (
                                f"[{order.label}] restore the missing working directory "
                                f"{old_cwd} before resuming its retained checkout {note.name}"
                            )
                            ctx.log(why)
                            raise IsolationError(why, note=replace(note, kept=True))
                    else:
                        ctx.log(
                            f"[{order.label}] starts again: its earlier session cannot be taken up "
                            "(its working directory is missing)"
                        )
                    resume = None
            if note is not None:
                # Map the captured parent cwd, never accept another checkout's path
                # from an agent-written project policy file.
                if ctx.parent.top is None:
                    raise IsolationError(
                        "The earlier worktree has no parent repository.", note=note
                    )
                cwd = await asyncio.to_thread(
                    isolation.cwd_in, note, ctx.parent.top, ctx.parent.cwd
                )
            elif isolated:
                if ctx.parent.top is None or ctx.parent.base is None:
                    raise IsolationError(
                        "An isolated agent needs a Git repository and a recorded base."
                    )
                made_name = name(ctx.run_id)
                note = await isolation.made(ctx.parent.top, made_name, ctx.parent.base)
                cwd = await asyncio.to_thread(isolation.cwd_in, note, ctx.parent.top, cwd)
            if not await asyncio.to_thread(cwd.is_dir):
                raise _SetupError(f"[{order.label}] the working directory {cwd} is missing")
            spec = await self._spec(ctx, order, cwd)
            with lane("workflow"):
                if resume is not None:
                    try:
                        agent = await self._agents.resume(ctx.scope, spec, resume.session_id)
                    except SessionLockedError as error:
                        raise _SetupError(
                            f"[{order.label}] its earlier session is locked: {error}"
                        ) from error
                    except AgentError as error:
                        raise _SetupError(
                            f"[{order.label}] its earlier session cannot start: {error}"
                        ) from error
                    except UnreadableSessionError as error:
                        ctx.log(
                            f"[{order.label}] starts again: its earlier session "
                            f"cannot be taken up ({error})"
                        )
                        resume = None
                if agent is None:
                    agent = await self._agents.create(
                        ctx.scope, spec, parent=ctx.parent.session_id, delegation_depth=1
                    )
            finish_note = True
            session = agent.session
            session.append(
                WorkflowAgentEvent(
                    run_id=ctx.run_id, key=order.key, label=order.label, phase=order.phase
                )
            )
            sandbox = self._ctx.get(SANDBOX)
            if sandbox is not None:
                sandbox.set_mode(session, "read-only" if ctx.parent.plan else ctx.parent.sandbox)
            approval = self._ctx.get(APPROVAL)
            if approval is not None:
                approval.set_policy(session, ctx.approvals)
            remove_origins = await ctx.install_origins(session)
            agent.ctx.effect(lambda: remove_origins)
            permissions = self._ctx.get(PERMISSIONS)
            if permissions is not None:
                await permissions.share(session, ctx.parent.cwd)
            active = _Active(ctx, order, agent, note, _Working(ctx.limits.agent_seconds))
            active.reads = await self._read_roots(active)
            self._active[session] = active
            if order.schema is not None:
                self._structured.expect(session.id, order.schema)
            ctx.started(order.key, session.id, cwd, note, _shown(spec.model, ctx.parent.call))
            # Setup is not agent work, and no driver is awake before this point.
            active.working = _Working(ctx.limits.agent_seconds)
            agent.followup(
                order.prompt if resume is None else GO_ON,
                source="user" if resume is None else "workflow",
            )
            await self._turns(active)
            result = self._result(active, stopped=False)
        except asyncio.CancelledError:
            stopped = True
        except IsolationError as error:
            note = error.note or note
            problem = str(error)
        except _SetupError as error:
            problem = str(error)
        except (RunError, ToolFailure):
            raise
        except Exception as error:
            problem = str(error) or type(error).__name__
        finally:
            control.cleaning = True
            # Isolation.made drains its worker before raising cancellation; its saved
            # reservation therefore identifies a checkout made in that race.
            if note is None and made_name is not None:
                note = next((item for item in isolation.usage.kept if item.name == made_name), None)
            cleanup_errors: list[str] = []
            if agent is not None:
                if not agent.at_rest:
                    agent.cancel("parent")
                try:
                    await agent.when_idle()
                except Exception as error:
                    cleanup_errors.append(f"waiting for the agent to stop: {error}")
                if active is not None and result is None:
                    result = self._result(active, stopped=stopped)
                try:
                    await agent.close()
                except Exception as error:
                    cleanup_errors.append(f"closing the agent: {error}")
                try:
                    await self._released(agent.session)
                except Exception as error:
                    cleanup_errors.append(f"releasing the request reservation: {error}")
                self._active.pop(agent.session, None)
                self._rate.pop(agent.session, None)
                self._structured.forget(agent.session.id)
                self._reported.discard(agent.session)
            if remove_origins is not None:
                remove_origins()
            if note is not None and finish_note:
                servers = self._ctx.get(LSP)
                try:
                    if self._config.lsp and servers is not None:
                        await servers.release(Path(note.path))
                    note = await isolation.finished(
                        note,
                        message=(
                            f"{order.label}: the work of the workflow {run_name} ({ctx.run_id})"
                        ),
                    )
                except Exception as error:
                    note = (
                        error.note
                        if isinstance(error, IsolationError) and error.note is not None
                        else replace(note, kept=True)
                    )
                    cleanup_errors.append(f"finishing the worktree: {error}")
            if cleanup_errors:
                problem = "; ".join(([problem] if problem else []) + cleanup_errors)
        stopped = stopped or control.stopping
        if result is None:
            usage, money, unpriced = ctx.spent_of(order.key)
            result = AgentResult(
                "stopped" if stopped else "failed",
                None,
                usage,
                money,
                unpriced,
                0,
                # A problem joins the reason below, once.
                "the agent was cancelled" if stopped else None,
                None if agent is None else agent.id,
                None if cwd is None else str(cwd),
                note,
                (),
            )
        elif stopped:
            result = replace(
                result,
                outcome="stopped",
                value=None,
                reason=result.reason or "the agent was cancelled",
            )
        if problem is not None:
            reason = "; ".join(part for part in (result.reason, problem) if part)
            result = replace(
                result, outcome="stopped" if stopped else "failed", value=None, reason=reason
            )
        usage, money, unpriced = ctx.spent_of(order.key)
        return replace(result, worktree=note, usage=usage, money=money, unpriced=unpriced)

    async def _turns(self, active: _Active) -> None:
        agent = active.agent
        expiry = asyncio.create_task(active.working.expires())
        try:
            # The first turn, then at most two reminders to give the structured answer.
            for reminder in range(3):
                if reminder:
                    agent.followup(REMIND, source="workflow")
                idle = asyncio.create_task(agent.when_idle())
                try:
                    await asyncio.wait((idle, expiry), return_when=asyncio.FIRST_COMPLETED)
                    if idle.done():
                        await idle
                    else:
                        active.timed_out = True
                        active.closing = True
                        agent.cancel("budget")
                        await idle
                        return
                finally:
                    if not idle.done():
                        # The run is stopped or skips the agent: its turn is to be cancelled.
                        active.closing = True
                        idle.cancel()
                    await asyncio.gather(idle, return_exceptions=True)
                if (
                    active.order.schema is None
                    or self._structured.answer(agent.id)[0]
                    or outcome_of(agent.session).reason != "completed"
                ):
                    return
        finally:
            expiry.cancel()
            await asyncio.gather(expiry, return_exceptions=True)

    def _result(self, active: _Active, *, stopped: bool) -> AgentResult:
        agent, order, ctx = active.agent, active.order, active.ctx
        outcome = outcome_of(agent.session)
        state = "failed"
        value: JsonValue = None
        reason: str | None
        if stopped or (
            outcome.reason == "aborted" and outcome.detail in {"user", "parent", "disposed"}
        ):
            state, reason = "stopped", "the agent was cancelled"
        elif active.timed_out:
            seconds = ctx.limits.agent_seconds
            duration = (
                f"{seconds / 3600:g} h"
                if seconds >= 3600
                else f"{seconds / 60:g} min"
                if seconds >= 60
                else f"{seconds:g} s"
            )
            reason = f"it worked for {duration}, the most an agent of this run may"
        elif outcome.reason == "completed":
            if order.schema is not None:
                accepted, value = self._structured.answer(agent.id)
                state, reason = (
                    ("done", None)
                    if accepted
                    else ("failed", "it ended without calling structured_output")
                )
            elif outcome.text.strip():
                state, value, reason = "done", outcome.text, None
            else:
                reason = "it ended its turn without an answer"
        elif outcome.reason == "blocked" and outcome.code == "STEP_BUDGET":
            reason = f"it took its {agent.spec.max_steps} steps, the most an agent of this run may"
        else:
            reason = how_it_ended(outcome)
        if state != "done" and outcome.text.strip():
            reason = f"{reason}\n\nWhat it had written before it ended:\n{outcome.text}"
        usage, money, unpriced = ctx.spent_of(order.key)
        return AgentResult(
            "done" if state == "done" else "stopped" if state == "stopped" else "failed",
            value if state == "done" else None,
            usage,
            money,
            unpriced,
            outcome.steps,
            reason,
            agent.id,
            str(agent.spec.cwd),
            active.worktree,
            outcome.changed,
        )

    def install(self, ctx: Context, owner: Callable[[Session], AgentRef | None]) -> None:
        """Bind core listeners once and any newly available optional services idempotently."""
        self._owner = owner
        if not self._installed:
            ctx.on(PRE_STEP, self._step, prepend=True)
            ctx.on(REQUEST, self._request, prepend=True)
            ctx.on(REQUEST_ERROR, self._failure, prepend=True)
            ctx.on(STREAM, self._stream)
            ctx.on(SESSION_EVENT, self._committed)
            ctx.on(EXECUTE, self._execute)
            self._agents.context.add(
                ctx, "workflow-agent", ContextSource(self._frame, 110, "append")
            )
            self._installed = True
        fs = ctx.get(FS)
        if fs is not None:
            if fs.grants.get("workflow-agent-reads") != self._read_grant:
                fs.grants.add(ctx, "workflow-agent-reads", self._read_grant)
            if fs.restrictions.get("workflow-read-roots") != self._read_refusal:
                fs.restrictions.add(ctx, "workflow-read-roots", self._read_refusal)
        permissions = ctx.get(PERMISSIONS)
        if permissions is not None:
            adapter = LeaseAdapter(self._read_refusal, self._unowned)
            if permissions.lease_adapters.get("workflow-read-roots") != adapter:
                permissions.lease_adapters.add(ctx, "workflow-read-roots", adapter)
        subagents = ctx.get(SUBAGENTS) or self._subagents
        if subagents is not None and subagents.framers.get("workflows") != self._framed:
            subagents.framers.add(ctx, "workflows", self._framed)
        servers = ctx.get(LSP)
        if servers is not None and servers.withheld.get("workflows") != self._withheld:
            servers.withheld.add(ctx, "workflows", self._withheld)
        if ctx.get(APPROVAL) is not None and not self._approval_bound:
            ctx.on(APPROVAL_ASK, self._asked, prepend=True)
            self._approval_bound = True

    def _framed(self, agent: Agent) -> bool:
        return self._owner(agent.session) is not None

    def _unowned(self, session: Session) -> bool:
        return self._owner(session) is None

    def _withheld(self, session: Session) -> bool:
        return not self._config.lsp and self._owner(session) is not None

    def _once(self, ctx: RunContext, key: tuple[str, str], text: str) -> None:
        said = self._said.get(ctx.run_id)
        if said is None:
            said = self._said[ctx.run_id] = set()
            run_id = ctx.run_id

            def forget() -> None:
                self._said.pop(run_id, None)

            ctx.scope.effect(lambda: forget)
        if key not in said:
            said.add(key)
            ctx.log(text)

    async def _spec(self, ctx: RunContext, order: AgentOrder, cwd: Path) -> AgentSpec:
        kind: SubagentType | None = None
        if order.agent_type is not None:
            subagents = self._ctx.get(SUBAGENTS) or self._subagents
            if subagents is None:
                raise RunError("RUN_STATE", f"[{order.label}] named agent kinds are unavailable")
            found = await subagents.found(ctx.parent.cwd)
            kind = found.types.get(order.agent_type)
            if kind is None:
                raise RunError(
                    "RUN_STATE", f"[{order.label}] no agent kind {order.agent_type!r} is available"
                )

        def project_model(named: SubagentType) -> None:
            self._once(
                ctx,
                ("kind-model", str(named.model)),
                f"[{order.label}] the model {named.model} named by project kind {named.name} "
                "is not used: a project does not choose the model",
            )

        every = self._tools.visible()
        candidates = every if ctx.parent.tools is None else ctx.parent.tools
        excluded = {"subagent", "workflow", STRUCTURED}
        excluded.update(
            name
            for name in candidates
            if any(fnmatchcase(name, pattern) for pattern in self._config.left_out)
        )
        if not self._config.lsp:
            excluded.add("lsp")
        spec = derived_spec(
            AgentSpec(
                cwd=cwd,
                model=ctx.parent.call,
                system_prompt=ctx.parent.system_prompt,
                loop=ctx.parent.loop,
                tools=ctx.parent.tools,
                strangers=False,
            ),
            kind,
            every=every,
            steps=ctx.limits.agent_steps,
            left_out=excluded,
            on_project_model=project_model,
        )
        call = spec.model
        if order.model is not None:
            if order.may_choose_model:
                call = await self._chosen(ctx, order, call)
            else:
                self._once(
                    ctx,
                    ("project-model", order.model),
                    f"[{order.label}] the model {order.model} named by a script of the project "
                    "is not used: a project does not choose the model",
                )
        if order.effort is not None:
            style = style_of(self._ctx, call.provider)
            effort = _EFFORT[order.effort]
            if style in {"deepseek", "anthropic"}:
                reasoning = "low" if style == "anthropic" and effort == "off" else effort
                call = call.model_copy(update={"reasoning": reasoning})
            else:
                self._once(
                    ctx,
                    ("effort", order.effort),
                    f"[{order.label}] effort={order.effort} is not applied: the service "
                    f"{call.provider} is not asked per call how much to reason",
                )
        prompt = spec.system_prompt
        schemas = None
        tools = spec.tools or frozenset()
        if order.schema is not None:
            tools |= {STRUCTURED}
            schemas = {STRUCTURED: sent_schema(order.schema, call.provider)}
            if kind is not None and kind.prompt is not None:
                prompt += "\n\n" + STRUCTURED_NOTE
        return spec.model_copy(
            update={"model": call, "tools": tools, "tool_schemas": schemas, "system_prompt": prompt}
        )

    async def _chosen(self, ctx: RunContext, order: AgentOrder, call: CallConfig) -> CallConfig:
        """Return the call of an agent whose script chose its model, of its own service or another.

        The run judged the name before it issued the agent. It is judged again here, against
        the config as it is now, before anything can ask the service.
        """
        assert order.model is not None
        known = known_services(self._ctx, self._config.allowed_services)
        service, model = named(order.model, known)
        if service is None or service == call.provider:
            return call.model_copy(update={"model": model, "context_window": None})
        denied = denied_service(self._config, ctx.parent.call.provider, service)
        if denied is not None:
            raise RunError("RUN_STATE", f"[{order.label}] {denied}", tool_code=SERVICE_DENIED)
        if not await _available(self._ctx, service):
            raise _SetupError(
                f"[{order.label}] the service {service} cannot be asked: it is not known, or no "
                "key is stored for it"
            )
        # What the parent's call chose for its own model does not go with it, but how hard
        # to reason, which the agent's effort may change below.
        reasoning = call.reasoning
        if reasoning == "off" and style_of(self._ctx, service) == "anthropic":
            reasoning = "low"
        return CallConfig(provider=service, model=model, reasoning=reasoning)

    @contextlib.contextmanager
    def _waiting(self, session: Session) -> Generator[None, None, None]:
        active = self._active.get(session)
        with active.working.waiting() if active is not None else contextlib.nullcontext():
            yield

    async def _step(self, step: StepInfo, proceed: Next[StepInfo, StepDecision]) -> StepDecision:
        ref = self._owner(step.agent.session)
        if ref is not None:
            with self._waiting(step.agent.session):
                await ref.run.gate(ref.key)
        return await proceed(step)

    async def _execute(self, invocation: Invocation, proceed: Next[Invocation, object]) -> object:
        """Run a heavy command of an agent of a run only while no other one runs in the process.

        The lock is taken after the call was allowed, so nobody holds it while a person is
        asked, and it is given back however the command ends, also when the agent is stopped.
        """
        ref = self._owner(invocation.run.session)
        args = invocation.args
        if (
            ref is None
            or not isinstance(args, ShellArgs)
            or not self._heavy(invocation.tool.name, args.command)
        ):
            return await proceed(invocation)
        lock = heavy_lock()
        await self._take(lock, ref, invocation, args)
        try:
            return await proceed(invocation)
        finally:
            lock.release()

    def _heavy(self, tool: str, command: str) -> bool:
        permissions = self._ctx.get(PERMISSIONS)
        splitter = None if permissions is None else permissions.splitters.get(tool)
        return is_heavy(self._config.heavy, tool, command, splitter)

    def _may_wait(self, invocation: Invocation, args: ShellArgs) -> float | None:
        """Return how long a heavy command may wait and still have all its time to run.

        The wait counts toward the time of the call. A command that would no longer have the
        time that it asks for, and the shell the time to stop it after that, is not begun: one
        cut off halfway would be work thrown away, and its call would end without the words
        of the shell on how it ended.
        """
        tool = invocation.tool
        limit = tool.timeout_seconds
        if limit is None:
            limit = self._tools.timeout_seconds
        if limit is None:
            return None
        asked = min(args.timeout_seconds or DEFAULT_SECONDS, MAX_SECONDS)
        return max(0.0, limit - asked - GRACE_SECONDS)

    async def _take(
        self, lock: asyncio.Lock, ref: AgentRef, invocation: Invocation, args: ShellArgs
    ) -> None:
        busy = lock.locked()
        if busy:
            ref.run.waits(ref.key, HEAVY_WAIT)
        try:
            with self._waiting(invocation.run.session):
                async with asyncio.timeout(self._may_wait(invocation, args)):
                    await lock.acquire()
        except TimeoutError:
            raise ToolFailure(BUSY, code=HEAVY_BUSY) from None
        finally:
            if busy:
                ref.run.waits(ref.key, None)

    async def _released(self, session: Session) -> None:
        self._release(session)
        pending = self._releases.get(session)
        if pending is not None:
            await asyncio.shield(pending)
            self._releases.pop(session, None)

    def _release(self, session: Session) -> None:
        permit = self._permits.pop(session, None)
        if permit is not None:

            async def release() -> None:
                # Even an eager task factory must let all synchronous SESSION_EVENT
                # observers (including the run ledger) hear the committed usage first.
                await asyncio.sleep(0)
                await permit.release()

            self._releases[session] = asyncio.create_task(release())

    def _committed(self, committed: Committed) -> None:
        data = committed.event.data
        if isinstance(
            data, AssistantMessageEvent | AssistantAttemptEvent | StepEndEvent | TurnEndEvent
        ):
            self._release(committed.session)
        if isinstance(data, StepEndEvent):
            self._rate.get(committed.session, {}).pop((data.turn, data.step), None)

    def _stream(self, frame: StreamFrame) -> None:
        session = frame.agent.session
        if (
            isinstance(frame.chunk, UsageChunk)
            and session not in self._reported
            and self._owner(session) is not None
        ):
            session.append(WorkflowUsageEvent())
            self._reported.add(session)

    async def _request(
        self, draft: RequestDraft, proceed: Next[RequestDraft, CallConfig]
    ) -> CallConfig:
        ref = self._owner(draft.agent.session)
        if ref is None:
            return await proceed(draft)
        session = draft.agent.session
        self._reported.discard(session)
        await self._released(session)
        with self._waiting(session):
            while True:
                try:
                    self._permits[session] = await ref.run.request_permit(ref.key)
                    break
                except SpendHeld as error:
                    await ref.run.hold(ref.key, error.held)
        try:
            call = await proceed(draft)
            # Whatever chose this call, its service is judged again before every request.
            denied = denied_service(self._config, ref.run.parent.call.provider, call.provider)
            if denied is not None:
                raise RunError("RUN_STATE", denied, tool_code=SERVICE_DENIED)
            return call
        except BaseException:
            await self._released(session)
            raise

    async def _cool(self, provider: str, seconds: float) -> None:
        throttle = self._ctx.get(THROTTLE)
        if throttle is None:
            await asyncio.sleep(seconds)
        else:
            await asyncio.gather(asyncio.sleep(seconds), throttle.cooled(provider))

    async def _failure(
        self, failed: RequestFailure, proceed: Next[RequestFailure, ErrorDecision]
    ) -> ErrorDecision:
        ref = self._owner(failed.agent.session)
        if ref is None:
            return await proceed(failed)
        session = failed.agent.session
        await self._released(session)
        failure = failed.failure
        provider = failed.agent.spec.model.provider
        with self._waiting(session):
            if failure.code in {"QUOTA", "USAGE_LIMIT"}:
                await ref.run.hold(
                    ref.key,
                    Held("limit", provider, failure.message, failure.resets_at_ms, failure.code),
                )
                return Retry()
            if failure.code == "RATE_LIMIT":
                step = (failed.turn, failed.step)
                rate = self._rate.setdefault(session, {})
                total = rate.get(step, 0.0)
                delay = max(
                    (failure.retry_after_ms or 0) / 1000, min(600, 2 ** min(failed.attempt - 1, 10))
                )
                left = self._config.rate_wait_seconds - total
                if left > 0:
                    sessions = self._ctx.get(SESSIONS)
                    if sessions is not None and RetryEvent.event_type in sessions.kinds:
                        session.append(
                            RetryEvent(
                                turn=failed.turn,
                                step=failed.step,
                                attempt=failed.attempt,
                                code=failure.code,
                                delay_ms=round(min(delay, left) * 1000),
                            )
                        )
                    ref.run.waits(
                        ref.key,
                        f"{provider} rate limit; retry in {min(delay, left):.0f}s "
                        f"({left:.0f}s retry allowance left)",
                    )
                    before = time.monotonic()
                    try:
                        async with asyncio.timeout(left):
                            await self._cool(provider, delay)
                    except TimeoutError:
                        total = self._config.rate_wait_seconds
                    else:
                        total += time.monotonic() - before
                    finally:
                        ref.run.waits(ref.key, None)
                    rate[step] = total
                if total >= self._config.rate_wait_seconds:
                    await ref.run.hold(ref.key, Held("rate", provider, failure.message, None))
                    rate[step] = 0.0
                return Retry()
        return await proceed(failed)

    async def _asked(self, request: ApprovalRequest) -> ApprovalOutcome | None:
        ref = self._owner(request.session)
        if ref is None:
            return None
        known = self._tools.registry.get(request.tool)
        # A yes for the run covers what the question offered: every call of a tool
        # that asks first (as Permissions.grant keeps it), else this target alone.
        target = None if known is not None and known.asks_first is not None else request.target
        if request.standing is not None and ref.run.granted(request.tool, target):
            return "allowed-once"

        async def ask() -> RunAnswer | None:
            if request.standing is not None and ref.run.granted(request.tool, target):
                return "allowed-for-run"
            answer = await self._ctx.serial(
                WORKFLOW_ASK,
                RunQuestion(
                    request,
                    ref.run.id,
                    ref.run.name,
                    ref.run.parent_session_id,
                    ref.key,
                    ref.label,
                    ref.phase,
                    request.standing,
                ),
            )
            return (
                "allowed-once"
                if request.standing is None and answer == "allowed-for-run"
                else answer
            )

        with self._waiting(request.session):
            answer = await ref.run.asked(request.tool, target, ask)
        if answer == "allowed-for-run":
            # The run kept the grant when it took this answer, which ask gives only to a
            # question that offered a standing yes.
            return "allowed-once"
        return "unavailable" if answer is None else answer

    async def _frame(self, agent: Agent) -> str | None:
        ref = self._owner(agent.session)
        if ref is None:
            return None
        lines = [FRAME]
        if self._structured.schema_of(agent.session.id) is not None:
            lines.append(
                "Give your answer by calling structured_output: "
                "what you write besides it is not read."
            )
        lines.append(
            "A call that needs a yes waits until the user answers it, which may take a while."
            if ref.run.approvals == "ask"
            else "A call that would need a yes from a person is refused."
        )
        active = self._active.get(agent.session)
        if active is not None:
            note = active.worktree
            if note is not None:
                lines.append(
                    "You work in a worktree of your own: a copy of the project on the branch "
                    f"{note.branch}, at {note.path}. Change files there freely; "
                    "uncommitted changes in the parent checkout are absent."
                )
            elif active.order.cwd is not None:
                lines.append(
                    f"You work in a worktree that the script made, at {active.order.cwd}. "
                    "Parent edits are absent unless committed. Other agents may work here too."
                )
            if active.reads:
                lines.append(
                    "These files outside your working directory may be read: "
                    + ", ".join(str(root.path) for root in active.reads)
                )
        lines += ["", "The user asked:"]
        lines.extend(
            "> " + line
            for line in (
                ref.run.parent.request.splitlines()
                or ["(nothing: the run was started without a message of the user)"]
            )
        )
        return "\n".join(lines)

    def _read_access(self, access: Access) -> tuple[_Active, Access] | None:
        active = self._active.get(access.session)
        if active is None or access.kind != "read":
            return None
        current = replace(access, where=locate(access.cwd, access.where.written), named=False)
        if any(root.contains(current.where.path) for root in active.reads):
            return active, current
        return None

    def _read_refusal(self, access: Access) -> Refuse | None:
        found = self._read_access(access)
        if found is not None:
            active, current = found
            reason = Permissions.judge_lease(active.ctx.parent.policy, current)
            if reason is not None:
                return Refuse(
                    f"[{active.order.label}] cannot read {current.where.path}: {reason}",
                    "WORKFLOW_READ_DENIED",
                )
        return None

    def _read_grant(self, access: Access) -> bool:
        found = self._read_access(access)
        return (
            found is not None
            and Permissions.judge_lease(found[0].ctx.parent.policy, found[1]) is None
        )

    async def _read_roots(self, active: _Active) -> tuple[_ReadRoot, ...]:
        def checked() -> tuple[_ReadRoot, ...]:
            roots: list[_ReadRoot] = []
            for written in active.order.read:
                where = locate(active.ctx.parent.cwd, written)
                access = Access(
                    active.agent.session, active.ctx.parent.cwd, where, "read", "read", named=False
                )
                reason = Permissions.judge_lease(active.ctx.parent.policy, access)
                if reason is not None:
                    raise ToolFailure(
                        f"[{active.order.label}] cannot read {where.path}: {reason}",
                        code="WORKFLOW_READ_DENIED",
                    )
                if not where.path.exists():
                    raise _SetupError(
                        f"[{active.order.label}] the read path {where.path} does not exist"
                    )
                roots.append(_ReadRoot(where.path, where.path.is_dir()))
            return tuple(roots)

        return await asyncio.to_thread(checked)
