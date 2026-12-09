"""The literal description at the beginning of a workflow script."""

import ast
from collections.abc import Iterable, Mapping
from dataclasses import dataclass
from typing import cast

from .errors import NOWHERE, Problem, where_of


@dataclass(frozen=True, slots=True)
class PhaseMeta:
    """A named group shown in a run, with an optional model hint."""

    title: str
    detail: str = ""
    model: str | None = None


@dataclass(frozen=True, slots=True)
class Meta:
    """What the script says it does, before any of its code runs."""

    name: str
    description: str
    when_to_use: str | None = None
    phases: tuple[PhaseMeta, ...] = ()


_FIRST = "a script begins with META = {...}: name, description, and phases if it has some."
_LITERAL = "META must be written out as it is: use literal values, without names or calls."
_LITERAL_NODES = frozenset(
    {
        ast.Dict,
        ast.List,
        ast.Tuple,
        ast.Set,
        ast.Constant,
        ast.UnaryOp,
        ast.UAdd,
        ast.USub,
        ast.Load,
    }
)


def _field(
    values: Mapping[str, object],
    key: str,
    at: ast.AST,
    problems: list[Problem],
    *,
    title: str,
    most: int,
    least: int = 0,
    required: bool = False,
    line: bool = False,
) -> str | None:
    value = values.get(key)
    if key not in values:
        if required:
            problems.append(Problem(where_of(at), f"{title} needs {key}."))
        return None
    if not isinstance(value, str):
        problems.append(Problem(where_of(at), f"the {key} of {title} must be text."))
        return None
    if len(value) < least:
        problems.append(Problem(where_of(at), f"the {key} of {title} must not be empty."))
    if len(value) > most:
        problems.append(
            Problem(where_of(at), f"the {key} of {title} is longer than {most} characters.")
        )
    if line and any(mark in value for mark in "\n\r\v\f\x1c\x1d\x1e\x85\u2028\u2029"):
        problems.append(Problem(where_of(at), f"the {key} of {title} must be one line."))
    return value


def _keys(
    values: Iterable[object],
    allowed: frozenset[str],
    at: ast.AST,
    problems: list[Problem],
    title: str,
) -> None:
    for key in values:
        if key not in allowed:
            hint = ": write when_to_use" if key == "whenToUse" else ""
            problems.append(Problem(where_of(at), f"{title} has no key {key!r}{hint}."))


def _phases(value: object, at: ast.Dict, problems: list[Problem]) -> tuple[PhaseMeta, ...]:
    if not isinstance(value, list):
        problems.append(Problem(where_of(at), "the phases of META must be a list."))
        return ()
    items = cast("list[object]", value)
    if len(items) > 32:
        problems.append(Problem(where_of(at), "META has more than 32 phases."))
    phases: list[PhaseMeta] = []
    for index, item in enumerate(items):
        title = f"phase {index + 1} of META"
        if not isinstance(item, dict):
            problems.append(Problem(where_of(at), f"{title} must be a dict."))
            continue
        raw = cast("dict[object, object]", item)
        _keys(raw, frozenset({"title", "detail", "model"}), at, problems, title)
        fields = {key: val for key, val in raw.items() if isinstance(key, str)}
        name = _field(fields, "title", at, problems, title=title, most=80, least=1, required=True)
        detail = _field(fields, "detail", at, problems, title=title, most=300)
        model = _field(fields, "model", at, problems, title=title, most=100)
        if name is not None:
            phases.append(PhaseMeta(name, detail or "", model))
    return tuple(phases)


def meta_of(module: ast.Module, source: str) -> tuple[Meta | None, list[Problem]]:
    """Read literal META fields and collect every error in their shape."""
    problems: list[Problem] = []
    first = module.body[0] if module.body else None
    if not (
        isinstance(first, ast.Assign)
        and len(first.targets) == 1
        and isinstance(first.targets[0], ast.Name)
        and first.targets[0].id == "META"
    ):
        return None, [Problem(where_of(first) if first is not None else NOWHERE, _FIRST)]
    at = first.value
    if not isinstance(at, ast.Dict):
        return None, [Problem(where_of(at), _LITERAL)]
    if any(not isinstance(key, ast.Constant) or not isinstance(key.value, str) for key in at.keys):
        problems.append(Problem(where_of(at), "META must have literal string keys, without **."))
    if any(type(node) not in _LITERAL_NODES for node in ast.walk(at)):
        problems.append(Problem(where_of(at), _LITERAL))
    if problems:
        return None, problems
    try:
        raw = cast("dict[str, object]", ast.literal_eval(at))
    except (ValueError, TypeError, RecursionError):
        return None, [Problem(where_of(at), _LITERAL)]
    _keys(raw, frozenset({"name", "description", "when_to_use", "phases"}), at, problems, "META")
    name = _field(
        raw, "name", at, problems, title="META", most=64, least=1, required=True, line=True
    )
    description = _field(
        raw, "description", at, problems, title="META", most=1000, least=1, required=True
    )
    when = _field(raw, "when_to_use", at, problems, title="META", most=500)
    phases = _phases(raw["phases"], at, problems) if "phases" in raw else ()
    if problems:
        return None, problems
    assert name is not None
    assert description is not None
    return Meta(name, description, when, phases), []
