"""Check literal evidence from a process without starting another one."""

import pytest
from pydantic import ValidationError

from clavilux.builtin_tools.checks import OutputCheck


def test_exact_output_preserves_spaces_and_line_boundaries() -> None:
    check = OutputCheck(equals="新 1\n")
    assert "passed" in check.report("新 1\r\n", 0, incomplete=False)
    for output in ("新 1", "新 1 \n", " 新 1\n"):
        assert "failed" in check.report(output, 0, incomplete=False)


def test_both_presence_and_absence_are_checked_literally() -> None:
    check = OutputCheck(contains=("done", "a.b"), excludes=("pending",))
    assert "passed" in check.report("done a.b", 0, incomplete=False)
    assert "required fragment 2 missing" in check.report("done axb", 0, incomplete=False)
    assert "excluded fragment 1 present" in check.report("done a.b pending", 0, incomplete=False)


def test_incomplete_evidence_cannot_pass_a_check() -> None:
    check = OutputCheck(contains=("ready",))
    assert "incomplete" in check.report("ready", None, incomplete=False)
    assert "incomplete" in check.report("ready", 0, incomplete=True)
    assert "failed" in check.report("ready", 3, incomplete=True)


def test_the_status_is_checked_even_when_text_matches() -> None:
    check = OutputCheck(exit_code=3, equals="")
    assert "passed" in check.report("", 3, incomplete=False)
    assert "expected exit 3, got 0" in check.report("", 0, incomplete=False)
    assert "No output checked" in OutputCheck().report("error", 0, incomplete=False)


def test_json_compares_content_without_fixing_spacing_or_object_order() -> None:
    check = OutputCheck(format="json", equals='{"open":true, "ids":[8, 9]}')
    assert "passed" in check.report(' { "ids": [8.0, 9], "open": true }\n', 0, incomplete=False)
    for wrong in (
        '{"open":1,"ids":[8,9]}',
        '{"open":true,"ids":[9,8]}',
        '{"open":true,"ids":[8,9],"extra":false}',
        '{"open":false,"open":true,"ids":[8,9]}',
        '{"open":true,"ids":[8,9]} debug',
        '{"open":true,"ids":[8,NaN]}',
        "[" * 3000 + "]" * 3000,
    ):
        assert "failed" in check.report(wrong, 0, incomplete=False)


def test_json_numbers_are_not_rounded_to_the_same_float() -> None:
    check = OutputCheck(format="json", equals="0.10000000000000000001")
    assert "failed" in check.report("0.1", 0, incomplete=False)


@pytest.mark.parametrize(
    "bad",
    [
        {"contains": [""]},
        {"contains": ["x"] * 17},
        {"excludes": ["x" * 2049]},
        {"exit_code": True},
        {"equals": "x" * 4097},
        {"contain": "hello"},
        {"format": "json"},
        {"format": "json", "equals": "unquoted"},
        {"format": "json", "equals": '{"a":1,"a":2}'},
        {"format": "json", "equals": "Infinity"},
    ],
)
def test_invalid_expectations_are_refused(bad: dict[str, object]) -> None:
    with pytest.raises(ValidationError):
        OutputCheck.model_validate(bad)
