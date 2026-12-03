"""The service process: a conversation with an agent, held by another program over a pipe.

This module is a plugin. It provides the frontend that ``columbina serve``
runs.

A desktop application, or whatever else wants to show a conversation, starts
this program and talks to it over its standard input and output, in messages
of JSON-RPC 2.0, one to a line. The program holds the whole state of the
conversation: it asks the model, runs the tools and writes the log. The other
side shows what it is told and sends what a person does.

The three parts are :mod:`columbina.apps.serve.rpc`, which knows what a line
means, :mod:`columbina.apps.serve.wire`, which reads and writes the lines of
a real process, and :mod:`columbina.apps.serve.server`, which does what is
asked.

The command ``/model`` is brought by this plugin, as the interface at the
terminal brings its own: which model answers is a matter of whoever holds the
conversation.
"""

from columbina.agent import AGENTS
from columbina.apps import FRONTEND
from columbina.apps.effort import SOURCE, told_by
from columbina.apps.serve.server import Config, Server
from columbina.commands import COMMANDS, Command
from columbina.kernel import Context
from columbina.session import SESSIONS

__all__ = ["Config", "Server", "apply", "inject", "name"]

name = "serve"
inject = (AGENTS, SESSIONS, COMMANDS)


def apply(ctx: Context, config: Config) -> None:
    """Provide the frontend that serves another program over a wire."""
    commands = ctx.use(COMMANDS)
    server = Server(ctx, config, ctx.use(AGENTS), ctx.use(SESSIONS), commands)
    commands.registry.add(ctx, "model", Command(server.model, "Show the model, or name another."))
    commands.registry.add(
        ctx, "effort", Command(server.effort, "Show how hard the model thinks, or choose a level.")
    )
    # The agent of the conversation is told how to work at ultra, and no other. Where the
    # workflows are loaded, ultra is ultracode, which they tell of: this source then only takes
    # its own words back. The server is the holder of the chosen level that the workflows ask.
    ctx.use(AGENTS).context.add(ctx, SOURCE, told_by(server.how_to_work))
    ctx.provide(FRONTEND, server)
