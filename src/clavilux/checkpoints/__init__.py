"""Checkpoints: the files of the working directory as they stood before each turn, to go back to.

This module is a plugin. Loading it has the working directory of every
conversation kept before each of its turns, and provides :data:`CHECKPOINTS`,
which goes back to one of them. The command ``/rewind`` is a plugin of its
own, see :mod:`clavilux.commands.rewind`.

**Where.** What is kept goes into a repository of git of its own, in the home
of the program, one for each working directory: ``checkpoints/<key>``. The
repository of the project, if there is one, is not touched: none of its
branches, its index or its stash. What the project ignores with its
``.gitignore`` is not kept, and neither is what is named in
:data:`EXCLUDED`, nor what lies in a repository inside the working directory.
Without git on the search path nothing is kept, and the log says so once. On
macOS a git without the Command Line Tools or Xcode behind it is no git.
git is not taken from the working directory, nor from what lies in it.

**When.** Before the first step of every turn of a conversation, and before
the files are taken back to an earlier turn, so that going back can be undone.
A subagent works within a turn of the conversation that delegated to it, and
what it changes is in the next checkpoint of that conversation. Each
checkpoint is written into the log, as :class:`CheckpointEvent`. Keeping one
takes so many seconds at most. A failed attempt is recorded for that turn
and the next turn tries again.

**Going back.** The files are put back as they stood: what was changed since
is changed back, what was made since is taken away, and what was taken away
is made again. What git does not keep is not touched, and neither is what lies
outside the working directory. A command that changed something elsewhere, a
database or a service, is not undone by this.
"""

import asyncio
import contextlib
import logging
import os
import re
import shutil
import stat
import sys
import time
from collections.abc import AsyncGenerator, Callable, Sequence
from dataclasses import dataclass
from pathlib import Path
from typing import ClassVar

from pydantic import BaseModel, Field

from clavilux import process, programs
from clavilux.agent import PRE_STEP, StepDecision, StepInfo
from clavilux.kernel import Context, Next, ServiceKey
from clavilux.session import SESSIONS, EventData, Session
from clavilux.session.lock import acquire
from clavilux.session.store import workspace_key

__all__ = [
    "CHECKPOINTS",
    "EXCLUDED",
    "CheckpointError",
    "CheckpointEvent",
    "CheckpointFailed",
    "Checkpoints",
    "Config",
    "apply",
    "checkpoints_of",
    "inject",
    "name",
]

name = "checkpoints"
inject = (SESSIONS,)

logger = logging.getLogger("clavilux.checkpoints")

_MEDIA = (
    "mp4",
    "m4v",
    "mov",
    "mkv",
    "webm",
    "avi",
    "flv",
    "wmv",
    "mxf",
    "mts",
    "m2ts",
    "mpg",
    "mpeg",
    "3gp",
    "vob",
    "wav",
    "aif",
    "aiff",
    "flac",
    "mp3",
    "ogg",
    "opus",
    "m4a",
    "aac",
    "wma",
    "caf",
    "ac3",
    "dng",
    "braw",
    "r3d",
    "arw",
    "cr2",
    "cr3",
    "nef",
)
# .ts is also TypeScript, so it must not be skipped by extension.
_MEDIA_PATHS = tuple(f":(exclude,icase)*.{ext}" for ext in _MEDIA)

EXCLUDED = (
    ".git/",
    ".clavilux/",
    # The same folder under the name that it had before, where a project keeps it.
    ".columbina/",
    "node_modules/",
    ".venv/",
    "venv/",
    "__pycache__/",
    ".pytest_cache/",
    ".mypy_cache/",
    ".ruff_cache/",
    ".DS_Store",
    *(f"*.{ext}" for ext in _MEDIA),
)
"""What is never kept, beside what the project ignores."""

_SETTINGS = (
    "-c",
    "core.autocrlf=false",
    "-c",
    "core.safecrlf=false",
    "-c",
    "core.longpaths=true",
    "-c",
    "core.quotepath=false",
)
"""What git is told every time: files are kept as they are, whatever the user set for git."""

