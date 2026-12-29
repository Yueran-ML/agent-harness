"""A working directory of its own for a task: a worktree of git, beside the project.

A task that runs in a worktree of its own changes no file that the user works on, and two tasks
that run at once change none of each other's. :func:`made` makes one for a task in the project
of a directory, in ``.clavilux/worktrees/<name>``, on a branch ``clavilux/<name>`` that begins
where the project is now. git is told to pass the directory of the worktrees over, in the file
of the repository that nobody shares, so the project shows nothing new.

A worktree holds the files that git keeps. What the project holds besides, such as a file of
settings with secrets or the packages that were installed, it does not, unless the project
lists it in ``.worktreeinclude``: a pattern on each line, as ``Path.glob`` reads it, from the top
of the project. Of what the patterns find, what git passes over is copied into the worktree.

When the task is done, :func:`merged` takes its work into the branch that the project is on, and
the worktree and its branch go away. What was not committed yet is committed first. Where the
work cannot be merged, nothing changes. :func:`removed` takes a worktree away with its branch,
and its work with them.
"""

from __future__ import annotations

import fnmatch
import json
import logging
import os
import re
import shutil
import stat
import subprocess
import sys
import tempfile
from collections.abc import Sequence
from dataclasses import dataclass
from functools import lru_cache
from pathlib import Path
from typing import BinaryIO, cast

from clavilux import former, process, programs
from clavilux.fs import bound
from clavilux.project import root_of

__all__ = [
    "BRANCHES",
    "IDENTITY",
    "INCLUDE",
    "PLACE",
    "Merge",
    "Worktree",
    "WorktreeError",
    "adopted",
    "already_merged",
    "changed",
    "commit_of",
    "committed",
    "common_top",
    "copy_size",
    "head",
    "identified",
    "landing",
    "listed",
    "made",
    "merged",
    "merged_into",
    "named",
    "registered",
    "registered_root",
    "removed",
    "repaired",
    "unlinked",
]

PLACE = Path(".clavilux") / "worktrees"
"""Where the worktrees of a project are, from its top."""

BRANCHES = "clavilux/"
"""What the name of the branch of a worktree begins with."""

_OURS = (BRANCHES, former.BRANCHES)
"""What the branch of a worktree began with, under each name of the program."""

INCLUDE = ".worktreeinclude"
"""The file of a project that lists what a worktree is given of what git passes over."""

_SECONDS = 300.0
"""How long one run of git may take."""

_LONGEST = 40
"""How many characters the name of a worktree has at most."""

_ELSEWHERE = ("GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_COMMON_DIR")
"""What would send git to another repository than that of the directory."""


class WorktreeError(Exception):
    """What was asked of a worktree cannot be done; retained names any unfinished checkout."""

    def __init__(self, message: str, *, retained: Worktree | None = None) -> None:
        super().__init__(message)
        self.retained = retained


@dataclass(frozen=True, slots=True)
class Worktree:
    """The worktree of a task.

    Attributes:
        name: The name of the worktree.
        path: Where it is.
        branch: The branch that it is on.
        copied: What it was given of what git passes over, from the top of the project, when it
            was made. Empty for a worktree that was listed.
        copied_bytes: Bytes actually copied during successful creation; zero when only listed.
    """

    name: str
    path: Path
    branch: str
    copied: tuple[str, ...] = ()
    copied_bytes: int = 0


def _unsafe_config(text: str) -> str | None:
    """Name an effective Git setting that could launch another host program."""
    scope = ""
    for record in text.split("\0"):
        if record in {"local", "worktree", "system", "global", "command", "unknown"}:
            scope = record
            continue
        key, _, value = record.partition("\n")
        key = key.casefold()
        if not value.strip():
            continue
        external = (
            key in {"diff.external", "gpg.program"}
            or (key.startswith("filter.") and key.endswith((".clean", ".smudge", ".process")))
            or (key.startswith("merge.") and key.endswith(".driver"))
            or (key.startswith("diff.") and key.endswith((".command", ".textconv")))
            or (key.startswith("gpg.") and key.endswith(".program"))
            or (key == "core.fsmonitor" and value.casefold() not in {"true", "false", "0", "1"})
        )
        if scope in {"system", "global"} and (key, value.strip()) in {
            ("filter.lfs.process", "git-lfs filter-process"),
            ("filter.lfs.clean", "git-lfs clean -- %f"),
            ("filter.lfs.smudge", "git-lfs smudge -- %f"),
            ("diff.astextplain.textconv", "astextplain"),
        }:
            continue
        if external:
            return key
    return None


def _tried(git: str, where: Path, *arguments: str) -> tuple[bool, str, str]:
    """Run git in a directory, and return whether it did it, what it wrote, and what it said.

    Raises:
        WorktreeError: git could not be run.
    """
    env = {
        name: value
        for name, value in process.cleaned(os.environ).items()
        if name.upper()
        not in (*_ELSEWHERE, "GIT_CONFIG", "GIT_CONFIG_PARAMETERS", "GIT_CONFIG_COUNT")
        and not name.upper().startswith(("GIT_CONFIG_KEY_", "GIT_CONFIG_VALUE_"))
    }
    try:
        with tempfile.TemporaryDirectory(prefix="clavilux-empty-hooks-") as hooks:
            # This directory is created by us, never taken from the repository.
            command = [
                git,
                "--no-pager",
                "-c",
                f"core.hooksPath={hooks}",
                "-c",
                "commit.gpgSign=false",
                "-c",
                "tag.gpgSign=false",
                "-c",
                "merge.verifySignatures=false",
                "-c",
                "core.fsmonitor=false",
                "-c",
                "core.quotepath=false",
            ]

            def invoke(parts: Sequence[str]) -> subprocess.CompletedProcess[str]:
                return subprocess.run(
                    [*command, *parts],
                    cwd=where,
                    env={**env, "GIT_TERMINAL_PROMPT": "0", "GIT_MERGE_AUTOEDIT": "no"},
                    capture_output=True,
                    text=True,
                    encoding="utf-8",
                    errors="replace",
                    check=False,
                    stdin=subprocess.DEVNULL,
                    timeout=_SECONDS,
                )

            # Inspect the unmodified setting of fsmonitor too; the actual command above
            # disables it even while the inspection is taking place.
            settings = invoke(("config", "--null", "--show-scope", "--list", "--includes"))
            if settings.returncode != 0:
                raise WorktreeError(
                    "Git configuration cannot be inspected. Check its config files."
                )
            unsafe = _unsafe_config(settings.stdout)
            if unsafe is not None:
                raise WorktreeError(
                    f"Automatic Git operations refuse {unsafe}, which can run a host program. "
                    "Disable that setting for this repository before trying again."
                )
            done = invoke(arguments)
    except (OSError, subprocess.TimeoutExpired) as error:
        raise WorktreeError(f"git could not be run: {error}") from None
    said = (done.stderr or done.stdout).strip().splitlines()
    return done.returncode == 0, done.stdout.strip(), said[-1] if said else str(done.returncode)


