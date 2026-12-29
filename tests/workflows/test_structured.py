"""Structured answer ownership, complete local validation and provider schema conversion."""

from __future__ import annotations

import asyncio
import copy
import json
from pathlib import Path
from types import MappingProxyType
from typing import cast

import pytest
from pydantic import JsonValue

from clavilux import json_schema
from clavilux.kernel import Context
from clavilux.llm.adapters.scripted import Call, Reply
from clavilux.session import CORE_EVENTS, Session, ToolResultEvent, TurnEndEvent
from clavilux.tools import JsonArguments, ToolFailure, ToolRun
from clavilux.workflows.script.errors import ScriptError
from clavilux.workflows.structured import (
    SENT_KEYWORDS,
    STRUCTURED,
    STRUCTURED_NOTE,
    StructuredAnswers,
    schema_problems,
    sent_schema,
)
from support.loop import Harness, idle


def keys(value: dict[str, JsonValue]) -> dict[str, JsonValue]:
    return value


def shape(**changes: JsonValue) -> dict[str, JsonValue]:
    return {"type": "object", "properties": {}, **changes}


def number_shape() -> dict[str, JsonValue]:
    return shape(
        properties={"count": {"type": "integer", "minimum": 1, "maximum": 9}},
        required=["count"],
        additionalProperties=False,
    )


def invocation(ctx: Context, tmp_path: Path, session_id: str = "child") -> ToolRun:
    session = Session(ctx, session_id, {kind.event_type: kind for kind in CORE_EVENTS})
    return ToolRun("call-1", tmp_path, session)


def encoded_size(value: JsonValue) -> int:
    return len(json.dumps(value, ensure_ascii=False, separators=(",", ":")).encode("utf-8"))


@pytest.mark.parametrize(
    ("value", "part"),
    [
        (None, "object"),
        (False, "object"),
        ([], "object"),
        ({}, "type"),
        ({"type": "array", "properties": {}}, "type"),
        ({"type": "object"}, "properties"),
        ({"type": "object", "properties": []}, "properties"),
        ({"type": ["object"], "properties": {}}, "type"),
        ({"type": "object", "properties": {}, "required": "x"}, "required"),
        ({"type": "object", "properties": {}, "required": [1]}, "required"),
        ({"type": "object", "properties": {}, "required": ["x"]}, "missing"),
        ({"type": "object", "properties": {}, "minProperties": 1}, "not checked"),
        ({"type": "object", "properties": {}, "default": (1, 2)}, "JSON data"),
        ({"type": "object", "properties": {}, 1: "value"}, "string object keys"),
        ({"type": "object", "properties": {}, "default": float("nan")}, "JSON"),
        ({"type": "object", "properties": {}, "default": float("inf")}, "JSON"),
        ({"type": "object", "properties": {}, "description": "\ud800"}, "JSON"),
    ],
)
def test_invalid_roots_and_non_json_data_are_explained(value: object, part: str) -> None:
    problems = schema_problems(value)
    assert problems
    assert part in "\n".join(problems)


@pytest.mark.parametrize(
    ("keyword", "value"),
    list[tuple[str, JsonValue]](
        [
            ("type", []),
            ("type", [[]]),
            ("type", {}),
            ("type", ["string", "unknown"]),
            ("enum", "abc"),
            ("enum", []),
            ("required", [False]),
            ("required", {}),
            ("properties", []),
            ("properties", {"x": 0}),
            ("$defs", []),
            ("definitions", []),
            ("items", 1),
            ("additionalProperties", []),
            ("not", "a"),
            ("allOf", []),
            ("anyOf", {}),
            ("oneOf", [1]),
            ("minItems", True),
            ("maxItems", -1),
            ("minLength", 1.5),
            ("maxLength", "3"),
            ("minimum", "1"),
            ("maximum", False),
            ("exclusiveMinimum", []),
            ("exclusiveMaximum", None),
            ("multipleOf", 0),
            ("multipleOf", -1),
            ("uniqueItems", 1),
            ("readOnly", "yes"),
            ("writeOnly", 0),
            ("deprecated", None),
            ("description", 1),
            ("title", []),
            ("$schema", False),
            ("$id", 0),
            ("$comment", {}),
            ("format", False),
            ("examples", {}),
            ("$ref", 1),
            ("pattern", "["),
            ("pattern", 1),
            ("unchecked", True),
        ]
    ),
)
def test_nested_keyword_values_are_checked(keyword: str, value: JsonValue) -> None:
    schema = shape(properties={"nested": {keyword: value}})
    assert schema_problems(schema), (keyword, value)


