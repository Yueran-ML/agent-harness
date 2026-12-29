"""The service process at work: what it is asked for, and what it tells without being asked.

Another program holds the conversation here, an interface in a window. It
sends requests, a line each, and is sent answers. What happens in the
session is sent to it as it happens: every event of the log, every chunk of a
reply that is being written, and where the agent stands.

A request is done in the order in which it came. A line is read, and what it
asks for is done before the next one is read, so something that is said to a
turn on its way does not overtake the task that began the turn. Some kinds of
request may take long: a command, the lists of the stored sessions and of the
skills, and every request about workflows. What they need to look at is looked
at when they come, like everything else, and the work itself is done on the
side. So a request that stops the agent is heard while a command has the agent
sum up the conversation, and a workflow is stopped while the agent works.

An interface that asks about workflows is told of the runs of its workspace as
they go, and is asked the questions of their agents. One that never asks hears
nothing of them, nor of withdrawn questions.

The conversation is with one agent at a time. One that it leaves while a
workflow that it began still runs in this process is kept open, though nothing
of it is told: the notice of the workflow reaches it at once and has it go on
with its work. Once its workflows have ended and it is at rest, it is put away.
A session that is opened while its agent is kept is taken up by that agent.

A command that was taken comes before whatever is asked for after it, although
its work begins a little later than the next line is read. What is given to
the agent while a command is carried out is kept back until the command is
over, and an order to stop that comes before the command has begun keeps it
from beginning.

Where the agent stands is told from one place, :meth:`Server._look`. It is
asked whenever something may have changed, and says something only when what
it would say differs from what it said last. What it tells is where the agent
stands, and not what was asked of this program: a command that is carried out
at once changes nothing, and one that has the agent work is told of when the
agent writes down that it has begun.

A call that needs a yes is put to the interface as a request of this side.
Only a plain yes lets the call go ahead. Whatever else comes back, an error
included, is a no.
"""

import asyncio
import contextlib
import functools
import logging
import sys
import weakref
from collections.abc import AsyncIterator, Awaitable, Callable, Sequence
from pathlib import Path
from typing import Annotated, Any, Literal, cast

from pydantic import AfterValidator, BaseModel, ConfigDict, Field, FiniteFloat, ValidationError

import clavilux
from clavilux.agent import (
    STREAM,
    Agent,
    AgentError,
    Agents,
    AgentSpec,
    InboxItem,
    StreamFrame,
    reword,
    take_back,
    waiting,
)
from clavilux.approval import APPROVAL, APPROVAL_ASK, ApprovalRequest, Outcome
from clavilux.apps.common import DEFAULT_PROMPT, model_named, open_agent
from clavilux.apps.effort import (
    Effort,
    Style,
    effort_named,
    effort_of,
    offered,
    reasoning_of,
    style_of,
    told_at,
)
from clavilux.apps.serve import wire as wires
from clavilux.apps.serve.rpc import (
    CANNOT_OPEN,
    INTERNAL_ERROR,
    INVALID_PARAMS,
    INVALID_REQUEST,
    LEAVING,
    METHOD_NOT_FOUND,
    NO_RUN,
    NO_SESSION,
    NOT_IDLE,
    NOT_INITIALIZED,
    NOT_QUEUED,
    RUN_ELSEWHERE,
    RUN_STATE,
    SESSION_BUSY,
    STOPPED,
    Id,
    MalformedLineError,
    Notification,
    Request,
    Response,
    RpcError,
    answered,
    asked,
    parsed,
    refused,
    text,
    told,
)
from clavilux.apps.serve.wire import WIRE, Wire
from clavilux.checkpoints import CHECKPOINTS, CheckpointError, checkpoints_of
from clavilux.commands import CommandReply, Commands, is_command
from clavilux.kernel import Context
from clavilux.llm import CallConfig
from clavilux.permissions import PERMISSIONS, Preset
from clavilux.plan import planning
from clavilux.prices import SPENDING
from clavilux.sandbox import SANDBOX
from clavilux.schedules import (
    RUNNER,
    SCHEDULE_DONE,
    SCHEDULE_STARTED,
    Done,
    Started,
    TaskRunningError,
)
from clavilux.schedules.store import SchedulesError
from clavilux.session import (
    SESSION_EVENT,
    TURN,
    Committed,
    EventData,
    Session,
    SessionError,
    SessionEvent,
    SessionLockedError,
    Sessions,
    UnreadableSessionError,
    encode_event,
)
from clavilux.session.marks import Mark, titled
from clavilux.session.store import SESSION_FILE
from clavilux.skills import SKILLS, one_line
from clavilux.spill import SPILL
from clavilux.video import VIDEO_PROGRESS, RenderProgress
from clavilux.workflows.events import (
    WORKFLOW_ASK,
    WORKFLOW_ASKABLE,
    WORKFLOW_ENDED,
    WORKFLOW_UPDATE,
    RunAnswer,
    RunEnded,
    RunPlace,
    RunQuestion,
    RunUpdate,
)
from clavilux.workflows.records import RUN_ID
from clavilux.workflows.run import Run
from clavilux.workflows.saved import SaveRefused
from clavilux.workflows.script import ScriptInvalid
from clavilux.workflows.service import WORKFLOWS, Workflows
from clavilux.workflows.types import (
    LIVE,
    Edit,
    EditsInvalid,
    RunError,
    RunErrorCode,
    RunStatus,
)

__all__ = ["PAGE_BYTES", "PAGE_EVENTS", "PROTOCOL", "Config", "Server"]

logger = logging.getLogger(__name__)

PROTOCOL = 1
"""The version of the protocol that this program speaks."""

PAGE_EVENTS = 500
"""How many events of a session are given at once, at most."""

PAGE_BYTES = 4 * 1024 * 1024
"""About how long the events that are given at once may be together. One is always given."""

_LAST_WORK_SECONDS = 1.0
"""How long what is done on the side is given to come to its end when the program leaves."""

_KEPT = 8
"""How many agents that the conversation left are kept open for their live workflows, at most."""

_NO_TERMINAL = (
    "clavilux: serve talks over its standard input and output, and this process has none: {}"
)
_TOO_LONG = "The line is longer than this program takes, and what it held was dropped."
_NOT_GREETED = "Nothing was asked for yet with initialize, and that comes first."
_GREETED = "initialize was asked for already. It is asked for once."
_NO_SESSION = "No session is open. session/open opens one."
_INSIDE = "Something went wrong inside the service process. Its log says what."
_LEAVING = "The program is leaving, and this was broken off."
_NO_WORKFLOWS = "Workflows are not available in this program."
_NO_SCHEDULES = "Tasks that run at set times are not available in this program."
_YOURS = frozenset({"user", "steer"})
"""Where what waits came from where it may be taken back or reworded: what the person said."""
_RUN_CODES: dict[RunErrorCode, int] = {
    "NO_RUN": NO_RUN,
    "RUN_STATE": RUN_STATE,
    "RUN_ELSEWHERE": RUN_ELSEWHERE,
}
"""The code of the answer to a workflow that cannot do what was asked, by the service's name."""
_STOPPABLE: frozenset[RunStatus] = frozenset(status for status in LIVE if status != "stopping")
"""Where a run is told to stop. One that is stopping or has ended is only waited for."""


class Config(BaseModel):
    """The config of the service process.

    Attributes:
        model: The model that the agent talks to, and how.
        cwd: The working directory of the agent.
        system_prompt: The instructions that open a conversation.
    """

    model: CallConfig
    cwd: Path
    explicit_permission: Preset | None = None
    system_prompt: str = DEFAULT_PROMPT


class _Params(BaseModel):
    """What a request is asked with. What a newer interface adds to it is passed over."""

    model_config = ConfigDict(extra="ignore", strict=True)


class _Client(_Params):
    name: str = ""
    version: str = ""


class _Initialize(_Params):
    protocol: int = Field(ge=1)
    client: _Client = _Client()


class _Open(_Params):
    session_id: str | None = None


class _Listing(_Params):
    all: bool = False


class _Stored(_Params):
    session_id: str


class _RewindPreview(_Stored):
    turn: Annotated[int, Field(ge=1)] | Literal["back"]


class _Rename(_Stored):
    title: str | None


