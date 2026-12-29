"""Saved workflows: scripts that a person kept, and the ones that come with Clavilux.

A saved workflow is a file of Markdown whose name is the name of the
workflow. It begins with a few lines of YAML between two lines of three
dashes, and its first fenced block marked ``python`` is the script. ::

    .clavilux/workflows/review-changes.md

    ---
    name: review-changes
    description: Review the changes of the branch, and keep what three skeptics fail to refute.
    when_to_use: Before a branch is merged.
    ---

    ```python
    META = {"name": "review-changes", "description": "..."}
    ...
    ```

It is Markdown and not Python so that the linters of a project do not check
a file whose top level awaits. ``name`` has to be the name of the file, and
so has the name in the script's ``META``.

Workflows are looked for in three places, in the order in which they count:
the project's ``.clavilux/workflows``, the user's directory of saved
workflows, and the ones that come with the program. Of two of one name the
first is the workflow, as with kinds of subagent; a built-in one is reached
all the same as ``builtin:<name>``. A file in a project is somebody else's
work: a link there is not followed, and its script cannot choose models. The
user's own directory follows links, and its scripts and the built-in ones may
choose models. A script that runs another by ``workflow("name")`` reaches the
project's workflows only by a name that it writes as text, which the consent
to its run shows with the place that it reaches, unless the script is itself
one of the project's.

A person saves a run's script as a workflow, never a model: the frontends
call :meth:`SavedWorkflows.save`, which writes the file itself.
"""

from __future__ import annotations

import ast
import asyncio
import json
import logging
import os
import re
from collections.abc import Callable, Mapping, Sequence
from dataclasses import dataclass
from pathlib import Path
from typing import BinaryIO, Literal, cast

import yaml
from pydantic import JsonValue

from clavilux import files, former, frontmatter, places
from clavilux.agent import CONTEXT_PREFIX, Agent, ContextSource
from clavilux.frontmatter import FrontMatterError
from clavilux.fs import bound, locate
from clavilux.places import Root, RootError
from clavilux.project import root_of
from clavilux.session import EventData, Projection, SessionEvent, UserMessageEvent

from .script import MAX_SOURCE, Problem, Script, ScriptInvalid, Where, parsed
from .types import RunSource

__all__ = [
    "BUILTIN",
    "CATALOG_CHARS",
    "LINE_CHARS",
    "MAX_BYTES",
    "NAME",
    "ORDER",
    "PREFIX",
    "SOURCE",
    "SUFFIX",
    "Found",
    "Invalid",
    "Known",
    "NotSaved",
    "Place",
    "SaveRefused",
    "SavedWorkflow",
    "SavedWorkflowError",
    "SavedWorkflows",
    "Scan",
    "catalog",
    "from_project",
    "merged",
    "named",
    "nested_names",
    "renamed",
    "roots",
    "scan",
    "script_of",
    "script_text",
    "valid_name",
    "written",
]

logger = logging.getLogger(__name__)

Place = Literal["project", "home", "builtin"]
"""Where a saved workflow lies: the project, the user's directory, or the program."""

SUFFIX = ".md"
"""What the name of the file of a saved workflow ends with."""

MAX_BYTES = MAX_SOURCE
"""How long the file of a saved workflow may be: as long as a script may be."""

NAME = re.compile(r"[a-z0-9][a-z0-9._-]{0,63}")
"""What the name of a saved workflow is made of."""

PREFIX = "builtin:"
"""What names a built-in workflow even where a saved one of its name shadows it."""

BUILTIN = Path(__file__).parent / "builtin"
"""The directory of the workflows that come with the program."""

SOURCE = "workflows"
"""The name of the context source that lists the saved workflows to a conversation."""

ORDER = 135
"""Where that source stands: after the skills, before the mode."""

CATALOG_CHARS = 6000
"""How long the list of saved workflows that a conversation is told of may be."""

LINE_CHARS = 300
"""How many characters of what a workflow is for its line in the list has at most."""

_MAX_ENTRIES = 1000
"""How many entries of a place are looked at."""

