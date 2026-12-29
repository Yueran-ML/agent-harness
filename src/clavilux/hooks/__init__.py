"""Hooks: commands of the user that run at certain moments of a session.

This module is a plugin. Loading it runs the hooks that the user and the
project have written down, at five moments of a session and two of its workflows.

- ``SessionStart``: when the first turn of an agent begins. What the hooks
  write is given to the model as context.
- ``UserPromptSubmit``: before a model is sent something that a person said.
  A hook can stop that input, which ends the turn, or add to it for the model.
- ``PreToolUse``: before a tool is called. A hook can stop the call or have
  somebody asked about it.
- ``PostToolUse``: after a tool has done its work. A hook can put a reason in
  the place of the result, or add something after it.
- ``Stop``: when a turn is about to end by itself. A hook can give a reason
  for the model to go on.
- ``WorkflowStart`` and ``WorkflowEnd``: when a workflow of a conversation
  begins, and when it has ended. The workflows plugin tells of them with
  :data:`MOMENT`, once each: where the log of the conversation gets the mark
  of that start or that end. A hook is told the id of the run and its name,
  and at the end how it ended and where its result lies, if it gave one back.
  What it writes goes to nobody, the model least of all, and what it decides
  holds nothing back: the moment is over when it is told.

A hook that lets a call through has only said that it has nothing against
it. The rules and the sandbox are asked all the same: a hook can make things
stricter and never looser. So the hooks stand among the guards of the tools,
which can refuse a call and cannot let one through.

No input of a person reaches a model that the hooks have not been asked
about. A model is sent what it sees when a step begins. So before a step
begins, the hooks are asked about everything that a person said since the
last step that began, be it taken up by this step or by one that never came
to begin because something else stopped it.

The hooks of the user are in a file in the home of the program, and those of
a project in ``.clavilux/hooks.json`` at its root. The file of a project
counts only once the user has trusted it, see :mod:`clavilux.hooks.config`,
and a link in its place is not followed. Both files are read anew when a
turn begins, so a change needs no restart.

A subagent is no conversation of a person. What its tools do is checked by
the two hooks of the tools like that of any agent. The other moments are
about a person and a session of theirs: no session of a person starts with a
subagent, what it is given was written by an agent, whether its turn may end
is not for a hook to say that was written for a conversation, and only a
conversation starts a workflow. So those are not run for it. The files of
its hooks are those of the project of its parent, see
:mod:`clavilux.project_policy`.

Nothing that goes wrong with a hook goes wrong for the turn. A hook that
fails, a file that cannot be read and a mistake in this module are written
to the log, and the session goes on as if that hook were not there. What
the hooks beside it decided stands. Each run of a hook leaves two events in
the log of its session.

What a hook file holds is in :mod:`clavilux.hooks.config`, and how a hook
is run and its answer read in :mod:`clavilux.hooks.run`.
"""

import asyncio
import contextlib
import logging
import time
import weakref
from collections.abc import Callable, Mapping
from dataclasses import dataclass, field, replace
from pathlib import Path
from typing import ClassVar

from pydantic import BaseModel, Field, field_validator

from clavilux import shells
from clavilux.agent import (
    AGENTS,
    PRE_STEP,
    TURN_STOPPING,
    Agent,
    ContextSource,
    Reject,
    StepDecision,
    StepInfo,
    TurnStopping,
)
from clavilux.approval import APPROVAL, ApprovalRequest
from clavilux.fs import FS, locate
from clavilux.hooks.config import (
    RUN_EVENTS,
    TOOL_EVENTS,
    Group,
    Hook,
    HookFileError,
    Hooks,
    matches,
    names_of,
    parsed,
    trusted,
)
from clavilux.hooks.files import (
    PROJECT_FILE,
    Found,
    of_the_project,
    of_the_user,
    project_of,
    record_at,
)
from clavilux.hooks.run import Result, Status, merged, payload, run
from clavilux.kernel import Context, Next, ParallelEvent
from clavilux.llm import TextBlock, UserMessage
from clavilux.project_policy import ORIGINS, ProjectOrigins
from clavilux.session import (
    SESSIONS,
    EventData,
    Session,
    SessionError,
    Sessions,
    StepStartEvent,
    TurnStartEvent,
    UserMessageEvent,
)
from clavilux.session.store import SESSION_FILE
from clavilux.tools import (
    POST_EXECUTE,
    TOOLS,
    Accept,
    Block,
    Deny,
    Executed,
    Invocation,
    ToolFailure,
    Verdict,
)

