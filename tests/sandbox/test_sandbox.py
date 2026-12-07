"""The sandbox: the mode of a session, what it lets tools do to files, and who confines commands."""

import itertools
import logging
import os
import sys
from collections.abc import Callable, Sequence
from pathlib import Path
from typing import Any

import pytest
from pydantic import ValidationError

import columbina.fs
import columbina.sandbox
import columbina.session
from columbina import process, shells, worktrees
from columbina.fs import FS, Access, Fs, Kind, locate
from columbina.kernel import Context, Plugin
from columbina.process import Completed, Writable
from columbina.sandbox import (
    SANDBOX,
    Mode,
    Sandbox,
    SandboxModeEvent,
    SandboxUnavailableError,
    Strength,
    held_less_well,
)
from columbina.session import SESSIONS, Session, Sessions
from columbina.tools import ToolFailure
from support.git_repos import GIT, apart, git, needs_git
from support.links import link_directory, link_file
from support.names import short_name
from support.sandboxes import Holding
from support.spellings import needs_case_ignored

MODES: tuple[Mode, ...] = ("read-only", "workspace-write", "danger-full-access")
KINDS: tuple[Kind, ...] = ("read", "write")
PATHS = (
    "a.txt",
    "sub/a.txt",
    "new/deep/file.txt",
    ".",
    ".git/config",
    ".git",
    "sub/.git/hooks/pre-commit",
    ".columbina/permissions.yml",
    ".GIT/config",
    "sub/.GIT/config",
    "sub/deep/.Columbina/rules.yml",
    ".gitignore",
    "git/config",
    "../outside.txt",
    "../.git/config",
)