_KEYS = ("name", "description", "when_to_use")
_MEANT = {"whentouse": "when_to_use", "whentouseit": "when_to_use", "about": "description"}
"""The key that a spelling was meant to be, going by its letters alone."""

_DEVICES = frozenset(
    {
        "con",
        "prn",
        "aux",
        "nul",
        *(f"com{n}" for n in range(1, 10)),
        *(f"lpt{n}" for n in range(1, 10)),
    }
)
"""Names that Windows keeps for devices: a file of such a name cannot be made there."""

_OPEN = re.compile(r" {0,3}(?P<fence>`{3,}|~{3,})[ \t]*(?P<info>[^\n]*)")
_INTRO = (
    "These saved workflows are there; run one with the tool workflow and its name, with the "
    "args it asks for."
)
_GONE = (
    "No saved workflow is there any more. The saved workflows that you were told of before "
    "cannot be run by their names."
)


class SavedWorkflowError(Exception):
    """A saved workflow cannot be used. The text says why, for whoever wrote its file."""


class NotSaved(LookupError):  # noqa: N818 - the tool's failure is named WORKFLOW_NOT_SAVED.
    """No saved workflow has the name that was asked for."""


class SaveRefused(Exception):  # noqa: N818 - a person is told why a save was refused.
    """A run's script was not saved. The text says why, for the person who asked.

    Attributes:
        kind: What stood in the way: a name that cannot be used, a file of
            that name that is there already, a place that cannot be written,
            or a script that cannot be a saved workflow.
    """

    def __init__(self, kind: Literal["name", "taken", "place", "script"], message: str) -> None:
        super().__init__(message)
        self.kind: Literal["name", "taken", "place", "script"] = kind


@dataclass(frozen=True, slots=True)
class SavedWorkflow:
    """A saved workflow that was found.

    Attributes:
        name: What it is called.
        description: What it does, as its file says.
        when_to_use: When to run it, if its file says.
        place: Where it lies.
        file: Where its file lies, with every link followed.
        root: The place that it was found in.
    """

    name: str
    description: str
    when_to_use: str | None
    place: Place
    file: Path
    root: Root

    @property
    def qualified(self) -> str:
        """The name that reaches this very workflow: a built-in one's has the prefix."""
        return PREFIX + self.name if self.place == "builtin" else self.name

    @property
    def may_choose_model(self) -> bool:
        """Whether its script may name models: not where it lies in a project."""
        return self.place != "project"

    def source(self) -> RunSource:
        """Where a run of it comes from."""
        return RunSource("saved", str(self.file), self.qualified, self.may_choose_model)

    def to_json(self, *, shadowed: bool = False) -> dict[str, JsonValue]:
        """What a frontend is told of it. ``shadowed`` is written only where it holds."""
        told: dict[str, JsonValue] = {
            "name": self.name,
            "description": self.description,
            "when_to_use": self.when_to_use,
            "place": self.place,
        }
        if shadowed:
            told["shadowed"] = True
        return told


@dataclass(frozen=True, slots=True)
class Invalid:
    """A file in a place that looks like a saved workflow and cannot be used or read."""

    file: Path
    root: Root
    reason: str


@dataclass(frozen=True, slots=True)
class Scan:
    """What one place holds."""

    root: Root
    workflows: tuple[SavedWorkflow, ...] = ()
    invalid: tuple[Invalid, ...] = ()


@dataclass(frozen=True, slots=True)
class Found:
    """What all places hold together.

    Attributes:
        workflows: The workflows, by name, the name first in order. Of two of
            one name, this is the one whose place comes first.
        shadowed: The workflows that were passed over for one of the same name.
        invalid: What looks like a saved workflow and cannot be used.
    """

    workflows: Mapping[str, SavedWorkflow]
    shadowed: tuple[SavedWorkflow, ...] = ()
    invalid: tuple[Invalid, ...] = ()


def valid_name(name: str) -> bool:
    """Tell whether a name can be the name of a saved workflow on every system."""
    return NAME.fullmatch(name) is not None and name.split(".", 1)[0] not in _DEVICES


def _place(root: Root) -> Place:
    return cast(Place, root.label)