def _git(git: str, where: Path, *arguments: str) -> str:
    """Run git in a directory, and return what it wrote.

    Raises:
        WorktreeError: git could not be run, or it failed.
    """
    done, wrote, said = _tried(git, where, *arguments)
    if not done:
        raise WorktreeError(f"git failed: {said}")
    return wrote


def _common(git: str, cwd: Path) -> Path:
    """Return the directory of git that the worktrees of the project of ``cwd`` share.

    Raises:
        WorktreeError: ``cwd`` is in no repository of git.
    """
    if not cwd.is_dir():
        raise WorktreeError(f"{cwd} is not a directory")
    done, wrote, _ = _tried(git, cwd, "rev-parse", "--git-common-dir")
    if not done:
        raise WorktreeError(f"{cwd} is in no repository of git")
    return (cwd / wrote).resolve()


def _top(git: str, cwd: Path) -> Path:
    """Return the top of the project of ``cwd``: of its first worktree, if it is in another."""
    common = _common(git, cwd)
    if common.name != ".git":
        raise WorktreeError(f"the repository of {cwd} has no working directory of its own")
    return common.parent


def common_top(cwd: Path) -> Path:
    """Return the common checkout root, or the project root when there is no Git repository.

    This is metadata, never a choice of merge target. A linked checkout's own
    root and HEAD still come from that checkout.
    """
    top = root_of(cwd.resolve())
    marker = top / ".git"
    if not os.path.lexists(marker):
        return top
    if not _plain(marker):
        raise WorktreeError(f"{marker} is reached through a link")
    if marker.is_dir():
        return top
    pointer, _ = _line(marker)
    if not pointer.startswith("gitdir: "):
        raise WorktreeError(f"{marker} is not a Git worktree pointer")
    member = _absolute(top / pointer.removeprefix("gitdir: "))
    if not _plain(member):
        raise WorktreeError(f"{member} is reached through a link")
    if not (member / "commondir").is_file():
        raise WorktreeError(
            f"{top} may be a Git submodule. Start the workflow in the main checkout."
        )
    common, _ = _line(member / "commondir")
    shared = _absolute(member / common)
    if shared.name != ".git" or not _plain(shared) or not shared.is_dir():
        raise WorktreeError(f"{member} does not name a common repository working root")
    back, _ = _line(member / "gitdir")
    if member.parent != shared / "worktrees" or _absolute(member / back) != marker:
        raise WorktreeError(f"{top} does not have a matching common-repository registration")
    return shared.parent


def _checkout(git: str, cwd: Path) -> Path:
    top = Path(_git(git, cwd, "rev-parse", "--show-toplevel")).resolve()
    if common_top(top) != _top(git, top):
        raise WorktreeError(f"{top} does not match its common repository")
    return top


def _absolute(path: Path) -> Path:
    """Normalize dots without resolving a link before its lstat check."""
    return Path(os.path.abspath(path))  # noqa: PTH100 - resolve would follow unchecked links.


def _link(status: os.stat_result) -> bool:
    if sys.platform == "win32":  # pragma: windows only
        return bool(status.st_file_attributes & stat.FILE_ATTRIBUTE_REPARSE_POINT)
    return stat.S_ISLNK(status.st_mode)  # pragma: posix only


def _plain(path: Path) -> bool:
    """Whether every existing component is an ordinary file or directory, without links."""
    for piece in (*reversed(path.parents), path):
        try:
            status = piece.lstat()
        except FileNotFoundError:
            continue
        if _link(status):
            return False
    return True


def _identity(path: Path) -> tuple[int, int, int, int, int]:
    status = path.lstat()
    if _link(status):
        raise WorktreeError(f"{path} is a link, not Git registration data")
    return status.st_dev, status.st_ino, status.st_mtime_ns, status.st_ctime_ns, status.st_size


def _line(path: Path) -> tuple[str, tuple[int, int, int, int, int]]:
    identity = _identity(path)
    if not stat.S_ISREG(path.lstat().st_mode):
        raise WorktreeError(f"{path} is not a regular Git registration file")
    file, _ = bound.open_for_reading(path)
    with file:
        raw = file.read(8193)
    if len(raw) > 8192 or _identity(path) != identity:
        raise WorktreeError(f"{path} changed or is too large for Git registration")
    lines = raw.decode("utf-8").splitlines()
    if len(lines) != 1:
        raise WorktreeError(f"{path} is not one line of Git registration")
    return lines[0], identity


@lru_cache(maxsize=128)
def _registered(
    root: Path,
    common_id: tuple[int, int, int, int, int],
    pointer_id: tuple[int, int, int, int, int],
    pointer: str,
    member_id: tuple[int, int, int, int, int],
    back_id: tuple[int, int, int, int, int],
    back: str,
) -> bool:
    """Cache a registration only with the current identities and contents of both pointers."""
    top = root.parent.parent.parent
    written = pointer.removeprefix("gitdir: ")
    member = _absolute(root / written)
    return (
        pointer.startswith("gitdir: ")
        and member.parent == top / ".git" / "worktrees"
        and _absolute(member / back) == root / ".git"
    )


def registered_root(cwd: Path) -> Path | None:
    """Find the nearest registered task worktree ancestor, validating Git's pointers anew."""
    cwd = _absolute(cwd)
    try:
        if not _plain(cwd):
            return None
        for root in (cwd, *cwd.parents):
            if root.parent.name != "worktrees" or root.parent.parent.name not in former.FOLDERS:
                continue
            common = root.parent.parent.parent / ".git"
            if not _plain(common) or not common.is_dir():
                return None
            pointer, pointer_id = _line(root / ".git")
            if not pointer.startswith("gitdir: "):
                return None
            member = _absolute(root / pointer.removeprefix("gitdir: "))
            if member.parent != common / "worktrees" or not _plain(member) or not member.is_dir():
                return None
            back, back_id = _line(member / "gitdir")
            if _registered(
                root, _identity(common), pointer_id, pointer, _identity(member), back_id, back
            ):
                return root
            return None
    except (OSError, UnicodeDecodeError, WorktreeError):
        return None
    return None


def registered(root: Path) -> bool:
    """Whether this directory is in a task worktree registered by the common repository."""
    return registered_root(root) is not None


def _unlink(parent: bound.Directory, name: str, status: os.stat_result) -> None:
    """Unlink one file or known link, without changing any target's attributes."""
    directory = False
    if sys.platform == "win32" and _link(status):  # pragma: windows only
        if status.st_reparse_tag not in (
            stat.IO_REPARSE_TAG_MOUNT_POINT,
            stat.IO_REPARSE_TAG_SYMLINK,
        ):
            raise WorktreeError(
                f"{parent.path / name} has an unknown reparse tag; it was not traversed"
            )
        directory = bool(status.st_file_attributes & stat.FILE_ATTRIBUTE_DIRECTORY)
    parent.unlink(name, directory=directory)