@pytest.fixture
def registered_worktree(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> Path:
    apart(monkeypatch, tmp_path)
    top = tmp_path / "repo"
    (top / "src").mkdir(parents=True)
    git(top, "init", "--quiet")
    (top / "src" / "one.py").write_text("old", encoding="utf-8")
    git(top, "add", "--all")
    git(top, "commit", "--quiet", "-m", "base")
    assert GIT is not None
    return worktrees.made(GIT, top, "sandbox").path


@needs_git
@pytest.mark.parametrize("subdir", ["", "src"])
async def test_registered_checkout_allows_actual_file_writes_at_the_session_cwd(
    ctx: Context, tmp_path: Path, registered_worktree: Path, subdir: str
) -> None:
    cwd = registered_worktree / subdir
    sessions, fs, _ = await program(ctx, tmp_path)
    session = sessions.create(ctx, cwd)
    permit = fs.permit(Access(session, cwd, locate(cwd, "new.txt"), "write", "write"))
    permit.replace(b"new content")
    assert permit.access.where.root == cwd
    assert (cwd / "new.txt").read_bytes() == b"new content"
    assert not (registered_worktree.parent.parent.parent / "new.txt").exists()


@needs_git
@pytest.mark.parametrize("subdir", ["", "src"])
@pytest.mark.parametrize("destination", [".git", ".columbina/x", "src/.git/config"])
async def test_registration_never_grants_git_or_program_settings(
    ctx: Context,
    tmp_path: Path,
    registered_worktree: Path,
    subdir: str,
    destination: str,
) -> None:
    cwd = registered_worktree / subdir
    sessions, fs, _ = await program(ctx, tmp_path)
    session = sessions.create(ctx, cwd)
    target = registered_worktree / destination
    access = Access(session, cwd, locate(cwd, str(target)), "write", "write")
    with pytest.raises(ToolFailure) as caught:
        fs.permit(access)
    assert caught.value.code == "PROTECTED"


@needs_git
async def test_invalidated_registration_revokes_write_access_without_restarting_session(
    ctx: Context, tmp_path: Path, registered_worktree: Path
) -> None:
    sessions, fs, _ = await program(ctx, tmp_path)
    session = sessions.create(ctx, registered_worktree)
    where = locate(registered_worktree, "new.txt")
    access = Access(session, registered_worktree, where, "write", "write")
    assert fs.judge(access) is None
    marker = registered_worktree / ".git"
    text = marker.read_bytes()
    marker.unlink()
    marker.write_bytes(b"gitdir: not-registered\n")
    with pytest.raises(ToolFailure) as caught:
        fs.permit(access)
    assert caught.value.code == "PROTECTED"
    assert not where.path.exists()
    marker.write_bytes(text)
    fs.permit(access).replace(b"restored")
    assert where.path.read_bytes() == b"restored"


@needs_git
async def test_same_shape_without_registration_is_protected(
    ctx: Context, tmp_path: Path, registered_worktree: Path
) -> None:
    fake = registered_worktree.with_name("unregistered")
    fake.mkdir()
    sessions, fs, _ = await program(ctx, tmp_path)
    session = sessions.create(ctx, fake)
    refusal = fs.judge(Access(session, fake, locate(fake, "new"), "write", "write"))
    assert refusal is not None
    assert refusal.code == "PROTECTED"


@needs_git
async def test_linked_git_metadata_does_not_grant_a_registered_sandbox(
    ctx: Context, tmp_path: Path, registered_worktree: Path
) -> None:
    marker = registered_worktree / ".git"
    moved = tmp_path / "pointer"
    marker.rename(moved)
    link_file(marker, moved)
    sessions, fs, _ = await program(ctx, tmp_path)
    session = sessions.create(ctx, registered_worktree)
    refusal = fs.judge(
        Access(session, registered_worktree, locate(registered_worktree, "new"), "write", "write")
    )
    assert refusal is not None
    assert refusal.code == "PROTECTED"


@needs_git
async def test_an_outside_protected_path_keeps_its_whole_path_check(
    ctx: Context, tmp_path: Path, registered_worktree: Path
) -> None:
    sessions, fs, _ = await program(ctx, tmp_path)
    cwd = registered_worktree / "src"
    session = sessions.create(ctx, cwd)
    outside = registered_worktree.parent.parent.parent / ".git" / "config"
    refusal = fs.judge(Access(session, cwd, locate(cwd, str(outside)), "write", "write"))
    assert refusal is not None
    assert refusal.code == "PROTECTED"


@needs_git
@pytest.mark.parametrize("subdir", ["", "src"])
async def test_studio_exceptions_keep_the_actual_cwd_inside_a_registered_checkout(
    ctx: Context, tmp_path: Path, registered_worktree: Path, subdir: str
) -> None:
    cwd = registered_worktree / subdir
    sessions, fs, _ = await program(ctx, tmp_path)
    session = sessions.create(ctx, cwd)
    story = ".columbina/studio/story/t1.md"
    fs.permit(Access(session, cwd, locate(cwd, story), "write", "write")).replace(b"story")
    assert (cwd / story).read_bytes() == b"story"
    allowed = Access(session, cwd, locate(cwd, ".columbina/studio"), "write", "video_info")
    assert fs.judge(allowed) is None
    refused = fs.judge(
        Access(session, cwd, locate(cwd, ".columbina/permissions.yml"), "write", "video_info")
    )
    assert refused is not None
    assert refused.code == "PROTECTED"


@needs_git
async def test_protected_directory_links_remain_protected_from_a_subdirectory(
    ctx: Context, tmp_path: Path, registered_worktree: Path
) -> None:
    data = registered_worktree / "data"
    data.mkdir()
    link_directory(registered_worktree / ".columbina", data)
    cwd = registered_worktree / "src"
    sessions, fs, _ = await program(ctx, tmp_path)
    session = sessions.create(ctx, cwd)
    target = data / "settings"
    refusal = fs.judge(Access(session, cwd, locate(cwd, str(target)), "write", "write"))
    assert refusal is not None
    assert refusal.code == "PROTECTED"


async def program(ctx: Context, tmp_path: Path, **config: str) -> tuple[Sessions, Fs, Sandbox]:
    await ctx.plugin(columbina.session, {"root": tmp_path / "sessions"})
    await ctx.plugin(columbina.fs)
    await ctx.plugin(columbina.sandbox, config)
    return ctx.use(SESSIONS), ctx.use(FS), ctx.use(SANDBOX)


@pytest.fixture
def work(tmp_path: Path) -> Path:
    directory = tmp_path / "work"
    (directory / "sub").mkdir(parents=True)
    (directory / "a.txt").write_text("a")
    (tmp_path / "outside.txt").write_text("o")
    return directory


def modes_of(session: Session) -> list[str]:
    return [e.data.mode for e in session.events if isinstance(e.data, SandboxModeEvent)]


# The mode of a session


async def test_a_session_has_the_mode_of_the_config_until_its_log_names_one(
    ctx: Context, tmp_path: Path, work: Path
) -> None:
    sessions, _, sandbox = await program(ctx, tmp_path, mode="read-only")
    session = sessions.create(ctx, work)

    assert sandbox.mode(session) == "read-only"
    assert sandbox.recorded(session) is None

    sandbox.set_mode(session, "danger-full-access")

    assert sandbox.mode(session) == "danger-full-access"
    assert sandbox.recorded(session) == "danger-full-access"
    assert modes_of(session) == ["danger-full-access"]


async def test_the_mode_is_workspace_write_unless_the_config_says_otherwise(
    ctx: Context, tmp_path: Path, work: Path
) -> None:
    sessions, _, sandbox = await program(ctx, tmp_path)

    assert sandbox.mode(sessions.create(ctx, work)) == "workspace-write"


async def test_a_mode_that_the_log_names_already_is_not_written_again(
    ctx: Context, tmp_path: Path, work: Path
) -> None:
    sessions, _, sandbox = await program(ctx, tmp_path)
    session = sessions.create(ctx, work)

    sandbox.set_mode(session, "workspace-write")
    sandbox.set_mode(session, "workspace-write")
    sandbox.set_mode(session, "read-only")
    sandbox.set_mode(session, "read-only")
    sandbox.set_mode(session, "workspace-write")

    assert modes_of(session) == ["workspace-write", "read-only", "workspace-write"]


async def test_the_mode_of_the_config_is_written_once_it_is_set_by_name(
    ctx: Context, tmp_path: Path, work: Path
) -> None:
    # The log then names the mode, whatever a later config says.
    sessions, _, sandbox = await program(ctx, tmp_path, mode="read-only")
    session = sessions.create(ctx, work)

    sandbox.set_mode(session, "read-only")

    assert modes_of(session) == ["read-only"]


async def test_a_mode_that_does_not_exist_is_refused(
    ctx: Context, tmp_path: Path, work: Path
) -> None:
    sessions, _, sandbox = await program(ctx, tmp_path)
    session = sessions.create(ctx, work)
    mode: Mode = "write-everything"  # pyright: ignore[reportAssignmentType]

    with pytest.raises(ValidationError):
        sandbox.set_mode(session, mode)

    assert modes_of(session) == []
    with pytest.raises(ValidationError):
        await ctx.plugin(columbina.sandbox, {"mode": "write-everything"})


async def test_a_session_that_is_taken_up_again_has_the_mode_it_had(
    tmp_path: Path, work: Path
) -> None:
    first = Context()
    sessions, _, sandbox = await program(first, tmp_path)
    session = sessions.create(first, work, session_id="s-1")
    sandbox.set_mode(session, "read-only")
    await session.flush()
    await first.fiber.dispose()

    second = Context()
    try:
        sessions, _, sandbox = await program(second, tmp_path)
        resumed = sessions.resume(second, work, "s-1")

        assert sandbox.mode(resumed) == "read-only"
    finally:
        await second.fiber.dispose()


async def test_a_session_with_a_mode_can_be_read_by_a_program_without_the_sandbox(
    tmp_path: Path, work: Path
) -> None:
    first = Context()
    sessions, _, sandbox = await program(first, tmp_path)
    session = sessions.create(first, work, session_id="s-1")
    sandbox.set_mode(session, "read-only")
    await session.flush()
    await first.fiber.dispose()

    second = Context()
    try:
        await second.plugin(columbina.session, {"root": tmp_path / "sessions"})

        resumed = second.use(SESSIONS).resume(second, work, "s-1")

        assert not resumed.closed
    finally:
        await second.fiber.dispose()


# What the mode lets tools do to files


def by_definition(mode: Mode, kind: Kind, written: str) -> str | None:
    """The error code that an access is refused with, straight from what the modes mean."""
    inside = not written.startswith("..")
    protected = any(part.lower() in (".git", ".columbina") for part in written.split("/"))
    if kind == "read":
        return None if inside or mode == "danger-full-access" else "OUTSIDE_WORKING_DIRECTORY"
    if mode == "read-only":
        return "READ_ONLY"
    if mode == "danger-full-access":
        return None
    if protected:
        return "PROTECTED"
    return None if inside else "OUTSIDE_WORKING_DIRECTORY"


@pytest.fixture
async def seam(ctx: Context, tmp_path: Path, work: Path) -> tuple[Fs, Sandbox, Session]:
    sessions, fs, sandbox = await program(ctx, tmp_path)
    return fs, sandbox, sessions.create(ctx, work)


@pytest.mark.parametrize(("mode", "kind", "written"), list(itertools.product(MODES, KINDS, PATHS)))
def test_every_mode_allows_what_it_means_and_nothing_else(
    seam: tuple[Fs, Sandbox, Session], work: Path, mode: Mode, kind: Kind, written: str
) -> None:
    fs, sandbox, session = seam
    sandbox.set_mode(session, mode)

    refusal = fs.judge(Access(session, work, locate(work, written), kind, "probe"))

    assert (None if refusal is None else refusal.code) == by_definition(mode, kind, written)


def test_a_write_in_a_session_that_is_read_only_is_refused_in_words_that_say_so(
    seam: tuple[Fs, Sandbox, Session], work: Path
) -> None:
    fs, sandbox, session = seam
    sandbox.set_mode(session, "read-only")

    refusal = fs.judge(Access(session, work, locate(work, "a.txt"), "write", "probe"))

    assert refusal is not None
    assert refusal.reason == "The session is read-only, so a.txt cannot be written."


def test_a_write_into_a_protected_directory_is_refused_in_words_that_name_it(
    seam: tuple[Fs, Sandbox, Session], work: Path
) -> None:
    fs, _, session = seam

    refusal = fs.judge(Access(session, work, locate(work, "sub/.git/config"), "write", "probe"))

    assert refusal is not None
    assert refusal.reason == "sub/.git/config is in .git, which is not written in this mode."


@pytest.mark.parametrize("protected", [".git", ".columbina"])
def test_the_short_name_that_a_disk_keeps_for_a_protected_directory_leads_to_it(
    seam: tuple[Fs, Sandbox, Session], work: Path, protected: str
) -> None:
    fs, _, session = seam
    (work / protected).mkdir()
    short = short_name(work / protected)
    if short is None:
        pytest.skip("this disk keeps no short names")

    for written in (f"{short}/config", f"{short.lower()}/sub/new.txt", short):
        refusal = fs.judge(Access(session, work, locate(work, written), "write", "probe"))

        assert refusal is not None, written
        assert refusal.code == "PROTECTED", written


@pytest.mark.parametrize("protected", [".git", ".columbina"])
async def test_a_working_directory_inside_a_protected_directory_is_not_written(
    ctx: Context, tmp_path: Path, work: Path, protected: str
) -> None:
    sessions, fs, _ = await program(ctx, tmp_path)
    inner = work / protected / "hooks"
    inner.mkdir(parents=True)
    session = sessions.create(ctx, inner)

    refusal = fs.judge(Access(session, inner, locate(inner, "pre-commit"), "write", "probe"))

    assert refusal is not None
    assert refusal.code == "PROTECTED"
    assert refusal.reason == f"pre-commit is in {protected}, which is not written in this mode."
    assert fs.judge(Access(session, inner, locate(inner, "pre-commit"), "read", "probe")) is None


@pytest.mark.parametrize("protected", [".git", ".columbina"])
def test_what_a_protected_name_leads_to_is_protected_under_its_own_name_too(
    seam: tuple[Fs, Sandbox, Session], work: Path, protected: str
) -> None:
    # The directory that holds the history may lie somewhere else, with a link in its place.
    fs, _, session = seam
    (work / "kept" / "hooks").mkdir(parents=True)
    link_directory(work / protected, work / "kept")

    for written in ("kept/config", "kept/hooks/pre-commit", "kept", f"{protected}/config"):
        refusal = fs.judge(Access(session, work, locate(work, written), "write", "probe"))

        assert refusal is not None, written
        assert refusal.code == "PROTECTED", written
        assert f"is in {protected}, which" in refusal.reason
    assert fs.judge(Access(session, work, locate(work, "kept/config"), "read", "probe")) is None
    assert fs.judge(Access(session, work, locate(work, "kept2/config"), "write", "probe")) is None


def test_a_protected_name_that_leads_out_of_the_working_directory_protects_what_it_leads_to(
    seam: tuple[Fs, Sandbox, Session], work: Path, tmp_path: Path
) -> None:
    fs, sandbox, session = seam
    sandbox.set_mode(session, "workspace-write")
    (tmp_path / "elsewhere").mkdir()
    link_directory(work / ".git", tmp_path / "elsewhere")

    refusal = fs.judge(Access(session, work, locate(work, ".git/config"), "write", "probe"))

    assert refusal is not None
    assert refusal.code == "PROTECTED"


@needs_case_ignored
def test_what_a_protected_name_leads_to_is_protected_in_whatever_case_the_link_writes_it(
    seam: tuple[Fs, Sandbox, Session], work: Path, tmp_path: Path
) -> None:
    fs, sandbox, session = seam
    sandbox.set_mode(session, "workspace-write")
    (tmp_path / "Elsewhere").mkdir()
    link_directory(work / ".git", tmp_path / "ELSEWHERE")

    for written in (".git/config", str(tmp_path / "Elsewhere" / "config")):
        refusal = fs.judge(Access(session, work, locate(work, written), "write", "probe"))

        assert refusal is not None, written
        assert refusal.code == "PROTECTED", written


def test_a_change_of_the_mode_counts_from_the_next_access_on(
    seam: tuple[Fs, Sandbox, Session], work: Path
) -> None:
    fs, sandbox, session = seam
    access = Access(session, work, locate(work, "a.txt"), "write", "probe")
    assert fs.judge(access) is None

    sandbox.set_mode(session, "read-only")

    assert fs.judge(access) is not None


async def test_the_mode_of_one_session_is_not_the_mode_of_another(
    ctx: Context, tmp_path: Path, work: Path
) -> None:
    sessions, fs, sandbox = await program(ctx, tmp_path)
    strict, free = sessions.create(ctx, work), sessions.create(ctx, work)
    sandbox.set_mode(strict, "read-only")
    where = locate(work, "a.txt")

    assert fs.judge(Access(strict, work, where, "write", "probe")) is not None
    assert fs.judge(Access(free, work, where, "write", "probe")) is None


async def test_what_the_sandbox_registered_leaves_with_it(
    ctx: Context, tmp_path: Path, work: Path
) -> None:
    await ctx.plugin(columbina.session, {"root": tmp_path / "sessions"})
    await ctx.plugin(columbina.fs)
    fiber = await ctx.plugin(columbina.sandbox)
    fs = ctx.use(FS)
    session = ctx.use(SESSIONS).create(ctx, work)
    access = Access(session, work, locate(work, "a.txt"), "write", "probe")
    assert fs.judge(access) is None

    await fiber.dispose()

    refusal = fs.judge(access)
    assert refusal is not None
    assert refusal.code == "NOT_WRITABLE"


# Who confines commands


SAYS_WHERE_AND_WHAT = "import os, sys; print(os.getcwd()); print(sys.stdin.read().upper())"


class Jail:
    """A provider for these tests. It runs nothing: it keeps what it was asked for."""

    def __init__(self, strength: Strength, shell: str | None = None) -> None:
        self.holds: Strength = strength
        self.shell = shell
        self.asked: list[dict[str, object]] = []
        self.sessions: list[Session] = []

    def strength(self, session: Session) -> Strength:
        self.sessions.append(session)
        return self.holds

    def facts(self, session: Session) -> dict[str, str]:
        return {}

    def workdir(self, session: Session) -> str | None:
        return None

    async def run(
        self,
        argv: Sequence[str],
        *,
        session: Session,
        mode: Mode,
        cwd: Path,
        stdin: bytes | None,
        timeout_seconds: float,
        overflow: Callable[[], Writable] | None,
        max_overflow_bytes: int,
        expected: Strength,
    ) -> Completed:
        self.asked.append(
            {
                "argv": tuple(argv),
                "session": session,
                "mode": mode,
                "cwd": cwd,
                "stdin": stdin,
                "seconds": timeout_seconds,
                "overflow": overflow,
                "kept": max_overflow_bytes,
                "expected": expected,
            }
        )
        return Completed(
            exit_code=3,
            timed_out=False,
            output="held\n",
            output_bytes=5,
            omitted_bytes=0,
            saved_bytes=0,
        )


async def test_the_provider_that_holds_nothing_runs_a_command_as_it_is(
    ctx: Context, tmp_path: Path, work: Path
) -> None:
    sessions, _, sandbox = await program(ctx, tmp_path)
    session = sessions.create(ctx, work)

    done = await sandbox.run(
        [sys.executable, "-c", SAYS_WHERE_AND_WHAT],
        session=session,
        cwd=work,
        stdin=b"hi",
        timeout_seconds=60,
    )

    where, said = done.output.split()
    assert (done.exit_code, done.timed_out, said) == (0, False, "HI")
    assert Path(where).samefile(work)
    assert sandbox.strength(session) == "none"


async def test_the_provider_that_holds_nothing_stops_a_command_whose_time_is_up(
    ctx: Context, tmp_path: Path, work: Path
) -> None:
    sessions, _, sandbox = await program(ctx, tmp_path)
    session = sessions.create(ctx, work)

    # Long enough to be stopped, and short enough that a test which fails to stop it ends.
    done = await sandbox.run(
        [sys.executable, "-c", "import time; time.sleep(8)"],
        session=session,
        cwd=work,
        timeout_seconds=0.5,
    )

    assert (done.exit_code, done.timed_out) == (None, True)


async def test_the_provider_that_holds_nothing_gives_a_command_the_environment_for_commands(
    ctx: Context, tmp_path: Path, work: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    given: list[object] = []
    really_run: Any = process.run

    async def running(argv: Any, **options: Any) -> Any:
        given.append(options.get("env"))
        return await really_run(argv, **options)

    monkeypatch.setattr(process, "run", running)
    sessions, _, sandbox = await program(ctx, tmp_path)
    session = sessions.create(ctx, work)

    await sandbox.run([sys.executable, "-c", "pass"], session=session, cwd=work, timeout_seconds=60)

    # Not the environment of this program as it is: the one that every command gets.
    assert given == [shells.environment()]


async def test_a_provider_that_another_plugin_brings_runs_the_command_in_the_mode_of_the_session(
    ctx: Context, tmp_path: Path, work: Path
) -> None:
    jail = Jail("full")
    places: list[object] = []

    def apply(inner: Context, config: object) -> None:
        inner.use(SANDBOX).providers.add(inner, "jail", jail)

    def place() -> Writable:
        places.append(None)
        raise AssertionError("nothing is written in this test")

    sessions, _, sandbox = await program(ctx, tmp_path, provider="jail")
    session = sessions.create(ctx, work)
    sandbox.set_mode(session, "read-only")
    await ctx.plugin(Plugin("jail", apply, inject=(SANDBOX,)))

    done = await sandbox.run(
        ["python", "check.py"],
        session=session,
        cwd=work,
        stdin=b"x",
        timeout_seconds=7,
        overflow=place,
        max_overflow_bytes=99,
    )

    # What the provider gave back is what comes back, and it was told everything.
    assert (done.exit_code, done.output) == (3, "held\n")
    assert jail.asked == [
        {
            "argv": ("python", "check.py"),
            "session": session,
            "mode": "read-only",
            "cwd": work,
            "stdin": b"x",
            "seconds": 7,
            "overflow": place,
            "kept": 99,
            "expected": "none",
        }
    ]
    assert places == []
    # How well it holds is asked of the provider, for the session.
    assert sandbox.strength(session) == "full"
    assert jail.sessions == [session]


async def test_the_provider_that_holds_nothing_runs_commands_with_the_shell_of_this_machine(
    ctx: Context, tmp_path: Path
) -> None:
    _, _, sandbox = await program(ctx, tmp_path)

    assert sandbox.shell() is None


async def test_the_sandbox_tells_the_shell_of_the_place_where_its_provider_runs_commands(
    ctx: Context, tmp_path: Path
) -> None:
    _, _, sandbox = await program(ctx, tmp_path, provider="jail")
    # A provider that is not there runs nothing, in no shell.
    assert sandbox.shell() is None

    sandbox.providers.add(ctx, "jail", Jail("full", shell="bash"))

    assert sandbox.shell() == "bash"


async def test_what_a_provider_says_of_the_place_of_its_commands_is_what_the_sandbox_says(
    ctx: Context, tmp_path: Path, work: Path
) -> None:
    sessions, _, sandbox = await program(ctx, tmp_path, provider="holding")
    session = sessions.create(ctx, work)
    # A provider that is not there says nothing.
    assert sandbox.facts(session) == {}
    assert sandbox.workdir(session) is None

    sandbox.providers.add(
        ctx, "holding", Holding(told={"commands run in": "a box"}, at="/workspace")
    )

    assert sandbox.facts(session) == {"commands run in": "a box"}
    assert sandbox.workdir(session) == "/workspace"


async def test_the_provider_that_holds_nothing_runs_commands_here_and_says_nothing_more(
    ctx: Context, tmp_path: Path, work: Path
) -> None:
    sessions, fs, sandbox = await program(ctx, tmp_path)
    session = sessions.create(ctx, work)

    assert sandbox.facts(session) == {}
    assert sandbox.workdir(session) is None
    assert fs.locate(session, work, "/workspace/a.txt") == locate(work, "/workspace/a.txt")


async def test_the_file_tools_know_the_working_directory_by_the_name_it_has_where_commands_run(
    ctx: Context, tmp_path: Path, work: Path
) -> None:
    # A model reads that name in what its commands write, and gives it to the file tools.
    sessions, fs, sandbox = await program(ctx, tmp_path, provider="holding")
    sandbox.providers.add(ctx, "holding", Holding(at="/workspace"))
    session = sessions.create(ctx, work)

    where = fs.locate(session, work, "/workspace/sub/../a.txt")
    protected = fs.locate(session, work, "/workspace/.git/config")
    outside = fs.locate(session, work, "/workspace/../outside.txt")

    assert (where.path, where.relative) == (locate(work, "a.txt").path, "a.txt")
    # The rules are those of the file of this machine, and none is lost.
    codes = [
        None if refusal is None else refusal.code
        for refusal in (
            fs.judge(Access(session, work, place, "write", "probe"))
            for place in (where, protected, outside)
        )
    ]
    assert codes == [None, "PROTECTED", "OUTSIDE_WORKING_DIRECTORY"]


async def test_a_call_that_was_let_through_for_a_full_hold_is_run_as_one_that_expects_it(
    ctx: Context, tmp_path: Path, work: Path
) -> None:
    jail = Jail("full")
    sessions, _, sandbox = await program(ctx, tmp_path, provider="jail")
    sandbox.providers.add(ctx, "jail", jail)
    session, other = sessions.create(ctx, work), sessions.create(ctx, work)

    async def runs(of: Session, call_id: str | None) -> None:
        await sandbox.run(["true"], session=of, cwd=work, timeout_seconds=5, call_id=call_id)

    sandbox.expect(session, "call-1")
    await runs(other, "call-1")
    await runs(session, "call-2")
    await runs(session, None)
    await runs(session, "call-1")
    await runs(session, "call-1")

    # For that call of that session, and for one run of it.
    assert [asked["expected"] for asked in jail.asked] == ["none", "none", "none", "full", "none"]


async def test_the_provider_that_holds_nothing_does_not_run_what_was_let_through_for_a_hold(
    ctx: Context, tmp_path: Path, work: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    ran: list[object] = []

    async def running(argv: object, **options: object) -> object:
        ran.append(argv)
        raise AssertionError("no program is run in this test")

    monkeypatch.setattr(process, "run", running)
    sessions, _, sandbox = await program(ctx, tmp_path)
    session = sessions.create(ctx, work)
    sandbox.expect(session, "call-1")

    with pytest.raises(SandboxUnavailableError) as refused:
        await sandbox.run(["true"], session=session, cwd=work, timeout_seconds=5, call_id="call-1")

    assert str(refused.value) == (
        "it was let through without a question because commands were held fully, and they "
        "are held less well now. Call it again, and it is asked about"
    )
    assert ran == []


def test_what_stands_against_a_full_hold_is_named_if_it_is_known() -> None:
    assert str(held_less_well("a socket lies in the working directory, at agent.sock")) == (
        "it was let through without a question because commands were held fully, and now a "
        "socket lies in the working directory, at agent.sock. Call it again, and it is asked "
        "about"
    )


async def test_a_command_is_not_run_unconfined_in_the_place_of_a_provider_that_is_not_there(
    ctx: Context, tmp_path: Path, work: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    ran: list[object] = []

    async def running(argv: object, **options: object) -> object:
        ran.append(argv)
        raise AssertionError("no program is run in this test")

    monkeypatch.setattr(process, "run", running)
    sessions, _, sandbox = await program(ctx, tmp_path, provider="jail")
    session = sessions.create(ctx, work)

    with pytest.raises(SandboxUnavailableError, match="'jail' is not there"):
        await sandbox.run(["python", "check.py"], session=session, cwd=work, timeout_seconds=5)

    assert ran == []
    assert sandbox.strength(session) == "none"


NO_PROGRAM = (
    "commands are to run in containers, and no docker program was found on the search path. "
    "No command will run until there is one: install Docker, or name the program in the "
    "config of the sandbox"
)


async def test_a_sandbox_that_is_to_use_containers_says_at_once_that_it_finds_no_program(
    ctx: Context, tmp_path: Path, monkeypatch: pytest.MonkeyPatch, caplog: pytest.LogCaptureFixture
) -> None:
    monkeypatch.setenv("PATH", str(tmp_path / "empty"))

    with caplog.at_level(logging.WARNING, logger="columbina.sandbox"):
        await program(ctx, tmp_path, provider="docker")

    assert caplog.messages == [NO_PROGRAM]


async def test_a_docker_program_that_the_config_names_and_that_is_not_there_is_told_at_once(
    ctx: Context, tmp_path: Path, caplog: pytest.LogCaptureFixture
) -> None:
    named = str(tmp_path / "nowhere" / "docker")
    await ctx.plugin(columbina.session, {"root": tmp_path / "sessions"})
    await ctx.plugin(columbina.fs)

    with caplog.at_level(logging.WARNING, logger="columbina.sandbox"):
        await ctx.plugin(columbina.sandbox, {"provider": "docker", "docker": {"program": named}})

    assert caplog.messages == [
        f"commands are to run in containers with the docker program {named}, which is not "
        "there. No command will run until it is"
    ]


async def test_a_docker_program_that_is_there_is_found_and_not_run_when_the_sandbox_loads(
    ctx: Context, tmp_path: Path, monkeypatch: pytest.MonkeyPatch, caplog: pytest.LogCaptureFixture
) -> None:
    tools = tmp_path / "tools"
    tools.mkdir()
    planted = tools / ("docker.exe" if sys.platform == "win32" else "docker")
    # Nothing that could be run: whoever ran it would fail.
    planted.write_bytes(b"")
    planted.chmod(0o755)
    monkeypatch.setenv("PATH", str(tools))

    with caplog.at_level(logging.WARNING, logger="columbina.sandbox"):
        await program(ctx, tmp_path, provider="docker")

    assert caplog.messages == []


async def test_no_docker_program_is_looked_for_while_commands_run_on_this_machine(
    ctx: Context, tmp_path: Path, monkeypatch: pytest.MonkeyPatch, caplog: pytest.LogCaptureFixture
) -> None:
    monkeypatch.setenv("PATH", str(tmp_path / "empty"))

    with caplog.at_level(logging.WARNING, logger="columbina.sandbox"):
        await program(ctx, tmp_path)

    assert caplog.messages == []
    assert os.environ["PATH"] == str(tmp_path / "empty")


async def test_a_provider_leaves_with_the_plugin_that_brought_it(
    ctx: Context, tmp_path: Path, work: Path
) -> None:
    def apply(inner: Context, config: object) -> None:
        inner.use(SANDBOX).providers.add(inner, "jail", Jail("partial"))

    sessions, _, sandbox = await program(ctx, tmp_path, provider="jail")
    session = sessions.create(ctx, work)
    fiber = await ctx.plugin(Plugin("jail", apply, inject=(SANDBOX,)))
    assert sandbox.strength(session) == "partial"

    await fiber.dispose()

    assert list(sandbox.providers) == ["none", "docker"]
    with pytest.raises(SandboxUnavailableError):
        await sandbox.run(["python", "check.py"], session=session, cwd=work, timeout_seconds=5)


@pytest.mark.parametrize(
    ("tool", "path", "allowed"),
    [
        ("video_edit", ".columbina/studio", True),
        ("video_import", ".columbina/studio", True),
        ("edit", ".columbina/studio/story/t12.md", True),
        ("write", ".columbina/studio/story/t12.md", True),
        ("edit", ".columbina/studio/project.json", False),
        ("write", ".columbina/studio/engine.lock", False),
        ("video_edit", ".columbina/permissions.yml", False),
        ("video_edit", ".git", False),
        ("edit", ".columbina/studio/story/permissions.yml", False),
    ],
)
async def test_studio_exception_is_limited_to_engine_tools_and_story_files(
    ctx: Context,
    tmp_path: Path,
    work: Path,
    tool: str,
    path: str,
    allowed: bool,
) -> None:
    sessions, fs, sandbox = await program(ctx, tmp_path)
    session = sessions.create(ctx, work)
    access = Access(
        session=session, cwd=work, where=fs.locate(session, work, path), kind="write", tool=tool
    )
    assert (sandbox.restricts(access) is None) == allowed
    sandbox.set_mode(session, "read-only")
    refusal = sandbox.restricts(access)
    assert refusal is not None
    assert refusal.code == "READ_ONLY"


async def test_studio_link_cannot_make_agent_settings_writable(
    ctx: Context,
    tmp_path: Path,
    work: Path,
) -> None:
    (work / ".columbina").mkdir()
    (work / ".columbina" / "settings").mkdir()
    link_directory(work / ".columbina" / "studio", work / ".columbina" / "settings")
    sessions, fs, sandbox = await program(ctx, tmp_path)
    session = sessions.create(ctx, work)
    access = Access(
        session=session,
        cwd=work,
        where=fs.locate(session, work, ".columbina/studio"),
        kind="write",
        tool="video_edit",
    )
    refusal = sandbox.restricts(access)
    assert refusal is not None
    assert refusal.code == "PROTECTED"