def _meant(key: object) -> str | None:
    if not isinstance(key, str):
        return None
    return _MEANT.get(key.lower().replace("-", "").replace("_", ""))


def _header(content: bytes, name: str, file: Path, root: Root) -> tuple[SavedWorkflow, str]:
    """Read the first lines of a saved workflow, and return it with the text that follows them.

    Raises:
        SavedWorkflowError: The file is not one of a saved workflow of that name.
    """
    try:
        fields, body = frontmatter.read(content, name + SUFFIX)
        for key in fields:
            if key in _KEYS:
                continue
            meant = _meant(key)
            hint = (
                f"The keys of a saved workflow are: {', '.join(_KEYS)}"
                if meant is None
                else f"What is meant is spelled {meant!r}"
            )
            raise SavedWorkflowError(f"the key {frontmatter.shown(key)} is not known. {hint}")
        given = frontmatter.text(fields, "name")
        if given != name:
            raise SavedWorkflowError(
                f"the file calls the workflow {frontmatter.shown(given)}, and by its own name it "
                f"would be {name!r}. The two have to be the same"
            )
        description = frontmatter.text(fields, "description")
        when = frontmatter.text(fields, "when_to_use") if "when_to_use" in fields else None
    except FrontMatterError as error:
        raise SavedWorkflowError(str(error)) from None
    return SavedWorkflow(name, description, when, _place(root), file, root), body


def script_text(body: str) -> str:
    """Return the first fenced block marked ``python`` of a text, without its fences.

    A block of another kind is passed over whole, so a ``python`` block shown
    inside it is not taken.

    Raises:
        SavedWorkflowError: There is no such block, or it is not closed.
    """
    lines = body.split("\n")
    at = 0
    while at < len(lines):
        opening = _OPEN.fullmatch(lines[at])
        at += 1
        if opening is None:
            continue
        fence = opening["fence"]
        info = opening["info"]
        kind = info.split()[0] if info.split() else ""
        if fence[0] == "`" and "`" in info:
            # Backticks in what follows the fence make it text, as Markdown reads it.
            continue
        closing = re.compile(rf" {{0,3}}{re.escape(fence[0])}{{{len(fence)},}}[ \t]*")
        inside: list[str] = []
        while at < len(lines) and closing.fullmatch(lines[at]) is None:
            inside.append(lines[at])
            at += 1
        if at == len(lines):
            what = "the python block" if kind == "python" else "a fenced block"
            raise SavedWorkflowError(f"{what} is not closed by a fence like its first one")
        at += 1
        if kind == "python":
            return "\n".join(inside) + "\n"
    raise SavedWorkflowError("it holds no fenced block marked python, which is the script")


def _opened(root: Root, file: Path) -> BinaryIO | None:
    """Open a file of a place, or return ``None`` if it is gone.

    Raises:
        SavedWorkflowError: It lies behind a link that is not followed, or is no file.
        OSError: It cannot be opened.
    """
    try:
        return places.opened(root, file)
    except RootError as error:
        raise SavedWorkflowError(str(error)) from None
    except bound.NotAFileError:
        raise SavedWorkflowError("it is not a file") from None


def _content(opened: BinaryIO) -> bytes:
    """Read an open file of a place whole.

    Raises:
        SavedWorkflowError: It is too long.
        OSError: It cannot be read.
    """
    # One byte more than is allowed is asked for, so a file that grows is found out too.
    content = opened.read(MAX_BYTES + 1)
    if len(content) > MAX_BYTES:
        raise SavedWorkflowError(f"it has more than {MAX_BYTES} bytes")
    return content


def _read(root: Root, file: Path) -> bytes | None:
    """Read a file of a place, or return ``None`` if it is gone.

    Raises:
        SavedWorkflowError: It lies behind a link that is not followed, is no
            file, or is too long.
        OSError: It cannot be read.
    """
    opened = _opened(root, file)
    if opened is None:
        return None
    with opened:
        return _content(opened)


_Stamp = tuple[int, int, int]
"""The size, the time of the last change and the number of a file, as the system tells them."""