def unlinked(path: Path) -> list[str]:
    """Remove links within a worktree without entering them; refuse unknown Windows tags."""
    path = _absolute(path)
    if not _plain(path.parent):
        raise WorktreeError(f"{path} has a link on the way to it")
    removed: list[str] = []

    def visit(parent: bound.Directory, name: str, relative: Path) -> None:
        status = parent.status(name)
        if _link(status):
            _unlink(parent, name, status)
            removed.append(relative.as_posix())
        elif stat.S_ISDIR(status.st_mode):
            # Keep both this directory and its parent held until every removal
            # finishes; listing alone would release the protection too early.
            with parent.child(name) as directory:
                if not os.path.samestat(status, directory.stat()):
                    raise bound.MovedError(f"{parent.path / name} changed before traversal")
                for child in directory.names():
                    visit(directory, child, relative / child)

    try:
        with bound.held_directory(path.parent) as parent:
            visit(parent, path.name, Path())
    except OSError as error:
        raise WorktreeError(f"Links in {path} could not be removed: {error}") from None
    return removed


def _erase(parent: bound.Directory, name: str) -> None:
    """Delete a single entry, holding every directory until its children are gone."""
    status = parent.status(name)
    if _link(status) or not stat.S_ISDIR(status.st_mode):
        _unlink(parent, name, status)
        return
    with parent.child(name) as directory:
        identity = directory.stat()
        if not os.path.samestat(status, identity):
            raise bound.MovedError(f"{parent.path / name} changed before removal")
        for child in directory.names():
            _erase(directory, child)
    if not os.path.samestat(identity, parent.status(name)):
        raise bound.MovedError(f"{parent.path / name} changed during removal")
    parent.unlink(name, directory=True)


def _restore(
    parent: bound.Directory, name: str, identity: os.stat_result, keep: dict[str, bytes]
) -> None:
    """Restore retry pointers only in the same directory, never in a replacement."""
    try:
        parent.status(name)
    except FileNotFoundError:
        return
    with parent.child(name) as directory:
        if not os.path.samestat(identity, directory.stat()):
            raise bound.MovedError(f"{parent.path / name} changed during removal")
        for filename, data in keep.items():
            try:
                directory.status(filename)
            except FileNotFoundError:
                directory.write_new(filename, data)


def _erase_tree(
    path: Path, keep: dict[str, bytes], identity: os.stat_result, *, check_lock: bool = False
) -> None:
    """Remove an anchored tree; keep registration pointers until all other entries go."""
    with bound.held_directory(path.parent) as parent:
        erased: dict[str, bytes] = {}
        try:
            with parent.child(path.name) as directory:
                if not os.path.samestat(identity, directory.stat()):
                    raise bound.MovedError(f"{path} changed before removal")
                names = directory.names()
                if check_lock and "locked" in names:
                    raise WorktreeError(f"{path} is a locked worktree; unlock it first")
                for name, data in keep.items():
                    if directory.read_bytes(name, len(data) + 1) != data:
                        raise WorktreeError(
                            f"Git registration {path / name} changed before removal"
                        )
                for name in names:
                    if name not in keep:
                        _erase(directory, name)
                for name, data in keep.items():
                    if directory.read_bytes(name, len(data) + 1) != data:
                        raise WorktreeError(
                            f"Git registration {path / name} changed during removal"
                        )
                    _erase(directory, name)
                    erased[name] = data
            if not os.path.samestat(identity, parent.status(path.name)):
                raise bound.MovedError(f"{path} changed during removal")
            parent.unlink(path.name, directory=True)
        except (OSError, WorktreeError) as error:
            try:
                if erased:
                    _restore(parent, path.name, identity, erased)
            except (OSError, WorktreeError) as restoring:
                raise WorktreeError(
                    f"{path} could not be removed: {error}; "
                    f"its registration could not be restored: {restoring}"
                ) from error
            raise WorktreeError(f"{path} could not be removed: {error}") from error


def _removal_admin(top: Path, worktree: Worktree) -> tuple[Path, dict[str, bytes], os.stat_result]:
    """Find only this branch's exact registration, also after a partial removal."""
    common = top / ".git"
    if not _plain(common):
        raise WorktreeError(f"{common} has linked Git metadata")
    matches: list[tuple[Path, dict[str, bytes], os.stat_result]] = []

    def line(directory: bound.Directory, name: str) -> tuple[str, bytes]:
        raw = directory.read_bytes(name, 8193)
        lines = raw.decode("utf-8").splitlines()
        if len(raw) > 8192 or len(lines) != 1:
            raise WorktreeError(f"{directory.path / name} is not one line of Git registration")
        return lines[0], raw

    with bound.held_directory(common / "worktrees") as entries:
        if os.path.lexists(worktree.path):
            pointer, _ = _line(worktree.path / ".git")
            member = _absolute(worktree.path / pointer.removeprefix("gitdir: "))
            if not pointer.startswith("gitdir: ") or member.parent != entries.path:
                raise WorktreeError(f"{worktree.path} no longer names its Git registration")
            names = (member.name,)
        else:
            names = entries.names()
        for name in names:
            member = entries.path / name
            try:
                with entries.child(name) as directory:
                    back, back_raw = line(directory, "gitdir")
                    if _absolute(member / back) != worktree.path / ".git":
                        continue
                    branch, branch_raw = line(directory, "HEAD")
                    if branch != f"ref: refs/heads/{worktree.branch}":
                        raise WorktreeError(f"{member} no longer registers {worktree.branch}")
                    if "locked" in directory.names():
                        raise WorktreeError(
                            f"{worktree.path} is a locked worktree; unlock it first"
                        )
                    shared, shared_raw = line(directory, "commondir")
                    if _absolute(member / shared) != common:
                        raise WorktreeError(f"{member} no longer names the common repository")
                    matches.append(
                        (
                            member,
                            {"HEAD": branch_raw, "gitdir": back_raw, "commondir": shared_raw},
                            directory.stat(),
                        )
                    )
            except OSError as error:
                raise WorktreeError(
                    f"Git registration {member} cannot be inspected: {error}"
                ) from error
    if len(matches) != 1:
        raise WorktreeError(f"{worktree.path} does not have one matching Git registration")
    return matches[0]


def named(name: str) -> str:
    """Return the name of a worktree for what the user calls a task.

    Raises:
        WorktreeError: Nothing of the name is left for a worktree.
    """
    slug = re.sub(r"[^a-z0-9._-]+", "-", name.lower()).strip("-.")[:_LONGEST].strip("-.")
    if not slug:
        raise WorktreeError(f"{name!r} gives no name for a worktree: say it with letters or digits")
    return slug


def _place(top: Path) -> Path:
    """Return where the worktrees of the project at a top are: in its folder of the program."""
    return top / former.folder(top) / PLACE.name


