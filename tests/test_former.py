"""What Columbina, as the program was called before, left behind, and how it is taken up."""

import logging
import os
import subprocess
import sys
from collections.abc import Callable
from pathlib import Path
from types import ModuleType
from typing import cast

import pytest

from clavilux import former
from clavilux.feishu import store as feishu_store
from clavilux.hooks import config as hook_config
from clavilux.hooks import files as hook_files
from clavilux.kernel.compose import Change, Insert, interpolate, parse_layer
from clavilux.kernel.errors import CompositionError
from clavilux.qq import store as qq_store
from clavilux.sandbox.base import PROTECTED
from clavilux.wecom import store as wecom_store

# The variables of the environment


def test_each_variable_of_columbina_is_given_its_new_name_too() -> None:
    environ = {"COLUMBINA_MODEL": "deepseek-flash", "COLUMBINA_HOME": "/somewhere", "PATH": "x"}

    carried = former.carry_variables(environ)

    assert carried == ["CLAVILUX_MODEL", "CLAVILUX_HOME"]
    assert environ == {
        "COLUMBINA_MODEL": "deepseek-flash",
        "COLUMBINA_HOME": "/somewhere",
        "PATH": "x",
        "CLAVILUX_MODEL": "deepseek-flash",
        "CLAVILUX_HOME": "/somewhere",
    }


def test_a_new_name_that_is_set_keeps_what_it_is_set_to_even_if_it_is_nothing() -> None:
    environ = {
        "COLUMBINA_MODEL": "old",
        "CLAVILUX_MODEL": "new",
        "COLUMBINA_PROVIDER": "old",
        "CLAVILUX_PROVIDER": "",
    }

    assert former.carry_variables(environ) == []
    assert environ["CLAVILUX_MODEL"] == "new"
    assert environ["CLAVILUX_PROVIDER"] == ""


def test_only_a_name_that_begins_with_the_old_prefix_is_carried() -> None:
    environ = {"MY_COLUMBINA_X": "1", "columbina_y": "2", "COLUMBINA": "3"}

    assert former.carry_variables(environ) == []


def test_the_variables_are_carried_when_the_package_is_imported(tmp_path: Path) -> None:
    env = {
        name: value
        for name, value in os.environ.items()
        if not name.startswith(("CLAVILUX_", "COLUMBINA_"))
    }
    env["COLUMBINA_WHISPER_MODEL"] = "small"
    env["PYTHONPATH"] = str(Path(__file__).parents[1] / "src")
    shown = (
        "import os, subprocess, sys, clavilux;"
        "print(os.environ['CLAVILUX_WHISPER_MODEL']);"
        "print(subprocess.run([sys.executable, '-c', "
        "'import os; print(os.environ[\"CLAVILUX_WHISPER_MODEL\"])'], "
        "capture_output=True, text=True, check=True).stdout.strip())"
    )

    done = subprocess.run(
        [sys.executable, "-c", shown], env=env, capture_output=True, text=True, check=True
    )

    # This process reads it under the new name, and so does what it starts.
    assert done.stdout.split() == ["small", "small"]


def test_a_variable_is_named_as_it_is_now() -> None:
    assert former.variable("COLUMBINA_HOME") == "CLAVILUX_HOME"
    assert former.variable("CLAVILUX_HOME") == "CLAVILUX_HOME"
    assert former.variable("HOME") == "HOME"


def test_a_profile_of_columbina_that_names_its_variables_is_filled_in() -> None:
    env = {"CLAVILUX_HOME": "/home/u/.clavilux"}

    filled = interpolate({"root": "${COLUMBINA_HOME}/spill", "o": "${COLUMBINA_X:-y}"}, env)

    assert filled == {"root": "/home/u/.clavilux/spill", "o": "y"}
    # A variable of the old name that is set counts as it is.
    assert interpolate("${COLUMBINA_HOME}", {"COLUMBINA_HOME": "/old"}) == "/old"
    with pytest.raises(CompositionError, match="'COLUMBINA_GONE' is not set"):
        interpolate("${COLUMBINA_GONE}", env)


# The plugins that a profile names


@pytest.mark.parametrize(
    ("written", "meant"),
    [
        ("columbina.llm.adapters.openai_chat", "clavilux.llm.adapters.openai_chat"),
        ("columbina.apps.cli:plugin", "clavilux.apps.cli:plugin"),
        ("columbina", "clavilux"),
        ("columbina:plugin", "clavilux:plugin"),
        ("columbinas.thing", "columbinas.thing"),
        ("mine.columbina.thing", "mine.columbina.thing"),
        ("clavilux.apps.cli", "clavilux.apps.cli"),
    ],
)
def test_a_plugin_in_the_package_of_columbina_is_loaded_from_the_package_of_now(
    written: str, meant: str
) -> None:
    assert former.plugin(written) == meant


