"""The terminal interface: a conversation with an agent, in a terminal.

This module is a plugin. It provides the frontend that ``clavilux`` runs when
it is started without a command.

A prompt stays open at the bottom of the terminal, and the conversation is
shown above it. A line that the user submits goes to the agent. While the
agent is at rest, the line is a new task. While a turn is running, it is
something said to the agent on its way, which the model reads when its next
step begins. A line that begins with a slash is a command for the program
itself, and it is carried out while the agent is at rest.

A command may take long: it may have the agent sum up the conversation. The
keys are read meanwhile. Escape stops what the agent does for the command,
and a line that is submitted waits until the command is over.

What is shown comes from the log of the session, so a session that is taken
up again looks the way it looked. Only the reply that is being written is
shown from its chunks, because nothing else is quick enough.

Escape stops the turn that is running. A call that needs a yes is asked
about at the prompt.

Workflows that the agent runs go on in the background. The line below the
prompt says how far those of the conversation have come, and a question of
one of their agents is asked at the prompt like any other, in turn. Leaving
would stop them, so the user is asked before.
"""

import asyncio
import logging
import sys
from collections import deque
from collections.abc import Callable
from pathlib import Path
from typing import TypeVar

from pydantic import BaseModel
from rich.text import Text

import clavilux
from clavilux.agent import (
    AGENTS,
    INBOX,
    STREAM,
    Agent,
    Agents,
    AgentSpec,
    StreamFrame,
)
from clavilux.approval import APPROVAL_ASK
from clavilux.apps import FRONTEND
from clavilux.apps.cli.approval import Responder, RunResponder
from clavilux.apps.cli.prompt import Prompt
from clavilux.apps.cli.status import status
from clavilux.apps.cli.terminal import TERMINAL, real
from clavilux.apps.cli.transcript import Symbols, Transcript, fit, recap
from clavilux.apps.common import DEFAULT_PROMPT, model_named, open_agent
from clavilux.apps.effort import (
    SOURCE,
    Effort,
    Style,
    effort_named,
    effort_of,
    offered,
    reasoning_of,
    style_of,
    told_at,
    told_by,
)
from clavilux.apps.terminal_text import harmless
from clavilux.checkpoints import CHECKPOINTS, CheckpointError, checkpoints_of
from clavilux.commands import COMMANDS, SWITCH, Command, Commands, Opener, is_command
from clavilux.kernel import Context
from clavilux.llm import CallConfig
from clavilux.permissions import PERMISSIONS, Preset
from clavilux.prices import SPENDING
from clavilux.sandbox import SANDBOX
from clavilux.session import (
    SESSION_EVENT,
    SESSIONS,
    TURN,
    Committed,
    Session,
    SessionError,
    Sessions,
    TurnEndEvent,
    TurnStartEvent,
)
from clavilux.token_meter import TOKEN_METER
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
from clavilux.workflows.run import Run
from clavilux.workflows.service import WORKFLOWS, Workflows
from clavilux.workflows.types import LIVE
from clavilux.workflows.views import RunSummary

__all__ = ["Cli", "Config", "apply", "inject", "name"]

name = "cli"
inject = (AGENTS, SESSIONS, COMMANDS)

_NOTE = "dim"
_BAD = "red"
_NAME = "bold"

_NO_TERMINAL = (
    "clavilux: this is not a terminal, and the conversation needs one. "
    "`clavilux run TASK` gives an agent one task without it."
)

HeardT = TypeVar("HeardT")

logger = logging.getLogger(__name__)


class Config(BaseModel):
    """The config of the terminal interface.

    Attributes:
        model: The model that the agent talks to, and how.
        cwd: The working directory of the agent.
        system_prompt: The instructions that open a conversation.
        session_id: The id of the session. A stored session with this id is
            taken up again. Without an id a new session begins.
        resume: Whether to take up the session of this working directory
            that was used last, if no id names one.
    """

    model: CallConfig
    cwd: Path
    explicit_permission: Preset | None = None
    system_prompt: str = DEFAULT_PROMPT
    session_id: str | None = None
    resume: bool = False


