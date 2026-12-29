"""What ``clavilux worktrees`` does: the worktrees of the tasks of a project, made and ended.

``list`` says what worktrees the project of the directory has. ``add NAME`` makes one for a task,
and says where it is: a session that is begun there changes no file of the project. ``merge
NAME`` takes the work of a task into the branch of the project, and ``remove NAME`` drops it;
either takes the worktree away. With ``--json`` what is said is a document of JSON, for another
program. See :mod:`clavilux.worktrees`.
"""

import os
import sys
from collections.abc import Callable, Mapping
from pathlib import Path

from clavilux import programs, worktrees
from clavilux.worktrees import Worktree, WorktreeError

__all__ = ["ADD", "LIST", "MERGE", "REMOVE", "WORKTREES", "run"]

WORKTREES = "worktrees"
LIST = "list"
ADD = "add"
MERGE = "merge"
REMOVE = "remove"


def _shown(worktree: Worktree) -> dict[str, object]:
    return {
        "name": worktree.name,
        "path": str(worktree.path),
        "branch": worktree.branch,
        "copied": list(worktree.copied),
    }


def run(
    what: str,
    name: str | None,
    *,
    cwd: Path,
    force: bool,
    as_json: bool,
    say: Callable[[str], None],
    tell: Callable[[str], None] | None = None,
    answer: Callable[[Mapping[str, object]], None],
    target: Path | None = None,
    runs: Path | None = None,
) -> int:
    """Carry out the command, and return its exit code.

    Args:
        what: ``list``, ``add``, ``merge`` or ``remove``.
        name: The task, for all but ``list``.
        cwd: A directory of the project.
        force: Whether ``remove`` takes away what was not committed.
        as_json: Whether what is said is a document of JSON.
        say: Says a line to a person.
        tell: Reports errors to the terminal.
        answer: Writes a document of JSON.
        target: Explicit actual checkout for merging an older worktree without a parent record.
        runs: Folder containing records of active runs.
    """
    git = programs.found("git", os.environ.get("PATH", ""), outside=[cwd])
    try:
        if git is None:
            if sys.platform == "darwin":  # pragma: macos only
                raise WorktreeError(
                    "git is not installed: run xcode-select --install, or install git"
                )
            raise WorktreeError("git is not on the search path")
        busy: set[str] = set()
        if runs is not None and what in {LIST, MERGE, REMOVE}:
            from clavilux.workflows.records import RunStore, RunStoreError

            store = RunStore(runs)
            for path in runs.glob("*/*/run.json"):
                try:
                    files = store.at(path.parent)
                    lock = store.lock(files)
                    if lock is None:
                        record = store.read(files)
                        busy.update((record.chain_id[-8:], record.id[-8:]))
                    else:
                        lock.release()
                except RunStoreError as error:
                    if what != LIST:
                        raise WorktreeError(
                            f"Cannot confirm workflow ownership: {error}"
                        ) from error

        def in_use(task_name: str) -> bool:
            return task_name.partition("-")[0] in busy

        if what == LIST:
            found = worktrees.listed(git, cwd)
            if as_json:
                answer(
                    {
                        "worktrees": [
                            {**_shown(one), **({"busy": True} if in_use(one.name) else {})}
                            for one in found
                        ]
                    }
                )
            elif not found:
                say("There are no worktrees. 'clavilux worktrees add NAME' makes one for a task.")
            else:
                say(
                    "\n".join(
                        f"{one.name}  {one.branch}  {one.path}"
                        + ("  (workflow running)" if in_use(one.name) else "")
                        for one in found
                    )
                )
            return 0
        task = str(name)
        if what in {MERGE, REMOVE} and in_use(worktrees.named(task)):
            raise WorktreeError("A running workflow owns this worktree. Stop it before proceeding.")
        if what == ADD:
            done = worktrees.made(git, cwd, task)
            told = f"Made {done.name} at {done.path}, on the branch {done.branch}."
            if done.copied:
                told += f" Copied into it: {', '.join(done.copied)}."
        elif what == MERGE:
            done = worktrees.merged(git, cwd, worktrees.named(task), target=target)
            told = f"Merged {done.branch} into the project, and took {done.name} away."
        else:
            name = worktrees.named(task)
            if not force:
                source = next((w for w in worktrees.listed(git, cwd) if w.name == name), None)
                if source and not worktrees.already_merged(git, source.path, cwd):
                    raise worktrees.WorktreeError(
                        "This worktree has uncommitted or unmerged changes. Merge it first, "
                        "or use --force to discard its work."
                    )
            done = worktrees.removed(git, cwd, name, force=force)
            told = f"Took {done.name} away, with its branch {done.branch}."
    except WorktreeError as error:
        if as_json:
            answer({"error": str(error)})
        else:
            if tell is not None:
                tell(str(error))
            else:
                say(f"clavilux: {error}")
        return 2
    if as_json:
        answer({**_shown(done), "done": what})
    else:
        say(told)
    return 0