Known = dict[tuple[Root, str], tuple[_Stamp, SavedWorkflow | str]]
"""What the files of places were found to be when last read: a workflow, or why they are none.

A file whose stamp is still the same is not read again.
"""


def _entry(
    there: Path,
    root: Root,
    entry: bound.Listed,
    before: Known | None = None,
    after: Known | None = None,
) -> SavedWorkflow | None:
    """Return the workflow that an entry of a place is, or ``None`` if it is none.

    Args:
        there: Where the entry lies.
        root: The place.
        entry: The entry, as the place was listed.
        before: What files were found to be before. A file that has not
            changed since is taken from here and not read.
        after: Where what the file is found to be now is written.

    Raises:
        SavedWorkflowError: The entry looks like a saved workflow and cannot be used.
        OSError: It cannot be read.
    """
    if not entry.name.endswith(SUFFIX) or entry.name.startswith("."):
        return None
    if entry.kind not in ("file", "link"):
        return None
    name = entry.name.removesuffix(SUFFIX)
    if not valid_name(name):
        raise SavedWorkflowError(
            f"{name!r} cannot be the name of a workflow: a name is made of lower-case letters, "
            "digits, dots, dashes and underscores, begins with a letter or a digit, and has 64 "
            "characters at most"
        )
    try:
        file = places.target(root, there, entry)
    except RootError as error:
        raise SavedWorkflowError(str(error)) from None
    opened = _opened(root, file)
    if opened is None:
        # Gone since the place was listed.
        return None
    with opened:
        status = os.fstat(opened.fileno())
        stamp = (status.st_size, status.st_mtime_ns, status.st_ino)
        key = (root, str(file))
        known = None if before is None else before.get(key)
        if known is not None and known[0] == stamp:
            found = known[1]
        else:
            try:
                found = _header(_content(opened), name, file, root)[0]
            except SavedWorkflowError as error:
                found = str(error)
    if after is not None:
        after[key] = (stamp, found)
    if isinstance(found, str):
        raise SavedWorkflowError(found)
    return found


def scan(root: Root, before: Known | None = None, after: Known | None = None) -> Scan:
    """Look for saved workflows in one place.

    A place that is not there holds nothing. A file that cannot be used or
    read is written down, and the ones beside it are looked at all the same.
    With ``before`` and ``after``, a file that has not changed since it was
    last read is not read again (see :func:`_entry`).

    Raises:
        OSError: The place is there and cannot be looked into.
    """
    try:
        looked = places.listed(root, _MAX_ENTRIES)
    except RootError as error:
        return Scan(root, invalid=(Invalid(root.path, root, str(error)),))
    if looked is None:
        return Scan(root)
    base, entries, more = looked
    found: list[SavedWorkflow] = []
    invalid: list[Invalid] = []
    if more:
        reason = f"it holds more than {_MAX_ENTRIES} entries, and the rest is not looked at"
        invalid.append(Invalid(base, root, reason))
    for entry in entries:
        there = base / entry.name
        try:
            workflow = _entry(there, root, entry, before, after)
        except SavedWorkflowError as error:
            invalid.append(Invalid(there, root, str(error)))
        except OSError as error:
            invalid.append(Invalid(there, root, f"it cannot be read: {error.strerror or error}"))
        else:
            if workflow is not None:
                found.append(workflow)
    return Scan(root, tuple(found), tuple(invalid))


def merged(scans: Sequence[Scan]) -> Found:
    """Put together what the places hold, the first place first."""
    workflows: dict[str, SavedWorkflow] = {}
    shadowed: list[SavedWorkflow] = []
    invalid: list[Invalid] = []
    for found in scans:
        invalid.extend(found.invalid)
        for workflow in found.workflows:
            if workflow.name in workflows:
                shadowed.append(workflow)
            else:
                workflows[workflow.name] = workflow
    return Found(dict(sorted(workflows.items())), tuple(shadowed), tuple(invalid))


def roots(project: Path, home: Path | None) -> tuple[Root, ...]:
    """Return the places where saved workflows are looked for, in the order in which they count.

    Args:
        project: The root of the project.
        home: The user's directory of saved workflows, if the program has one.
    """
    found = [Root(project / former.folder(project) / "workflows", "project", own=False)]
    if home is not None:
        found.append(Root(home, "home", own=True))
    found.append(Root(BUILTIN, "builtin", own=True))
    return tuple(found)


