"""One workflow's script, agents, durable allowance and exclusive lifetime."""

from __future__ import annotations

import asyncio
import json
import math
from asyncio import sleep
from collections import deque
from collections.abc import Awaitable, Callable, Mapping
from contextlib import suppress
from dataclasses import dataclass, replace
from itertools import takewhile
from pathlib import Path
from typing import Literal, cast

from pydantic import JsonValue

from clavilux.approval import ApprovalAskedEvent, ApprovalDecidedEvent
from clavilux.kernel import Context
from clavilux.llm import Usage
from clavilux.llm.services import preset
from clavilux.prices import Money, SpentElsewhereEvent
from clavilux.session import (
    AsideEvent,
    AssistantAttemptEvent,
    AssistantMessageEvent,
    Committed,
    RequestHeaderEvent,
    Session,
    StepStartEvent,
    ToolCallEvent,
    ToolResultEvent,
)
from clavilux.session.lock import FileLock

from .events import RunAnswer, WorkflowUsageEvent
from .isolation import Isolation, IsolationError, IsolationUsage
from .journal import (
    BegunLine,
    EndedLine,
    FinishedLine,
    JournalFile,
    Replay,
    RepromptedLine,
    StartedLine,
)
from .keys import CallContent, Content, Keys, MergeContent, WorktreeContent
from .ledger import Ledger, priced
from .pool import AgentPool, QuietHours
from .primitives import PROMPT_CHARACTERS, AgentCall, ScriptHost, globals_for
from .records import (
    AgentRecord,
    CountsRecord,
    FallbackRecord,
    HeldRecord,
    IsolationRecord,
    KeptRecord,
    PhaseRecord,
    RunRecord,
    UsageRecord,
    WorktreeLine,
)
from .scheduler import Scheduler
from .script import NOWHERE, Script, ScriptError, ScriptLimit, Where
from .script.interpret import Counters, Interpreter
from .script.values import to_data
from .spending import SpendHeld, SpendPermit, SpendScope, SpendSnapshot, refused_before_generation
from .types import (
    LIVE,
    AgentOrder,
    AgentRef,
    AgentResult,
    AgentState,
    Held,
    ParentInfo,
    RunDeps,
    RunEnd,
    RunError,
    RunLimits,
    RunSource,
    RunStatus,
    StopCause,
    WorktreeNote,
)
from .views import AgentRow, RunSummary, summary_of

_LOG_LINES = 10_000
_LOG_WIDTH = 2_000
_ACTIVE: frozenset[AgentState] = frozenset({"queued", "starting", "running", "waiting", "held"})
_EFFECT = AgentResult("done", None, Usage(), (), (), 0, None, None, None, None, ())
"""The result of a worktree operation: no agent, no session and no usage."""


def _cut(text: str, limit: int) -> str:
    return text if len(text) <= limit else text[: limit - 1] + "…"


def _tokens(usage: Usage) -> int:
    return sum(
        (usage.input_tokens, usage.output_tokens, usage.cache_read_tokens, usage.cache_write_tokens)
    )


def _doing(call: ToolCallEvent) -> str:
    try:
        raw: object = json.loads(call.arguments)
    except ValueError:
        raw = None
    detail = ""
    if isinstance(raw, dict):
        values = cast(dict[str, object], raw)
        for field in ("command", "path", "pattern", "query", "url", "description"):
            if field in values:
                detail = str(values[field])
                break
    return _cut(f"{call.name}: {detail}" if detail else call.name, 80)


@dataclass(frozen=True, slots=True)
class _Charge:
    session: str
    seq: int
    usage: Usage
    money: tuple[Money, ...]
    unpriced: tuple[str, ...]
    unknown: bool