def _passed_over(git: str, common: Path, place: Path = PLACE) -> None:
    """Have git pass the worktrees over, in the file of the repository that nobody shares."""
    exclude = common / "info" / "exclude"
    line = f"/{place.as_posix()}/"
    try:
        if not _plain(exclude):
            raise WorktreeError(f"{exclude} is reached through a link and cannot be updated")
        try:
            file, status = bound.open_for_reading(exclude)
        except FileNotFoundError:
            there, seen = "", None
        else:
            with file:
                there = file.read().decode("utf-8").replace("\r\n", "\n").replace("\r", "\n")
            seen = status.st_size, status.st_mtime_ns
        if line in there.splitlines():
            return
        joined = there if not there or there.endswith("\n") else there + "\n"
        content = f"{joined}{line}\n".replace("\n", os.linesep).encode("utf-8")
        bound.replace(exclude, content, seen)
    except (OSError, bound.NotShownError, bound.ChangedError) as error:
        raise WorktreeError(f"git cannot be told to pass the worktrees over: {error}") from None


def _matches(directory: Path, parts: tuple[str, ...]) -> list[Path]:
    """Expand a relative glob without entering a link or protected Git/program data."""
    if not parts:
        return [directory]
    if not _plain(directory):
        raise WorktreeError(f"{directory} is a link and cannot be traversed for copies")
    if not directory.is_dir():
        return []
    part, rest = parts[0], parts[1:]
    found = _matches(directory, rest) if part == "**" else []
    for child in sorted(directory.iterdir()):
        if child.name in (".git", *former.FOLDERS):
            continue
        status = child.lstat()
        if part == "**":
            if stat.S_ISDIR(status.st_mode) and not _link(status):
                found.extend(_matches(child, parts))
        elif fnmatch.fnmatchcase(child.name, part):
            if rest and _link(status):
                raise WorktreeError(f"{child} is a link and cannot be traversed for copies")
            found.extend(_matches(child, rest))
    return found


def _included(git: str, top: Path) -> list[str]:
    """Return the ignored paths requested by the actual parent checkout."""
    listed = top / INCLUDE
    try:
        if not _plain(listed):
            raise WorktreeError(f"{INCLUDE} is a link and cannot be read")
        lines = listed.read_text(encoding="utf-8").splitlines() if listed.is_file() else []
    except (OSError, UnicodeDecodeError) as error:
        raise WorktreeError(f"{INCLUDE} cannot be read: {error}") from None
    found: list[str] = []
    for line in lines:
        pattern = line.strip()
        if not pattern or pattern.startswith("#"):
            continue
        parts = tuple(pattern.replace(chr(92), "/").split("/"))
        if Path(pattern).is_absolute() or any(
            part in ("", ".", "..") or ("**" in part and part != "**") for part in parts
        ):
            raise WorktreeError(f"{pattern!r} in {INCLUDE} is no pattern")
        for match in _matches(top, parts):
            relative = match.relative_to(top).as_posix()
            if relative != "." and relative not in found:
                found.append(relative)
    if not found:
        return []
    _, ignored, _ = _tried(git, top, "check-ignore", "--", *found)
    passed = set(ignored.splitlines())
    return [one for one in found if one in passed]


def _copy_plan(top: Path, paths: Sequence[str]) -> dict[str, int | None]:
    planned: dict[str, int | None] = {}

    def include(path: Path) -> None:
        relative = path.relative_to(top).as_posix()
        if relative in planned:
            return
        status = path.lstat()
        if _link(status):
            raise WorktreeError(f"{relative} is a link and is not copied into a worktree")
        if stat.S_ISDIR(status.st_mode):
            planned[relative] = None
            for child in sorted(path.iterdir()):
                include(child)
        elif stat.S_ISREG(status.st_mode):
            planned[relative] = status.st_size
        else:
            raise WorktreeError(f"{relative} is not a regular file or directory")

    for relative in paths:
        source = top / relative
        if not _plain(source):
            raise WorktreeError(f"{relative} has a link on the way and cannot be copied")
        include(source)
    return planned


def copy_size(git: str, cwd: Path) -> int:
    """Estimate bytes of ignored files to copy from this checkout, without following links."""
    top = _checkout(git, cwd)
    return sum(size or 0 for size in _copy_plan(top, _included(git, top)).values())


if sys.platform == "darwin":  # pragma: macos only
    import ctypes
    import fcntl

    _foundation = ctypes.CDLL("/System/Library/Frameworks/CoreFoundation.framework/CoreFoundation")
    _foundation.CFURLCreateFromFileSystemRepresentation.argtypes = (
        ctypes.c_void_p,  # CFAllocatorRef: none, for the default one
        ctypes.c_char_p,  # const UInt8 *: the path, as the file system spells it
        ctypes.c_long,  # CFIndex: its length in bytes
        ctypes.c_ubyte,  # Boolean: whether it names a directory
    )
    _foundation.CFURLCreateFromFileSystemRepresentation.restype = ctypes.c_void_p  # CFURLRef
    _foundation.CFURLCopyResourcePropertyForKey.argtypes = (
        ctypes.c_void_p,  # CFURLRef
        ctypes.c_void_p,  # CFStringRef: the key
        ctypes.POINTER(ctypes.c_void_p),  # void *: where the value is put
        ctypes.c_void_p,  # CFErrorRef *: none, as no error is asked for
    )
    _foundation.CFURLCopyResourcePropertyForKey.restype = ctypes.c_ubyte  # Boolean
    _foundation.CFGetTypeID.argtypes = (ctypes.c_void_p,)  # CFTypeRef
    _foundation.CFGetTypeID.restype = ctypes.c_ulong  # CFTypeID
    _foundation.CFNumberGetTypeID.argtypes = ()
    _foundation.CFNumberGetTypeID.restype = ctypes.c_ulong  # CFTypeID
    _foundation.CFNumberGetValue.argtypes = (
        ctypes.c_void_p,  # CFNumberRef
        ctypes.c_long,  # CFNumberType
        ctypes.c_void_p,  # void *: where the number is put
    )
    _foundation.CFNumberGetValue.restype = ctypes.c_ubyte  # Boolean
    _foundation.CFRelease.argtypes = (ctypes.c_void_p,)  # CFTypeRef
    _foundation.CFRelease.restype = None

    _FOR_IMPORTANT_USAGE = ctypes.c_void_p.in_dll(
        _foundation, "kCFURLVolumeAvailableCapacityForImportantUsageKey"
    )
    """The key of the space that a volume has for files that the user wants."""

    _SINT64 = 4
    """``kCFNumberSInt64Type``: a number is read as a signed integer of 64 bits."""

    def _important(directory: Path) -> int | None:
        """Ask macOS how many bytes the volume of a directory has for files that the user wants.

        That counts the space that the system purges to make room for such files, of caches
        and of what iCloud keeps elsewhere too. ``None`` where macOS does not say.
        """
        encoded = os.fsencode(directory)
        url = _foundation.CFURLCreateFromFileSystemRepresentation(None, encoded, len(encoded), 1)
        if not url:
            return None
        value = ctypes.c_void_p()
        try:
            found = _foundation.CFURLCopyResourcePropertyForKey(
                url, _FOR_IMPORTANT_USAGE, ctypes.byref(value), None
            )
        finally:
            _foundation.CFRelease(url)
        if not found or not value.value:
            return None
        try:
            number = ctypes.c_int64()
            if _foundation.CFGetTypeID(value) != _foundation.CFNumberGetTypeID():
                return None
            if not _foundation.CFNumberGetValue(value, _SINT64, ctypes.byref(number)):
                return None
            return number.value
        finally:
            _foundation.CFRelease(value)


