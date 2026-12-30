"""The provider that runs commands in a container: keeping one, running in it, letting it go.

A stand-in takes the place of the ``docker`` program here, so that these
tests run on machines that have no engine. A container is a process of the
stand-in, and a command in it runs on this machine. What the stand-in cannot
show is whether a command is held: that is tried with a real engine.
"""

import asyncio
import csv
import errno
import json
import logging
import os
import re
import sys
import threading
import time
from collections.abc import AsyncIterator, Callable
from pathlib import Path
from types import SimpleNamespace
from typing import Any, NoReturn

import pytest

import clavilux.fs
import clavilux.sandbox
import clavilux.session
from clavilux.kernel import Context
from clavilux.process import Completed
from clavilux.sandbox import SANDBOX, Mode, SandboxUnavailableError, Strength, docker
from clavilux.sandbox.docker import Docker, DockerConfig
from clavilux.session import SESSIONS, Session, Sessions
from support.links import link_directory, unlink_directory
from support.processes import alive, end, gone, python
from support.sandboxes import closed
from support.sockets import listening_at

pytestmark = pytest.mark.timeout(90)

WINDOWS = sys.platform == "win32"
END_SECONDS = 20.0
"""How long the end of a test may take to close a provider that the test made."""
FAKE = Path(__file__).resolve().parents[1] / "support" / "fake_docker.py"
FIRST = ["info", "run", "usable", "command", "stop"]
"""What the engine is asked for the first command of a session."""

REPLACED = (
    "New container because {reason}. Installs outside the working directory "
    "from the previous container are gone."
)
PROTECTION_CHANGED = REPLACED.format(reason="what is protected in its directory is not what it was")
NEW_ONE = (
    " The next command gets a new container, without what was installed outside the working "
    "directory."
)
ENDED = "The container ended while this command ran, so the command may have been cut short."
LEFT = (
    "What this command left running in the container could not be stopped, so the container "
    "was removed."
)
RESHAPED = (
    "This command changed what .git or .clavilux is at the top of the working directory."
    f"{NEW_ONE} There a command cannot write what is new of the two."
)

STILL = (
    "What this command left running in the container could not be stopped, and the container "
    "could not be seen to be gone: it may go on running. Tell the user to remove it with: "
    "docker rm -f {name}."
)
UNSEEN = (
    "This program lost the container while this command ran, so the command may have been cut "
    "short. The container could not be seen to be gone: it may go on running. Tell the user "
    "to remove it with: docker rm -f {name}."
)
STAYS = "import time; time.sleep(60)"
"""A command that goes on for a minute."""
WAITS_FOR_A_WORD = (
    "import os, sys, time\n"
    "while not os.path.exists(sys.argv[1]):\n"
    "    time.sleep(0.02)\n"
    "print('heard')\n"
)
"""A command that goes on until a file is there."""


class Engine:
    """The stand-in for the docker program, as a test sees and steers it."""

    def __init__(self, home: Path, program: Path) -> None:
        self.home = home
        self.program = str(program)
        self.also: set[str] = set()
        self.fails: set[str] = set()
        self.held: set[str] = set()
        self.holding = asyncio.Event()
        self.go_on = asyncio.Event()

    def told(self, **how: object) -> None:
        """Say how the engine is to behave from now on."""
        unfinished = self.home / "told.part"
        unfinished.write_text(json.dumps(how), encoding="utf-8")
        for _ in range(200):
            try:
                unfinished.replace(self.home / "told.json")
            except PermissionError:
                # A stand-in reads it at this moment, and Windows then lets nobody replace it.
                time.sleep(0.01)
            else:
                return
        raise AssertionError("the stand-in could not be told how to behave")

    def _noted(self) -> list[dict[str, Any]]:
        noted = sorted((self.home / "calls").glob("*.json"))
        return [json.loads(note.read_text(encoding="utf-8")) for note in noted]

    def calls(self) -> list[list[str]]:
        """The arguments of every call of the program so far."""
        return [note["argv"] for note in self._noted() if "argv" in note]

    def verbs(self) -> list[str]:
        """What the program was called for, a word for each call."""
        return [verb(argv) for argv in self.calls()]

    def stops(self) -> list[int]:
        """How many commands ran in a container at each stop."""
        return [note["running"] for note in self._noted() if "stop" in note]

    def containers(self) -> dict[str, int]:
        """The containers that are there: their names, and the process that each one is."""
        there: dict[str, int] = {}
        for known in sorted((self.home / "containers").glob("*.json")):
            try:
                pid = json.loads(known.read_text(encoding="utf-8"))["pid"]
            except OSError:
                # The container ends at this moment and takes its record away. It is gone
                # between the listing and the reading, or Windows will not open it.
                continue
            if alive(pid):
                there[known.stem] = pid
        return there

    def of(self, word: str) -> list[list[str]]:
        """The arguments of the calls of one kind."""
        return [argv for argv in self.calls() if verb(argv) == word]

    def started(self) -> list[int]:
        """The processes of the commands that were started in containers."""
        return [note["started"] for note in self._noted() if "started" in note]

    def given(self) -> list[list[str]]:
        """Which variables of a test each call of the program was given."""
        return [note["given"] for note in self._noted() if "argv" in note]


def verb(argv: list[str]) -> str:
    """Say in a word what the docker program was called for."""
    if argv[0] != "exec":
        return argv[0]
    script = argv[argv.index("-c") + 1]
    if "kill -KILL -1" in script:
        return "stop"
    return "usable" if "test -w ." in script else "command"


def mounted(argv: list[str]) -> list[str]:
    return [argv[at + 1] for at, word in enumerate(argv) if word == "--mount"]


async def unsettled(
    began: list[asyncio.SubprocessTransport], starting: Callable[[], int], within: float = 10.0
) -> str | None:
    """Wait until no program is being started and the event loop has seen each one end.

    Returns:
        What is still under way when the time is up, in words. ``None`` if nothing is.
    """
    deadline = time.monotonic() + within
    while True:
        running = [one.get_pid() for one in began if one.get_returncode() is None]
        if not (running or starting()):
            return None
        if time.monotonic() >= deadline:
            return (
                f"the event loop did not see these programs of the stand-in end: {running}, "
                f"and {starting()} programs were still being started"
            )
        await asyncio.sleep(0.01)


def one_name(
    monkeypatch: pytest.MonkeyPatch, *, respelled: bool = False, shortened: bool = False
) -> None:
    """Have the disk know what lies in a directory under one name only, or say otherwise."""

    def spelled(cwd: Path, name: str) -> bool:
        return respelled

    def short(place: Path) -> bool:
        return shortened

    monkeypatch.setattr(docker, "_respelled", spelled)
    monkeypatch.setattr(docker, "_shortened", short)