def test_known_keywords_and_literal_json_annotations_are_accepted() -> None:
    schema = shape(
        properties={
            "x": {
                "type": ["number", "null"],
                "enum": [None, 2.5],
                "const": 2.5,
                "minimum": 0,
                "maximum": 9,
                "exclusiveMinimum": 1,
                "exclusiveMaximum": 8,
                "multipleOf": 0.5,
                "allOf": [True],
                "oneOf": [{"type": "number"}, {"type": "string"}],
                "anyOf": [{"type": "number"}, {"type": "null"}],
                "not": {"const": 1},
                "readOnly": True,
                "writeOnly": False,
                "deprecated": False,
                "title": "X",
                "description": "A number",
                "format": "custom-annotation",
                "default": {"$ref": "literal", "unchecked": True},
                "examples": [{"arbitrary": {"$id": "literal"}}],
            },
            "list": {
                "type": "array",
                "items": False,
                "minItems": 0,
                "maxItems": 3,
                "uniqueItems": True,
            },
            "text": {"type": "string", "minLength": 0, "maxLength": 10, "pattern": "^x"},
            "free": {},
            "allowed": True,
            "forbidden": False,
        },
        required=[],
        additionalProperties=False,
    )
    assert schema_problems(schema) == []
    assert json_schema.checked(schema) == schema


def test_nested_required_can_constrain_properties_declared_in_another_allof() -> None:
    schema = shape(properties={"x": {"allOf": [{"required": ["y"]}, {"properties": {"y": True}}]}})
    assert schema_problems(schema) == []