class Run:
    """Own one ledger and keep the run lock until even late agent cleanup is durable."""

    def __init__(
        self,
        deps: RunDeps,
        record: RunRecord,
        script: Script,
        source: RunSource,
        args: JsonValue,
        parent: ParentInfo,
        scope: Context,
        journal: JournalFile,
        lock: FileLock,
        replay: Replay | None,
        caps: Mapping[str, float],
        budget_total: int | None,
        spent0: int,
        limits: RunLimits,
        approvals: Literal["ask", "never"],
    ) -> None:
        self._deps, self._script, self._args = deps, script, args
        self.source, self.parent, self.scope, self.limits = source, parent, scope, limits
        self.budget_total, self.spent0 = budget_total, spent0
        self.approvals: Literal["ask", "never"] = approvals
        self._record = record.model_copy(
            update={"caps": dict(caps), "budget_total": budget_total, "spent0": spent0}
        )
        self._files = deps.store.files(parent.cwd, record.id)
        self._journal, self._lock = journal, lock
        self.scheduler = Scheduler(journal, replay, clock=deps.clock, reuse_all=record.reuse_all)
        self.counters = Counters()
        self._host = ScriptHost(self)
        self._ledger = Ledger(deps.prices)
        self._keys = Keys()
        self._issue = asyncio.Lock()
        self._rows: dict[str, AgentRecord] = {}
        self._orders: dict[str, AgentOrder] = {}
        self._outcomes: dict[str, AgentResult] = {}
        self._trees: dict[str, str] = {}
        """The script's worktree that each live-issued agent works in, by the agent's key."""
        self._merging: list[str] = []
        """The worktrees of the merges going on now, once for each merge."""
        self._identity: dict[str, tuple[str, Path, WorktreeNote | None]] = {}
        self._owners: dict[str, str] = {}
        self._cursors: dict[str, int] = {}
        self._seen: set[tuple[str, int]] = set()
        self._reported: set[str] = set()
        self._waiting: dict[str, set[str]] = {}
        self._machine: dict[str, str] = {}
        """What each agent waits for on the machine now, as its row shows it, by its key."""
        self._before_wait: dict[str, str | None] = {}
        """What the row of each agent that waits on the machine showed before, by its key."""
        self._charges: deque[_Charge] = deque()
        self._charging: asyncio.Task[None] | None = None
        self._charge_failure: BaseException | None = None
        self._spend = SpendScope(parent.session_id, parent.task_seq, record.chain_id)
        empty = SpendSnapshot({}, Usage(), (), False)
        self._chain, self._task_spend = empty, empty
        self._fallback = (0, 0)
        self._grants: set[tuple[str, str | None]] = set()
        self._questions: dict[tuple[str, str | None], asyncio.Lock] = {}
        self._logs: list[str] = []
        self._dropped = 0
        self._log_offset: int | None = None
        self._phase: str | None = None
        self._task: asyncio.Task[None] | None = None
        self._execution_began = False
        self._timer: asyncio.Task[None] | None = None
        self._auto: asyncio.Task[None] | None = None
        self._cleaner: asyncio.Task[None] | None = None
        self._end: asyncio.Future[RunEnd] = asyncio.get_running_loop().create_future()
        self._clean: asyncio.Future[None] = asyncio.get_running_loop().create_future()
        self._control, self._time_changed, self._pool_changed_event = (
            asyncio.Event(),
            asyncio.Event(),
            asyncio.Event(),
        )
        self._elapsed_ms = 0
        self._clock_at = deps.clock()
        self._resting = False
        self._timed = False
        self._asking_merge = 0
        """Whether nothing but the end of the quiet hours keeps the agents of the run waiting.

        The clock of the run does not count that time, as it counts no paused or held time:
        a run begun in the evening is not out of time in the morning.
        """
        self._held_when_stopped = False
        self._failure: BaseException | None = None
        self._pool = AgentPool(
            self,
            deps.runner,
            deps.places,
            self._arrived,
            changed=self._pool_changed,
            fatal=self._fatal,
            late=self._late,
            quiet=QuietHours.of(deps.config.quiet_hours),
            resting=self._rests,
        )

    @property
    def id(self) -> str:
        """The persistent identity of this run."""
        return self._record.id

    @property
    def run_id(self) -> str:
        """The same identity used by agent runners."""
        return self.id

    @property
    def name(self) -> str:
        """The script's visible name."""
        return self._record.name

    @property
    def parent_session_id(self) -> str:
        """The conversation which owns this run."""
        return self.parent.session_id

    @property
    def status(self) -> RunStatus:
        """The current lifecycle state."""
        return self._record.status

    @property
    def directory(self) -> Path:
        """The directory containing the artifacts of this run."""
        return self._files.directory

    @property
    def delivered_output(self) -> int:
        """Output already delivered to script code, including cached calls."""
        return self.scheduler.delivered_output

    @property
    def record(self) -> RunRecord:
        """Take a fresh snapshot without writing it or mutating recorded usage."""
        counts = CountsRecord()
        grouped: dict[str, int] = {}
        for row in self._rows.values():
            state = "running" if row.state == "starting" else row.state
            grouped[state] = grouped.get(state, 0) + 1
        counts = counts.model_copy(update=grouped)
        return self._record.model_copy(
            update={
                "agents": tuple(self._rows.values()),
                "counts": counts,
                "usage": UsageRecord.of(self._ledger.usage),
                "money": dict(self._ledger.money),
                "unpriced": self._ledger.unpriced,
                "chain_spent": dict(self._chain.money),
                "task_spent": dict(self._task_spend.money),
                "fallback": FallbackRecord(
                    limit=self._record.fallback_tokens,
                    chain_used=self._fallback[0],
                    task_used=self._fallback[1],
                    unknown=self._chain.unknown or self._task_spend.unknown,
                ),
                "delivered_output": self.delivered_output,
                "log_tail": tuple(self._logs[-200:]),
                "spend_cursors": dict(self._cursors),
                "script": str(self._files.script),
            }
        )

    def summary(self) -> RunSummary:
        """A protocol snapshot of this process's run."""
        return summary_of(self.record, here=True)

    def rows(self) -> tuple[AgentRow, ...]:
        """Read agent rows in issue order."""
        return tuple(
            AgentRow(
                row.key,
                row.index,
                row.label,
                row.phase,
                row.state,
                row.model,
                row.session_id,
                row.cwd,
                row.worktree,
                row.steps,
                row.calls,
                row.tool,
                row.doing,
                row.queued_at,
                row.started_at,
                row.ended_at,
                row.usage.runtime(),
                tuple(Money(currency=k, amount=v) for k, v in row.spent.items()),
                row.result,
                row.why,
            )
            for row in self._rows.values()
        )

    def log_lines(self, last: int | None = None) -> tuple[str, ...]:
        """Read all bounded log lines, or its requested tail."""
        if last is not None and last < 0:
            raise ValueError("a log tail cannot have a negative length")
        if last == 0:
            return ()
        return tuple(self._logs if last is None else self._logs[-last:])

    def _changed(self) -> None:
        self._account_time()
        self._control.set()
        self._time_changed.set()
        self._deps.changed(self)

    def _persist(self) -> None:
        self._record = self.record
        self._deps.store.write(self._files, self._record)

    def _state(
        self, status: RunStatus, *, detail: str | None = None, held: HeldRecord | None = None
    ) -> None:
        self._record = self._record.model_copy(
            update={"status": status, "detail": detail, "held": held}
        )
        self._persist()
        self._changed()

    def _counting(self) -> bool:
        """Tell whether the clock of the run counts the time now."""
        if self.status != "running" or self._resting:
            return False
        if not self._asking_merge and not any(self._waiting.values()):
            return True
        return any(row.state in {"running", "starting"} for row in self._rows.values())

    def _account_time(self) -> None:
        now = self._deps.clock()
        delta = now - self._clock_at
        # The timer samples every two seconds. Ignore long gaps during system sleep.
        if self._timed and 0 < delta <= 10_000:
            self._elapsed_ms += delta
        self._clock_at = now
        self._timed = self._counting()

    def _rests(self, resting: bool) -> None:
        """Stop the clock of the run while only the quiet hours keep it waiting, and go on after."""
        if resting == self._resting:
            return
        self._resting = resting
        self._account_time()
        self._time_changed.set()

    def _row(self, key: str, **changes: object) -> None:
        self._rows[key] = self._rows[key].model_copy(update=changes)

    def log(self, text: str) -> None:
        """Keep at most 10000 clipped lines and one updated overflow summary."""
        line = _cut(text, _LOG_WIDTH)
        if len(self._logs) < _LOG_LINES:
            self._deps.store.log(self._files, line)
            self._logs.append(line)
        else:
            self._dropped += 1
            line = f"the log is full: {self._dropped} more lines were dropped"
            self._log_offset = self._deps.store.replace_log_tail(
                self._files, line, after=self._log_offset
            )
            if len(self._logs) == _LOG_LINES:
                self._logs.append(line)
            else:
                self._logs[-1] = line
        self._changed()

    def _phase_used(self, title: str | None) -> None:
        if title is not None and not any(p.title == title for p in self._record.phases):
            self._record = self._record.model_copy(
                update={"phases": (*self._record.phases, PhaseRecord(title=title))}
            )

    def phase(self, title: str) -> None:
        """Remember the main task's phase without replacing a hold or failure reason."""
        self._phase_used(title)
        self._phase = title
        if self.status == "running":
            self._record = self._record.model_copy(update={"detail": title})
        self._changed()

    async def resolve(self, name: str | None, path: str | None) -> tuple[Script, RunSource]:
        """Resolve a nested workflow through the parent policy service."""
        return await self._deps.resolve(name, path, self)

    def _changes_files(self, what: str, where: Where) -> None:
        """Refuse what changes checkouts in a read-only or plan-mode run, before it is issued."""
        if self.parent.plan or self.parent.sandbox == "read-only":
            raise ScriptError(
                "WorkflowError",
                f"this run may not change files (read-only or plan mode), so it cannot {what}",
                where,
            )

    def _checkout_error(self) -> str:
        if self.parent.top is None:
            return f"{self.parent.cwd} is no repository of git; cannot create a worktree"
        if self.parent.common_top is not None:
            return "Git is unavailable. Install Git on PATH before creating a worktree."
        return "Cannot read Git HEAD. Make an initial commit and check repository access."

    def _checkouts(self, where: Where) -> tuple[Isolation, Path]:
        """The run's own checkout manager, for worktrees that its script owns."""
        top = self.parent.top
        if top is None or self.parent.base is None:
            raise ScriptError(
                "WorkflowError",
                self._checkout_error(),
                where,
            )
        # Only a runner bound to this run's durable allowances has one (agents.for_run).
        isolation: object = getattr(self._deps.runner, "isolation", None)
        if not isinstance(isolation, Isolation) or not isolation.durable:
            raise ScriptError(
                "WorkflowError",
                "this run keeps no record of worktrees, so it cannot make one",
                where,
            )
        return isolation, top

    async def _authority(self, request: AgentCall, where: Where, *, cached: bool) -> str | None:
        """Check begin-time options; return the path of the script's worktree for cwd=.

        A cached call is delivered from the journal and works nowhere, so its worktree is
        neither checked nor mapped: a resume gives its result even after the worktree went.
        """
        if request.isolation is not None and (self.parent.top is None or self.parent.base is None):
            raise ScriptError(
                "WorkflowError",
                self._checkout_error(),
                where,
            )
        if request.agent_type is not None:
            kinds = await self._deps.kinds(self.parent.cwd)
            if request.agent_type not in kinds:
                raise ScriptError(
                    "WorkflowError",
                    f"there is no usable agent type {request.agent_type!r}; "
                    f"kinds: {', '.join(sorted(kinds)) or 'none'}",
                    where,
                )
        for path in request.read:
            reason = await self._deps.readable(self, path)
            if reason is not None:
                raise ScriptError(
                    "WorkflowError", f"the parent cannot read {path!r}: {reason}", where
                )
        services = self._deps.services
        if services is not None and request.model is not None and request.may_choose_model:
            # Judged for every call that will ask a model, against the config as it is now.
            refusal = None if cached else await services(self, request.model)
            if refusal is not None:
                raise ScriptError("WorkflowError", refusal, where)
        if request.cwd is None or cached:
            return None
        if request.cwd in self._merging:
            raise ScriptError(
                "WorkflowError",
                f"the worktree {request.cwd} is being merged: await the merge before an agent "
                "works there",
                where,
            )
        isolation, top = self._checkouts(where)
        try:
            note = isolation.owned(request.cwd)
            mapped = await asyncio.to_thread(isolation.cwd_in, note, top, self.parent.cwd)
        except IsolationError as error:
            raise ScriptError("WorkflowError", str(error), where) from error
        return str(mapped)

    def _check_output_budget(self, where: Where) -> None:
        if self.budget_total is None:
            return
        output = self._deps.task_output(self)
        if output >= self.budget_total:
            raise ScriptError(
                "BudgetExceeded",
                f"the task's output budget is spent: {output} of {self.budget_total} output "
                "tokens. Return what you have, and log what is left out.",
                where,
            )

    async def call(self, request: AgentCall, where: Where) -> AgentResult:
        """Admit a call once, then let the scheduler determine its delivery time."""
        async with self._issue:
            await self._wait_running()
            content = CallContent(
                request.prompt,
                cast(JsonValue, request.schema),
                request.model,
                request.effort,
                request.agent_type,
                request.isolation,
                request.read,
                request.cwd,
            )
            key = self._keys.preview(content)
            decision = self.scheduler.preview(key)
            cwd = await self._authority(request, where, cached=decision.cached is not None)
            count = len(self._orders)
            if count >= self.limits.agents:
                reason = (
                    f"the run has issued {self.limits.agents} agents, the most there may be: "
                    "log what was left out"
                )
                self.log(reason)
                raise ScriptError("WorkflowError", reason, where)
            if decision.cached is None:
                permit = await self._permit(None, where=where)
                await permit.release()
            await self._wait_running()
            if decision.cached is None:
                self._check_output_budget(where)
            assert self._keys.key(content) == key
            # A prompt that a person gave this call in the resumed run is its prompt again;
            # the key stays the script's, so that the result stays under it (§17.4).
            given = decision.prompt if decision.cached is None else None
            order = AgentOrder(
                self.id,
                key,
                count,
                request.prompt if given is None else given,
                request.label,
                request.phase,
                request.schema,
                request.model,
                request.effort,
                request.agent_type,
                request.isolation,
                request.read,
                cwd,
                request.may_choose_model,
                decision.resumption,
            )
            self._orders[key] = order
            self._phase_used(request.phase)
            self.scheduler.issue(
                key, index=count, label=request.label, phase=request.phase, decision=decision
            )
            if given is not None:
                # Every journal stands by itself: a resume of this run gives it again too.
                self._journal.append(RepromptedLine(key=key, prompt=given, at=self._deps.clock()))
                self.log(f"[{request.label}] runs with the prompt that a person gave it before")
            await self._journal.sync()
            # The row appears with the pool's job: a queued row can always be skipped.
            self._rows[key] = AgentRecord(
                key=key,
                index=count,
                label=request.label,
                phase=request.phase,
                state="cached" if decision.cached is not None else "queued",
                queued_at=self._deps.clock(),
            )
            if decision.cached is None:
                if request.cwd is not None:
                    self._trees[key] = request.cwd
                self._pool.submit(order)
            else:
                ended = decision.cached.ended
                assert ended is not None
                self._row(
                    key,
                    model=decision.cached.started.model
                    if decision.cached.started is not None
                    else request.model,
                    session_id=ended.session_id,
                    cwd=ended.cwd,
                    worktree=None if ended.worktree is None else ended.worktree.path,
                    steps=ended.steps,
                    ended_at=self._deps.clock(),
                    usage=ended.usage,
                    spent=dict(ended.money),
                    result=self._display(ended.value),
                    why=ended.reason,
                )
            self._changed()
        result = await self.scheduler.result(key)
        self._changed()
        return result

    async def worktree(self, name: str, base: str | None, where: Where) -> JsonValue:
        """Make the script's worktree <short>-<name>, or give the same one again.

        <short> comes from the chain's first run, so a resume names the same worktree. It is
        journaled like an agent's call ("v1w:" keys): a resume reuses the recorded value.
        A read-only or plan-mode run makes no checkout, so it is refused before anything is
        issued, journaled or made on disk.
        """
        self._changes_files("make a worktree", where)
        isolation, top = self._checkouts(where)
        full = f"{self._record.chain_id[-8:]}-{name}"
        commit = self.parent.base if base is None else base
        assert commit is not None

        async def made() -> JsonValue:
            note = await isolation.opened(top, full, commit)
            return {
                "name": note.name,
                "path": note.path,
                "branch": note.branch,
                "base": note.base,
                "head": note.head,
            }

        return await self._effect(WorktreeContent(name, base), f"worktree:{name}", made, where)

    async def merge(self, worktree: str, into: str | None, where: Where) -> JsonValue:
        """Merge a script's worktree with --no-ff into another or into the parent checkout.

        A read-only or plan-mode run changes no checkout, so it cannot merge. A conflict is
        aborted and listed in the value. Journaled like worktree(), with "v1m:" keys.
        """
        self._changes_files("merge", where)
        isolation, top = self._checkouts(where)
        message = f"{worktree}: the work of the workflow {self.name} ({self.id})"
        trees = (worktree,) if into is None else (worktree, into)
        label = f"merge:{worktree}"
        landed = False
        # A person agreed to this run where approvals ask: the parent checkout changes only
        # with their yes to this merge as well (a merge that the journal gives is not asked,
        # nor one that would add nothing).
        asks = into is None and self._record.ask_merge and self.approvals == "ask"

        def idle() -> None:
            # Work still going on in either worktree would be merged half done.
            busy = sorted(
                {
                    self._rows[key].label
                    for key, tree in self._trees.items()
                    if tree in trees and self._rows[key].state in _ACTIVE
                }
            )
            if busy:
                raise ScriptError(
                    "WorkflowError",
                    f"[{label}] agents still work there: {', '.join(busy)}. "
                    "Await them before the merge",
                    where,
                )

        async def merged() -> JsonValue:
            nonlocal landed
            self._merging.extend(trees)
            try:
                if asks and await isolation.merges_nothing(worktree, top):
                    # Performed again (reuse_all), it finds the work there already: a no
                    # could not undo it, and git merges nothing.
                    self.log(f"[{label}] brings nothing new into the parent checkout {top}")
                elif asks:
                    await self._merge_agreed(worktree, top, label)
                done = await isolation.merged(worktree, into, top, message=message)
            finally:
                for tree in trees:
                    self._merging.remove(tree)
            if into is None and done.merged:
                landed = True
                self.log(
                    f"[{label}] merged into the branch {done.branch} of the parent checkout "
                    f"{top}: {done.head}"
                )
            return {"merged": done.merged, "head": done.head, "conflicts": list(done.conflicts)}

        value = await self._effect(MergeContent(worktree, into), label, merged, where, idle)
        if into is None and not landed and cast(dict[str, JsonValue], value)["merged"] is True:
            head = cast(dict[str, JsonValue], value)["head"]
            self.log(f"[{label}] merged into the parent checkout {top} by an earlier run: {head}")
        return value

    async def _merge_agreed(self, worktree: str, top: Path, label: str) -> None:
        """Ask the user once about one merge into the parent checkout, holding no lock.

        Anything but a yes is an IsolationError: the merge is journaled as failed, so a
        resume asks again and never takes it for done. A yes given while the run is paused
        or held is acted on once it runs again, as the next call would be; a run stopped
        meanwhile merges nothing.
        """
        self.log(f"[{label}] asks the user before it merges into the parent checkout {top}")
        ask = self._deps.merging
        self._asking_merge += 1
        self._changed()
        try:
            answer = None if ask is None else await ask(self, worktree, top)
        finally:
            self._asking_merge -= 1
            self._changed()
        if answer not in ("allowed-once", "allowed-for-run"):
            said = "nobody answered" if answer is None else "the user said no"
            raise IsolationError(
                f"{said} when asked to merge {worktree} into the parent checkout {top}; "
                "nothing was merged"
            )
        await self._wait_running()

    async def _effect(
        self,
        content: Content,
        label: str,
        act: Callable[[], Awaitable[JsonValue]],
        where: Where,
        admitted: Callable[[], None] = lambda: None,
    ) -> JsonValue:
        """Issue, journal and deliver a worktree operation in the order of agent calls.

        admitted refuses the operation before it is issued. A recorded "done" value is reused
        without acting again; a failure is journaled as "failed", ends reuse on a resume, and
        raises WorkflowError in the script.
        """
        async with self._issue:
            await self._wait_running()
            admitted()
            key = self._keys.preview(content)
            decision = self.scheduler.preview(key)
            assert self._keys.key(content) == key
            # Not an agent: no row, no pool place and no agent count. The index only orders
            # cached deliveries, so it is the index the next agent would take.
            self.scheduler.issue(
                key, index=len(self._orders), label=label, phase=None, decision=decision
            )
            await self._journal.sync()
        if decision.cached is None:
            try:
                value = await act()
            except IsolationError as error:
                outcome: AgentResult = replace(_EFFECT, outcome="failed", reason=str(error))
            else:
                outcome = replace(_EFFECT, value=value)
            self.scheduler.arrived(key, outcome)
            self._changed()
        result = await self.scheduler.result(key)
        if result.outcome != "done":
            raise ScriptError("WorkflowError", f"[{label}] {result.reason}", where)
        return result.value

    @staticmethod
    def _display(value: JsonValue) -> str | None:
        if value is None:
            return None
        return _cut(value if isinstance(value, str) else json.dumps(value, ensure_ascii=False), 200)

    def started(
        self, key: str, session_id: str, cwd: Path, worktree: WorktreeNote | None, model: str
    ) -> None:
        """Publish identity before the agent can request a model or change its checkout."""
        self._identity[key] = session_id, cwd, worktree
        self._owners[session_id] = key
        self._ledger.watch(session_id, key, after=self._cursors.get(session_id, -1))
        self.scheduler.started(
            StartedLine(
                key=key,
                session_id=session_id,
                cwd=str(cwd),
                worktree=None if worktree is None else WorktreeLine.of(worktree),
                model=model,
                at=self._deps.clock(),
            )
        )
        self._row(
            key,
            session_id=session_id,
            cwd=str(cwd),
            worktree=None if worktree is None else worktree.path,
            model=model,
            state="running",
            started_at=self._deps.clock(),
        )
        self._persist()
        self._changed()

    async def install_origins(self, child: Session) -> Callable[[], None]:
        """Capture resumed usage's starting cursor before new child work is possible."""
        self._cursors[child.id] = len(child.events) - 1
        return await self._deps.origins(child, self.parent)

    def isolation_changed(self, usage: IsolationUsage) -> None:
        """Persist checkout reservations synchronously before isolation proceeds."""
        self._record = self._record.model_copy(
            update={
                "isolation": IsolationRecord(
                    calls=usage.calls,
                    copied_bytes=usage.copied_bytes,
                    kept=tuple(WorktreeLine.of(note) for note in usage.kept),
                )
            }
        )
        self._persist()
        self._changed()

    def owns(self, session_id: str) -> AgentRef | None:
        """Identify sessions belonging to this run, including a late cleanup."""
        key = self._owners.get(session_id)
        if key is None:
            return None
        order = self._orders[key]
        return AgentRef(self, key, order.label, order.phase)

    def spent_of(self, key: str) -> tuple[Usage, tuple[Money, ...], tuple[str, ...]]:
        """Read only new live usage, never a cached result's historical cost."""
        return self._ledger.of(key)

    def _known_identity(self, key: str, result: AgentResult) -> AgentResult:
        known = self._identity.get(key)
        if known is None:
            return result
        session, cwd, note = known
        return replace(
            result,
            session_id=result.session_id or session,
            cwd=result.cwd or str(cwd),
            worktree=result.worktree if result.worktree is not None else note,
        )

    def _keep(self, key: str, result: AgentResult) -> None:
        note = result.worktree
        remaining = tuple(entry for entry in self._record.kept if entry.key != key)
        if note is not None and note.kept:
            remaining += (
                KeptRecord(
                    name=note.name,
                    branch=note.branch,
                    path=note.path,
                    label=self._orders[key].label,
                    key=key,
                ),
            )
        self._record = self._record.model_copy(update={"kept": remaining})

    def _arrived(self, key: str, result: AgentResult) -> None:
        result = self._known_identity(key, result)
        self._outcomes[key] = result
        self.scheduler.arrived(key, result)
        self._row(
            key,
            state=result.outcome,
            session_id=result.session_id,
            cwd=result.cwd,
            worktree=None if result.worktree is None else result.worktree.path,
            ended_at=self._deps.clock(),
            steps=result.steps,
            usage=UsageRecord.of(result.usage),
            spent={m.currency: m.amount for m in result.money},
            result=self._display(result.value),
            why=result.reason,
            tool=None,
            doing=None,
        )
        self._keep(key, result)
        self._changed()

    def _late(self, key: str, result: AgentResult) -> None:
        # Replace only cleanup metadata. Never redeliver or fold an AgentResult as new usage.
        previous = self._outcomes[key]
        result = self._known_identity(key, result)
        revised = replace(
            previous,
            session_id=result.session_id,
            cwd=result.cwd,
            worktree=result.worktree,
            changed=result.changed,
        )
        self._outcomes[key] = revised
        self._row(
            key,
            session_id=revised.session_id,
            cwd=revised.cwd,
            worktree=None if revised.worktree is None else revised.worktree.path,
        )
        self._keep(key, revised)
        self._journal.append(
            EndedLine(
                key=key,
                outcome=revised.outcome,
                value=revised.value,
                usage=UsageRecord.of(revised.usage),
                money={m.currency: m.amount for m in revised.money},
                unpriced=revised.unpriced,
                steps=revised.steps,
                reason=revised.reason,
                session_id=revised.session_id,
                cwd=revised.cwd,
                worktree=None if revised.worktree is None else WorktreeLine.of(revised.worktree),
                changed=revised.changed,
                taken_from=None,
                at=self._deps.clock(),
            )
        )
        self._persist()
        self._changed()

    def _pool_changed(self) -> None:
        for key, row in tuple(self._rows.items()):
            state = self._pool.state(key)
            if row.state == "queued" and state in {"starting", "running"}:
                self._row(key, state=state)
        self._pool_changed_event.set()
        self._changed()

    async def _wait_running(self) -> None:
        while self.status in {"starting", "paused", "held"}:
            self._control.clear()
            await self._control.wait()
        if self.status != "running":
            raise asyncio.CancelledError

    async def gate(self, key: str) -> None:
        """Block admission and every next agent step while paused or held."""
        if key not in self._orders:
            raise RunError("RUN_STATE", "this agent belongs to no call of the run")
        await self._wait_running()
        if self._rows[key].state not in _ACTIVE:
            raise asyncio.CancelledError

    async def hold(self, key: str, held: Held) -> None:
        """Hold this agent; the first condition becomes the run's visible reason."""
        if key not in self._rows:
            raise RunError("RUN_STATE", "this agent belongs to no call of the run")
        self._enter_hold(key, held)
        await self.gate(key)

    def waits(self, key: str, why: str | None) -> None:
        """Show on an agent's row what it waits for on the machine; None: it waits no longer.

        A held agent's row keeps the reason of its hold and shows the wait once it goes on.
        A wait that ends takes back only the words that it put there, and gives the row the
        words it showed before the wait. A key of no agent of the run shows nothing.
        """
        row = self._rows.get(key)
        if row is None:
            return
        shown = self._machine.pop(key, None)
        before = self._before_wait.pop(key, None)
        if why is not None and row.state in _ACTIVE:
            self._machine[key] = why
            if row.state == "held":
                self._before_wait[key] = before
            else:
                # Words of a wait that goes on into another are not what the row showed before.
                ours = shown is not None and row.why == shown
                self._before_wait[key] = before if ours else row.why
                self._row(key, why=why)
        elif shown is not None and row.why == shown:
            self._row(key, why=before)
        self._changed()

    def _enter_hold(self, key: str | None, held: Held) -> None:
        if self.status not in {"running", "paused", "held"}:
            return
        if key is not None and self._rows[key].state in _ACTIVE:
            self._row(key, state="held", why=held.said)
        if self.status != "held":
            paused = self.status == "paused"
            recorded = HeldRecord(
                why=held.why,
                service=held.service,
                said=held.said,
                resets_at=held.resets_at,
                code=held.code,
            )
            self._state("held", held=recorded)
            if not self._deps.config.background:
                self.stop(f"held: {held.said}", cause="spend" if held.why == "spend" else "failure")
            elif not paused:
                self._auto = asyncio.create_task(
                    self._continue_automatically(recorded), name=f"continue:{self.id}"
                )
        else:
            self._changed()

    def pause(self) -> None:
        """Pause a running workflow before another agent request begins."""
        if self.status != "running":
            raise RunError("RUN_STATE", "only a running workflow can be paused")
        self._state("paused", detail=self._phase)

    async def acknowledge_unknown(self) -> None:
        """Let the person continuing a held run accept its unreported usage explicitly."""
        held = self._record.held
        if self.status != "held" or held is None or held.code != "SPEND_UNKNOWN":
            raise RunError("RUN_STATE", "the run is not waiting for usage confirmation")
        await self._accounted()
        if self.status != "held" or self._record.held != held:
            raise RunError("RUN_STATE", "the run changed while recording usage")
        await self._deps.spending.acknowledge(self._spend)
        await self._refresh_allowance()

    def _ceiling(
        self, caps: Mapping[str, float], task_caps: Mapping[str, float], token_limit: int
    ) -> HeldRecord | None:
        damaged = self._chain.damaged or self._task_spend.damaged
        if damaged:
            return HeldRecord(why="spend", said=damaged, code="SPEND_RECORDS")
        if self._chain.unknown or self._task_spend.unknown:
            return HeldRecord(
                why="spend",
                said="the run has unreconciled request usage; confirm it before continuing",
                code="SPEND_UNKNOWN",
            )
        for label, totals, limits in (
            ("chain", self._chain.money, caps),
            ("task", self._task_spend.money, task_caps),
        ):
            for currency, cap in limits.items():
                spent = totals.get(currency, 0.0)
                if spent >= cap:
                    return HeldRecord(
                        why="spend",
                        said=(
                            f"the {label} spent its cap of {currency} {cap:g}: {spent:g} so far; "
                            "continue it with a higher cap"
                        ),
                        code="SPEND_HELD",
                    )
        # Adding a priced currency may move its tokens out of the fallback bucket.
        # Its authoritative recount is asynchronous, in the next request permit.
        if any(
            used >= token_limit and not ((limits.keys() - current.keys()) & spent.keys())
            for used, limits, current, spent in (
                (self._fallback[0], caps, self._record.caps, self._chain.money),
                (self._fallback[1], task_caps, self._record.task_caps, self._task_spend.money),
            )
        ):
            return HeldRecord(
                why="spend",
                said=f"the chain or task has spent its fallback token allowance of {token_limit}",
                code="SPEND_TOKENS",
            )
        return None

    def proceed(
        self, caps: Mapping[str, float] | None = None, *, fallback_tokens: int | None = None
    ) -> None:
        """Resume from the frontend, optionally raising both applicable currency ceilings."""
        if self.status not in {"paused", "held"}:
            raise RunError("RUN_STATE", "only a paused or held workflow can continue")
        chain, task = dict(self._record.caps), dict(self._record.task_caps)
        raised = dict(self._record.raised_task_caps)
        if caps is not None:
            caps = {key.strip().upper(): value for key, value in caps.items()}
            for currency, cap in caps.items():
                if not currency or not math.isfinite(cap) or cap < 0:
                    raise RunError(
                        "RUN_STATE", "a cap needs a currency and a finite nonnegative amount"
                    )
                if cap <= min(chain.get(currency, 0), task.get(currency, 0)):
                    raise RunError("RUN_STATE", "continuing a run must raise a spending ceiling")
                chain[currency] = max(chain.get(currency, 0), cap)
                if cap > task.get(currency, 0):
                    task[currency] = raised[currency] = cap
        if self._charges or (self._charging is not None and not self._charging.done()):
            raise RunError("RUN_STATE", "the latest request usage is still being recorded")
        limit = self._record.fallback_tokens
        if fallback_tokens is not None:
            if type(fallback_tokens) is not int or fallback_tokens <= limit:
                raise RunError("RUN_STATE", "the new token ceiling must be higher")
            limit = fallback_tokens
        reason = self._ceiling(chain, task, limit)
        if reason is not None:
            # A frontend can present only one limit at a time. Commit a partial
            # raise only for exhausted ceilings that this request actually clears.
            for currency, cap in (caps or {}).items():
                for spent, limits, attr in (
                    (self._chain.money, self._record.caps, "caps"),
                    (self._task_spend.money, self._record.task_caps, "task_caps"),
                ):
                    if (
                        currency in limits
                        and limits[currency] <= spent.get(currency, 0) < cap
                        and reason.code in {"SPEND_HELD", "SPEND_TOKENS"}
                    ):
                        changes: dict[str, object] = {attr: {**limits, currency: cap}}
                        if attr == "task_caps":
                            changes["raised_task_caps"] = {
                                **self._record.raised_task_caps,
                                currency: cap,
                            }
                        self._record = self._record.model_copy(update=changes)
            held = self._ceiling(
                self._record.caps, self._record.task_caps, self._record.fallback_tokens
            )
            if held is not None:
                for key, row in tuple(self._rows.items()):
                    if row.state == "held":
                        self._row(key, why=held.said)
                self._state("held", held=held)
            raise RunError("RUN_STATE", reason.said)
        # What a person raised is recorded apart, so a resume in the same task keeps it and
        # nothing else of this run's ceilings (service.ceilings).
        self._record = self._record.model_copy(
            update={
                "caps": chain,
                "task_caps": task,
                "raised_task_caps": raised,
                "fallback_tokens": limit,
                "raised_fallback_tokens": fallback_tokens or self._record.raised_fallback_tokens,
            }
        )
        if self._auto is not None and self._auto is not asyncio.current_task():
            self._auto.cancel()
        for key, row in tuple(self._rows.items()):
            if row.state == "held":
                self._row(
                    key,
                    state="waiting"
                    if self._waiting.get(key)
                    else "running"
                    if row.session_id is not None
                    else "queued",
                    # What it still waits for on the machine shows again.
                    why=self._machine.get(key),
                )
        self._state("running", detail=self._phase)

    def stop(self, why: str, *, cause: StopCause = "user") -> None:
        """Stop script execution promptly; actual checkout cleanup retains the run lock."""
        if self.status not in LIVE or self.status == "stopping":
            raise RunError("RUN_STATE", "the workflow is not running")
        self._held_when_stopped = self.status == "held"
        self._record = self._record.model_copy(update={"stop_cause": cause})
        try:
            self._state("stopping", detail=why, held=self._record.held)
        except Exception as error:
            self._failure = error
            raise
        finally:
            self.scheduler.cancel()
            if self._task is None:
                try:
                    self._journal.append(
                        BegunLine(
                            run=self.id,
                            resumed_from=self._record.resumed_from,
                            at=self._deps.clock(),
                        )
                    )
                except Exception as error:
                    self._failure = error
                    raise
                finally:
                    self._launch()
            else:
                self._task.cancel()

    def skip(self, key: str) -> None:
        """Skip one queued or live call, never a cached or finished result."""
        if self.status not in {"running", "paused", "held"}:
            raise RunError("RUN_STATE", "the workflow cannot skip an agent in this state")
        row = self._rows.get(key)
        if row is None or row.state not in _ACTIVE:
            raise RunError("RUN_STATE", "this agent is not queued or running")
        self._pool.skip(key)

    def steer(self, key: str, text: str) -> None:
        """Give a running agent words from the user, read at its next step (§17.4).

        Raises:
            RunError: RUN_STATE where the text is longer than an agent's prompt may be, the
                run is not live, the key names no agent of the run, or its agent is not at work
                in this process now.
            ValueError: There is nothing to say.
        """
        if not text.strip():
            raise ValueError("there is nothing to say to the agent")
        if len(text) > PROMPT_CHARACTERS:
            raise RunError(
                "RUN_STATE", f"an agent is told at most {PROMPT_CHARACTERS} characters at once"
            )
        if self.status not in {"running", "paused", "held"}:
            raise RunError("RUN_STATE", "the workflow cannot reach its agents in this state")
        row = self._rows.get(key)
        if row is None:
            raise RunError("RUN_STATE", f"the run has no agent {key}")
        if row.state not in {"running", "waiting", "held"} or row.session_id is None:
            raise RunError("RUN_STATE", f"[{row.label}] is not running: only a running agent hears")
        if not self._deps.steer(row.session_id, text):
            raise RunError(
                "RUN_STATE",
                f"[{row.label}] has no live agent in this process, or its agent has done its work",
            )
        self.log(f"[{row.label}] the user said: {_cut(' '.join(text.split()), 200)}")

    def reprompt(self, key: str, prompt: str) -> None:
        """Give a queued call another prompt before it begins (§17.4).

        The journal keeps the prompt under the call's key, which stays the one of the
        script's prompt: a resume that comes to the same call reuses its result, and
        one that runs it again gives it this prompt again.

        Raises:
            RunError: RUN_STATE where the prompt is longer than a script may give an agent,
                the run is not live, the key names no agent of the run, or its agent began,
                ended or takes up an earlier session.
            ValueError: The prompt is empty.
        """
        if not prompt.strip():
            raise ValueError("a prompt cannot be empty")
        if len(prompt) > PROMPT_CHARACTERS:
            raise RunError(
                "RUN_STATE", f"an agent prompt takes at most {PROMPT_CHARACTERS} characters"
            )
        if self.status not in {"running", "paused", "held"}:
            raise RunError("RUN_STATE", "the workflow cannot change its calls in this state")
        order = self._orders.get(key)
        if order is None:
            raise RunError("RUN_STATE", f"the run has no agent {key}")
        if order.resumption is not None:
            raise RunError(
                "RUN_STATE",
                f"[{order.label}] takes up its earlier session, which had its prompt already",
            )

        def journaled() -> None:
            self._journal.append(RepromptedLine(key=key, prompt=prompt, at=self._deps.clock()))

        self._orders[key] = self._pool.reprompt(key, prompt, journaled)
        self.log(f"[{order.label}] was given another prompt before it began")

    def granted(self, tool: str, target: str | None) -> bool:
        """Whether a person explicitly granted this exact target for this run."""
        return (tool, target) in self._grants

    def grant(self, tool: str, target: str | None) -> None:
        """Keep an explicit run grant; resumes do not inherit these transient grants."""
        self._grants.add((tool, target))

    async def asked(
        self, tool: str, target: str | None, ask: Callable[[], Awaitable[RunAnswer | None]]
    ) -> RunAnswer | None:
        """Serialize questions; the callback checks whether this request permits run grants."""
        async with self._questions.setdefault((tool, target), asyncio.Lock()):
            answer = await ask()
            if answer == "allowed-for-run":
                self.grant(tool, target)
            return answer

    def _cause(self, cause: StopCause) -> StopCause:
        """Keep the first cause: a user, process or spend stop is never relabelled later."""
        return self._record.stop_cause or cause

    def _fatal(self, error: BaseException) -> None:
        if self._failure is None:
            self._failure = error
        # A fault met while stopping does not change who stopped the run.
        self._record = self._record.model_copy(update={"stop_cause": self._cause("failure")})
        if self.status in LIVE and self.status != "stopping":
            try:
                self.stop(str(error), cause="failure")
            except Exception as failure:
                # stop() cancels script work in its finally even when its write fails. The
                # cleanup owner retains the lock and reports the storage failure through cleaned().
                self._failure = failure

    def begin(self) -> None:
        """Start the script in its own task, after the service makes its ownership durable."""
        if self.status != "starting" or self._task is not None:
            raise RunError("RUN_STATE", "the workflow has begun already")
        try:
            self._journal.append(
                BegunLine(
                    run=self.id, resumed_from=self._record.resumed_from, at=self._deps.clock()
                )
            )
            self._record = self._record.model_copy(update={"started_at": self._deps.clock()})
            self._state("running")
        except Exception as error:
            self._failure = error
            self._record = self._record.model_copy(
                update={"status": "stopping", "stop_cause": "failure", "detail": str(error)}
            )
            self._cleaner = asyncio.create_task(self._finish(None, False), name=f"finish:{self.id}")
            raise
        else:
            self._launch()

    def _launch(self) -> None:
        self._task = asyncio.create_task(self._execute(), name=f"workflow:{self.id}")
        self._task.add_done_callback(self._executed)

    def _executed(self, task: asyncio.Task[None]) -> None:
        # Task.cancel() can prevent even the coroutine's first finally from running.
        if task.cancelled() and not self._execution_began:
            self._cleaner = asyncio.create_task(self._finish(None, False), name=f"finish:{self.id}")

    async def ended(self) -> RunEnd:
        """Wait for script termination; a timed-out cleanup still has public status stopping."""
        return await asyncio.shield(self._end)

    async def cleaned(self) -> None:
        """Wait for late cleanup and final accounting before a frontend closes the service."""
        await asyncio.shield(self._clean)

    async def _main(self) -> JsonValue:
        interpreter = Interpreter(
            self._script, {}, self._host, limits=self.limits.script, counters=self.counters
        )
        interpreter.install_globals(
            await globals_for(self, interpreter, self._args, host=self._host)
        )
        value = await interpreter.run()
        return await to_data(interpreter, value, interpreter.return_where)

    async def _execute(self) -> None:
        self._execution_began = True
        result: JsonValue = None
        returned = False
        try:
            await self._journal.sync()
            await self._refresh_allowance()
            if self.status != "stopping":
                self._timer = asyncio.create_task(self._watch_time(), name=f"clock:{self.id}")
                if (
                    self._script.worktrees
                    or self._script.isolates
                    or self._script.dynamic_isolation
                ):
                    self.log(
                        "New Git worktrees exclude uncommitted changes in the parent checkout."
                    )
                if self._record.resumed_from is not None:
                    self.log(
                        f"Resume keeps stricter tool and permission limits. "
                        f"Sandbox: {self.parent.sandbox}. Plan mode: {self.parent.plan}."
                    )
                result = cast(JsonValue, await self.scheduler.run(self._main()))
                self._host.report_unobserved()
                returned = True
                unfinished = len(self._host.unfinished())
                if unfinished:
                    self.log(
                        f"{unfinished} started tasks were still running when the script "
                        "returned, and were stopped"
                    )
                if self.counters.made > self.counters.begun:
                    self.log(
                        f"{self.counters.made - self.counters.begun} pending calls "
                        "were never awaited"
                    )
        except asyncio.CancelledError:
            if self.status != "stopping":
                self._record = self._record.model_copy(update={"stop_cause": "process"})
                self._state("stopping", detail="the program ended")
        except (Exception, ScriptLimit) as error:
            self._failure = error
            self._record = self._record.model_copy(update={"stop_cause": self._cause("failure")})
        finally:
            self.scheduler.cancel()
            if self._timer is not None:
                self._timer.cancel()
            if self._auto is not None:
                self._auto.cancel()
            # This task is independent of the delivery driver cancelled above.
            self._cleaner = asyncio.create_task(
                self._finish(result, returned), name=f"finish:{self.id}"
            )

    async def _finish(self, result: JsonValue, returned: bool) -> None:
        stopped = self.status == "stopping"
        failure: BaseException | None = None
        terminal: RunRecord | None = None
        try:
            if not stopped:
                self._state("stopping", detail="finishing agent cleanup")
            await self._pool.stop(held=self._held_when_stopped)
            # Every handle the scheduler holds was given its task when it was spawned.
            for task in [handle.future for handle in self.scheduler.unfinished() if handle.future]:
                with suppress(asyncio.CancelledError, Exception, ScriptLimit):
                    await task
            await self._accounted()
            for key, row in tuple(self._rows.items()):
                if row.state in _ACTIVE:
                    self._row(
                        key,
                        state="held" if self._held_when_stopped else "stopped",
                        why=self._record.detail,
                    )
            if self._failure is not None:
                status: RunStatus = "failed"
                detail = str(self._failure)
            elif stopped:
                status, detail = "stopped", self._record.detail
            else:
                status = (
                    "completed-with-failures"
                    if any(r.state == "failed" for r in self._rows.values())
                    else "completed"
                )
                detail = None
            if returned and status in {"completed", "completed-with-failures"}:
                self._deps.store.result(self._files, result)
            terminal = self.record.model_copy(
                update={
                    "status": status,
                    "detail": detail,
                    "returned": returned,
                    "held": self._record.held if self._held_when_stopped else None,
                }
            )
            end = RunEnd(
                status,
                detail,
                result,
                self._files.result
                if returned and status in {"completed", "completed-with-failures"}
                else None,
                summary_of(terminal, here=True),
            )
            self._persist()
            await self._journal.sync()
            if self._pool.running:
                # Internal completion is bounded, but RPC/UI still see a live run.
                # They must await cleaned() before publishing its terminal notification.
                self._end.set_result(end)
            await self._runners_settled()
            await self._accounted()
            await self.scope.fiber.dispose()
            if self._failure is not None:
                status, detail = "failed", str(self._failure)
            terminal = self.record.model_copy(
                update={
                    "status": status,
                    "detail": detail,
                    "held": self._record.held if self._held_when_stopped else None,
                    "ended_at": self._deps.clock(),
                    "returned": returned,
                }
            )
            self._journal.append(FinishedLine(status=status, at=self._deps.clock()))
            await self._journal.sync()
            if not self._end.done():
                self._end.set_result(
                    replace(
                        end, status=status, detail=detail, summary=summary_of(terminal, here=True)
                    )
                )
        except (Exception, ScriptLimit, asyncio.CancelledError) as error:
            failure = error
            if not self._end.done():
                self._end.set_exception(error)
        finally:
            # Even a storage/accounting failure does not permit a competing resume to
            # modify the old record while a real runner can still report late cleanup.
            if failure is not None:
                try:
                    await self._pool.stop(held=self._held_when_stopped)
                except (Exception, ScriptLimit) as error:
                    failure = error
            await self._runners_settled()
            try:
                await self._accounted()
            except (Exception, ScriptLimit) as error:
                failure = error
            pending = [task for task in (self._timer, self._auto) if task is not None]
            if pending:
                await asyncio.gather(*pending, return_exceptions=True)
            if failure is not None:
                try:
                    await self.scope.fiber.dispose()
                except (Exception, ScriptLimit) as error:
                    failure = error
                # The live process can report failure even if a broken disk cannot
                # accept its terminal record. A restart will reconcile that old record.
                terminal = self.record.model_copy(
                    update={
                        "status": "failed",
                        "detail": str(failure),
                        "stop_cause": self._cause("failure"),
                        "ended_at": self._deps.clock(),
                    }
                )
                try:
                    self._journal.append(FinishedLine(status="failed", at=self._deps.clock()))
                    await self._journal.sync()
                except Exception as error:
                    failure = error
            try:
                self._journal.close()
            except Exception as error:
                failure = error
            # All asynchronous cleanup and journal writes have ended. Keep the final
            # record under the exclusive lock, but publish it only after releasing it.
            try:
                if failure is not None:
                    terminal = self.record.model_copy(
                        update={
                            "status": "failed",
                            "detail": str(failure),
                            "stop_cause": self._cause("failure"),
                            "ended_at": self._deps.clock(),
                        }
                    )
                if terminal is not None:
                    self._record = terminal
                    self._persist()
            except Exception as error:
                failure = error
                self._record = self._record.model_copy(
                    update={
                        "status": "failed",
                        "detail": str(error),
                        "stop_cause": self._cause("failure"),
                    }
                )
            finally:
                try:
                    self._lock.release()
                except OSError as error:
                    failure = error
            try:
                self._changed()
            except Exception as error:
                failure = error
            if failure is None:
                self._clean.set_result(None)
            else:
                self._clean.set_exception(failure)

    async def _runners_settled(self) -> None:
        while self._pool.running:
            self._pool_changed_event.clear()
            await self._pool_changed_event.wait()

    async def _watch_time(self) -> None:
        while self.status in {"running", "paused", "held"}:
            self._time_changed.clear()
            self._account_time()
            remaining = self.limits.run_seconds - self._elapsed_ms / 1000
            if remaining <= 0:
                self._fatal(
                    RuntimeError(
                        f"the run took longer than {self.limits.run_seconds:g} seconds, "
                        "the most it may"
                    )
                )
                return
            try:
                await asyncio.wait_for(
                    self._time_changed.wait(),
                    timeout=min(2, remaining) if self._timed else None,
                )
            except TimeoutError:
                continue

    async def _continue_automatically(self, held: HeldRecord) -> None:
        try:
            if held.why != "limit":
                return
            resets = held.resets_at
            if (
                resets is not None
                and resets - self._deps.clock() <= self._deps.config.auto_continue_seconds * 1000
            ):
                await sleep(max(0, resets + 30_000 - self._deps.clock()) / 1000)
                if self.status == "held" and self._record.held == held:
                    await self._accounted()
                    self.proceed()
                return
            service = preset(held.service) if held.service is not None else None
            if service is None or service.balance != "deepseek":
                return
            while self.status == "held" and self._record.held == held:
                await sleep(self._deps.config.balance_seconds)
                if await self._deps.balance(service.name):
                    if self.status == "held" and self._record.held == held:
                        await self._accounted()
                        self.proceed()
                    return
        except asyncio.CancelledError:
            return
        except RunError:
            # A service reset never grants extra spending authority.
            return
        except Exception as error:
            self.log(f"the service's allowance could not be checked: {error}")

    async def _refresh_allowance(self) -> None:
        chain, task, fallback = await self._deps.spending.allowance(
            self._spend, self._record.caps, self._record.task_caps
        )
        # Taken together, so no reader sees new totals while their charge is still running.
        self._chain, self._task_spend, self._fallback = chain, task, fallback

    async def _accounted(self) -> None:
        while self._charging is not None:
            task = self._charging
            await asyncio.shield(task)
            if self._charge_failure is not None:
                break
        if self._charge_failure is not None:
            raise self._charge_failure

    async def request_permit(self, key: str) -> SpendPermit:
        """Reserve task and chain allowance around one actual model request."""
        return await self._permit(key)

    async def _permit(self, key: str | None, *, where: Where = NOWHERE) -> SpendPermit:
        while True:
            if key is None:
                await self._wait_running()
            else:
                await self.gate(key)
            await self._accounted()
            # Only an unissued call needs admission. Other work can spend its remaining
            # output budget while it waits for a pause or a spending hold to end.
            if key is None:
                self._check_output_budget(where)
            try:
                permit = await self._deps.spending.claim(
                    self._spend,
                    self._record.caps,
                    self._record.task_caps,
                    self._record.fallback_tokens,
                )
            except SpendHeld as refused:
                await self._refresh_allowance()
                self._enter_hold(key, refused.held)
                continue
            try:
                if permit.allowance is None:
                    await self._refresh_allowance()
                else:
                    self._chain, self._task_spend, self._fallback = permit.allowance
            except (Exception, ScriptLimit, asyncio.CancelledError):
                await permit.release()
                raise
            if self.status == "running" and (key is None or self._rows[key].state in _ACTIVE):

                async def release(held_permit: SpendPermit = permit) -> None:
                    try:
                        await self._accounted()
                    finally:
                        await held_permit.release()

                return SpendPermit(release)
            await permit.release()

    def _queue_charge(self, charge: _Charge) -> None:
        self._charges.append(charge)
        if self._charging is None or self._charging.done():
            self._charging = asyncio.create_task(self._charge(), name=f"spending:{self.id}")

    async def _charge(self) -> None:
        try:
            while True:
                while self._charges:
                    item = self._charges.popleft()
                    await self._deps.spending.fold(
                        self._spend,
                        item.session,
                        item.seq,
                        item.usage,
                        item.money,
                        item.unpriced,
                        item.unknown,
                    )
                await self._refresh_allowance()
                self._persist()
                self._changed()
                if not self._charges:
                    self._charging = None
                    return
        except (Exception, ScriptLimit) as error:
            self._charge_failure = error
            self._fatal(error)

    @staticmethod
    def _aside_marker(committed: Committed, purpose: str) -> tuple[int, SpentElsewhereEvent] | None:
        pending: deque[tuple[int, SpentElsewhereEvent]] = deque()
        for event in takewhile(lambda one: one.seq < committed.event.seq, committed.session.events):
            if isinstance(event.data, SpentElsewhereEvent) and event.data.purpose == purpose:
                pending.append((event.seq, event.data))
            elif isinstance(event.data, AsideEvent) and event.data.purpose == purpose and pending:
                pending.popleft()
        return pending[0] if pending else None

    def heard(self, committed: Committed) -> None:
        """Fold each new event once before the runner releases its request allowance."""
        session, event = committed.session.id, committed.event
        key = self._owners.get(session)
        if (
            key is None
            or event.seq <= self._cursors.get(session, -1)
            or (session, event.seq) in self._seen
        ):
            return
        self._seen.add((session, event.seq))
        self._cursors[session] = max(self._cursors.get(session, -1), event.seq)
        data = event.data
        changed = self._ledger.heard(committed)
        # WorkflowUsageEvent is an ignorable marker emitted only by this runner's STREAM listener.
        if isinstance(data, StepStartEvent):
            self._reported.discard(session)
        elif isinstance(data, WorkflowUsageEvent):
            self._reported.add(session)
        if isinstance(data, SpentElsewhereEvent) and data.purpose != "workflow":
            self._queue_charge(
                _Charge(session, event.seq, Usage(), data.amounts, data.unpriced, True)
            )
        elif isinstance(data, AssistantMessageEvent | AssistantAttemptEvent | AsideEvent) and not (
            isinstance(data, AsideEvent) and data.purpose == "workflow"
        ):
            model: tuple[str, str] | None = None
            for earlier in takewhile(lambda one: one.seq < event.seq, committed.session.events):
                if isinstance(earlier.data, RequestHeaderEvent):
                    config = earlier.data.config
                    model = config.provider, config.model
            usage, money, unpriced = priced(event, model, self._deps.prices)
            marker = (
                self._aside_marker(committed, data.purpose)
                if isinstance(data, AsideEvent)
                else None
            )
            if marker is not None:
                seq, paid = marker
                self._queue_charge(
                    _Charge(session, seq, Usage(), paid.amounts, paid.unpriced, False)
                )
                money = tuple(Money(currency=m.currency, amount=0) for m in paid.amounts)
                unpriced = paid.unpriced
            reported = session in self._reported and isinstance(
                data, AssistantMessageEvent | AssistantAttemptEvent
            )
            if isinstance(data, AssistantMessageEvent | AssistantAttemptEvent):
                self._reported.discard(session)
            self._queue_charge(
                _Charge(
                    session,
                    event.seq,
                    usage,
                    money,
                    unpriced,
                    not reported and _tokens(usage) == 0 and not refused_before_generation(data),
                )
            )
        row = self._rows[key]
        if isinstance(data, ApprovalAskedEvent):
            self._waiting.setdefault(key, set()).add(data.call_id)
        elif isinstance(data, ApprovalDecidedEvent):
            self._waiting.setdefault(key, set()).discard(data.call_id)
        if changed:
            usage, money, _ = self._ledger.of(key)
            self._row(key, usage=UsageRecord.of(usage), spent={m.currency: m.amount for m in money})
        if row.state in _ACTIVE:
            if isinstance(data, StepStartEvent):
                self._row(key, steps=row.steps + 1, state="running", tool=None, doing=None)
            elif isinstance(data, ToolCallEvent):
                self._row(key, calls=row.calls + 1, tool=data.name, doing=_doing(data))
            elif isinstance(data, ToolResultEvent):
                self._row(key, tool=None, doing=None)
            elif isinstance(data, ApprovalAskedEvent):
                self._row(key, state="waiting")
            elif isinstance(data, ApprovalDecidedEvent):
                self._row(
                    key,
                    state="waiting"
                    if self._waiting.get(key)
                    else "held"
                    if self.status == "held"
                    else "running",
                )
        self._changed()