__all__ = [
    "MOMENT",
    "ORIGINS",
    "PROJECT_FILE",
    "STOPPED_BY_A_HOOK",
    "Config",
    "HookInvokedEvent",
    "HookResultEvent",
    "Moment",
    "apply",
    "inject",
    "name",
]

name = "hooks"
inject = (AGENTS, SESSIONS, TOOLS)

logger = logging.getLogger(__name__)

STOPPED_BY_A_HOOK = "HOOK"
"""The code of a turn that ended because a hook stopped what a person said."""

_FILE_TOOLS = ("read", "write", "edit")
_SOURCE = "hook/"
_HUMAN = ("user", "steer")
_STOPPED = "[A hook of the user stopped what was said here: {}]"
_NOT_ACTED_ON = "what the %s hooks answered could not be acted on"

_now = time.monotonic


class Config(BaseModel):
    """The config of the hooks.

    Attributes:
        user_file: The hook file of the user.
        trust_file: The record of the hook files of projects that the user
            trusts. Without it no project is trusted.
        project: Whether the hook file of the project is read at all.
        max_stop_continuations: How often in one turn a hook may keep the
            model going when the turn would end.
        max_context_chars: How many characters of a reason, and of what a
            hook adds for the model, are taken.
    """

    user_file: Path | None = None
    trust_file: Path | None = None
    project: bool = True
    max_stop_continuations: int = Field(default=3, ge=0)
    max_context_chars: int = Field(default=10000, ge=100)

    @field_validator("user_file", "trust_file")
    @classmethod
    def _whole(cls, given: Path | None) -> Path | None:
        # The session and the command line that trusts for it have to mean the same file,
        # from whatever directory each was started.
        if given is not None and not given.is_absolute():
            raise ValueError(f"{given} does not begin at a root. Give the whole path")
        return given


class HookInvokedEvent(EventData):
    """A hook is about to run.

    Attributes:
        event: The moment that it runs for.
        command: Its command.
    """

    event_type: ClassVar[str] = "hook/invoked"
    ignorable: ClassVar[bool] = True

    event: str
    command: str


class HookResultEvent(EventData):
    """A hook has run.

    Attributes:
        event: The moment that it ran for.
        command: Its command.
        status: How the run ended.
        exit_code: The exit code of the command, if it came to its end.
        duration_ms: How long the run took.
        reason: Why the hook stops something or wants somebody asked, if it
            does.
    """

    event_type: ClassVar[str] = "hook/result"
    ignorable: ClassVar[bool] = True

    event: str
    command: str
    status: Status
    exit_code: int | None
    duration_ms: int
    reason: str


@dataclass(frozen=True, slots=True)
class Moment:
    """A moment of a conversation that another plugin tells of, for the hooks to run at.

    Attributes:
        session: The session of the conversation, the one that a person talks to.
        cwd: The working directory of its agent.
        event: The moment, one of :data:`clavilux.hooks.config.RUN_EVENTS`.
        told: What this moment adds to what every hook is told. It is JSON.
    """

    session: Session
    cwd: Path
    event: str
    told: Mapping[str, object]


MOMENT: ParallelEvent[Moment] = ParallelEvent("hooks/moment")
"""Told by another plugin, such as the workflows, of a moment of a conversation.

The hooks of that moment have run once this has been awaited. Without this plugin nobody
listens, and nothing runs.
"""


@dataclass(frozen=True, slots=True)
class _Loaded:
    """The hooks that count for a session, as the files held them when a turn began."""

    project: Path
    groups: Mapping[str, tuple[Group, ...]] = field(default_factory=dict[str, tuple[Group, ...]])
    origin: ProjectOrigins | None = None