@pytest.fixture
async def engine(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> AsyncIterator[Engine]:
    home = tmp_path / "engine"
    home.mkdir()
    program = tmp_path / "bin" / ("docker.exe" if WINDOWS else "docker")
    program.parent.mkdir()
    program.write_bytes(b"")
    program.chmod(0o755)
    monkeypatch.setenv("CLAVILUX_FAKE_DOCKER", str(home))
    # Whoever runs these tests: as root on Linux nothing would be put into a container.
    monkeypatch.setattr(docker, "_me", lambda: (1000, 1000))
    # And on whatever disk: one that knows a name under several spellings holds less, and
    # the tests that are about that say so themselves.
    one_name(monkeypatch)
    made = Engine(home, program)
    loop = asyncio.get_running_loop()
    really_start: Any = loop.subprocess_exec
    began: list[asyncio.SubprocessTransport] = []
    starting = 0

    async def start(factory: Any, name: str, *arguments: str, **options: Any) -> Any:
        nonlocal starting
        stands_in = name == made.program or name in made.also
        if not stands_in:
            # A test that goes wrong must not come to ask a real engine.
            assert Path(name).name not in ("docker", "docker.exe"), f"{name} is no stand-in"
        what = verb(list(arguments)) if stands_in else None
        if what in made.fails:
            raise OSError(8, "Exec format error")
        run = (sys.executable, str(FAKE)) if stands_in else (name,)
        starting += 1
        try:
            started = await really_start(factory, *run, *arguments, **options)
        finally:
            starting -= 1
        if stands_in:
            began.append(started[0])
        if what in made.held:
            made.holding.set()
            await made.go_on.wait()
        return started

    monkeypatch.setattr(loop, "subprocess_exec", start)
    providers: list[Docker] = []
    really_made: Any = Docker.__init__

    def noted(self: Docker, config: DockerConfig) -> None:
        really_made(self, config)
        providers.append(self)

    monkeypatch.setattr(Docker, "__init__", noted)
    yield made
    # Nothing may be under way when the event loop is closed, and a test that failed has not
    # come to close what it made. A provider that is left open goes on starting programs: its
    # look lets a container go once the session is over. A program whose start outlasted the
    # patience of its cancelled caller is ended when it is there, and nobody waits for that.
    # Python warns of a process that the loop did not see end, and here a warning is an
    # error. And Python before 3.13 does not come back from closing a loop in which a
    # program is still being started.
    made.go_on.set()
    try:
        stuck = [one for one in providers if not await closed(one, END_SECONDS)]
    finally:
        left = await unsettled(began, lambda: starting)
    assert not stuck, "a provider could not be closed in the time that the end of a test has"
    assert left is None, left


@pytest.fixture
def provider(engine: Engine) -> Docker:
    """A provider with the stand-in for its docker program. The engine closes it at the end."""
    return Docker(DockerConfig(program=engine.program))


@pytest.fixture
async def sessions(ctx: Context, tmp_path: Path) -> Sessions:
    await ctx.plugin(clavilux.session, {"root": tmp_path / "sessions"})
    return ctx.use(SESSIONS)


@pytest.fixture
def work(tmp_path: Path) -> Path:
    directory = Path(os.path.realpath(tmp_path)) / "work"
    directory.mkdir()
    return directory


@pytest.fixture
def session(ctx: Context, sessions: Sessions, work: Path) -> Session:
    return sessions.create(ctx, work)


async def ran(
    provider: Docker,
    session: Session,
    work: Path,
    code: str,
    *arguments: object,
    mode: Mode = "workspace-write",
    stdin: bytes | None = None,
    seconds: float = 30.0,
    expected: Strength = "none",
) -> Completed:
    """Run a small program of Python as a command of a session."""
    return await provider.run(
        python(code, *(str(argument) for argument in arguments)),
        session=session,
        mode=mode,
        cwd=work,
        stdin=stdin,
        timeout_seconds=seconds,
        overflow=None,
        max_overflow_bytes=1 << 20,
        expected=expected,
    )


async def until(what: Any, within: float = 20.0) -> None:
    """Wait until something is so."""
    deadline = time.monotonic() + within
    while not what():
        assert time.monotonic() < deadline, "it did not come to be"
        await asyncio.sleep(0.05)


async def begun(engine: Engine, before: int) -> int:
    """Wait until a command runs in a container, and return which process it is.

    The stand-in says so. A command that is stopped early may not live long
    enough to say it itself.
    """
    await until(lambda: len(engine.started()) > before)
    return engine.started()[before]


def quick(monkeypatch: pytest.MonkeyPatch, **seconds: float) -> None:
    """Make the provider look and give up sooner than it does for a person."""
    for name, value in seconds.items():
        monkeypatch.setattr(docker, f"_{name.upper()}_SECONDS", value)


# A container for a session


async def test_the_first_command_of_a_session_makes_a_container_and_runs_in_it(
    provider: Docker, engine: Engine, session: Session, work: Path
) -> None:
    done = await ran(provider, session, work, "import os; print(os.getcwd()); raise SystemExit(3)")

    assert (done.exit_code, done.timed_out, done.notes) == (3, False, ())
    assert Path(done.output.strip()).samefile(work)
    assert engine.verbs() == FIRST
    (name,) = engine.containers()
    assert re.fullmatch(r"clavilux-[0-9a-f]{12}", name)


async def test_the_next_command_of_the_session_runs_in_the_same_container(
    provider: Docker, engine: Engine, session: Session, work: Path
) -> None:
    await ran(provider, session, work, "print('one')")
    before = engine.containers()

    done = await ran(provider, session, work, "print('two')")

    assert done.output.strip() == "two"
    assert engine.verbs() == [*FIRST, "command", "stop"]
    assert engine.containers() == before


async def test_every_session_has_a_container_of_its_own(
    ctx: Context, provider: Docker, engine: Engine, sessions: Sessions, work: Path
) -> None:
    one, two = sessions.create(ctx, work), sessions.create(ctx, work)

    await ran(provider, one, work, "pass")
    await ran(provider, two, work, "pass")

    # The engine is asked once what it is, and a container is made for each.
    assert engine.verbs() == [*FIRST, "run", "usable", "command", "stop"]
    assert len(engine.containers()) == 2


async def test_two_sessions_of_one_name_in_two_directories_have_a_container_each(
    ctx: Context, provider: Docker, engine: Engine, sessions: Sessions, tmp_path: Path
) -> None:
    # A session is named within its working directory, so two directories may each have a
    # session of the same name. A program that serves several directories holds both.
    here, there = (Path(os.path.realpath(tmp_path)) / name for name in ("here", "there"))
    here.mkdir()
    there.mkdir()
    one = sessions.create(ctx, here, session_id="task")
    two = sessions.create(ctx, there, session_id="task")
    where = "import os; print(os.getcwd())"

    first = await ran(provider, one, here, where)
    second = await ran(provider, two, there, where)
    again = await ran(provider, one, here, where)

    assert Path(first.output.strip()).samefile(here)
    assert Path(second.output.strip()).samefile(there)
    assert Path(again.output.strip()).samefile(here)
    # Neither took the container of the other away.
    assert len(engine.containers()) == 2
    assert engine.verbs().count("run") == 2


async def test_a_container_is_given_the_directory_the_way_its_mode_says(
    provider: Docker, engine: Engine, session: Session, work: Path
) -> None:
    (work / ".git").mkdir()
    target = "/workspace" if WINDOWS else work.as_posix()

    await ran(provider, session, work, "pass")

    (started,) = engine.of("run")
    *given, probe = mounted(started)
    assert given == docker.mounts("workspace-write", work, target)
    assert probe.endswith(",target=/run/clavilux-probe,readonly,bind-recursive=disabled")
    (command,) = engine.of("command")
    assert command[command.index("--workdir") + 1] == target
    assert command[command.index("--user") + 1] == docker.user_of_commands(
        sys.platform, *vars(docker)["_me"]()
    )


@pytest.mark.parametrize("mode", ["read-only", "danger-full-access"])
async def test_a_session_whose_mode_has_changed_gets_another_container(
    provider: Docker, engine: Engine, session: Session, work: Path, mode: Mode
) -> None:
    (work / ".git").mkdir()
    target = "/workspace" if WINDOWS else work.as_posix()
    await ran(provider, session, work, "pass")
    ((old, keeper),) = engine.containers().items()

    done = await ran(provider, session, work, "print('there')", mode=mode)

    assert done.output.strip() == "there"
    # The old one is removed and seen to be gone before the new one is made.
    assert engine.verbs() == [*FIRST, "rm", "ps", "run", "usable", "command", "stop"]
    assert engine.of("rm")[0][-1] == old
    assert await gone(keeper)
    assert old not in engine.containers()
    assert mounted(engine.of("run")[1])[:-1] == docker.mounts(mode, work, target)


async def test_a_session_whose_directory_leads_elsewhere_later_runs_no_command(
    provider: Docker, engine: Engine, session: Session, work: Path, tmp_path: Path
) -> None:
    other = Path(os.path.realpath(tmp_path)) / "other"
    other.mkdir()
    await ran(provider, session, work, "pass")
    before = engine.verbs()

    with pytest.raises(SandboxUnavailableError) as refused:
        await ran(provider, session, other, "open('ran', 'w').close()")

    assert str(refused.value) == (
        f"the working directory of this session was {work} when its first command ran, and it "
        f"leads to {other} now. No command is run there. Tell the user that the session has "
        "to be started again"
    )
    assert engine.verbs() == before
    assert not (other / "ran").exists()
    # In the directory that it had, the session goes on.
    assert (await ran(provider, session, work, "print('on')")).output.strip() == "on"


async def test_a_name_that_is_made_to_lead_elsewhere_does_not_take_its_session_along(
    provider: Docker, ctx: Context, sessions: Sessions, tmp_path: Path
) -> None:
    # The file tools hold a session to the place where its directory was at first. So do
    # the commands.
    root = Path(os.path.realpath(tmp_path))
    (root / "mine").mkdir()
    (root / "private").mkdir()
    link_directory(root / "name", root / "mine")
    session = sessions.create(ctx, root / "name")
    await ran(provider, session, root / "name", "pass")
    unlink_directory(root / "name")
    link_directory(root / "name", root / "private")

    with pytest.raises(SandboxUnavailableError, match="has to be started again"):
        await ran(provider, session, root / "name", "open('ran', 'w').close()")

    assert not (root / "private" / "ran").exists()


@pytest.mark.parametrize("mode", ["workspace-write", "read-only"])
async def test_a_directory_put_in_the_place_of_the_working_directory_gets_a_container_of_its_own(
    provider: Docker, engine: Engine, session: Session, work: Path, mode: Mode
) -> None:
    await ran(provider, session, work, "pass", mode=mode)
    work.rename(work.parent / "moved")
    work.mkdir()
    (work / "new.txt").write_text("")

    done = await ran(
        provider, session, work, "import os; print(sorted(os.listdir('.')))", mode=mode
    )

    # A real container would go on showing the directory that was moved.
    assert done.output.strip() == "['new.txt']"
    assert engine.verbs().count("run") == 2
    assert len(engine.containers()) == 1


async def test_a_directory_that_went_away_costs_the_container_where_nothing_is_numbered(
    provider: Docker,
    engine: Engine,
    session: Session,
    work: Path,
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    # No numbers to tell one directory from another, and in this mode no shape either.
    # That the directory is gone is seen all the same.
    there = [True]

    def unnumbered(cwd: Path) -> None:
        if not there[0]:
            raise FileNotFoundError(errno.ENOENT, "it is gone")

    monkeypatch.setattr(docker, "_reached", unnumbered)
    await ran(provider, session, work, "pass", mode="read-only")
    there[0] = False

    with pytest.raises(SandboxUnavailableError, match="is not there"):
        await ran(provider, session, work, "pass", mode="read-only")

    assert engine.containers() == {}


async def test_a_directory_that_could_not_be_looked_through_costs_the_container(
    provider: Docker,
    engine: Engine,
    session: Session,
    work: Path,
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    # It is there, and what is protected in it could not be listed for a moment: whether
    # that is still what the container was made for is not known.
    await ran(provider, session, work, "pass")
    really_look = docker.shape
    failed: list[Path] = []

    def fails_once(cwd: Path) -> tuple[tuple[str, str], ...]:
        if not failed:
            failed.append(cwd)
            raise PermissionError(errno.EACCES, "this user may not list the directory")
        return really_look(cwd)

    monkeypatch.setattr(docker, "shape", fails_once)

    done = await ran(provider, session, work, "print('said')")

    assert (done.output.strip(), done.notes) == ("said", (PROTECTION_CHANGED,))
    assert engine.verbs() == [*FIRST, "rm", "ps", "run", "usable", "command", "stop"]


async def test_a_container_that_was_given_another_directory_runs_no_command(
    provider: Docker,
    engine: Engine,
    session: Session,
    work: Path,
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    # Another directory or a link was put in the place between the look and the mount.
    monkeypatch.setattr(docker, "_ASKS", True)
    engine.told(numbers="another")

    with pytest.raises(SandboxUnavailableError) as refused:
        await ran(provider, session, work, "open('ran', 'w').close()")

    assert str(refused.value) == (
        "the container was given another directory than the working directory of this "
        "session. Something put another directory or a link in its place while the container "
        "was made. No command is run in it"
    )
    assert engine.verbs() == ["info", "run", "usable", "rm", "ps"]
    assert engine.containers() == {}
    assert not (work / "ran").exists()


async def test_a_directory_with_the_same_number_on_another_device_is_another_directory(
    provider: Docker,
    engine: Engine,
    session: Session,
    work: Path,
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    monkeypatch.setattr(docker, "_ASKS", True)
    engine.told(numbers="another-device")

    with pytest.raises(SandboxUnavailableError, match="was given another directory"):
        await ran(provider, session, work, "pass")

    assert engine.containers() == {}


async def test_what_lies_over_a_protected_name_is_asked_about_like_the_directory(
    provider: Docker,
    engine: Engine,
    session: Session,
    work: Path,
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    monkeypatch.setattr(docker, "_ASKS", True)
    (work / ".git").mkdir()
    (work / ".clavilux").mkdir()

    done = await ran(provider, session, work, "print('held')", expected="full")

    assert done.output.strip() == "held"
    assert provider.strength(session) == "full"
    # Each by a name that no program can take for an option, in the order of the mounts.
    (asking,) = engine.of("usable")
    assert asking[-3:] == ["sh", "./.clavilux", "./.git"]


async def test_a_container_that_was_given_something_else_over_a_protected_name_runs_no_command(
    provider: Docker,
    engine: Engine,
    session: Session,
    work: Path,
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    # A link was put in the place of the directory between the look and the mount, and the
    # engine mounted what the link names: any directory of the machine, for commands to read.
    monkeypatch.setattr(docker, "_ASKS", True)
    (work / ".git").mkdir()
    engine.told(numbers="another-cover")

    with pytest.raises(SandboxUnavailableError) as refused:
        await ran(provider, session, work, "open('ran', 'w').close()")

    assert str(refused.value) == (
        "the container was not given what lies under a protected name in the working "
        "directory of this session. Something put a link or another directory in its place "
        "while the container was made. No command is run in it"
    )
    assert engine.verbs() == ["info", "run", "usable", "rm", "ps"]
    assert engine.containers() == {}
    assert not (work / "ran").exists()


async def test_what_cannot_be_numbered_under_a_protected_name_leaves_a_hold_in_part(
    provider: Docker,
    engine: Engine,
    session: Session,
    work: Path,
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    def numbered(place: Path) -> tuple[int, int] | None:
        return None

    monkeypatch.setattr(docker, "_ASKS", True)
    monkeypatch.setattr(docker, "_named", numbered)
    (work / ".git").mkdir()

    await ran(provider, session, work, "pass")

    assert provider.strength(session) == "partial"


async def test_what_is_protected_and_cannot_be_held_gets_no_container(
    provider: Docker,
    engine: Engine,
    session: Session,
    work: Path,
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    # Gone since the look, or not to be opened. What is not held could be anything by the
    # time it is mounted.
    def fails(place: Path) -> NoReturn:
        raise PermissionError(errno.EACCES, "it cannot be opened")

    (work / ".git").mkdir()
    monkeypatch.setattr(docker, "_pinned", fails)

    with pytest.raises(SandboxUnavailableError, match="was changed while a container was being"):
        await ran(provider, session, work, "pass")

    assert engine.verbs() == ["info"]
    # Nothing holds the directory after the attempt.
    work.rename(work.parent / "aside")


async def test_a_share_with_numbers_of_its_own_tells_nothing_of_the_directory(
    provider: Docker,
    engine: Engine,
    session: Session,
    work: Path,
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    # Every inode shifted alike, and devices of its own. That the two directories of the
    # token fit such a shift says nothing of the file system of the working directory.
    monkeypatch.setattr(docker, "_ASKS", True)
    engine.told(numbers="shifted")

    done = await ran(provider, session, work, "print('ran')")

    assert done.output.strip() == "ran"
    assert provider.strength(session) == "partial"
    with pytest.raises(SandboxUnavailableError) as refused:
        await ran(provider, session, work, "pass", expected="full")
    assert "a container cannot be asked which directory it was given" in str(refused.value)


@pytest.mark.parametrize("numbers", ["none", "unlike"])
async def test_a_container_that_cannot_be_asked_which_directory_it_was_given_holds_in_part(
    provider: Docker,
    engine: Engine,
    session: Session,
    work: Path,
    monkeypatch: pytest.MonkeyPatch,
    numbers: str,
) -> None:
    # An image without the program that says the numbers, or an engine that shows the files
    # by numbers of its own.
    monkeypatch.setattr(docker, "_ASKS", True)
    engine.told(numbers=numbers)

    done = await ran(provider, session, work, "print('ran')")

    assert done.output.strip() == "ran"
    assert provider.strength(session) == "partial"
    with pytest.raises(SandboxUnavailableError) as refused:
        await ran(provider, session, work, "pass", expected="full")
    assert "a container cannot be asked which directory it was given" in str(refused.value)


async def test_where_a_container_cannot_be_asked_nothing_more_is_looked_for(
    provider: Docker,
    engine: Engine,
    session: Session,
    work: Path,
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    # Its commands are asked about whatever lies in the directory, and a look costs time.
    looked: list[Path] = []

    def doubt(cwd: Path) -> str | None:
        looked.append(cwd)
        return "a door stands open"

    monkeypatch.setattr(docker, "_ASKS", True)
    monkeypatch.setattr(docker, "_doubt", doubt)
    engine.told(numbers="none")
    await ran(provider, session, work, "pass")

    with pytest.raises(SandboxUnavailableError, match="a container cannot be asked"):
        await ran(provider, session, work, "pass", expected="full")
    assert looked == []


async def test_where_a_directory_is_held_in_its_place_its_container_is_not_asked_about_it(
    provider: Docker,
    engine: Engine,
    session: Session,
    work: Path,
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    # Nothing was put in its place meanwhile, whatever a share makes of the numbers.
    monkeypatch.setattr(docker, "_ASKS", False)
    engine.told(numbers="another")

    done = await ran(provider, session, work, "print('held')", expected="full")

    assert done.output.strip() == "held"
    assert provider.strength(session) == "full"


async def test_whether_a_container_is_asked_is_a_matter_of_the_system(
    provider: Docker, engine: Engine, session: Session, work: Path
) -> None:
    engine.told(numbers="another")

    if WINDOWS:
        # This program holds the directory while a container is made, so nothing can be
        # put in its place, and what a share makes of the numbers does not matter.
        assert (await ran(provider, session, work, "print('held')")).output.strip() == "held"
    else:
        with pytest.raises(SandboxUnavailableError, match="was given another directory"):
            await ran(provider, session, work, "pass")


async def test_a_working_directory_that_is_reached_through_a_link_now_gets_no_container(
    provider: Docker,
    engine: Engine,
    session: Session,
    work: Path,
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    # A directory a moment ago, when its name was resolved, and a link since.
    def through_a_link(cwd: Path) -> NoReturn:
        raise OSError(errno.ELOOP, "a link lies on the way")

    monkeypatch.setattr(docker, "_reached", through_a_link)

    with pytest.raises(SandboxUnavailableError) as refused:
        await ran(provider, session, work, "pass")

    assert str(refused.value) == (
        f"the working directory {work} is no directory that can be reached without following "
        "a link. Something may have been put in its place. No container is made"
    )
    assert engine.verbs() == ["info"]


async def test_a_working_directory_that_cannot_be_looked_through_gets_no_container(
    provider: Docker,
    engine: Engine,
    session: Session,
    work: Path,
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    def fails(cwd: Path) -> NoReturn:
        raise PermissionError(13, "this user may not list the directory")

    monkeypatch.setattr(docker, "_led", fails)

    with pytest.raises(SandboxUnavailableError) as refused:
        await ran(provider, session, work, "pass")

    assert str(refused.value) == (
        f"the working directory {work} could not be looked at: this user may not list the directory"
    )
    assert engine.verbs() == ["info"]
    # Nothing is left of the attempt, and nothing holds the directory.
    work.rename(work.parent / "aside")


if WINDOWS:

    async def test_while_a_container_is_made_what_is_protected_in_its_directory_stays_in_place(
        provider: Docker, engine: Engine, session: Session, work: Path
    ) -> None:
        # What is mounted over a protected name is a source of its own. A link in its place
        # at the moment of the mount would give commands another directory to read.
        (work / ".git").mkdir()
        (work / ".clavilux").write_text("a file of that name\n", encoding="utf-8")
        engine.held.add("run")
        making = asyncio.ensure_future(ran(provider, session, work, "print('held')"))
        await engine.holding.wait()

        with pytest.raises(PermissionError):
            (work / ".git").rename(work / "aside")
        with pytest.raises(PermissionError):
            (work / ".clavilux").unlink()
        engine.go_on.set()

        assert (await making).output.strip() == "held"
        # Held for that long, and no longer.
        (work / ".git").rename(work / "aside")
        (work / ".clavilux").unlink()

    async def test_what_is_protected_and_was_changed_under_the_look_gets_no_container(
        provider: Docker,
        engine: Engine,
        session: Session,
        work: Path,
        monkeypatch: pytest.MonkeyPatch,
    ) -> None:
        # Between the look and the hold there is a moment. What is held is looked at once
        # more, and has to be what the first look found.
        (work / ".git").mkdir()
        really_look = vars(docker)["_led"]
        looks: list[Path] = []

        def changed_after_the_first(cwd: Path) -> Any:
            looks.append(cwd)
            if len(looks) == 2:
                (work / ".clavilux").mkdir()
            return really_look(cwd)

        monkeypatch.setattr(docker, "_led", changed_after_the_first)

        with pytest.raises(SandboxUnavailableError) as refused:
            await ran(provider, session, work, "pass")

        assert str(refused.value) == (
            f"what is protected in the working directory {work} was changed while a container "
            "was being made for it. No container is made"
        )
        assert engine.verbs() == ["info"]
        # Nothing is left of the attempt, and nothing holds what was held.
        (work / ".git").rename(work / "aside")

    async def test_while_a_container_is_made_nothing_can_be_put_in_the_place_of_its_directory(
        provider: Docker, engine: Engine, session: Session, work: Path
    ) -> None:
        engine.held.add("run")
        making = asyncio.ensure_future(ran(provider, session, work, "print('held')"))
        await engine.holding.wait()

        with pytest.raises(PermissionError):
            work.rename(work.parent / "aside")
        engine.go_on.set()

        assert (await making).output.strip() == "held"
        # Held for that long, and no longer.
        work.rename(work.parent / "aside")

    def test_what_is_held_under_a_name_is_what_lies_there_also_if_it_is_a_link(
        work: Path,
    ) -> None:
        # A link that was put in the place of a directory a moment ago stays where it is,
        # and the second look finds it. With what it names held in its place, the link
        # could be taken away again before that look.
        pinned: Any = vars(docker)["_pinned"]
        released: Any = vars(docker)["_released"]
        (work / "elsewhere").mkdir()
        link_directory(work / ".git", work / "elsewhere")

        hold = pinned(work / ".git")
        try:
            with pytest.raises(PermissionError):
                unlink_directory(work / ".git")
            # What the link names is not what is held.
            (work / "elsewhere").rename(work / "aside")
        finally:
            released(hold)
        unlink_directory(work / ".git")

    @pytest.mark.parametrize("how", [{"run": "no-image"}, {"usable": "nothing"}])
    async def test_a_directory_is_let_go_of_when_no_container_could_be_made(
        provider: Docker, engine: Engine, session: Session, work: Path, how: dict[str, object]
    ) -> None:
        engine.told(**how)

        with pytest.raises(SandboxUnavailableError):
            await ran(provider, session, work, "pass")

        work.rename(work.parent / "aside")


async def test_a_directory_that_is_named_through_a_link_is_the_same_directory(
    provider: Docker, engine: Engine, session: Session, work: Path
) -> None:
    await ran(provider, session, work, "pass")

    await ran(provider, session, work / "sub" / "..", "pass")

    assert engine.verbs().count("run") == 1


async def test_a_command_that_makes_a_protected_name_costs_the_container_and_says_so(
    provider: Docker, engine: Engine, session: Session, work: Path
) -> None:
    target = "/workspace" if WINDOWS else work.as_posix()

    made = await ran(provider, session, work, "import os; os.mkdir('.git'); print('made')")
    after = await ran(provider, session, work, "print('after')")

    assert made.output.strip() == "made"
    assert made.notes == (RESHAPED,)
    assert after.notes == (
        REPLACED.format(reason="a command changed what is protected in its directory"),
    )
    assert engine.verbs() == [*FIRST, "rm", "ps", "run", "usable", "command", "stop"]
    # In the new container what the command made cannot be written.
    assert mounted(engine.of("run")[1])[:-1] == docker.mounts("workspace-write", work, target)
    assert f"target={target}/.git,readonly" in mounted(engine.of("run")[1])[1]


async def test_a_protected_name_that_came_from_elsewhere_costs_the_container_before_a_command(
    provider: Docker, engine: Engine, session: Session, work: Path
) -> None:
    await ran(provider, session, work, "pass")

    (work / ".clavilux").mkdir()
    done = await ran(provider, session, work, "print('after')")

    # This command explains why it runs in a fresh container.
    assert (done.output.strip(), done.notes) == ("after", (PROTECTION_CHANGED,))
    assert engine.verbs() == [*FIRST, "rm", "ps", "run", "usable", "command", "stop"]


@pytest.mark.parametrize("mode", ["read-only", "danger-full-access"])
async def test_where_nothing_is_mounted_over_the_directory_a_protected_name_changes_nothing(
    provider: Docker, engine: Engine, session: Session, work: Path, mode: Mode
) -> None:
    await ran(provider, session, work, "pass", mode=mode)

    (work / ".git").mkdir()
    done = await ran(provider, session, work, "pass", mode=mode)

    assert done.notes == ()
    assert engine.verbs().count("run") == 1


async def test_a_command_does_not_make_containers_without_end(
    provider: Docker,
    engine: Engine,
    session: Session,
    work: Path,
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    # Something goes on changing what is protected in the directory.
    looks: list[int] = []

    def never_the_same(cwd: Path) -> tuple[tuple[str, str], ...]:
        looks.append(len(looks))
        return ((".git", f"link to somewhere else each time, {len(looks)}"),)

    monkeypatch.setattr(docker, "_seen", never_the_same)

    with pytest.raises(SandboxUnavailableError) as refused:
        await ran(provider, session, work, "open('ran', 'w').close()")

    assert str(refused.value) == (
        "3 containers in a row were of no use for this command. Of the last one: what is "
        "protected in its directory is not what it was"
    )
    assert engine.verbs().count("run") == 3
    assert engine.containers() == {}
    assert not (work / "ran").exists()


async def test_a_container_that_has_ended_is_replaced_for_the_next_command(
    provider: Docker, engine: Engine, session: Session, work: Path
) -> None:
    await ran(provider, session, work, "pass")
    ((old, keeper),) = engine.containers().items()
    end(keeper)
    assert await gone(keeper)
    # The loop hears of the end of a program a moment after the system knows of it.
    await asyncio.sleep(0.5)

    done = await ran(provider, session, work, "print('there')")

    assert done.output.strip() == "there"
    assert engine.verbs().count("run") == 2
    assert list(engine.containers()) != [old]


async def test_a_container_that_ends_under_a_command_is_told_with_the_result(
    provider: Docker, engine: Engine, session: Session, work: Path
) -> None:
    await ran(provider, session, work, "pass")
    (keeper,) = engine.containers().values()
    ends_it = (
        "import os, signal, sys, time\n"
        "os.kill(int(sys.argv[1]), signal.SIGTERM)\n"
        "time.sleep(1.0)\n"
        "print('went on')\n"
    )

    done = await ran(provider, session, work, ends_it, keeper)
    after = await ran(provider, session, work, "print('after')")

    assert done.notes == (ENDED + NEW_ONE,)
    assert after.output.strip() == "after"
    assert after.notes == (REPLACED.format(reason="it ended while a command ran"),)
    assert engine.verbs().count("run") == 2


async def test_a_container_that_is_lost_under_a_command_and_not_seen_to_go_is_told(
    engine: Engine, session: Session, work: Path, tmp_path: Path
) -> None:
    provider = Docker(DockerConfig(program=engine.program))
    await ran(provider, session, work, "pass")
    (name,) = engine.containers()
    before, word = len(engine.started()), tmp_path / "word"
    running = asyncio.ensure_future(ran(provider, session, work, WAITS_FOR_A_WORD, word))
    await begun(engine, before)
    engine.told(rm="fails", ps="stuck")

    await provider.close()
    word.touch()
    done = await running

    # The engine would not remove it and still lists it. That it ended is more than is known.
    assert done.notes == (UNSEEN.format(name=name) + NEW_ONE,)


# Letting containers go


async def test_closing_lets_every_container_go(
    ctx: Context, engine: Engine, sessions: Sessions, work: Path
) -> None:
    provider = Docker(DockerConfig(program=engine.program))
    for _ in range(2):
        await ran(provider, sessions.create(ctx, work), work, "pass")
    kept = engine.containers()
    probes = [Path(docker_fields(mounted(argv)[-1])["source"]) for argv in engine.of("run")]
    assert all(probe.is_dir() for probe in probes)

    await provider.close()

    assert engine.containers() == {}
    for keeper in kept.values():
        assert await gone(keeper)
    assert sorted(argv[-1] for argv in engine.of("rm")) == sorted(kept)
    assert not any(probe.exists() for probe in probes)


def docker_fields(mount: str) -> dict[str, str]:
    """Read one mount the way the engine does."""
    read: dict[str, str] = {}
    for field in next(csv.reader([mount])):
        key, _, value = field.partition("=")
        read[key] = value
    return read


async def test_a_provider_that_is_closed_runs_no_command(
    engine: Engine, session: Session, work: Path
) -> None:
    provider = Docker(DockerConfig(program=engine.program))
    await provider.close()

    with pytest.raises(SandboxUnavailableError, match="the sandbox is closed"):
        await ran(provider, session, work, "pass")

    assert engine.calls() == []


async def test_the_container_of_a_session_that_is_over_is_let_go(
    provider: Docker,
    engine: Engine,
    session: Session,
    work: Path,
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    quick(monkeypatch, look=0.05)
    await ran(provider, session, work, "pass")
    assert len(engine.containers()) == 1

    session.close()

    await until(lambda: engine.verbs() == [*FIRST, "rm", "ps"])
    assert engine.containers() == {}


async def test_a_container_in_which_no_command_ran_for_a_while_is_let_go(
    engine: Engine, session: Session, work: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    quick(monkeypatch, look=0.05)
    provider = Docker(DockerConfig(program=engine.program, idle_seconds=0.3))
    await ran(provider, session, work, "pass")

    await until(lambda: engine.containers() == {})
    done = await ran(provider, session, work, "print('again')")

    assert done.output.strip() == "again"
    assert engine.verbs().count("run") == 2
    await provider.close()


async def test_a_container_in_which_commands_go_on_running_is_kept(
    engine: Engine, session: Session, work: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    now = 0.0
    reads = 0

    def monotonic() -> float:
        nonlocal reads
        reads += 1
        return now

    # The provider's monotonic clock advances here. Process cleanup and the event loop keep
    # their real clocks, however long the runner takes to finish a command.
    monkeypatch.setattr(docker, "time", SimpleNamespace(monotonic=monotonic))
    quick(monkeypatch, look=0.05)
    provider = Docker(DockerConfig(program=engine.program, idle_seconds=1.5))

    for _ in range(4):
        await ran(provider, session, work, "pass")
        now += 0.6
        before = reads
        # No command is running: the next clock read is the background idle check. Wait for
        # it, so keeping the container cannot pass just because that task never got to run.
        await until(lambda before=before: reads > before)

    # Longer than a container may be idle has gone by, but never without a command.
    assert engine.verbs().count("run") == 1
    await provider.close()


async def test_a_container_is_not_let_go_while_a_command_runs_in_it(
    engine: Engine, session: Session, work: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    quick(monkeypatch, look=0.05)
    provider = Docker(DockerConfig(program=engine.program, idle_seconds=0.2))
    await ran(provider, session, work, "pass")

    done = await ran(provider, session, work, "import time; time.sleep(1.5); print('done')")

    assert (done.output.strip(), done.exit_code, done.notes) == ("done", 0, ())
    assert engine.verbs() == [*FIRST, "command", "stop"]
    await provider.close()


async def test_a_container_that_ended_by_itself_is_cleared_away(
    provider: Docker,
    engine: Engine,
    session: Session,
    work: Path,
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    quick(monkeypatch, look=0.05)
    await ran(provider, session, work, "pass")
    (keeper,) = engine.containers().values()

    end(keeper)

    await until(lambda: "ps" in engine.verbs())
    assert engine.verbs() == [*FIRST, "rm", "ps"]


async def test_closing_lets_the_containers_go_whatever_became_of_the_look(
    engine: Engine, session: Session, work: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    quick(monkeypatch, look=0.05)
    provider = Docker(DockerConfig(program=engine.program))
    await ran(provider, session, work, "pass")
    kept: Any = provider

    async def fails(container: object, why: str) -> None:
        raise RuntimeError("the look fell over")

    kept._let_go = fails
    session.close()
    await asyncio.sleep(0.5)
    del kept._let_go

    await provider.close()

    assert engine.containers() == {}
    assert engine.verbs() == [*FIRST, "rm", "ps"]


async def test_a_container_that_is_being_made_when_the_provider_is_closed_is_let_go(
    engine: Engine, session: Session, work: Path
) -> None:
    engine.held.add("run")
    provider = Docker(DockerConfig(program=engine.program))
    asked = asyncio.ensure_future(ran(provider, session, work, "print('never')"))
    await engine.holding.wait()

    closing = asyncio.ensure_future(provider.close())
    await asyncio.sleep(0.2)
    waits = not closing.done()
    engine.go_on.set()
    await closing

    assert waits
    with pytest.raises(SandboxUnavailableError, match="the sandbox is closed"):
        await asked
    assert engine.containers() == {}
    assert engine.verbs()[-2:] == ["rm", "ps"]


async def test_a_container_that_the_engine_will_not_remove_is_told_to_the_user(
    engine: Engine, session: Session, work: Path, caplog: pytest.LogCaptureFixture
) -> None:
    provider = Docker(DockerConfig(program=engine.program))
    await ran(provider, session, work, "pass")
    (name,) = engine.containers()
    engine.told(rm="fails", ps="stuck")

    with caplog.at_level(logging.WARNING, logger="clavilux.sandbox.docker"):
        await provider.close()

    assert caplog.messages == [
        f"the container {name} may still be there. Remove it with: docker rm -f {name}"
    ]


async def test_a_container_that_is_gone_is_let_go_without_a_word(
    engine: Engine, session: Session, work: Path, caplog: pytest.LogCaptureFixture
) -> None:
    provider = Docker(DockerConfig(program=engine.program))
    await ran(provider, session, work, "pass")

    with caplog.at_level(logging.WARNING, logger="clavilux.sandbox.docker"):
        await provider.close()

    assert caplog.messages == []


async def test_an_engine_that_no_longer_answers_may_still_run_a_container(
    engine: Engine, session: Session, work: Path, caplog: pytest.LogCaptureFixture
) -> None:
    # An engine can be set up so that its containers go on when it is down. That it does
    # not answer says nothing of them.
    provider = Docker(DockerConfig(program=engine.program))
    await ran(provider, session, work, "pass")
    (name,) = engine.containers()
    engine.told(engine="down")

    with caplog.at_level(logging.WARNING, logger="clavilux.sandbox.docker"):
        await provider.close()

    assert caplog.messages == [
        f"the container {name} may still be there. Remove it with: docker rm -f {name}"
    ]


async def test_a_container_that_never_came_to_be_is_not_warned_of(
    engine: Engine, session: Session, work: Path, caplog: pytest.LogCaptureFixture
) -> None:
    # The engine has no such image, and cannot be asked about the container afterwards either.
    engine.told(run="no-image", ps="fails")
    provider = Docker(DockerConfig(program=engine.program))

    with (
        caplog.at_level(logging.WARNING, logger="clavilux.sandbox.docker"),
        pytest.raises(SandboxUnavailableError, match="is not on this machine"),
    ):
        await ran(provider, session, work, "pass")

    assert caplog.messages == []


async def test_a_container_that_no_engine_was_there_to_make_is_not_warned_of(
    engine: Engine, session: Session, work: Path, caplog: pytest.LogCaptureFixture
) -> None:
    provider = Docker(DockerConfig(program=engine.program))
    await ran(provider, session, work, "pass")
    (made,) = engine.containers()
    # The engine answered once, and is gone when the session needs another container.
    engine.told(engine="down")

    with (
        caplog.at_level(logging.WARNING, logger="clavilux.sandbox.docker"),
        pytest.raises(SandboxUnavailableError, match="the Docker engine does not answer"),
    ):
        await ran(provider, session, work, "pass", mode="read-only")

    # Of the one that was made nobody can say whether it is gone. The other never was.
    assert caplog.messages == [
        f"the container {made} may still be there. Remove it with: docker rm -f {made}"
    ]
    assert engine.verbs().count("run") == 2


@pytest.mark.parametrize("how", ["lost", "breaks"])
async def test_a_container_that_ended_without_a_word_may_be_there_where_nobody_can_look(
    engine: Engine, session: Session, work: Path, caplog: pytest.LogCaptureFixture, how: str
) -> None:
    # A silence does not tell whether a container came to be: the engine may have made one
    # and been lost before a word of it arrived.
    engine.told(run=how, ps="fails")
    provider = Docker(DockerConfig(program=engine.program))

    with (
        caplog.at_level(logging.WARNING, logger="clavilux.sandbox.docker"),
        pytest.raises(SandboxUnavailableError, match="Docker could not start a container"),
    ):
        await ran(provider, session, work, "pass")

    (asked,) = engine.of("run")
    name = asked[asked.index("--name") + 1]
    assert caplog.messages == [
        f"the container {name} may still be there. Remove it with: docker rm -f {name}"
    ]


@pytest.mark.parametrize(
    ("how", "said"),
    [
        ("breaks", "out of sorts"),
        # What the program wrote says that no container was made. The engine lists one of
        # that name all the same, and a look that worked counts for more than those words.
        ("no-image", "is not on this machine"),
    ],
)
async def test_a_container_that_is_seen_although_it_never_spoke_is_warned_of(
    engine: Engine,
    session: Session,
    work: Path,
    caplog: pytest.LogCaptureFixture,
    how: str,
    said: str,
) -> None:
    engine.told(run=how, ps="stuck")
    provider = Docker(DockerConfig(program=engine.program))

    with (
        caplog.at_level(logging.WARNING, logger="clavilux.sandbox.docker"),
        pytest.raises(SandboxUnavailableError, match=said),
    ):
        await ran(provider, session, work, "pass")

    assert len(caplog.messages) == 1
    assert "may still be there" in caplog.messages[0]


async def test_what_could_not_be_stopped_in_a_container_that_cannot_be_seen_to_go_is_told(
    provider: Docker, engine: Engine, session: Session, work: Path
) -> None:
    await ran(provider, session, work, "pass")
    (name,) = engine.containers()
    engine.told(stop="left", ps="fails")

    done = await ran(provider, session, work, "print('said')")

    # Something may go on running on this machine, and only the user can end it.
    assert done.notes == (STILL.format(name=name) + NEW_ONE,)


async def test_closing_waits_for_a_container_that_is_being_let_go(
    engine: Engine, session: Session, work: Path
) -> None:
    provider = Docker(DockerConfig(program=engine.program))
    await ran(provider, session, work, "pass")
    engine.told(stop="left", rm="slow")
    running = asyncio.ensure_future(ran(provider, session, work, "print('said')"))
    await until(lambda: "rm" in engine.verbs())

    await provider.close()

    # Whoever closes may end the program next. Nothing is to be half removed then.
    assert engine.verbs()[-2:] == ["rm", "ps"]
    assert engine.containers() == {}
    assert (await running).notes == (LEFT + NEW_ONE,)


async def test_a_closing_that_is_cut_short_leaves_what_a_command_was_letting_go_to_its_end(
    engine: Engine, session: Session, work: Path
) -> None:
    provider = Docker(DockerConfig(program=engine.program))
    await ran(provider, session, work, "pass")
    engine.told(stop="left", rm="slow")
    running = asyncio.ensure_future(ran(provider, session, work, "print('said')"))
    await until(lambda: "rm" in engine.verbs())
    closing = asyncio.ensure_future(provider.close())
    # The container is off the books already. The closing waits for its removal alone.
    await asyncio.sleep(0.2)
    assert not closing.done()

    closing.cancel()
    with pytest.raises(asyncio.CancelledError):
        await closing

    # The command was not cancelled by anybody, and it hears how its container went.
    assert (await running).notes == (LEFT + NEW_ONE,)
    assert engine.containers() == {}
    assert engine.verbs()[-2:] == ["rm", "ps"]
    await provider.close()


async def test_a_closing_that_is_cut_short_leaves_a_container_that_is_being_made_to_be_made(
    engine: Engine, session: Session, work: Path
) -> None:
    engine.held.add("run")
    provider = Docker(DockerConfig(program=engine.program))
    asked = asyncio.ensure_future(ran(provider, session, work, "print('never')"))
    await engine.holding.wait()
    closing = asyncio.ensure_future(provider.close())
    await asyncio.sleep(0.2)

    closing.cancel()
    with pytest.raises(asyncio.CancelledError):
        await closing
    engine.go_on.set()

    # The start was not cut short with the closing: a container that nobody knows of would
    # be left. It is made, and the one who asked for it hears that the sandbox is closed.
    with pytest.raises(SandboxUnavailableError, match="the sandbox is closed"):
        await asked
    await provider.close()
    assert engine.containers() == {}
    assert engine.verbs()[-2:] == ["rm", "ps"]


async def test_closing_again_waits_for_what_a_closing_that_was_cut_short_began(
    engine: Engine, session: Session, work: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    quick(monkeypatch, keeper=30.0)
    engine.told(run="stays")
    provider = Docker(DockerConfig(program=engine.program))
    await ran(provider, session, work, "pass")
    engine.told(run="stays", rm="slow")
    closing = asyncio.ensure_future(provider.close())
    await until(lambda: "rm" in engine.verbs())

    closing.cancel()
    with pytest.raises(asyncio.CancelledError):
        await closing
    await provider.close()

    assert engine.containers() == {}
    assert engine.verbs()[-2:] == ["rm", "ps"]


async def test_a_container_that_is_being_let_go_under_a_command_is_said_to_have_ended(
    engine: Engine, session: Session, work: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    # What keeps it is still there when the command comes back: the engine will not
    # remove it, and it does not end by itself. Let go it is all the same.
    quick(monkeypatch, keeper=3.0)
    engine.told(run="stays")
    provider = Docker(DockerConfig(program=engine.program))
    await ran(provider, session, work, "pass")
    before = len(engine.started())
    engine.told(run="stays", rm="fails")
    running = asyncio.ensure_future(ran(provider, session, work, "import time; time.sleep(1.5)"))
    await begun(engine, before)

    closing = asyncio.ensure_future(provider.close())
    done = await asyncio.wait_for(running, timeout=30)
    await closing

    assert done.notes == (ENDED + NEW_ONE,)
    assert engine.verbs().count("rm") == 1


async def test_an_engine_that_cannot_say_whether_a_container_is_gone_leaves_it_in_doubt(
    engine: Engine, session: Session, work: Path, caplog: pytest.LogCaptureFixture
) -> None:
    provider = Docker(DockerConfig(program=engine.program))
    await ran(provider, session, work, "pass")
    (name,) = engine.containers()
    engine.told(ps="fails")

    with caplog.at_level(logging.WARNING, logger="clavilux.sandbox.docker"):
        await provider.close()

    assert caplog.messages == [
        f"the container {name} may still be there. Remove it with: docker rm -f {name}"
    ]


async def test_closing_while_a_command_runs_ends_the_command_with_its_container(
    engine: Engine, session: Session, work: Path
) -> None:
    provider = Docker(DockerConfig(program=engine.program))
    running = asyncio.ensure_future(ran(provider, session, work, STAYS))
    command = await begun(engine, 0)

    await provider.close()
    done = await asyncio.wait_for(running, timeout=30)

    assert done.notes == (ENDED + NEW_ONE,)
    assert await gone(command)
    assert engine.containers() == {}
    # The container was let go once, by whoever closed.
    assert engine.verbs().count("rm") == 1


async def test_what_keeps_a_container_is_ended_if_it_does_not_end_by_itself(
    engine: Engine, session: Session, work: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    quick(monkeypatch, keeper=0.5)
    engine.told(run="stays")
    provider = Docker(DockerConfig(program=engine.program))
    await ran(provider, session, work, "pass")
    (keeper,) = engine.containers().values()
    engine.told(run="stays", rm="fails")

    await provider.close()

    assert await gone(keeper)


async def test_a_program_that_cannot_be_started_when_a_container_is_let_go_is_no_failure(
    engine: Engine, session: Session, work: Path, caplog: pytest.LogCaptureFixture
) -> None:
    provider = Docker(DockerConfig(program=engine.program))
    await ran(provider, session, work, "pass")
    (keeper,) = engine.containers().values()
    engine.fails.add("rm")

    with caplog.at_level(logging.WARNING, logger="clavilux.sandbox.docker"):
        await provider.close()

    # Its input is closed all the same, which ends it. Whether the engine still has it
    # could not be asked, so the user is told.
    assert await gone(keeper)
    assert len(caplog.messages) == 1
    assert "may still be there" in caplog.messages[0]


# No container


@pytest.mark.parametrize(
    ("how", "why", "asked"),
    [
        (
            {"engine": "down"},
            "the Docker engine does not answer. Start Docker Desktop, or the service of Docker, "
            "and run the command again",
            ["info"],
        ),
        (
            {"info": '{"version":"29.8.2","system":"x","security":["name=rootless"],"os":"linux"}'},
            "the Docker engine maps the users of a container to other users of this machine "
            "(rootless), and this sandbox does not work with such an engine",
            ["info"],
        ),
        (
            {"info": "Client: Podman Engine"},
            "the Docker engine did not say what it is, so it is not known whether it holds a "
            "command",
            ["info"],
        ),
        (
            {"info": "template: :1:12: can't evaluate field ServerVersion", "info_exit": 1},
            "docker info failed: template: :1:12: can't evaluate field ServerVersion",
            ["info"],
        ),
        (
            # Even a valid reply is rejected when the engine exits unsuccessfully.
            {"info_exit": 1},
            'docker info failed: {"version":"29.8.2","system":"Docker Desktop",'
            '"security":["name=seccomp,profile=builtin","name=cgroupns"],"os":"linux"}',
            ["info"],
        ),
        (
            {"run": "no-image"},
            "the image python:3.12 is not on this machine, and no image is fetched for a "
            "command. Fetch it with: docker pull python:3.12",
            ["info", "run", "rm", "ps"],
        ),
        (
            {"run": "missing"},
            "the image python:3.12 has no bash, and commands are run with bash. Name an image "
            "that has it in the config of the sandbox",
            ["info", "run", "rm", "ps"],
        ),
        (
            {"run": "another-token"},
            "the Docker engine does not see the files of this machine, so it cannot give a "
            "container the working directory. It may run on another machine, or the directory "
            "of temporary files is not shared with it",
            ["info", "run", "rm", "ps"],
        ),
        (
            {"run": "breaks"},
            "Docker could not start a container: docker: Error response from daemon: the "
            "engine is out of sorts",
            ["info", "run", "rm", "ps"],
        ),
        (
            {"run": "odd"},
            "Docker could not start a container: hello",
            ["info", "run", "rm", "ps"],
        ),
        (
            {"run": "endless"},
            "Docker could not start a container: it wrote a line without end where it was to "
            "say that it is ready",
            ["info", "run", "rm", "ps"],
        ),
        (
            {"usable": "readable"},
            "who cannot write the working directory there, although this program can. Either "
            "the engine maps users in a way that this sandbox does not work with, or this "
            "program has the directory through one of its further groups, which commands in "
            "a container do not have",
            ["info", "run", "usable", "rm", "ps"],
        ),
        (
            {"usable": ""},
            "who cannot read the working directory there. Either the engine maps users in a "
            "way that this sandbox does not work with, or this program has the directory "
            "through one of its further groups, which commands in a container do not have",
            ["info", "run", "usable", "rm", "ps"],
        ),
        (
            # The look failed, whatever it wrote before it did.
            {"usable": "writable", "usable_exit": 1},
            "who cannot read the working directory there. Either the engine maps users in a "
            "way that this sandbox does not work with",
            ["info", "run", "usable", "rm", "ps"],
        ),
    ],
)
async def test_without_a_container_that_holds_it_a_command_is_not_run(
    provider: Docker,
    engine: Engine,
    session: Session,
    work: Path,
    how: dict[str, object],
    why: str,
    asked: list[str],
) -> None:
    engine.told(**how)
    ran_it = work / "ran"

    with pytest.raises(SandboxUnavailableError) as refused:
        await ran(provider, session, work, "open('ran', 'w').close()")

    assert why in str(refused.value)
    assert engine.verbs() == asked
    # Nothing ran, on this machine or anywhere, and nothing is left of the attempt.
    assert not ran_it.exists()
    assert engine.containers() == {}


async def test_a_directory_that_was_to_be_read_only_and_can_be_written_holds_nothing(
    provider: Docker, engine: Engine, session: Session, work: Path
) -> None:
    engine.told(usable="writable")

    with pytest.raises(SandboxUnavailableError, match="was to be read-only in the container"):
        await ran(provider, session, work, "pass", mode="read-only")

    assert engine.verbs() == ["info", "run", "usable", "rm", "ps"]
    assert engine.containers() == {}


async def test_a_container_that_does_not_come_up_in_time_is_given_up(
    engine: Engine, session: Session, work: Path
) -> None:
    engine.told(run="silent")
    provider = Docker(DockerConfig(program=engine.program, start_timeout_seconds=1.5))

    with pytest.raises(SandboxUnavailableError) as refused:
        await ran(provider, session, work, "pass")

    assert str(refused.value) == "the container did not come up within 1.5 seconds"
    assert engine.verbs() == ["info", "run", "rm", "ps"]
    assert engine.containers() == {}
    await provider.close()


async def test_a_working_directory_that_is_not_there_is_not_made_by_the_engine(
    provider: Docker, engine: Engine, session: Session, work: Path
) -> None:
    with pytest.raises(SandboxUnavailableError) as refused:
        await ran(provider, session, work / "gone", "pass")

    assert str(refused.value) == f"the working directory {work / 'gone'} is not there"
    assert engine.verbs() == ["info"]
    assert not (work / "gone").exists()


async def test_the_program_that_the_config_names_has_to_be_there(
    engine: Engine, session: Session, work: Path, tmp_path: Path
) -> None:
    named = str(tmp_path / "nowhere" / "docker")
    provider = Docker(DockerConfig(program=named))

    with pytest.raises(SandboxUnavailableError) as refused:
        await ran(provider, session, work, "pass")

    assert str(refused.value) == f"the docker program that the config names, {named}, is not there"
    assert engine.calls() == []


async def test_a_program_of_the_config_that_lies_in_the_working_directory_is_not_run(
    engine: Engine, session: Session, work: Path
) -> None:
    # Named by the user, and still a file that a command in the container could replace.
    (work / "bin").mkdir()
    planted = work / "bin" / Path(engine.program).name
    planted.write_bytes(b"")
    planted.chmod(0o755)
    provider = Docker(DockerConfig(program=str(planted)))

    with pytest.raises(SandboxUnavailableError) as refused:
        await ran(provider, session, work, "pass")

    assert str(refused.value) == (
        f"the docker program that the config names, {planted}, lies in the working directory, "
        "or a link on the way to it does. A command could put another program there, so it "
        "is not run"
    )
    assert engine.calls() == []


async def test_a_program_of_the_config_that_a_link_in_the_working_directory_leads_to_is_not_run(
    engine: Engine, session: Session, work: Path
) -> None:
    link_directory(work / "tools", Path(engine.program).parent)
    named = work / "tools" / Path(engine.program).name
    provider = Docker(DockerConfig(program=str(named)))

    with pytest.raises(SandboxUnavailableError, match="lies in the working directory"):
        await ran(provider, session, work, "pass")

    assert engine.calls() == []


def search_with(*first: Path) -> str:
    """A search path that begins with some directories, before all that is there already.

    Nothing is taken out of it. The docker program of this machine may lie in a directory
    that holds half the system, as it does on a machine of the CI. No test gets to run
    that program: the ``engine`` of these tests sees to it.
    """
    return os.pathsep.join([*(str(entry) for entry in first), os.environ["PATH"]])


def planted_in(directory: Path, engine: Engine) -> Path:
    """Put a file with the name of the docker program into a directory."""
    directory.mkdir(parents=True, exist_ok=True)
    planted = directory / Path(engine.program).name
    planted.write_bytes(b"")
    planted.chmod(0o755)
    return planted


async def test_the_program_that_was_found_serves_every_session_that_comes_later(
    engine: Engine,
    ctx: Context,
    sessions: Sessions,
    session: Session,
    work: Path,
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    # A command in a container can write the working directory of its session. If the
    # search path leads there, what the command puts there must not become the program
    # that the next session is run with.
    here = Path(engine.program).parent
    monkeypatch.setenv("PATH", search_with(work / "bin", here))
    provider = Docker(DockerConfig())
    await ran(provider, session, work, "pass")
    planted_in(work / "bin", engine)
    elsewhere = Path(os.path.realpath(tmp_path)) / "elsewhere"
    elsewhere.mkdir()

    done = await ran(provider, sessions.create(ctx, elsewhere), elsewhere, "print('held')")

    assert done.output.strip() == "held"
    assert len(engine.containers()) == 2
    await provider.close()


async def test_a_session_whose_directory_holds_the_program_that_was_found_gets_no_container(
    engine: Engine,
    ctx: Context,
    sessions: Sessions,
    session: Session,
    work: Path,
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    # Its commands could write the program that the containers of every session are asked
    # with. Looking for another one would leave those where they are.
    here = Path(os.path.realpath(Path(engine.program).parent))
    monkeypatch.setenv("PATH", search_with(Path(engine.program).parent))
    provider = Docker(DockerConfig())
    await ran(provider, session, work, "pass")
    before = engine.verbs()

    with pytest.raises(SandboxUnavailableError) as refused:
        await ran(provider, sessions.create(ctx, here), here, "pass")

    assert str(refused.value) == (
        f"the docker program that was found on the search path, {engine.program}, lies in the "
        "working directory, or a link on the way to it does. A command could put another "
        "program there, so it is not run"
    )
    assert engine.verbs() == before
    assert (await ran(provider, session, work, "print('on')")).output.strip() == "on"
    await provider.close()


async def test_two_sessions_that_start_at_once_are_run_with_one_program(
    engine: Engine,
    ctx: Context,
    sessions: Sessions,
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    # Each directory holds a program, and each session would take the one of the other:
    # then the commands of each could write what the other is run with.
    root = Path(os.path.realpath(tmp_path))
    one, other = root / "one", root / "other"
    engine.also = {str(planted_in(one / "bin", engine)), str(planted_in(other / "bin", engine))}
    monkeypatch.setenv("PATH", search_with(one / "bin", other / "bin"))
    provider = Docker(DockerConfig())

    outcomes = await asyncio.gather(
        ran(provider, sessions.create(ctx, one), one, "print('held')"),
        ran(provider, sessions.create(ctx, other), other, "print('held')"),
        return_exceptions=True,
    )

    refused = [outcome for outcome in outcomes if isinstance(outcome, SandboxUnavailableError)]
    held = [outcome for outcome in outcomes if isinstance(outcome, Completed)]
    assert len(refused) == 1
    assert len(held) == 1
    assert "lies in the working directory" in str(refused[0])
    assert held[0].output.strip() == "held"
    assert engine.verbs().count("run") == 1
    await provider.close()


async def test_a_program_that_was_found_and_is_there_no_more_is_said_to_be_gone(
    engine: Engine,
    ctx: Context,
    sessions: Sessions,
    session: Session,
    work: Path,
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    monkeypatch.setenv("PATH", search_with(Path(engine.program).parent))
    provider = Docker(DockerConfig())
    await ran(provider, session, work, "pass")
    Path(engine.program).unlink()
    elsewhere = Path(os.path.realpath(tmp_path)) / "elsewhere"
    elsewhere.mkdir()

    with pytest.raises(SandboxUnavailableError) as refused:
        await ran(provider, sessions.create(ctx, elsewhere), elsewhere, "pass")

    assert str(refused.value) == (
        f"the docker program that was found on the search path, {engine.program}, is not there"
    )
    await provider.close()


async def test_without_a_name_in_the_config_the_program_is_found_on_the_search_path(
    engine: Engine, session: Session, work: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    # In front of what is there: the stand-in looks for programs of the system itself.
    here = str(Path(engine.program).parent)
    monkeypatch.setenv("PATH", os.pathsep.join([here, os.environ["PATH"]]))
    provider = Docker(DockerConfig())

    done = await ran(provider, session, work, "print('found')")

    assert done.output.strip() == "found"
    await provider.close()


async def test_a_program_in_the_working_directory_is_not_run(
    engine: Engine, session: Session, work: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    # A repository may bring a program of that name, and its directory may be on the path.
    (work / "bin").mkdir()
    planted = work / "bin" / Path(engine.program).name
    planted.write_bytes(b"")
    planted.chmod(0o755)
    monkeypatch.setenv("PATH", str(work / "bin"))
    provider = Docker(DockerConfig())

    with pytest.raises(SandboxUnavailableError) as refused:
        await ran(provider, session, work, "pass")

    assert str(refused.value) == (
        "no docker program was found on the search path. Install Docker, or name the program "
        "in the config of the sandbox. A program that lies in the working directory is not "
        "taken"
    )
    assert engine.calls() == []


async def test_a_program_in_the_directory_that_this_program_was_started_in_is_not_run(
    engine: Engine, session: Session, work: Path, tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    started = tmp_path / "started"
    (started / "bin").mkdir(parents=True)
    planted = started / "bin" / Path(engine.program).name
    planted.write_bytes(b"")
    planted.chmod(0o755)
    monkeypatch.chdir(started)
    monkeypatch.setenv("PATH", str(started / "bin"))
    provider = Docker(DockerConfig())

    with pytest.raises(SandboxUnavailableError, match="no docker program was found"):
        await ran(provider, session, work, "pass")

    assert engine.calls() == []


if sys.platform != "win32":

    async def test_a_directory_that_this_program_cannot_write_either_is_no_fault_of_the_engine(
        provider: Docker, engine: Engine, session: Session, work: Path
    ) -> None:
        engine.told(usable="readable")
        work.chmod(0o555)
        try:
            done = await ran(provider, session, work, "print('read')")
        finally:
            work.chmod(0o755)

        assert done.output.strip() == "read"


@pytest.mark.parametrize(
    ("call", "asked"), [("info", []), ("run", ["info"]), ("usable", ["info", "run", "rm", "ps"])]
)
async def test_a_program_that_cannot_be_started_makes_no_container(
    provider: Docker, engine: Engine, session: Session, work: Path, call: str, asked: list[str]
) -> None:
    engine.fails.add(call)

    with pytest.raises(SandboxUnavailableError, match="could not be started"):
        await ran(provider, session, work, "pass")

    assert engine.verbs() == asked
    assert engine.containers() == {}


async def test_an_engine_that_was_refused_is_refused_again(
    provider: Docker, engine: Engine, session: Session, work: Path
) -> None:
    engine.told(info='{"version":"29.8.2","system":"x","security":["name=rootless"],"os":"linux"}')

    for _ in range(2):
        with pytest.raises(SandboxUnavailableError, match="rootless"):
            await ran(provider, session, work, "open('ran', 'w').close()")

    # It is not taken for known because it was asked once.
    assert engine.verbs() == ["info", "info"]
    assert not (work / "ran").exists()


async def test_after_a_failure_the_next_command_tries_again(
    provider: Docker, engine: Engine, session: Session, work: Path
) -> None:
    engine.told(engine="down")
    with pytest.raises(SandboxUnavailableError):
        await ran(provider, session, work, "pass")
    engine.told()

    done = await ran(provider, session, work, "print('up')")

    assert done.output.strip() == "up"
    assert engine.verbs() == ["info", *FIRST]


# Whether a command could run


async def test_a_provider_that_could_run_a_command_says_what_its_engine_is(
    engine: Engine, work: Path
) -> None:
    provider = Docker(DockerConfig(program=engine.program, image="debian:bookworm-slim"))

    told = await provider.ready(work)

    assert told == docker.Engine("29.8.2", "Docker Desktop")
    assert engine.calls() == [
        docker.asked(engine.program)[1:],
        ["image", "inspect", "--format", "{{.Id}}", "debian:bookworm-slim"],
    ]
    assert engine.containers() == {}


@pytest.mark.parametrize(
    ("how", "why", "asked"),
    [
        (
            {"engine": "down"},
            "the Docker engine does not answer. Start Docker Desktop, or the service of Docker, "
            "and run the command again",
            ["info"],
        ),
        (
            {"info": '{"version":"24.0.7","system":"x","security":null,"os":"linux"}'},
            "the Docker engine is version 24.0.7, and version 25 or newer is needed",
            ["info"],
        ),
        (
            {"image": "missing"},
            "the image python:3.12 is not on this machine, and no image is fetched for a "
            "command. Fetch it with: docker pull python:3.12",
            ["info", "image"],
        ),
        (
            # The engine went away after it said what it is.
            {"image": "down"},
            "the Docker engine does not answer. Start Docker Desktop, or the service of Docker, "
            "and run the command again",
            ["info", "image"],
        ),
        (
            {"image": "breaks"},
            "the Docker engine could not say whether it has the image python:3.12: Error "
            "response from daemon: the engine is out of sorts",
            ["info", "image"],
        ),
        (
            {"image": "silent"},
            "the Docker engine could not say whether it has the image python:3.12: it did not "
            "say why",
            ["info", "image"],
        ),
    ],
)
async def test_what_would_keep_a_command_from_running_is_said_in_its_words(
    provider: Docker,
    engine: Engine,
    work: Path,
    how: dict[str, Any],
    why: str,
    asked: list[str],
) -> None:
    engine.told(**how)

    with pytest.raises(SandboxUnavailableError) as refused:
        await provider.ready(work)

    assert str(refused.value) == why
    assert engine.verbs() == asked
    assert engine.containers() == {}


async def test_a_provider_without_a_program_could_run_no_command(
    engine: Engine, work: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    monkeypatch.setenv("PATH", "")
    lost = Docker(DockerConfig())

    with pytest.raises(SandboxUnavailableError) as refused:
        await lost.ready(work)

    assert str(refused.value).startswith("no docker program was found on the search path")
    assert engine.calls() == []


# Running a command


async def test_a_command_gets_its_input_and_the_variables_that_the_config_names(
    engine: Engine, session: Session, work: Path
) -> None:
    provider = Docker(DockerConfig(program=engine.program, env={"CI": "1"}))
    says = (
        "import os, sys\n"
        "print(sys.stdin.read().upper())\n"
        "print([os.environ.get(name) for name in ('HOME', 'LANG', 'TERM', 'CI')])\n"
    )

    done = await ran(provider, session, work, says, stdin=b"hello")

    assert done.output.splitlines() == ["HELLO", "['/tmp/clavilux-home', 'C.UTF-8', 'dumb', '1']"]
    await provider.close()


async def test_what_asks_the_engine_gets_no_secret_of_this_program(
    provider: Docker, engine: Engine, session: Session, work: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    # The stand-in records this entire prefix, including flags set by the CI runner.
    for name in tuple(os.environ):
        if name.startswith("CLAVILUX_TEST_"):
            monkeypatch.delenv(name)
    monkeypatch.setenv("CLAVILUX_TEST_TOKEN", "a-secret")
    monkeypatch.setenv("CLAVILUX_TEST_PLAIN", "no-secret")

    await ran(provider, session, work, "pass")
    await provider.close()

    assert engine.verbs() == [*FIRST, "rm", "ps"]
    assert engine.given() == [["CLAVILUX_TEST_PLAIN"]] * 7


async def test_the_commands_of_a_session_run_one_after_another(
    provider: Docker, session: Session, work: Path
) -> None:
    takes_a_while = (
        "import sys, time\n"
        "with open('log', 'a') as log:\n"
        "    print('begins', sys.argv[1], file=log, flush=True)\n"
        "    time.sleep(0.5)\n"
        "    print('ends', sys.argv[1], file=log, flush=True)\n"
    )

    await asyncio.gather(
        ran(provider, session, work, takes_a_while, "a"),
        ran(provider, session, work, takes_a_while, "b"),
    )

    said = (work / "log").read_text().split()
    assert said[0::2] == ["begins", "ends", "begins", "ends"]
    assert sorted(said[1::2]) == ["a", "a", "b", "b"]


async def test_the_commands_of_two_sessions_run_side_by_side(
    ctx: Context, provider: Docker, sessions: Sessions, work: Path
) -> None:
    waits_for_the_other = (
        "import os, sys, time\n"
        "open(sys.argv[1], 'w').close()\n"
        "deadline = time.time() + 20\n"
        "while not os.path.exists(sys.argv[2]):\n"
        "    assert time.time() < deadline\n"
        "    time.sleep(0.05)\n"
        "print('met')\n"
    )
    one, two = sessions.create(ctx, work), sessions.create(ctx, work)

    first, second = await asyncio.gather(
        ran(provider, one, work, waits_for_the_other, "one-is-here", "two-is-here"),
        ran(provider, two, work, waits_for_the_other, "two-is-here", "one-is-here"),
    )

    assert (first.output.strip(), second.output.strip()) == ("met", "met")


@pytest.mark.parametrize("how", ["left", "fails", "cannot be asked"])
async def test_a_container_in_which_something_would_not_stop_is_removed(
    provider: Docker, engine: Engine, session: Session, work: Path, how: str
) -> None:
    await ran(provider, session, work, "pass")
    engine.told(stop=how)
    if how == "cannot be asked":
        engine.fails.add("stop")

    done = await ran(provider, session, work, "print('said')")
    engine.told()
    engine.fails.clear()
    after = await ran(provider, session, work, "print('after')")
    asked = [] if how == "cannot be asked" else ["stop"]

    assert (done.output.strip(), done.exit_code) == ("said", 0)
    assert done.notes == (LEFT + NEW_ONE,)
    assert after.notes == (
        REPLACED.format(reason="what a command left running in it could not be stopped"),
    )
    assert engine.verbs() == [
        *FIRST,
        *["command", *asked, "rm", "ps"],
        *["run", "usable", "command", "stop"],
    ]


async def test_a_stop_that_failed_is_not_believed_whatever_it_said(
    provider: Docker, engine: Engine, session: Session, work: Path
) -> None:
    # It said that nothing is left and then failed: what it did in between is not known.
    await ran(provider, session, work, "pass")
    engine.told(stop_exit=1)

    done = await ran(provider, session, work, "print('said')")

    assert done.notes == (LEFT + NEW_ONE,)
    assert engine.containers() == {}


async def test_a_stop_that_does_not_come_back_does_not_hold_the_command(
    provider: Docker,
    engine: Engine,
    session: Session,
    work: Path,
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    before = await ran(provider, session, work, "pass")
    assert before.notes == ()
    quick(monkeypatch, stop=1.0)
    engine.told(stop="hangs")
    began = time.monotonic()

    done = await ran(provider, session, work, "print('said')")

    assert time.monotonic() - began < 20
    assert done.notes == (LEFT + NEW_ONE,)
    assert engine.containers() == {}


async def test_a_stop_that_was_given_up_costs_the_container_although_a_later_one_comes_back(
    provider: Docker,
    engine: Engine,
    session: Session,
    work: Path,
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    # The engine may have taken the stop that nobody waited for any longer, and run it
    # later: it would stop the next command. The command here ends by itself meanwhile, so
    # a last stop is asked for, and that one comes back with nothing left.
    quick(monkeypatch, stop=1.5)
    await ran(provider, session, work, "pass")
    engine.told(stop="hangs-once")

    done = await ran(provider, session, work, "import time; time.sleep(1.0)", seconds=0.5)

    assert done.notes == (LEFT + NEW_ONE,)
    assert engine.containers() == {}


async def test_a_stop_that_fails_while_a_command_is_stopped_is_not_asked_for_again(
    provider: Docker,
    engine: Engine,
    session: Session,
    work: Path,
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    quick(monkeypatch, stop=3.0)
    await ran(provider, session, work, "pass")
    before = len(engine.started())
    engine.told(stop="fails")

    done = await ran(provider, session, work, STAYS, seconds=0.5)

    assert (done.timed_out, done.notes) == (True, (LEFT + NEW_ONE,))
    # Once for the command before, and once here: what the engine made of it is not known,
    # so nothing more is asked of this container.
    assert engine.verbs().count("stop") == 2
    for command in engine.started()[before:]:
        assert await gone(command)
    assert engine.containers() == {}


async def test_a_stop_that_cannot_be_asked_for_while_a_command_is_stopped_is_not_tried_again(
    provider: Docker,
    engine: Engine,
    session: Session,
    work: Path,
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    quick(monkeypatch, stop=12.0)
    await ran(provider, session, work, "pass")
    engine.fails.add("stop")
    began = time.monotonic()

    done = await ran(provider, session, work, STAYS, seconds=0.5)

    # Not for as long as stopping may take: what cannot be asked for cannot be waited for.
    assert time.monotonic() - began < 8
    assert (done.timed_out, done.notes) == (True, (LEFT + NEW_ONE,))
    assert engine.containers() == {}


async def test_a_caller_that_leaves_while_things_are_stopped_does_not_cut_that_short(
    provider: Docker,
    engine: Engine,
    session: Session,
    work: Path,
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    quick(monkeypatch, stop=2.0)
    await ran(provider, session, work, "pass")
    engine.told(stop="hangs")
    running = asyncio.ensure_future(ran(provider, session, work, "print('said')"))
    await until(lambda: engine.verbs().count("stop") == 2)

    running.cancel()

    with pytest.raises(asyncio.CancelledError):
        await asyncio.wait_for(running, timeout=30)
    # The stop did not come back, so the container was removed, although nobody waited.
    assert engine.verbs()[-2:] == ["rm", "ps"]
    assert engine.containers() == {}


async def test_a_working_directory_that_went_away_costs_the_container(
    provider: Docker, engine: Engine, session: Session, work: Path
) -> None:
    inner = work / "inner"
    inner.mkdir()
    await ran(provider, session, inner, "pass")

    inner.rmdir()

    with pytest.raises(SandboxUnavailableError) as refused:
        await ran(provider, session, inner, "pass")
    assert str(refused.value) == f"the working directory {inner} is not there"
    assert engine.verbs() == [*FIRST, "rm", "ps"]
    assert engine.containers() == {}


async def test_a_command_whose_time_is_up_is_stopped_in_its_container(
    provider: Docker, engine: Engine, session: Session, work: Path
) -> None:
    await ran(provider, session, work, "pass")
    kept, before = engine.containers(), len(engine.started())

    done = await ran(provider, session, work, STAYS, seconds=1.0)

    assert (done.timed_out, done.exit_code, done.notes) == (True, None, ())
    (command,) = engine.started()[before:]
    assert await gone(command)
    # It was stopped from inside while the program that asked for it still waited, and
    # the container is the one for the next command.
    assert 1 in engine.stops()[1:]
    assert "rm" not in engine.verbs()
    assert engine.containers() == kept


async def test_a_command_that_the_engine_starts_late_is_stopped_all_the_same(
    provider: Docker, engine: Engine, session: Session, work: Path
) -> None:
    # The engine has taken the command and not started it when its time is up.
    await ran(provider, session, work, "pass")
    before = len(engine.started())
    engine.told(late=1.5)

    done = await ran(provider, session, work, "import time; time.sleep(60)", seconds=0.5)

    assert (done.timed_out, done.notes) == (True, ())
    stops = engine.stops()[1:]
    assert stops[0] == 0
    assert 1 in stops
    # It did start, late, and was stopped as soon as it was there.
    (command,) = engine.started()[before:]
    assert await gone(command)
    assert "rm" not in engine.verbs()


async def test_a_command_that_starts_while_a_stop_is_under_way_is_stopped_by_the_next_one(
    provider: Docker, engine: Engine, session: Session, work: Path
) -> None:
    # The stand-in brings about one order of things, and waits for each step of it: a stop
    # looks and finds nothing, then the engine starts the command, and only then does that
    # stop clear away what it saw and answer. What it clears must not be the command.
    await ran(provider, session, work, "pass")
    before = len(engine.started())
    engine.told(stop="waits-for-a-start")

    done = await ran(provider, session, work, "import time; time.sleep(60)", seconds=0.5)

    assert (done.timed_out, done.notes) == (True, ())
    # The stop that waited had found nothing, and the one after it found the command.
    assert engine.stops()[1:3] == [0, 1]
    (command,) = engine.started()[before:]
    assert await gone(command)
    assert "rm" not in engine.verbs()


async def test_a_command_that_could_not_be_stopped_when_its_time_was_up_costs_the_container(
    provider: Docker,
    engine: Engine,
    session: Session,
    work: Path,
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    await ran(provider, session, work, "pass")
    quick(monkeypatch, stop=1.0)
    before = len(engine.started())
    engine.told(stop="left")
    began = time.monotonic()

    done = await ran(provider, session, work, STAYS, seconds=0.5)

    assert time.monotonic() - began < 15
    assert (done.timed_out, done.notes) == (True, (LEFT + NEW_ONE,))
    # With the container goes everything in it.
    for command in engine.started()[before:]:
        assert await gone(command)
    assert engine.containers() == {}


async def test_a_command_whose_caller_is_cancelled_is_stopped_in_its_container(
    provider: Docker, engine: Engine, session: Session, work: Path
) -> None:
    await ran(provider, session, work, "pass")
    kept, before = engine.containers(), len(engine.started())
    running = asyncio.ensure_future(ran(provider, session, work, STAYS))
    command = await begun(engine, before)

    running.cancel()

    with pytest.raises(asyncio.CancelledError):
        await asyncio.wait_for(running, timeout=30)
    assert await gone(command)
    assert "rm" not in engine.verbs()
    assert engine.containers() == kept


async def test_a_cancelled_command_that_could_not_be_stopped_costs_the_container(
    provider: Docker,
    engine: Engine,
    session: Session,
    work: Path,
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    quick(monkeypatch, stop=1.0)
    await ran(provider, session, work, "pass")
    before = len(engine.started())
    engine.told(stop="left")
    running = asyncio.ensure_future(ran(provider, session, work, STAYS))
    command = await begun(engine, before)

    running.cancel()

    with pytest.raises(asyncio.CancelledError):
        await asyncio.wait_for(running, timeout=30)
    # The caller has left, and the container was removed all the same.
    assert engine.verbs()[-2:] == ["rm", "ps"]
    assert await gone(command)
    assert engine.containers() == {}


async def test_a_command_that_was_cancelled_as_it_was_handed_over_costs_the_container(
    provider: Docker,
    engine: Engine,
    session: Session,
    work: Path,
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    # Whether the engine took the command cannot be known, so nothing may go on in there.
    # The handing over takes longer here than a caller that was cancelled waits for it.
    monkeypatch.setattr("clavilux.process._START_SECONDS", 0.2)
    await ran(provider, session, work, "pass")
    engine.held.add("command")
    running = asyncio.ensure_future(ran(provider, session, work, "print('never read')"))
    await engine.holding.wait()

    running.cancel()

    with pytest.raises(asyncio.CancelledError):
        await asyncio.wait_for(running, timeout=30)
    engine.go_on.set()
    # The program that was to hand the command over may have written itself down at any
    # moment, or have been ended before it ran at all.
    after = [verb for verb in engine.verbs()[len(FIRST) :] if verb != "command"]
    assert after == ["rm", "ps"]
    assert engine.containers() == {}


async def test_a_container_is_made_to_its_end_although_whoever_asked_for_it_has_left(
    provider: Docker, engine: Engine, session: Session, work: Path
) -> None:
    engine.held.add("run")
    first = asyncio.ensure_future(ran(provider, session, work, "print('first')"))
    await engine.holding.wait()

    first.cancel()
    with pytest.raises(asyncio.CancelledError):
        await asyncio.wait_for(first, timeout=30)
    engine.go_on.set()
    done = await ran(provider, session, work, "print('second')")

    # The second command found the container that the first one had asked for.
    assert done.output.strip() == "second"
    assert engine.verbs() == FIRST
    assert len(engine.containers()) == 1


async def test_a_command_that_cannot_be_handed_to_the_engine_is_not_run(
    provider: Docker, engine: Engine, session: Session, work: Path
) -> None:
    await ran(provider, session, work, "pass")
    engine.fails.add("command")

    with pytest.raises(SandboxUnavailableError, match="could not be started"):
        await ran(provider, session, work, "open('ran', 'w').close()")

    assert not (work / "ran").exists()


async def test_a_long_output_goes_where_the_caller_says(
    provider: Docker, session: Session, work: Path
) -> None:
    written = bytearray()

    class Place:
        def write(self, data: bytes) -> None:
            written.extend(data)

    done = await provider.run(
        python("print('x' * 200_000)"),
        session=session,
        mode="workspace-write",
        cwd=work,
        stdin=None,
        timeout_seconds=30,
        overflow=Place,
        max_overflow_bytes=1 << 20,
        expected="none",
    )

    assert done.omitted_bytes > 0
    assert bytes(written).strip() == b"x" * 200_000


# Waiting for something to its end


async def test_what_is_waited_for_to_its_end_gives_what_it_gave() -> None:
    to_the_end: Any = vars(docker)["_to_the_end"]

    async def gives() -> str:
        await asyncio.sleep(0)
        return "given"

    async def fails() -> None:
        raise ValueError("no")

    assert await to_the_end(gives()) == "given"
    with pytest.raises(ValueError, match="no"):
        await to_the_end(fails())


async def test_what_is_waited_for_to_its_end_is_not_cut_short_by_a_cancellation(
    caplog: pytest.LogCaptureFixture,
) -> None:
    to_the_end: Any = vars(docker)["_to_the_end"]
    go_on = asyncio.Event()
    finished: list[str] = []

    async def takes_its_time() -> str:
        await go_on.wait()
        finished.append("done")
        return "lost"

    waiting = asyncio.ensure_future(to_the_end(takes_its_time()))
    await asyncio.sleep(0.05)
    waiting.cancel()
    await asyncio.sleep(0.05)
    waiting.cancel()
    await asyncio.sleep(0.05)
    still_at_it = not waiting.done() and finished == []
    go_on.set()

    quiet = caplog.at_level(logging.ERROR, logger="clavilux.sandbox.docker")
    with quiet, pytest.raises(asyncio.CancelledError):
        await waiting
    assert still_at_it
    assert finished == ["done"]
    assert caplog.messages == []


async def test_a_failure_of_what_was_waited_for_is_written_down_if_its_caller_has_left(
    caplog: pytest.LogCaptureFixture,
) -> None:
    to_the_end: Any = vars(docker)["_to_the_end"]
    go_on = asyncio.Event()

    async def fails_later() -> None:
        await go_on.wait()
        raise ValueError("the engine fell over")

    waiting = asyncio.ensure_future(to_the_end(fails_later()))
    await asyncio.sleep(0.05)
    waiting.cancel()
    await asyncio.sleep(0.05)
    go_on.set()

    heard = caplog.at_level(logging.ERROR, logger="clavilux.sandbox.docker")
    with heard, pytest.raises(asyncio.CancelledError):
        await waiting
    assert caplog.messages == ["what was done for a container failed after its caller had left"]
    assert "the engine fell over" in caplog.text


# What the provider says of itself


def test_the_user_of_this_program_is_asked_of_the_system() -> None:
    me: Any = vars(docker)["_me"]

    if sys.platform == "win32":
        # Windows has no such numbers, and none are needed there.
        assert me() == (0, 0)
    else:
        assert me() == (os.getuid(), os.getgid())


def test_commands_in_a_container_are_written_for_bash() -> None:
    assert Docker(DockerConfig()).shell == "bash"


@pytest.mark.parametrize(("network", "strength"), [("none", "full"), ("bridge", "partial")])
async def test_a_container_with_a_network_holds_a_command_in_part_only(
    engine: Engine, session: Session, work: Path, network: Any, strength: str
) -> None:
    # It can send away what it reads.
    provider = Docker(DockerConfig(program=engine.program, network=network))

    before = provider.strength(session)
    await ran(provider, session, work, "pass")

    assert (before, provider.strength(session)) == ("partial" if WINDOWS else strength, strength)
    await provider.close()


async def test_what_was_found_in_the_directory_of_a_session_lowers_how_well_it_is_held(
    ctx: Context,
    provider: Docker,
    engine: Engine,
    sessions: Sessions,
    work: Path,
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    other = Path(os.path.realpath(tmp_path)) / "other"
    other.mkdir()
    looked: list[Path] = []

    def doubt(cwd: Path) -> str | None:
        looked.append(cwd)
        return "a socket lies in the working directory, at agent.sock" if cwd == work else None

    monkeypatch.setattr(docker, "_doubt", doubt)
    one, two = sessions.create(ctx, work), sessions.create(ctx, other)

    before = provider.strength(one)
    await ran(provider, one, work, "pass")
    await ran(provider, two, other, "pass")

    # Even without network access, Windows aliases must be checked on the first mount.
    assert before == ("partial" if WINDOWS else "full")
    assert (provider.strength(one), provider.strength(two)) == ("partial", "full")
    assert looked == [work, other]


async def test_a_new_container_is_held_as_well_as_its_own_directory_allows(
    provider: Docker,
    engine: Engine,
    session: Session,
    work: Path,
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    found = ["a socket lies in the working directory, at agent.sock", None]

    def doubt(cwd: Path) -> str | None:
        return found.pop(0)

    monkeypatch.setattr(docker, "_doubt", doubt)

    await ran(provider, session, work, "pass")
    first = provider.strength(session)
    await ran(provider, session, work, "pass", mode="read-only")

    assert (first, provider.strength(session)) == ("partial", "full")


RESPELLED = (
    "it was let through without a question because commands were held fully, and now what "
    "is protected in the working directory can be reached under another name as well, which "
    "the disk takes for the same, and what is mounted over it does not lie over that one. "
    "Call it again, and it is asked about"
)


@pytest.mark.parametrize("other", ["respelled", "shortened"])
async def test_what_is_protected_on_a_disk_that_has_another_name_for_it_is_held_in_part(
    provider: Docker,
    engine: Engine,
    session: Session,
    work: Path,
    monkeypatch: pytest.MonkeyPatch,
    other: str,
) -> None:
    # A disk that does not tell upper case from lower, or that keeps a short name beside a
    # long one. A command reaches what is protected under the other name, where nothing is
    # mounted over it.
    (work / ".git").mkdir()
    one_name(monkeypatch, **{other: True})

    with pytest.raises(SandboxUnavailableError) as refused:
        await ran(provider, session, work, "open('ran', 'w').close()", expected="full")
    asked = await ran(provider, session, work, "print('asked about and allowed')")

    assert str(refused.value) == RESPELLED
    assert provider.strength(session) == "partial"
    assert not (work / "ran").exists()
    assert asked.output.strip() == "asked about and allowed"
    assert engine.verbs().count("run") == 1


async def test_a_disk_is_asked_about_the_names_that_are_protected_and_about_what_is_mounted(
    provider: Docker,
    engine: Engine,
    session: Session,
    work: Path,
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    (work / "meta" / "git").mkdir(parents=True)
    link_directory(work / ".git", work / "meta" / "git")
    (work / ".clavilux").mkdir()
    spelled: list[tuple[Path, str]] = []
    short: list[Path] = []

    def respelled(cwd: Path, name: str) -> bool:
        spelled.append((cwd, name))
        return False

    def shortened(place: Path) -> bool:
        short.append(place)
        return False

    monkeypatch.setattr(docker, "_respelled", respelled)
    monkeypatch.setattr(docker, "_shortened", shortened)

    await ran(provider, session, work, "pass", expected="full")

    # Whether the disk tells upper case from lower shows in the names at the top, which
    # are always written with letters. A short name is one of the thing that is mounted.
    assert spelled == [(work, ".clavilux"), (work, ".git")]
    assert short == [work / ".clavilux", work / "meta"]
    assert provider.strength(session) == "full"


@pytest.mark.parametrize("mode", ["read-only", "danger-full-access"])
async def test_where_nothing_is_mounted_over_a_name_another_name_for_it_opens_nothing(
    provider: Docker,
    engine: Engine,
    session: Session,
    work: Path,
    monkeypatch: pytest.MonkeyPatch,
    mode: Mode,
) -> None:
    # All of the directory is read-only, or none of it is.
    (work / ".git").mkdir()
    one_name(monkeypatch, respelled=True, shortened=True)

    done = await ran(provider, session, work, "print('held')", mode=mode, expected="full")

    assert done.output.strip() == "held"
    assert provider.strength(session) == "full"


async def test_what_was_found_of_a_directory_is_remembered_when_its_container_is_let_go(
    engine: Engine, session: Session, work: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    # Or the session would be said to be held fully until the next container is there, and
    # the first command for that one would be let through and then turned back.
    found: list[str | None] = ["a socket lies in the working directory, at agent.sock", None]

    def doubt(cwd: Path) -> str | None:
        return found.pop(0)

    monkeypatch.setattr(docker, "_doubt", doubt)
    quick(monkeypatch, look=0.05)
    provider = Docker(DockerConfig(program=engine.program, idle_seconds=0.3))

    await ran(provider, session, work, "pass")
    await until(lambda: engine.containers() == {})
    without_one = provider.strength(session)
    await ran(provider, session, work, "pass")
    with_the_next = provider.strength(session)
    await until(lambda: engine.containers() == {})

    # The next one is held as well as it is itself, and that is remembered in its turn.
    assert (without_one, with_the_next, provider.strength(session)) == ("partial", "full", "full")
    assert engine.verbs().count("run") == 2
    await provider.close()


async def test_a_container_that_could_not_be_made_changes_nothing_of_what_is_remembered(
    engine: Engine, session: Session, work: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    def doubt(cwd: Path) -> str | None:
        return "a socket lies in the working directory, at agent.sock"

    monkeypatch.setattr(docker, "_doubt", doubt)
    quick(monkeypatch, look=0.05)
    provider = Docker(DockerConfig(program=engine.program, idle_seconds=0.3))
    await ran(provider, session, work, "pass")
    await until(lambda: engine.containers() == {})
    engine.told(run="no-image")

    with pytest.raises(SandboxUnavailableError, match="is not on this machine"):
        await ran(provider, session, work, "pass")

    # Of that one nothing was found, since nothing was looked for.
    assert provider.strength(session) == "partial"
    await provider.close()


async def test_what_stands_against_a_full_hold_is_looked_for_before_each_command(
    provider: Docker,
    engine: Engine,
    session: Session,
    work: Path,
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    # Something of this machine may open a door after the container was made.
    found = [None, None, "a socket lies in the working directory, at agent.sock"]
    looked: list[Path] = []

    def doubt(cwd: Path) -> str | None:
        looked.append(cwd)
        return found.pop(0)

    monkeypatch.setattr(docker, "_doubt", doubt)

    await ran(provider, session, work, "pass", expected="full")
    await ran(provider, session, work, "pass", expected="full")
    with pytest.raises(SandboxUnavailableError) as refused:
        await ran(provider, session, work, "open('ran', 'w').close()", expected="full")

    assert "now a socket lies in the working directory, at agent.sock" in str(refused.value)
    assert looked == [work, work, work]
    assert provider.strength(session) == "partial"
    assert not (work / "ran").exists()
    # The container stays: its commands are asked about from now on.
    assert engine.verbs().count("run") == 1


async def test_what_was_found_once_stands_for_as_long_as_the_container_is_kept(
    provider: Docker,
    engine: Engine,
    session: Session,
    work: Path,
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    found: list[str | None] = ["the working directory is too large to be looked through", None]
    looked: list[Path] = []

    def doubt(cwd: Path) -> str | None:
        looked.append(cwd)
        return found.pop(0)

    monkeypatch.setattr(docker, "_doubt", doubt)

    await ran(provider, session, work, "pass")
    await ran(provider, session, work, "pass")
    await ran(provider, session, work, "pass")

    # A look that found something is not repeated: it may be one that takes long.
    assert looked == [work]
    assert provider.strength(session) == "partial"
    assert engine.verbs().count("run") == 1


async def test_a_container_that_is_let_go_while_a_door_is_looked_for_runs_no_command(
    engine: Engine, session: Session, work: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    looking, go_on = threading.Event(), threading.Event()

    def held_up(cwd: Path) -> str | None:
        looking.set()
        go_on.wait(20)
        return None

    monkeypatch.setattr(docker, "_doubt", held_up)
    provider = Docker(DockerConfig(program=engine.program))
    asked = asyncio.ensure_future(ran(provider, session, work, "open('ran', 'w').close()"))
    await asyncio.to_thread(looking.wait, 20)
    closing = asyncio.ensure_future(provider.close())
    await until(lambda: "rm" in engine.verbs())

    go_on.set()
    with pytest.raises(SandboxUnavailableError, match="the sandbox is closed"):
        await asked
    await closing

    assert not (work / "ran").exists()
    assert "command" not in engine.verbs()


async def test_a_command_that_was_let_through_for_a_full_hold_runs_where_the_hold_is_full(
    provider: Docker, engine: Engine, session: Session, work: Path
) -> None:
    done = await ran(provider, session, work, "print('held')", expected="full")

    assert done.output.strip() == "held"
    assert engine.verbs() == FIRST


async def test_a_command_that_was_let_through_for_a_full_hold_is_not_run_in_a_lesser_one(
    provider: Docker,
    engine: Engine,
    session: Session,
    work: Path,
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    # Nothing was known of the directory when the call was decided. Now a container was
    # made for it, and a door was found open.
    def doubt(cwd: Path) -> str | None:
        return "a socket lies in the working directory, at agent.sock"

    monkeypatch.setattr(docker, "_doubt", doubt)

    with pytest.raises(SandboxUnavailableError) as refused:
        await ran(provider, session, work, "open('ran', 'w').close()", expected="full")
    after = await ran(provider, session, work, "print('asked about and allowed')")

    assert str(refused.value) == (
        "it was let through without a question because commands were held fully, and now a "
        "socket lies in the working directory, at agent.sock. Call it again, and it is asked "
        "about"
    )
    assert not (work / "ran").exists()
    # The container is there, and serves the command that comes with a yes.
    assert after.output.strip() == "asked about and allowed"
    assert engine.verbs() == ["info", "run", "usable", "command", "stop"]


async def test_a_command_let_through_for_a_full_hold_does_not_run_in_a_container_being_let_go(
    engine: Engine, session: Session, work: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    # While the command looks at the directory of its container, the provider is closed and
    # takes the container off its books. Whoever then asked the books how well the session
    # is held would be told what holds before a container is made, and that may be: fully.
    def doubt(cwd: Path) -> str | None:
        return "a socket lies in the working directory"

    monkeypatch.setattr(docker, "_doubt", doubt)
    looked = vars(docker)["_looked"]
    looking, go_on = threading.Event(), threading.Event()

    def held_up(cwd: Path) -> Any:
        looking.set()
        go_on.wait(20)
        return looked(cwd)

    monkeypatch.setattr(docker, "_looked", held_up)
    provider = Docker(DockerConfig(program=engine.program))
    asked = asyncio.ensure_future(
        ran(provider, session, work, "open('ran', 'w').close()", expected="full")
    )
    await asyncio.to_thread(looking.wait, 20)
    closing = asyncio.ensure_future(provider.close())
    await until(lambda: "rm" in engine.verbs())

    go_on.set()
    with pytest.raises(SandboxUnavailableError):
        await asked
    await closing

    assert not (work / "ran").exists()
    assert "command" not in engine.verbs()


async def test_a_container_that_is_let_go_while_its_directory_is_looked_at_runs_no_command(
    engine: Engine, session: Session, work: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    # The command was asked about and allowed, so nothing is expected of how well it is
    # held, and what stands against a full hold is known already: nothing more is looked
    # for. Only the look at the directory lies between the command and a container that
    # whoever closed the provider is removing.
    monkeypatch.setattr(docker, "_ASKS", True)
    engine.told(numbers="none")
    looked = vars(docker)["_looked"]
    looking, go_on = threading.Event(), threading.Event()

    def held_up(cwd: Path) -> Any:
        looking.set()
        go_on.wait(20)
        return looked(cwd)

    monkeypatch.setattr(docker, "_looked", held_up)
    provider = Docker(DockerConfig(program=engine.program))
    asked = asyncio.ensure_future(ran(provider, session, work, "open('ran', 'w').close()"))
    await asyncio.to_thread(looking.wait, 20)
    closing = asyncio.ensure_future(provider.close())
    await until(lambda: "rm" in engine.verbs())

    go_on.set()
    with pytest.raises(SandboxUnavailableError, match="the sandbox is closed"):
        await asked
    await closing

    assert not (work / "ran").exists()
    assert "command" not in engine.verbs()


async def test_a_container_with_a_network_runs_nothing_that_was_let_through_for_a_full_hold(
    engine: Engine, session: Session, work: Path
) -> None:
    provider = Docker(DockerConfig(program=engine.program, network="bridge"))

    with pytest.raises(SandboxUnavailableError, match="they are held less well now"):
        await ran(provider, session, work, "open('ran', 'w').close()", expected="full")

    assert not (work / "ran").exists()
    await provider.close()


if sys.platform != "win32":

    async def test_a_socket_in_the_working_directory_leaves_its_commands_held_in_part(
        provider: Docker, engine: Engine, session: Session, work: Path
    ) -> None:
        (work / "run").mkdir()
        listening = listening_at(work / "run" / "agent.sock")
        try:
            await ran(provider, session, work, "pass")
        finally:
            listening.close()

        assert provider.strength(session) == "partial"

    async def test_a_socket_that_appears_after_a_container_was_made_is_found_before_a_command(
        provider: Docker, engine: Engine, session: Session, work: Path
    ) -> None:
        await ran(provider, session, work, "pass", expected="full")
        (work / "run").mkdir()
        listening = listening_at(work / "run" / "agent.sock")
        try:
            with pytest.raises(SandboxUnavailableError) as refused:
                await ran(provider, session, work, "open('ran', 'w').close()", expected="full")
        finally:
            listening.close()

        assert "now a socket lies in the working directory, at run/agent.sock" in str(refused.value)
        assert provider.strength(session) == "partial"
        assert not (work / "ran").exists()

else:

    async def test_on_windows_no_socket_is_looked_for(
        provider: Docker, engine: Engine, session: Session, work: Path
    ) -> None:
        doubt: Any = vars(docker)["_doubt"]

        assert doubt(work) is None

    def test_a_directory_of_another_machine_is_told_from_one_on_a_disk_of_this_one(
        work: Path,
    ) -> None:
        kind: Any = vars(docker)["_kind"]
        here: Any = vars(docker)["_OF_THIS_MACHINE"]

        assert kind(work) in here
        # A share of this very machine is a share. Whether these are there does not matter:
        # what Windows cannot find it numbers as no disk at all.
        assert kind(Path("//localhost/C$/Users")) not in here
        assert kind(Path("//wsl.localhost/a-distribution/home/work")) not in here

    @pytest.mark.parametrize(
        ("kind", "held"),
        [(0, False), (1, False), (2, True), (3, True), (4, False), (5, True), (6, True)],
    )
    def test_only_a_disk_of_this_machine_leaves_no_doubt(
        work: Path, monkeypatch: pytest.MonkeyPatch, kind: int, held: bool
    ) -> None:
        def numbered(cwd: Path) -> int:
            return kind

        monkeypatch.setattr(docker, "_kind", numbered)
        doubt: Any = vars(docker)["_doubt"]

        assert (doubt(work) is None) == held

    async def test_a_directory_that_is_not_on_a_disk_of_this_machine_is_held_in_part(
        provider: Docker,
        engine: Engine,
        session: Session,
        work: Path,
        monkeypatch: pytest.MonkeyPatch,
    ) -> None:
        # What keeps a directory in its place while a container is made is that this program
        # holds it open, and a share need not heed that: one into a distribution of WSL
        # does not.
        def of_another_machine(cwd: Path) -> int:
            return 4

        monkeypatch.setattr(docker, "_kind", of_another_machine)

        with pytest.raises(SandboxUnavailableError) as refused:
            await ran(provider, session, work, "open('ran', 'w').close()", expected="full")

        assert str(refused.value) == (
            "it was let through without a question because commands were held fully, and now "
            "the working directory is not on a disk of this machine, so this program cannot "
            "keep another directory from being put in its place while a container is made. "
            "Call it again, and it is asked about"
        )
        assert provider.strength(session) == "partial"
        assert not (work / "ran").exists()


# The provider as a part of the sandbox


async def test_the_sandbox_brings_the_provider_and_lets_its_containers_go_when_it_leaves(
    ctx: Context, engine: Engine, sessions: Sessions, work: Path
) -> None:
    await ctx.plugin(clavilux.fs)
    config = {"provider": "docker", "docker": {"program": engine.program}}
    loaded = await ctx.plugin(clavilux.sandbox, config)
    sandbox = ctx.use(SANDBOX)
    session = sessions.create(ctx, work)

    done = await sandbox.run(python("print('held')"), session=session, cwd=work, timeout_seconds=30)

    assert done.output.strip() == "held"
    assert (sandbox.shell(), sandbox.strength(session)) == ("bash", "full")
    assert len(engine.containers()) == 1

    await loaded.dispose()

    assert engine.containers() == {}


async def test_the_provider_tells_where_its_commands_run_and_asks_nothing_for_that(
    provider: Docker, engine: Engine, session: Session
) -> None:
    config = DockerConfig(program=engine.program)

    assert provider.facts(session) == docker.told(config, sys.platform)
    # Only on a machine whose paths a container cannot have.
    assert provider.workdir(session) == ("/workspace" if WINDOWS else None)
    assert engine.calls() == []


async def test_the_provider_asks_nothing_of_docker_until_a_command_is_to_run_in_a_container(
    ctx: Context, engine: Engine, sessions: Sessions, work: Path
) -> None:
    await ctx.plugin(clavilux.fs)
    loaded = await ctx.plugin(clavilux.sandbox, {"docker": {"program": engine.program}})
    sandbox = ctx.use(SANDBOX)
    session = sessions.create(ctx, work)

    done = await sandbox.run(python("print('here')"), session=session, cwd=work, timeout_seconds=30)
    await loaded.dispose()

    assert done.output.strip() == "here"
    assert (sandbox.shell(), sandbox.strength(session)) == (None, "none")
    assert engine.calls() == []


async def test_a_config_of_the_provider_that_makes_no_container_keeps_the_sandbox_from_loading(
    ctx: Context, sessions: Sessions
) -> None:
    await ctx.plugin(clavilux.fs)

    with pytest.raises(Exception, match="named by its whole path"):
        await ctx.plugin(clavilux.sandbox, {"docker": {"program": "docker"}})


# A network that is allowed


def allowed(engine: Engine, **more: Any) -> Docker:
    return Docker(
        DockerConfig(
            program=engine.program,
            network="allowed",
            allowed_hosts=("pypi.org", "*.example.org"),
            **more,
        )
    )


async def test_a_container_whose_network_is_allowed_has_a_proxy_in_a_network_of_its_own(
    engine: Engine, session: Session, work: Path
) -> None:
    provider = allowed(engine)

    done = await ran(provider, session, work, "import os; print(os.environ['HTTPS_PROXY'])")

    assert done.output.strip() == f"http://{docker.PROXY_ALIAS}:3128"
    assert engine.verbs() == [
        "info",
        "network",
        "network",
        "run",
        "network",
        "run",
        "usable",
        "command",
        "stop",
    ]
    (name,) = engine.containers()
    pruned, made, joined = engine.of("network")
    assert pruned == [
        "network",
        "prune",
        "--force",
        "--filter",
        "label=clavilux.private-network=1",
        "--filter",
        "until=24h",
    ]
    assert made == [
        "network",
        "create",
        "--internal",
        "--label",
        "clavilux=1",
        "--label",
        "clavilux.private-network=1",
        f"{name}-net",
    ]
    assert joined == [
        "network", "connect", "--alias", docker.PROXY_ALIAS, f"{name}-net", f"{name}-proxy"
    ]  # fmt: skip
    proxy, keeper = engine.of("run")
    assert proxy[1:3] == ["--interactive", "--rm"]
    assert proxy[proxy.index("--name") + 1] == f"{name}-proxy"
    assert proxy[proxy.index("--network") + 1] == "bridge"
    assert proxy[-2:] == ["pypi.org", "*.example.org"]
    assert keeper[keeper.index("--network") + 1] == f"{name}-net"
    assert provider.strength(session) == "partial"

    await provider.close()

    assert (engine.home / "proxy-ended").exists()
    assert ["rm", "--force", f"{name}-proxy"] in engine.calls()
    assert ["network", "rm", f"{name}-net"] in engine.calls()


@pytest.mark.parametrize(
    ("failing", "said"),
    [
        ({"network": "create"}, "its network could not be made for the container"),
        ({"proxy": "fails"}, "ended before it listened: .*proxy is out of sorts"),
        ({"network": "connect"}, "the way of its proxy into its network could not be made"),
        ({"proxy": "ended"}, "the proxy of the container ended before it listened: .*No such"),
    ],
)
async def test_a_network_that_cannot_be_made_keeps_commands_from_running(
    engine: Engine, session: Session, work: Path, failing: dict[str, str], said: str
) -> None:
    engine.told(**failing)
    provider = allowed(engine)

    with pytest.raises(SandboxUnavailableError, match=said):
        await ran(provider, session, work, "print('never')")

    assert [call[0:2] for call in engine.calls() if call[0] == "network"][-1] == ["network", "rm"]
    assert engine.containers() == {}


async def test_a_container_is_started_once_its_proxy_listens(
    engine: Engine, session: Session, work: Path
) -> None:
    engine.told(proxy="late")
    provider = allowed(engine)

    running = asyncio.create_task(ran(provider, session, work, "print('one')"))
    await until((engine.home / "proxy-waiting").exists)
    assert engine.verbs() == ["info", "network", "network", "run"]
    (engine.home / "proxy-ready").touch()
    assert (await running).output.strip() == "one"
    await provider.close()

    assert engine.verbs()[4:6] == ["network", "run"]
    assert (engine.home / "proxy-ended").exists()


async def test_a_proxy_that_does_not_listen_in_time_keeps_commands_from_running(
    engine: Engine, session: Session, work: Path
) -> None:
    engine.told(proxy="silent")
    provider = allowed(engine, start_timeout_seconds=5)

    with pytest.raises(SandboxUnavailableError, match="did not listen within 5 seconds"):
        await ran(provider, session, work, "print('never')")

    assert len(engine.of("run")) == 1
    assert (engine.home / "proxy-ended").exists()
    assert not engine.of("exec")
    assert engine.containers() == {}
    assert [call[0:2] for call in engine.calls() if call[0] == "network"][-1] == ["network", "rm"]


async def test_what_cannot_be_removed_of_a_network_is_said(
    engine: Engine, session: Session, work: Path, caplog: pytest.LogCaptureFixture
) -> None:
    provider = allowed(engine)
    await ran(provider, session, work, "print('one')")
    engine.told(network="rm")

    with caplog.at_level(logging.WARNING, "clavilux.sandbox"):
        await provider.close()

    assert "what Clavilux made for the container" in caplog.text
    assert "no network rm today" in caplog.text