@pytest.mark.parametrize("text", ["x", "界", "\n", '"', "\\", "😀"])
def test_schema_limit_counts_compact_utf8_json_including_escaping(text: str) -> None:
    schema = shape(description="")
    available = 65536 - encoded_size(schema)
    width = encoded_size(text) - 2
    content = text * (available // width) + "x" * (available % width)
    schema["description"] = content
    assert encoded_size(schema) == 65536
    assert schema_problems(schema) == []
    schema["description"] = content + "x"
    assert "64 KiB" in "\n".join(schema_problems(schema))


def test_huge_strings_and_containers_stop_at_the_byte_budget() -> None:
    assert "64 KiB" in "\n".join(schema_problems(shape(description="x" * 100_000)))
    assert "64 KiB" in "\n".join(schema_problems(shape(default=list[JsonValue]([0] * 100_000))))


def test_large_integer_data_is_counted_without_changing_global_decimal_limits() -> None:
    schema = shape(default=10**5000, examples=[-(10**5000), 0])
    assert schema_problems(schema) == []
    assert sent_schema(schema, "other") == schema
    assert "64 KiB" in "\n".join(schema_problems(shape(default=10**70_000)))
    assert "64 KiB" in "\n".join(schema_problems(shape(default=10**100_000)))


@pytest.mark.parametrize("kind", ["dict", "list"])
def test_python_container_cycles_are_reported(kind: str) -> None:
    schema = shape()
    if kind == "dict":
        schema["default"] = schema
    else:
        cycle: list[JsonValue] = []
        cycle.append(cycle)
        schema["default"] = cycle
    assert "container cycle" in "\n".join(schema_problems(schema))


def test_shared_data_dag_occurrences_are_counted_independently() -> None:
    data: JsonValue = "x"
    for _ in range(17):
        data = [data, data]
    assert "64 KiB" in "\n".join(schema_problems(shape(default=data)))
    leaf: dict[str, JsonValue] = {"description": "x"}
    schema = shape(properties={"a": leaf, "b": leaf})
    assert schema_problems(schema) == []
    assert sent_schema(schema, "other") == schema


@pytest.mark.parametrize(
    "reference",
    ["https://example.invalid/a.json", "#/missing/X", "#/$defs/missing", "#/definitions/missing"],
)
def test_remote_and_missing_references_are_not_accepted(reference: str) -> None:
    schema = shape(properties={"x": {"$ref": reference}})
    assert "$ref" in "\n".join(schema_problems(schema))


@pytest.mark.parametrize("place", ["$defs", "definitions"])
@pytest.mark.parametrize("indirect", [False, True])
def test_reference_cycles_are_rejected_even_in_unused_definitions(
    place: str, indirect: bool
) -> None:
    definitions: dict[str, JsonValue] = {"a": {"$ref": f"#/{place}/a"}}
    if indirect:
        definitions = {"a": {"$ref": f"#/{place}/b"}, "b": {"items": {"$ref": f"#/{place}/a"}}}
    schema = shape(**{place: definitions})
    assert "cycle" in "\n".join(schema_problems(schema))
    with pytest.raises(ScriptError, match="cycle") as caught:
        sent_schema(schema, "google")
    assert caught.value.kind == "WorkflowError"


def test_reference_to_root_is_a_cycle() -> None:
    assert "cycle" in "\n".join(schema_problems(shape(properties={"x": {"$ref": "#"}})))


def test_recursive_looking_literals_are_data_not_references() -> None:
    literal: dict[str, JsonValue] = {"$ref": "#", "$defs": {"self": {"$ref": "#"}}}
    schema = shape(properties={"x": {"const": literal, "enum": [literal], "default": literal}})
    assert schema_problems(schema) == []
    assert sent_schema(schema, "other") == schema


def test_small_reference_dag_that_expands_beyond_limit_has_an_explicit_error() -> None:
    definitions: dict[str, JsonValue] = {"n0": {"type": "string", "description": "x" * 256}}
    for index in range(1, 10):
        reference: JsonValue = {"$ref": f"#/$defs/n{index - 1}"}
        definitions[f"n{index}"] = {"anyOf": [reference, reference]}
    schema = shape(properties={"answer": {"$ref": "#/$defs/n9"}}, **{"$defs": definitions})
    assert encoded_size(schema) < 65536
    assert "expanded schema exceeds 64 KiB" in "\n".join(schema_problems(schema))
    with pytest.raises(ScriptError, match="expanded schema exceeds 64 KiB"):
        sent_schema(schema, "google")


def test_deep_schema_is_rejected_cleanly_at_the_existing_validator_boundary() -> None:
    nested: JsonValue = {}
    for _ in range(2000):
        nested = {"items": nested}
    schema = shape(properties={"nested": nested})
    assert "deeply nested" in "\n".join(schema_problems(schema))


@pytest.mark.parametrize("place", ["$defs", "definitions"])
def test_references_are_inlined_and_snapshots_have_no_cross_property_aliases(place: str) -> None:
    definition: dict[str, JsonValue] = {"type": "array", "items": {"type": "string"}}
    schema = shape(
        properties={"a": {"$ref": f"#/{place}/value"}, "b": {"$ref": f"#/{place}/value"}},
        **keys({place: {"value": definition}}),
    )
    before = copy.deepcopy(schema)
    result = sent_schema(schema, "other")
    assert result == shape(properties={"a": definition, "b": definition})
    properties = cast("dict[str, JsonValue]", result["properties"])
    first = cast("dict[str, JsonValue]", properties["a"])
    cast("dict[str, JsonValue]", first["items"])["type"] = "integer"
    assert properties["b"] == definition
    assert schema == before


@pytest.mark.parametrize(
    "referenced", [True, False, {"minimum": 2}, {"minimum": 2, "allOf": [{"maximum": 8}]}]
)
def test_reference_siblings_preserve_both_constraints(referenced: JsonValue) -> None:
    schema = shape(
        properties={"x": {"$ref": "#/$defs/x", "minimum": 1, "allOf": [{"maximum": 9}]}},
        **{"$defs": {"x": referenced}},
    )
    result = sent_schema(schema, "other")
    for number in (0, 1, 2, 8, 9, 10):
        assert bool(json_schema.problems({"x": number}, result)) == bool(
            json_schema.problems({"x": number}, schema)
        )


def test_pure_boolean_references_and_chained_references() -> None:
    schema = shape(
        properties={
            "yes": {"$ref": "#/$defs/yes"},
            "no": {"$ref": "#/$defs/no"},
            "text": {"$ref": "#/$defs/indirect"},
        },
        **keys(
            {
                "$defs": {"yes": True, "no": False, "indirect": {"$ref": "#/definitions/text"}},
                "definitions": {"text": {"type": "string"}},
            }
        ),
    )
    assert sent_schema(schema, "other") == shape(
        properties={"yes": True, "no": False, "text": {"type": "string"}}
    )


def test_reference_annotations_override_descriptions_without_losing_google_type() -> None:
    schema = shape(
        properties={"x": {"$ref": "#/$defs/text", "description": "specific"}},
        **keys({"$defs": {"text": {"type": "string", "description": "general", "pattern": "^x"}}}),
    )
    assert sent_schema(schema, "google") == shape(
        properties={"x": {"type": "string", "description": "specific"}}
    )


@pytest.mark.parametrize("own", [{"properties": {"y": True}}, {"additionalProperties": False}])
def test_reference_object_constraints_keep_their_own_property_scope(
    own: dict[str, JsonValue],
) -> None:
    schema = shape(
        properties={"value": {"$ref": "#/$defs/object", **own}},
        **keys({"$defs": {"object": {"properties": {"x": True}, "additionalProperties": False}}}),
    )
    expanded = sent_schema(schema, "other")
    for value in ({}, {"x": 1}, {"y": 2}, {"x": 1, "y": 2}):
        assert bool(json_schema.problems({"value": value}, expanded)) == bool(
            json_schema.problems({"value": value}, schema)
        )


def test_metadata_is_removed_only_at_schema_locations() -> None:
    schema = shape(
        **{"$id": "root", "$schema": "annotation", "$comment": "comment"},
        properties={
            "$id": {"type": "string", "$id": "child"},
            "$defs": {"enum": [{"$defs": {"literal": True}, "$id": "kept"}]},
            "items": {
                "type": "array",
                "items": {
                    "$comment": "gone",
                    "type": "object",
                    "properties": {"$comment": {"type": "string"}},
                },
            },
        },
        default={"$id": "literal", "$comment": "literal"},
    )
    result = sent_schema(schema, "other")
    assert "$id" not in result
    assert "$schema" not in result
    assert "$comment" not in result
    properties = cast("dict[str, JsonValue]", result["properties"])
    assert properties["$id"] == {"type": "string"}
    assert properties["$defs"] == {"enum": [{"$defs": {"literal": True}, "$id": "kept"}]}
    assert properties["items"] == {
        "type": "array",
        "items": {"type": "object", "properties": {"$comment": {"type": "string"}}},
    }
    assert result["default"] == schema["default"]


def test_google_subset_filters_keywords_but_preserves_property_names_and_enum_data() -> None:
    schema = shape(
        title="discard",
        description="keep",
        properties={
            "pattern": {"type": "string", "pattern": "^a", "format": "date-time", "minLength": 2},
            "values": {
                "type": "array",
                "items": {"type": "integer", "minimum": 0, "maximum": 8, "multipleOf": 2},
                "minItems": 1,
                "maxItems": 2,
                "uniqueItems": True,
            },
            "choice": {
                "anyOf": [{"type": "string", "maxLength": 4}, {"type": "null"}],
                "oneOf": [True],
                "not": False,
            },
            "$ref": {"enum": [{"unknown": {"$ref": "literal"}}]},
        },
        required=["pattern"],
        additionalProperties=False,
    )
    before = copy.deepcopy(schema)
    result = sent_schema(schema, "google")
    assert result == shape(
        description="keep",
        properties={
            "pattern": {"type": "string", "format": "date-time"},
            "values": {
                "type": "array",
                "items": {"type": "integer", "minimum": 0, "maximum": 8},
                "minItems": 1,
                "maxItems": 2,
            },
            "choice": {"anyOf": [{"type": "string"}, {"type": "null"}]},
            "$ref": {"enum": [{"unknown": {"$ref": "literal"}}]},
        },
        required=["pattern"],
    )
    assert sent_schema(schema, "anthropic") == schema
    assert sent_schema(schema, "openai") == schema
    assert schema == before
    assert SENT_KEYWORDS["google"] == frozenset(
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
    )


def test_public_mapping_api_accepts_read_only_mapping_without_mutation() -> None:
    readonly = MappingProxyType(number_shape())
    answers = StructuredAnswers()
    answers.expect("child", readonly)
    assert answers.schema_of("child") == readonly
    assert sent_schema(readonly, "other") == readonly


def test_tool_contract_and_prompts() -> None:
    tool = StructuredAnswers().tool()
    assert STRUCTURED == "structured_output"
    assert (
        STRUCTURED_NOTE
        == "When you are done, give your answer by calling the tool structured_output; "
        "nothing else that you write is read."
    )
    assert tool.name == STRUCTURED
    assert (
        tool.description
        == "Give back your answer as an object of the given shape. It ends your turn: call it "
        "once, when the task is done."
    )
    assert tool.hidden is True
    assert tool.concurrency_safe is False
    assert tool.parameters is JsonArguments
    assert tool.schema.parameters == {"type": "object"}


async def test_registered_answer_ends_turn_and_records_a_snapshot(
    ctx: Context, tmp_path: Path
) -> None:
    answers = StructuredAnswers()
    answers.expect("child", number_shape())
    run = invocation(ctx, tmp_path)
    args = JsonArguments({"count": 2})
    assert await answers.tool().execute(args, run) == "Your answer is taken."
    assert run.concludes_turn
    args.root["count"] = 3
    assert answers.answer("child") == (True, {"count": 2})
    result = answers.answer("child")[1]
    assert isinstance(result, dict)
    result["count"] = 4
    assert answers.answer("child") == (True, {"count": 2})


async def test_unregistered_or_other_session_cannot_submit(ctx: Context, tmp_path: Path) -> None:
    answers = StructuredAnswers()
    answers.expect("owner", number_shape())
    run = invocation(ctx, tmp_path, "other")
    with pytest.raises(ToolFailure, match="belongs to agents of a workflow") as caught:
        await answers.tool().execute(JsonArguments({"count": 2}), run)
    assert caught.value.code == "NOT_A_WORKFLOW_AGENT"
    assert not run.concludes_turn
    assert answers.answer("owner") == (False, None)
    assert answers.answer("other") == (False, None)
    with pytest.raises(ToolFailure) as direct:
        answers.take("other", {"count": 3})
    assert direct.value.code == "NOT_A_WORKFLOW_AGENT"


@pytest.mark.parametrize("depth", [400, 1500])
@pytest.mark.parametrize("kind", ["list", "dict"])
async def test_deep_open_property_answers_are_delivered_as_independent_snapshots(
    depth: int, kind: str, ctx: Context, tmp_path: Path
) -> None:
    leaf: dict[str, JsonValue] = {"marker": "original"}
    payload: JsonValue = leaf
    for _ in range(depth):
        payload = [payload] if kind == "list" else {"next": payload}
    # Exercise the actual hidden tool's execution, independently of the argument parser's
    # nesting limit, by putting plain JSON into an already constructed argument object.
    args = JsonArguments({})
    args.root["payload"] = payload
    args.root["wide"] = "x" * 70_000
    answers = StructuredAnswers()
    answers.expect("child", shape())
    run = invocation(ctx, tmp_path)
    tool = answers.tool()
    assert tool.hidden is True
    assert await tool.execute(args, run) == "Your answer is taken."
    assert run.concludes_turn
    leaf["marker"] = "input changed"
    args.root["wide"] = "input changed"

    def copied_leaf(answer: JsonValue) -> dict[str, JsonValue]:
        assert isinstance(answer, dict)
        assert answer["wide"] == "x" * 70_000
        current = answer["payload"]
        for _ in range(depth):
            if kind == "list":
                assert isinstance(current, list)
                current = current[0]
            else:
                assert isinstance(current, dict)
                current = current["next"]
        assert isinstance(current, dict)
        return current

    taken, first = answers.answer("child")
    assert taken
    first_leaf = copied_leaf(first)
    assert first_leaf == {"marker": "original"}
    first_leaf["marker"] = "returned snapshot changed"
    taken, second = answers.answer("child")
    assert taken
    assert copied_leaf(second) == {"marker": "original"}
    assert first is not second


async def test_snapshot_failure_preserves_previous_answer_and_does_not_conclude(
    ctx: Context, tmp_path: Path
) -> None:
    answers = StructuredAnswers()
    answers.expect("child", shape())
    answers.take("child", {"accepted": 1})
    cycle: list[JsonValue] = []
    cycle.append(cycle)
    args = JsonArguments({})
    args.root["payload"] = cycle
    run = invocation(ctx, tmp_path)
    with pytest.raises(ValueError, match="the answer contains a container cycle"):
        await answers.tool().execute(args, run)
    assert answers.answer("child") == (True, {"accepted": 1})
    assert not run.concludes_turn


async def test_answer_snapshot_reuses_internal_dag_aliases_without_sharing_input_containers(
    ctx: Context, tmp_path: Path
) -> None:
    original: dict[str, JsonValue] = {"value": "original"}
    payload: JsonValue = original
    for _ in range(1000):
        payload = [payload, payload]
    args = JsonArguments({})
    args.root["payload"] = payload
    answers = StructuredAnswers()
    answers.expect("child", shape())
    run = invocation(ctx, tmp_path)
    await answers.tool().execute(args, run)
    assert run.concludes_turn
    original["value"] = "input changed"
    for _ in range(2):
        taken, snapshot = answers.answer("child")
        assert taken
        assert isinstance(snapshot, dict)
        current = snapshot["payload"]
        for _ in range(1000):
            assert isinstance(current, list)
            assert current[0] is current[1]
            current = current[0]
        assert isinstance(current, dict)
        assert current == {"value": "original"}
        assert current is not original
        current["value"] = "returned snapshot changed"


@pytest.mark.parametrize("value", [{}, {"count": 0}, {"count": "2"}, {"count": 2, "extra": True}])
async def test_wrong_shape_is_correctable_and_does_not_end_turn(
    value: dict[str, JsonValue], ctx: Context, tmp_path: Path
) -> None:
    answers = StructuredAnswers()
    answers.expect("child", number_shape())
    run = invocation(ctx, tmp_path)
    with pytest.raises(ToolFailure, match="The answer does not fit the shape") as caught:
        await answers.tool().execute(JsonArguments(value), run)
    assert caught.value.code == "WRONG_SHAPE"
    assert not run.concludes_turn
    assert answers.answer("child") == (False, None)
    assert await answers.tool().execute(JsonArguments({"count": 2}), run) == "Your answer is taken."
    assert answers.answer("child") == (True, {"count": 2})


async def test_last_valid_submission_wins_but_invalid_later_submission_preserves_it(
    ctx: Context, tmp_path: Path
) -> None:
    answers = StructuredAnswers()
    answers.expect("child", number_shape())
    for value in (1, 3):
        run = invocation(ctx, tmp_path)
        await answers.tool().execute(JsonArguments({"count": value}), run)
        assert run.concludes_turn
    invalid = invocation(ctx, tmp_path)
    with pytest.raises(ToolFailure):
        await answers.tool().execute(JsonArguments({"count": 99}), invalid)
    assert not invalid.concludes_turn
    assert answers.answer("child") == (True, {"count": 3})


async def test_error_message_reports_only_twenty_problems_and_remainder(
    ctx: Context, tmp_path: Path
) -> None:
    schema = shape(
        properties={f"n{index}": {"type": "integer"} for index in range(24)},
        required=[f"n{index}" for index in range(24)],
    )
    answers = StructuredAnswers()
    answers.expect("child", schema)
    with pytest.raises(ToolFailure) as caught:
        await answers.tool().execute(JsonArguments({}), invocation(ctx, tmp_path))
    lines = str(caught.value).splitlines()
    assert lines[0] == "The answer does not fit the shape:"
    assert len(lines) == 22
    assert lines[-1] == "- and 4 more"
    assert all(line.startswith("- ") for line in lines[1:])


@pytest.mark.parametrize(
    ("constraint", "value"),
    [
        ({"type": "string", "pattern": "^a"}, "bad"),
        ({"type": "string", "minLength": 3}, "a"),
        ({"type": "string", "maxLength": 1}, "ab"),
        ({"type": "number", "multipleOf": 2}, 3),
        ({"type": "number", "exclusiveMinimum": 2}, 2),
        ({"type": "number", "exclusiveMaximum": 2}, 2),
        ({"type": "array", "uniqueItems": True}, [1, 1]),
        ({"type": "array", "uniqueItems": True}, [1, 1.0]),
        ({"type": "array", "items": False}, [1]),
        ({"const": "a"}, "b"),
        ({"const": 1}, True),
        ({"enum": [1]}, True),
        ({"const": {"flag": 1}}, {"flag": True}),
        ({"enum": [[1]]}, [True]),
        ({"oneOf": [{"type": "number"}, {"type": "integer"}]}, 2),
        ({"allOf": [{"minimum": 2}, {"maximum": 3}]}, 1),
        ({"not": {"const": "bad"}}, "bad"),
        ({"type": "object", "additionalProperties": False}, {"extra": 1}),
    ],
)
async def test_provider_filtering_never_weakens_complete_local_validation(
    constraint: dict[str, JsonValue], value: JsonValue, ctx: Context, tmp_path: Path
) -> None:
    schema = shape(properties={"x": constraint})
    sent_schema(schema, "google")
    answers = StructuredAnswers()
    answers.expect("child", schema)
    with pytest.raises(ToolFailure) as caught:
        await answers.tool().execute(JsonArguments({"x": value}), invocation(ctx, tmp_path))
    assert caught.value.code == "WRONG_SHAPE"
    assert answers.answer("child") == (False, None)


async def test_complete_validator_accepts_large_integer_answers_without_decimal_conversion(
    ctx: Context, tmp_path: Path
) -> None:
    large = 10**5000
    schema = shape(properties={"n": {"type": "integer", "minimum": large, "multipleOf": 2}})
    answers = StructuredAnswers()
    answers.expect("child", schema)
    run = invocation(ctx, tmp_path)
    assert await answers.tool().execute(JsonArguments({"n": large}), run) == "Your answer is taken."
    assert answers.answer("child") == (True, {"n": large})
    assert run.concludes_turn
    with pytest.raises(ToolFailure) as caught:
        await answers.tool().execute(JsonArguments({"n": large - 1}), invocation(ctx, tmp_path))
    assert caught.value.code == "WRONG_SHAPE"
    assert answers.answer("child") == (True, {"n": large})


def test_schema_snapshot_handles_deep_literal_annotations_iteratively() -> None:
    data: JsonValue = None
    for _ in range(2000):
        data = [data]
    answers = StructuredAnswers()
    answers.expect("child", shape(default=data))
    snapshot = answers.schema_of("child")
    assert snapshot is not None
    leaf = snapshot["default"]
    depth = 0
    while isinstance(leaf, list):
        leaf = leaf[0]
        depth += 1
    assert depth == 2000
    assert leaf is None


async def test_excessive_acyclic_reference_depth_never_accepts_an_unchecked_answer(
    ctx: Context, tmp_path: Path
) -> None:
    definitions: dict[str, JsonValue] = {"n0": {"type": "integer"}}
    for index in range(1, 1200):
        definitions[f"n{index}"] = {"$ref": f"#/$defs/n{index - 1}"}
    schema = shape(properties={"n": {"$ref": "#/$defs/n1199"}}, **{"$defs": definitions})
    assert schema_problems(schema) == ["the schema is too deeply nested for the local validator"]
    answers = StructuredAnswers()
    with pytest.raises(ScriptError, match="too deeply nested") as invalid:
        answers.expect("child", schema)
    assert invalid.value.kind == "WorkflowError"
    assert answers.schema_of("child") is None
    run = invocation(ctx, tmp_path)
    with pytest.raises(ToolFailure) as caught:
        await answers.tool().execute(JsonArguments({"n": 2}), run)
    assert caught.value.code == "NOT_A_WORKFLOW_AGENT"
    assert not run.concludes_turn
    assert answers.answer("child") == (False, None)


def test_registration_and_reads_are_snapshots_and_re_registration_starts_fresh() -> None:
    answers = StructuredAnswers()
    schema = number_shape()
    answers.expect("child", schema)
    schema["required"] = []
    exposed = cast("dict[str, JsonValue]", answers.schema_of("child"))
    exposed["properties"] = {}
    assert answers.schema_of("child") == number_shape()
    answers.take("child", None)
    assert answers.answer("child") == (True, None)
    answers.expect("child", number_shape())
    assert answers.answer("child") == (False, None)
    answers.take("child", {"count": 4})
    with pytest.raises(ScriptError) as caught:
        answers.expect("child", {"type": "object"})
    assert caught.value.kind == "WorkflowError"
    assert answers.schema_of("child") == number_shape()
    assert answers.answer("child") == (True, {"count": 4})


def test_forget_is_idempotent_clears_only_the_owner_and_disallows_late_results() -> None:
    answers = StructuredAnswers()
    for name in ("a", "b"):
        answers.expect(name, shape())
        answers.take(name, {"name": name})
    answers.forget("a")
    answers.forget("a")
    assert answers.schema_of("a") is None
    assert answers.answer("a") == (False, None)
    assert answers.schema_of("b") == shape()
    assert answers.answer("b") == (True, {"name": "b"})
    with pytest.raises(ToolFailure):
        answers.take("a", {})


async def test_real_loop_corrects_bad_output_and_stops_without_another_model_request(
    harness: Harness,
) -> None:
    answers = StructuredAnswers()
    schema = number_shape()
    answers.expect("s-1", schema)
    harness.tools.add(harness.ctx, answers.tool())
    agent = await harness.agent(
        Reply(calls=(Call(name=STRUCTURED, arguments={"count": 0}),)),
        Reply(calls=(Call(name=STRUCTURED, arguments={"count": 2}),)),
        Reply(text="This step must not run."),
        tools=frozenset({STRUCTURED}),
        tool_schemas={STRUCTURED: sent_schema(schema, "scripted")},
    )
    agent.followup("Count.")
    await idle(agent)
    results = [
        event.data for event in agent.session.events if isinstance(event.data, ToolResultEvent)
    ]
    assert len(results) == 2
    assert results[0].error is not None
    assert results[0].error.code == "WRONG_SHAPE"
    assert results[1].error is None
    assert results[1].message.content[0].text == "Your answer is taken."
    assert len(harness.model.requests) == 2
    assert harness.model.remaining == 1
    assert harness.model.requests[0].tools[0].parameters == schema
    assert answers.answer("s-1") == (True, {"count": 2})
    assert agent.session.events[-1].data == TurnEndEvent(turn=1, reason="completed")
    answers.forget("s-1")
    assert answers.answer("s-1") == (False, None)


async def test_hidden_tool_is_not_offered_to_an_ordinary_agent(harness: Harness) -> None:
    answers = StructuredAnswers()
    harness.tools.add(harness.ctx, answers.tool())
    agent = await harness.agent(Reply(text="No structured answer."))
    agent.followup("Say hello.")
    await idle(agent)
    assert harness.model.requests[0].tools == ()
    assert answers.answer(agent.session.id) == (False, None)


async def test_explicit_tool_without_registered_owner_is_rejected_by_the_real_loop(
    harness: Harness,
) -> None:
    answers = StructuredAnswers()
    harness.tools.add(harness.ctx, answers.tool())
    agent = await harness.agent(
        Reply(calls=(Call(name=STRUCTURED),)),
        Reply(text="Cannot submit."),
        tools=frozenset({STRUCTURED}),
    )
    agent.followup("Answer.")
    await idle(agent)
    results = [
        event.data for event in agent.session.events if isinstance(event.data, ToolResultEvent)
    ]
    assert len(results) == 1
    assert results[0].error is not None
    assert results[0].error.code == "NOT_A_WORKFLOW_AGENT"
    assert len(harness.model.requests) == 2
    assert answers.answer(agent.session.id) == (False, None)


async def test_cancelled_owner_releases_schema_and_answer_in_runner_finally(
    harness: Harness,
) -> None:
    answers = StructuredAnswers()
    harness.tools.add(harness.ctx, answers.tool())
    agent = await harness.agent(
        Reply(calls=(Call(name=STRUCTURED, arguments={"count": 2}),), hold=True),
        tools=frozenset({STRUCTURED}),
    )
    started = asyncio.Event()

    async def owned() -> None:
        answers.expect(agent.session.id, number_shape())
        try:
            agent.followup("Answer.")
            started.set()
            await agent.when_idle()
        finally:
            agent.cancel()
            answers.forget(agent.session.id)

    task = asyncio.create_task(owned())
    await asyncio.wait_for(started.wait(), timeout=5)
    await asyncio.wait_for(harness.model.held(), timeout=5)
    task.cancel()
    with pytest.raises(asyncio.CancelledError):
        await task
    await idle(agent)
    assert answers.schema_of(agent.session.id) is None
    assert answers.answer(agent.session.id) == (False, None)
    run = ToolRun("late", harness.cwd, agent.session)
    with pytest.raises(ToolFailure) as caught:
        await answers.tool().execute(JsonArguments({"count": 2}), run)
    assert caught.value.code == "NOT_A_WORKFLOW_AGENT"
    assert not run.concludes_turn


async def test_cancelled_call_before_execution_does_not_publish_an_answer(
    ctx: Context, tmp_path: Path
) -> None:
    answers = StructuredAnswers()
    answers.expect("child", number_shape())
    run = invocation(ctx, tmp_path)

    async def call() -> str:
        return await answers.tool().execute(JsonArguments({"count": 2}), run)

    task = asyncio.create_task(call())
    task.cancel()
    with pytest.raises(asyncio.CancelledError):
        await task
    answers.forget("child")
    assert not run.concludes_turn
    assert answers.answer("child") == (False, None)
