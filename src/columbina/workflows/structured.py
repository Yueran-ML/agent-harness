"""Per-agent structured answers and bounded schemas sent to model providers."""

from __future__ import annotations

import json
from collections.abc import Iterator, Mapping
from dataclasses import dataclass
from types import MappingProxyType
from typing import cast

from pydantic import JsonValue

from columbina import json_schema
from columbina.tools import JsonArguments, Tool, ToolFailure, ToolRun

from .script.errors import ScriptError

STRUCTURED = "structured_output"
STRUCTURED_NOTE = (
    "When you are done, give your answer by calling the tool structured_output; "
    "nothing else that you write is read."
)

# The conservative subset in the workflow contract. Google's Schema reference documents
# these fields: https://ai.google.dev/api/caching#Schema . Actual service acceptance is
# unverified; filtering describes the request and never weakens local answer validation.
SENT_KEYWORDS: Mapping[str, frozenset[str]] = MappingProxyType(
    {
        "google": frozenset(
            {
                "type",
                "description",
                "properties",
                "required",
                "items",
                "enum",
                "minItems",
                "maxItems",
                "minimum",
                "maximum",
                "anyOf",
                "nullable",
                "format",
            }
        ),
    }
)
_BYTES = 64 * 1024
_REMOVED = frozenset({"$defs", "definitions", "$schema", "$id", "$comment"})
_MAPS = frozenset({"properties", "$defs", "definitions"})
_LISTS = frozenset({"anyOf", "oneOf", "allOf"})
_SINGLE = frozenset({"items", "additionalProperties", "not"})
_TEXT = frozenset({"$schema", "$id", "$comment", "title", "description", "format", "$ref"})
_BOOL = frozenset({"uniqueItems", "readOnly", "writeOnly", "deprecated"})
_COUNTS = frozenset({"minItems", "maxItems", "minLength", "maxLength"})
_NUMBERS = frozenset({"minimum", "maximum", "exclusiveMinimum", "exclusiveMaximum", "multipleOf"})
_TYPES = frozenset({"object", "array", "string", "number", "integer", "boolean", "null"})
_ANNOTATIONS = frozenset(
    {"title", "description", "default", "examples", "format", "readOnly", "writeOnly", "deprecated"}
)


@dataclass
class _Budget:
    label: str
    used: int = 0

    def add(self, amount: int) -> None:
        self.used += amount
        if self.used > _BYTES:
            raise ValueError(f"{self.label} exceeds 64 KiB of JSON")

    def scalar(self, value: object) -> None:
        # Check before encoding, so a huge string cannot allocate a huge temporary encoding.
        if isinstance(value, str) and len(value) > _BYTES - self.used:
            raise ValueError(f"{self.label} exceeds 64 KiB of JSON")
        if type(value) is int:
            # Count decimal JSON bytes in small chunks without changing CPython's global
            # int/string limit, or first converting an arbitrarily large integer to text.
            if value.bit_length() > _BYTES * 4:
                raise ValueError(f"{self.label} exceeds 64 KiB of JSON")
            number = abs(value)
            self.add(int(value < 0))
            while number >= 10**1000:
                number //= 10**1000
                self.add(1000)
            self.add(len(str(number)))
            return
        try:
            encoded = json.dumps(value, ensure_ascii=False, allow_nan=False).encode("utf-8")
        except (ValueError, UnicodeError) as error:
            raise ValueError(f"{self.label} cannot be encoded as JSON: {error}") from None
        self.add(len(encoded))


@dataclass
class _CopyFrame:
    source: object
    entries: Iterator[tuple[str | int, object]]
    target: dict[str, JsonValue] | list[JsonValue]
    first: bool = True