def _room(directory: Path, free: int, needed: int) -> int:
    """Return how many bytes the volume of a directory has free for copies.

    ``free`` is what ``statvfs`` counts. That leaves out the space that macOS purges when files
    that the user wants need it, which Finder shows as free. So on macOS, where ``free`` falls
    short of ``needed``, the system is asked how much it has for such files, and the larger of
    the two is taken. Asking takes some milliseconds, so it is not done where ``free`` is
    enough, and where the system does not say, ``free`` is all.
    """
    if sys.platform == "darwin":  # pragma: macos only
        if free < needed:
            important = _important(directory)
            if important is not None:
                return max(free, important)
    return free


@dataclass(slots=True)
class _Budget:
    """The room that macOS last said a volume has for copies, less what was copied since.

    Asking takes tens of milliseconds, and the room is checked before every piece of a copy,
    of a mebibyte each. So the answer is kept for all the files of a copy, and asked for again
    only where what is left of it falls short of a piece, or where the file is on another
    volume. Elsewhere nothing is asked, and what is kept is never read.

    Attributes:
        device: The volume that the room is of, or ``None`` before anything was asked.
        left: The room that is left of the answer.
    """

    device: int | None = None
    left: int = 0

    def spent(self, size: int) -> None:
        """Take what was copied off the room that is left."""
        self.left -= size


def _copy_free(output: BinaryIO, directory: Path, needed: int, budget: _Budget) -> int:
    """Ask the destination filesystem even if its old POSIX pathname was replaced.

    On macOS, where less than ``needed`` is free, the space that the system would purge counts
    too (:func:`_room`), and it is asked of the volume where the open file is now. What is left
    of an earlier answer for that volume is taken instead where it is ``needed`` or more.
    """
    if sys.platform == "win32":  # pragma: windows only
        return shutil.disk_usage(directory).free
    else:  # pragma: posix only
        available = os.fstatvfs(output.fileno())
        free = available.f_bavail * available.f_frsize
        if sys.platform == "darwin":  # pragma: macos only
            if free < needed:
                device = os.fstat(output.fileno()).st_dev
                if budget.device == device and budget.left >= needed:
                    return max(free, budget.left)
                where = fcntl.fcntl(output.fileno(), fcntl.F_GETPATH, bytes(1024))
                found = _room(Path(os.fsdecode(where.split(bytes(1), 1)[0])).parent, free, needed)
                budget.device, budget.left = device, found
                return found
        return free


def _copy_file(
    source: Path, target: Path, remaining: int | None, minimum: int, budget: _Budget | None = None
) -> int:
    copied = 0
    kept = _Budget() if budget is None else budget

    def write(output: BinaryIO) -> None:
        nonlocal copied
        while True:
            chunk = file.read(
                1024 * 1024 if remaining is None else min(1024 * 1024, remaining - copied + 1)
            )
            if not chunk:
                break
            if remaining is not None and copied + len(chunk) > remaining:
                raise WorktreeError(f"Copying {source} exceeds the remaining {remaining} bytes")
            needed = len(chunk) + minimum
            if _copy_free(output, target.parent, needed, kept) - len(chunk) < minimum:
                raise WorktreeError(f"Copying {source} would leave fewer than {minimum} free bytes")
            output.write(chunk)
            copied += len(chunk)
            kept.spent(len(chunk))

    file, status = bound.open_for_reading(source)
    with file:
        try:
            existing = target.lstat()
        except FileNotFoundError:
            seen = None
        else:
            seen = existing.st_size, existing.st_mtime_ns
        bound.replace_stream(target, write, seen, metadata=status)
    return copied


def _parent_file(path: Path) -> Path:
    if registered_root(path) != path:
        raise WorktreeError(f"{path} no longer has its Git registration")
    pointer, _ = _line(path / ".git")
    member = _absolute(path / pointer.removeprefix("gitdir: "))
    return member / "clavilux-parent.json"


def _former_parent_file(path: Path) -> Path:
    """Return where Columbina recorded the checkout that a worktree was made from."""
    return _parent_file(path).with_name(former.PARENT_FILE)


def _record_parent(path: Path, parent: Path, branch: str, commit: str) -> None:
    record = {
        "parent_top": str(parent),
        "branch": branch,
        "head": commit,
    }
    try:
        bound.replace(_parent_file(path), json.dumps(record).encode("utf-8"), None)
    except (OSError, bound.NotShownError) as error:
        raise WorktreeError(f"The parent record of {path} could not be written: {error}") from error


def _parent(path: Path) -> tuple[Path, str, str] | None:
    file = _parent_file(path)
    if not os.path.lexists(file):
        file = _former_parent_file(path)
    if not os.path.lexists(file):
        return None
    try:
        text, _ = _line(file)
        raw: object = json.loads(text)
        if not isinstance(raw, dict):
            raise ValueError("the record is not an object")
        record = cast("dict[str, object]", raw)
        top, branch, commit = record.get("parent_top"), record.get("branch"), record.get("head")
        if not isinstance(top, str) or not Path(top).is_absolute():
            raise ValueError("the parent checkout is not an absolute path")
        if not isinstance(branch, str) or not isinstance(commit, str) or not commit:
            raise ValueError("the parent's branch or commit is missing")
        return Path(top), branch, commit
    except (OSError, ValueError, WorktreeError) as error:
        raise WorktreeError(f"The parent record of {path} cannot be read: {error}") from error


def _copied(
    top: Path, into: Path, paths: Sequence[str], *, limit: int | None = None, minimum: int = 0
) -> int:
    plan = _copy_plan(top, paths)
    estimated = sum(size or 0 for size in plan.values())
    if limit is not None and estimated > limit:
        raise WorktreeError(
            f"Copies of {', '.join(paths)} need {estimated} bytes; only {limit} remain"
        )
    copied = 0
    budget = _Budget()
    for relative, size in plan.items():
        source, target = top / relative, into / relative
        try:
            if not _plain(source) or not _plain(target):
                raise WorktreeError(f"{relative} has become a link and was not copied")
            if size is None:
                with bound.held_directory(target, create=True):
                    pass
            else:
                copied += _copy_file(
                    source, target, None if limit is None else limit - copied, minimum, budget
                )
        except (OSError, bound.NotShownError, bound.ChangedError) as error:
            raise WorktreeError(
                f"{relative} could not be copied into the worktree: {error}"
            ) from None
    return copied