_WHO = {
    "GIT_AUTHOR_NAME": "Clavilux",
    "GIT_AUTHOR_EMAIL": "checkpoints@clavilux.invalid",
    "GIT_COMMITTER_NAME": "Clavilux",
    "GIT_COMMITTER_EMAIL": "checkpoints@clavilux.invalid",
}


class CheckpointEvent(EventData):
    """The files of the working directory were kept.

    Attributes:
        turn: The turn before whose first step they were kept, or the turn
            that was the last one when they were kept before going back.
        commit: Where git keeps them.
        before_going_back: Whether they were kept because the files were
            about to be taken back to an earlier turn.
    """

    event_type: ClassVar[str] = "checkpoint"
    ignorable: ClassVar[bool] = True

    turn: int
    commit: str
    before_going_back: bool = False


class CheckpointFailed(EventData):
    """A turn began without a checkpoint."""

    event_type: ClassVar[str] = "checkpoint/failed"
    ignorable: ClassVar[bool] = True
    turn: int
    reason: str


class CheckpointError(Exception):
    """The files could not be kept or put back, and why."""


class _NoGitError(CheckpointError):
    """The installation lacks git."""


class Config(BaseModel):
    """The config of the plugin.

    Attributes:
        home: Where the repositories of the checkpoints are kept.
        seconds: How long keeping the files may take.
        orphan_days: Retain unused repositories for this long. Zero disables cleanup.
    """

    home: Path
    seconds: float = Field(default=30.0, gt=0)
    orphan_days: int = Field(default=90, ge=0)
    max_file_bytes: int = Field(default=32 * 1024 * 1024, ge=0)


@dataclass(frozen=True, slots=True)
class _Place:
    """The repository of the checkpoints of one working directory."""

    git: str
    repository: Path
    work: Path

    def argv(self, *arguments: str, made: bool = True) -> list[str]:
        """Return how git is run on the repository, or, before it is made, to make it."""
        if not made:
            return [self.git, *_SETTINGS, *arguments]
        return [
            self.git,
            *_SETTINGS,
            f"--git-dir={self.repository}",
            f"--work-tree={self.work}",
            *arguments,
        ]


def _environment() -> dict[str, str]:
    env = process.cleaned(os.environ)
    for variable in list(env):
        # Whatever says where git looks would send it to the repository of the project.
        if variable.upper().startswith("GIT_"):
            del env[variable]
    return {**env, **_WHO}