def _json_copy(value: object, label: str, *, bounded: bool = True) -> JsonValue:
    """Copy JSON iteratively; only schemas charge compact UTF-8 bytes against 64 KiB."""
    budget = _Budget(label) if bounded else None
    active: set[int] = set()
    copied: dict[int, JsonValue] = {}
    frames: list[_CopyFrame] = []

    def start(item: object) -> JsonValue:
        if item is None or type(item) in (bool, int, float, str):
            if budget is not None:
                budget.scalar(item)
            return cast("JsonValue", item)
        if type(item) not in (dict, list):
            raise ValueError(f"{label} must contain only JSON data")
        # Container identity detects cycles and reuses aliases within an answer snapshot;
        # it is never a data identifier. Schemas still expand and charge every occurrence.
        identity = id(item)
        if identity in active:
            raise ValueError(f"{label} contains a container cycle")
        if budget is None and identity in copied:
            return copied[identity]
        active.add(identity)
        if budget is not None:
            budget.add(2)
        if isinstance(item, dict):
            mapping = cast("dict[object, object]", item)
            target: dict[str, JsonValue] = {}
            entries = cast("Iterator[tuple[str | int, object]]", iter(mapping.items()))
            frames.append(_CopyFrame(mapping, entries, target))
            if budget is None:
                copied[identity] = target
            return target
        sequence = cast("list[object]", item)
        result: list[JsonValue] = []
        frames.append(_CopyFrame(item, iter(enumerate(sequence)), result))
        if budget is None:
            copied[identity] = result
        return result

    result = start(value)
    while frames:
        frame = frames[-1]
        try:
            key, child = next(frame.entries)
        except StopIteration:
            active.remove(id(frame.source))
            frames.pop()
            continue
        if not frame.first and budget is not None:
            budget.add(1)
        frame.first = False
        if isinstance(frame.target, dict):
            if type(key) is not str:
                raise ValueError(f"{label} must have string object keys")
            if budget is not None:
                budget.scalar(key)
                budget.add(1)
            frame.target[key] = start(child)
        else:
            frame.target.append(start(child))
    return result


def _children(part: Mapping[str, JsonValue]) -> Iterator[JsonValue]:
    """Visit schema locations; literal data in enum/default/const is not a schema."""
    for word, value in part.items():
        if word in _MAPS and isinstance(value, dict):
            yield from value.values()
        elif word in _LISTS and isinstance(value, list):
            yield from value
        elif word in _SINGLE:
            yield value


def _structure(root: dict[str, JsonValue]) -> list[str]:
    found: list[str] = []
    pending: list[tuple[JsonValue, str]] = [(root, "the schema")]
    while pending:
        node, where = pending.pop()
        if isinstance(node, bool):
            continue
        if not isinstance(node, dict):
            found.append(f"{where} must be a schema object or boolean")
            continue
        for word, value in node.items():
            said = f"{where}/{word}"
            if word in _TEXT and not isinstance(value, str):
                found.append(f"{said} must be a string")
            elif word in _BOOL and not isinstance(value, bool):
                found.append(f"{said} must be a boolean")
            elif word in _COUNTS and (type(value) is not int or value < 0):
                found.append(f"{said} must be a nonnegative integer")
            elif word in _NUMBERS:
                if type(value) not in (int, float):
                    found.append(f"{said} must be a finite number")
                elif word == "multipleOf" and cast("int | float", value) <= 0:
                    found.append(f"{said} must be greater than zero")
            elif word == "enum" and (not isinstance(value, list) or not value):
                found.append(f"{said} must be a nonempty list")
            elif word == "examples" and not isinstance(value, list):
                found.append(f"{said} must be a list")
            elif word == "required":
                if not isinstance(value, list) or any(not isinstance(key, str) for key in value):
                    found.append(f"{said} must be a list of strings")
                else:
                    properties = node.get("properties", {})
                    if where == "the schema" and (
                        not isinstance(properties, dict)
                        or any(key not in properties for key in cast("list[str]", value))
                    ):
                        found.append(f"{said} names a property missing from properties")
            elif word == "type":
                kinds = value if isinstance(value, list) else [value]
                if not kinds or any(
                    not isinstance(kind, str) or kind not in _TYPES for kind in kinds
                ):
                    found.append(f"{said} must name known JSON types")
            elif word in _MAPS:
                if not isinstance(value, dict):
                    found.append(f"{said} must be an object of schemas")
                else:
                    pending.extend((sub, f"{said}/{key}") for key, sub in value.items())
            elif word in _LISTS:
                if not isinstance(value, list) or not value:
                    found.append(f"{said} must be a nonempty list of schemas")
                else:
                    pending.extend((sub, f"{said}/{index}") for index, sub in enumerate(value))
            elif word in _SINGLE:
                pending.append((value, said))
    return found


