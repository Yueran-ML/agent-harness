"""Saved workflows: where they are looked for, how their files read, how they are saved, and the
four that come with the program, run on the fakes.

Bounds of this file, guessed and not measured:

| bound | value | why |
|-------|-------|-----|
| none  |       | every bound here is the module's own, read from it |
"""

from __future__ import annotations

import logging
import os
from dataclasses import replace
from pathlib import Path
from types import SimpleNamespace
from typing import Any, BinaryIO, cast

import pytest
from pydantic import JsonValue

import columbina.workflows
from columbina import files
from columbina.agent import Agent
from columbina.fs import bound
from columbina.kernel import Context
from columbina.llm.adapters.scripted import Reply
from columbina.places import LINK, NOWHERE, Root
from columbina.session import UserMessageEvent
from columbina.workflows import saved
from columbina.workflows.saved import (
    BUILTIN,
    CATALOG_CHARS,
    LINE_CHARS,
    MAX_BYTES,
    ORDER,
    PREFIX,
    SOURCE,
    Found,
    Invalid,
    Known,
    NotSaved,
    SavedWorkflow,
    SavedWorkflowError,
    SavedWorkflows,
    SaveRefused,
    Scan,
    catalog,
    merged,
    named,
    renamed,
    roots,
    scan,
    script_of,
    script_text,
    valid_name,
    written,
)
from columbina.workflows.script import MAX_SOURCE, Script, ScriptError, ScriptInvalid, parsed
from columbina.workflows.types import AgentOrder, AgentResult, RunSource
from support.links import link_directory
from support.loop import Harness, idle, user
from support.workflows import result
from workflows.test_primitives import Answers, Runtime

INTRO = (
    "These saved workflows are there; run one with the tool workflow and its name, with the "
    "args it asks for."
)
GONE = (
    "No saved workflow is there any more. The saved workflows that you were told of before "
    "cannot be run by their names."
)
KEYS = "The keys of a saved workflow are: name, description, when_to_use"
NAME_RULE = (
    "a name is made of lower-case letters, digits, dots, dashes and underscores, begins with a "
    "letter or a digit, and has 64 characters at most"
)
BUILT_IN = ["judge", "migrate", "research", "review"]
LOGGER = "columbina.workflows.saved"
BUILT_IN_ROOT = Root(BUILTIN, "builtin", own=True)


@pytest.fixture
def place(tmp_path: Path) -> Path:
    """A directory for a test, by the name that the system itself has for it.

    A place of a project is taken as it lies there, and a name that the system would write
    differently looks like a link on the way to it.
    """
    return tmp_path.resolve()


def own(path: Path) -> Root:
    return Root(path, "home", own=True)


def of_a_project(path: Path) -> Root:
    return Root(path, "project", own=False)


def body_of(name: str, description: str = "Do the thing.", more: str = "") -> str:
    return f'META = {{"name": "{name}", "description": "{description}"{more}}}\nreturn args\n'


def content_of(
    name: str,
    *,
    description: str = "Do the thing.",
    when: str | None = None,
    script: str | None = None,
    head: str | None = None,
) -> str:
    lines = head if head is not None else f"name: {name}\ndescription: {description}\n"
    if when is not None:
        lines += f"when_to_use: {when}\n"
    code = body_of(name, description) if script is None else script
    return f"---\n{lines}---\n\nWhat it does.\n\n```python\n{code}```\n"


def put(directory: Path, name: str, content: str | bytes | None = None, **given: Any) -> Path:
    """Put a saved workflow into a place, and return its file."""
    directory.mkdir(parents=True, exist_ok=True)
    file = directory / (name + ".md")
    data = content_of(name, **given) if content is None else content
    file.write_bytes(data if isinstance(data, bytes) else data.encode())
    return file


def reasons(found: Scan | Found) -> list[tuple[str, str]]:
    return [(invalid.file.name, invalid.reason) for invalid in found.invalid]


def names(found: Scan) -> list[str]:
    return [one.name for one in found.workflows]


def one(found: Scan) -> SavedWorkflow:
    (workflow,) = found.workflows
    return workflow


def a_workflow(
    name: str, description: str = "Do the thing.", when: str | None = None
) -> SavedWorkflow:
    return SavedWorkflow(name, description, when, "home", Path(name + ".md"), own(Path()))


def builtin(name: str) -> SavedWorkflow:
    return next(one for one in scan(BUILT_IN_ROOT).workflows if one.name == name)


# One file


def test_a_file_says_what_the_workflow_is_for_and_its_first_python_block_is_the_script(
    place: Path,
) -> None:
    file = put(place / "home", "review-changes", when="Before a branch is merged.")

    workflow = one(scan(own(place / "home")))

    assert workflow == SavedWorkflow(
        "review-changes",
        "Do the thing.",
        "Before a branch is merged.",
        "home",
        file,
        own(place / "home"),
    )
    assert workflow.qualified == "review-changes"
    assert workflow.may_choose_model
    assert workflow.source() == RunSource("saved", str(file), "review-changes", True)
    assert workflow.to_json() == {
        "name": "review-changes",
        "description": "Do the thing.",
        "when_to_use": "Before a branch is merged.",
        "place": "home",
    }
    assert workflow.to_json(shadowed=True)["shadowed"] is True
    script = script_of(workflow)
    assert script.source == body_of("review-changes")
    assert script.meta.name == "review-changes"


def test_a_saved_workflow_of_a_project_cannot_choose_models(place: Path) -> None:
    put(place / "project", "review")

    workflow = one(scan(of_a_project(place / "project")))

    assert workflow.place == "project"
    assert not workflow.may_choose_model
    assert not workflow.source().may_choose_model
    assert workflow.qualified == "review"


@pytest.mark.parametrize(
    ("head", "why"),
    [
        (
            "name: x\ndescription: Do.\ncolor: red\n",
            f"the key 'color' is not known. {KEYS}",
        ),
        ("name: x\ndescription: Do.\n1: one\n", f"the key 1 is not known. {KEYS}"),
        (
            "name: x\nabout: Do.\n",
            "the key 'about' is not known. What is meant is spelled 'description'",
        ),
        (
            "name: x\ndescription: Do.\nwhen-to-use: Now.\n",
            "the key 'when-to-use' is not known. What is meant is spelled 'when_to_use'",
        ),
        (
            "name: y\ndescription: Do.\n",
            "the file calls the workflow 'y', and by its own name it would be 'x'. The two have "
            "to be the same",
        ),
        ("name: x\n", "the key 'description' is missing"),
        ("name: x\ndescription: Do.\nwhen_to_use: ''\n", "the key 'when_to_use' says nothing"),
    ],
)
def test_a_file_that_is_no_saved_workflow_says_what_is_wrong_with_it(
    place: Path, head: str, why: str
) -> None:
    put(place, "x", head=head)

    assert reasons(scan(own(place))) == [("x.md", why)]