class Checkpoints:
    """Keeps the files of working directories, and puts them back."""

    __slots__ = ("_config", "_find", "_passed_over", "_previews")

    def __init__(self, config: Config, find: Callable[[Sequence[Path]], str | None]) -> None:
        self._config = config
        self._find = find
        self._passed_over: dict[Path, str] = {}
        self._previews: dict[str, tuple[str, str]] = {}

    def _place(self, cwd: Path) -> _Place:
        work = cwd.resolve()
        # A program that lies in the working directory could be put there by what runs there.
        git = self._find([work])
        if git is None:
            if sys.platform == "darwin":  # pragma: macos only
                raise _NoGitError(
                    "git is not installed, so no files are kept: run xcode-select --install, "
                    "or install git"
                )
            raise _NoGitError("git is not on the search path, so no files are kept")
        return _Place(git, self._config.home / workspace_key(work), work)

    async def _run(
        self, place: _Place, *arguments: str, made: bool = True, stdin: bytes | None = None
    ) -> str:
        """Run git on the repository of the checkpoints, and return what it wrote."""
        seconds = self._config.seconds
        try:
            done = await process.run(
                place.argv(*arguments, made=made),
                cwd=place.work,
                env=_environment(),
                timeout_seconds=seconds,
                stdin=stdin,
                max_output_bytes=4 * 1024 * 1024,
                streams="apart",
            )
        except OSError as error:
            raise CheckpointError(f"git could not be started: {error}") from None
        if done.timed_out:
            raise CheckpointError(f"git took more than {seconds:g} seconds")
        if done.exit_code != 0:
            said = (done.error_output or done.output).strip().splitlines()
            if any("index.lock" in line or "remove the file manually" in line for line in said):
                raise CheckpointError("The checkpoint index is busy. Wait and retry.")
            raise CheckpointError(f"git failed: {said[-1] if said else done.exit_code}")
        if done.omitted_bytes:
            raise CheckpointError("too many paths to list safely")
        return done.output if "-z" in arguments else done.output.strip()

    @contextlib.asynccontextmanager
    async def _locked(self, place: _Place) -> AsyncGenerator[None, None]:
        """Keep the private index exclusive across conversations and processes."""
        try:
            place.repository.parent.mkdir(parents=True, exist_ok=True, mode=0o700)
            path = place.repository.with_name(place.repository.name + ".lock")
            until = asyncio.get_running_loop().time() + self._config.seconds
            while (lock := acquire(path)) is None:
                if asyncio.get_running_loop().time() >= until:
                    raise CheckpointError("another conversation is still saving its files")
                await asyncio.sleep(0.05)
            try:
                index_lock = place.repository / "index.lock"
                # This is our private git directory. A terminated add can leave its
                # index lock behind, even after the operating system released our lock.
                if index_lock.exists():
                    # A git child may briefly outlive its owner. Never remove its
                    # lock while it can still be within the command timeout.
                    if time.time() - index_lock.stat().st_mtime < self._config.seconds:
                        raise CheckpointError("the checkpoint index is busy. Retry later")
                    index_lock.unlink(missing_ok=True)
                try:
                    yield
                finally:
                    index_lock.unlink(missing_ok=True)
            finally:
                lock.release()
        except OSError as error:
            raise CheckpointError(f"cannot use the checkpoint repository: {error}") from error

    async def _ready(self, place: _Place) -> None:
        """Make the repository of a working directory, if it is not there."""
        if not (place.repository / "HEAD").is_file():
            place.repository.mkdir(parents=True, exist_ok=True, mode=0o700)
            await self._run(place, "init", "--bare", "--quiet", str(place.repository), made=False)
        info = place.repository / "info"
        info.mkdir(exist_ok=True)
        exclude = info / "exclude"
        rules = "\n".join(EXCLUDED) + "\n"
        if not exclude.is_file() or exclude.read_text(encoding="utf-8") != rules:
            # Old checkpoints may have tracked media. Rebuild just the private
            # index so subsequent adds omit them without touching work files.
            await self._run(place, "read-tree", "--empty")
            exclude.write_text(rules, encoding="utf-8")

    def _oversized(self, place: _Place, paths: str) -> set[str]:
        skipped: set[str] = set()
        for name in paths.split("\0"):
            if not name:
                continue
            try:
                if (place.work / name).lstat().st_size > self._config.max_file_bytes:
                    skipped.add(name)
            except FileNotFoundError:
                continue
        return skipped

    async def _stage(self, place: _Place) -> None:
        await self._ready(place)
        omitted: set[str] = set()
        if self._config.max_file_bytes:
            paths = await self._run(
                place,
                "ls-files",
                "--modified",
                "--others",
                "--exclude-standard",
                "-z",
                "--",
                ".",
                *_MEDIA_PATHS,
            )
            omitted = await asyncio.to_thread(self._oversized, place, paths)
        if not omitted:
            await self._run(place, "add", "--all", "--", ".", *_MEDIA_PATHS)
            return
        exclude = [*list(_MEDIA_PATHS), *(f":(exclude,literal){name}" for name in omitted)]
        await self._run(
            place,
            "add",
            "--all",
            "--pathspec-from-file=-",
            "--pathspec-file-nul",
            stdin=b".\0" + b"".join(path.encode() + b"\0" for path in exclude),
        )

    async def keep(self, cwd: Path) -> str:
        """Keep the files of a working directory, and return where they are kept.

        Raises:
            CheckpointError: They could not be kept.
        """
        place = self._place(cwd)
        async with self._locked(place):
            return await self._keep(place)

    async def _keep(self, place: _Place) -> str:
        await self._stage(place)
        return await self._commit(place)

    async def _commit(self, place: _Place) -> str:
        await self._run(
            place, "commit", "--quiet", "--allow-empty", "--no-verify", "-m", "checkpoint"
        )
        return await self._run(place, "rev-parse", "HEAD")

    async def go_back(self, cwd: Path, commit: str) -> None:
        """Put the files of a working directory back as they were kept.

        The files have to have been kept just before, so that what was made
        since is known and is taken away.

        Raises:
            CheckpointError: They could not be put back.
        """
        place = self._place(cwd)
        changed = await self.changed(cwd, commit)
        if changed:
            await self._run(
                place,
                "--literal-pathspecs",
                "restore",
                "--worktree",
                "--staged",
                f"--source={commit}",
                "--pathspec-from-file=-",
                "--pathspec-file-nul",
                stdin=b"".join(name.encode() + b"\0" for name in changed),
            )

    async def changed(self, cwd: Path, commit: str) -> list[str]:
        """Return the files that differ between what was kept and what is there now.

        Raises:
            CheckpointError: git could not tell.
        """
        place = self._place(cwd)
        said = await self._run(
            place,
            "diff",
            "--cached",
            "--name-only",
            "--no-renames",
            "-z",
            commit,
            "--",
            ".",
            *_MEDIA_PATHS,
        )
        skipped = (
            await asyncio.to_thread(self._oversized, place, said)
            if self._config.max_file_bytes
            else set[str]()
        )
        return [name for name in said.split("\0") if name and name not in skipped]

    async def preview(self, session: Session, cwd: Path, commit: str) -> list[str]:
        """List precisely the paths a restore will touch, including newly made files."""
        place = self._place(cwd)
        async with self._locked(place):
            await self._stage(place)
            files = await self.changed(cwd, commit)
            # A second edit to a listed file must invalidate consent too. Use
            # git's index snapshot identity, which covers names and contents.
            self._previews[session.id] = (commit, await self._run(place, "write-tree"))
            return files

    async def restore(
        self, session: Session, cwd: Path, commit: str, turn: int
    ) -> tuple[list[str], CheckpointEvent | None]:
        """Save the undo point, then restore while no other checkpoint can replace the index."""
        place = self._place(cwd)
        async with self._locked(place):
            preview = self._previews.pop(session.id, None)
            if preview is None or preview[0] != commit:
                raise CheckpointError("preview and confirm the files before restoring them")
            await self._stage(place)
            if await self._run(place, "write-tree") != preview[1]:
                raise CheckpointError("the working files changed. Review them again")
            changed = await self.changed(cwd, commit)
            if not changed:
                return [], None
            now = await self._commit(place)
            undo = CheckpointEvent(turn=turn, commit=now, before_going_back=True)
            session.append(undo)
            try:
                await self.go_back(cwd, commit)
            except CheckpointError as error:
                try:
                    await self._stage(place)
                    altered = await self.changed(cwd, now)
                except CheckpointError:
                    raise CheckpointError(
                        f"{error}. Some files may have changed. /rewind back recovers the originals"
                    ) from error
                if altered:
                    raise CheckpointError(
                        f"{error}. Already changed: {', '.join(altered)}. "
                        "/rewind back recovers the originals"
                    ) from error
                raise
            return changed, undo

    async def before_a_step(
        self, info: StepInfo, proceed: Next[StepInfo, StepDecision]
    ) -> StepDecision:
        """Keep the files before the first step of a turn of a conversation."""
        session = info.agent.session
        if info.step == 1 and session.delegation_depth == 0:
            await self._kept_for(session, info.agent.spec.cwd, info.turn)
        return await proceed(info)

    async def _kept_for(self, session: Session, cwd: Path, turn: int) -> None:
        self._previews.pop(session.id, None)
        if cwd in self._passed_over:
            session.append(CheckpointFailed(turn=turn, reason=self._passed_over[cwd]))
            return
        try:
            commit = await self.keep(cwd)
        except CheckpointError as error:
            if isinstance(error, _NoGitError):
                self._passed_over[cwd] = str(error)
            session.append(CheckpointFailed(turn=turn, reason=str(error)))
            logger.warning("no checkpoint for turn %s in %s: %s", turn, cwd, error)
            return
        session.append(CheckpointEvent(turn=turn, commit=commit))