def _referred(root: dict[str, JsonValue], ref: JsonValue) -> JsonValue:
    # checked() has already verified the reference. Match its literal definition-name
    # lookup rather than introducing different JSON Pointer escaping or nested lookup.
    reference = cast("str", ref)
    if reference == "#":
        return root
    place, name = reference[2:].split("/", 1)
    return cast("dict[str, JsonValue]", root[place])[name]


def _ordered(root: dict[str, JsonValue]) -> list[dict[str, JsonValue]]:
    """Topological schema order, including unused definitions, without following data."""
    order: list[dict[str, JsonValue]] = []
    active: set[int] = set()
    done: set[int] = set()
    pending: list[tuple[JsonValue, bool]] = [(root, False)]
    while pending:
        node, leaving = pending.pop()
        if not isinstance(node, dict):
            continue
        identity = id(node)
        if leaving:
            active.remove(identity)
            done.add(identity)
            order.append(node)
        elif identity in active:
            raise ValueError("the schema contains a local $ref cycle")
        elif identity not in done:
            active.add(identity)
            pending.append((node, True))
            pending.extend((child, False) for child in _children(node))
            if "$ref" in node:
                pending.append((_referred(root, node["$ref"]), False))
    return order


def _conjoined(referred: JsonValue, own: dict[str, JsonValue]) -> JsonValue:
    if not own:
        return referred
    if referred is True:
        return own
    if isinstance(referred, dict) and all(word in _ANNOTATIONS for word in own):
        return {**referred, **own}
    # A $ref and its siblings both constrain the value. Keep the entire referenced
    # schema together: moving additionalProperties away from its own properties (even
    # without a keyword conflict) would change which fields that schema permits.
    return {**own, "allOf": [referred, *cast("list[JsonValue]", own.get("allOf", []))]}


def _expanded(
    root: dict[str, JsonValue], order: list[dict[str, JsonValue]]
) -> dict[str, JsonValue]:
    made: dict[int, JsonValue] = {}

    def child(node: JsonValue) -> JsonValue:
        return made[id(node)] if isinstance(node, dict) else node

    for node in order:
        result: dict[str, JsonValue] = {}
        for word, value in node.items():
            if word in _REMOVED or word == "$ref":
                continue
            if word == "properties":
                result[word] = {
                    key: child(sub) for key, sub in cast("dict[str, JsonValue]", value).items()
                }
            elif word in _LISTS:
                result[word] = [child(sub) for sub in cast("list[JsonValue]", value)]
            elif word in _SINGLE:
                result[word] = child(value)
            else:
                result[word] = value
        made[id(node)] = (
            _conjoined(child(_referred(root, node["$ref"])), result) if "$ref" in node else result
        )
    # Memoization above builds a DAG, not its exponentially large expansion. The bounded
    # copier charges each use before allocating its next entry, and also separates aliases.
    return cast("dict[str, JsonValue]", _json_copy(made[id(root)], "the expanded schema"))


def _checked(schema: object) -> tuple[dict[str, JsonValue] | None, list[str]]:
    try:
        copied = _json_copy(schema, "the schema")
    except ValueError as error:
        return None, [str(error)]
    if not isinstance(copied, dict):
        return None, ["the schema must be an object of JSON"]
    found: list[str] = []
    if copied.get("type") != "object":
        found.append("the schema must have type 'object'")
    if not isinstance(copied.get("properties"), dict):
        found.append("the schema must have an object of properties")
    found.extend(_structure(copied))
    if found:
        return None, found
    try:
        json_schema.checked(copied)
        order = _ordered(copied)
        _expanded(copied, order)
    except (ValueError, RecursionError) as error:
        return None, [
            str(error)
            if not isinstance(error, RecursionError)
            else "the schema is too deeply nested for the local validator"
        ]
    return copied, []


def schema_problems(schema: object) -> list[str]:
    """Explain invalid, unchecked, cyclic or oversized workflow answer schemas."""
    return _checked(schema)[1]