def test_a_layer_of_columbina_names_the_plugins_of_now() -> None:
    layer = parse_layer(
        "- insert:\n"
        "    - id: cli\n"
        "      plugin: columbina.apps.cli\n"
        "- id: llm\n"
        "  plugin: columbina.llm.adapters.openai_chat\n"
    )

    insert, change = layer.patch
    assert isinstance(insert, Insert)
    assert isinstance(change, Change)
    assert insert.insert[0].plugin == "clavilux.apps.cli"
    assert change.plugin == "clavilux.llm.adapters.openai_chat"


def test_a_plugin_that_is_no_text_is_left_to_the_check_of_the_entry() -> None:
    with pytest.raises(CompositionError):
        parse_layer("- insert:\n    - id: cli\n      plugin: 3\n")


# The folders


def test_a_folder_of_the_old_name_is_renamed_once(tmp_path: Path) -> None:
    (tmp_path / "old").mkdir()
    (tmp_path / "old" / "kept.txt").write_text("kept", encoding="utf-8")

    used = former.moved(tmp_path / "old", tmp_path / "new")

    assert used == tmp_path / "new"
    assert (tmp_path / "new" / "kept.txt").read_text(encoding="utf-8") == "kept"
    assert not (tmp_path / "old").exists()


def test_a_folder_of_the_new_name_is_used_and_the_old_one_left_alone(tmp_path: Path) -> None:
    (tmp_path / "old").mkdir()
    (tmp_path / "new").mkdir()

    assert former.moved(tmp_path / "old", tmp_path / "new") == tmp_path / "new"
    assert (tmp_path / "old").is_dir()


def test_without_either_folder_the_new_one_is_used_and_nothing_is_made(tmp_path: Path) -> None:
    assert former.moved(tmp_path / "old", tmp_path / "new") == tmp_path / "new"
    assert not (tmp_path / "new").exists()


def test_a_file_of_the_old_name_is_no_folder_and_is_not_renamed(tmp_path: Path) -> None:
    (tmp_path / "old").write_text("", encoding="utf-8")

    assert former.moved(tmp_path / "old", tmp_path / "new") == tmp_path / "new"
    assert (tmp_path / "old").is_file()


def test_a_folder_that_cannot_be_renamed_is_used_as_it_is_and_the_log_says_so(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch, caplog: pytest.LogCaptureFixture
) -> None:
    (tmp_path / "old").mkdir()

    def refused(self: Path, target: Path) -> Path:
        raise PermissionError(13, "Permission denied")

    monkeypatch.setattr(Path, "rename", refused)

    with caplog.at_level(logging.WARNING, logger="clavilux.former"):
        used = former.moved(tmp_path / "old", tmp_path / "new")

    assert used == tmp_path / "old"
    assert caplog.messages == [
        f"{tmp_path / 'old'} could not be renamed to {tmp_path / 'new'} (Permission denied), "
        f"so {tmp_path / 'old'} is used as it is for now"
    ]


