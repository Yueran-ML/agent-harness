"""Commands: what a person tells the program itself to do, by a line that begins with a slash.

This module is a plugin. Loading it provides :data:`COMMANDS`.

Most of what a person types goes to the model. A line that begins with a
slash does not: it names a command, and the command is carried out at once,
by the program. ``/help`` lists the commands, another one shows the tools or
changes what the session may do. A command gives back text for the person to
read. The model is not told about it.

Whoever owns a piece of state registers the commands that show or change it,
so a frontend need not know them. A plugin that leaves takes its commands
with it.

This plugin brings one command itself, ``/help``.

A command may have the conversation go on with another agent: on a new
session, or on a copy of the one that is open. Only whatever holds the
conversation can do that, so a frontend that can provides :data:`SWITCH`, and
a command that needs it asks for it when it is given.
"""

import logging
from collections.abc import Awaitable, Callable
from dataclasses import dataclass

from clavilux import cancellation
from clavilux.agent import Agent, AgentSpec
from clavilux.kernel import Context, Registry, ServiceKey

__all__ = [
    "COMMANDS",
    "SWITCH",
    "Command",
    "CommandReply",
    "Commands",
    "Opener",
    "Switch",
    "apply",
    "is_command",
    "name",
]

name = "commands"

logger = logging.getLogger(__name__)

_MARK = "/"


class CommandReply(str):
    """A terminal message with optional fields for graphical clients."""

    result: dict[str, object]

    def __new__(cls, message: str, **fields: object) -> "CommandReply":
        """Attach structured fields to a command response."""
        reply = super().__new__(cls, message)
        reply.result = fields
        return reply


@dataclass(frozen=True, slots=True)
class Command:
    """Something that the program does when a person asks for it by name.

    Attributes:
        run: Carries the command out. It is given the agent that the person
            is talking to and what stood after the name of the command, and
            gives back text for the person.
        summary: One line that says what the command is for.
    """

    run: Callable[[Agent, str], Awaitable[str]]
    summary: str


def is_command(line: str) -> bool:
    """Tell whether a line that a person typed is a command and not meant for the model."""
    return line.startswith(_MARK)


class Commands:
    """The commands that a person can give.

    Attributes:
        registry: The commands, by their names without the slash.
    """

    __slots__ = ("registry",)

    def __init__(self) -> None:
        self.registry: Registry[Command] = Registry("command")

    async def run(self, agent: Agent, line: str) -> str:
        """Carry out the command that a line names, and return what it says.

        The name ends at the first space, and it is taken in lower case.
        What follows is handed to the command without the spaces around it.
        A name that no command has, and a command that fails, are answered
        with a sentence for the person. Neither stops the program. The same
        goes for a command whose work was stopped: what it waited for may be
        stopped while nobody stops the one who carries the command out.

        Args:
            agent: The agent that the person is talking to.
            line: The line as it was typed, with the slash.

        Raises:
            ValueError: The line does not begin with a slash.
        """
        if not is_command(line):
            raise ValueError(f"{line!r} is not a command: it does not begin with {_MARK}")
        named, _, rest = line[len(_MARK) :].partition(" ")
        command = self.registry.get(named.lower())
        if command is None:
            return f"There is no command {_MARK}{named}. {_MARK}help lists the commands."
        called = f"{_MARK}{named.lower()}"
        try:
            return await cancellation.guard(
                command.run(agent, rest.strip()), what=f"the command {called}"
            )
        except cancellation.CancelledFromInside:
            return f"The command {called} was stopped."
        except Exception as error:
            logger.error("the command %s%s failed", _MARK, named.lower(), exc_info=error)
            return f"The command {_MARK}{named.lower()} failed: {type(error).__name__}: {error}"

    async def help(self, agent: Agent, rest: str) -> str:
        """List the commands by their names, each with what it is for."""
        width = max(len(named) for named in self.registry)
        lines = [
            f"{_MARK}{named.ljust(width)}  {self.registry[named].summary}"
            for named in sorted(self.registry)
        ]
        lines.append("A line that does not begin with a slash goes to the agent.")
        return "\n".join(lines)


COMMANDS = ServiceKey[Commands]("commands")
"""The commands."""

Opener = Callable[[Context, AgentSpec], Awaitable[Agent]]
"""Creates the agent that a conversation is to go on with: in a scope, from a spec.

Whoever holds the conversation says which scope the agent belongs to and how
it is to call its model.
"""

Switch = Callable[[Opener], Awaitable[Agent]]
"""Has a conversation go on with another agent, and returns that agent.

The other agent is created first. Only when it is there is the one before it
closed: if the other cannot be created, the conversation stays where it is,
and what went wrong reaches the caller.

The conversation is with the other agent from the moment it is there. The
call comes back when the agent before it has ended.
"""

SWITCH = ServiceKey[Switch]("commands/switch")
"""What has the conversation go on with another agent. A frontend that can do so provides it."""


def apply(ctx: Context, config: object) -> None:
    """Provide the commands, with the one that lists them."""
    commands = Commands()
    commands.registry.add(ctx, "help", Command(commands.help, "List the commands."))
    ctx.provide(COMMANDS, commands)
