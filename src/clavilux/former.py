"""What the program left behind when it was called Columbina, and how it is taken up.

The program was called Columbina before it was called Clavilux. A user who had it then has
data that it wrote: a home folder ``~/.columbina``, a folder ``.columbina`` in each project,
a folder ``~/Columbina`` for the assistants, variables of the environment that begin with
``COLUMBINA_``, keys in the keyring under the old name, and markers in files. Clavilux reads
all of that, and what is a folder it renames once, the first time it needs it:

- The variables are copied to their new names when the package is imported, where the new
  name is not set, so that every later read and every child process sees them.
- A folder of the old name is renamed to the new name where the new one is not there yet.
  Where the rename fails (a file in it is in use, or the new place is on another volume),
  the old folder is used as it is for this run, and the log says so.

The desktop application does the same with the same folders, and whichever starts first
renames them.
"""

from __future__ import annotations

import logging
import os
import re
from collections.abc import Mapping, MutableMapping
from pathlib import Path

__all__ = [
    "BRANCHES",
    "FOLDER",
    "FOLDERS",
    "HOME",
    "PARENT_FILE",
    "before",
    "beside",
    "carry_variables",
    "folder",
    "home",
    "keyring_names",
    "moved",
    "path_now",
    "path_now_of",
    "plugin",
    "plugin_named",
    "variable",
]

logger = logging.getLogger("clavilux.former")

PREFIX = "COLUMBINA_"
"""What the variables of the environment began with."""

NEW_PREFIX = "CLAVILUX_"
"""What they begin with now."""

HOME = ".columbina"
"""The home folder in the folder of the user, where ``CLAVILUX_HOME`` names none."""

NEW_HOME = ".clavilux"

FOLDER = ".columbina"
"""The folder of the program in a project."""

NEW_FOLDER = ".clavilux"

FOLDERS = (NEW_FOLDER, FOLDER)
"""The names of the folder of the program in a project, the one that is used now first."""

BESIDE = "Columbina"
"""The folder beside the home that holds the folders of the assistants."""

NEW_BESIDE = "Clavilux"

BRANCHES = "columbina/"
"""What the branch of a worktree of a task began with."""

PARENT_FILE = "columbina-parent.json"
"""The record of the checkout that a worktree of a task was made from."""

KEYRING = "columbina"
"""What the keys of a file were filed under in a keyring, before the place of the file."""

_MODULE = re.compile(r"^columbina(?=$|[.:])")
"""The package of the program, at the beginning of an import path."""


def carry_variables(environ: MutableMapping[str, str]) -> list[str]:
    """Give each variable ``COLUMBINA_X`` the name ``CLAVILUX_X`` too, where that is not set.

    The old one stays as it is. A variable whose new name is set, even to nothing, keeps
    what it is set to.

    Returns:
        The new names that were set, in the order of the environment.
    """
    carried: list[str] = []
    for name, value in list(environ.items()):
        if not name.startswith(PREFIX):
            continue
        new = variable(name)
        if new not in environ:
            environ[new] = value
            carried.append(new)
    return carried


def variable(name: str) -> str:
    """Return the name that a variable of the environment has now.

    That is ``CLAVILUX_X`` for ``COLUMBINA_X``, and any other name as it is.
    """
    return NEW_PREFIX + name[len(PREFIX) :] if name.startswith(PREFIX) else name


def moved(old: Path, new: Path) -> Path:
    """Rename a folder of the old name to the new name once, and return the folder to use.

    Nothing is renamed where something is at the new place already, or where there is no
    folder at the old one: the new place is used then. Where the rename fails, the old
    folder is used, and the log says why.
    """
    return _moved(old, new)[0]