def made(
    git: str,
    cwd: Path,
    task: str,
    *,
    base: str = "HEAD",
    max_copied_bytes: int | None = None,
    min_free_bytes: int = 0,
) -> Worktree:
    """Make a worktree for a task in the project of a directory.

    Args:
        git: The program git.
        cwd: A directory of the project.
        task: What the user calls the task. The worktree is named for it.
        base: The commit of the actual parent checkout to start at.
        max_copied_bytes: The remaining run allowance for ignored-file copies.
        min_free_bytes: The bytes that copying must leave free on the destination disk. On
            macOS the space that the system would purge for the files of the user is free too.

    Raises:
        WorktreeError: It cannot be made. If cleanup fails too, retained names what remains.
    """
    name = named(task)
    common = _common(git, cwd)
    top = _top(git, cwd)
    parent = _checkout(git, cwd)
    if not _plain(parent / ".git"):
        raise WorktreeError(f"The parent checkout {parent} has linked Git metadata")
    path = _place(top) / name
    if os.path.lexists(path):
        raise WorktreeError(f"there is a worktree {name} already")
    if not _plain(path):
        raise WorktreeError(f"{path} has a link on the way and cannot hold a worktree")
    branch = BRANCHES + name
    copying = _included(git, parent)
    estimate = sum(size or 0 for size in _copy_plan(parent, copying).values())
    if max_copied_bytes is not None and estimate > max_copied_bytes:
        raise WorktreeError(
            f"Copies of {', '.join(copying)} need {estimate} bytes; only {max_copied_bytes} remain"
        )
    free = _room(top, shutil.disk_usage(top).free, estimate + min_free_bytes)
    if free - estimate < min_free_bytes:
        raise WorktreeError(
            f"{path} has {free} free bytes; copies need {estimate} and must leave {min_free_bytes}"
        )
    parent_branch = _git(git, parent, "branch", "--show-current")
    parent_head = head(git, parent)
    commit = _git(git, parent, "rev-parse", "--verify", "--end-of-options", f"{base}^{{commit}}")
    _passed_over(git, common, path.parent.relative_to(top))
    try:
        _git(
            git,
            parent,
            "worktree",
            "add",
            "--quiet",
            "--no-checkout",
            "-b",
            branch,
            str(path),
            commit,
        )
        _registered.cache_clear()
        # Branch-conditional includes can change configuration in this new checkout.
        # Inspect that context before checkout can invoke any configured smudge filter.
        _git(git, path, "checkout", "--quiet", "--force", branch)
        _record_parent(path, parent, parent_branch, parent_head)
        free = _room(path, shutil.disk_usage(path).free, estimate + min_free_bytes)
        if free - estimate < min_free_bytes:
            raise WorktreeError(f"Checkout at {path} leaves too little space for its copies")
        copied = _copied(parent, path, copying, limit=max_copied_bytes, minimum=min_free_bytes)
    except (OSError, WorktreeError) as error:
        if os.path.lexists(path):
            try:
                removed(git, cwd, name, force=True)
            except (OSError, WorktreeError) as cleanup:
                if not os.path.lexists(path):
                    raise WorktreeError(
                        f"{error}; checkout removed but cleanup failed: {cleanup}"
                    ) from error
                raise WorktreeError(
                    f"{error}; cleanup also failed: {cleanup}. The worktree is still at {path}",
                    retained=Worktree(name, path, branch, tuple(copying), estimate),
                ) from error
        raise
    return Worktree(name, path, branch, tuple(copying), copied)


def adopted(git: str, cwd: Path, name: str, commit: str) -> Worktree | None:
    """Take back a worktree that :func:`made` finished but whose caller never recorded it.

    It is taken back only when it is verifiably that one: registered by Git without a link on
    the way, on its branch ``clavilux/<name>``, with a parent record that names the actual
    checkout of ``cwd``, at ``commit``, clean, and holding every copy that its project lists.
    None when there is no worktree of that name.

    Raises:
        WorktreeError: There is one, and it cannot be shown to be that one. The message names
            its path and how to remove it.
    """
    top = _top(git, cwd)
    path = _place(top) / name
    if not os.path.lexists(path):
        return None
    branch = BRANCHES + name

    def refused(why: str) -> WorktreeError:
        return WorktreeError(
            f"There is a worktree {name} at {path} that no run recorded, and {why}. If it holds "
            f"nothing you need, remove it with 'clavilux worktrees remove {name} --force' "
            "(its files and branch go with it), then try again."
        )

    if not _plain(path) or registered_root(path) != path:
        raise refused("Git does not register it there, or a link is on the way")
    if not any(one.path == path.resolve() and one.branch == branch for one in listed(git, cwd)):
        raise refused(f"it is not on the branch {branch}")
    parent = _checkout(git, cwd)
    try:
        recorded = _parent(path)
    except WorktreeError as error:
        raise refused(str(error)) from error
    if recorded is None or _absolute(recorded[0]) != parent:
        raise refused(f"its parent record does not name the checkout {parent}")
    if head(git, path) != commit:
        raise refused(f"it is not at the commit {commit}")
    if _git(git, path, "status", "--porcelain"):
        raise refused("it has changes")
    for relative, size in _copy_plan(parent, _included(git, parent)).items():
        copy = path / relative
        if not _plain(copy) or not copy.exists() or size not in (None, copy.stat().st_size):
            raise refused(f"its copy of {relative} is missing or incomplete")
    return Worktree(name, path, branch)


def landing(git: str, cwd: Path) -> tuple[Path, str]:
    """Return the actual checkout of a directory and the branch it is on ("" when detached).

    Raises:
        WorktreeError: ``cwd`` is in no repository of git.
    """
    top = _checkout(git, cwd)
    return top, _git(git, top, "branch", "--show-current")


def listed(git: str, cwd: Path) -> list[Worktree]:
    """Return the worktrees of the tasks of the project of a directory.

    Raises:
        WorktreeError: ``cwd`` is in no project of git.
    """
    top = _top(git, cwd)
    place = _place(top).resolve()
    found: list[Worktree] = []
    for block in _git(git, top, "worktree", "list", "--porcelain").split("\n\n"):
        fields: dict[str, str] = {}
        for line in block.splitlines():
            key, _, value = line.partition(" ")
            fields[key] = value
        path = Path(fields.get("worktree", "")).resolve()
        branch = fields.get("branch", "").removeprefix("refs/heads/")
        if path.parent == place and branch.startswith(_OURS):
            found.append(Worktree(path.name, path, branch))
    return found