def test_a_file_without_lines_of_keys_at_its_beginning_is_no_saved_workflow(place: Path) -> None:
    put(place, "x", "```python\nreturn 1\n```\n")

    ((file, why),) = reasons(scan(own(place)))

    assert file == "x.md"
    assert why


def test_a_file_that_is_too_long_is_not_read_and_one_just_long_enough_is(place: Path) -> None:
    short = content_of("fits").encode()
    put(place, "fits", short + b"\n" * (MAX_BYTES - len(short)))
    put(place, "long", content_of("long").encode() + b"\n" * MAX_BYTES)

    found = scan(own(place))

    assert names(found) == ["fits"]
    assert reasons(found) == [("long.md", f"it has more than {MAX_BYTES} bytes")]


@pytest.mark.parametrize(
    "name", ["a", "0", "a.b-c_d", "review-changes", "x" * 64, "console", "com10", "con-x"]
)
def test_names_that_any_system_can_give_a_file(name: str) -> None:
    assert valid_name(name)


@pytest.mark.parametrize(
    "name",
    [
        "",
        "A",
        "Review",
        "-a",
        ".a",
        "_a",
        "a b",
        "a/b",
        "ä",
        "x" * 65,
        "con",
        "nul.x",
        "com1",
        "lpt9",
    ],
)
def test_names_that_cannot_be_the_names_of_saved_workflows(name: str) -> None:
    assert not valid_name(name)


def test_a_file_whose_name_is_no_name_of_a_workflow_says_so(place: Path) -> None:
    put(place, "Review")

    assert reasons(scan(own(place))) == [
        ("Review.md", f"'Review' cannot be the name of a workflow: {NAME_RULE}")
    ]


# The script in the text


@pytest.mark.parametrize(
    ("text", "script"),
    [
        ("```python\nreturn 1\n```", "return 1\n"),
        ("Before.\n\n```python\nreturn 1\n```\nAfter.\n```python\nreturn 2\n```", "return 1\n"),
        ("~~~python\nreturn 1\n~~~", "return 1\n"),
        ("   ```  python extra\nreturn 1\n   ```", "return 1\n"),
        ("```python\nreturn 1\n````", "return 1\n"),
        ("````python\n```\nreturn 1\n````", "```\nreturn 1\n"),
        ("```\nnot this\n```\n```python\nreturn 1\n```", "return 1\n"),
        ("```text\n```python\nnot this\n```\n```python\nreturn 1\n```", "return 1\n"),
        ("~~~\n```python\n~~~\n```python\nreturn 1\n```", "return 1\n"),
        ("```python`x\n```python\nreturn 1\n```", "return 1\n"),
        ("    ```python\nreturn 2\n```python\nreturn 1\n```", "return 1\n"),
        ("```python\n```", "\n"),
    ],
)
def test_the_script_is_the_first_fenced_block_marked_python(text: str, script: str) -> None:
    assert script_text(text) == script


@pytest.mark.parametrize(
    ("text", "why"),
    [
        ("Nothing here.", "it holds no fenced block marked python, which is the script"),
        ("```text\nnot it\n```", "it holds no fenced block marked python, which is the script"),
        ("```python\nreturn 1\n", "the python block is not closed by a fence like its first one"),
        (
            "````python\nreturn 1\n```",
            "the python block is not closed by a fence like its first one",
        ),
        (
            "~~~python\nreturn 1\n```",
            "the python block is not closed by a fence like its first one",
        ),
        ("```text\nreturn 1\n", "a fenced block is not closed by a fence like its first one"),
    ],
)
def test_a_text_without_a_closed_python_block_has_no_script(text: str, why: str) -> None:
    with pytest.raises(SavedWorkflowError) as caught:
        script_text(text)
    assert str(caught.value) == why


def test_a_script_that_names_itself_otherwise_cannot_run(place: Path) -> None:
    put(place, "review", script=body_of("other"))

    with pytest.raises(ScriptInvalid, match="the name of META is 'other'"):
        script_of(one(scan(own(place))))


def test_a_file_that_is_gone_or_changed_since_it_was_found_cannot_be_used(place: Path) -> None:
    file = put(place, "review")
    workflow = one(scan(own(place)))
    file.write_bytes(content_of("review", head="name: other\ndescription: Do.\n").encode())

    with pytest.raises(SavedWorkflowError, match="The two have to be the same"):
        script_of(workflow)

    file.unlink()

    with pytest.raises(SavedWorkflowError, match="its file is no longer there"):
        script_of(workflow)


# The places


def test_a_place_that_is_not_there_holds_nothing(place: Path) -> None:
    assert scan(own(place / "nowhere")) == Scan(own(place / "nowhere"))
    assert scan(of_a_project(place / "nowhere")) == Scan(of_a_project(place / "nowhere"))


def test_only_the_markdown_files_of_a_place_are_looked_at(place: Path) -> None:
    put(place, "review")
    (place / "notes.txt").write_text("not a workflow", encoding="utf-8")
    (place / ".hidden.md").write_text("not a workflow", encoding="utf-8")
    (place / "folder.md").mkdir()
    put(place / "deeper", "deep")

    found = scan(own(place))

    assert names(found) == ["review"]
    assert found.invalid == ()


