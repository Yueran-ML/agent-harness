"""What every agent offers, and the service that creates agents."""

from abc import ABC, abstractmethod
from collections.abc import Awaitable, Callable
from dataclasses import dataclass
from pathlib import Path
from typing import Literal, TypeVar

from pydantic import Field, JsonValue

from columbina.agent.inbox import InboxItem, enqueue
from columbina.data import Data
from columbina.kernel import Context, Registry, ServiceKey
from columbina.llm.types import CallConfig, TextBlock, UserMessage
from columbina.session import Session, Sessions
from columbina.session.store import check_session_id, new_session_id
from columbina.text import whole

CancelCause = Literal["user", "parent", "hook", "budget", "disposed"]
"""Who cancelled what an agent was doing."""

ResultT = TypeVar("ResultT")


class AgentError(Exception):
    """An agent could not be created."""


class AgentBusyError(Exception):
    """An agent was asked for work between turns while it was not at rest, or after it ended."""


class AgentSpec(Data):
    """What an agent is created from.

    Attributes:
        cwd: The working directory of the agent.
        model: The model that the agent talks to, and how.
        system_prompt: The instructions that open the conversation.
        loop: The name of the loop that drives the agent.
        tools: The names of the tools that the agent may use, or ``None`` for
            every tool that there is. A tool that is not named is not there
            for the agent: its model is not told about it, and a call of it
            is answered like a call of a tool that does not exist.
        max_steps: How many steps a turn of the agent may take, or ``None``
            if the spec sets no limit. The loop does not count steps itself.
            Whatever keeps turns within a budget goes by this.
        tool_schemas: Parameters presented to this agent's model, by tool name.
        strangers: Whether people other than the user talk with the agent, as
            in a group chat. Such an agent is given nothing that the user
            keeps for their own work: their instruction file and their skills.
    """

    cwd: Path
    model: CallConfig
    system_prompt: str = ""
    loop: str = "default"
    tools: frozenset[str] | None = None
    tool_schemas: dict[str, dict[str, JsonValue]] | None = None
    max_steps: int | None = Field(default=None, ge=1)
    strangers: bool = False


class Agent(ABC):
    """A conversation that a model carries on, one turn at a time.

    An agent is given input in three ways. A task opens a turn of its own. A
    steer reaches a turn that is running at its next step, and opens a turn if
    none is running. Injected context only waits for other input. All of it
    goes into the session log first, so nothing is lost with the process.

    How turns are run is up to the loop that implements this class. Code that
    uses an agent depends on this interface only, which is what makes the loop
    replaceable.

    Attributes:
        ctx: The context of the scope of the agent. Disposing its fiber ends
            the agent.
        spec: What the agent was created from.
        session: The session log of the agent.
    """

    def __init__(self, ctx: Context, spec: AgentSpec, session: Session) -> None:
        self.ctx = ctx
        self.spec = spec
        self.session = session

    @property
    def id(self) -> str:
        """The id of the agent, which is the id of its session."""
        return self.session.id

    @property
    def cwd(self) -> Path:
        """The working directory of the agent."""
        return self.spec.cwd

    def followup(self, content: str | UserMessage, *, source: str = "user") -> None:
        """Give the agent a task. It opens a turn of its own, after the ones that wait."""
        enqueue(self.session, "next-turn", _item(content, source))
        self.wake()

    def steer(
        self, content: str | UserMessage, *, source: str = "steer", now: bool = False
    ) -> None:
        """Redirect the agent.

        A turn that is running reads this at its next step. If none is
        running, a turn opens.

        Args:
            content: What the agent is told.
            source: Who tells it.
            now: Whether the step that runs is cut short for it, with
                :meth:`cut_short`, so that the turn reads it at once.
        """
        enqueue(self.session, "next-step", _item(content, source))
        if now:
            self.cut_short()
        self.wake()

    def inject(self, content: str | UserMessage, *, source: str = "inject") -> None:
        """Attach context. It is read with the next input and does not start anything itself."""
        enqueue(self.session, "next-step", _item(content, source))

    async def close(self) -> None:
        """End the agent: stop what it is doing and close its session."""
        await self.ctx.fiber.dispose()

    @abstractmethod
    def wake(self) -> None:
        """Tell the agent that input may be waiting for it."""

    @abstractmethod
    def cancel(self, cause: CancelCause = "user", *, keep_inbox: bool = False) -> None:
        """Stop the turn that is running, if any. This only asks: wait with :meth:`when_idle`.

        Args:
            cause: Who is cancelling. It is recorded with the end of the turn.
            keep_inbox: Whether input that waits is kept. By default it is
                dropped, so that the agent comes to rest.
        """

    @abstractmethod
    def cut_short(self) -> None:
        """Cut the step that is running short, so that the turn reads at once what waits.

        A reply that is being written stops, and what had arrived of it is
        kept. Tool calls that only read are stopped. A call that changes
        something or runs a program is let finish first, so that nothing is
        left half done, and calls that have not begun are not carried out.
        The step then ends like any other: the turn goes on with what waits
        for its next step, and without anything it ends. Without a turn that
        runs, this does nothing.
        """

    @abstractmethod
    async def when_idle(self) -> None:
        """Wait until the agent is at rest: no turn is running and none is about to begin."""

    @property
    @abstractmethod
    def at_rest(self) -> bool:
        """Whether the agent is at rest at this moment, which is what :meth:`when_idle` waits for.

        Whoever shows what an agent is doing asks this, and does not have to
        work it out from what was sent to the agent and what came back. An
        agent that has stopped for good is at rest too: nothing runs and
        nothing will. That it has stopped is told by :meth:`when_idle` alone.
        """

    @abstractmethod
    def run_maintenance(self, job: Callable[[], Awaitable[ResultT]]) -> Awaitable[ResultT]:
        """Do a piece of work on the conversation between two turns.

        A turn reads and writes the conversation as it goes, so work that
        changes what the model sees has to wait for a moment of rest. The
        agent does the work itself, before any input that arrives meanwhile,
        and :meth:`cancel` stops it like a turn. Until it is over the agent
        is not at rest.

        The agent is asked where this is called, not where the result is
        waited for.

        Args:
            job: Does the work when it is called.

        Returns:
            What gives the result of the work when it is waited for, or
            raises what the work raised.

        Raises:
            AgentBusyError: The agent is not at rest, or it has ended.
        """


