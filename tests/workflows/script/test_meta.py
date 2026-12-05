"""META is read as literal data before anything in a script can run."""

import ast

import pytest

from columbina.workflows.script import Meta, PhaseMeta
from columbina.workflows.script.meta import meta_of


def read(value: object) -> tuple[Meta | None, list[str]]:
    source = f"META = {value!r}"
    meta, problems = meta_of(ast.parse(source), source)
    return meta, [problem.message for problem in problems]


def test_the_two_required_fields_are_enough() -> None:
    assert read({"name": "review", "description": "Review the changes."}) == (
        Meta("review", "Review the changes."),
        [],
    )


def test_optional_fields_and_phase_defaults_keep_their_order() -> None:
    value = {
        "name": "review",
        "description": "First line.\nSecond line.",
        "when_to_use": "After a change.",
        "phases": [{"title": "Find"}, {"title": "Check", "detail": "Read it.", "model": "small"}],
    }
    meta, problems = read(value)
    assert problems == []
    assert meta == Meta(
        "review",
        "First line.\nSecond line.",
        "After a change.",
        (PhaseMeta("Find"), PhaseMeta("Check", "Read it.", "small")),
    )


@pytest.mark.parametrize(
    "source",
    ["", "pass", '"docstring"\nMETA = {}', "OTHER = {}", "META = other = {}", "META: dict = {}"],
)
def test_meta_is_the_first_statement_and_its_only_assignment_target(source: str) -> None:
    value, problems = meta_of(ast.parse(source), source)
    assert value is None
    assert len(problems) == 1
    assert "a script begins with META" in problems[0].message


@pytest.mark.parametrize("expression", ["name", "[]", "dict(name='x')", "None", "1"])
def test_meta_has_to_be_a_dict_display(expression: str) -> None:
    source = f"META = {expression}"
    meta, problems = meta_of(ast.parse(source), source)
    assert meta is None
    assert "literal values" in problems[0].message


@pytest.mark.parametrize(
    "expression",
    [
        "{'name': name, 'description': 'x'}",
        "{'name': f'{1}', 'description': 'x'}",
        "{'name': str(1), 'description': 'x'}",
        "{'name': [x for x in []], 'description': 'x'}",
        "{'name': 'x', **{'description': 'x'}}",
        "{1: 'x'}",
        "{None: 'x'}",
        "{key: 'x'}",
        "{'name': 'x', 'description': 'x', 'phases': [*[1]]}",
    ],
)
def test_meta_cannot_compute_values_or_unpack_keys(expression: str) -> None:
    source = f"META = {expression}"
    meta, problems = meta_of(ast.parse(source), source)
    assert meta is None
    assert problems
    assert all(problem.where.line == 1 for problem in problems)


@pytest.mark.parametrize("expression", ["{'name': --1}", "{'name': {[1]: 2}}"])
def test_unreadable_literal_shapes_are_problems(expression: str) -> None:
    source = f"META = {expression}"
    meta, problems = meta_of(ast.parse(source), source)
    assert meta is None
    assert "literal values" in problems[0].message


def test_bad_fields_are_reported_together_including_the_spelling_hint() -> None:
    meta, problems = read({"name": 3, "whenToUse": "x", "unknown": None})
    assert meta is None
    assert len(problems) == 4
    assert any("write when_to_use" in problem for problem in problems)
    assert any("no key 'unknown'" in problem for problem in problems)
    assert any("name of META must be text" in problem for problem in problems)
    assert any("needs description" in problem for problem in problems)


@pytest.mark.parametrize(
    ("key", "value", "text"),
    [
        ("name", "", "must not be empty"),
        ("name", "x" * 65, "longer than 64"),
        ("name", "x\ny", "one line"),
        ("name", "x\n", "one line"),
        ("name", "x\u2028", "one line"),
        ("description", "", "must not be empty"),
        ("description", "x" * 1001, "longer than 1000"),
        ("when_to_use", "x" * 501, "longer than 500"),
        ("when_to_use", None, "must be text"),
        ("phases", (), "must be a list"),
        ("phases", [dict[str, object]()] * 33, "more than 32"),
        ("phases", ["Find"], "must be a dict"),
        ("phases", [dict[str, object]()], "needs title"),
        ("phases", [{"title": ""}], "must not be empty"),
        ("phases", [{"title": 1}], "must be text"),
        ("phases", [{"title": "x" * 81}], "longer than 80"),
        ("phases", [{"title": "x", "detail": "x" * 301}], "longer than 300"),
        ("phases", [{"title": "x", "model": "x" * 101}], "longer than 100"),
        ("phases", [{"title": "x", "other": 1}], "no key 'other'"),
        ("phases", [{"title": "x", 1: "value"}], "no key 1"),
    ],
)
def test_meta_fields_obey_their_documented_bounds(key: str, value: object, text: str) -> None:
    fields: dict[str, object] = {"name": "n", "description": "d", key: value}
    meta, problems = read(fields)
    assert meta is None
    assert any(text in problem for problem in problems)


def test_every_documented_limit_accepts_its_boundary() -> None:
    phase = {"title": "t" * 80, "detail": "d" * 300, "model": "m" * 100}
    meta, problems = read(
        {
            "name": "n" * 64,
            "description": "d" * 1000,
            "when_to_use": "w" * 500,
            "phases": [phase] * 32,
        }
    )
    assert problems == []
    assert meta is not None
    assert len(meta.phases) == 32


def test_empty_optional_text_is_still_text() -> None:
    meta, problems = read(
        {
            "name": "n",
            "description": "d",
            "when_to_use": "",
            "phases": [{"title": "t", "detail": "", "model": ""}],
        }
    )
    assert problems == []
    assert meta == Meta("n", "d", "", (PhaseMeta("t", "", ""),))


def test_missing_name_and_description_are_both_reported() -> None:
    assert read({}) == (None, ["META needs name.", "META needs description."])