class _Pin(_Stored):
    pinned: bool


class _Archive(_Stored):
    archived: bool


class _Events(_Params):
    start: int = Field(alias="from", ge=0)
    limit: int = Field(default=PAGE_EVENTS, ge=1)


class _Said(_Params):
    text: str


class _Steered(_Said):
    now: bool = False


class _Line(_Params):
    line: str


class _Queued(_Params):
    seq: int = Field(ge=0)
    index: int = Field(default=0, ge=0)


class _Requeued(_Queued):
    text: str


class _Nothing(_Params):
    pass


class _Task(_Params):
    id: str


def _run_id(value: str) -> str:
    if RUN_ID.fullmatch(value) is None:
        raise ValueError("not a workflow run id")
    return value


_RunId = Annotated[str, AfterValidator(_run_id)]


class _Runs(_Params):
    all: bool = False
    archived: bool = False


class _Run(_Params):
    run_id: _RunId


class _WorkflowArchive(_Run):
    archived: bool = True


class _Watch(_Params):
    run_ids: list[_RunId]


class _Continue(_Run):
    caps: dict[str, FiniteFloat] | None = None
    fallback_tokens: int | None = Field(default=None, ge=1, strict=True)
    acknowledge_unknown: bool = Field(default=False, strict=True)


class _Edit(_Params):
    old: str
    new: str


class _Resume(_Run):
    edits: list[_Edit] = []
    reuse: Literal["all"] | None = None


class _Skip(_Run):
    key: str


def _words(value: str) -> str:
    if not value.strip():
        raise ValueError("there is nothing in it")
    return value


_Words = Annotated[str, AfterValidator(_words)]


class _Steer(_Skip):
    text: _Words


class _Reprompt(_Skip):
    prompt: _Words


class _AgentEvents(_Skip):
    start: int = Field(alias="from", ge=0)
    limit: int = Field(default=PAGE_EVENTS, ge=1)


class _Save(_Run):
    name: str
    home: bool = False
    replace: bool = False


Work = Awaitable[str | None]
"""What is left to do for a request. It gives the result as JSON, or ``None`` if the
request was answered meanwhile."""


def _unusable(error: ValueError) -> RpcError:
    """Refuse params that name nothing that can be, and say why in a sentence."""
    return RpcError(INVALID_PARAMS, f"{error}.")


def _words_of(item: InboxItem) -> str:
    return "\n".join(block.text for block in item.message.content)


def _what_is_wrong(error: ValidationError) -> str:
    """Say in a sentence what is wrong with the params of a request."""
    first = error.errors()[0]
    where = ".".join(str(part) for part in first["loc"])
    return f"{where}: {first['msg']}" if where else first["msg"]


async def _ended(agent: Agent, stopped: Exception | None = None) -> Exception | None:
    """End an agent properly: a turn that is running is stopped first.

    The agent is ended as far as it can be, whatever goes wrong on the way. A
    session that cannot be written any more fails the order to stop its turn,
    which has to write down what it drops, and its agent is put away all the
    same.

    Args:
        agent: The agent to end.
        stopped: What failed the order to stop its turn, if that order was given before and
            failed. The turn was stopped all the same, and is not told again: that could only
            fail once more, for the same reason told in other words.

    Returns:
        What kept the session from being written to its end, if something did: what went
        wrong first.
    """
    failure = stopped
    try:
        if stopped is None and TURN.of(agent.session).in_turn:
            agent.cancel("user")
    except Exception as error:
        failure = error
    try:
        await asyncio.shield(agent.close())
        await agent.when_idle()
    except Exception as error:
        failure = failure or error
    return failure


