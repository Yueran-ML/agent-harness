import asyncio
import os
import signal
import sys
import webbrowser
from collections.abc import AsyncIterator, Iterator
from pathlib import Path

import keyring
import pytest
from keyring.backends import null

import clavilux.agent
import clavilux.agent_loop
import clavilux.llm
import clavilux.session
import clavilux.tools
from clavilux.agent import AGENTS
from clavilux.github import app as registered
from clavilux.kernel import Context
from clavilux.llm import LLM
from clavilux.llm.adapters.scripted import Scripted
from clavilux.session import SESSIONS
from clavilux.tools import TOOLS
from support import cases
from support.loop import Harness

# What every test goes by that draws its cases.
cases.register()

# How long the end of a test may take. Ending takes a moment at most.
_END_SECONDS = 20

# No test asks the keyring of the system for anything or puts anything into it: what a test
# stores there would lie among the passwords of whoever runs the tests. This is for the
# programs that a test starts. The fixture below is for the tests themselves.
os.environ["PYTHON_KEYRING_BACKEND"] = "keyring.backends.null.Keyring"


@pytest.fixture(autouse=True)
def no_browser_of_the_system(monkeypatch: pytest.MonkeyPatch) -> None:
    """Open no page in a browser of this machine: a test that signs in would open GitHub there.

    A test that looks at what was opened puts a stand-in of its own in.
    """

    def opened(url: str, new: int = 0, autoraise: bool = True) -> bool:
        return False

    monkeypatch.setattr(webbrowser, "open", opened)


@pytest.fixture(autouse=True)
def the_default_handler_of_an_interrupt() -> Iterator[None]:
    """Give the interrupt its default handler back after every test.

    A loop that a test leaves with a handler of its own for SIGINT, as one that showed a prompt
    of prompt_toolkit does on Python 3.12 away from Windows, would keep the next
    ``asyncio.run`` from taking the interrupt over, and Ctrl+C would end no wait there.
    """
    yield
    signal.signal(signal.SIGINT, signal.default_int_handler)


@pytest.fixture
def unregistered(monkeypatch: pytest.MonkeyPatch) -> None:
    """A build of Clavilux for which no GitHub App is registered, whatever this one has.

    A test of what the model is sent takes it where GitHub is not what it is about: the tools
    of GitHub would be among what is sent, and a recorded run was recorded without them.
    """
    for variable in ("CLAVILUX_GITHUB_CLIENT_ID", "CLAVILUX_GITHUB_SLUG"):
        monkeypatch.delenv(variable, raising=False)
    monkeypatch.setattr(registered, "CLIENT_ID", "")
    monkeypatch.setattr(registered, "SLUG", "")


@pytest.fixture
def studio_here(monkeypatch: pytest.MonkeyPatch) -> None:
    """Let the editing studio run on this platform, as it does on Windows and macOS.

    What the video tools and ``clavilux video`` do with an engine, a fake one or a real one,
    is the same on every platform; tests/video/test_platform.py tests what is said elsewhere.
    """
    from clavilux.video import engine

    here = frozenset({*engine.STUDIO_PLATFORMS, sys.platform})
    monkeypatch.setattr(engine, "STUDIO_PLATFORMS", here)


@pytest.fixture(autouse=True)
def no_keyring_of_the_system() -> Iterator[None]:
    """Give every test a keyring that keeps nothing, in the place of the one of the system.

    A test of what a keyring does puts one of its own in, see :mod:`support.vault`, and
    it is taken out again here.
    """
    keyring.set_keyring(null.Keyring())
    yield
    keyring.set_keyring(null.Keyring())


@pytest.fixture
async def ctx() -> AsyncIterator[Context]:
    """A root context that is disposed when the test ends.

    A test that has failed may leave something behind that never lets go, and the limit
    that every test has stops counting once a test has failed. So the end has a limit of
    its own: such a test is reported, and does not hold the whole run up.
    """
    root = Context()
    yield root
    await asyncio.wait_for(root.fiber.dispose(), timeout=_END_SECONDS)


@pytest.fixture
async def harness(ctx: Context, tmp_path: Path) -> Harness:
    """The loop with its services, a scripted model, and sessions stored in a temporary place."""
    await ctx.plugin(clavilux.session, {"root": tmp_path / "sessions"})
    await ctx.plugin(clavilux.llm, {"idle_timeout_seconds": 5})
    await ctx.plugin(clavilux.tools)
    await ctx.plugin(clavilux.agent)
    await ctx.plugin(clavilux.agent_loop)
    model = Scripted()
    ctx.use(LLM).adapters.add(ctx, "scripted", model)
    work = tmp_path / "work"
    work.mkdir()
    return Harness(
        ctx=ctx,
        agents=ctx.use(AGENTS),
        sessions=ctx.use(SESSIONS),
        tools=ctx.use(TOOLS),
        model=model,
        cwd=work,
    )