def repaired(top: Path) -> None:
    """Tell git where the worktrees of a project are, now that their folder has its new name.

    Columbina kept them in ``.columbina/worktrees``, and git knows them by that place until it
    is told of the new one. Where git cannot be run or refuses, the worktrees stay as git
    knows them, and the log says so.
    """
    place = top / PLACE
    git = programs.found("git", os.environ.get("PATH", ""), outside=[top, Path.cwd()])
    try:
        paths = [str(path) for path in sorted(place.iterdir()) if _plain(path) and path.is_dir()]
        if git is None or not paths:
            return
        _git(git, top, "worktree", "repair", *paths)
        _passed_over(git, _common(git, top))
    except (OSError, WorktreeError) as error:
        logging.getLogger("clavilux.worktrees").warning(
            "git could not be told where the worktrees in %s are now: %s", place, error
        )
    finally:
        _registered.cache_clear()


def _one(git: str, cwd: Path, name: str) -> tuple[Path, Worktree]:
    top = _top(git, cwd)
    for worktree in listed(git, cwd):
        if worktree.name == name:
            return top, worktree
    raise WorktreeError(f"there is no worktree {name}")


def merged(git: str, cwd: Path, name: str, *, target: Path | None = None) -> Worktree:
    """Take the work of a worktree into the branch of the project, and take the worktree away.

    The recorded actual parent is the target, even if cwd names the common checkout.
    Older worktrees without parent metadata require an explicit target. Workflow callers
    hold their common-repository lock throughout this operation.

    Raises:
        WorktreeError: It cannot be merged, and nothing was changed; or it was merged, and the
            worktree could not be taken away.
    """
    common_top, worktree = _one(git, cwd, name)
    merged_marker = _parent_file(worktree.path).with_name("clavilux-merged")
    if os.path.lexists(merged_marker):
        raise WorktreeError(
            f"{name} was merged. Check {worktree.path} before removing it. "
            "Do not merge the partially cleaned checkout again."
        )
    recorded = _parent(worktree.path)
    if recorded is None and target is None:
        raise WorktreeError(
            f"The parent record of {name} is missing. Select the actual checkout explicitly "
            "with --target <checkout> (target= in Python); no common-root target was guessed."
        )
    wanted = recorded[0] if recorded is not None else target
    assert wanted is not None
    if not _plain(wanted / ".git"):
        raise WorktreeError(f"The parent checkout {wanted} has linked Git metadata")
    top = _checkout(git, wanted)
    if target is not None and _checkout(git, target) != top:
        raise WorktreeError(f"The recorded parent checkout is {top}, not {target}.")
    if _top(git, top) != common_top or top != wanted.resolve():
        raise WorktreeError(f"{wanted} is not the recorded checkout of this common repository")
    if top == worktree.path:
        raise WorktreeError("The merge target is the worktree itself. Name the parent checkout.")
    branch = _git(git, top, "branch", "--show-current")
    before = head(git, top)
    if not branch:
        raise WorktreeError("the project is on no branch, so the work has nowhere to go")
    follows = (
        recorded is None
        or _tried(git, top, "merge-base", "--is-ancestor", "--", recorded[2], before)[0]
    )
    if recorded is not None and (branch != recorded[1] or not follows):
        raise WorktreeError(
            f"The branch or HEAD lineage of recorded parent {top} has changed; "
            "the work was not merged."
        )
    if _git(git, top, "status", "--porcelain"):
        raise WorktreeError(
            f"the work of {name} was not merged: {top} has uncommitted changes. "
            f"The worktree is still at {worktree.path}"
        )
    committed(git, worktree.path, f"The work of the task {name}")
    if _git(git, top, "branch", "--show-current") != branch or head(git, top) != before:
        raise WorktreeError(
            f"The branch or HEAD of parent {top} changed during preparation; "
            "the work was not merged."
        )
    if _git(git, top, "status", "--porcelain"):
        raise WorktreeError(f"The parent checkout {top} changed during preparation; not merged.")
    done, _, said = _tried(git, top, "merge", "--no-edit", worktree.branch)
    if not done:
        if _tried(git, top, "rev-parse", "-q", "--verify", "MERGE_HEAD")[0]:
            _, conflicts, _ = _tried(git, top, "diff", "--name-only", "--diff-filter=U")
            aborted = _tried(git, top, "merge", "--abort")[0]
            said = "it conflicts with the project"
            if conflicts:
                said += ": " + ", ".join(conflicts.splitlines()[:20])
            said += (
                ". Resolve the conflicts in the worktree before retrying"
                if aborted
                else ". Git could not abort. Check git status in the parent checkout"
            )
        raise WorktreeError(
            f"the work of {name} was not merged: {said}. The worktree is still at {worktree.path}"
        )
    try:
        bound.replace(merged_marker, (branch + "\n").encode("utf-8"), None)
        removed(git, cwd, name)
    except (WorktreeError, OSError, bound.NotShownError) as error:
        raise WorktreeError(
            f"The work of {name} was merged into {branch}, but cleanup of {worktree.path} "
            f"failed: {error}. Inspect the checkout before using clavilux worktrees remove "
            f"{name}. Do not merge it again."
        ) from error
    return worktree


IDENTITY = (
    "Commits need your Git identity: set it with "
    'git config user.name "Your Name" and git config user.email "you@example.com"'
)
"""What a commit or merge that would have to invent an identity says instead."""


@dataclass(frozen=True, slots=True)
class Merge:
    """What came of taking a worktree's branch into another checkout.

    Attributes:
        merged: Whether the target's branch now holds the work.
        head: The target's commit after the merge; None when it was not merged.
        conflicts: The files that conflicted; the merge was aborted and nothing changed.
        branch: The target's branch.
    """

    merged: bool
    head: str | None
    conflicts: tuple[str, ...]
    branch: str = ""


def commit_of(git: str, cwd: Path, ref: str) -> str:
    """Return the commit that a ref names in the actual checkout of a directory.

    Raises:
        WorktreeError: The ref names no commit there.
    """
    if not ref or ref.startswith("-") or any(char.isspace() for char in ref):
        raise WorktreeError(f"{ref!r} is not a Git ref")
    top = _checkout(git, cwd)
    done, wrote, _ = _tried(
        git, top, "rev-parse", "--verify", "-q", "--end-of-options", ref + "^{commit}"
    )
    if not done:
        raise WorktreeError(f"{ref!r} names no commit of the repository at {top}")
    return wrote


def identified(git: str, path: Path) -> bool:
    """Whether commits here carry a name and email that the user set, never invented ones."""
    return all(
        _tried(git, path, "-c", "user.useConfigOnly=true", "var", which)[0]
        for which in ("GIT_AUTHOR_IDENT", "GIT_COMMITTER_IDENT")
    )


