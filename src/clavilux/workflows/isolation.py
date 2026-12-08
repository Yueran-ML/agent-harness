"""Isolated checkouts, repository locks and cumulative disk allowances for one workflow run."""

from __future__ import annotations

import asyncio
import os
import re
from collections.abc import Callable, Sequence
from dataclasses import dataclass, replace
from pathlib import Path
from typing import TypeVar
from weakref import WeakValueDictionary

from clavilux import former, worktrees
from clavilux.workflows.config import Config
from clavilux.workflows.records import RUN_ID
from clavilux.workflows.types import WorktreeNote

__all__ = ["Isolation", "IsolationError", "IsolationUsage"]

_LOCKS: WeakValueDictionary[Path, asyncio.Lock] = WeakValueDictionary()
_Result = TypeVar("_Result")


class IsolationError(Exception):
    """Isolation failed; note identifies a checkout that must be retained and reported."""

    def __init__(self, message: str, *, note: WorktreeNote | None = None) -> None:
        super().__init__(message)
        self.note = note


@dataclass(frozen=True, slots=True)
class IsolationUsage:
    """Cumulative calls and copied bytes, with all still-existing checkout reservations.

    A freshly created checkout is reserved in kept with kept=False until finishing.
    This makes the retention bound hold even when every concurrent agent changes files.
    Resumes restore this entire snapshot; cleanup never refunds calls or copied bytes.
    """

    calls: int = 0
    copied_bytes: int = 0
    kept: tuple[WorktreeNote, ...] = ()


_EMPTY_USAGE = IsolationUsage()


async def _thread(
    function: Callable[[], _Result],
    completed: Callable[[_Result], None] | None = None,
) -> _Result:
    """Finish in-flight filesystem work before cancellation releases the repository lock."""
    task = asyncio.create_task(asyncio.to_thread(function))
    try:
        result = await asyncio.shield(task)
    except asyncio.CancelledError:
        while not task.done():
            try:
                await asyncio.shield(task)
            except asyncio.CancelledError:
                continue
        # A failed worker may carry a retained checkout. Deliver that error rather
        # than discard the only report of its path in a cancellation race.
        if not task.cancelled():
            error = task.exception()
            if error is not None:
                raise error from None
            if completed is not None:
                completed(task.result())
        raise
    if completed is not None:
        completed(result)
    return result