class Server:
    """A conversation with one agent at a time, held by another program over a wire."""

    def __init__(
        self,
        ctx: Context,
        config: Config,
        agents: Agents,
        sessions: Sessions,
        commands: Commands,
    ) -> None:
        self._ctx = ctx
        self._config = config
        self._agents = agents
        self._sessions = sessions
        self._commands = commands
        self._model = config.model
        # The level of effort that was chosen in this run, or None to go by the config.
        self._effort: Effort | None = None
        self._send: Callable[[str], None] = lambda line: None
        self._greeted = False
        self._leaving = False
        self._ended: bool | None = None
        self._agent: Agent | None = None
        # Why the agent of the conversation has stopped for good, if it has.
        self._stopped: str | None = None
        # The agent that a command is being carried out for, and the carrying out of it.
        self._commanding: Agent | None = None
        self._carrying: asyncio.Future[str] | None = None
        # What was given to that agent since the command was taken, and waits for its end.
        self._held: list[tuple[Callable[[str], None], str]] = []
        # Whether a session of this run could not be written to its end.
        self._lost = False
        # What was allowed for the rest of a session, by the id of the session.
        self._granted: dict[str, list[tuple[str, str | None]]] = {}
        # What was said last of where the agent stands.
        self._said: str | None = None
        self._watching: asyncio.Future[None] | None = None
        # What is done on the side, and the agents that are being ended, each with the id of the
        # session that it holds until it is.
        self._working: set[asyncio.Future[None]] = set()
        self._ending: dict[asyncio.Future[None], str] = {}
        # What failed the order to stop the turn of an agent that was to be kept, which is put
        # away instead: that is what is told of it.
        self._unstopped: dict[Agent, Exception] = {}
        # The agents that the conversation left while a run of theirs was live, the oldest
        # first, each with what puts it away once its runs have ended and it is at rest.
        self._kept: dict[str, tuple[Agent, asyncio.Future[None]]] = {}
        # The agents whose events and questions are listened to: one that is taken up again
        # after it was kept is listened to as it was, and not a second time.
        self._listened: weakref.WeakSet[Agent] = weakref.WeakSet()
        # The questions that wait for an answer of the interface, by their ids.
        self._questions: dict[Id, asyncio.Future[Response]] = {}
        self._asked = 0
        # Whether the interface has asked about workflows: only then is it told of them, so that
        # an interface that knows nothing of them hears exactly what it heard before they came.
        self._told_workflows = False
        # The runs whose agents every update of the run carries.
        self._watched_runs: set[str] = set()
        self._methods: dict[str, tuple[type[_Params], Callable[[Any, Id], Work]]] = {
            "initialize": (_Initialize, self._initialize),
            "session/list": (_Listing, self._list),
            "session/rename": (_Rename, self._rename),
            "session/pin": (_Pin, self._pin),
            "session/archive": (_Archive, self._archive),
            "session/delete": (_Stored, self._delete),
            "session/open": (_Open, self._open),
            "session/events": (_Events, self._events),
            "session/prompt": (_Said, self._prompt),
            "session/steer": (_Steered, self._steer),
            "session/cancel": (_Nothing, self._cancel),
            "session/unqueue": (_Queued, self._unqueue),
            "session/requeue": (_Requeued, self._requeue),
            "session/command": (_Line, self._command),
            "session/revokeGrants": (_Stored, self._revoke_grants),
            "session/rewindPreview": (_RewindPreview, self._rewind_preview),
            "session/skills": (_Nothing, self._skills),
            "schedule/run": (_Task, self._schedule_run),
            "schedule/stop": (_Task, self._schedule_stop),
            "workflow/list": (_Runs, self._workflow_list),
            "workflow/archive": (_WorkflowArchive, self._workflow_archive),
            "workflow/get": (_Run, self._workflow_get),
            "workflow/watch": (_Watch, self._workflow_watch),
            "workflow/stop": (_Run, self._workflow_stop),
            "workflow/pause": (_Run, self._workflow_pause),
            "workflow/continue": (_Continue, self._workflow_continue),
            "workflow/resume": (_Resume, self._workflow_resume),
            "workflow/skip": (_Skip, self._workflow_skip),
            "workflow/steer": (_Steer, self._workflow_steer),
            "workflow/reprompt": (_Reprompt, self._workflow_reprompt),
            "workflow/agent_events": (_AgentEvents, self._workflow_agent_events),
            "workflow/save": (_Save, self._workflow_save),
            "workflow/saved": (_Nothing, self._workflow_saved),
            "shutdown": (_Nothing, self._shutdown),
        }

    # The frontend

    async def run(self) -> int:
        """Serve whoever holds the other end of the wire, until it leaves.

        Returns:
            0 when the other side left, 1 if a session of this run could not
            be written to its end, and 2 if there is no wire to speak over.
        """
        self._ctx.on(VIDEO_PROGRESS, self._video_progress)
        self._ctx.on(SCHEDULE_DONE, self._scheduled)
        self._ctx.on(SCHEDULE_STARTED, self._schedule_started)
        self._ctx.on(WORKFLOW_UPDATE, self._workflow_update)
        self._ctx.on(WORKFLOW_ENDED, self._workflow_done)
        self._ctx.on(WORKFLOW_ASK, self._workflow_ask)
        self._ctx.on(WORKFLOW_ASKABLE, self._workflow_askable)
        wire = self._ctx.get(WIRE)
        if wire is None:
            try:
                wire = wires.taken()
            except OSError as error:
                print(_NO_TERMINAL.format(error), file=sys.stderr)
                return 2
        return await self.serve(wire)

    async def serve(self, wire: Wire) -> int:
        """Do what the lines of a wire ask for, until one asks to leave or they end."""
        self._send = wire.send
        try:
            await self._hear(wire.lines())
        finally:
            failed = await self._end()
            await wire.close()
        return 1 if failed else 0

    async def model(self, agent: Agent, rest: str) -> str:
        """Carry out the command that shows the model, or names another one."""
        if rest:
            self._model = model_named(self._config.model, rest)
            self._hand_down(agent)
            self._look()
            return f"The model is {rest} from the next request on."
        return f"The model is {self._model.model}. Another one is named with /model ID."

    async def effort(self, agent: Agent, rest: str) -> str:
        """Carry out the command that shows how hard the model thinks, or chooses another level."""
        chosen, said = effort_named(self._chosen_effort(), self._levels(), rest)
        if chosen is not None:
            self._effort = chosen
            self._hand_down(agent)
            self._look()
        return said

    # The model, and how hard it thinks

    def _style(self) -> Style:
        """How the service in use is told how much to reason."""
        return style_of(self._ctx, self._model.provider)

    def _levels(self) -> tuple[Effort, ...]:
        """The levels that the service in use offers, the least first."""
        return offered(self._style(), self._config.model.reasoning)

    def _chosen_effort(self) -> Effort:
        """The level of effort in force: the one that was chosen in this run, or the config's."""
        if self._effort is not None:
            return self._effort
        return effort_of(self._config.model.reasoning, self._style())

    def _call(self) -> CallConfig:
        """The model that a request of this run asks, and how much it asks it to reason.

        Until a level is chosen in this run, it asks what the config asks.
        """
        if self._effort is None:
            return self._model
        reasoning = reasoning_of(self._effort, self._style(), self._config.model.reasoning)
        return self._model.model_copy(update={"reasoning": reasoning})

    def _hand_down(self, agent: Agent) -> None:
        """Have ``agent`` ask what this run asks from its next request on.

        So does the agent of the conversation where that is another one by now, as where a
        session was opened while a command was carried out. The subagents that either makes
        from then on ask the same: a subagent is made from the spec of its parent.
        """
        call = self._call()
        agent.spec = agent.spec.model_copy(update={"model": call})
        current = self._agent
        if current is not None and current is not agent:
            current.spec = current.spec.model_copy(update={"model": call})

    # Lines

    async def _hear(self, lines: AsyncIterator[bytes | None]) -> None:
        async for line in lines:
            if line is None:
                self._send(refused(None, INVALID_REQUEST, _TOO_LONG))
                continue
            if not line.strip():
                continue
            try:
                message = parsed(line)
            except MalformedLineError as error:
                self._send(refused(error.id, error.code, error.message))
                continue
            if isinstance(message, Response):
                self._answer_came(message)
            elif isinstance(message, Request):
                await self._do(message)
                if self._leaving:
                    return
            else:
                # Nothing that an interface says without asking has a meaning yet.
                self._passed_over(message)

    def _passed_over(self, message: Notification) -> None:
        logger.debug("the interface says %s, which means nothing here", message.method)

    async def _do(self, request: Request) -> None:
        """Do what a request asks for, or have it done on the side, and answer it."""
        method = self._methods.get(request.method)
        if method is None:
            refusal = f"There is no method {request.method}."
            self._send(refused(request.id, METHOD_NOT_FOUND, refusal))
            return
        shape, begin = method
        if not self._greeted and request.method not in ("initialize", "shutdown"):
            self._send(refused(request.id, NOT_INITIALIZED, _NOT_GREETED))
            return
        if request.method.startswith("workflow/"):
            self._told_workflows = True
        try:
            params = shape.model_validate(dict(request.params))
        except ValidationError as error:
            wrong = f"The params of {request.method} are not right: {_what_is_wrong(error)}."
            self._send(refused(request.id, INVALID_PARAMS, wrong))
            return
        try:
            # What a request looks at, it looks at now. What takes long comes after.
            work = begin(params, request.id)
        except RpcError as error:
            self._send(refused(request.id, error.code, error.message))
            return
        if request.method.startswith("workflow/") or request.method in (
            "session/command",
            "session/revokeGrants",
            "session/rewindPreview",
            "session/list",
            "session/skills",
        ):
            doing = asyncio.ensure_future(self._answer(request, work))
            self._working.add(doing)
            doing.add_done_callback(self._working.discard)
        else:
            await self._answer(request, work)

    async def _answer(self, request: Request, work: Work) -> None:
        """Do the rest of what a request asks for, and answer it."""
        try:
            result = await work
        except RpcError as error:
            self._send(refused(request.id, error.code, error.message))
        except RunError as error:
            self._send(refused(request.id, _RUN_CODES[error.code], str(error)))
        except (ScriptInvalid, EditsInvalid) as error:
            self._send(refused(request.id, INVALID_PARAMS, str(error)))
        except asyncio.CancelledError:
            # Broken off, because the program leaves. Every request is answered all the same.
            self._send(refused(request.id, LEAVING, _LEAVING))
            raise
        except Exception as error:
            logger.error("the request %s failed", request.method, exc_info=error)
            self._send(refused(request.id, INTERNAL_ERROR, _INSIDE))
        else:
            if result is not None:
                self._send(answered(request.id, result))

    def _answer_came(self, answer: Response) -> None:
        """Hand an answer of the interface to the question that waits for it."""
        waiting = None if answer.id is None else self._questions.get(answer.id)
        if waiting is None or waiting.done():
            # The question was withdrawn, or there never was one.
            logger.debug("an answer to %r came, and nothing waits for it", answer.id)
            return
        waiting.set_result(answer)

    # The requests

    async def _initialize(self, params: _Initialize, id: Id) -> str:
        if self._greeted:
            raise RpcError(NOT_INITIALIZED, _GREETED)
        self._greeted = True
        notices = self._ctx.get(wires.NOTICES)
        if notices is not None:
            asyncio.get_running_loop().call_soon(notices.start, self._send)
        client = params.client
        who = f"{client.name} {client.version}".strip() or "an interface that gives no name"
        logger.info(
            "the interface is %s. It speaks version %d of the protocol", who, params.protocol
        )
        registry = self._commands.registry
        commands = [
            {
                "name": name,
                "summary": (
                    "Restore files only: /rewind N files, /rewind back to undo."
                    if name == "rewind"
                    else registry[name].summary
                ),
            }
            for name in sorted(registry)
        ]
        return text(
            {
                "protocol": min(PROTOCOL, params.protocol),
                "server": {"name": "clavilux", "version": clavilux.__version__},
                "cwd": str(self._config.cwd),
                "commands": commands,
                **({"features": ["workflows"]} if self._ctx.get(WORKFLOWS) is not None else {}),
            }
        )

    async def _list(self, params: _Listing, id: Id) -> str:
        """List the stored conversations of the workspace: the pinned first, then the last used.

        An archived one is listed only where all are asked for.
        """
        cwd = self._config.cwd
        stored = await asyncio.to_thread(self._sessions.stored, cwd)
        marks = await asyncio.to_thread(self._sessions.marks, cwd)
        listed = [
            {
                "id": one.id,
                "modified_ms": one.modified_ms,
                "first_input": one.first_input,
                **self._marked(marks.get(one.id, Mark())),
            }
            for one in stored
            if params.all or not marks.get(one.id, Mark()).archived
        ]
        listed.sort(key=lambda row: not row["pinned"])
        return text({"sessions": listed})

    @staticmethod
    def _marked(mark: Mark) -> dict[str, object]:
        return {"title": mark.title, "pinned": mark.pinned, "archived": mark.archived}

    async def _rename(self, params: _Rename, id: Id) -> str:
        """Give a stored session a title, or take its title away with nothing in it."""
        try:
            title = titled(params.title)
        except ValueError as error:
            raise _unusable(error) from None
        return await self._mark(params, lambda mark: mark.model_copy(update={"title": title}))

    async def _pin(self, params: _Pin, id: Id) -> str:
        pinned = params.pinned
        return await self._mark(params, lambda mark: mark.model_copy(update={"pinned": pinned}))

    async def _archive(self, params: _Archive, id: Id) -> str:
        archived = params.archived
        return await self._mark(params, lambda mark: mark.model_copy(update={"archived": archived}))

    async def _mark(self, params: _Stored, change: Callable[[Mark], Mark]) -> str:
        """Change what is said of a stored session, and answer with what is said of it now."""
        named = params.session_id
        try:
            mark = await asyncio.to_thread(self._sessions.mark, self._config.cwd, named, change)
        except ValueError as error:
            raise _unusable(error) from None
        except UnreadableSessionError:
            raise RpcError(INVALID_PARAMS, f"There is no stored session {named}.") from None
        except (SessionError, OSError) as error:
            raise RpcError(INTERNAL_ERROR, f"Cannot save session details: {error}") from None
        return text({"session_id": named, **self._marked(mark)})

    async def _delete(self, params: _Stored, id: Id) -> str:
        """Take a stored session off the disk, with the sessions of its subagents.

        A session that is open in a conversation is not taken: the one of the conversation, one
        whose agent is kept for its workflows or is being ended, or one that another process has
        open.
        """
        named = params.session_id
        live = self._agent is not None and self._agent.id == named
        runner = self._ctx.get(RUNNER)
        if runner is not None and runner.owns(named):
            raise RpcError(SESSION_BUSY, "Stop the scheduled task before deleting this session.")
        if named in self._kept:
            raise RpcError(SESSION_BUSY, "Wait for the workflow to finish or stop it first.")
        if live or named in self._ending.values():
            raise RpcError(SESSION_BUSY, "The session is open in a conversation.")
        try:
            gone = await asyncio.to_thread(self._sessions.delete, self._config.cwd, named)
        except ValueError as error:
            raise _unusable(error) from None
        except UnreadableSessionError:
            raise RpcError(INVALID_PARAMS, f"There is no stored session {named}.") from None
        except SessionLockedError:
            raise RpcError(SESSION_BUSY, "The session is open in another window.") from None
        except (SessionError, OSError) as error:
            raise RpcError(INTERNAL_ERROR, f"Cannot delete session: {error}") from None
        forget = getattr(self._ctx.get(SPILL), "forget_session", None)
        if forget:
            for removed in gone:
                try:
                    await asyncio.to_thread(forget, self._config.cwd, removed)
                except (ValueError, OSError) as error:
                    self._send(
                        told(
                            "service.notice",
                            text(
                                {
                                    "message": (
                                        "Session deleted."
                                        f" Could not remove saved tool output: {error}"
                                    )
                                }
                            ),
                        )
                    )
        return text({"deleted": list(gone)})

    def _workflows(self) -> Workflows:
        """The service of the workflows, or the refusal of a program that has none."""
        workflows = self._ctx.get(WORKFLOWS)
        if workflows is None:
            raise RpcError(METHOD_NOT_FOUND, _NO_WORKFLOWS)
        return workflows

    async def _workflow_list(self, params: _Runs, id: Id) -> str:
        runs = await self._workflows().listed(
            self._config.cwd, superseded=params.all, archived=params.archived
        )
        return text({"runs": [run.to_json() for run in runs]})

    async def _workflow_archive(self, params: _WorkflowArchive, id: Id) -> str:
        await self._workflows().archive(self._config.cwd, params.run_id, params.archived)
        return text({"run_id": params.run_id, "archived": params.archived})

    async def _workflow_get(self, params: _Run, id: Id) -> str:
        run, agents, log, script, args = await self._workflows().detail(
            self._config.cwd, params.run_id
        )
        return text(
            {
                "run": run.to_json(),
                "agents": [row.to_json() for row in agents],
                "log": list(log),
                "script": script,
                "args": args,
                "result_preview": await self._workflows().result_preview(
                    self._config.cwd, params.run_id
                ),
            }
        )

    async def _workflow_watch(self, params: _Watch, id: Id) -> str:
        """Have the updates of these runs, and of no others, carry their agents."""
        self._workflows()
        self._watched_runs = set(params.run_ids)
        return "{}"

    async def _local_run(
        self, workflows: Workflows, run_id: str, elsewhere: RunErrorCode = "RUN_ELSEWHERE"
    ) -> Run:
        """Find a run of this workspace that this process runs, or say why there is none.

        A run that another process holds is refused with ``elsewhere``; one that has ended,
        with ``RUN_STATE``; one that is nowhere in this workspace, with ``NO_RUN``.
        """
        run = workflows.run(run_id)
        if run is not None:
            if not self._in_workspace(run.parent.cwd):
                raise RunError("NO_RUN", "There is no such workflow in this workspace.")
            return run
        summary, _, _, _, _ = await workflows.detail(self._config.cwd, run_id)
        if summary.status in LIVE:
            raise RunError(elsewhere, "Another window holds this workflow.")
        raise RunError("RUN_STATE", "This workflow has ended; resume it to do more work.")

    async def _workflow_stop(self, params: _Run, id: Id) -> str:
        """Stop a run, and answer once it is cleaned up: an interface may leave only then.

        A run that is stopping already, or has ended and is still telling of it, is waited for
        in the same way, so that an interface that stops every run before it leaves is not
        refused for one that came to its end meanwhile.
        """
        workflows = self._workflows()
        run = await self._local_run(workflows, params.run_id)
        if run.status in _STOPPABLE:
            workflows.stop(params.run_id)
        await workflows.wait_cleaned(params.run_id)
        return "{}"

    async def _workflow_pause(self, params: _Run, id: Id) -> str:
        workflows = self._workflows()
        await self._local_run(workflows, params.run_id)
        workflows.pause(params.run_id)
        return "{}"

    async def _workflow_continue(self, params: _Continue, id: Id) -> str:
        workflows = self._workflows()
        await self._local_run(workflows, params.run_id)
        if params.acknowledge_unknown:
            await workflows.acknowledge_unknown(params.run_id)
        if params.fallback_tokens is None:
            workflows.proceed(params.run_id, params.caps)
        else:
            workflows.proceed(params.run_id, params.caps, fallback_tokens=params.fallback_tokens)
        return "{}"

    def _workflow_resume(self, params: _Resume, id: Id) -> Work:
        """Make a new run of an ended one, as the person asked for in the interface.

        This is the one place that says the user asked for it: a run that the user stopped
        is resumed only so. The run goes on in the conversation that is open when the request
        comes, which has to be the run's own; with none open, nothing is begun.
        """
        workflows = self._workflows()
        parent = self._agent
        if parent is None:
            raise RpcError(RUN_STATE, "Open the workflow's original conversation before resuming.")

        async def resume() -> str:
            run = await workflows.resume(
                self._config.cwd,
                params.run_id,
                parent=parent,
                edits=tuple(Edit(edit.old, edit.new) for edit in params.edits),
                user_requested=True,
                reuse_all=params.reuse == "all",
            )
            return text({"run_id": run.id})

        return resume()

    async def _workflow_skip(self, params: _Skip, id: Id) -> str:
        workflows = self._workflows()
        # A skip is refused with no run or the wrong state, as the protocol documents.
        await self._local_run(workflows, params.run_id, elsewhere="RUN_STATE")
        workflows.skip(params.run_id, params.key)
        return "{}"

    async def _workflow_steer(self, params: _Steer, id: Id) -> str:
        """Give a running agent of a run that this process holds words from the person."""
        workflows = self._workflows()
        await self._local_run(workflows, params.run_id)
        workflows.steer(params.run_id, params.key, params.text)
        return "{}"

    async def _workflow_reprompt(self, params: _Reprompt, id: Id) -> str:
        """Give a queued call of a run that this process holds another prompt."""
        workflows = self._workflows()
        await self._local_run(workflows, params.run_id)
        workflows.reprompt(params.run_id, params.key, params.prompt)
        return "{}"

    async def _workflow_agent_events(self, params: _AgentEvents, id: Id) -> str:
        """Give a page of the events of one agent of a run, as session/events gives them."""
        events = await self._workflows().agent_events(self._config.cwd, params.run_id, params.key)
        return self._page(events, params.start, params.limit)

    async def _workflow_save(self, params: _Save, id: Id) -> str:
        """Save the script of a run as a workflow, as the person asked for in the interface."""
        workflows = self._workflows()
        try:
            path = await workflows.save(
                self._config.cwd,
                params.run_id,
                params.name,
                home=params.home,
                replace=params.replace,
            )
        except SaveRefused as error:
            raise RpcError(INVALID_PARAMS, str(error)) from None
        return text({"path": str(path)})

    async def _workflow_saved(self, params: _Nothing, id: Id) -> str:
        """List the saved workflows, those passed over for one of the same name marked."""
        found = await self._workflows().saved.found(self._config.cwd)
        listed = [one.to_json() for one in found.workflows.values()]
        listed += [one.to_json(shadowed=True) for one in found.shadowed]
        invalid = [{"file": str(one.file), "reason": one.reason} for one in found.invalid]
        return text({"workflows": listed, **({"invalid": invalid} if invalid else {})})

    def _is_stored(self, session_id: str | None) -> bool:
        """Tell whether an id names a session that is stored.

        Raises:
            ValueError: The id cannot name a session.
        """
        if session_id is None or self._sessions.root is None:
            return False
        return (self._sessions.directory(self._config.cwd, session_id) / SESSION_FILE).exists()

    async def _open(self, params: _Open, id: Id) -> None:
        """Open a session, and have the conversation go on with its agent.

        The session is opened before the one that is open is ended, so the
        conversation stays where it is if the other one cannot be opened.
        Only a session that is open at this moment has to be ended first to
        be opened again.

        The answer goes out before anything is told of the new session.

        A session whose agent was kept for its workflows is taken up by that agent: a session
        is held by one agent at a time.
        """
        named = params.session_id
        runner = self._ctx.get(RUNNER)
        if named and runner is not None and runner.owns(named):
            raise RpcError(NOT_IDLE, "Stop this scheduled task before opening its session.")
        if holding := [ending for ending, held in self._ending.items() if held == named]:
            # An agent that is still ending may hold the session that is asked for. One that
            # was put away to make room for one that is kept may hold it too. Those that hold
            # other sessions are not waited for: opening this one has nothing to do with them.
            await asyncio.wait(holding)
        left = self._agent
        again: Agent | None = None
        if left is not None and named == left.id:
            self._let_go()
            if self._to_keep(left):
                # It is taken up again as it is, and keeps no other one from being kept.
                again = left
            else:
                await self._put_away(left)
            left = None
        try:
            resumed = self._is_stored(named)
            kept = again or self._take_back(named)
            agent = kept or await open_agent(
                self._ctx,
                self._agents,
                self._sessions,
                self._spec(),
                named,
                self._config.explicit_permission,
            )
        except ValueError as error:
            raise RpcError(INVALID_PARAMS, f"{error}.") from None
        except (SessionError, AgentError) as error:
            raise RpcError(CANNOT_OPEN, f"The session cannot be opened: {error}.") from None
        self._let_go()
        self._adopt(agent)
        if kept is not None:
            # It may have stopped for good while it was kept, and nobody was told of that.
            self._watching = asyncio.ensure_future(self._rest(agent))
        # A model or a level that was named while the agent was made holds for it too.
        self._hand_down(agent)
        if self._config.explicit_permission is None:
            self._grant_again(agent)
        opened = {
            "session_id": agent.id,
            "resumed": resumed,
            "created_at": agent.session.created_at,
            "events": len(agent.session.events),
        }
        # Nothing was let in between the agent and this: every event from here on is told.
        self._send(answered(id, text(opened)))
        self._look()
        # Whether the agent that was left is kept is settled here, not on the side: one that it
        # pushes out is ending from here on, and a request to open its session waits for that.
        if left is not None and not self._keep(left):
            self._end_later(left)

    async def _put_away(self, agent: Agent) -> None:
        """End an agent, and note it if its session could not be written to its end.

        Nobody is told of that at the time: the conversation has left the
        agent, or the program is leaving. It is told by the log, and by the
        exit code of the program. What is told is what went wrong first: for one
        that was to be kept, and whose turn could not be told to stop, that order.
        """
        failure = await _ended(agent, self._unstopped.pop(agent, None))
        if failure is not None:
            logger.error("the agent of the session %s stopped for good: %s", agent.id, failure)
            self._lost = True

    def _live_runs(self, agent: Agent) -> tuple[str, ...]:
        """The runs of this process that the agent's session began, until their notices are given.

        A run that has ended is among them until it has told its conversation: that is what
        an agent is kept for.
        """
        workflows = self._ctx.get(WORKFLOWS)
        if workflows is None:
            return ()
        return tuple(run.id for run in workflows.live() if run.parent_session_id == agent.id)

    def _to_keep(self, agent: Agent) -> bool:
        """Tell whether an agent that the conversation leaves is kept for its workflows.

        It is, while a workflow that its session began is live and the program does not
        leave. Its turn is stopped then, as when an agent is put away. One whose turn cannot
        be told to stop is put away instead, and that is told as it always was: what failed
        the order is kept for :meth:`_put_away`, which tells it and gives no second order.
        """
        if self._ended is not None or not self._live_runs(agent):
            return False
        try:
            turn = TURN.of(agent.session)
            if turn.in_turn:
                agent.cancel("user")
        except Exception as error:
            self._unstopped[agent] = error
            return False
        return True

    def _keep(self, agent: Agent) -> bool:
        """Keep an agent that the conversation leaves while a workflow of its session runs.

        It stays open, and nothing of it is told: a workflow that ends tells it at once, and
        a notice that opens a turn has it go on with its work. A workflow that the user or
        the program stopped tells it without a turn, and one that delivers in the foreground
        tells it nothing more. It is put away once its workflows have ended and it is at
        rest. Of more than _KEPT agents the oldest is put away at once: its workflows go on,
        and tell their conversation when it is taken up again, as they do for one that is put
        away.

        Returns:
            Whether it is kept (see :meth:`_to_keep`).
        """
        if not self._to_keep(agent):
            return False
        if len(self._kept) >= _KEPT:
            self._end_later(self._stop_keeping(next(iter(self._kept))))
        self._kept[agent.id] = (agent, asyncio.ensure_future(self._until_done(agent)))
        return True

    def _stop_keeping(self, agent_id: str) -> Agent:
        """Let go of a kept agent: nothing puts it away by itself any more."""
        agent, until_done = self._kept.pop(agent_id)
        until_done.cancel()
        return agent

    def _take_back(self, session_id: str | None) -> Agent | None:
        """Take up the agent that was kept for a session, if one was."""
        if session_id is None or session_id not in self._kept:
            return None
        return self._stop_keeping(session_id)

    async def _until_done(self, agent: Agent) -> None:
        """Wait until the workflows of a kept agent have ended and it is at rest, then put it away.

        A workflow that ends tells the agent before it leaves this process, so the turn that
        its notice opens has begun by then, and is waited for too, as is a workflow that the
        turn begins. Whoever takes the agent up, or puts it away, meanwhile stops this.
        """
        while True:
            runs = self._live_runs(agent)
            if runs:
                for run_id in runs:
                    # A run whose end went wrong has left all the same, and its log says what.
                    with contextlib.suppress(Exception):
                        await self._workflows().wait_cleaned(run_id)
            elif not agent.at_rest:
                # One that stops for good comes to rest too.
                with contextlib.suppress(Exception):
                    await agent.when_idle()
            else:
                break
        del self._kept[agent.id]
        self._end_later(agent)

    def _end_later(self, agent: Agent) -> None:
        """Put an agent away on the side. Its session, if it is opened meanwhile, waits for it."""
        ending = asyncio.ensure_future(self._put_away(agent))
        self._ending[ending] = agent.id
        ending.add_done_callback(lambda done: self._ending.pop(done, None))

    def _grant_again(self, agent: Agent) -> None:
        """Give a session that is opened the longer yeses that it was given in this run.

        Such a yes is kept with the session that is open. To the person it is
        a yes for a task, and looking at another task in between takes
        nothing back.
        """
        granting = self._ctx.get(PERMISSIONS)
        if granting is None:
            return
        for tool, target in self._granted.get(agent.session.id, ()):
            try:
                granting.grant(agent.session, tool, target)
            except ValueError as error:
                logger.warning("a longer yes could not be given again: %s", error)

    async def _events(self, params: _Events, id: Id) -> str:
        return self._page(self._open_agent().session.events, params.start, params.limit)

    @staticmethod
    def _page(events: Sequence[SessionEvent[EventData]], start: int, limit: int) -> str:
        """Give events from ``start`` on, at most ``limit`` and about PAGE_BYTES of them."""
        page: list[str] = []
        size = 0
        position = start
        most = min(limit, PAGE_EVENTS)
        while position < len(events) and len(page) < most:
            line = encode_event(events[position], preview=True)
            if page and size + len(line) > PAGE_BYTES:
                break
            page.append(line)
            size += len(line)
            position += 1
        following = position if position < len(events) else None
        return f'{{"events":[{",".join(page)}],"next":{text(following)}}}'

    async def _skills(self, params: _Nothing, id: Id) -> str:
        """List the skills that there are for the session that is open.

        They are looked for anew, as they are at the beginning of every turn, so a
        skill that was written a moment ago is among them. A program without skills
        has none to list.
        """
        agent = self._open_agent()
        skills = self._ctx.get(SKILLS)
        if skills is None:
            return text({"skills": []})
        found = await skills.found(agent.session, self._config.cwd)
        listed = [
            {
                "name": named,
                "description": one_line(skill.description),
                "user_invocable": skill.user_invocable,
                "model_invocable": skill.model_invocable,
            }
            for named, skill in found.skills.items()
        ]
        return text({"skills": listed})

    async def _prompt(self, params: _Said, id: Id) -> str:
        agent, said = self._working_agent(), self._words(params)
        self._give(agent, agent.followup, said)
        return "{}"

    async def _steer(self, params: _Steered, id: Id) -> str:
        """Give the agent words for its next step. With ``now``, the step that runs is cut short."""
        agent, said = self._working_agent(), self._words(params)
        self._give(agent, functools.partial(agent.steer, now=params.now), said)
        return "{}"

    def _give(self, agent: Agent, give: Callable[[str], None], said: str) -> None:
        """Give an agent what was said, or keep it back until its command is over.

        While a command is carried out the agent is spoken for, from the
        moment the command was taken until it has come to its end, whatever
        it does in between. A command has not begun its work when the next
        line is read, and it may have the agent work more than once. A turn
        that began meanwhile would come before the command, or between two
        parts of it. So what is said meanwhile is kept back here, in the
        order in which it came.
        """
        if self._commanding is agent:
            self._held.append((give, said))
        else:
            give(said)
        self._look()

    def _release(self) -> None:
        """Give the agent what was kept back for it, now that its command is over.

        What is kept back is always for the agent of the conversation: it is
        dropped when the conversation leaves an agent.
        """
        try:
            # The program may be leaving, and then the agent takes nothing more.
            if self._ended is None:
                # Each is still kept back while it is given: whoever looks at where the
                # agent stands in that moment is not to find it at rest with nothing to do.
                for give, said in self._held:
                    give(said)
        finally:
            self._held = []
        self._look()

    async def _unqueue(self, params: _Queued, id: Id) -> str:
        """Take back what the person said and what waits still, and answer with its words."""
        session, item = self._queued(params)
        take_back(session, (params.seq, params.index))
        self._look()
        return text({"text": _words_of(item)})

    async def _requeue(self, params: _Requeued, id: Id) -> str:
        """Give what the person said and what waits still other words, in the same place.

        The answer holds the words that it had before.
        """
        said = self._words(params)
        session, item = self._queued(params)
        reword(session, (params.seq, params.index), said)
        return text({"text": _words_of(item)})

    def _queued(self, params: _Queued) -> tuple[Session, InboxItem]:
        """Find what was named in the inbox of the open session, if it waits and the person said it.

        Nothing reads the inbox between this and the change that follows it: both are done
        before anything else is.
        """
        session = self._open_agent().session
        found = waiting(session, (params.seq, params.index))
        if found is None:
            raise RpcError(NOT_QUEUED, "That does not wait: it was taken, or taken back.")
        item = found[2]
        if item.source not in _YOURS:
            raise RpcError(INVALID_PARAMS, "Only what the person said is taken back or reworded.")
        return session, item

    async def _cancel(self, params: _Nothing, id: Id) -> str:
        agent = self._open_agent()
        # What waits is dropped: here, and by the agent what it holds itself.
        self._held.clear()
        rested = agent.at_rest
        agent.cancel("user")
        if rested and self._commanding is agent and self._carrying is not None:
            # There was nothing of the agent to stop. A command that has not begun its
            # work does not begin it, and one that does none of the agent is broken off.
            self._carrying.cancel()
        return "{}"

    async def _revoke_grants(self, params: _Stored, id: Id) -> str:
        agent = self._working_agent()
        if agent.id != params.session_id:
            raise RpcError(NO_SESSION, "The conversation changed. Open it again.")
        permissions = self._ctx.get(PERMISSIONS)
        if permissions is not None:
            permissions.revoke_grants(agent.session)
        self._look()
        return "null"

    def _concurrent_sessions(self, agent: Agent) -> list[str]:
        other = {
            task.id
            for task in self._agents.live.values()
            if task.id != agent.id and not task.at_rest and task.spec.cwd == agent.spec.cwd
        }
        workflows = self._ctx.get(WORKFLOWS)
        if workflows:
            other.update(
                run.parent_session_id
                for run in workflows.live()
                if run.parent.cwd == agent.spec.cwd and run.parent_session_id != agent.id
            )
        return sorted(other)

    async def _rewind_preview(self, params: _RewindPreview, id: Id) -> str:
        agent = self._working_agent()
        if agent.id != params.session_id:
            raise RpcError(NO_SESSION, "The conversation changed. Open it again.")
        if not agent.at_rest or self._commanding is agent:
            raise RpcError(NOT_IDLE, "Wait for this turn to finish before restoring files.")
        if self._live_runs(agent) or self._concurrent_sessions(agent):
            raise RpcError(NOT_IDLE, "Wait until other work in this folder has finished.")
        service = self._ctx.get(CHECKPOINTS)
        kept = checkpoints_of(agent.session)
        if params.turn == "back":
            target = next((c for c in reversed(kept) if c.before_going_back), None)
        else:
            target = next(
                (c for c in kept if c.turn == params.turn and not c.before_going_back), None
            )
        if service is None or target is None:
            raise RpcError(INVALID_PARAMS, "No checkpoint is available for this turn.")
        try:
            files = await service.preview(agent.session, agent.spec.cwd, target.commit)
        except CheckpointError as error:
            raise RpcError(INVALID_PARAMS, str(error)) from error
        return text({"files": files})

    def _command(self, params: _Line, id: Id) -> Work:
        """Take a command that is to be carried out, and return the carrying out of it."""
        agent = self._working_agent()
        line = params.line.strip()
        if not is_command(line):
            raise RpcError(INVALID_PARAMS, "A command begins with a slash.")
        if not agent.at_rest or self._commanding is agent:
            raise RpcError(
                NOT_IDLE,
                "Command not queued. Enter it again when the agent is idle. "
                "session/cancel stops the agent.",
            )
        # From this moment the agent is spoken for, whatever comes in next. The command is
        # a task of its own, so that it can be broken off before it has taken a step.
        self._commanding = agent
        self._carrying = command = asyncio.ensure_future(self._commands.run(agent, line))
        return self._carried_out(line, command)

    async def _carried_out(self, line: str, command: "asyncio.Future[str]") -> str:
        """Wait for a command, and give the agent what was kept back until it was over."""
        try:
            said = await command
        except asyncio.CancelledError:
            # Broken off from here, before it could say so itself: it was told to stop
            # before the agent had begun with it, or the program leaves.
            said = f"The command {line.partition(' ')[0].lower()} was stopped."
        finally:
            # A command of a session that was left may end while the session that is open
            # has one of its own carried out. That one is not this one's to end.
            mine = self._carrying is command
            if mine:
                self._commanding = None
                self._carrying = None
        if mine:
            self._release()
        if isinstance(said, CommandReply):
            return text({"text": str(said), "result": said.result})
        return text({"text": said})

    async def _shutdown(self, params: _Nothing, id: Id) -> str:
        self._leaving = True
        await self._end()
        return "{}"

    # The agent of the conversation

    def _spec(self) -> AgentSpec:
        config = self._config
        return AgentSpec(cwd=config.cwd, model=self._call(), system_prompt=config.system_prompt)

    def _open_agent(self) -> Agent:
        if self._agent is None:
            raise RpcError(NO_SESSION, _NO_SESSION)
        return self._agent

    def _working_agent(self) -> Agent:
        agent = self._open_agent()
        if self._stopped is not None:
            raise RpcError(STOPPED, f"The agent has stopped: {self._stopped}.")
        return agent

    def _words(self, params: _Said | _Requeued) -> str:
        said = params.text.strip()
        if not said:
            raise RpcError(INVALID_PARAMS, "There is nothing in the text to give to the agent.")
        return said

    def _let_go(self) -> None:
        """Have the conversation be with no agent: what the one before says is told no more."""
        self._agent = None
        self._stopped = None
        self._said = None
        self._held = []
        if self._watching is not None:
            self._watching.cancel()
            self._watching = None

    def _adopt(self, agent: Agent) -> None:
        """Make an agent the one of the conversation, and listen to what happens to it.

        The service of the workflows is told each time: a kept agent that is taken up again
        is given what it is owed, if anything.
        """
        self._agent = agent
        self._listen(agent)
        workflows = self._ctx.get(WORKFLOWS)
        if workflows is not None:
            workflows.adopted(agent)

    def _listen(self, agent: Agent) -> None:
        """Listen to what happens to an agent, once for as long as it lives.

        An agent that was kept and is taken up again is still listened to, so what happens
        to it from then on is told once.
        """
        if agent in self._listened:
            return
        self._listened.add(agent)

        # What is heard in the scope of an agent is what happens there, and what happens
        # outside every scope as well. Only what is this agent's own is told, and only for
        # as long as the conversation is with it: an agent that is being ended still writes.
        def event(committed: Committed) -> None:
            if agent is self._agent and committed.session is agent.session:
                self._event(committed)

        def chunk(frame: StreamFrame) -> None:
            if agent is self._agent and frame.agent is agent:
                self._chunk(frame)

        agent.ctx.on(SESSION_EVENT, event)
        agent.ctx.on(STREAM, chunk)
        agent.ctx.on(APPROVAL_ASK, self._asker(agent))

    def _event(self, committed: Committed) -> None:
        event = encode_event(committed.event, preview=True)
        session = text(committed.session.id)
        self._send(told("session.event", f'{{"session_id":{session},"event":{event}}}'))
        self._look()

    def _chunk(self, frame: StreamFrame) -> None:
        chunk = text(frame.chunk.model_dump(mode="json"))
        where = f'"session_id":{text(frame.agent.id)},"turn":{frame.turn},"step":{frame.step}'
        self._send(told("session.stream", f'{{{where},"chunk":{chunk}}}'))

    async def how_to_work(self, agent: Agent) -> str | None:
        """Tell the agent of the conversation how to work at the level of effort, and no other.

        A subagent, or an agent that the conversation has left, is told nothing.
        Where the workflows are switched on, ultra is ultracode, which they tell of
        themselves; switched off, ultra is the team.
        """
        if agent is not self._agent:
            return None
        level = self._chosen_effort()
        workflows = self._ctx.get(WORKFLOWS)
        if level == "ultra" and workflows is not None and workflows.config.enabled:
            level = "default"
        return told_at(level, agent.session)

    def effort_for(self, agent: Agent) -> Effort | None:
        """Expose the standing choice only for the conversation this frontend holds."""
        return self._chosen_effort() if agent is self._agent else None

    # Where the agent stands

    def _look(self) -> None:
        """Say where the agent stands, if that is something else than was said last."""
        agent = self._agent
        if agent is None:
            return
        if not agent.at_rest and self._watching is None:
            self._watching = asyncio.ensure_future(self._rest(agent))
        said = self._status(agent)
        if said != self._said:
            self._said = said
            self._send(told("session.status", said))

    async def _rest(self, agent: Agent) -> None:
        """Wait until the agent is at rest, and notice if it has stopped for good."""
        try:
            await agent.when_idle()
        except asyncio.CancelledError:
            raise
        except Exception as error:
            self._stopped = str(error) or type(error).__name__
        # Whoever looks next finds nobody waiting, and has somebody wait if the agent is
        # at work again by then.
        self._watching = None
        self._look()

    def _status(self, agent: Agent) -> str:
        session = agent.session
        if self._stopped is not None:
            status, detail = "stopped", self._stopped
        elif agent.at_rest and not self._held:
            status, detail = "idle", None
        else:
            # At work, or about to be: what was kept back for it begins a turn.
            status, detail = "running", None
        sandbox = self._ctx.get(SANDBOX)
        approval = self._ctx.get(APPROVAL)
        permissions = self._ctx.get(PERMISSIONS)
        # Before the first turn the log names neither. The permissions know what it will name.
        mode, policy = (None, None) if permissions is None else permissions.in_force(session)
        held = None
        if sandbox is not None:
            held = {
                "mode": mode or sandbox.mode(session),
                "strength": sandbox.strength(session),
            }
        model = self._model
        return text(
            {
                "session_id": agent.id,
                "status": status,
                "detail": detail,
                "model": {
                    "provider": model.provider,
                    "model": model.model,
                    "context_window": model.context_window,
                    "effort": self._chosen_effort(),
                    "efforts": list(self._levels()),
                },
                "sandbox": held,
                "grants": [
                    {"tool": tool, "target": target}
                    for tool, target in (permissions.granted(session) if permissions else ())
                ],
                "concurrent_sessions": self._concurrent_sessions(agent),
                "approval": None if approval is None else policy or approval.policy(session),
                "spent": self._spent(session),
                "unpriced": self._unpriced(session),
                "plan": planning(session),
            }
        )

    def _spent(self, session: Session) -> dict[str, float] | None:
        """Say what the requests of a session have cost, in each currency, if that is known."""
        spending = self._ctx.get(SPENDING)
        if spending is None:
            return None
        return {
            currency: round(amount, 6) for currency, amount in spending.of(session).money.items()
        }

    def _unpriced(self, session: Session) -> list[str] | None:
        """Name the models that have no known price, as ``provider/model``, if prices are known.

        Those are the models of the requests of a session that cost nothing that is known, and
        the model in use, if it has none: so a session whose requests are not priced is said to
        be so before it makes one.
        """
        spending = self._ctx.get(SPENDING)
        if spending is None:
            return None
        named = list(spending.of(session).unpriced)
        model = self._model
        in_use = f"{model.provider}/{model.model}"
        if spending.prices.of(model.provider, model.model) is None and in_use not in named:
            named.append(in_use)
        return named

    async def _schedule_run(self, params: _Task, id: Id) -> str:
        """Run a task that runs at set times once now, as the person asked for in the interface.

        The answer comes once the run has begun, and names its session: none where it could not
        begin. How it ends is told by schedule.done, as for a run at its time.
        """
        runner = self._ctx.get(RUNNER)
        if runner is None:
            raise RpcError(METHOD_NOT_FOUND, _NO_SCHEDULES)
        try:
            session_id = await runner.run_now(params.id)
        except LookupError:
            raise RpcError(INVALID_PARAMS, f"There is no task {params.id}.") from None
        except TaskRunningError:
            raise RpcError(NOT_IDLE, "The task is running already.") from None
        except SchedulesError as error:
            raise RpcError(INTERNAL_ERROR, f"The tasks cannot be read: {error}.") from None
        return text({"session_id": session_id})

    async def _schedule_stop(self, params: _Task, id: Id) -> str:
        runner = self._ctx.get(RUNNER)
        if runner is None:
            raise RpcError(METHOD_NOT_FOUND, _NO_SCHEDULES)
        if not await runner.stop_one(params.id):
            raise RpcError(INVALID_PARAMS, "The scheduled task is not running.")
        return "null"

    def _video_progress(self, event: RenderProgress) -> None:
        item = event.progress
        self._send(
            told(
                "video.progress",
                text(
                    {
                        "call_id": event.call_id,
                        "project": str(event.project),
                        "job": item.job,
                        "state": item.state,
                        "frame": item.frame,
                        "frames": item.frames,
                        "stage": item.stage,
                    }
                ),
            )
        )

    def _schedule_started(self, started: Started) -> None:
        data = {"id": started.id, "name": started.name, "session_id": started.session_id}
        self._send(told("schedule.started", text(data)))
        self._look()

    def _scheduled(self, done: Done) -> None:
        """Tell the interface that a task that runs at set times has run."""
        self._look()
        self._send(
            told(
                "schedule.done",
                text(
                    {
                        "id": done.id,
                        "name": done.name,
                        "session_id": done.session_id,
                        "end": done.end,
                    }
                ),
            )
        )

    # Questions

    def _in_workspace(self, cwd: Path) -> bool:
        """Tell whether a directory is the one this program works in."""
        return cwd.resolve() == self._config.cwd.resolve()

    def _tells_of(self, run_id: str) -> bool:
        """Tell whether the interface is to hear of a run: one of this workspace, run here.

        An interface hears of runs once it has asked about workflows. One that never does
        hears exactly what it heard before there were any.
        """
        if not self._told_workflows:
            return False
        workflows = self._ctx.get(WORKFLOWS)
        run = None if workflows is None else workflows.run(run_id)
        return run is not None and self._in_workspace(run.parent.cwd)

    def _workflow_update(self, update: RunUpdate) -> None:
        if not self._tells_of(update.summary.run_id):
            return
        payload: dict[str, object] = {"run": update.summary.to_json()}
        if update.summary.run_id in self._watched_runs:
            payload["agents"] = [row.to_json() for row in update.rows]
        self._send(told("workflow.update", text(payload)))

    def _workflow_done(self, ended: RunEnded) -> None:
        run = ended.summary
        if not self._tells_of(run.run_id):
            return
        self._send(
            told(
                "workflow.done",
                text(
                    {
                        "run_id": run.run_id,
                        "session_id": run.session_id,
                        "name": run.name,
                        "status": run.status,
                        "detail": run.detail,
                    }
                ),
            )
        )

    def _workflow_askable(self, place: RunPlace) -> bool | None:
        """Say that the questions of a run begun there are put to the interface, as _tells_of.

        An interface that never asked about workflows is put none of them.
        """
        return True if self._told_workflows and self._in_workspace(place.cwd) else None

    async def _workflow_ask(self, asked_run: RunQuestion) -> RunAnswer | None:
        """Put the question of an agent of a run to the interface, whatever task is open.

        Only a plain yes lets the call go ahead, as with every question. A yes for the rest
        of the run is taken only where the run can be given one.
        """
        if not self._tells_of(asked_run.run_id):
            return None
        request = asked_run.request
        self._asked += 1
        question = self._asked
        waiting: asyncio.Future[Response] = asyncio.get_running_loop().create_future()
        self._questions[question] = waiting
        # The run itself asks with no key (a merge into the parent checkout): no agent then.
        agent = (
            {"agent": {"key": asked_run.key, "label": asked_run.label, "phase": asked_run.phase}}
            if asked_run.key
            else {}
        )
        about = {
            "session_id": request.session.id,
            "call_id": request.call_id,
            "tool": request.tool,
            "summary": request.summary,
            "reason": request.reason,
            "risks": request.risks(),
            "target": request.target,
            **({"arguments": request.arguments} if request.arguments is not None else {}),
            "standing": None,
            "run_id": asked_run.run_id,
            "run_name": asked_run.run_name,
            "parent_session_id": asked_run.parent_session_id,
            **agent,
            "run_standing": asked_run.run_standing,
        }
        try:
            self._send(asked(question, "approval/ask", text(about)))
            answer = await waiting
        except asyncio.CancelledError:
            self._send(told("approval.withdrawn", text({"request_id": question})))
            raise
        finally:
            del self._questions[question]
        given = None if answer.failed else answer.result
        said = cast("dict[str, object]", given) if isinstance(given, dict) else {}
        if said.get("outcome") != "allowed-once":
            return "rejected"
        if said.get("remember") == "run" and asked_run.run_standing is not None:
            return "allowed-for-run"
        return "allowed-once"

    def _asker(self, agent: Agent) -> Callable[[ApprovalRequest], Awaitable[Outcome | None]]:
        """Return what puts the questions of an agent to the interface."""

        async def ask(request: ApprovalRequest) -> Outcome | None:
            if agent is not self._agent or request.session is not agent.session:
                # The question is about another session, or the conversation is elsewhere
                # by now. Whoever is at the other end of the wire is not the one to ask.
                return None
            granting = self._ctx.get(PERMISSIONS)
            standing = None if granting is None else request.standing
            self._asked += 1
            question = self._asked
            waiting: asyncio.Future[Response] = asyncio.get_running_loop().create_future()
            self._questions[question] = waiting
            about = {
                "session_id": request.session.id,
                "call_id": request.call_id,
                "tool": request.tool,
                "summary": request.summary,
                "reason": request.reason,
                "risks": request.risks(),
                "target": request.target,
                **({"arguments": request.arguments} if request.arguments is not None else {}),
                "standing": standing,
            }
            self._send(asked(question, "approval/ask", text(about)))
            try:
                answer = await waiting
            except asyncio.CancelledError:
                # An interface that knows of workflows is told, so that it takes the question down.
                if self._told_workflows:
                    self._send(told("approval.withdrawn", text({"request_id": question})))
                raise
            finally:
                # Also when the question is withdrawn: what comes for it later means nothing.
                del self._questions[question]
            given = None if answer.failed else answer.result
            said = cast("dict[str, object]", given) if isinstance(given, dict) else {}
            if said.get("outcome") != "allowed-once":
                # Only a plain yes is a yes.
                return "rejected"
            if said.get("remember") is True and granting is not None and standing is not None:
                try:
                    granting.grant(request.session, request.tool, request.target)
                except ValueError as error:
                    logger.warning("the longer yes could not be written down: %s", error)
                else:
                    granted = self._granted.setdefault(request.session.id, [])
                    granted.append((request.tool, request.target))
            return "allowed-once"

        return ask

    # Leaving

    async def _end(self) -> bool:
        """End the agent and what is done on the side.

        Returns:
            Whether a session of this run could not be written to its end.
        """
        if self._ended is not None:
            return self._ended
        self._ended = False
        agent = self._agent
        if self._watching is not None:
            self._watching.cancel()
            self._watching = None
        workflows = self._ctx.get(WORKFLOWS)
        if workflows is not None:
            # The runs are stopped and cleaned up before the answer to shutdown goes out, for
            # the interface ends the process then. They tell their conversations while it is open.
            try:
                await workflows.close()
            except Exception:
                logger.exception("the workflows could not be closed cleanly")
        for kept in tuple(self._kept):
            # The agents that were kept for their workflows are put away with the one that is open.
            self._end_later(self._stop_keeping(kept))
        if agent is not None:
            await self._put_away(agent)
        if self._ending:
            await asyncio.wait(self._ending)
        # A command whose agent was ended says so and is answered. What is still at work
        # after that is broken off.
        if self._working:
            await asyncio.wait(self._working, timeout=_LAST_WORK_SECONDS)
        for doing in list(self._working):
            doing.cancel()
        if self._working:
            await asyncio.wait(self._working)
        self._ended = self._lost
        return self._ended