def test_a_place_with_very_many_entries_is_looked_at_as_far_as_that_goes(
    place: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    monkeypatch.setattr(saved, "_MAX_ENTRIES", 2)
    for name in ("a", "b", "c"):
        put(place, name)

    found = scan(own(place))

    assert len(found.workflows) == 2
    assert reasons(found) == [
        (place.name, "it holds more than 2 entries, and the rest is not looked at")
    ]


def test_a_file_that_cannot_be_read_does_not_hide_the_others(
    place: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    put(place, "locked")
    put(place, "review")
    opening = bound.open_for_reading

    def refuses(path: Path) -> Any:
        if path.name == "locked.md":
            raise PermissionError(13, "Permission denied")
        return opening(path)

    monkeypatch.setattr(bound, "open_for_reading", refuses)

    found = scan(own(place))

    assert names(found) == ["review"]
    assert reasons(found) == [("locked.md", "it cannot be read: Permission denied")]


def test_a_file_that_is_gone_when_it_is_opened_is_nothing_to_speak_of(
    place: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    put(place, "gone")
    put(place, "review")
    opening = bound.open_for_reading

    def misses(path: Path) -> Any:
        if path.name == "gone.md":
            raise FileNotFoundError(2, "No such file or directory")
        return opening(path)

    monkeypatch.setattr(bound, "open_for_reading", misses)

    found = scan(of_a_project(place))

    assert names(found) == ["review"]
    assert found.invalid == ()


def test_a_link_in_a_project_is_not_followed(place: Path) -> None:
    elsewhere = place / "elsewhere"
    elsewhere.mkdir()
    root = of_a_project(place / "workflows")
    put(root.path, "review")
    link_directory(root.path / "team.md", elsewhere)

    found = scan(root)

    assert names(found) == ["review"]
    assert reasons(found) == [("team.md", LINK)]


def test_a_project_whose_place_for_workflows_is_a_link_has_none(place: Path) -> None:
    elsewhere = place / "elsewhere"
    put(elsewhere, "review")
    root = of_a_project(place / "project" / "workflows")
    root.path.parent.mkdir()
    link_directory(root.path, elsewhere)

    assert scan(root) == Scan(root, invalid=(Invalid(root.path, root, LINK),))


def test_a_file_of_a_project_that_became_a_link_is_not_read(place: Path) -> None:
    root = of_a_project(place / "workflows")
    file = put(root.path, "review")
    workflow = one(scan(root))
    file.unlink()
    (place / "elsewhere").mkdir()
    link_directory(file, place / "elsewhere")

    with pytest.raises(SavedWorkflowError, match=LINK):
        script_of(workflow)


def test_the_place_of_the_user_follows_its_links(place: Path) -> None:
    elsewhere = place / "elsewhere"
    put(elsewhere, "review")
    link_directory(place / "home", elsewhere)
    (elsewhere / "folder").mkdir()
    link_directory(elsewhere / "team.md", elsewhere / "folder")
    (place / "gone").mkdir()
    link_directory(elsewhere / "lost.md", place / "gone")
    (place / "gone").rmdir()

    found = scan(own(place / "home"))

    assert names(found) == ["review"]
    assert one(found).file == elsewhere / "review.md"
    assert sorted(reasons(found)) == [("lost.md", NOWHERE), ("team.md", "it is not a file")]


def test_the_places_come_in_a_fixed_order_and_the_first_of_a_name_counts(place: Path) -> None:
    project = place / "project"
    assert roots(project, None) == (
        of_a_project(project / ".columbina" / "workflows"),
        BUILT_IN_ROOT,
    )
    home = place / "home"
    assert [root.path for root in roots(project, home)] == [
        project / ".columbina" / "workflows",
        home,
        BUILTIN,
    ]
    put(project / ".columbina" / "workflows", "review", description="The project's.")
    put(home, "review", description="The user's.")
    put(home, "notes")
    put(home, "Broken")

    found = merged([scan(root) for root in roots(project, home)])

    assert list(found.workflows) == sorted({*BUILT_IN, "notes"})
    assert found.workflows["review"].description == "The project's."
    assert [(one.place, one.name) for one in found.shadowed] == [
        ("home", "review"),
        ("builtin", "review"),
    ]
    assert reasons(found) == [
        ("Broken.md", f"'Broken' cannot be the name of a workflow: {NAME_RULE}")
    ]


def test_a_built_in_workflow_is_reached_by_its_prefix_even_where_another_shadows_it(
    place: Path,
) -> None:
    put(place / ".columbina" / "workflows", "review")
    found = merged([scan(root) for root in roots(place, None)])

    assert cast(SavedWorkflow, named(found, "review")).place == "project"
    shadowed = cast(SavedWorkflow, named(found, PREFIX + "review"))
    assert (shadowed.place, shadowed.qualified) == ("builtin", "builtin:review")
    assert shadowed.source().name == "builtin:review"
    assert cast(SavedWorkflow, named(found, "builtin:judge")).place == "builtin"
    assert named(found, "builtin:nothing") is None
    assert named(found, "nothing") is None
    assert named(found, "builtin:") is None


def test_without_the_project_a_name_reaches_the_first_of_the_other_places(place: Path) -> None:
    project = place / "project"
    home = place / "home"
    put(project / ".columbina" / "workflows", "review", description="The project's.")
    put(project / ".columbina" / "workflows", "judge", description="The project's.")
    put(project / ".columbina" / "workflows", "notes", description="The project's.")
    put(home, "review", description="The user's.")
    found = merged([scan(root) for root in roots(project, home)])

    assert cast(SavedWorkflow, named(found, "review")).place == "project"
    assert cast(SavedWorkflow, named(found, "review", project=False)).place == "home"
    assert cast(SavedWorkflow, named(found, "judge", project=False)).place == "builtin"
    assert named(found, "notes", project=False) is None
    assert cast(SavedWorkflow, named(found, "migrate", project=False)).place == "builtin"
    assert cast(SavedWorkflow, named(found, "builtin:judge", project=False)).place == "builtin"


@pytest.mark.parametrize(
    ("source", "project"),
    [
        (RunSource("saved", "p", "review", False), True),
        (RunSource("resumed", "p", "review", False), True),
        (RunSource("saved", "p", "builtin:review", True), False),
        (RunSource("saved", "p", "review", True), False),
        (RunSource("resumed", "p", None, False), False),
        (RunSource("file", "p", None, False), False),
        (RunSource("inline", None, None, True), False),
    ],
)
def test_a_run_from_the_project_is_one_of_a_saved_workflow_that_cannot_choose_models(
    source: RunSource, project: bool
) -> None:
    assert saved.from_project(source) is project


@pytest.mark.parametrize(
    ("body", "names", "computed"),
    [
        ("return 1", (), False),
        ('await workflow("review")\nreturn await workflow("review", {})', ("review",), False),
        (
            'await workflow(name="judge")\nawait workflow("builtin:review")\n'
            'return await workflow(path="x.py")',
            ("judge", "builtin:review"),
            False,
        ),
        ('return await workflow(None, path="x.py")', (), False),
        ('await workflow("review")\nreturn await workflow(args)', ("review",), True),
        ("return await workflow(name=args)", (), True),
        ("return await workflow(*args)", (), True),
        ("return await workflow(**args)", (), True),
        ("kept = [workflow]\nreturn 1", (), True),
        ("for n in ['a', 'b']:\n    await workflow(n)\nreturn 1", (), True),
    ],
)
def test_the_names_that_a_script_runs_nested_are_those_it_writes_as_text(
    body: str, names: tuple[str, ...], computed: bool
) -> None:
    script = parsed_script(body)

    assert saved.nested_names(script) == (names, computed)


def parsed_script(body: str) -> Script:
    return parsed('META = {"name": "outer", "description": "Run others."}\n' + body)


async def test_a_name_that_may_not_reach_the_project_says_why(place: Path) -> None:
    project = place / ".columbina" / "workflows"
    put(project, "review", description="The project's.")
    put(project, "notes")
    workflows = SavedWorkflows(None)

    chosen, passed = await workflows.chosen(place, "review")
    assert (chosen.place, passed) == ("project", None)
    chosen, passed = await workflows.chosen(place, "review", project=False)
    assert chosen.place == "builtin"
    assert passed is not None
    assert passed.file == project / "review.md"
    chosen, passed = await workflows.chosen(place, "builtin:review", project=False)
    assert (chosen.place, passed) == ("builtin", None)
    with pytest.raises(NotSaved) as caught:
        await workflows.chosen(place, "notes", project=False)
    assert str(caught.value) == (
        "The saved workflow 'notes' of the project is not run here: the script of this run does "
        "not write its name as text, so it was not shown when the run was agreed to. Write "
        "workflow('notes') in the script, or run it with the tool workflow and its name."
    )
    with pytest.raises(NotSaved, match="There is no saved workflow named 'other'"):
        await workflows.chosen(place, "other", project=False)


async def test_the_consent_is_told_where_each_nested_name_leads_now(
    place: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    project = place / ".columbina" / "workflows"
    home = place / "home"
    put(project, "review", description="The project's.")
    put(home, "notes")
    workflows = SavedWorkflows(home)
    script = parsed_script(
        'await workflow("review")\nawait workflow("notes")\nawait workflow("builtin:review")\n'
        'await workflow("judge")\nawait workflow("absent")\nreturn await workflow(args)'
    )
    inline = RunSource("inline", None, None, True)

    told = await workflows.nested(place, script, inline)

    assert told == {
        "nested_saved": [
            {"name": "review", "place": "project", "path": str(project / "review.md")},
            {"name": "notes", "place": "home", "path": str(home / "notes.md")},
            {"name": "builtin:review", "place": "builtin", "path": None},
            {"name": "judge", "place": "builtin", "path": None},
            {"name": "absent", "place": None, "path": None},
        ],
        "nested_computed": ["home", "builtin"],
    }
    of_the_project = RunSource("saved", str(project / "review.md"), "review", False)
    told = await workflows.nested(place, script, of_the_project)
    assert told["nested_computed"] == ["project", "home", "builtin"]

    def unlooked(cwd: Path) -> object:
        pytest.fail("the places were looked into for a script that runs no saved workflow")

    monkeypatch.setattr(workflows, "_look", unlooked)
    assert await workflows.nested(place, parsed_script("return 1"), inline) == {
        "nested_saved": [],
        "nested_computed": None,
    }


# What a conversation is told


def test_no_workflows_are_told_as_nothing() -> None:
    assert catalog([]) is None


def test_each_workflow_is_told_with_when_to_use_it_or_else_what_it_does() -> None:
    told = catalog(
        [
            a_workflow("deploy", "Deploy the service."),
            a_workflow("review", "Review a change.", "Before   a merge,\nalways."),
        ]
    )

    assert told == "\n".join(
        [INTRO, "- deploy: Deploy the service.", "- review: Before a merge, always."]
    )


def test_what_a_workflow_is_for_is_cut_to_a_line() -> None:
    told = cast(str, catalog([a_workflow("long", "x" * (LINE_CHARS + 1))]))

    line = told.splitlines()[1]
    assert line == f"- long: {'x' * (LINE_CHARS - 1)}…"
    assert (
        catalog([a_workflow("exact", "y" * LINE_CHARS)]) == f"{INTRO}\n- exact: {'y' * LINE_CHARS}"
    )


def test_the_list_keeps_to_its_length_and_says_how_many_are_left_out() -> None:
    workflows = [a_workflow(name, f"{name} does a thing that takes many words.") for name in "abc"]
    lines = [INTRO, *(f"- {one.name}: {one.description}" for one in workflows)]
    whole = "\n".join(lines)

    assert catalog(workflows, len(whole)) == whole
    assert catalog(workflows, len(whole) - 1) == "\n".join([*lines[:3], "1 more is not listed."])
    assert catalog(workflows, len(INTRO) + 5) == "\n".join([INTRO, "3 more are not listed."])
    assert len(cast(str, catalog([a_workflow(str(n)) for n in range(1000)]))) <= CATALOG_CHARS


# Saving


def test_a_script_is_written_as_a_file_that_reads_back_as_it_was(place: Path) -> None:
    source = body_of("old", "Review a change.", ', "when_to_use": "Before a merge: always."')

    content = written("kept", source)

    assert content == (
        "---\nname: kept\ndescription: Review a change.\n"
        "when_to_use: 'Before a merge: always.'\n---\n\n```python\n"
        + source.replace('"old"', '"kept"')
        + "```\n"
    )
    put(place, "kept", content)
    workflow = one(scan(own(place)))
    assert (workflow.description, workflow.when_to_use) == (
        "Review a change.",
        "Before a merge: always.",
    )
    assert script_of(workflow).source == source.replace('"old"', '"kept"')


def test_a_script_with_fences_of_its_own_gets_a_longer_fence_and_a_last_line_end() -> None:
    source = body_of("kept") + 'log("```")\nlog("````")'

    content = written("kept", source)

    assert f"`````python\n{source}\n`````\n" in content


def test_when_to_use_that_says_nothing_is_left_out() -> None:
    content = written("kept", body_of("kept", more=', "when_to_use": "  "'))

    assert "when_to_use" not in content.split("```", 1)[0]


@pytest.mark.parametrize(
    ("source", "why"),
    [
        ("META = {\n", "the script cannot be read: "),
        ("", "the script's META gives no name that can be written anew"),
        ("x = 1\nreturn x\n", "the script's META gives no name that can be written anew"),
        ("return 1\n", "the script's META gives no name that can be written anew"),
        ('META = {"description": "Do."}\n', "the script's META gives no name"),
        ('META = {"name": 1, "description": "Do."}\n', "the script's META gives no name"),
        ('META = {"name": NAME, "description": "Do."}\n', "the script's META gives no name"),
        ('META = {**OTHER, "description": "Do."}\n', "the script's META gives no name"),
        ('META = {"name": "x"}\nreturn 1\n', "the script cannot run:\n"),
        ('META = {"name": "x", "description": "\\t"}\nreturn 1\n', "says nothing"),
    ],
)
def test_a_script_that_cannot_be_a_saved_workflow_is_refused(source: str, why: str) -> None:
    with pytest.raises(SaveRefused) as caught:
        written("kept", source)
    assert caught.value.kind == "script"
    assert why in str(caught.value)


def test_a_script_too_long_for_a_saved_workflow_is_refused() -> None:
    head = body_of("kept")
    source = head + "#" * (MAX_SOURCE - len(head) - 1) + "\n"

    with pytest.raises(SaveRefused, match=f"more than {MAX_BYTES} bytes") as caught:
        written("kept", source)
    assert caught.value.kind == "script"


def test_a_file_that_would_not_read_back_as_it_was_written_is_not_written(
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    # Python counts this character as a blank at the end of a text, and YAML as a line end.
    with pytest.raises(SaveRefused, match="would not read back as it was written"):
        written("kept", body_of("kept", "Do.\\x85"))

    def unread(body: str) -> str:
        raise SavedWorkflowError("it holds nothing")

    monkeypatch.setattr(saved, "script_text", unread)

    with pytest.raises(SaveRefused, match="could not be read back: it holds nothing"):
        written("kept", body_of("kept"))


@pytest.mark.parametrize("ends", ["\n", "\r\n", "\r"])
def test_only_the_name_of_meta_is_written_anew(ends: str) -> None:
    lines = [
        "# 中文 before",
        "META = {",
        '    "description": "Ünïcode — first",  # kept',
        '    "name": "old-name",',
        "}",
        "return 1",
        "",
    ]
    source = ends.join(lines)

    assert renamed(source, "new") == source.replace('"old-name"', '"new"')
    assert renamed(source, "old-name") is source


def test_the_name_of_a_name_on_lines_of_its_own_is_written_anew() -> None:
    source = 'META = {"description": "Do.", "name": (\n    "old"\n)}\nreturn 1\n'

    assert renamed(source, "new") == source.replace('"old"', '"new"')


# The saved workflows of a workspace


async def test_what_is_found_is_found_anew_and_told_in_the_log_once(
    place: Path, monkeypatch: pytest.MonkeyPatch, caplog: pytest.LogCaptureFixture
) -> None:
    home = place / "home"
    put(home, "review")
    put(home, "Broken")
    workflows = SavedWorkflows(home)
    caplog.set_level(logging.INFO, logger=LOGGER)

    found = await workflows.found(place)

    assert list(found.workflows) == BUILT_IN
    assert found.workflows["review"].place == "home"
    assert [record.getMessage() for record in caplog.records] == [
        f"{home / 'Broken.md'} is no saved workflow that can be used: "
        f"'Broken' cannot be the name of a workflow: {NAME_RULE}",
        f"the saved workflow in {BUILTIN.resolve() / 'review.md'} is passed over for one of the "
        "same name",
    ]

    put(place / ".columbina" / "workflows", "notes")
    caplog.clear()

    assert "notes" in (await workflows.found(place)).workflows
    assert caplog.records == []

    scanning = saved.scan

    def refuses(root: Root, *known: Known | None) -> Scan:
        if root.label == "home":
            raise PermissionError(13, "Permission denied")
        return scanning(root, *known)

    monkeypatch.setattr(saved, "scan", refuses)

    found = await workflows.found(place)
    await workflows.found(place)

    # A place that cannot be looked into holds nothing this time.
    assert found.workflows["review"].place == "builtin"
    assert [(record.levelname, record.getMessage()) for record in caplog.records] == [
        ("WARNING", f"the saved workflows in {home} cannot be looked for now: Permission denied")
    ]


async def test_a_file_that_has_not_changed_since_it_was_read_is_not_read_again(
    place: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    home = place / "home"
    review = put(home, "review", description="The user's.")
    put(home, "bad", "---\nname: other\ndescription: Misnamed.\n---\n")
    put(place / ".columbina" / "workflows", "local")
    workflows = SavedWorkflows(home)
    reads: list[int] = []
    reading = saved._content  # pyright: ignore[reportPrivateUsage]

    def counted(opened: BinaryIO) -> bytes:
        reads.append(1)
        return reading(opened)

    monkeypatch.setattr(saved, "_content", counted)

    first = await workflows.found(place)
    assert len(reads) == len(BUILT_IN) + 3
    reads.clear()
    again = await workflows.found(place)
    # Nothing is read again, and what was found stays as it was, the file that cannot be used too.
    assert reads == []
    assert again == first
    assert [name for name, _ in reasons(again)] == ["bad.md"]

    put(home, "review", description="The user's, longer now.")
    assert (await workflows.found(place)).workflows["review"].description == (
        "The user's, longer now."
    )
    assert len(reads) == 1
    # As long as before, and changed later: read again all the same.
    changed = review.stat().st_mtime_ns
    put(home, "review", description="The user's, louder now.")
    os.utime(review, ns=(changed + 2_000_000_000, changed + 2_000_000_000))
    assert (await workflows.found(place)).workflows["review"].description == (
        "The user's, louder now."
    )
    assert len(reads) == 2

    # Another project is read on its own, and what was found in this one is kept.
    other = place / "other"
    put(other / ".columbina" / "workflows", "notes")
    assert "notes" in (await workflows.found(other)).workflows
    assert len(reads) == 3
    reads.clear()
    await workflows.found(place)
    assert reads == []

    # A file that is gone is no longer there, and the list without it says so.
    review.unlink()
    assert (await workflows.found(place)).workflows["review"].place == "builtin"
    assert reads == []


async def test_a_workflow_is_loaded_by_its_name_with_where_it_comes_from(place: Path) -> None:
    put(place / ".columbina" / "workflows", "review")
    workflows = SavedWorkflows(None)

    script, source = await workflows.loaded(place, "review")

    assert script.meta.name == "review"
    assert source == RunSource(
        "saved", str(place / ".columbina" / "workflows" / "review.md"), "review", False
    )
    script, source = await workflows.loaded(place, "builtin:review")
    assert (script.meta.name, source.name, source.may_choose_model) == (
        "review",
        "builtin:review",
        True,
    )


async def test_an_unknown_name_is_told_with_the_names_there_are(
    place: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    workflows = SavedWorkflows(None)

    with pytest.raises(NotSaved) as caught:
        await workflows.loaded(place, "nothing")
    assert str(caught.value) == (
        "There is no saved workflow named 'nothing'. The saved workflows are: "
        "judge, migrate, research, review."
    )

    monkeypatch.setattr(saved, "BUILTIN", place / "no-built-in-ones")

    with pytest.raises(NotSaved, match=r"The saved workflows are: none."):
        await workflows.loaded(place, "review")


async def test_a_workflow_whose_file_holds_no_script_cannot_be_used(place: Path) -> None:
    put(place / ".columbina" / "workflows", "review", "---\nname: review\ndescription: Do.\n---\n")
    workflows = SavedWorkflows(None)

    with pytest.raises(SavedWorkflowError) as caught:
        await workflows.loaded(place, "review")
    assert str(caught.value) == (
        "The saved workflow review cannot be used: it holds no fenced block marked python, which "
        "is the script."
    )


async def test_a_script_is_saved_for_the_project_or_for_the_user(place: Path) -> None:
    home = place / "home"
    workflows = SavedWorkflows(home)

    path = await workflows.save(place, "kept", body_of("whatever"))

    assert path == place / ".columbina" / "workflows" / "kept.md"
    assert path.read_text(encoding="utf-8") == written("kept", body_of("whatever"))
    assert (await workflows.found(place)).workflows["kept"].place == "project"

    path = await workflows.save(place, "mine", body_of("mine"), home=True)

    assert path == home / "mine.md"
    assert (await workflows.found(place)).workflows["mine"].place == "home"


async def test_a_name_that_is_taken_is_written_over_only_when_asked(place: Path) -> None:
    workflows = SavedWorkflows(None)
    path = await workflows.save(place, "kept", body_of("kept", "First."))

    with pytest.raises(SaveRefused) as caught:
        await workflows.save(place, "kept", body_of("kept", "Second."))
    assert caught.value.kind == "taken"
    assert str(caught.value) == (
        f"A saved workflow kept is there already at {path}: replace it, or give another name."
    )
    assert "First." in path.read_text(encoding="utf-8")

    await workflows.save(place, "kept", body_of("kept", "Second."), replace=True)

    assert "Second." in path.read_text(encoding="utf-8")


@pytest.mark.parametrize("name", ["Kept", "con", "", "a/b", "builtin:review"])
async def test_a_name_that_is_no_name_of_a_workflow_is_refused(place: Path, name: str) -> None:
    with pytest.raises(SaveRefused) as caught:
        await SavedWorkflows(place / "home").save(place, name, body_of("kept"))
    assert caught.value.kind == "name"
    assert str(caught.value) == f"{name!r} cannot be the name of a workflow: {NAME_RULE}."
    assert not (place / ".columbina").exists()


async def test_a_place_that_does_not_allow_it_refuses_the_save(
    place: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    with pytest.raises(SaveRefused) as caught:
        await SavedWorkflows(None).save(place, "kept", body_of("kept"), home=True)
    assert caught.value.kind == "place"
    assert str(caught.value) == "This program has no directory for workflows of the user."

    project = place / "project"
    (project / ".git").mkdir(parents=True)
    (place / "elsewhere").mkdir()
    link_directory(project / ".columbina", place / "elsewhere")

    with pytest.raises(SaveRefused) as caught:
        await SavedWorkflows(None).save(project / "src", "kept", body_of("kept"))
    assert caught.value.kind == "place"
    assert "lies behind a link, and links are not followed in a project" in str(caught.value)
    assert list((place / "elsewhere").iterdir()) == []

    def fails(path: Path, content: str | bytes, *, private: bool = False) -> None:
        raise PermissionError(13, "Permission denied")

    monkeypatch.setattr(files, "replaced", fails)

    with pytest.raises(SaveRefused) as caught:
        await SavedWorkflows(place / "home").save(place, "kept", body_of("kept"), home=True)
    assert caught.value.kind == "place"
    assert (
        str(caught.value) == f"{place / 'home' / 'kept.md'} cannot be written: Permission denied."
    )


# The source of context


def stand_in(depth: int, strangers: bool) -> Agent:
    return cast(
        Agent,
        SimpleNamespace(
            session=SimpleNamespace(delegation_depth=depth),
            spec=SimpleNamespace(strangers=strangers),
        ),
    )


async def test_only_the_conversation_with_the_user_is_told_of_saved_workflows(
    harness: Harness,
) -> None:
    source = SavedWorkflows(None).source()
    agent = await harness.agent()

    assert (source.order, source.kind) == (ORDER, "replace") == (135, "replace")
    assert await source.render(stand_in(1, False)) is None
    assert await source.render(stand_in(0, True)) is None
    told = cast(str, await source.render(agent))
    assert told.startswith(INTRO + "\n- judge: A task with many good answers")
    assert len(told.splitlines()) == 1 + len(BUILT_IN)


async def test_a_conversation_that_was_told_of_saved_workflows_is_told_once_they_are_gone(
    harness: Harness,
) -> None:
    switched_on = True
    source = SavedWorkflows(None).source(lambda: switched_on)
    agent = await harness.agent()
    switched_on = False

    assert await source.render(agent) is None

    agent.session.append(UserMessageEvent(message=user("the list"), source="context/workflows"))

    assert await source.render(agent) == GONE
    switched_on = True
    assert cast(str, await source.render(agent)).startswith(INTRO)


async def test_the_plugin_tells_the_conversation_its_saved_workflows(harness: Harness) -> None:
    home = harness.cwd.parent / "saved"
    put(home, "deploy", description="Deploy the service.")
    await harness.ctx.plugin(
        columbina.workflows,
        {"home": harness.cwd.parent / "runs", "saved": home, "background": False},
    )
    agent = await harness.agent(Reply(text="Hello."))

    agent.followup("Hello.")
    await idle(agent)

    (told,) = [
        event.data.message.content[0].text
        for event in agent.session.events
        if isinstance(event.data, UserMessageEvent) and event.data.source == "context/" + SOURCE
    ]
    assert "- deploy: Deploy the service." in told
    assert "- review: Review the changes of a branch" in told


# The built-in workflows


def test_the_built_in_workflows_ship_and_each_is_read_as_it_is_written() -> None:
    found = scan(BUILT_IN_ROOT)

    assert names(found) == BUILT_IN
    assert found.invalid == ()
    for workflow in found.workflows:
        script = script_of(workflow)
        assert script.meta.name == workflow.name
        assert script.meta.description == workflow.description
        assert "Args: {" in cast(str, workflow.when_to_use)
        assert workflow.may_choose_model
        assert workflow.qualified == PREFIX + workflow.name
        # None of them uses the worktree primitives of the script.
        assert "worktree(" not in script.source
        assert "merge(" not in script.source
        assert not script.models


def answering(runner: Answers, values: dict[str, JsonValue] | Any) -> None:
    """Have each agent answer by its label: a value, or a function of the label."""

    def answer(order: AgentOrder) -> AgentResult:
        value = values(order.label) if callable(values) else values.get(order.label)
        return replace(result(), value=value)

    runner.answer = answer


async def run(
    ctx: Context, tmp_path: Path, name: str, args: JsonValue, values: Any
) -> tuple[object, Runtime]:
    runner = Answers()
    answering(runner, values)
    runtime = Runtime(ctx, tmp_path, runner=runner)
    returned = await runtime.execute(script_of(builtin(name)).source, args)
    assert runtime.failures == []
    return returned, runtime


@pytest.mark.parametrize(
    ("name", "args", "why"),
    [
        ("review", None, "give args as"),
        ("review", {"base": " "}, "give args as"),
        ("review", {"base": "main", "dimensions": "all"}, "dimensions must be a list"),
        ("review", {"base": "main", "dimensions": ["x", " "]}, "dimensions must be a list"),
        ("review", {"base": "main", "votes": True}, "votes must be a whole number"),
        ("review", {"base": "main", "votes": 0}, "votes must be a whole number"),
        ("research", {"question": 1}, "give args as"),
        ("research", {"question": "Why?", "angles": [1]}, "angles must be a list"),
        ("judge", {"task": ""}, "give args as"),
        ("judge", {"task": "Do.", "attempts": 1}, "attempts must be a whole number of 2"),
        ("judge", {"task": "Do.", "attempts": 2.0}, "attempts must be a whole number of 2"),
        ("judge", {"task": "Do.", "criteria": "good"}, "criteria must be a list"),
        ("migrate", {"old": "a"}, "give args as"),
        ("migrate", {"old": "a", "new": "b", "how": 1}, "how must be text"),
        ("migrate", {"old": "a", "new": "b", "most": False}, "most must be a whole number"),
        ("migrate", {"old": "a", "new": "b", "most": 0}, "most must be a whole number"),
    ],
)
async def test_a_built_in_workflow_says_how_its_args_are_given(
    ctx: Context, tmp_path: Path, name: str, args: JsonValue, why: str
) -> None:
    runtime = Runtime(ctx, tmp_path)

    with pytest.raises(ScriptError, match=why) as caught:
        await runtime.execute(script_of(builtin(name)).source, args)
    assert caught.value.kind == "WorkflowError"
    assert runtime.requests == []


async def test_review_keeps_what_most_skeptics_uphold_and_logs_what_its_bounds_leave_out(
    ctx: Context, tmp_path: Path
) -> None:
    dimensions: list[JsonValue] = ["correctness", *(f"d{n}" for n in range(2, 14))]

    def value(label: str) -> JsonValue:
        if label == "find:correctness":
            return {
                "findings": [
                    {"file": "a.py", "line": 1, "claim": "broken"},
                    {"file": "b.py", "line": 2, "claim": "doubtful"},
                    {"file": "a.py", "line": 1, "claim": "the same place again"},
                ]
            }
        if label.startswith("find:"):
            return None
        if label.startswith("verify:a.py"):
            return {"refuted": False, "why": "it is broken"}
        # Five of the nine skeptics refute the second finding, so it is not kept.
        return {"refuted": int(label.rsplit(":", 1)[1]) < 5, "why": "looked"}

    returned, runtime = await run(
        ctx, tmp_path, "review", {"base": " main ", "dimensions": dimensions, "votes": 10}, value
    )

    assert returned == [{"file": "a.py", "line": 1, "claim": "broken"}]
    assert len(runtime.requests) == 12 + 2 * 9
    assert runtime.requests[0].prompt.startswith("Review the diff of main..HEAD for problems of")
    for line in (
        "only the first 12 of 13 dimensions are reviewed; left out: d13",
        "10 votes were asked for; each finding gets 9 skeptics",
        "the finder of d2 gave no answer, so that dimension is not reviewed",
        "2 findings to verify",
    ):
        assert line in runtime.logs


async def test_review_verifies_at_most_sixty_findings(ctx: Context, tmp_path: Path) -> None:
    def value(label: str) -> JsonValue:
        if label == "find:x":
            return {"findings": [{"file": "a.py", "line": n, "claim": "c"} for n in range(61)]}
        return {"refuted": False, "why": "upheld"}

    returned, runtime = await run(
        ctx, tmp_path, "review", {"base": "main", "dimensions": ["x"], "votes": 1}, value
    )

    assert len(cast(list[object], returned)) == 60
    assert "only the first 60 of 61 findings are verified; the other 1 are left out" in (
        runtime.logs
    )


async def test_research_searches_until_two_rounds_find_nothing_new_and_answers_with_sources(
    ctx: Context, tmp_path: Path
) -> None:
    angles: list[JsonValue] = [f"angle {n}" for n in range(9)]

    def value(label: str) -> JsonValue:
        if label in ("search:angle 0:1", "search:angle 0:2"):
            return {"sources": [{"where": "s1", "why": "w"}, {"where": "s2", "why": "w"}]}
        if label.startswith("search:"):
            return None
        if label == "read:s1":
            return {"claims": ["it holds"], "trust": "high"}
        if label == "write":
            return "The answer."
        if label == "critic":
            return "Nothing."
        return None

    returned, runtime = await run(
        ctx, tmp_path, "research", {"question": "Why?", "angles": angles}, value
    )

    assert returned == {"answer": "The answer.", "missing": "Nothing.", "sources": ["s1"]}
    assert "only the first 8 of 9 angles are searched; left out: angle 8" in runtime.logs
    assert [line for line in runtime.logs if line.startswith("round ")] == [
        "round 1: 2 new sources",
        "round 2: 0 new sources",
        "round 3: 0 new sources",
    ]
    assert sum(order.label.startswith("search:") for order in runtime.requests) == 3 * 8


async def test_research_stops_after_six_rounds_and_reads_at_most_forty_sources(
    ctx: Context, tmp_path: Path
) -> None:
    def value(label: str) -> JsonValue:
        if label.startswith("search:"):
            # Each angle finds sources of its own in each round.
            return {"sources": [{"where": f"{label}-{n}", "why": "w"} for n in range(7)]}
        return None

    returned, runtime = await run(ctx, tmp_path, "research", {"question": "Why?"}, value)

    assert returned == {"answer": None, "missing": None, "sources": []}
    assert "the search stopped after 6 rounds although the last one still found sources" in (
        runtime.logs
    )
    assert "only the first 40 of 168 sources are read; the other 128 are left out" in runtime.logs
    assert sum(order.label.startswith("read:") for order in runtime.requests) == 40


async def test_judge_takes_the_best_scored_attempt_and_grafts_the_others_onto_it(
    ctx: Context, tmp_path: Path
) -> None:
    def value(label: str) -> JsonValue:
        kind, *rest = label.split(":")
        if kind == "attempt":
            return None if rest == ["2"] else {"answer": f"a{rest[0]}", "approach": "way"}
        if kind == "score":
            if rest == ["3", "1"]:
                return None
            return {"score": int(rest[0]), "strengths": [f"strength {rest[0]}"], "why": "w"}
        return "grafted"

    returned, runtime = await run(
        ctx, tmp_path, "judge", {"task": "Do it.", "attempts": 9, "criteria": ["short"]}, value
    )

    assert returned == {
        "answer": "grafted",
        "best": 8,
        "scores": {str(n): float(n) for n in (1, 3, 4, 5, 6, 7, 8)},
    }
    for line in (
        "9 attempts were asked for; 8 are made, one for each angle",
        "1 of 8 attempts gave no answer and are not scored",
        "1 of 21 scores were not given and count for nothing",
    ):
        assert line in runtime.logs
    graft = runtime.requests[-1]
    assert graft.label == "graft"
    assert "strength 7" in graft.prompt
    assert "strength 8" not in graft.prompt


async def test_judge_without_any_attempt_has_no_answer(ctx: Context, tmp_path: Path) -> None:
    returned, runtime = await run(ctx, tmp_path, "judge", {"task": "Do it."}, {})

    assert returned == {
        "answer": None,
        "best": None,
        "scores": {},
        "why": "no attempt gave an answer",
    }
    assert "3 of 3 attempts gave no answer and are not scored" in runtime.logs
    assert len(runtime.requests) == 3


async def test_judge_with_one_attempt_and_no_scores_returns_it_as_it_is(
    ctx: Context, tmp_path: Path
) -> None:
    values: dict[str, JsonValue] = {"attempt:1": {"answer": "a1", "approach": "way"}}

    returned, runtime = await run(ctx, tmp_path, "judge", {"task": "Do it.", "attempts": 2}, values)

    assert returned == {"answer": "a1", "best": 1, "scores": {}}
    assert "3 of 3 scores were not given and count for nothing" in runtime.logs
    assert "no judge gave a score, so the first attempt is taken as it is" in runtime.logs
    assert all(order.label != "graft" for order in runtime.requests)


async def test_judge_keeps_the_best_attempt_when_grafting_gives_nothing(
    ctx: Context, tmp_path: Path
) -> None:
    def value(label: str) -> JsonValue:
        kind, *rest = label.split(":")
        if kind == "attempt":
            return {"answer": f"a{rest[0]}", "approach": "way"}
        if kind == "score":
            return {"score": 3 - int(rest[0]), "strengths": [], "why": "w"}
        return None

    returned, runtime = await run(ctx, tmp_path, "judge", {"task": "Do it.", "attempts": 2}, value)

    assert returned == {"answer": "a1", "best": 1, "scores": {"1": 2.0, "2": 1.0}}
    assert (
        "the grafting agent gave no answer, so the best attempt is returned as it is"
        in runtime.logs
    )


async def test_migrate_changes_each_place_in_a_worktree_and_checks_it(
    ctx: Context, tmp_path: Path
) -> None:
    def value(label: str) -> JsonValue:
        if label == "find":
            return {"places": [{"file": f"f{n}.py", "what": "a call"} for n in range(1, 4)]}
        if label == "change:f1.py":
            return {"changed": True, "summary": "renamed", "worktree": "/w/1"}
        if label == "change:f2.py":
            return {"changed": False, "summary": "nothing to do", "worktree": "/w/2"}
        if label == "check:f1.py":
            return {"ok": True, "why": "fine"}
        return None

    returned, runtime = await run(
        ctx,
        tmp_path,
        "migrate",
        {"old": "old()", "new": "new()", "how": "Rename.", "most": 2},
        value,
    )

    assert returned == [{"file": "f1.py", "summary": "renamed", "worktree": "/w/1", "ok": True}]
    assert "1 places are left for a later run: only the first 2 are changed" in runtime.logs
    changes = [order for order in runtime.requests if order.label.startswith("change:")]
    assert [order.isolation for order in changes] == ["worktree", "worktree"]
    assert "Rename." in changes[0].prompt


async def test_migrate_marks_a_change_whose_check_gave_nothing_as_not_ok(
    ctx: Context, tmp_path: Path
) -> None:
    def value(label: str) -> JsonValue:
        if label == "find":
            return {"places": [{"file": "f1.py", "what": "a call"}]}
        if label == "change:f1.py":
            return {"changed": True, "summary": "renamed", "worktree": "/w/1"}
        return None

    returned, _ = await run(ctx, tmp_path, "migrate", {"old": "old()", "new": "new()"}, value)

    assert returned == [{"file": "f1.py", "summary": "renamed", "worktree": "/w/1", "ok": False}]


async def test_migrate_changes_nothing_when_the_finder_gives_nothing(
    ctx: Context, tmp_path: Path
) -> None:
    returned, runtime = await run(ctx, tmp_path, "migrate", {"old": "old()", "new": "new()"}, {})

    assert returned == []
    assert "the finder gave no answer, so no place is changed" in runtime.logs
    assert len(runtime.requests) == 1


def test_the_tests_find_the_built_in_directory_where_the_package_puts_it() -> None:
    assert Path(saved.__file__).parent / "builtin" == BUILTIN
    assert BUILTIN.is_dir()