def _text(message: UserMessage) -> str:
    return "".join(block.text for block in message.content)


def _note(source: str, text: str) -> UserMessageEvent:
    return UserMessageEvent(
        message=UserMessage(content=(TextBlock(text=text),)), source=_SOURCE + source
    )


class _Bridge:
    """Runs the hooks of a session at their moments, and does what they answer."""

    def __init__(self, ctx: Context, config: Config, sessions: Sessions) -> None:
        self._ctx = ctx
        self._config = config
        self._sessions = sessions
        self._shell = shells.find()
        self._loaded: weakref.WeakKeyDictionary[Session, _Loaded] = weakref.WeakKeyDictionary()
        self._started: weakref.WeakSet[Session] = weakref.WeakSet()
        # Where the inputs lie that the hooks let through, of those that no model was sent yet.
        self._passed: weakref.WeakKeyDictionary[Session, set[int]] = weakref.WeakKeyDictionary()
        self._kept_going: weakref.WeakKeyDictionary[Session, tuple[int, int]] = (
            weakref.WeakKeyDictionary()
        )
        # What was said about a file, so that it is said once and not at every turn.
        self._said: set[str] = set()

    # Reading the files

    def _once(self, text: str) -> None:
        if text not in self._said:
            self._said.add(text)
            logger.warning("%s", text)

    def _held(self, found: Found) -> Hooks | None:
        """Return what a hook file holds. If it cannot be read or used, say why and return none."""
        if found.problem is not None:
            self._once(f"the hook file {found.path} cannot be read: {found.problem}")
        if found.content is None:
            return None
        try:
            return parsed(found.content)
        except HookFileError as error:
            self._once(f"the hook file {found.path} is not used: {error}")
            return None

    def _groups(self, found: Found, hooks: Hooks) -> Mapping[str, tuple[Group, ...]]:
        """Return the groups of a hook file that counts, and say what was passed over in it."""
        for warning in hooks.warnings:
            self._once(f"in the hook file {found.path}: {warning}")
        return hooks.groups

    def _read(self, cwd: Path) -> _Loaded:
        """Read the hook files that count for a working directory. This blocks."""
        config = self._config
        project = project_of(cwd)
        found: list[Mapping[str, tuple[Group, ...]]] = []
        if config.user_file is not None:
            mine = of_the_user(config.user_file)
            hooks = self._held(mine)
            if hooks is not None:
                found.append(self._groups(mine, hooks))
        if config.project:
            theirs = of_the_project(project)
            hooks = self._held(theirs)
            if hooks is not None:
                assert theirs.content is not None
                if trusted(record_at(config.trust_file), theirs.path, theirs.content):
                    found.append(self._groups(theirs, hooks))
                elif hooks.groups:
                    # A file that would run nothing needs nobody's trust, and no word here.
                    self._once(
                        f"the hooks of this project are not run: the file {theirs.path} is not "
                        "trusted as it is now. 'clavilux hooks list' shows what it would run, "
                        "and 'clavilux hooks trust' trusts it"
                    )
        groups: dict[str, tuple[Group, ...]] = {}
        for one in found:
            for event, listed in one.items():
                groups[event] = (*groups.get(event, ()), *listed)
        return _Loaded(project, groups)

    async def _hooks(
        self, session: Session, cwd: Path, *, anew: bool, kept: bool = True
    ) -> _Loaded:
        origin = ORIGINS.get(session)
        # A delegated session may outlive its parent. Check the parent's current
        # file and trust on each call, including changes made within a turn.
        loaded = None if anew or origin is not None else self._loaded.get(session)
        if loaded is None or loaded.origin is not origin:
            policy_cwd = cwd if origin is None else origin.parent_cwd
            read = await asyncio.to_thread(self._read, policy_cwd)
            loaded = replace(read, origin=origin)
            if kept:
                # What a turn read holds for the rest of it; a moment of a workflow keeps out.
                self._loaded[session] = loaded
        return loaded

    # Running them

    @staticmethod
    def _logged(session: Session, data: EventData) -> None:
        """Write the run of a hook into the log of its session, while that is open.

        A frontend closes a conversation as soon as its workflows are cleaned up, and the
        hooks of their ends may still be running then: they run all the same, unwritten.
        """
        if not session.closed:
            session.append(data)

    def _transcript(self, session: Session, cwd: Path) -> Path | None:
        try:
            return self._sessions.directory(cwd, session.id) / SESSION_FILE
        except SessionError:
            # Sessions are kept in memory, so there is no file to point to.
            return None

    async def _one(
        self,
        session: Session,
        cwd: Path,
        project: Path,
        event: str,
        hook: Hook,
        told: bytes,
        shell: str,
    ) -> Result:
        """Run one hook, write its run into the log, and return what it answered.

        What goes wrong here goes wrong for this one hook. It counts as a
        hook that failed, which stops nothing, and what it answered before
        things went wrong stands.
        """
        result = Result("failed")
        try:
            self._logged(session, HookInvokedEvent(event=event, command=hook.command))
            began = _now()
            try:
                result = await run(
                    hook,
                    event,
                    told,
                    shell=shell,
                    cwd=cwd,
                    project=project,
                    limit=self._config.max_context_chars,
                )
            finally:
                # Also when the turn was cancelled meanwhile and the hook with it.
                self._logged(
                    session,
                    HookResultEvent(
                        event=event,
                        command=hook.command,
                        status=result.status,
                        exit_code=result.exit_code,
                        duration_ms=round((_now() - began) * 1000),
                        reason=result.reason,
                    ),
                )
            for warning in result.warnings:
                logger.warning("the %s hook %r: %s", event, hook.command, warning)
            if result.status == "timed-out":
                logger.warning(
                    "the %s hook %r was stopped after %g seconds", event, hook.command, hook.timeout
                )
            if result.message:
                logger.warning("the %s hook %r says: %s", event, hook.command, result.message)
        except Exception as error:
            logger.error("the %s hook %r could not be run", event, hook.command, exc_info=error)
        return result

    async def _run(
        self,
        session: Session,
        cwd: Path,
        event: str,
        more: Callable[[], Mapping[str, object]],
        names: tuple[str, ...] = (),
        *,
        anew: bool = False,
        kept: bool = True,
    ) -> Result:
        """Run the hooks of a moment and return what they come to. This fails for nobody.

        Args:
            session: The session.
            cwd: The working directory of its agent.
            event: The moment.
            more: Works out what this moment adds to what every hook is told.
                It is asked only if there is a hook to tell.
            names: The names that the tool of this moment goes by, if it has one.
            anew: Whether the hook files are read again first.
            kept: Whether what was read again holds for what follows in the turn.
        """
        results: list[Result] = []
        try:
            loaded = await self._hooks(session, cwd, anew=anew, kept=kept)
            groups = [
                group
                for group in loaded.groups.get(event, ())
                if event not in TOOL_EVENTS or matches(group.matcher, names)
            ]
            shell = self._shell
            if groups and shell is None:
                self._once("no hook is run: the shell of this system is not installed")
            elif groups and shell is not None:
                hooks = [hook for group in groups for hook in group.hooks]
                told = payload(event, session.id, self._transcript(session, cwd), cwd, more())
                for hook in hooks:
                    answered = await self._one(
                        session, cwd, loaded.project, event, hook, told, shell
                    )
                    # One by one: what a hook answered stands, whatever becomes of the next.
                    results.append(answered)
        except Exception as error:
            logger.error("running the %s hooks failed", event, exc_info=error)
        # What the hooks answered before something went wrong is what they answered.
        return merged(results, self._config.max_context_chars)

    # The moments

    async def session_start(self, agent: Agent) -> str | None:
        """Run the hooks of a session that begins, once, and give what they write to the model."""
        session = agent.session
        if session.delegation_depth or session in self._started:
            # No session of a person begins with a subagent.
            return None
        self._started.add(session)
        turns = sum(isinstance(event.data, TurnStartEvent) for event in session.events)
        source = "resume" if turns > 1 else "startup"
        told = {"source": source}
        result = await self._run(session, agent.cwd, "SessionStart", lambda: told, anew=True)
        return result.context or None

    async def told(self, moment: Moment) -> None:
        """Run the hooks of a moment that another plugin tells of. Nobody gets what they write.

        The files are those that count for the conversation, read anew, with the trust of
        its project as for every other moment. A session that no person talks to has none
        of these moments, and a moment that this module does not know runs nothing.
        """
        session = moment.session
        if session.delegation_depth or moment.event not in RUN_EVENTS:
            return
        told = dict(moment.told)
        # What they answered stands in the log of the session, and is acted on by nobody.
        # What they are read from is theirs alone: a turn under way keeps the hooks it read.
        await self._run(session, moment.cwd, moment.event, lambda: told, anew=True, kept=False)

    def _waiting(self, session: Session) -> list[int]:
        """Return where the inputs of a person lie that no model was sent and no hook let through.

        A model is sent what it sees when a step begins. So whatever a
        person said that lies after the last step that began, and is still
        seen, has reached no model. A step may have taken it up and never
        begun: something else stopped that step, or the turn failed before
        it came to ask.
        """
        events = session.events
        began = next(
            (event.seq for event in reversed(events) if isinstance(event.data, StepStartEvent)), -1
        )
        # What lies before a step that began was sent, and is nothing to remember any more.
        passed = {seq for seq in self._passed.get(session, ()) if seq > began}
        self._passed[session] = passed
        waiting: list[int] = []
        for seq in reversed(session.surface):
            if seq <= began:
                break
            data = events[seq].data
            if isinstance(data, UserMessageEvent) and data.source in _HUMAN and seq not in passed:
                waiting.append(seq)
        waiting.reverse()
        return waiting

    async def before_a_step(
        self, info: StepInfo, proceed: Next[StepInfo, StepDecision]
    ) -> StepDecision:
        """Run the hooks for what a person said and a model has not been sent yet."""
        agent = info.agent
        session = agent.session
        if session.delegation_depth:
            # What a subagent is given was written by an agent, and no person said it.
            return await proceed(info)
        stopped: list[str] = []
        # The hook files are read again when a turn begins.
        anew = info.step == 1
        for seq in self._waiting(session):
            data = session.events[seq].data
            assert isinstance(data, UserMessageEvent)
            told = {"prompt": _text(data.message)}
            result = await self._run(
                session, agent.cwd, "UserPromptSubmit", lambda told=told: told, anew=anew
            )
            anew = False
            try:
                if result.decision == "block":
                    # Left where it is, the model would read it in the next turn all the same.
                    note = _note("UserPromptSubmit", _STOPPED.format(result.reason))
                    session.append(note, replaces=[seq])
                elif result.context:
                    session.append(_note("UserPromptSubmit", result.context))
            except Exception as error:
                logger.error(_NOT_ACTED_ON, "UserPromptSubmit", exc_info=error)
            if result.decision == "block":
                # Every other input is looked at all the same: the turn ends, and what is
                # left where a model sees it will be read by the turn after this one.
                stopped.append(result.reason)
            else:
                self._passed[session].add(seq)
        if stopped:
            return Reject(f"a hook stopped the input: {stopped[0]}", STOPPED_BY_A_HOOK)
        return await proceed(info)

    async def guard(self, ctx: Context, invocation: Invocation) -> Deny | None:
        """Run the hooks for a call that is about to be made, and refuse it if they say so.

        Args:
            ctx: The context of the agent that makes the call. Whoever is asked
                about the call is asked through it, so that the one who answers
                is the one who answers for this agent.
            invocation: The call.
        """
        run_ = invocation.run
        tool = invocation.tool.name
        result = await self._run(
            run_.session,
            run_.cwd,
            "PreToolUse",
            lambda: self._about(invocation),
            names_of(tool),
        )
        if result.decision == "block":
            return Deny(f"a hook stopped the call: {result.reason}", "HOOK_BLOCKED")
        if result.decision == "ask":
            from clavilux.permissions import PERMISSIONS

            why = result.reason or "A hook wants somebody asked about this call."
            if ctx.get(PERMISSIONS) and "permissions" in ctx.use(TOOLS).guards:
                run_.hook_reason = why
                return None
            approval = ctx.get(APPROVAL)
            outcome = "unavailable"
            if approval is not None:
                target = invocation.target
                outcome = await approval.ask(
                    ctx,
                    ApprovalRequest(
                        session=run_.session,
                        call_id=run_.call_id,
                        tool=tool,
                        summary=f"{tool}: {target}" if target else tool,
                        reason=why,
                        target=target,
                    ),
                )
            if outcome != "allowed-once":
                return Deny(
                    f"Hook approval was not obtained: {why}",
                    "HOOK_BLOCKED",
                )
        # Nothing against it. Whether it may run is for the other guards to say.
        return None

    async def after_a_call(self, executed: Executed, proceed: Next[Executed, Verdict]) -> Verdict:
        """Run the hooks for a call that a tool has carried out."""
        verdict = await proceed(executed)
        if not isinstance(verdict, Accept):
            return verdict
        invocation = executed.invocation
        run_ = invocation.run
        result = await self._run(
            run_.session,
            run_.cwd,
            "PostToolUse",
            lambda: {**self._about(invocation), "tool_response": verdict.text},
            names_of(invocation.tool.name),
        )
        if result.decision == "block":
            return Block(f"a hook withheld it: {result.reason}")
        if result.context:
            return Accept(f"{verdict.text}\n\n[A hook of the user adds:]\n{result.context}")
        return verdict

    async def stopping(self, stopping: TurnStopping) -> None:
        """Run the hooks for a turn that is about to end, and keep it going if they say so."""
        agent = stopping.agent
        session = agent.session
        if session.delegation_depth:
            # Such a hook was written for the turns of a conversation.
            return
        turn, count = self._kept_going.get(session, (stopping.turn, 0))
        if turn != stopping.turn:
            count = 0
        told = {"stop_hook_active": count > 0}
        result = await self._run(session, agent.cwd, "Stop", lambda: told)
        if result.decision != "block":
            return
        if count >= self._config.max_stop_continuations:
            logger.warning(
                "a Stop hook wants the turn to go on, and it has done so %d times already. "
                "The turn ends",
                count,
            )
            return
        self._kept_going[session] = (stopping.turn, count + 1)
        try:
            agent.steer(result.reason, source=_SOURCE + "Stop")
        except Exception as error:
            logger.error(_NOT_ACTED_ON, "Stop", exc_info=error)

    def _about(self, invocation: Invocation) -> dict[str, object]:
        """Return what a hook is told about a call."""
        tool = invocation.tool.name
        given: dict[str, object] = dict(invocation.args.model_dump(mode="json"))
        path = given.get("path")
        if tool in _FILE_TOOLS and isinstance(path, str):
            # The hooks that are most common, such as a formatter, go by this. A path that
            # names no file is left for the tool to refuse.
            with contextlib.suppress(ToolFailure):
                seam = self._ctx.get(FS)
                # A model may name the file the way the place of its commands has it.
                here = path if seam is None else seam.here(invocation.run.session, path)
                given["file_path"] = str(locate(invocation.run.cwd, here).path)
        return {
            "tool_name": names_of(tool)[-1],
            "tool_input": given,
            "tool_use_id": invocation.run.call_id,
        }


def apply(ctx: Context, config: Config) -> None:
    """Run the hooks of the user and of the project at their moments."""
    sessions = ctx.use(SESSIONS)
    sessions.declare(ctx, HookInvokedEvent, HookResultEvent)
    bridge = _Bridge(ctx, config, sessions)
    # After the instructions of the project, and before the facts of the run.
    source = ContextSource(bridge.session_start, order=50, kind="note")
    ctx.use(AGENTS).context.add(ctx, "hooks", source)
    ctx.on(PRE_STEP, bridge.before_a_step)
    ctx.use(TOOLS).guards.add(ctx, name, bridge.guard)
    ctx.on(POST_EXECUTE, bridge.after_a_call)
    ctx.on(TURN_STOPPING, bridge.stopping)
    ctx.on(MOMENT, bridge.told)