def _moved(old: Path, new: Path) -> tuple[Path, bool]:
    """Do what :func:`moved` does, and say also whether the folder was renamed just now."""
    if os.path.lexists(new) or not old.is_dir():
        return new, False
    try:
        old.rename(new)
    except OSError as error:
        if os.path.lexists(new):
            # Another process renamed it at the same moment.
            return new, False
        logger.warning(
            "%s could not be renamed to %s (%s), so %s is used as it is for now",
            old,
            new,
            error.strerror or type(error).__name__,
            old,
        )
        return old, False
    logger.warning(
        "%s was renamed to %s. If tracked by Git, include this rename in your next commit.",
        old,
        new,
    )
    return new, True


def home(env: Mapping[str, str]) -> Path:
    """Return the home folder of the program, renaming that of Columbina where it is the one.

    ``CLAVILUX_HOME`` names it where it is set. A ``COLUMBINA_HOME`` is that variable too,
    by :func:`carry_variables`, and the folder that it names is used where it is, as it is.
    Otherwise it is ``~/.clavilux``, which ``~/.columbina`` becomes.
    """
    named = env.get("CLAVILUX_HOME")
    if named:
        return Path(named).expanduser()
    user = Path.home()
    return moved(user / HOME, user / NEW_HOME)


def beside(home: Path) -> Path:
    """Return the folder beside the home that holds the folders of the assistants.

    It is ``Clavilux`` in the folder that holds the home, which ``Columbina`` there becomes.
    """
    return moved(home.parent / BESIDE, home.parent / NEW_BESIDE)


def folder(base: Path) -> str:
    """Return the name of the folder of the program in a directory of a project.

    It is ``.clavilux``. Where only ``.columbina`` is there, that is renamed first, and the
    worktrees of tasks in it are told to git at their new place; where the rename fails, it
    is ``.columbina`` for this run.

    Args:
        base: The directory, usually the root of the project.
    """
    used, renamed = _moved(base / FOLDER, base / NEW_FOLDER)
    if renamed and (used / "worktrees").is_dir():
        # Loaded here: the worktrees go by what this module says of the old names.
        from clavilux import worktrees

        worktrees.repaired(base)
    return used.name


def plugin(path: str) -> str:
    """Return the import path of a plugin with the package of Columbina named by its new name.

    ``columbina.llm.adapters.openai_chat`` becomes ``clavilux.llm.adapters.openai_chat``, and
    every other path stays as it is.
    """
    return _MODULE.sub("clavilux", path)


def plugin_named(value: object) -> object:
    """Return what a profile says of the plugin of an entry, with :func:`plugin` applied to it.

    What is no text is left to the check of the entry.
    """
    return plugin(value) if isinstance(value, str) else value


def path_now(written: str) -> str:
    """Return a path that was written down under a folder ``.columbina`` as it is now.

    That is the same path under ``.clavilux``, where the one that was written is gone and
    that one is there: the folder was renamed. Any other path is returned as it is.
    """
    path = Path(written)
    if FOLDER not in path.parts:
        return written
    renamed = Path(*(NEW_FOLDER if part == FOLDER else part for part in path.parts))
    if os.path.lexists(path) or not os.path.lexists(renamed):
        return written
    return str(renamed)


def path_now_of(cls: object, written: str | None) -> str | None:
    """Apply :func:`path_now` to a field of a record, as a validator of pydantic."""
    return written if written is None else path_now(written)


def before(path: Path) -> Path:
    """Return a path as it was before the folders of the program were renamed.

    ``.clavilux`` was ``.columbina`` then, and ``Clavilux`` beside the home was ``Columbina``.
    """
    renamed = {NEW_HOME: HOME, NEW_FOLDER: FOLDER, NEW_BESIDE: BESIDE}
    return Path(*(renamed.get(part, part) for part in path.parts))


def keyring_names(path: Path) -> list[str]:
    """Return the names under which Columbina filed the keys of a file in a keyring.

    That is its old name before the place of the file, the place as it is now and as it
    was before the folders of the program were renamed.

    Args:
        path: The file of keys, with every link followed.
    """
    names = [f"{KEYRING} {path}"]
    if before(path) != path:
        names.append(f"{KEYRING} {before(path)}")
    return names