def checkpoints_of(session: Session) -> Sequence[CheckpointEvent]:
    """Return the checkpoints of a session, in the order in which they were kept."""
    return [event.data for event in session.events if isinstance(event.data, CheckpointEvent)]


CHECKPOINTS = ServiceKey[Checkpoints]("checkpoints")
"""What keeps the files of working directories, and puts them back."""


def _git(outside: Sequence[Path] = ()) -> str | None:
    """Return the program git, from no directory that ``outside`` names."""
    return programs.found("git", os.environ.get("PATH", ""), outside=outside)


def _ordinary(path: Path) -> bool:
    """Never enter a link or a Windows reparse point during retention cleanup."""
    info = path.lstat()
    return not stat.S_ISLNK(info.st_mode) and not (
        getattr(info, "st_file_attributes", 0) & stat.FILE_ATTRIBUTE_REPARSE_POINT
    )


def _orphan(repository: Path, sessions: Path, cutoff: float) -> bool:
    # A missing sessions root may be temporary. Never interpret it as an empty inventory.
    if not sessions.is_dir() or not _ordinary(sessions):
        return False
    directory = sessions / repository.name
    try:
        directory.lstat()
    except FileNotFoundError:
        pass
    else:
        if not _ordinary(directory) or not directory.is_dir() or any(directory.iterdir()):
            return False
    if not _ordinary(repository) or repository.stat().st_mtime >= cutoff:
        return False
    allowed = {
        "branches",
        "config",
        "description",
        "HEAD",
        "hooks",
        "index",
        "info",
        "objects",
        "refs",
        "logs",
        "COMMIT_EDITMSG",
        "packed-refs",
        "shallow",
    }
    if any(child.name not in allowed or not _ordinary(child) for child in repository.iterdir()):
        return False
    # A private bare repository has our exact exclusion list and a private worktree index.
    exclude = repository / "info" / "exclude"
    if not _ordinary(exclude) or exclude.read_text(encoding="utf-8") not in {
        "\n".join(EXCLUDED) + "\n",
        "\n".join(EXCLUDED[: -len(_MEDIA)]) + "\n",
    }:
        return False
    if not (repository / "HEAD").is_file() or not (repository / "index").is_file():
        return False
    pending = [repository]
    while pending:
        for item in pending.pop().iterdir():
            if not _ordinary(item) or item.stat().st_mtime >= cutoff or item.name.endswith(".lock"):
                return False
            if item.is_dir():
                pending.append(item)
    return True