def named(found: Found, name: str, *, project: bool = True) -> SavedWorkflow | None:
    """Return the workflow that a name reaches: ``builtin:x`` always the built-in one.

    Args:
        found: What the places hold.
        name: The name.
        project: Whether the project's workflows count. Without them, the
            first of the name in the other places is the workflow.
    """
    every = (*found.workflows.values(), *found.shadowed)
    if name.startswith(PREFIX):
        bare = name.removeprefix(PREFIX)
        return next((one for one in every if one.place == "builtin" and one.name == bare), None)
    if project:
        return found.workflows.get(name)
    # The shadowed ones stand in the order of their places, after the one that shadows them.
    return next((one for one in every if one.name == name and one.place != "project"), None)


def from_project(source: RunSource) -> bool:
    """Tell whether a run's script is a saved workflow of the project, or was taken up from one."""
    return (
        source.kind in ("saved", "resumed")
        and source.name is not None
        and not source.may_choose_model
    )


def nested_names(script: Script) -> tuple[tuple[str, ...], bool]:
    """Find the saved workflows that a script runs by ``workflow("name")``.

    Returns:
        The names written as text, each once, in the order in which they
        stand; and whether the script also runs one by a name that is only
        known when it runs: a name that is no text, arguments given as
        ``*`` or ``**``, or ``workflow`` handed on as a value.
    """
    calls = [node for node in ast.walk(script.tree) if isinstance(node, ast.Call)]
    callees = {id(call.func) for call in calls}
    names: list[str] = []
    computed = any(
        isinstance(node, ast.Name) and node.id == "workflow" and id(node) not in callees
        for node in ast.walk(script.tree)
    )
    for call in calls:
        if not isinstance(call.func, ast.Name) or call.func.id != "workflow":
            continue
        given = [keyword.value for keyword in call.keywords if keyword.arg == "name"]
        if call.args and not isinstance(call.args[0], ast.Starred):
            given.append(call.args[0])
        computed |= any(isinstance(arg, ast.Starred) for arg in call.args) or any(
            keyword.arg is None for keyword in call.keywords
        )
        for value in given:
            if isinstance(value, ast.Constant) and isinstance(value.value, str):
                if value.value not in names:
                    names.append(value.value)
            elif not (isinstance(value, ast.Constant) and value.value is None):
                computed = True
    return tuple(names), computed


def script_of(workflow: SavedWorkflow) -> Script:
    """Read a saved workflow anew, and return its checked script. This blocks.

    Raises:
        SavedWorkflowError: The file is gone, or can no longer be used.
        ScriptInvalid: Its script cannot run, or names itself otherwise.
        OSError: It cannot be read.
    """
    content = _read(workflow.root, workflow.file)
    if content is None:
        raise SavedWorkflowError("its file is no longer there")
    _, body = _header(content, workflow.name, workflow.file, workflow.root)
    script = parsed(script_text(body), path=str(workflow.file))
    if script.meta.name != workflow.name:
        raise ScriptInvalid(
            [
                Problem(
                    Where(1, 1),
                    f"the name of META is {script.meta.name!r}, and the saved workflow is called "
                    f"{workflow.name!r}: the two have to be the same.",
                )
            ]
        )
    return script


def _one_line(text: str) -> str:
    told = " ".join(text.split())
    return told if len(told) <= LINE_CHARS else f"{told[: LINE_CHARS - 1]}…"


def _left_out(count: int) -> str:
    return "1 more is not listed." if count == 1 else f"{count} more are not listed."