def _item(content: str | UserMessage, source: str) -> InboxItem:
    """Make of what somebody says an item for the inbox, in text that a log can hold."""
    said = (content,) if isinstance(content, str) else [block.text for block in content.content]
    # What is typed or pasted may hold half a character.
    blocks = tuple(TextBlock(text=whole(text)) for text in said)
    return InboxItem(message=UserMessage(content=blocks), source=source)


AgentFactory = Callable[[Context, AgentSpec, Session], Agent]
"""What a loop registers: it makes an agent in a scope, from a spec, on a session."""

ContextKind = Literal["replace", "append", "note"]
"""How the text of a source of context is kept in a conversation."""

CONTEXT_PREFIX = "context/"
"""What the source of a message begins with if a source of context gave it.

The name of the source follows. By this, such a message is told from what
the user said and from everything else in the role of the user.
"""


@dataclass(frozen=True, slots=True)
class ContextSource:
    """Something that has text for the model when a turn begins.

    The text is not what the user says, and it is not the instructions of
    whoever set the agent up: it is what the model should know about where it
    is and what has happened. The loop asks every source when a turn begins
    and writes what they give as messages before the input of the turn.

    A conversation that grows too long has its beginning replaced by a
    summary, and context that stood there is gone from what the model sees.
    So the loop asks again before it asks the model, whenever messages were
    replaced since it last did, and text that the model no longer sees is
    written again although it has not changed.

    Attributes:
        render: Returns the text for an agent, or ``None`` if there is none.
        order: Where the source stands among the others: lower numbers first.
        kind: How the text is kept. ``append`` and ``replace`` are for text
            that holds until it changes: it is written when it differs from
            what this source gave last, after the conversation so far. Text
            of ``replace`` says there that it takes the place of the last
            one, which stays where the model saw it: the beginning of a
            conversation is not written over. ``note`` is for word of something that
            happened: it is written every time the source gives it, and the
            source is asked only when a turn begins.
    """

    render: Callable[[Agent], Awaitable[str | None]]
    order: int = 0
    kind: ContextKind = "append"


