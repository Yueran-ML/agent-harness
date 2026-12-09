"""A session whose video tools edit the same Studio project as the desktop."""

import json
import sys
from pathlib import Path
from typing import Any

import clavilux.fs
import clavilux.sandbox
import clavilux.session
import clavilux.tools
import clavilux.video
from clavilux.builtin_tools import edit, read
from clavilux.fs import FS
from clavilux.kernel import Context
from clavilux.sandbox import SANDBOX
from clavilux.session import SESSIONS
from clavilux.tools import TOOLS
from support.desk import Desk


async def desk_of(ctx: Context, tmp_path: Path, **config: object) -> Desk:
    """Give the session real file permissions and the configured engine connection."""
    work = tmp_path / "work"
    work.mkdir()
    await ctx.plugin(clavilux.session, {"root": tmp_path / "sessions"})
    await ctx.plugin(clavilux.tools)
    await ctx.plugin(clavilux.fs)
    await ctx.plugin(clavilux.sandbox)
    await ctx.plugin(read)
    await ctx.plugin(edit)
    await ctx.plugin(clavilux.video, {"enabled": True, "engine": sys.executable, **config})
    session = ctx.use(SESSIONS).create(ctx, work)
    return Desk(ctx, ctx.use(TOOLS), ctx.use(FS), ctx.use(SANDBOX), session, work)


def result(outcome: Any) -> dict[str, Any]:
    """Read the structured receipt, failing with the tool's explanation on an error."""
    assert outcome.error is None, outcome.text
    return json.loads(outcome.text)