def catalog(workflows: Sequence[SavedWorkflow], limit: int = CATALOG_CHARS) -> str | None:
    """Return what a conversation is told of the saved workflows, or ``None`` with none.

    Each workflow has a line with its name and when to use it, or what it
    does. The lines that do not fit in ``limit`` characters are left out, and
    how many is said.
    """
    if not workflows:
        return None
    lines = [_INTRO]
    for count, workflow in enumerate(workflows):
        line = f"- {workflow.name}: {_one_line(workflow.when_to_use or workflow.description)}"
        left = len(workflows) - count - 1
        # Room is kept for the line that says how many were left out after this one.
        after = len(_left_out(len(workflows))) + 1 if left else 0
        if sum(len(one) + 1 for one in lines) + len(line) + after > limit:
            lines.append(_left_out(len(workflows) - count))
            break
        lines.append(line)
    return "\n".join(lines)


def _byte_starts(data: bytes) -> list[int]:
    """Where each line of a source begins, as Python's tokenizer counts lines."""
    starts = [0]
    at = 0
    while at < len(data):
        if data[at : at + 2] == b"\r\n":
            at += 2
            starts.append(at)
        elif data[at] in b"\r\n":
            at += 1
            starts.append(at)
        else:
            at += 1
    return starts


def renamed(source: str, name: str) -> str:
    """Return a script whose ``META`` has this name, and is otherwise as it was.

    Only the literal of the name is written anew, so lines and comments stay.

    Raises:
        SaveRefused: The script has no literal name in its first statement.
    """
    try:
        tree = ast.parse(source, feature_version=(3, 11))
    except SyntaxError as error:
        raise SaveRefused("script", f"the script cannot be read: {error.msg}") from None
    first = tree.body[0] if tree.body else None
    value = None
    if isinstance(first, ast.Assign) and isinstance(first.value, ast.Dict):
        for key, item in zip(first.value.keys, first.value.values, strict=True):
            if isinstance(key, ast.Constant) and key.value == "name":
                value = item
    if not isinstance(value, ast.Constant) or not isinstance(value.value, str):
        raise SaveRefused("script", "the script's META gives no name that can be written anew")
    if value.value == name:
        return source
    data = source.encode("utf-8")
    starts = _byte_starts(data)
    # A parsed node always has its end; the types of ast leave it optional.
    begin = starts[value.lineno - 1] + value.col_offset
    end = starts[cast(int, value.end_lineno) - 1] + cast(int, value.end_col_offset)
    return (data[:begin] + json.dumps(name).encode() + data[end:]).decode("utf-8")


def _fence(source: str) -> str:
    """Return a fence longer than every run of backticks in a source, so none of them closes it."""
    return "`" * max([3, *(len(run.group(0)) + 1 for run in re.finditer(r"`+", source))])


def written(name: str, source: str) -> str:
    """Return the file of a saved workflow that holds a script under this name.

    Raises:
        SaveRefused: The script cannot be a saved workflow of this name.
    """
    text = renamed(source, name)
    try:
        script = parsed(text, path=name + SUFFIX)
    except ScriptInvalid as error:
        raise SaveRefused("script", "the script cannot run:\n" + error.told(10)) from None
    meta = script.meta
    fields: dict[str, str] = {"name": name, "description": meta.description}
    if meta.when_to_use is not None and meta.when_to_use.strip():
        fields["when_to_use"] = meta.when_to_use
    if not meta.description.strip():
        raise SaveRefused("script", "the description of the script's META says nothing")
    head: str = yaml.safe_dump(
        fields, allow_unicode=True, sort_keys=False, default_flow_style=False, width=1_000_000
    )
    body = text if text.endswith("\n") else text + "\n"
    fence = _fence(body)
    content = f"---\n{head}---\n\n{fence}python\n{body}{fence}\n"
    if len(content.encode("utf-8")) > MAX_BYTES:
        raise SaveRefused("script", f"the saved workflow would have more than {MAX_BYTES} bytes")
    # What is written is read back as it will be read, so a file that would not be taken is
    # never written.
    try:
        workflow, rest = _header(
            content.encode("utf-8"), name, Path(name + SUFFIX), Root(Path(), "home", own=True)
        )
        again = script_text(rest)
    except SavedWorkflowError as error:
        raise SaveRefused("script", f"the saved workflow could not be read back: {error}") from None
    if (
        again.replace("\r\n", "\n") != body.replace("\r\n", "\n")
        or workflow.description != meta.description
    ):
        raise SaveRefused("script", "the saved workflow would not read back as it was written")
    return content