class Isolation:
    """Manage isolated agents without mixing the usage of concurrent runs.

    The original constructor uses the standard bounds. The workflow service creates
    a run-specific instance with for_run, restores its durable usage, and persists
    every changed snapshot synchronously before permitting further work.
    """

    def __init__(self, git: Callable[[Path], str | None]) -> None:
        self._git = git
        self._run_id: str | None = None
        self._calls = 64
        self._kept = 64
        self._minimum = 2 * 1024**3
        self._copies = 4 * 1024**3
        self._usage = IsolationUsage()
        self._changed: Callable[[IsolationUsage], None] = lambda usage: None
        self._accounting = asyncio.Lock()
        self._broken = False
        self._reserved: set[int] = set()

    def for_run(
        self,
        run_id: str,
        config: Config,
        *,
        usage: IsolationUsage = _EMPTY_USAGE,
        changed: Callable[[IsolationUsage], None],
    ) -> Isolation:
        """Return an independent run manager; repository locks remain shared across managers.

        Restore usage from the run record before any operation. The service's changed
        callback synchronously persists each replacement snapshot, including outstanding
        checkout reservations. No bind mutates the original manager or another run.
        """
        if RUN_ID.fullmatch(run_id) is None:
            raise IsolationError("The run id is not a workflow run id.")
        if usage.calls < 0 or usage.copied_bytes < 0:
            raise IsolationError("The restored isolation counters cannot be negative.")
        if len({note.path for note in usage.kept}) != len(usage.kept):
            raise IsolationError("The restored isolation checkout list contains duplicates.")
        child = Isolation(self._git)
        child._run_id = run_id
        child._calls = config.isolated_calls
        child._kept = config.kept_worktrees
        child._minimum = config.min_free_bytes
        child._copies = config.copied_bytes
        child._usage = usage
        child._changed = changed
        return child

    @property
    def usage(self) -> IsolationUsage:
        """The snapshot to carry into a resumed run, including outstanding checkouts."""
        return self._usage

    def _save(self, usage: IsolationUsage) -> None:
        # Preserve physical reservations in memory even if persistence fails. A new
        # checkout may already exist, so subsequent creation must then stop entirely.
        self._usage = usage
        try:
            self._changed(usage)
        except Exception as error:
            self._broken = True
            raise IsolationError(
                f"The isolation allowance could not be recorded: {error}"
            ) from error

    def _program(self, cwd: Path) -> str:
        git = self._git(cwd)
        if git is None:
            raise IsolationError(f"Git is not available for {cwd}.")
        return git

    def reserve(self) -> int:
        """Persist an isolated call's issue number before its first await.

        Numbers are never refunded, including a call cancelled before checkout creation.
        A resumed manager starts above every issued number, not just completed checkouts.
        """
        if self._broken:
            raise IsolationError("Isolation persistence failed; no further checkout can start.")
        number = self._usage.calls + 1
        if number > self._calls:
            raise IsolationError(f"This run and its resumes reached {self._calls} isolated calls.")
        self._save(replace(self._usage, calls=number))
        self._reserved.add(number)
        return number

    async def repository(self, top: Path) -> asyncio.Lock:
        """Return the lock keyed by the real common Git directory of this checkout."""
        self._program(top)

        def common() -> Path:
            root = worktrees.common_top(top)
            if not (root / ".git").is_dir():
                raise IsolationError(f"{top} is not in a Git repository.")
            return (root / ".git").resolve()

        try:
            key = await _thread(common)
        except (OSError, worktrees.WorktreeError) as error:
            raise IsolationError(str(error)) from error
        lock = _LOCKS.get(key)
        if lock is None:
            lock = asyncio.Lock()
            _LOCKS[key] = lock
        return lock

    async def made(self, top: Path, name: str, base: str) -> WorktreeNote:
        """Make a checkout at the recorded base, reserving cumulative capacity first."""
        if self._run_id is not None and (
            re.fullmatch(re.escape(self._run_id[-8:]) + r"-[0-9]{3,}", name) is None
            or int(name.rsplit("-", 1)[-1]) < 1
        ):
            raise IsolationError(
                "The worktree name must use this run's eight-digit suffix and index."
            )
        number = int(name.rsplit("-", 1)[-1]) if self._run_id is not None else None
        issued = number in self._reserved
        if issued:
            self._reserved.discard(number)
        git = self._program(top)
        lock = await self.repository(top)
        async with self._accounting, lock:
            if self._broken:
                raise IsolationError("Isolation persistence failed; no further checkout can start.")
            calls = self._usage.calls if issued else max(self._usage.calls + 1, number or 0)
            if calls > self._calls:
                raise IsolationError(
                    f"This run and its resumes reached {self._calls} isolated calls."
                )
            if len(self._usage.kept) >= self._kept:
                raise IsolationError(
                    f"This run already retains {self._kept} worktrees. "
                    "List and explicitly clean up unwanted checkouts first."
                )
            return await self._create(git, top, name, base, calls=calls, kept=False)

    async def _create(
        self,
        git: str,
        top: Path,
        name: str,
        base: str,
        *,
        calls: int,
        kept: bool,
        ref: str | None = None,
    ) -> WorktreeNote:
        """Make a checkout within the copy allowance; the caller holds both locks.

        An agent's checkout is reserved with kept=False until it finishes; a script's
        worktree is kept from the start, at its base, until the user cleans it up, and
        remembers the ref that the script named as its base.
        """
        head = base if kept else None
        try:
            estimate = await _thread(lambda: worktrees.copy_size(git, top))
            remaining = self._copies - self._usage.copied_bytes
            if estimate > remaining:
                raise IsolationError(
                    f"Copies from {top} need {estimate} bytes; only {remaining} "
                    f"of {self._copies} remain across resumes."
                )
            reserved = replace(
                self._usage,
                calls=max(calls, self._usage.calls),
                copied_bytes=self._usage.copied_bytes + estimate,
            )
            self._save(reserved)

            def created(made: worktrees.Worktree) -> None:
                note = WorktreeNote(made.name, made.branch, str(made.path), base, head, kept, ref)
                try:
                    self._save(
                        replace(
                            self._usage,
                            copied_bytes=self._usage.copied_bytes - estimate + made.copied_bytes,
                            kept=(*self._usage.kept, note),
                        )
                    )
                except IsolationError as error:
                    raise IsolationError(str(error), note=replace(note, kept=True)) from error

            made = await _thread(
                lambda: worktrees.made(
                    git,
                    top,
                    name,
                    base=base,
                    max_copied_bytes=estimate,
                    min_free_bytes=self._minimum,
                ),
                created,
            )
        except (OSError, worktrees.WorktreeError) as error:
            if isinstance(error, worktrees.WorktreeError) and error.retained is not None:
                left = error.retained
                note = WorktreeNote(left.name, left.branch, str(left.path), base, None, True, ref)
                try:
                    self._retained(note)
                except IsolationError as recording:
                    raise IsolationError(f"{error}; {recording}", note=note) from error
                raise IsolationError(str(error), note=note) from error
            raise IsolationError(str(error)) from error
        return WorktreeNote(made.name, made.branch, str(made.path), base, head, kept, ref)

    def cwd_in(self, note: WorktreeNote, top: Path, cwd: Path) -> Path:
        """Map an actual parent-checkout subdirectory into its isolated checkout."""
        try:
            path = Path(note.path)
            self._checked(note)
            relative = cwd.resolve().relative_to(top.resolve())
            mapped = path / relative
            if mapped.resolve() != mapped or not mapped.is_dir():
                raise IsolationError(
                    f"The mapped working directory {mapped} is absent or is a link."
                )
            return mapped
        except (ValueError, OSError, worktrees.WorktreeError) as error:
            raise IsolationError(
                f"The working directory cannot be mapped: {error}", note=note
            ) from error

    @staticmethod
    def _checked(note: WorktreeNote) -> Path:
        path = Path(note.path)
        if (
            not path.is_absolute()
            or note.name != path.name
            # A worktree that Columbina, as the program was called before, made has its branch.
            or note.branch not in (worktrees.BRANCHES + note.name, former.BRANCHES + note.name)
            or worktrees.registered_root(path) != path
        ):
            raise IsolationError(
                f"{note.path} is not the registered worktree named by its record.", note=note
            )
        return path.parent.parent.parent

    def _retained(self, note: WorktreeNote) -> None:
        kept = tuple(one for one in self._usage.kept if one.path != note.path)
        self._save(replace(self._usage, kept=(*kept, note)))

    def _authority(self, git: str, note: WorktreeNote) -> Path:
        top = self._checked(note)
        if not any(
            (one.path, one.name, one.branch, one.base)
            == (note.path, note.name, note.branch, note.base)
            for one in self._usage.kept
        ):
            raise IsolationError(
                f"{note.path} is not owned by this run or its restored chain.", note=note
            )
        if not any(
            str(one.path) == note.path and one.branch == note.branch
            for one in worktrees.listed(git, top)
        ):
            raise IsolationError(f"The registered branch of {note.path} has changed.", note=note)
        return top

    def _forgotten(self, note: WorktreeNote) -> None:
        self._save(
            replace(
                self._usage, kept=tuple(one for one in self._usage.kept if one.path != note.path)
            )
        )

    async def finished(self, note: WorktreeNote, *, message: str) -> WorktreeNote:
        """Remove an unchanged checkout; commit and retain every changed checkout."""
        top = await _thread(lambda: self._checked(note))
        git = self._program(Path(note.path))
        lock = await self.repository(top)
        async with self._accounting, lock:
            path = Path(note.path)
            await _thread(lambda: self._authority(git, note))
            dirty = True
            retained = replace(note, kept=True)
            try:
                dirty = await _thread(lambda: worktrees.changed(git, path, note.base))
                if (
                    dirty
                    or note.kept
                    or any(one.path == note.path and one.kept for one in self._usage.kept)
                ):
                    head = await _thread(lambda: worktrees.committed(git, path, message))
                    if head is None:
                        head = await _thread(lambda: worktrees.head(git, path))
                    retained = replace(note, kept=True, head=head)
                    self._retained(retained)
                    return retained
                attempt = 0
                while True:
                    try:
                        await _thread(
                            lambda: worktrees.removed(git, top, note.name, force=True),
                            lambda removed: self._forgotten(note),
                        )
                        return replace(note, kept=False)
                    except worktrees.WorktreeError:
                        if attempt == 3 or not await _thread(lambda: os.path.lexists(path)):
                            raise
                        attempt += 1
                        await asyncio.sleep(1)
            except asyncio.CancelledError:
                if any(one.path == note.path for one in self._usage.kept):
                    self._retained(retained)
                raise
            except (OSError, worktrees.WorktreeError, IsolationError) as error:
                if not await _thread(lambda: os.path.lexists(path)):
                    self._forgotten(note)
                    raise IsolationError(str(error)) from error
                try:
                    self._retained(retained)
                except IsolationError as recording:
                    raise IsolationError(f"{error}; {recording}", note=retained) from error
                reason = str(error) if dirty else f"the worktree could not be removed: {error}"
                raise IsolationError(reason, note=retained) from error

    async def cleanup(self, targets: Sequence[WorktreeNote]) -> tuple[WorktreeNote, ...]:
        """Explicitly discard only the exact listed targets selected by a user cleanup action."""
        if len({note.path for note in targets}) != len(targets):
            raise IsolationError("A cleanup target was listed more than once.")
        for note in targets:
            if note not in self._usage.kept:
                raise IsolationError(
                    f"{note.path} was not one of this run's listed cleanup targets."
                )
        removed: list[WorktreeNote] = []
        for note in targets:
            top = await _thread(lambda note=note: self._checked(note))
            git = self._program(top)
            lock = await self.repository(top)
            async with self._accounting, lock:
                try:
                    await _thread(lambda git=git, note=note: self._authority(git, note))
                    await _thread(
                        lambda git=git, top=top, note=note: worktrees.removed(
                            git, top, note.name, force=True
                        ),
                        lambda removed, note=note: self._forgotten(note),
                    )
                except (OSError, worktrees.WorktreeError) as error:
                    if not await _thread(lambda note=note: os.path.lexists(note.path)):
                        self._forgotten(note)
                        raise IsolationError(str(error)) from error
                    raise IsolationError(str(error), note=note) from error
            removed.append(replace(note, kept=False))
        return tuple(removed)

    @property
    def durable(self) -> bool:
        """Whether this manager records its checkouts for one run, so a script may own some."""
        return self._run_id is not None

    def owned(self, name: str) -> WorktreeNote:
        """Find a worktree that a script of this run or of its restored chain made.

        An isolated agent's checkout is named by a number and never counts as a script's.
        """
        _, _, own = name.partition("-")
        for note in self._usage.kept:
            if note.name == name and note.kept and own and not own.isdigit():
                return note
        raise IsolationError(f"{name!r} is no worktree that this run's script made and still has.")

    async def opened(self, top: Path, name: str, base: str) -> WorktreeNote:
        """Make a script's worktree from a base, or give the one of that name and base again.

        The base is matched as the script named it, so a branch that has moved since (by a
        merge(), say) still gives the same worktree; a base named otherwise must name the
        commit that the worktree was made from. A worktree that a crash left unrecorded is
        taken back only where it is verifiably this one (worktrees.adopted). The note's head is
        the worktree's current commit. A script's worktrees count against the retained-worktree
        and copy allowances, and stay until the user cleans them up.
        """
        if self._run_id is None:
            raise IsolationError("A script's worktree needs a run that records its checkouts.")
        git = self._program(top)
        lock = await self.repository(top)
        async with self._accounting, lock:
            if self._broken:
                raise IsolationError("Isolation persistence failed; no worktree can be made.")
            try:
                found = next((one for one in self._usage.kept if one.name == name), None)
                if found is None:
                    commit = await _thread(lambda: worktrees.commit_of(git, top, base))
                    if len(self._usage.kept) + 1 > self._kept:
                        raise IsolationError(
                            f"This run already retains {self._kept} worktrees. "
                            "List and explicitly clean up unwanted checkouts first."
                        )
                    orphan = await _thread(lambda: worktrees.adopted(git, top, name, commit))
                    if orphan is None:
                        return await self._create(
                            git, top, name, commit, calls=self._usage.calls, kept=True, ref=base
                        )
                    # Its copies were reserved before the crash: the allowance is not charged again.
                    note = WorktreeNote(
                        orphan.name, orphan.branch, str(orphan.path), commit, commit, True, base
                    )
                    self._retained(note)
                    return note
                existing: WorktreeNote = found
                await _thread(lambda: self._authority(git, existing))
                if existing.ref != base:
                    commit = await _thread(lambda: worktrees.commit_of(git, top, base))
                    if existing.base != commit:
                        raise IsolationError(
                            f"The worktree {name} was made from {existing.base}, not from {base} "
                            f"({commit}): give the other base another name."
                        )
                now = await _thread(lambda: worktrees.head(git, Path(existing.path)))
                return replace(existing, head=now)
            except (OSError, worktrees.WorktreeError) as error:
                raise IsolationError(str(error)) from error

    async def merges_nothing(self, source: str, top: Path) -> bool:
        """Whether a merge of a script's worktree into the parent checkout would add nothing.

        Its work is all committed and already in the history of the parent checkout
        (worktrees.already_merged), as when a resume performs a finished merge again.
        """
        note = self.owned(source)
        git = self._program(top)
        lock = await self.repository(top)
        async with self._accounting, lock:
            try:
                await _thread(lambda: self._authority(git, note))
                return await _thread(lambda: worktrees.already_merged(git, Path(note.path), top))
            except (OSError, worktrees.WorktreeError) as error:
                raise IsolationError(str(error)) from error

    async def merged(
        self, source: str, into: str | None, top: Path, *, message: str
    ) -> worktrees.Merge:
        """Merge a script's worktree into another of its worktrees, or into the parent checkout.

        Both worktrees must be this run's and still registered on their branches; the parent
        checkout must be the one recorded when the source was made (worktrees.merged_into).
        """
        note = self.owned(source)
        target = None if into is None else self.owned(into)
        git = self._program(top)
        lock = await self.repository(top)
        async with self._accounting, lock:
            try:
                for one in (note,) if target is None else (note, target):
                    await _thread(lambda one=one: self._authority(git, one))
                return await _thread(
                    lambda: worktrees.merged_into(
                        git,
                        Path(note.path),
                        None if target is None else Path(target.path),
                        parent=top,
                        message=message,
                    )
                )
            except (OSError, worktrees.WorktreeError) as error:
                raise IsolationError(str(error)) from error