def _retire(config: Config, sessions: Path) -> None:
    """Sweep only the standard sibling stores, under the same lock used by keep and restore."""
    home = config.home
    if not config.orphan_days or home.name != "checkpoints" or sessions != home.parent / "sessions":
        return
    cutoff = time.time() - config.orphan_days * 86400
    try:
        if not home.is_dir() or not _ordinary(home):
            return
        candidates = list(home.iterdir())
    except OSError:
        return
    removed = 0
    for repository in candidates:
        if not re.fullmatch(r"[A-Za-z0-9-]{1,71}-[0-9a-f]{8}", repository.name):
            continue
        try:
            if not repository.is_dir() or repository.stat().st_mtime >= cutoff:
                continue
            lock = acquire(home / (repository.name + ".lock"))
            if lock is None:
                continue
            try:
                if _orphan(repository, sessions, cutoff):
                    shutil.rmtree(repository)
                    removed += 1
                    if removed >= 4:
                        break
            finally:
                lock.release()
        except (OSError, UnicodeError) as error:
            logger.debug("Skipping stale checkpoint %s: %s", repository, error)


def apply(ctx: Context, config: Config) -> None:
    """Keep the files before every turn, where there is git, and say once where there is none."""
    ctx.use(SESSIONS).declare(ctx, CheckpointEvent)
    ctx.use(SESSIONS).declare(ctx, CheckpointFailed)
    checkpoints = Checkpoints(config, _git)
    ctx.provide(CHECKPOINTS, checkpoints)
    ctx.on(PRE_STEP, checkpoints.before_a_step)
    sessions = ctx.use(SESSIONS).root
    if sessions is not None and config.orphan_days:
        sweep = asyncio.ensure_future(asyncio.to_thread(_retire, config, sessions))

        async def finish() -> None:
            await sweep

        ctx.effect(lambda: finish)