class _Shown(logging.Handler):
    """Shows what is logged above the prompt, where it does not tear the typing apart.

    A line begins with whose it is: ``clavilux``, or the name of the library
    that logged it.
    """

    def __init__(self, prompt: Prompt) -> None:
        super().__init__()
        self._prompt = prompt

    def emit(self, record: logging.LogRecord) -> None:
        style = _BAD if record.levelno >= logging.ERROR else _NOTE
        whose = record.name.partition(".")[0]
        self._prompt.show([fit(f"{whose}: {record.getMessage()}", style)])


def _not_ours(record: logging.LogRecord) -> bool:
    """Tell whether a record was logged by somebody else than this program."""
    return record.name != "clavilux" and not record.name.startswith("clavilux.")


class Cli:
    """A conversation with one agent at a time, at a terminal."""

    __slots__ = (
        "_agent",
        "_agents",
        "_command",
        "_commands",
        "_config",
        "_ctx",
        "_effort",
        "_gone",
        "_leaving",
        "_model",
        "_prompt",
        "_sessions",
        "_symbols",
        "_transcript",
        "_turning",
        "_watching",
    )

    def __init__(
        self, ctx: Context, config: Config, agents: Agents, sessions: Sessions, commands: Commands
    ) -> None:
        self._ctx = ctx
        self._config = config
        self._agents = agents
        self._sessions = sessions
        self._commands = commands
        self._model = config.model
        # The level of effort that was chosen in this run, or None to go by the config.
        self._effort: Effort | None = None
        self._agent: Agent | None = None
        self._prompt: Prompt | None = None
        self._symbols = Symbols()
        self._transcript = Transcript(self._symbols)
        self._watching: set[asyncio.Future[None]] = set()
        self._gone = asyncio.Event()
        self._leaving = False
        # Whether the agent is in a turn, or about to begin one.
        self._turning = False
        # The command that is being carried out.
        self._command: asyncio.Future[None] | None = None
        # Runs of workflows go on in the background, in whichever session began them.
        ctx.on(WORKFLOW_UPDATE, self._workflow_update)
        ctx.on(WORKFLOW_ENDED, self._workflow_update)
        ctx.on(WORKFLOW_ASK, self._workflow_ask)
        ctx.on(WORKFLOW_ASKABLE, self._workflow_askable)

    async def run(self) -> int:
        """Hold the conversation until the user leaves.

        Returns:
            0 when the user left, 1 if the session could not be opened or
            the agent stopped for good, be it in the middle of the
            conversation or while the user left, and 2 if there is no
            terminal.
        """
        terminal = self._ctx.get(TERMINAL) or real()
        if terminal is None:
            print(_NO_TERMINAL, file=sys.stderr)
            return 2
        prompt = self._prompt = Prompt(terminal, status=self.status_line)
        self._symbols = Symbols.of(terminal)
        log = logging.getLogger("clavilux")
        shown = _Shown(prompt)
        # While the prompt is there, what is logged stands above it and goes nowhere else:
        # whatever wrote to the terminal by itself would tear the prompt apart.
        others = list(log.handlers)
        for other in others:
            log.removeHandler(other)
        log.addHandler(shown)
        # A library logs by itself, and its warnings reach the root of the log, where
        # nothing of this program writes them. With no handler there at all, Python writes
        # them to the terminal itself. What this program logs is shown above already.
        heard = _Shown(prompt)
        heard.setLevel(logging.WARNING)
        heard.addFilter(_not_ours)
        root = logging.getLogger()
        root.addHandler(heard)
        try:
            code = await self._converse(prompt)
        finally:
            root.removeHandler(heard)
            log.removeHandler(shown)
            for other in others:
                log.addHandler(other)
            await self._drop_the_command()
            failure = await self._close()
        if failure is not None and not self._gone.is_set():
            # The agent stopped for good while the program was leaving: what was left of
            # its turn could not be written down. Nobody has been told so yet.
            prompt.show([fit(f"(the agent has stopped: {failure})", _BAD)])
            return 1
        return code

    def status_line(self) -> str:
        """Return what the line below the prompt says at this moment."""
        if self._agent is None or self._prompt is None:
            return ""
        session = self._agent.session
        sandbox = self._ctx.get(SANDBOX)
        permissions = self._ctx.get(PERMISSIONS)
        mode = None if permissions is None else permissions.in_force(session)[0]
        return status(
            session,
            self._model,
            sandbox,
            busy=self._prompt.busy,
            mode=mode,
            meter=self._ctx.get(TOKEN_METER),
            spending=self._ctx.get(SPENDING),
            runs=self._runs_of(session),
        )

    def _runs_of(self, session: Session) -> tuple[RunSummary, ...]:
        """The runs that the conversation of a session began and that have not ended."""
        workflows = self._ctx.get(WORKFLOWS)
        if workflows is None:
            return ()
        return tuple(
            run.summary() for run in _running(workflows) if run.parent_session_id == session.id
        )

    async def leave(self, agent: Agent, rest: str) -> str:
        """Carry out the command that ends the conversation.

        Leaving stops the runs of workflows that this program holds, so the
        user is asked first. A no keeps the conversation. A yes stops them,
        and the conversation ends when each has put its work away: a run says
        that it is stopping meanwhile.
        """
        workflows = self._ctx.get(WORKFLOWS)
        running = () if workflows is None else _running(workflows)
        if workflows is not None and running:
            prompt = self._prompt
            assert prompt is not None
            if await prompt.ask("yn", "[y/n]", [Text(_asked_to_leave(len(running)))]) != "y":
                return ""
            await _stopped(workflows, prompt)
        self._leaving = True
        return ""

    def _workflow_update(self, update: RunUpdate | RunEnded) -> None:
        """Draw the line below the prompt again when a run of the conversation moves on."""
        if (
            self._prompt is not None
            and self._agent is not None
            and update.summary.session_id == self._agent.id
        ):
            self._prompt.refresh()

    def _workflow_askable(self, place: RunPlace) -> bool | None:
        """Say that the questions of runs are put to the person, until they leave."""
        del place
        return True if self._prompt is not None and not self._leaving else None

    async def _workflow_ask(self, question: RunQuestion) -> RunAnswer | None:
        """Put the question of an agent of a run to the person, in turn with the others.

        A run asks whatever conversation the terminal is with by then. Once
        the user leaves, nobody answers.
        """
        if self._prompt is None or self._leaving:
            return None
        return await RunResponder(self._prompt)(question)

    async def model(self, agent: Agent, rest: str) -> str:
        """Carry out the command that shows the model, or names another one."""
        if rest:
            self._model = model_named(self._config.model, rest)
            self._hand_down(agent)
            return f"The model is {rest} from the next request on."
        return f"The model is {self._model.model}. Another one is named with /model ID."

    async def effort(self, agent: Agent, rest: str) -> str:
        """Carry out the command that shows how hard the model thinks, or chooses another level."""
        chosen, said = effort_named(self._chosen_effort(), self._levels(), rest)
        if chosen is not None:
            self._effort = chosen
            self._hand_down(agent)
        return said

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

    def effort_for(self, agent: Agent) -> Effort | None:
        """Return the chosen level only for the agent of this conversation."""
        return self._chosen_effort() if agent is self._agent else None

    async def how_to_work(self, agent: Agent) -> str | None:
        """Tell the agent of the conversation how to work at the level of effort, and no other.

        A subagent, or an agent that the conversation has left, is told nothing.
        Where the workflows are loaded and switched on, ultra is ultracode, which
        they tell of themselves: this says nothing of it then, but still that the
        team of an earlier ultra no longer holds. Switched off, ultra is the team.
        """
        level = self._chosen_effort()
        workflows = self._ctx.get(WORKFLOWS)
        if level == "ultra" and workflows is not None and workflows.config.enabled:
            level = "default"
        return told_at(level, agent.session) if agent is self._agent else None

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

        The subagents that it makes from then on ask the same: a subagent is made from the
        spec of its parent.
        """
        agent.spec = agent.spec.model_copy(update={"model": self._call()})

    async def begin_anew(self, agent: Agent, rest: str) -> str:
        """Carry out the command that ends the session and begins another one."""
        opened = await self.switch(self._agents.create)
        return f"A new session begins: {opened.id}"

    async def switch(self, opener: Opener) -> Agent:
        """Have the conversation go on with the agent that ``opener`` creates.

        The agent is created first. If that fails, the conversation stays
        with the agent that it has, and the failure reaches the caller.

        The conversation goes over as soon as the other agent is there, and
        the agent that it had is ended after that. So nothing that the other
        agent does goes unheard while the one before it ends. And whatever
        happens meanwhile, the other agent is the one of the conversation: the
        next line goes to it, and it is ended when the program leaves.
        """
        prompt = self._prompt
        assert prompt is not None
        agent = await opener(self._ctx, self._spec())
        left = self._agent
        self._unwatch()
        self._adopt(agent, prompt)
        await _ended(left)
        return agent

    async def _converse(self, prompt: Prompt) -> int:
        try:
            agent = await self._open(await self._first_session(prompt), prompt)
        except (SessionError, ValueError) as error:
            prompt.show([fit(f"clavilux: {error}", _BAD)])
            return 1
        self._greet(prompt, agent)
        gone = asyncio.ensure_future(self._gone.wait())
        typed: asyncio.Future[str | None] | None = None
        # The lines that were submitted and are not taken yet.
        lines: deque[str] = deque()
        try:
            while not self._leaving:
                command = self._command
                if command is None and lines:
                    self._take(prompt, lines.popleft())
                    continue
                # The keys are read while a command is carried out, so that it can be stopped.
                typed = typed or asyncio.ensure_future(prompt.line())
                waited = {typed, gone} if command is None else {typed, gone, command}
                await asyncio.wait(waited, return_when=asyncio.FIRST_COMPLETED)
                if self._gone.is_set():
                    return 1
                if command is not None and command.done():
                    self._command = None
                    self._mark(prompt)
                    # What a command let through is an error of the program, and ends it.
                    command.result()
                    continue
                line, typed = typed.result(), None
                if line is None:
                    if prompt.disconnected:
                        return 0
                    workflows = self._ctx.get(WORKFLOWS)
                    if workflows is None or not _running(workflows):
                        self._leaving = True
                        break
                    # Ctrl+D closed the prompt, and the question about the runs needs one.
                    typed = asyncio.ensure_future(prompt.line())
                    leaving = asyncio.ensure_future(self.leave(agent, ""))
                    try:
                        await asyncio.wait({typed, leaving}, return_when=asyncio.FIRST_COMPLETED)
                        if leaving.done():
                            leaving.result()
                        else:
                            # The input itself has gone away; there is nobody left to ask.
                            self._leaving = True
                    finally:
                        leaving.cancel()
                        await asyncio.gather(leaving, return_exceptions=True)
                    continue
                lines.append(line)
            return 0
        finally:
            gone.cancel()
            if typed is not None:
                # Nobody takes a line from the prompt any more.
                prompt.put_away()

    async def _first_session(self, prompt: Prompt) -> str | None:
        """Return the id of the session that the conversation begins on, if one is named."""
        config = self._config
        if config.session_id is not None:
            stored = await asyncio.to_thread(self._sessions.stored, config.cwd)
            if not any(one.id == config.session_id for one in stored):
                prompt.show(
                    [
                        fit(
                            f"No session {config.session_id} in {config.cwd}. Starting a new "
                            "session with that ID. Use /sessions to see existing conversations.",
                            _NOTE,
                        )
                    ]
                )
            return config.session_id
        if not config.resume:
            return None
        stored = await asyncio.to_thread(self._sessions.stored, config.cwd)
        marks = await asyncio.to_thread(self._sessions.marks, config.cwd)
        for one in stored:
            if one.id not in marks or not marks[one.id].archived:
                return one.id
        note = "(no session of this directory is stored yet. A new one begins.)"
        prompt.show([Text(note, style=_NOTE)])
        return None

    def _spec(self) -> AgentSpec:
        """Return what an agent of this conversation is created from."""
        config = self._config
        return AgentSpec(cwd=config.cwd, model=self._call(), system_prompt=config.system_prompt)

    async def _open(self, session_id: str | None, prompt: Prompt) -> Agent:
        """Create the agent that the conversation begins with."""
        agent = await open_agent(
            self._ctx,
            self._agents,
            self._sessions,
            self._spec(),
            session_id,
            self._config.explicit_permission,
        )
        self._adopt(agent, prompt)
        return agent

    def _adopt(self, agent: Agent, prompt: Prompt) -> None:
        """Make an agent the one of the conversation, and listen to what happens to it."""
        self._agent = agent
        self._transcript = Transcript(self._symbols)
        workflows = self._ctx.get(WORKFLOWS)
        if workflows is not None:
            workflows.adopted(agent)
        prompt.show(recap(agent.session.events, self._symbols))
        prompt.partial = self._transcript.partial
        agent.ctx.on(SESSION_EVENT, self._heard(agent, self._event))
        agent.ctx.on(STREAM, self._heard(agent, self._chunk))
        agent.ctx.on(APPROVAL_ASK, Responder(prompt, self._ctx.get(PERMISSIONS)))

        def cancel() -> None:
            inbox = INBOX.of(agent.session)
            omitted = [
                "".join(getattr(part, "text", "") for part in item.message.content)
                for item in (*inbox.next_step, *inbox.next_turn)
                if item.source in {"user", "steer"}
            ]
            agent.cancel("user")
            if omitted:
                prompt.show([fit("Unsent messages removed on stop:"), *(fit(m) for m in omitted)])

        prompt.on_cancel = cancel
        # The agent may be in a turn already. Whoever waits for it to come to rest finds out.
        self._turning = True
        self._mark(prompt)
        self._watch(prompt, agent)

    def _heard(self, agent: Agent, hear: Callable[[HeardT], None]) -> Callable[[HeardT], None]:
        """Return a listener that hears ``agent`` for as long as the conversation is with it.

        The conversation may go over to another agent while this one is still
        ending. What it writes down then is in its log, and is not shown as
        if it were of the conversation.
        """

        def listener(heard: HeardT) -> None:
            if agent is self._agent:
                hear(heard)

        return listener

    def _mark(self, prompt: Prompt) -> None:
        """Say at the prompt whether something is running that Escape would stop."""
        prompt.busy = self._turning or self._command is not None

    def _greet(self, prompt: Prompt, agent: Agent) -> None:
        head = Text()
        head.append("Clavilux", style=_NAME)
        head.append(harmless(f" {clavilux.__version__}   {self._model.model}   {agent.cwd}"))
        hint = Text(
            "/help lists the commands. Ctrl+J inserts a newline. Ctrl+D leaves.", style=_NOTE
        )
        prompt.show([head, hint, Text()])

    def _take(self, prompt: Prompt, line: str) -> None:
        """Do with a line what its beginning and the state of the agent say.

        The line goes to the agent that the conversation is with at this
        moment. The spaces around a line do not count, also not for whether
        it is a command.
        """
        agent = self._agent
        assert agent is not None
        line = line.strip()
        if not line:
            return
        if line.startswith("\uff0f"):
            line = "/" + line[1:]
        if line.lower() in {"quit", "exit", "/quit"}:
            line = "/exit"
        literal = line.startswith(("\\/", "//")) or "/" in line.split()[0][1:]
        if line.startswith("\\/"):
            line = line[1:]
        if is_command(line) and not literal:
            if self._turning:
                waits = "(Command not queued. Enter it again when idle. Escape stops the agent.)"
                prompt.show([Text(waits, style=_NOTE)])
                return
            self._command = asyncio.ensure_future(self._carry_out(prompt, agent, line))
            self._mark(prompt)
        elif self._turning:
            agent.steer(line)
        else:
            agent.followup(line)
            self._turning = True
            self._mark(prompt)
            self._watch(prompt, agent)

    async def _carry_out(self, prompt: Prompt, agent: Agent, line: str) -> None:
        """Carry out a command, and show what it says."""
        words = line.split()
        if words[0].lower() == "/rewind" and len(words) >= 2 and words[2:] in ([], ["files"]):
            service = self._ctx.get(CHECKPOINTS)
            kept = checkpoints_of(agent.session)
            target = None
            if words[1:] == ["back"]:
                target = next((c for c in reversed(kept) if c.before_going_back), None)
            elif words[1].isdecimal() and len(words[1]) < 20:
                turn = int(words[1])
                target = next((c for c in kept if c.turn == turn and not c.before_going_back), None)
            if service is not None and target is not None:
                try:
                    files = await service.preview(agent.session, agent.spec.cwd, target.commit)
                except CheckpointError as error:
                    prompt.show([fit(f"Cannot preview the restore: {error}", _BAD)])
                    return
                if files:
                    about = [
                        Text("Restore these files, including your edits and those of other tasks?"),
                        *(fit(path) for path in files),
                        Text("Ignored files, nested repos and common audio/video are excluded."),
                    ]
                    if await prompt.ask("yn", "[y/n]", about) != "y":
                        return
        said = await self._commands.run(agent, line)
        if said:
            # An empty line sets the answer apart from what comes after it.
            prompt.show([*(fit(part) for part in said.splitlines()), Text()])

    async def _drop_the_command(self) -> None:
        """Stop the command that is being carried out, if one is: the program is leaving."""
        command, self._command = self._command, None
        if command is not None:
            command.cancel()
            await asyncio.gather(command, return_exceptions=True)

    def _watch(self, prompt: Prompt, agent: Agent) -> None:
        """Have somebody wait for the agent to come to rest, unless somebody does."""
        if self._watching:
            return
        watching = asyncio.ensure_future(self._rest(prompt, agent))
        self._watching.add(watching)
        watching.add_done_callback(self._watching.discard)

    def _unwatch(self) -> None:
        """Have nobody wait any longer for the agent to come to rest."""
        for watching in list(self._watching):
            watching.cancel()
        self._watching.clear()

    async def _rest(self, prompt: Prompt, agent: Agent) -> None:
        """Wait until the agent is at rest, and notice if it has stopped for good."""
        try:
            await agent.when_idle()
        except asyncio.CancelledError:
            raise
        except Exception as error:
            prompt.show([fit(f"(the agent has stopped: {error})", _BAD)])
            self._gone.set()
        finally:
            # The conversation may be with another agent by now, which has a state of its own.
            if agent is self._agent:
                self._turning = False
                self._mark(prompt)

    def _event(self, committed: Committed) -> None:
        prompt, agent = self._prompt, self._agent
        assert prompt is not None
        assert agent is not None
        data = committed.event.data
        if isinstance(data, TurnStartEvent):
            self._turning = True
            self._mark(prompt)
            # A turn can begin without a line from the keys. An agent that stops for good
            # in such a turn has to be noticed as well.
            self._watch(prompt, agent)
        elif isinstance(data, TurnEndEvent):
            self._turning = False
            self._mark(prompt)
        prompt.show(self._transcript.event(committed.event))
        prompt.partial = self._transcript.partial

    def _chunk(self, frame: StreamFrame) -> None:
        prompt = self._prompt
        assert prompt is not None
        prompt.show(self._transcript.chunk(frame.chunk))
        prompt.partial = self._transcript.partial

    async def _close(self) -> Exception | None:
        """End the agent of the conversation, properly, before the program goes.

        Returns:
            What stopped the agent for good, if something did. That can
            happen at this very moment: the turn that is stopped here leaves
            something to be written down.
        """
        self._unwatch()
        return await _ended(self._agent)


def _running(workflows: Workflows) -> tuple[Run, ...]:
    """The runs of this program that have not ended, of every conversation."""
    return tuple(run for run in workflows.live() if run.status in LIVE)


def _asked_to_leave(running: int) -> str:
    """The question that is put before the program leaves with runs that have not ended."""
    if running == 1:
        return (
            "1 workflow is running. Leave and stop it? "
            "It can be resumed with /workflows resume ID. [y/n]"
        )
    return (
        f"{running} workflows are running. Leave and stop them? "
        "They can be resumed with /workflows resume ID. [y/n]"
    )


async def _stopped(workflows: Workflows, prompt: Prompt) -> None:
    """Stop every run of this program, and wait until each has put its work away.

    A run that is stopping already, or that has ended and is still telling
    its conversation, is waited for and not stopped a second time. One that
    could not be stopped or not end properly is logged, and the others are
    stopped all the same: the user asked to leave.
    """
    runs = workflows.live()
    for run in runs:
        if run.status in LIVE and run.status != "stopping":
            try:
                workflows.stop(run.id)
            except Exception:
                logger.exception("The workflow %s could not be stopped", run.id)
    prompt.refresh()
    prompt.show([Text("(stopping the workflows. They are putting their work away.)", style=_NOTE)])
    waiting = asyncio.gather(
        *(workflows.wait_cleaned(run.id) for run in runs), return_exceptions=True
    )
    try:
        ended = await asyncio.wait_for(waiting, timeout=15.0)
    except TimeoutError:
        names = ", ".join(run.id for run in runs)
        prompt.show([fit(f"Cleanup still pending for {names}. Check /workflows after restart.")])
        return
    for run, outcome in zip(runs, ended, strict=True):
        if isinstance(outcome, BaseException):
            logger.error("The workflow %s did not end properly: %s", run.id, outcome)


async def _ended(agent: Agent | None) -> Exception | None:
    """End an agent properly, if there is one: a turn that is running is stopped first.

    Returns:
        What stopped the agent for good, if something did.
    """
    if agent is None:
        return None
    if TURN.of(agent.session).in_turn:
        agent.cancel("user")
    await asyncio.shield(agent.close())
    try:
        await agent.when_idle()
    except Exception as error:
        return error
    return None


def apply(ctx: Context, config: Config) -> None:
    """Provide the frontend that holds a conversation at a terminal."""
    commands = ctx.use(COMMANDS)
    cli = Cli(ctx, config, ctx.use(AGENTS), ctx.use(SESSIONS), commands)
    commands.registry.add(ctx, "exit", Command(cli.leave, "Leave."))
    commands.registry.add(ctx, "model", Command(cli.model, "Show the model, or name another."))
    commands.registry.add(
        ctx, "effort", Command(cli.effort, "Show how hard the model thinks, or choose a level.")
    )
    commands.registry.add(
        ctx, "new", Command(cli.begin_anew, "End this session and begin another one.")
    )
    # The agent of the conversation is told how to work at ultra, and no other.
    ctx.use(AGENTS).context.add(ctx, SOURCE, told_by(cli.how_to_work))
    ctx.provide(SWITCH, cli.switch)
    ctx.provide(FRONTEND, cli)