class Agents:
    """The agent service: creates agents and knows the ones that are running.

    Attributes:
        loops: The loops that can drive an agent, by name.
        live: The agents that are running, by id.
        context: The sources of context for the model, by name.
    """

    __slots__ = ("_sessions", "context", "live", "loops")

    def __init__(self, sessions: Sessions) -> None:
        self.loops: Registry[AgentFactory] = Registry("agent loop")
        self.live: Registry[Agent] = Registry("agent")
        self.context: Registry[ContextSource] = Registry("source of context")
        self._sessions = sessions

    async def create(
        self,
        ctx: Context,
        spec: AgentSpec,
        *,
        session_id: str | None = None,
        parent: str | None = None,
        delegation_depth: int = 0,
    ) -> Agent:
        """Create an agent with a new session. It belongs to the fiber of ``ctx``.

        Args:
            ctx: The context of the owner of the agent.
            spec: What the agent is created from.
            session_id: The id of the session. One is made up by default.
            parent: The id of the session whose agent delegates to this one,
                if one does.
            delegation_depth: How deep the agent is delegated: 0 for one that
                a person talks to.

        Raises:
            AgentError: The loop that the spec names is not there, or an agent
                with the id is running.
            ValueError: The id cannot name a session.
        """
        factory = self._loop(spec)
        if session_id is None:
            session_id = new_session_id(self._sessions.clock())
        scope = self._scope(ctx, check_session_id(session_id))
        try:
            session = self._sessions.create(
                scope,
                spec.cwd,
                session_id=session_id,
                parent=parent,
                delegation_depth=delegation_depth,
            )
            return self._start(scope, factory, spec, session)
        except BaseException:
            await scope.fiber.dispose()
            raise

    async def resume(self, ctx: Context, spec: AgentSpec, session_id: str) -> Agent:
        """Create an agent that takes up a stored session. It belongs to the fiber of ``ctx``.

        Raises:
            AgentError: The loop that the spec names is not there, or an agent
                with the id is running.
            SessionError: The session cannot be resumed.
            ValueError: The id cannot name a session.
        """
        factory = self._loop(spec)
        scope = self._scope(ctx, check_session_id(session_id))
        try:
            session = self._sessions.resume(scope, spec.cwd, session_id)
            return self._start(scope, factory, spec, session)
        except BaseException:
            await scope.fiber.dispose()
            raise

    async def fork(
        self,
        ctx: Context,
        spec: AgentSpec,
        source: Session | str,
        *,
        upto: int | None = None,
        session_id: str | None = None,
    ) -> Agent:
        """Create an agent on a copy of another session. It belongs to the fiber of ``ctx``.

        The new session begins with what the other one holds, and goes its
        own way from there. The other one is not changed, and it may be open:
        an agent can be forked while it is at rest.

        The copy is written before its agent is made. If the agent cannot be
        made, the copy is closed and stays stored.

        Args:
            ctx: The context of the owner of the new agent.
            spec: What the new agent is created from.
            source: The session to copy: one that is open, or the id of a
                stored one.
            upto: The position of the last event to copy. By default every
                event is copied.
            session_id: The id of the new session. One is made up by default.

        Raises:
            AgentError: The loop that the spec names is not there, or an agent
                with the id is running.
            SessionError: The stored source cannot be read.
            ValueError: ``upto`` is no position in the source, or an id
                cannot name a session.
        """
        factory = self._loop(spec)
        if session_id is None:
            session_id = new_session_id(self._sessions.clock())
        scope = self._scope(ctx, check_session_id(session_id))
        try:
            session = self._sessions.fork(scope, spec.cwd, source, upto=upto, session_id=session_id)
            return self._start(scope, factory, spec, session)
        except BaseException:
            await scope.fiber.dispose()
            raise

    def _loop(self, spec: AgentSpec) -> AgentFactory:
        factory = self.loops.get(spec.loop)
        if factory is None:
            raise AgentError(f"there is no agent loop named {spec.loop!r}")
        return factory

    def _scope(self, ctx: Context, agent_id: str) -> Context:
        if agent_id in self.live:
            raise AgentError(f"an agent with the id {agent_id!r} is running")
        return ctx.scope(agent_id)

    def _start(
        self, scope: Context, factory: AgentFactory, spec: AgentSpec, session: Session
    ) -> Agent:
        agent = factory(scope, spec, session)
        self.live.add(scope, agent.id, agent)
        return agent


AGENTS = ServiceKey[Agents]("agents")
"""The agent service."""