def test_a_folder_that_another_process_renamed_at_the_same_moment_is_used(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    (tmp_path / "old").mkdir()

    def raced(self: Path, target: Path) -> Path:
        target.mkdir()
        raise FileExistsError(17, "File exists")

    monkeypatch.setattr(Path, "rename", raced)

    assert former.moved(tmp_path / "old", tmp_path / "new") == tmp_path / "new"


def test_the_home_of_columbina_becomes_the_home_of_now(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    monkeypatch.setattr(Path, "home", lambda: tmp_path)
    (tmp_path / ".columbina" / "sessions").mkdir(parents=True)

    assert former.home({}) == tmp_path / ".clavilux"
    assert (tmp_path / ".clavilux" / "sessions").is_dir()
    assert not (tmp_path / ".columbina").exists()


def test_a_home_that_the_environment_names_is_used_as_it_is(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    monkeypatch.setattr(Path, "home", lambda: tmp_path)
    (tmp_path / ".columbina").mkdir()
    named = tmp_path / "elsewhere" / ".columbina"

    # As COLUMBINA_HOME is once it is carried, or as the desktop names an old home it kept.
    assert former.home({"CLAVILUX_HOME": str(named)}) == named
    assert (tmp_path / ".columbina").is_dir()
    assert not (tmp_path / ".clavilux").exists()


@pytest.mark.parametrize(
    ("store", "name"), [(feishu_store, "feishu"), (wecom_store, "wecom"), (qq_store, "qq")]
)
def test_the_folders_of_the_assistants_beside_the_home_are_renamed(
    tmp_path: Path, store: ModuleType, name: str
) -> None:
    home = tmp_path / ".clavilux"
    (tmp_path / "Columbina" / name).mkdir(parents=True)
    (tmp_path / "Columbina" / "chat").mkdir()

    directory = cast("Callable[[Path, dict[str, str]], Path]", store.directory)
    found = directory(home, {})

    assert found == tmp_path / "Clavilux" / name
    assert found.is_dir()
    # The whole folder goes, with what the desktop keeps there.
    assert (tmp_path / "Clavilux" / "chat").is_dir()
    assert not (tmp_path / "Columbina").exists()


def test_the_folder_of_a_project_is_renamed_when_it_is_first_wanted(tmp_path: Path) -> None:
    (tmp_path / ".columbina" / "skills").mkdir(parents=True)

    assert former.folder(tmp_path) == ".clavilux"
    assert (tmp_path / ".clavilux" / "skills").is_dir()


def test_the_folder_of_a_project_that_cannot_be_renamed_keeps_its_old_name(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    (tmp_path / ".columbina").mkdir()

    def refused(self: Path, target: Path) -> Path:
        raise PermissionError(13, "Permission denied")

    monkeypatch.setattr(Path, "rename", refused)

    assert former.folder(tmp_path) == ".columbina"
    # The hooks of the project are read from there for this run.
    assert hook_files.file_in(tmp_path) == tmp_path / ".columbina" / "hooks.json"


def test_a_project_without_either_folder_has_the_new_one(tmp_path: Path) -> None:
    assert former.folder(tmp_path) == ".clavilux"
    assert hook_files.file_in(tmp_path) == tmp_path / ".clavilux" / "hooks.json"


def test_the_folder_of_the_old_name_is_not_written_in_workspace_write_mode() -> None:
    assert ".columbina" in PROTECTED


# The hook files that the user trusted


def test_a_hook_file_that_was_trusted_in_the_folder_of_columbina_is_trusted_once_renamed(
    tmp_path: Path,
) -> None:
    content = b'{"hooks": {}}'
    record = hook_config.trust(None, tmp_path / ".columbina" / "hooks.json", content)

    assert hook_config.trusted(record, tmp_path / ".clavilux" / "hooks.json", content)
    # What it holds still counts.
    assert not hook_config.trusted(record, tmp_path / ".clavilux" / "hooks.json", b"{}")
    # And a file elsewhere is not trusted for it.
    assert not hook_config.trusted(record, tmp_path / "other" / "hooks.json", content)


def test_a_path_is_spelled_as_it_was_before_the_rename(tmp_path: Path) -> None:
    assert former.before(tmp_path / ".clavilux" / "credentials.json") == (
        tmp_path / ".columbina" / "credentials.json"
    )
    assert former.before(tmp_path / "Clavilux" / "feishu") == tmp_path / "Columbina" / "feishu"
    assert former.before(tmp_path / "x") == tmp_path / "x"


# Paths that were written down under the folder of the old name


def test_a_path_under_a_renamed_folder_is_read_at_its_new_place(tmp_path: Path) -> None:
    (tmp_path / ".clavilux" / "worktrees" / "x").mkdir(parents=True)
    written = str(tmp_path / ".columbina" / "worktrees" / "x")

    assert former.path_now(written) == str(tmp_path / ".clavilux" / "worktrees" / "x")


def test_a_path_under_a_folder_of_the_old_name_that_is_still_there_stays(tmp_path: Path) -> None:
    (tmp_path / ".columbina" / "worktrees" / "x").mkdir(parents=True)
    (tmp_path / ".clavilux" / "worktrees" / "x").mkdir(parents=True)
    written = str(tmp_path / ".columbina" / "worktrees" / "x")

    assert former.path_now(written) == written


def test_a_path_that_is_nowhere_now_stays_as_it_was_written(tmp_path: Path) -> None:
    written = str(tmp_path / ".columbina" / "worktrees" / "gone")

    assert former.path_now(written) == written
    assert former.path_now(str(tmp_path / "x")) == str(tmp_path / "x")


def test_a_record_of_a_workflow_reads_its_worktree_at_the_new_place(tmp_path: Path) -> None:
    from clavilux.workflows.records import KeptRecord, WorktreeLine

    (tmp_path / ".clavilux" / "worktrees" / "x").mkdir(parents=True)
    old = str(tmp_path / ".columbina" / "worktrees" / "x")
    new = str(tmp_path / ".clavilux" / "worktrees" / "x")
    line = WorktreeLine(name="x", branch="columbina/x", path=old, base="b", head=None, kept=True)

    assert line.path == new
    assert line.runtime().path == new
    assert KeptRecord(name="x", branch="columbina/x", path=old, label="l", key="k").path == new