def _given(state: bool, event: SessionEvent[EventData]) -> bool:
    data = event.data
    return state or (isinstance(data, UserMessageEvent) and data.source == CONTEXT_PREFIX + SOURCE)


_GIVEN: Projection[bool] = Projection("saved-workflows-given", False, _given)
"""Whether a session was ever told of saved workflows."""


class SavedWorkflows:
    """The saved workflows of a workspace, looked for anew whenever somebody asks.

    Args:
        home: The user's directory of saved workflows, if the program has one.
    """

    def __init__(self, home: Path | None) -> None:
        self.home = home
        self._said: set[tuple[str, ...]] = set()
        self._known: Known = {}

    def _look(self, cwd: Path) -> tuple[Found, list[tuple[str, ...]]]:
        """Look into every place. This blocks.

        A file that has not changed since it was last looked at is not read
        again: the list is asked for at each turn of a conversation.
        """
        project = root_of(locate(cwd, ".").path)
        scans: list[Scan] = []
        notes: list[tuple[str, ...]] = []
        looked = roots(project, self.home)
        before, after = self._known, Known()
        for root in looked:
            try:
                scans.append(scan(root, before, after))
            except OSError as error:
                # A place that cannot be looked into holds nothing this time.
                notes.append(("place", str(root.path), error.strerror or str(error)))
        # What the places looked into now hold replaces what they held; other projects' stays.
        self._known = {key: was for key, was in before.items() if key[0] not in looked} | after
        found = merged(scans)
        notes += [("invalid", str(one.file), one.reason) for one in found.invalid]
        notes += [("passed over", str(one.file)) for one in found.shadowed]
        return found, notes

    def _tell(self, notes: Sequence[tuple[str, ...]]) -> None:
        for note in notes:
            # Each of these is written to the log once.
            if note in self._said:
                continue
            self._said.add(note)
            kind, place, *why = note
            if kind == "place":
                logger.warning(
                    "the saved workflows in %s cannot be looked for now: %s", place, why[0]
                )
            elif kind == "invalid":
                logger.warning("%s is no saved workflow that can be used: %s", place, why[0])
            else:
                logger.info(
                    "the saved workflow in %s is passed over for one of the same name", place
                )

    async def found(self, cwd: Path) -> Found:
        """Look for the saved workflows of a working directory anew."""
        found, notes = await asyncio.to_thread(self._look, cwd)
        self._tell(notes)
        return found

    async def loaded(self, cwd: Path, name: str) -> tuple[Script, RunSource]:
        """Return the checked script of a saved workflow and where a run of it comes from.

        Raises:
            NotSaved: No workflow has that name.
            SavedWorkflowError: Its file cannot be used.
            ScriptInvalid: Its script cannot run.
            OSError: Its file cannot be read.
        """
        return await self.script((await self.chosen(cwd, name))[0])

    async def chosen(
        self, cwd: Path, name: str, *, project: bool = True
    ) -> tuple[SavedWorkflow, SavedWorkflow | None]:
        """Return the saved workflow that a name reaches, and the project's one passed over.

        Args:
            cwd: The working directory, whose project is looked into.
            name: The name.
            project: Whether the project's workflows may be the one. A nested
                ``workflow("name")`` may reach them only by a name shown when
                its run was agreed to.

        Raises:
            NotSaved: No workflow that may be the one has that name.
        """
        found = await self.found(cwd)
        workflow = named(found, name, project=project)
        first = named(found, name)
        if workflow is not None:
            return workflow, None if first is workflow else first
        if first is not None:
            raise NotSaved(
                f"The saved workflow {name!r} of the project is not run here: the script of "
                "this run does not write its name as text, so it was not shown when the run "
                f"was agreed to. Write workflow({name!r}) in the script, or run it with the "
                "tool workflow and its name."
            )
        for broken in found.invalid:
            if broken.file.name == name + SUFFIX or broken.file.name == name:
                raise NotSaved(f"Invalid workflow {name!r} in {broken.file}: {broken.reason}")
        there = ", ".join(found.workflows) or "none"
        raise NotSaved(
            f"There is no saved workflow named {name!r}. The saved workflows are: {there}."
        )

    async def script(self, workflow: SavedWorkflow) -> tuple[Script, RunSource]:
        """Return the checked script of a saved workflow and where a run of it comes from.

        Raises:
            SavedWorkflowError: Its file cannot be used.
            ScriptInvalid: Its script cannot run.
            OSError: Its file cannot be read.
        """
        try:
            script = await asyncio.to_thread(script_of, workflow)
        except SavedWorkflowError as error:
            raise SavedWorkflowError(
                f"The saved workflow {workflow.qualified} cannot be used: {error}."
            ) from None
        return script, workflow.source()

    async def nested(self, cwd: Path, script: Script, source: RunSource) -> dict[str, JsonValue]:
        """Tell what saved workflows a script runs within itself, for the consent to its run.

        Returns:
            ``nested_saved``: each name that the script writes as text, with
            the place that it reaches now and the file there (``None`` for a
            built-in one, both ``None`` where no workflow has the name);
            ``nested_computed``: ``None`` if the script runs none by a name
            known only when it runs, and otherwise the places that such a
            name may reach.
        """
        names, computed = nested_names(script)
        listed: list[JsonValue] = []
        if names:
            found = await self.found(cwd)
            for name in names:
                workflow = named(found, name)
                place = None if workflow is None else workflow.place
                file = None if workflow is None or place == "builtin" else str(workflow.file)
                listed.append({"name": name, "place": place, "path": file})
        reach: JsonValue = None
        if computed:
            reach = ["project", "home", "builtin"] if from_project(source) else ["home", "builtin"]
        return {"nested_saved": listed, "nested_computed": reach}

    def _directory(self, cwd: Path, home: bool) -> Path:
        if not home:
            root = root_of(locate(cwd, ".").path)
            return root / former.folder(root) / "workflows"
        if self.home is None:
            raise SaveRefused("place", "This program has no directory for workflows of the user.")
        return self.home

    def _save(self, cwd: Path, name: str, source: str, home: bool, replace: bool) -> Path:
        if not valid_name(name):
            raise SaveRefused(
                "name",
                f"{name!r} cannot be the name of a workflow: a name is made of lower-case "
                "letters, digits, dots, dashes and underscores, begins with a letter or a "
                "digit, and has 64 characters at most.",
            )
        content = written(name, source)
        target = self._directory(cwd, home) / (name + SUFFIX)
        if not home and bound.link_on_the_way(target) is not None:
            raise SaveRefused(
                "place", f"{target} lies behind a link, and links are not followed in a project."
            )
        if not replace and os.path.lexists(target):
            raise SaveRefused(
                "taken",
                f"A saved workflow {name} is there already at {target}: replace it, or give "
                "another name.",
            )
        try:
            files.replaced(target, content)
        except OSError as error:
            raise SaveRefused(
                "place", f"{target} cannot be written: {error.strerror or error}."
            ) from None
        return target

    async def save(
        self, cwd: Path, name: str, source: str, *, home: bool = False, replace: bool = False
    ) -> Path:
        """Write a script as a saved workflow of the project, or of the user with ``home``.

        This is a person's doing, through a frontend: the program writes the
        file, and no tool of a model is asked. A file of that name is
        replaced only with ``replace``.

        Raises:
            SaveRefused: The name, the place or the script does not allow it.
        """
        return await asyncio.to_thread(self._save, cwd, name, source, home, replace)

    def source(self, enabled: Callable[[], bool] = lambda: True) -> ContextSource:
        """The list of saved workflows for a conversation, in place of the one before.

        Args:
            enabled: Whether workflows are switched on, asked anew for each turn.
        """

        async def render(agent: Agent) -> str | None:
            if agent.session.delegation_depth != 0 or agent.spec.strangers:
                return None
            said = (
                catalog(list((await self.found(agent.cwd)).workflows.values()))
                if enabled()
                else None
            )
            if said is None and _GIVEN.of(agent.session):
                return _GONE
            return said

        return ContextSource(render, order=ORDER, kind="replace")
