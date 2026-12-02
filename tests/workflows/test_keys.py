"""A cached call belongs only to its eight semantic inputs and occurrence."""

import hashlib
from dataclasses import replace

import pytest

from columbina.workflows.keys import KEY_VERSION, CallContent, Keys, digest


def content() -> CallContent:
    return CallContent("你好", {"b": [2], "a": 1}, None, None, None, None, (), None)


def test_canonical_json_and_digest_are_versioned_and_exact() -> None:
    expected = (
        '{"agent_type":null,"cwd":null,"effort":null,"isolation":null,"model":null,'
        '"prompt":"你好","read":[],"schema":{"a":1,"b":[2]}}'
    )
    assert KEY_VERSION == "v1"
    assert content().canonical() == expected
    assert digest(content()) == "v1:" + hashlib.sha256(expected.encode()).hexdigest()
    assert digest(replace(content(), schema={"a": 1, "b": [2]})) == digest(content())


@pytest.mark.parametrize(
    "change",
    [
        {"prompt": "other"},
        {"schema": None},
        {"model": "requested"},
        {"effort": "low"},
        {"agent_type": "reviewer"},
        {"isolation": "worktree"},
        {"read": ("a",)},
        {"cwd": "tree"},
    ],
)
def test_each_semantic_field_changes_identity(change: dict[str, object]) -> None:
    assert digest(replace(content(), **change)) != digest(content())


def test_occurrences_are_separate_per_content_and_reset_for_each_run() -> None:
    keys = Keys()
    first = keys.key(content())
    second = keys.key(replace(content(), prompt="other"))
    third = keys.key(content())
    assert first == digest(content()) + "#0"
    assert second.endswith("#0")
    assert third == digest(content()) + "#1"
    assert Keys().key(content()) == first


def test_refused_admission_does_not_consume_the_next_occurrence() -> None:
    keys = Keys()
    refused = keys.preview(content())
    assert keys.preview(content()) == refused
    assert keys.key(replace(content(), prompt="another admitted call")).endswith("#0")
    assert keys.key(content()) == refused
    assert keys.preview(content()) == digest(content()) + "#1"
    assert keys.key(content()) == digest(content()) + "#1"
