"""UTC clock. Use word_count.py's patch with ``plugin: clock`` and no config block."""

from datetime import UTC, datetime

from pydantic import BaseModel

from clavilux.kernel import Context
from clavilux.tools import TOOLS, Tool, ToolRun

name = "clock"
inject = (TOOLS,)


class NoArgs(BaseModel):
    """The tool takes no arguments."""


async def now(args: NoArgs, run: ToolRun) -> str:
    return datetime.now(UTC).isoformat(timespec="seconds")


def apply(ctx: Context, config: object) -> None:
    tool = Tool(
        name="now",
        description="Say what time it is now, in UTC.",
        parameters=NoArgs,
        execute=now,
    )
    ctx.use(TOOLS).add(ctx, tool)