def merged_into(
    git: str, source: Path, target: Path | None, *, parent: Path, message: str
) -> Merge:
    """Merge a worktree's branch with ``--no-ff`` into another checkout, keeping the worktree.

    Without ``target``, the branch goes into the parent checkout recorded when the worktree
    was made, which must be ``parent``: on its recorded branch, at a HEAD that descends from
    the recorded one, and clean. With ``target``, it goes into that registered task worktree,
    whose own uncommitted work is committed first. The source's uncommitted work is committed
    too. A conflict aborts the merge and names the files; nothing changes then. Hooks,
    filters, merge drivers and signing never run (:func:`_tried`). The caller holds the
    lock of the common repository.

    Raises:
        WorktreeError: It cannot be merged, and nothing was merged.
    """
    if registered_root(source) != source:
        raise WorktreeError(f"{source} is not a registered task worktree")
    recorded = _parent(source) if target is None else None
    if target is None:
        if recorded is None:
            raise WorktreeError(f"The parent record of {source} is missing; name a target.")
        into = _checkout(git, recorded[0])
        if not _plain(into / ".git") or into != _checkout(git, parent):
            raise WorktreeError(
                f"The recorded parent checkout {recorded[0]} is not this run's checkout "
                f"{parent}; the work was not merged."
            )
    elif registered_root(target) != target or target == source:
        raise WorktreeError(f"{target} is not another registered task worktree")
    else:
        into = target
    for checkout in (source, into):
        if not identified(git, checkout):
            raise WorktreeError(IDENTITY)
    branch = _git(git, into, "branch", "--show-current")
    source_branch = _git(git, source, "branch", "--show-current")
    if not branch or not source_branch.startswith(_OURS):
        raise WorktreeError(f"{into} or {source} is on no branch of its own; nothing was merged")
    if recorded is not None:
        lineage = _tried(
            git, into, "merge-base", "--is-ancestor", "--", recorded[2], head(git, into)
        )
        if branch != recorded[1] or not lineage[0]:
            raise WorktreeError(
                f"The branch or HEAD lineage of the parent checkout {into} has changed; "
                "the work was not merged."
            )
        if _git(git, into, "status", "--porcelain"):
            raise WorktreeError(
                f"{into} has uncommitted changes; commit or stash them, then merge again."
            )
    elif branch not in (ours + into.name for ours in _OURS):
        raise WorktreeError(f"{into} is no longer on its branch {BRANCHES + into.name}")
    else:
        committed(git, into, f"{into.name}: the work there before merging {source.name}")
    before = head(git, into)
    committed(git, source, message)
    unchanged = _git(git, into, "branch", "--show-current") == branch and head(git, into) == before
    if not unchanged or _git(git, into, "status", "--porcelain"):
        raise WorktreeError(f"{into} changed while the merge was prepared; nothing was merged.")
    done, _, said = _tried(git, into, "merge", "--no-ff", "--no-edit", "-m", message, source_branch)
    if done:
        return Merge(True, head(git, into), (), branch)
    if not _tried(git, into, "rev-parse", "-q", "--verify", "MERGE_HEAD")[0]:
        raise WorktreeError(f"{source_branch} was not merged into {into}: {said}")
    _, unmerged, _ = _tried(git, into, "diff", "--name-only", "--diff-filter=U", "-z")
    conflicts = tuple(sorted({path for path in unmerged.split("\0") if path}))
    aborted, _, why = _tried(git, into, "merge", "--abort")
    if not aborted:
        raise WorktreeError(f"The conflicting merge into {into} could not be aborted: {why}")
    return Merge(False, None, conflicts, branch)


def already_merged(git: str, source: Path, target: Path) -> bool:
    """Whether a merge of the worktree at ``source`` into the checkout of ``target`` adds nothing.

    So it is where the worktree holds no uncommitted work, which a merge would commit, and its
    HEAD is already in the history of the target's HEAD: git then finds the merge up to date
    and makes no commit. Hooks and settings that run programs never run (:func:`_tried`).

    Raises:
        WorktreeError: git could not be run, or it failed.
    """
    if _git(git, source, "status", "--porcelain"):
        return False
    into = _checkout(git, target)
    ancestry = _tried(
        git, into, "merge-base", "--is-ancestor", "--", head(git, source), head(git, into)
    )
    return ancestry[0]


def removed(git: str, cwd: Path, name: str, *, force: bool = False) -> Worktree:
    """Take a worktree away, with its branch and its work.

    Args:
        git: The program git.
        cwd: A directory of the project.
        name: The name of the worktree.
        force: Whether it goes although it holds what was not committed.

    Raises:
        WorktreeError: It cannot be taken away.
    """
    try:
        top, worktree = _one(git, cwd, name)
        exists = os.path.lexists(worktree.path)
        identity = worktree.path.lstat() if exists else None
        if exists and not registered(worktree.path):
            raise WorktreeError(f"{worktree.path} no longer has its Git registration")
        if exists and not force and _git(git, worktree.path, "status", "--porcelain"):
            raise WorktreeError("git failed: the worktree has uncommitted changes")
        admin, pointers, admin_identity = _removal_admin(top, worktree)
        if identity is not None:
            pointer, _ = _line(worktree.path / ".git")
            if _absolute(worktree.path / pointer.removeprefix("gitdir: ")) != admin:
                raise WorktreeError(f"{worktree.path} no longer names its Git registration")
            # Keep recursive deletion in the held-directory walker. It checks
            # this root's identity before touching entries and never enters links.
            with bound.held_directory(worktree.path) as directory:
                if not os.path.samestat(identity, directory.stat()):
                    raise bound.MovedError(f"{worktree.path} changed before removal")
                pointer_raw = directory.read_bytes(".git", 8193)
                if pointer_raw.decode("utf-8").splitlines() != [pointer]:
                    raise WorktreeError(f"{worktree.path} changed its Git registration")
            _erase_tree(worktree.path, {".git": pointer_raw}, identity)
        _erase_tree(admin, pointers, admin_identity, check_lock=True)
        _git(git, top, "branch", "-D", worktree.branch)
        return worktree
    except (OSError, UnicodeDecodeError) as error:
        raise WorktreeError(f"The worktree could not be removed: {error}") from error
    finally:
        _registered.cache_clear()


def committed(git: str, path: Path, message: str) -> str | None:
    """Commit everything changed here using the user's identity, or return None when clean."""
    if not _git(git, path, "status", "--porcelain"):
        return None
    _git(git, path, "add", "--all")
    _git(git, path, "commit", "--no-verify", "--quiet", "-m", message)
    return _git(git, path, "rev-parse", "HEAD")


def head(git: str, path: Path) -> str:
    """Return the current commit of this checkout."""
    return _git(git, path, "rev-parse", "HEAD")


def changed(git: str, path: Path, base: str) -> bool:
    """Whether this checkout has uncommitted changes or a different HEAD from its base."""
    if _git(git, path, "status", "--porcelain"):
        return True
    return _git(git, path, "rev-parse", "HEAD") != _git(
        git, path, "rev-parse", "--verify", "--end-of-options", f"{base}^{{commit}}"
    )
