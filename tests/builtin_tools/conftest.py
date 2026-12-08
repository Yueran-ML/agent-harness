"""What the tests of the tools that work on files share."""

from pathlib import Path

import pytest

import clavilux.fs
import clavilux.sandbox
import clavilux.session
import clavilux.tools
from clavilux.builtin_tools import edit, glob, grep, read, write
from clavilux.fs import FS
from clavilux.kernel import Context
from clavilux.sandbox import SANDBOX
from clavilux.session import SESSIONS
from clavilux.tools import TOOLS
from support.desk import Desk


@pytest.fixture
async def desk(ctx: Context, tmp_path: Path) -> Desk:
    """A working directory with a session and the tools that read and write files."""
    work = tmp_path / "work"
    work.mkdir()
    await ctx.plugin(clavilux.session, {"root": tmp_path / "sessions"})
    await ctx.plugin(clavilux.tools)
    await ctx.plugin(clavilux.fs)
    await ctx.plugin(clavilux.sandbox)
    await ctx.plugin(read)
    await ctx.plugin(write)
    await ctx.plugin(edit)
    await ctx.plugin(glob)
    await ctx.plugin(grep)
    session = ctx.use(SESSIONS).create(ctx, work)
    return Desk(ctx, ctx.use(TOOLS), ctx.use(FS), ctx.use(SANDBOX), session, work)