def _accepted(schema: Mapping[str, JsonValue]) -> dict[str, JsonValue]:
    copied, found = _checked(dict(schema))
    if copied is None:
        raise ScriptError("WorkflowError", "The answer schema is invalid:\n- " + "\n- ".join(found))
    return copied


def sent_schema(schema: Mapping[str, JsonValue], provider: str) -> dict[str, JsonValue]:
    """Inline local definitions and keep the provider's schema keywords, without mutation."""
    root = _accepted(schema)
    expanded = _expanded(root, _ordered(root))
    allowed = SENT_KEYWORDS.get(provider)
    if allowed is not None:
        pending: list[JsonValue] = [expanded]
        while pending:
            node = pending.pop()
            if not isinstance(node, dict):
                continue
            for word in list(node):
                if word not in allowed:
                    del node[word]
            pending.extend(_children(node))
    return expanded


class StructuredAnswers:
    """Schemas and last accepted answers owned by registered workflow child sessions.

    The runner calls ``forget`` in its cancellation/completion ``finally``. This service
    holds no agent, context, callback or background task beyond those plain JSON snapshots.
    """

    def __init__(self) -> None:
        self._schemas: dict[str, dict[str, JsonValue]] = {}
        self._answers: dict[str, JsonValue] = {}

    def expect(self, session_id: str, schema: Mapping[str, JsonValue]) -> None:
        """Register a checked schema snapshot and clear any preceding answer for this session."""
        accepted = _accepted(schema)
        self._schemas[session_id] = accepted
        self._answers.pop(session_id, None)

    def schema_of(self, session_id: str) -> Mapping[str, JsonValue] | None:
        """Return a schema snapshot, or None for a session outside a structured workflow."""
        schema = self._schemas.get(session_id)
        if schema is None:
            return None
        return cast("dict[str, JsonValue]", _json_copy(schema, "the schema"))

    def take(self, session_id: str, value: JsonValue) -> None:
        """Keep a snapshot of a registered session's answer, replacing its previous answer."""
        if session_id not in self._schemas:
            raise ToolFailure(
                "structured_output belongs to agents of a workflow.", code="NOT_A_WORKFLOW_AGENT"
            )
        self._answers[session_id] = _json_copy(value, "the answer", bounded=False)

    def answer(self, session_id: str) -> tuple[bool, JsonValue]:
        """Return whether an answer was taken and its snapshot, distinguishing absent from null."""
        return session_id in self._answers, _json_copy(
            self._answers.get(session_id), "the answer", bounded=False
        )

    def forget(self, session_id: str) -> None:
        """Release one session's registration and result; repeated cleanup is harmless."""
        self._schemas.pop(session_id, None)
        self._answers.pop(session_id, None)

    async def _execute(self, args: JsonArguments, run: ToolRun) -> str:
        schema = self.schema_of(run.session.id)
        if schema is None:
            raise ToolFailure(
                "structured_output belongs to agents of a workflow.", code="NOT_A_WORKFLOW_AGENT"
            )
        try:
            problems = json_schema.problems(args.root, schema)
        except RecursionError:
            # The shared validator is recursive, including through acyclic local refs.
            # An answer it cannot finish checking must never be accepted or end the turn.
            problems = ["the answer or its schema is too deeply nested for the local validator"]
        if problems:
            shown = problems[:20]
            if len(problems) > 20:
                shown.append(f"and {len(problems) - 20} more")
            raise ToolFailure(
                "The answer does not fit the shape:\n- " + "\n- ".join(shown), code="WRONG_SHAPE"
            )
        self.take(run.session.id, args.root)
        run.conclude_turn()
        return "Your answer is taken."

    def tool(self) -> Tool[JsonArguments, str]:
        """Make the hidden tool that validates and concludes a registered agent's turn."""
        return Tool(
            name=STRUCTURED,
            description=(
                "Give back your answer as an object of the given shape. It ends your turn: call it "
                "once, when the task is done."
            ),
            parameters=JsonArguments,
            input_schema={"type": "object"},
            execute=self._execute,
            concurrency_safe=False,
            hidden=True,
        )
