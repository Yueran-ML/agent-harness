"""A working directory of its own for a task: a worktree of git, beside the project."""

import contextlib
import json
import os
import shutil
import stat
import subprocess
import sys
import threading
from collections.abc import Callable, Generator, Iterator, Sequence
from pathlib import Path
from types import SimpleNamespace
from typing import Any, BinaryIO, Protocol, cast

import pytest

from clavilux import worktrees
from clavilux.fs import bound
from clavilux.worktrees import PLACE, WorktreeError, listed, made, merged, named, removed
from support.git_repos import GIT, apart, git, needs_git
from support.links import link_directory, link_file, unlink_directory

pytestmark = needs_git


class GitCommand(Protocol):
    def __call__(self, git: str, where: Path, *arguments: str) -> str: ...


class CopyIgnored(Protocol):
    def __call__(
        self,
        top: Path,
        into: Path,
        paths: Sequence[str],
        *,
        limit: int | None = None,
        minimum: int = 0,
    ) -> int: ...


# Fault injection uses the implementation seams with their declared signatures.
git_command = cast("GitCommand", vars(worktrees)["_git"])
unsafe_config = cast("Callable[[str], str | None]", vars(worktrees)["_unsafe_config"])
copy_ignored = cast("CopyIgnored", vars(worktrees)["_copied"])
copy_file = cast("Callable[..., int]", vars(worktrees)["_copy_file"])
copy_free = cast("Callable[[BinaryIO, Path, int, Any], int]", vars(worktrees)["_copy_free"])
Budget = cast("Callable[[], Any]", vars(worktrees)["_Budget"])
room = cast("Callable[[Path, int, int], int]", vars(worktrees)["_room"])
copy_plan = cast(
    "Callable[[Path, Sequence[str]], dict[str, int | None]]", vars(worktrees)["_copy_plan"]
)


def rewrite_pointer(path: Path, data: bytes) -> None:
    # Git hides .git on Windows. Open the existing file, without CREATE_ALWAYS,
    # so fault injection changes its contents while preserving its attributes.
    with path.open("r+b") as file:
        file.write(data)
        file.truncate()


@pytest.fixture
def project(monkeypatch: pytest.MonkeyPatch, tmp_path: Path) -> Path:
    """A project with one commit, a file of secrets and installed packages that git passes over."""
    apart(monkeypatch, tmp_path)
    top = tmp_path / "project"
    top.mkdir()
    git(top, "init", "--quiet")
    (top / ".gitignore").write_text(".env\nnode_modules/\n", encoding="utf-8")
    (top / "README.md").write_text("Hello.\n", encoding="utf-8")
    git(top, "add", "--all")
    git(top, "commit", "--quiet", "-m", "first")
    (top / ".env").write_bytes(b"KEY=1\n")
    (top / "node_modules" / "left").mkdir(parents=True)
    (top / "node_modules" / "left" / "pad.js").write_bytes(b"pad\n")
    return top


def git_of() -> str:
    assert GIT is not None
    return GIT


# Making one


def test_a_worktree_is_made_for_a_task_with_what_the_project_lists(project: Path) -> None:
    (project / ".worktreeinclude").write_text(
        "# what the tasks need\n\n.env\nnode_modules\nREADME.md\nmissing*\n.git\n.e*\n",
        encoding="utf-8",
    )

    worktree = made(git_of(), project / "node_modules", "Fix the bug!")

    assert (worktree.name, worktree.branch) == ("fix-the-bug", "clavilux/fix-the-bug")
    assert worktree.path == project / PLACE / "fix-the-bug"
    # What git keeps is there anyway; of the rest, what the project lists is copied.
    assert worktree.copied == (".env", "node_modules")
    assert (worktree.path / ".env").read_text(encoding="utf-8") == "KEY=1\n"
    assert (worktree.path / "node_modules" / "left" / "pad.js").is_file()
    assert git(worktree.path, "branch", "--show-current") == "clavilux/fix-the-bug"
    # The project shows nothing new.
    assert git(project, "status", "--porcelain") == "?? .worktreeinclude"


def test_the_worktrees_are_not_copied_into_a_worktree(project: Path) -> None:
    made(git_of(), project, "one")
    (project / ".worktreeinclude").write_text(".clavilux/*\n.env\n", encoding="utf-8")

    two = made(git_of(), project, "two")

    assert two.copied == (".env",)
    assert not (two.path / ".clavilux").exists()


def test_git_is_told_once_to_pass_the_worktrees_over(project: Path) -> None:
    exclude = project / ".git" / "info" / "exclude"
    exclude.write_text("*.log", encoding="utf-8")

    made(git_of(), project, "one")
    made(git_of(), project, "two")

    assert exclude.read_text(encoding="utf-8") == "*.log\n/.clavilux/worktrees/\n"


def test_a_worktree_is_made_in_the_project_from_another_worktree(project: Path) -> None:
    first = made(git_of(), project, "first")

    second = made(git_of(), first.path, "second")

    assert second.path == project / PLACE / "second"
    assert [one.name for one in listed(git_of(), first.path)] == ["first", "second"]
    removed(git_of(), first.path, "second")
    assert [one.name for one in listed(git_of(), project)] == ["first"]


@pytest.mark.parametrize(
    ("task", "name"),
    [("Fix the bug!", "fix-the-bug"), ("  ..a/b..  ", "a-b"), ("x" * 50, "x" * 40)],
)
def test_a_worktree_is_named_for_its_task(task: str, name: str) -> None:
    assert named(task) == name


@pytest.mark.parametrize("task", ["", "!!!", "..."])
def test_a_task_without_letters_or_digits_names_no_worktree(task: str) -> None:
    with pytest.raises(WorktreeError, match="gives no name for a worktree"):
        named(task)


def test_a_worktree_that_is_there_is_not_made_again(project: Path) -> None:
    made(git_of(), project, "same")

    with pytest.raises(WorktreeError, match="there is a worktree same already"):
        made(git_of(), project, "Same")


def test_a_worktree_is_made_only_in_a_project_of_git(tmp_path: Path, project: Path) -> None:
    alone = tmp_path / "alone"
    alone.mkdir()
    bare = tmp_path / "bare.git"
    git(tmp_path, "init", "--quiet", "--bare", str(bare))

    with pytest.raises(WorktreeError, match="is in no repository of git"):
        made(git_of(), alone, "task")
    with pytest.raises(WorktreeError, match="is not a directory"):
        made(git_of(), tmp_path / "nowhere", "task")
    with pytest.raises(WorktreeError, match="has no working directory of its own"):
        made(git_of(), bare, "task")
    with pytest.raises(WorktreeError, match="git could not be run"):
        made(str(tmp_path / "no-git"), project, "task")


def test_a_project_without_a_commit_has_no_worktrees_made(tmp_path: Path, project: Path) -> None:
    empty = tmp_path / "empty"
    empty.mkdir()
    git(empty, "init", "--quiet")

    with pytest.raises(WorktreeError, match="git failed"):
        made(git_of(), empty, "task")


@pytest.mark.parametrize(
    ("listed_in", "said"), [(b"**a\n", "is no pattern"), (b"\xff\n", "cannot be read")]
)
def test_a_list_that_cannot_be_read_makes_no_worktree(
    project: Path, listed_in: bytes, said: str
) -> None:
    (project / ".worktreeinclude").write_bytes(listed_in)

    with pytest.raises(WorktreeError, match=said):
        made(git_of(), project, "task")

    assert listed(git_of(), project) == []


def test_a_worktree_whose_files_cannot_be_copied_is_taken_away(
    project: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    (project / ".worktreeinclude").write_text(".env\n", encoding="utf-8")

    def refused(*args: object, **more: object) -> None:
        raise OSError("the disk is full")

    monkeypatch.setattr(worktrees, "_copy_file", refused)

    with pytest.raises(WorktreeError, match=r".env could not be copied into the worktree"):
        made(git_of(), project, "task")

    assert listed(git_of(), project) == []
    assert "clavilux/task" not in git(project, "branch", "--list")


def test_git_that_cannot_be_told_to_pass_the_worktrees_over_makes_none(project: Path) -> None:
    exclude = project / ".git" / "info" / "exclude"
    exclude.unlink(missing_ok=True)
    exclude.mkdir()

    with pytest.raises(WorktreeError, match="cannot be told to pass the worktrees over"):
        made(git_of(), project, "task")


# Listing them


def test_only_the_worktrees_of_tasks_are_listed(tmp_path: Path, project: Path) -> None:
    git(project, "worktree", "add", "--quiet", "-b", "other", str(tmp_path / "other"))
    made(git_of(), project, "task")

    (one,) = listed(git_of(), project)

    assert (one.name, one.branch, one.path) == ("task", "clavilux/task", project / PLACE / "task")


# Ending them


def test_the_work_of_a_task_is_merged_into_the_project(project: Path) -> None:
    worktree = made(git_of(), project, "task")
    (worktree.path / "made.txt").write_text("made\n", encoding="utf-8")

    merged(git_of(), project, "task")

    assert (project / "made.txt").read_text(encoding="utf-8") == "made\n"
    assert git(project, "log", "-1", "--format=%s") == "The work of the task task"
    assert not worktree.path.exists()
    assert git(project, "branch", "--list", "clavilux/task") == ""


def test_work_that_conflicts_is_not_merged(project: Path) -> None:
    base = git(project, "rev-parse", "HEAD")
    (project / "README.md").write_text("Here.\n", encoding="utf-8")
    git(project, "commit", "--quiet", "-am", "here")
    worktree = made(git_of(), project, "task", base=base)
    (worktree.path / "README.md").write_text("There.\n", encoding="utf-8")

    with pytest.raises(WorktreeError, match="it conflicts with the project"):
        merged(git_of(), project, "task")

    assert (project / "README.md").read_text(encoding="utf-8") == "Here.\n"
    assert git(project, "status", "--porcelain") == ""
    assert worktree.path.exists()


def test_work_that_would_overwrite_what_the_user_changed_is_not_merged(project: Path) -> None:
    worktree = made(git_of(), project, "task")
    (worktree.path / "README.md").write_text("There.\n", encoding="utf-8")
    (project / "README.md").write_text("Mine.\n", encoding="utf-8")

    with pytest.raises(WorktreeError, match=r"was not merged: .*The worktree is still at"):
        merged(git_of(), project, "task")

    assert (project / "README.md").read_text(encoding="utf-8") == "Mine.\n"


def test_work_has_nowhere_to_go_from_a_project_on_no_branch(project: Path) -> None:
    made(git_of(), project, "task")
    git(project, "checkout", "--quiet", "--detach")

    with pytest.raises(WorktreeError, match="on no branch"):
        merged(git_of(), project, "task")


def test_a_worktree_is_taken_away_with_its_work_only_when_asked(project: Path) -> None:
    worktree = made(git_of(), project, "task")
    (worktree.path / "README.md").write_text("Changed.\n", encoding="utf-8")

    with pytest.raises(WorktreeError, match="git failed"):
        removed(git_of(), project, "task")
    removed(git_of(), project, "task", force=True)

    assert not worktree.path.exists()
    assert listed(git_of(), project) == []


def test_a_worktree_that_is_not_there_cannot_be_ended(project: Path) -> None:
    with pytest.raises(WorktreeError, match="there is no worktree none"):
        merged(git_of(), project, "none")


def test_where_git_would_be_sent_elsewhere_it_is_not(
    project: Path, monkeypatch: pytest.MonkeyPatch, tmp_path: Path
) -> None:
    monkeypatch.setenv("GIT_DIR", str(tmp_path / "elsewhere"))

    assert made(git_of(), project, "task").path.exists()
    assert worktrees.listed(git_of(), project) != []


def test_explicit_base_and_copies_belong_to_the_actual_linked_parent(
    project: Path, tmp_path: Path
) -> None:
    initial = git(project, "rev-parse", "HEAD")
    parent = tmp_path / "linked"
    git(project, "worktree", "add", "--quiet", "-b", "linked-parent", str(parent))
    (parent / "README.md").write_text("linked\n", encoding="utf-8")
    (parent / ".worktreeinclude").write_text(".env\n", encoding="utf-8")
    git(parent, "add", "--all")
    git(parent, "commit", "--quiet", "-m", "linked")
    (parent / ".env").write_bytes(b"from linked\n")
    tree = made(git_of(), parent, "child", base=initial)
    assert worktrees.common_top(parent) == project
    assert tree.path == project / PLACE / "child"
    assert git(tree.path, "rev-parse", "HEAD") == initial
    assert (tree.path / ".env").read_text(encoding="utf-8") == "from linked\n"
    assert tree.copied_bytes == len(b"from linked\n")
    (tree.path / "result").write_text("result\n", encoding="utf-8")
    merged(git_of(), project, "child")
    assert (parent / "result").read_text(encoding="utf-8") == "result\n"
    assert not (project / "result").exists()
    assert (parent / "README.md").read_text(encoding="utf-8") == "linked\n"
    assert git(project, "rev-parse", "HEAD") == initial


def metadata(tree: worktrees.Worktree) -> Path:
    pointer = (tree.path / ".git").read_text(encoding="utf-8").strip().removeprefix("gitdir: ")
    return (tree.path / pointer).resolve()


@pytest.mark.parametrize("change", ["rollback", "branch"])
def test_parent_branch_and_head_lineage_must_still_match_creation(
    project: Path, change: str
) -> None:
    earlier = git(project, "rev-parse", "HEAD")
    git(project, "commit", "--quiet", "--allow-empty", "-m", "parent base")
    tree = made(git_of(), project, "task")
    (tree.path / "result").write_text("result", encoding="utf-8")
    if change == "rollback":
        # This isolated test repository has no changed files in the empty commit.
        branch = git(project, "symbolic-ref", "HEAD")
        git(project, "update-ref", branch, earlier)
    else:
        git(project, "checkout", "--quiet", "-b", "another")
    with pytest.raises(WorktreeError, match=r"branch or HEAD.*has changed"):
        merged(git_of(), project, "task", target=project)
    assert tree.path.is_dir()
    assert not (project / "result").exists()


def test_sibling_worktrees_merge_in_sequence_after_the_parent_advances(project: Path) -> None:
    first = made(git_of(), project, "first")
    second = made(git_of(), project, "second")
    (first.path / "one").write_text("first", encoding="utf-8")
    (second.path / "two").write_text("second", encoding="utf-8")
    git(project, "commit", "--quiet", "--allow-empty", "-m", "parent progress")
    merged(git_of(), project, "first")
    merged(git_of(), project, "second")
    assert (project / "one").read_text(encoding="utf-8") == "first"
    assert (project / "two").read_text(encoding="utf-8") == "second"
    assert not first.path.exists()
    assert not second.path.exists()


def test_parent_state_is_captured_before_the_child_checkout_can_take_time(
    project: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    original = git_command

    def command(program: str, cwd: Path, *args: str) -> str:
        result = original(program, cwd, *args)
        if cwd != project and args[:1] == ("checkout",):
            git(project, "checkout", "--quiet", "-b", "user-switched")
        return result

    monkeypatch.setattr(worktrees, "_git", command)
    tree = made(git_of(), project, "task")
    (tree.path / "result").write_text("result", encoding="utf-8")
    with pytest.raises(WorktreeError, match=r"branch or HEAD.*has changed"):
        merged(git_of(), project, "task")
    assert git(project, "branch", "--show-current") == "user-switched"
    assert not (project / "result").exists()


def test_missing_parent_metadata_requires_an_explicit_real_checkout(project: Path) -> None:
    tree = made(git_of(), project, "task")
    (metadata(tree) / "clavilux-parent.json").unlink()
    (tree.path / "result").write_text("result", encoding="utf-8")
    with pytest.raises(WorktreeError, match="Select the actual checkout explicitly"):
        merged(git_of(), project, "task")
    assert tree.path.is_dir()
    merged(git_of(), project, "task", target=project)
    assert (project / "result").read_text(encoding="utf-8") == "result"


@pytest.mark.parametrize("raw", ["[]", "{}", '{"parent_top":"relative"}', "bad", '"string"'])
def test_malformed_parent_metadata_never_falls_back_to_common_root(project: Path, raw: str) -> None:
    tree = made(git_of(), project, "task")
    (metadata(tree) / "clavilux-parent.json").write_text(raw, encoding="utf-8")
    with pytest.raises(WorktreeError, match=r"parent record.*cannot be read"):
        merged(git_of(), project, "task", target=project)
    assert tree.path.is_dir()


def test_parent_record_needs_both_branch_and_head(project: Path) -> None:
    tree = made(git_of(), project, "task")
    (metadata(tree) / "clavilux-parent.json").write_text(
        json.dumps({"parent_top": str(project), "branch": 3, "head": ""}), encoding="utf-8"
    )
    with pytest.raises(WorktreeError, match="branch or commit is missing"):
        merged(git_of(), project, "task")


def test_an_explicit_target_cannot_override_a_recorded_linked_parent(
    project: Path, tmp_path: Path
) -> None:
    parent = tmp_path / "linked"
    git(project, "worktree", "add", "--quiet", "-b", "parent", str(parent))
    made(git_of(), parent, "task")
    with pytest.raises(WorktreeError, match="recorded parent checkout"):
        merged(git_of(), project, "task", target=project)


def test_an_explicit_target_cannot_name_another_repository_or_the_tree_itself(
    project: Path, tmp_path: Path
) -> None:
    tree = made(git_of(), project, "task")
    (metadata(tree) / "clavilux-parent.json").unlink()
    elsewhere = tmp_path / "elsewhere"
    elsewhere.mkdir()
    git(elsewhere, "init", "--quiet")
    git(elsewhere, "commit", "--quiet", "--allow-empty", "-m", "other")
    with pytest.raises(WorktreeError, match="this common repository"):
        merged(git_of(), project, "task", target=elsewhere)
    with pytest.raises(WorktreeError, match="worktree itself"):
        merged(git_of(), project, "task", target=tree.path)


@pytest.mark.parametrize("change", ["head", "dirty"])
def test_merge_rechecks_parent_after_committing_child(
    project: Path, monkeypatch: pytest.MonkeyPatch, change: str
) -> None:
    tree = made(git_of(), project, "task")
    (tree.path / "result").write_text("result", encoding="utf-8")
    original = worktrees.committed

    def commit(program: str, path: Path, message: str) -> str | None:
        answer = original(program, path, message)
        if change == "head":
            git(project, "commit", "--quiet", "--allow-empty", "-m", "moved")
        else:
            (project / "user-file").write_text("mine", encoding="utf-8")
        return answer

    monkeypatch.setattr(worktrees, "committed", commit)
    with pytest.raises(WorktreeError, match="changed during preparation"):
        merged(git_of(), project, "task")
    assert not (project / "result").exists()
    assert tree.path.exists()


def test_committed_and_changed_distinguish_clean_base_dirty_files_and_new_head(
    project: Path,
) -> None:
    base = git(project, "rev-parse", "HEAD")
    tree = made(git_of(), project, "task", base=base)
    assert not worktrees.changed(git_of(), tree.path, base)
    assert worktrees.committed(git_of(), tree.path, "nothing") is None
    (tree.path / "README.md").unlink()
    (tree.path / "added").write_text("added", encoding="utf-8")
    assert worktrees.changed(git_of(), tree.path, base)
    commit = worktrees.committed(git_of(), tree.path, "all changes")
    assert commit == worktrees.head(git_of(), tree.path)
    assert commit != base
    assert worktrees.changed(git_of(), tree.path, base)
    assert git(tree.path, "status", "--porcelain") == ""
    assert "README.md" not in git(tree.path, "ls-files")


def test_hooks_and_signing_are_disabled_for_every_automatic_git_command(
    project: Path, tmp_path: Path
) -> None:
    hooks = tmp_path / "hooks"
    hooks.mkdir()
    marker = tmp_path / "hook-ran"
    for name in ("pre-commit", "post-commit", "post-checkout", "post-merge", "pre-merge-commit"):
        script = hooks / name
        script.write_text(
            f'#!/bin/sh\necho ran >> "{marker.as_posix()}"\nexit 1\n', encoding="utf-8"
        )
        script.chmod(script.stat().st_mode | stat.S_IXUSR)
    git(project, "config", "core.hooksPath", str(hooks))
    git(project, "config", "commit.gpgSign", "true")
    git(project, "config", "merge.verifySignatures", "true")
    tree = made(git_of(), project, "task")
    (tree.path / "new").write_text("new", encoding="utf-8")
    assert worktrees.committed(git_of(), tree.path, "automatic") is not None
    merged(git_of(), project, "task")
    unused = made(git_of(), project, "unused")
    removed(git_of(), project, "unused")
    assert not unused.path.exists()
    assert not marker.exists()
    assert (project / "new").is_file()


@pytest.mark.parametrize(
    "setting",
    [
        "filter.mine.clean",
        "filter.mine.smudge",
        "filter.mine.process",
        "merge.mine.driver",
        "diff.mine.command",
        "diff.mine.textconv",
        "diff.external",
        "core.fsmonitor",
        "gpg.program",
        "gpg.ssh.program",
    ],
)
def test_configured_host_programs_are_refused_before_any_checkout(
    project: Path, tmp_path: Path, setting: str
) -> None:
    marker = tmp_path / "external-ran"
    git(project, "config", setting, f"echo executed > {marker.as_posix()}")
    with pytest.raises(WorktreeError, match=f"refuse {setting}"):
        made(git_of(), project, "task")
    assert not (project / PLACE / "task").exists()
    assert not marker.exists()


def test_git_config_environment_cannot_override_program_owned_options(
    project: Path, monkeypatch: pytest.MonkeyPatch, tmp_path: Path
) -> None:
    monkeypatch.setenv("GIT_CONFIG_COUNT", "1")
    monkeypatch.setenv("GIT_CONFIG_KEY_0", "filter.mine.clean")
    monkeypatch.setenv("GIT_CONFIG_VALUE_0", "must-not-run")
    monkeypatch.setenv("GIT_CONFIG_PARAMETERS", "'core.hooksPath=hostile'")
    monkeypatch.setenv("GIT_WORK_TREE", str(tmp_path / "other"))
    monkeypatch.setenv("GIT_INDEX_FILE", str(tmp_path / "other-index"))
    monkeypatch.setenv("GIT_COMMON_DIR", str(tmp_path / "other-common"))
    assert made(git_of(), project, "task").path.is_dir()
    assert not (tmp_path / "other-index").exists()


def test_git_config_environment_cannot_hide_repository_programs(
    project: Path, monkeypatch: pytest.MonkeyPatch, tmp_path: Path
) -> None:
    empty = tmp_path / "empty-config"
    empty.write_text("", encoding="utf-8")
    git(project, "config", "filter.unsafe.smudge", "must-not-run")
    monkeypatch.setenv("GIT_CONFIG", str(empty))
    with pytest.raises(WorktreeError, match=r"refuse filter.unsafe.smudge"):
        made(git_of(), project, "task")


def test_new_branch_conditional_filters_are_checked_before_checkout(
    project: Path, tmp_path: Path
) -> None:
    (project / ".gitattributes").write_text("*.md filter=bomb\n", encoding="utf-8")
    git(project, "add", ".gitattributes")
    git(project, "commit", "--quiet", "-m", "attributes")
    marker = tmp_path / "filter-ran"
    settings = tmp_path / "branch-config"
    settings.write_text(
        f'[filter "bomb"]\n smudge = "echo ran > \\"{marker.as_posix()}\\""\n',
        encoding="utf-8",
    )
    git(project, "config", "includeIf.onbranch:clavilux/*.path", str(settings))
    with pytest.raises(WorktreeError, match=r"refuse filter.bomb.smudge"):
        made(git_of(), project, "task")
    assert not marker.exists()
    assert not (project / PLACE / "task").exists()


def test_bad_or_unreadable_git_configuration_is_actionable(project: Path) -> None:
    (project / ".git" / "config").write_text("[broken", encoding="utf-8")
    with pytest.raises(WorktreeError, match="configuration cannot be inspected"):
        made(git_of(), project, "task")


def test_timed_out_git_is_reported_without_a_partial_result(
    project: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    def expired(*args: object, **kwargs: object) -> None:
        raise subprocess.TimeoutExpired("git", 60)

    monkeypatch.setattr(subprocess, "run", expired)
    with pytest.raises(WorktreeError, match="git could not be run"):
        made(git_of(), project, "task")


def test_builtin_and_empty_git_settings_do_not_count_as_external_commands() -> None:
    assert unsafe_config("core.fsmonitor\nfalse\0user.name\nTest\0filter.x.clean\n\0") is None
    assert unsafe_config("Core.FsMonitor\nTRUE\0") is None


def test_registered_worktree_and_subdirectories_are_revalidated_on_every_access(
    project: Path,
) -> None:
    tree = made(git_of(), project, "task")
    (tree.path / "sub").mkdir()
    assert worktrees.registered(tree.path)
    assert worktrees.registered_root(tree.path / "sub") == tree.path
    marker = tree.path / ".git"
    original = marker.read_bytes()
    marker.unlink()
    marker.write_bytes(b"gitdir: nowhere\n")
    assert not worktrees.registered(tree.path)
    marker.write_bytes(original)
    assert worktrees.registered(tree.path)
    back = metadata(tree) / "gitdir"
    back.write_text(str(project / ".git"), encoding="utf-8")
    assert not worktrees.registered(tree.path)


@pytest.mark.parametrize("pointer", [b"", b"gitdir: a\nsecond\n", b"bad\n", b"\xff", b"x" * 8193])
def test_invalid_git_registration_is_not_a_sandbox_exception(project: Path, pointer: bytes) -> None:
    tree = made(git_of(), project, "task")
    rewrite_pointer(tree.path / ".git", pointer)
    assert not worktrees.registered(tree.path)


def test_unregistered_shape_and_directory_pointer_are_refused(project: Path) -> None:
    fake = project / PLACE / "fake"
    fake.mkdir(parents=True)
    assert not worktrees.registered(fake)
    (fake / ".git").mkdir()
    assert not worktrees.registered(fake)
    assert not worktrees.registered(project)


def test_registration_needs_a_direct_admin_child_and_exact_back_pointer(project: Path) -> None:
    tree = made(git_of(), project, "task")
    admin = metadata(tree)
    extra = admin / "nested"
    extra.mkdir()
    (extra / "gitdir").write_text(str(tree.path / ".git"), encoding="utf-8")
    rewrite_pointer(tree.path / ".git", f"gitdir: {extra}\n".encode())
    assert not worktrees.registered(tree.path)


def test_relative_registration_and_back_pointer_are_valid(project: Path) -> None:
    tree = made(git_of(), project, "task")
    admin = metadata(tree)
    rewrite_pointer(tree.path / ".git", f"gitdir: {os.path.relpath(admin, tree.path)}\n".encode())
    (admin / "gitdir").write_text(os.path.relpath(tree.path / ".git", admin), encoding="utf-8")
    assert worktrees.registered(tree.path)


def test_link_on_the_way_to_a_worktree_or_its_admin_directory_is_refused(
    project: Path, tmp_path: Path
) -> None:
    tree = made(git_of(), project, "task")
    link = tmp_path / "project-link"
    link_directory(link, project)
    assert not worktrees.registered(link / PLACE / "task")
    admin = metadata(tree)
    original = admin.with_name(admin.name + "-original")
    admin.rename(original)
    link_directory(admin, original)
    try:
        assert not worktrees.registered(tree.path)
    finally:
        unlink_directory(admin)
        original.rename(admin)


def test_a_linked_git_pointer_file_cannot_grant_registration(project: Path, tmp_path: Path) -> None:
    tree = made(git_of(), project, "task")
    marker = tree.path / ".git"
    saved = tmp_path / "pointer"
    marker.rename(saved)
    link_file(marker, saved)
    assert not worktrees.registered(tree.path)


def test_common_root_metadata_has_a_no_git_fallback_and_refuses_malformed_pointers(
    project: Path, tmp_path: Path
) -> None:
    alone = tmp_path / "alone"
    alone.mkdir()
    assert worktrees.common_top(alone) == alone
    assert worktrees.common_top(project / "node_modules") == project
    tree = made(git_of(), project, "task")
    admin = metadata(tree)
    (admin / "commondir").write_text(str(tmp_path), encoding="utf-8")
    with pytest.raises(WorktreeError, match="common repository working root"):
        worktrees.common_top(tree.path)
    rewrite_pointer(tree.path / ".git", b"not a pointer")
    with pytest.raises(WorktreeError, match="not a Git worktree pointer"):
        worktrees.common_top(tree.path)


def test_unlinked_removes_directory_links_without_touching_their_targets(tmp_path: Path) -> None:
    root = tmp_path / "root"
    (root / "sub").mkdir(parents=True)
    outside = tmp_path / "outside"
    outside.mkdir()
    (outside / "keep").write_text("outside", encoding="utf-8")
    (root / "ordinary").write_text("inside", encoding="utf-8")
    link_directory(root / "sub" / "linked", outside)
    assert worktrees.unlinked(root) == ["sub/linked"]
    assert (outside / "keep").read_text(encoding="utf-8") == "outside"
    assert (root / "ordinary").read_text(encoding="utf-8") == "inside"
    assert worktrees.unlinked(root) == []


def test_unlinked_removes_file_and_dangling_links_without_touching_targets(tmp_path: Path) -> None:
    root = tmp_path / "root"
    root.mkdir()
    outside = tmp_path / "outside"
    outside.write_text("outside", encoding="utf-8")
    link_file(root / "file", outside)
    link_file(root / "dangling", tmp_path / "missing")
    assert worktrees.unlinked(root) == ["dangling", "file"]
    assert outside.read_text(encoding="utf-8") == "outside"


def test_unlinked_refuses_a_link_in_its_parent_and_reports_io_errors(tmp_path: Path) -> None:
    original = tmp_path / "original"
    (original / "child").mkdir(parents=True)
    alias = tmp_path / "alias"
    link_directory(alias, original)
    with pytest.raises(WorktreeError, match="link on the way"):
        worktrees.unlinked(alias / "child")
    with pytest.raises(WorktreeError, match="could not be removed"):
        worktrees.unlinked(tmp_path / "missing")


@pytest.mark.skipif(sys.platform != "win32", reason="Windows reparse tags")
def test_unknown_reparse_tags_are_never_traversed(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    root = tmp_path / "root"
    root.mkdir()
    target = root / "unknown"
    target.mkdir()
    (target / "keep").write_text("must stay", encoding="utf-8")
    original = Path.lstat

    def status(path: Path) -> os.stat_result:
        if path == target:
            return cast(
                os.stat_result,
                SimpleNamespace(
                    st_mode=stat.S_IFDIR,
                    st_file_attributes=stat.FILE_ATTRIBUTE_REPARSE_POINT
                    | stat.FILE_ATTRIBUTE_DIRECTORY,
                    st_reparse_tag=0x80000000,
                ),
            )
        return original(path)

    monkeypatch.setattr(Path, "lstat", status)
    with pytest.raises(WorktreeError, match="unknown reparse tag"):
        worktrees.unlinked(root)
    assert (target / "keep").read_text(encoding="utf-8") == "must stay"


@pytest.mark.parametrize("after_status", [1, 2])
def test_link_cleanup_refuses_a_directory_replaced_after_its_status(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch, after_status: int
) -> None:
    root, outside, destination = (tmp_path / name for name in ("root", "outside", "destination"))
    sub = root / "sub"
    sub.mkdir(parents=True)
    outside.mkdir()
    destination.mkdir()
    link_directory(outside / "valuable", destination)
    injected = False
    statuses = 0

    def swap() -> None:
        nonlocal injected
        if not injected:
            injected = True
            sub.rename(tmp_path / "original-sub")
            link_directory(sub, outside)

    original_status = bound.Directory.status
    original_iterdir = Path.iterdir

    def status(directory: bound.Directory, name: str) -> os.stat_result:
        nonlocal statuses
        found = original_status(directory, name)
        if directory.path / name == sub:
            statuses += 1
            if statuses == after_status:
                swap()
        return found

    def entries(path: Path) -> Iterator[Path]:
        # This seam also triggers the old path-based walk after its lstat.
        if path == sub:
            swap()
        return original_iterdir(path)

    monkeypatch.setattr(bound.Directory, "status", status)
    monkeypatch.setattr(Path, "iterdir", entries)
    with pytest.raises(WorktreeError, match="could not be removed"):
        worktrees.unlinked(root)
    assert injected
    assert os.path.lexists(outside / "valuable")


@pytest.mark.parametrize("ancestor", [False, True])
def test_link_cleanup_keeps_its_directory_through_the_removal(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch, ancestor: bool
) -> None:
    root = tmp_path / "root"
    sub = root / "sub"
    sub.mkdir(parents=True)
    destination = tmp_path / "destination"
    destination.mkdir()
    link_directory(sub / "valuable", destination)
    outside = tmp_path / "outside"
    other = outside / "sub" if ancestor else outside
    other.mkdir(parents=True)
    link_directory(other / "valuable", destination)
    moving = root if ancestor else sub
    injected = False
    blocked = False

    def swap() -> None:
        nonlocal injected, blocked
        if injected:
            return
        injected = True
        try:
            moving.rename(tmp_path / "original")
        except PermissionError:
            blocked = True
        else:
            link_directory(moving, outside)

    original_names = bound.Directory.names
    original_iterdir = Path.iterdir

    def names(directory: bound.Directory) -> tuple[str, ...]:
        found = original_names(directory)
        if directory.path == sub:
            swap()
        return found

    def entries(path: Path) -> Iterator[Path]:
        found = tuple(original_iterdir(path))
        if path == sub:
            swap()
        return iter(found)

    monkeypatch.setattr(bound.Directory, "names", names)
    monkeypatch.setattr(Path, "iterdir", entries)
    assert worktrees.unlinked(root) == ["sub/valuable"]
    assert injected
    assert blocked == (sys.platform == "win32")
    assert os.path.lexists(other / "valuable")


def test_copy_refuses_a_target_parent_replaced_after_the_source_opened(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    source, target, outside = (tmp_path / name for name in ("source", "target", "outside"))
    (source / "sub").mkdir(parents=True)
    (target / "sub").mkdir(parents=True)
    outside.mkdir()
    payload = source / "sub" / "payload"
    payload.write_bytes(b"copied")
    (outside / "payload").write_bytes(b"untouched")
    original = bound.open_for_reading
    injected = False

    def opened(path: Path) -> tuple[BinaryIO, os.stat_result]:
        nonlocal injected
        file, status = original(path)
        if path == payload:
            injected = True
            (target / "sub").rename(tmp_path / "original-target")
            link_directory(target / "sub", outside)
        return file, status

    monkeypatch.setattr(bound, "open_for_reading", opened)
    with pytest.raises(WorktreeError, match="could not be copied"):
        copy_ignored(source, target, ["sub/payload"])
    assert injected
    assert (outside / "payload").read_bytes() == b"untouched"
    assert sorted(path.name for path in outside.iterdir()) == ["payload"]


def test_copy_holds_its_target_directory_until_metadata_and_publication_finish(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    source, target, outside = (tmp_path / name for name in ("source", "target", "outside"))
    source.mkdir()
    target.mkdir()
    outside.mkdir()
    payload = source / "payload"
    payload.write_bytes(b"copied")
    (outside / "payload").write_bytes(b"untouched")
    original = copy_free
    injected = False
    blocked = False

    def space(output: BinaryIO, path: Path, needed: int, budget: object) -> int:
        nonlocal injected, blocked
        found = original(output, path, needed, budget)
        if path == target and not injected:
            injected = True
            try:
                target.rename(tmp_path / "original-target")
            except PermissionError:
                blocked = True
            else:
                link_directory(target, outside)
        return found

    monkeypatch.setattr(worktrees, "_copy_free", space)
    assert copy_ignored(source, target, ["payload"]) == len(b"copied")
    assert injected
    assert blocked == (sys.platform == "win32")
    assert (outside / "payload").read_bytes() == b"untouched"
    written = target if blocked else tmp_path / "original-target"
    assert (written / "payload").read_bytes() == b"copied"


def test_a_copy_that_exceeds_its_live_limit_preserves_an_existing_target(tmp_path: Path) -> None:
    source, target = tmp_path / "source", tmp_path / "target"
    source.write_bytes(b"x" * (2 * 1024 * 1024))
    target.write_bytes(b"original")
    with pytest.raises(WorktreeError, match="remaining"):
        copy_file(source, target, 1024 * 1024, 0)
    assert target.read_bytes() == b"original"
    assert sorted(path.name for path in tmp_path.iterdir()) == ["source", "target"]


def test_force_removal_unlinks_junctions_before_removing_the_tree(
    project: Path, tmp_path: Path
) -> None:
    tree = made(git_of(), project, "task")
    target = tmp_path / "keep"
    target.mkdir()
    (target / "data").write_text("precious", encoding="utf-8")
    link_directory(tree.path / "linked", target)
    removed(git_of(), project, "task", force=True)
    assert (target / "data").read_text(encoding="utf-8") == "precious"


def test_removal_leaves_targets_of_links_created_after_the_cleanup(
    project: Path, tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    tree = made(git_of(), project, "task")
    outside = tmp_path / "outside"
    outside.mkdir()
    sentinel = outside / "precious"
    sentinel.write_bytes(b"must survive Git removal")
    original = git_command
    original_names = bound.Directory.names
    injected = False

    def command(program: str, cwd: Path, *args: str) -> str:
        assert args[:2] != ("worktree", "remove"), "Git must never recursively delete this tree"
        return original(program, cwd, *args)

    def late_link(directory: bound.Directory) -> tuple[str, ...]:
        nonlocal injected
        names = original_names(directory)
        if directory.path == tree.path and not injected:
            injected = True
            link_directory(tree.path / "late-link", outside)
        return names

    monkeypatch.setattr(worktrees, "_git", command)
    monkeypatch.setattr(bound.Directory, "names", late_link)
    with pytest.raises(WorktreeError, match="could not be removed"):
        removed(git_of(), project, "task", force=True)
    assert injected
    assert sentinel.read_bytes() == b"must survive Git removal"
    assert worktrees.registered(tree.path)
    monkeypatch.setattr(bound.Directory, "names", original_names)
    removed(git_of(), project, "task", force=True)
    assert sentinel.read_bytes() == b"must survive Git removal"
    assert not tree.path.exists()


def test_removal_revalidates_registration(project: Path) -> None:
    tree = made(git_of(), project, "task")
    rewrite_pointer(tree.path / ".git", b"gitdir: nowhere\n")
    with pytest.raises(WorktreeError, match="no longer has its Git registration"):
        removed(git_of(), project, "task", force=True)
    assert tree.path.is_dir()


def test_copy_preflight_counts_each_file_once_and_globs_do_not_enter_links(project: Path) -> None:
    (project / ".worktreeinclude").write_text(
        "node_modules/**\nnode_modules/left/pad.js\nnode_modules/*/*.js\n", encoding="utf-8"
    )
    assert worktrees.copy_size(git_of(), project) == 4
    tree = made(git_of(), project, "task", max_copied_bytes=4)
    assert tree.copied_bytes == 4
    assert (tree.path / "node_modules" / "left" / "pad.js").read_bytes() == b"pad\n"


@pytest.mark.parametrize("pattern", ["../outside", "/absolute", "a//b", "./a", "a/**b", "a/"])
def test_copy_patterns_cannot_escape_or_name_ambiguous_paths(project: Path, pattern: str) -> None:
    (project / ".worktreeinclude").write_text(pattern, encoding="utf-8")
    with pytest.raises(WorktreeError, match="is no pattern"):
        made(git_of(), project, "task")


GIB = 1024**3

ON_MACOS = pytest.mark.skipif(sys.platform != "darwin", reason="only macOS purges space for files")


def purgeable(monkeypatch: pytest.MonkeyPatch, important: int | None) -> list[Path]:
    """Have macOS say how many bytes a volume has for files of the user, and list where it is asked.

    ``None`` stands for a volume of which macOS says nothing. Elsewhere nobody asks.
    """
    asked: list[Path] = []

    def reading(directory: Path) -> int | None:
        asked.append(directory)
        return important

    monkeypatch.setattr(worktrees, "_important", reading, raising=False)
    return asked


def counted_free(monkeypatch: pytest.MonkeyPatch, free: int) -> None:
    """Have ``statvfs`` count ``free`` bytes on every volume, before a copy and while it goes on."""

    def usage(path: Path) -> SimpleNamespace:
        return SimpleNamespace(free=free)

    def status(descriptor: int) -> SimpleNamespace:
        return SimpleNamespace(f_bavail=free, f_frsize=1)

    monkeypatch.setattr(shutil, "disk_usage", usage)
    monkeypatch.setattr(os, "fstatvfs", status, raising=False)


def planned_as(monkeypatch: pytest.MonkeyPatch, size: int) -> None:
    """Have each file that is to be copied planned as ``size`` bytes, which no test has to write."""

    def plan(top: Path, paths: Sequence[str]) -> dict[str, int | None]:
        return {
            relative: None if found is None else size
            for relative, found in copy_plan(top, paths).items()
        }

    monkeypatch.setattr(worktrees, "_copy_plan", plan)


def test_copy_limits_and_free_space_are_checked_before_creation(
    project: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    (project / ".worktreeinclude").write_text(".env\n", encoding="utf-8")
    with pytest.raises(WorktreeError, match="need 6 bytes; only 5 remain"):
        made(git_of(), project, "large", max_copied_bytes=5)

    def space(path: Path) -> SimpleNamespace:
        return SimpleNamespace(free=9)

    monkeypatch.setattr(shutil, "disk_usage", space)
    purgeable(monkeypatch, None)
    with pytest.raises(WorktreeError, match="must leave 4"):
        made(git_of(), project, "full", min_free_bytes=4)
    assert listed(git_of(), project) == []


def test_checkout_growth_is_checked_before_copying_and_is_cleaned_up(
    project: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    def space(path: Path) -> SimpleNamespace:
        return SimpleNamespace(free=100 if path == project else 3)

    monkeypatch.setattr(shutil, "disk_usage", space)
    purgeable(monkeypatch, None)
    with pytest.raises(WorktreeError, match="too little space"):
        made(git_of(), project, "task", min_free_bytes=4)
    assert listed(git_of(), project) == []


def test_file_growth_during_copy_never_spends_more_than_reserved(
    project: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    (project / ".worktreeinclude").write_text(".env\n", encoding="utf-8")
    original = copy_file

    def growing(
        source: Path, target: Path, remaining: int | None, minimum: int, budget: object
    ) -> int:
        source.write_bytes(b"more than six bytes")
        return original(source, target, remaining, minimum, budget)

    monkeypatch.setattr(worktrees, "_copy_file", growing)
    with pytest.raises(WorktreeError, match="exceeds the remaining 6 bytes"):
        made(git_of(), project, "task", max_copied_bytes=6)
    assert listed(git_of(), project) == []


def test_free_space_is_checked_for_each_copy_chunk(
    project: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    (project / ".worktreeinclude").write_text(".env\n", encoding="utf-8")

    def space(path: Path) -> SimpleNamespace:
        return SimpleNamespace(free=100)

    def while_copying(output: BinaryIO, directory: Path, needed: int, budget: object) -> int:
        return 9

    monkeypatch.setattr(shutil, "disk_usage", space)
    monkeypatch.setattr(worktrees, "_copy_free", while_copying)
    with pytest.raises(WorktreeError, match="fewer than 4 free bytes"):
        made(git_of(), project, "task", min_free_bytes=4)
    assert listed(git_of(), project) == []


@ON_MACOS
def test_on_macos_the_space_that_the_system_would_purge_is_free_for_copies(
    project: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    (project / ".worktreeinclude").write_text(".env\n", encoding="utf-8")
    planned_as(monkeypatch, 10 * GIB)
    counted_free(monkeypatch, GIB)
    asked = purgeable(monkeypatch, 30 * GIB)

    tree = made(git_of(), project, "task", min_free_bytes=2 * GIB)

    assert (tree.path / ".env").read_bytes() == b"KEY=1\n"
    # Before the checkout, after it, and before the one piece of the copy, where it is written.
    assert len(asked) == 3
    assert asked[0].samefile(project)
    assert asked[1].samefile(tree.path)
    assert asked[2].samefile(tree.path)


@ON_MACOS
@pytest.mark.parametrize(
    ("before", "after", "refused"),
    [
        pytest.param(GIB, GIB, "has 1073741824 free bytes; copies need", id="before"),
        pytest.param(100 * GIB, GIB, "too little space", id="after the checkout"),
        pytest.param(100 * GIB, 100 * GIB, "would leave fewer than", id="while copying"),
    ],
)
def test_on_macos_copies_are_refused_as_before_where_the_system_does_not_say_what_it_purges(
    project: Path, monkeypatch: pytest.MonkeyPatch, before: int, after: int, refused: str
) -> None:
    (project / ".worktreeinclude").write_text(".env\n", encoding="utf-8")
    planned_as(monkeypatch, 10 * GIB)
    counted_free(monkeypatch, GIB)
    told = iter((before, after))

    def usage(path: Path) -> SimpleNamespace:
        return SimpleNamespace(free=next(told))

    monkeypatch.setattr(shutil, "disk_usage", usage)
    asked = purgeable(monkeypatch, None)

    with pytest.raises(WorktreeError, match=refused):
        made(git_of(), project, "task", min_free_bytes=2 * GIB)

    assert len(asked) == 1
    assert listed(git_of(), project) == []


@ON_MACOS
def test_on_macos_the_system_is_asked_where_statvfs_has_the_copies_but_not_what_they_leave(
    project: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    (project / ".worktreeinclude").write_text(".env\n", encoding="utf-8")
    planned_as(monkeypatch, 10 * GIB)
    # Enough for the copies, one byte short of what they must leave free besides.
    counted_free(monkeypatch, 12 * GIB - 1)
    asked = purgeable(monkeypatch, 30 * GIB)

    tree = made(git_of(), project, "task", min_free_bytes=2 * GIB)

    assert (tree.path / ".env").read_bytes() == b"KEY=1\n"
    # Before the checkout and after it. The piece of the copy is 6 bytes, and statvfs has room.
    assert len(asked) == 2


@ON_MACOS
def test_on_macos_the_system_is_asked_where_statvfs_has_the_minimum_but_not_the_piece_too(
    project: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    (project / ".worktreeinclude").write_text(".env\n", encoding="utf-8")

    def usage(path: Path) -> SimpleNamespace:
        return SimpleNamespace(free=100 * GIB)

    def status(descriptor: int) -> SimpleNamespace:
        # The piece of 6 bytes would leave one byte less than the minimum.
        return SimpleNamespace(f_bavail=2 * GIB + 5, f_frsize=1)

    monkeypatch.setattr(shutil, "disk_usage", usage)
    monkeypatch.setattr(os, "fstatvfs", status)
    asked = purgeable(monkeypatch, 30 * GIB)

    tree = made(git_of(), project, "task", min_free_bytes=2 * GIB)

    assert (tree.path / ".env").read_bytes() == b"KEY=1\n"
    assert len(asked) == 1
    assert asked[0].samefile(tree.path)


MIB = 1024 * 1024


@ON_MACOS
@pytest.mark.parametrize(
    ("important", "times"),
    [
        pytest.param(10 * MIB, 1, id="once for all"),
        pytest.param(5 * MIB // 2, 2, id="again once spent"),
    ],
)
def test_on_macos_the_room_that_the_system_said_is_asked_again_only_once_it_is_spent(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch, important: int, times: int
) -> None:
    source, target = tmp_path / "source", tmp_path / "target"
    source.mkdir()
    target.mkdir()
    # Four pieces in all: two of a mebibyte in each file, and one of a byte in the second.
    (source / "a").write_bytes(b"a" * 2 * MIB)
    (source / "b").write_bytes(b"b" * (MIB + 1))
    counted_free(monkeypatch, 0)
    asked = purgeable(monkeypatch, important)

    assert copy_ignored(source, target, ["a", "b"]) == 3 * MIB + 1

    assert len(asked) == times
    assert (target / "b").read_bytes() == b"b" * (MIB + 1)


@pytest.mark.skipif(sys.platform == "darwin", reason="macOS counts the space that it would purge")
def test_elsewhere_copies_go_by_what_the_disk_counts_and_nothing_else_is_asked(
    project: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    (project / ".worktreeinclude").write_text(".env\n", encoding="utf-8")
    planned_as(monkeypatch, 10 * GIB)
    counted_free(monkeypatch, GIB)
    asked = purgeable(monkeypatch, 30 * GIB)

    with pytest.raises(WorktreeError, match="must leave 2147483648"):
        made(git_of(), project, "task", min_free_bytes=2 * GIB)

    assert asked == []


@pytest.mark.parametrize(
    ("platform", "free", "important", "found", "asked"),
    [
        pytest.param("darwin", GIB, 30 * GIB, 30 * GIB, 1, id="macos, short"),
        pytest.param("darwin", GIB, None, GIB, 1, id="macos, unsaid"),
        pytest.param("darwin", GIB, GIB // 2, GIB, 1, id="macos, less"),
        pytest.param("darwin", 20 * GIB, 30 * GIB, 20 * GIB, 0, id="macos, enough"),
        pytest.param("linux", GIB, 30 * GIB, GIB, 0, id="linux"),
        pytest.param("win32", GIB, 30 * GIB, GIB, 0, id="windows"),
    ],
)
def test_the_room_for_copies_counts_what_macos_purges_only_where_statvfs_falls_short(
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
    platform: str,
    free: int,
    important: int | None,
    found: int,
    asked: int,
) -> None:
    reading = purgeable(monkeypatch, important)
    monkeypatch.setattr(sys, "platform", platform)

    assert room(tmp_path, free, 12 * GIB) == found
    assert reading == [tmp_path] * asked


@ON_MACOS
def test_on_macos_a_piece_of_a_copy_asks_the_volume_where_its_file_is_now(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    counted_free(monkeypatch, GIB)
    asked = purgeable(monkeypatch, 30 * GIB)
    directory, moved = tmp_path / "copies", tmp_path / "moved"
    directory.mkdir()

    with (directory / "piece").open("wb") as output:
        kept = Budget()
        enough = copy_free(output, directory, GIB, kept)
        directory.rename(moved)
        short = copy_free(output, directory, 2 * GIB, kept)

    assert (enough, short) == (GIB, 30 * GIB)
    assert len(asked) == 1
    assert asked[0].samefile(moved)


@ON_MACOS
def test_on_this_mac_the_system_says_how_much_room_a_volume_has_for_files_of_the_user(
    tmp_path: Path,
) -> None:
    important = cast("Callable[[Path], int | None]", vars(worktrees)["_important"])

    found = important(tmp_path)

    assert found is not None
    assert 0 <= found <= shutil.disk_usage(tmp_path).total
    assert important(tmp_path / "missing") is None


class Answering:
    """CoreFoundation of this Mac, of which one function answers as it is told.

    What is released is listed, by its address.
    """

    def __init__(self, real: Any, function: str | None, answer: object) -> None:
        self._real = real
        self._function = function
        self._answer = answer
        self.released: list[int] = []

    def __getattr__(self, name: str) -> Any:
        return self._answering if name == self._function else getattr(self._real, name)

    def _answering(self, *arguments: object) -> object:
        return self._answer

    def CFRelease(self, reference: Any) -> None:  # noqa: N802
        self.released.append(getattr(reference, "value", reference))
        self._real.CFRelease(reference)


@ON_MACOS
@pytest.mark.parametrize(
    ("function", "answer", "where", "read", "released"),
    [
        pytest.param(None, None, "", True, 2, id="read"),
        pytest.param(None, None, "missing", False, 1, id="no volume"),
        pytest.param(
            "CFURLCreateFromFileSystemRepresentation", None, "", False, 0, id="no address"
        ),
        pytest.param("CFNumberGetTypeID", 0, "", False, 2, id="no number"),
        pytest.param("CFNumberGetValue", 0, "", False, 2, id="no value"),
    ],
)
def test_on_this_mac_what_the_system_hands_out_for_the_room_of_a_volume_is_released_once(
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
    function: str | None,
    answer: object,
    where: str,
    read: bool,
    released: int,
) -> None:
    important = cast("Callable[[Path], int | None]", vars(worktrees)["_important"])
    foundation = Answering(vars(worktrees)["_foundation"], function, answer)
    monkeypatch.setattr(worktrees, "_foundation", foundation)

    found = important(tmp_path / where)

    assert (found is not None) == read
    # The address of the volume and the number are released, each once, and nothing that is none.
    assert len(set(foundation.released)) == len(foundation.released) == released
    assert all(foundation.released)


def test_elsewhere_a_piece_of_a_copy_goes_by_what_statvfs_counts(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    counted_free(monkeypatch, GIB)
    asked = purgeable(monkeypatch, 30 * GIB)
    monkeypatch.setattr(sys, "platform", "linux")

    with (tmp_path / "piece").open("wb") as output:
        found = copy_free(output, tmp_path, 2 * GIB, Budget())

    assert found == GIB
    assert asked == []


def test_ignored_directory_links_are_not_copied_or_traversed(project: Path, tmp_path: Path) -> None:
    outside = tmp_path / "outside"
    outside.mkdir()
    (outside / "large").write_text("outside", encoding="utf-8")
    link_directory(project / "node_modules" / "linked", outside)
    for pattern in ("node_modules", "node_modules/linked/*"):
        (project / ".worktreeinclude").write_text(pattern, encoding="utf-8")
        with pytest.raises(WorktreeError, match="link"):
            made(git_of(), project, "task")
    assert (outside / "large").read_text(encoding="utf-8") == "outside"
    assert listed(git_of(), project) == []


def test_linked_include_file_is_never_read(project: Path, tmp_path: Path) -> None:
    outside = tmp_path / "list"
    outside.write_text(".env", encoding="utf-8")
    link_file(project / ".worktreeinclude", outside)
    with pytest.raises(WorktreeError, match="link and cannot be read"):
        made(git_of(), project, "task")


def test_partial_checkout_is_reported_if_its_cleanup_fails(
    project: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    def copy_failed(*args: object, **kwargs: object) -> int:
        raise WorktreeError("copy denied")

    def cleanup_failed(*args: object, **kwargs: object) -> worktrees.Worktree:
        raise WorktreeError("locked")

    monkeypatch.setattr(worktrees, "_copied", copy_failed)
    monkeypatch.setattr(worktrees, "removed", cleanup_failed)
    with pytest.raises(WorktreeError, match="cleanup also failed") as caught:
        made(git_of(), project, "task")
    assert caught.value.retained is not None
    assert caught.value.retained.path.is_dir()
    assert caught.value.retained.name == "task"


def test_creation_failure_reports_a_leftover_branch_without_a_phantom_worktree(
    project: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    original = git_command

    def command(program: str, cwd: Path, *args: str) -> str:
        if args[:2] == ("branch", "-D"):
            raise WorktreeError("branch is held open")
        return original(program, cwd, *args)

    def copy_failed(*args: object, **kwargs: object) -> int:
        raise WorktreeError("copy failed")

    monkeypatch.setattr(worktrees, "_git", command)
    monkeypatch.setattr(worktrees, "_copied", copy_failed)
    with pytest.raises(WorktreeError, match="checkout removed but cleanup failed") as caught:
        made(git_of(), project, "task")
    assert caught.value.retained is None
    assert not (project / PLACE / "task").exists()


@pytest.mark.parametrize("links_only", [False, True])
def test_removal_refuses_a_child_directory_replaced_after_inspection(
    project: Path, tmp_path: Path, monkeypatch: pytest.MonkeyPatch, links_only: bool
) -> None:
    tree = made(git_of(), project, "task")
    child = tree.path / "subdir"
    child.mkdir()
    (child / "original").write_bytes(b"original")
    replacement = tmp_path / "replacement"
    replacement.mkdir()
    (replacement / "precious").write_bytes(b"keep")
    original_status = bound.Directory.status
    changed = False

    def status(parent: bound.Directory, name: str) -> os.stat_result:
        nonlocal changed
        found = original_status(parent, name)
        if parent.path == tree.path and name == "subdir" and not changed:
            changed = True
            child.rename(tree.path / "subdir-original")
            replacement.rename(child)
        return found

    monkeypatch.setattr(bound.Directory, "status", status)
    if links_only:
        with pytest.raises(WorktreeError, match="changed before traversal"):
            worktrees.unlinked(tree.path)
    else:
        with pytest.raises(WorktreeError, match="changed before removal"):
            removed(git_of(), project, "task", force=True)
    assert changed
    assert (child / "precious").read_bytes() == b"keep"
    assert (tree.path / "subdir-original" / "original").read_bytes() == b"original"
    assert worktrees.registered(tree.path)


@pytest.mark.parametrize("place", ["checkout", "admin"])
def test_removal_refuses_a_replacement_root_without_writing_old_pointers_into_it(
    project: Path, tmp_path: Path, monkeypatch: pytest.MonkeyPatch, place: str
) -> None:
    tree = made(git_of(), project, "task")
    admin = metadata(tree)
    target = tree.path if place == "checkout" else admin
    saved = tmp_path / "original-directory"
    replacement = tmp_path / "replacement"
    replacement.mkdir()
    (replacement / "precious").write_bytes(b"keep")
    original_child = bound.Directory.child
    changed = False

    @contextlib.contextmanager
    def child(parent: bound.Directory, name: str) -> Generator[bound.Directory, None, None]:
        nonlocal changed
        if (
            parent.path / name == target
            and not changed
            and (place == "checkout" or not tree.path.exists())
        ):
            changed = True
            target.rename(saved)
            replacement.rename(target)
        with original_child(parent, name) as held:
            yield held

    monkeypatch.setattr(bound.Directory, "child", child)
    with pytest.raises(WorktreeError, match="changed before removal"):
        removed(git_of(), project, "task", force=True)
    assert changed
    assert (target / "precious").read_bytes() == b"keep"
    assert sorted(path.name for path in target.iterdir()) == ["precious"]
    assert (saved / (".git" if place == "checkout" else "commondir")).is_file()


@pytest.mark.parametrize(
    ("filename", "changed"),
    [
        ("HEAD", b"ref: refs/heads/clavilux/other\n"),
        ("gitdir", b"elsewhere/.git\n"),
        ("commondir", b"../another-repository\n"),
    ],
)
def test_removal_rechecks_all_admin_pointers_before_deleting_admin_contents(
    project: Path, monkeypatch: pytest.MonkeyPatch, filename: str, changed: bytes
) -> None:
    tree = made(git_of(), project, "task")
    other = made(git_of(), project, "other")
    admin, other_admin = metadata(tree), metadata(other)
    before = (admin / filename).read_bytes()
    other_head = (other_admin / "HEAD").read_bytes()
    original_names = bound.Directory.names
    injected = False

    def names(directory: bound.Directory) -> tuple[str, ...]:
        nonlocal injected
        result = original_names(directory)
        if directory.path == tree.path and not injected:
            injected = True
            rewrite_pointer(admin / filename, changed)
        return result

    monkeypatch.setattr(bound.Directory, "names", names)
    with pytest.raises(WorktreeError, match="changed before removal"):
        removed(git_of(), project, "task", force=True)
    assert injected
    assert not tree.path.exists()
    assert (admin / "index").is_file()
    assert (admin / filename).read_bytes() == changed
    assert (other_admin / "HEAD").read_bytes() == other_head
    assert (other.path / "README.md").read_text(encoding="utf-8") == "Hello.\n"
    rewrite_pointer(admin / filename, before)
    monkeypatch.setattr(bound.Directory, "names", original_names)
    removed(git_of(), project, "task", force=True)
    assert listed(git_of(), project) == [other]


def test_removal_refuses_admin_metadata_for_another_common_repository(project: Path) -> None:
    tree = made(git_of(), project, "task")
    admin = metadata(tree)
    rewrite_pointer(admin / "commondir", b"../another-repository\n")
    with pytest.raises(WorktreeError, match="no longer names the common repository"):
        removed(git_of(), project, "task", force=True)
    assert (tree.path / "README.md").read_text(encoding="utf-8") == "Hello.\n"
    assert (admin / "index").is_file()


def test_removal_preserves_a_locked_worktree_until_it_is_unlocked(project: Path) -> None:
    tree = made(git_of(), project, "task")
    git(project, "worktree", "lock", str(tree.path))
    with pytest.raises(WorktreeError, match="locked worktree"):
        removed(git_of(), project, "task", force=True)
    assert (tree.path / "README.md").read_text(encoding="utf-8") == "Hello.\n"
    assert worktrees.registered(tree.path)
    git(project, "worktree", "unlock", str(tree.path))
    removed(git_of(), project, "task", force=True)
    assert not tree.path.exists()


@pytest.mark.parametrize("place", ["checkout", "admin"])
def test_removal_restores_required_pointers_after_final_directory_removal_fails(
    project: Path, monkeypatch: pytest.MonkeyPatch, place: str
) -> None:
    tree = made(git_of(), project, "task")
    other = made(git_of(), project, "other")
    admin = metadata(tree)
    target = tree.path if place == "checkout" else admin
    pointers = {name: (admin / name).read_bytes() for name in ("HEAD", "gitdir", "commondir")}
    checkout_pointer = (tree.path / ".git").read_bytes()
    original_unlink = bound.Directory.unlink
    failed = False

    def unlink(parent: bound.Directory, name: str, *, directory: bool = False) -> None:
        nonlocal failed
        if parent.path / name == target and directory and not failed:
            failed = True
            raise PermissionError("busy removal")
        original_unlink(parent, name, directory=directory)

    monkeypatch.setattr(bound.Directory, "unlink", unlink)
    with pytest.raises(WorktreeError, match="busy removal"):
        removed(git_of(), project, "task", force=True)
    assert failed
    assert {name: (admin / name).read_bytes() for name in pointers} == pointers
    if place == "checkout":
        assert (tree.path / ".git").read_bytes() == checkout_pointer
        assert worktrees.registered(tree.path)
        assert worktrees.common_top(tree.path) == project
    else:
        assert not tree.path.exists()
    assert (other.path / "README.md").read_text(encoding="utf-8") == "Hello.\n"
    monkeypatch.setattr(bound.Directory, "unlink", original_unlink)
    removed(git_of(), project, "task", force=True)
    assert not tree.path.exists()
    assert not admin.exists()
    assert listed(git_of(), project) == [other]


@pytest.mark.parametrize("place", ["child", "checkout"])
def test_removal_refuses_a_directory_replaced_after_its_contents_were_removed(
    project: Path, tmp_path: Path, monkeypatch: pytest.MonkeyPatch, place: str
) -> None:
    tree = made(git_of(), project, "task")
    target = tree.path if place == "checkout" else tree.path / "child"
    if place == "child":
        target.mkdir()
        (target / "original").write_bytes(b"original")
    last_file = target / (".git" if place == "checkout" else "original")
    replacement, saved = tmp_path / "replacement", tmp_path / "saved"
    replacement.mkdir()
    (replacement / "precious").write_bytes(b"keep")
    original_status = bound.Directory.status
    changed = False

    def status(parent: bound.Directory, name: str) -> os.stat_result:
        nonlocal changed
        if parent.path / name == target and not last_file.exists() and not changed:
            changed = True
            target.rename(saved)
            replacement.rename(target)
        return original_status(parent, name)

    monkeypatch.setattr(bound.Directory, "status", status)
    with pytest.raises(WorktreeError, match="changed during removal") as caught:
        removed(git_of(), project, "task", force=True)
    assert changed
    assert (target / "precious").read_bytes() == b"keep"
    assert list(saved.iterdir()) == []
    if place == "checkout":
        assert "registration could not be restored" in str(caught.value)
        assert sorted(path.name for path in target.iterdir()) == ["precious"]
    else:
        assert worktrees.registered(tree.path)


@pytest.mark.parametrize("race", ["gone", "pointer_recreated"])
def test_removal_does_not_recreate_a_gone_checkout_or_overwrite_a_restored_pointer(
    project: Path, monkeypatch: pytest.MonkeyPatch, race: str
) -> None:
    tree = made(git_of(), project, "task")
    admin = metadata(tree)
    pointer = (tree.path / ".git").read_bytes()
    original_unlink = bound.Directory.unlink
    failed = False

    def unlink(parent: bound.Directory, name: str, *, directory: bool = False) -> None:
        nonlocal failed
        if parent.path / name == tree.path and directory and not failed:
            failed = True
            if race == "gone":
                original_unlink(parent, name, directory=True)
            else:
                (tree.path / ".git").write_bytes(pointer)
            raise PermissionError("concurrent cleanup")
        original_unlink(parent, name, directory=directory)

    monkeypatch.setattr(bound.Directory, "unlink", unlink)
    with pytest.raises(WorktreeError, match="concurrent cleanup"):
        removed(git_of(), project, "task", force=True)
    assert failed
    assert (admin / "commondir").is_file()
    if race == "gone":
        assert not tree.path.exists()
    else:
        assert (tree.path / ".git").read_bytes() == pointer
        assert worktrees.registered(tree.path)
    monkeypatch.setattr(bound.Directory, "unlink", original_unlink)
    removed(git_of(), project, "task", force=True)
    assert not tree.path.exists()
    assert not admin.exists()
    assert listed(git_of(), project) == []


def test_removal_rechecks_a_lock_created_after_the_checkout_was_inspected(
    project: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    tree = made(git_of(), project, "task")
    admin = metadata(tree)
    original_names = bound.Directory.names
    injected = False

    def names(directory: bound.Directory) -> tuple[str, ...]:
        nonlocal injected
        found = original_names(directory)
        if directory.path == tree.path and not injected:
            injected = True
            (admin / "locked").write_bytes(b"another owner still needs this registration\n")
        return found

    monkeypatch.setattr(bound.Directory, "names", names)
    with pytest.raises(WorktreeError, match="locked worktree"):
        removed(git_of(), project, "task", force=True)
    assert injected
    assert not tree.path.exists()
    assert (admin / "index").is_file()
    (admin / "locked").unlink()
    removed(git_of(), project, "task", force=True)
    assert not admin.exists()


def test_removal_restores_only_erased_pointers_when_the_next_pointer_changes(
    project: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    tree = made(git_of(), project, "task")
    admin = metadata(tree)
    pointers = {name: (admin / name).read_bytes() for name in ("HEAD", "gitdir", "commondir")}
    original_unlink = bound.Directory.unlink
    injected = False

    def unlink(parent: bound.Directory, name: str, *, directory: bool = False) -> None:
        nonlocal injected
        original_unlink(parent, name, directory=directory)
        if parent.path == admin and name == "HEAD" and not injected:
            injected = True
            rewrite_pointer(admin / "gitdir", b"another-checkout/.git\n")

    monkeypatch.setattr(bound.Directory, "unlink", unlink)
    with pytest.raises(WorktreeError, match="changed during removal"):
        removed(git_of(), project, "task", force=True)
    assert injected
    assert not tree.path.exists()
    assert (admin / "HEAD").read_bytes() == pointers["HEAD"]
    assert (admin / "commondir").read_bytes() == pointers["commondir"]
    assert (admin / "gitdir").read_bytes() == b"another-checkout/.git\n"
    rewrite_pointer(admin / "gitdir", pointers["gitdir"])
    monkeypatch.setattr(bound.Directory, "unlink", original_unlink)
    removed(git_of(), project, "task", force=True)
    assert not admin.exists()


@pytest.mark.parametrize(
    ("change", "message"),
    [
        ("linked_common", "linked Git metadata"),
        ("bad_pointer", "no longer names its Git registration"),
        ("nested_pointer", "no longer names its Git registration"),
        ("wrong_head", "no longer registers"),
        ("wrong_back", "one matching Git registration"),
        ("missing_admin", "cannot be inspected"),
        ("multiline_back", "not one line"),
        ("oversize_back", "not one line"),
        ("non_utf8_back", "could not be removed"),
    ],
)
def test_removal_revalidates_metadata_changed_after_the_clean_status_check(
    project: Path, tmp_path: Path, monkeypatch: pytest.MonkeyPatch, change: str, message: str
) -> None:
    tree = made(git_of(), project, "task")
    admin = metadata(tree)
    common, saved = project / ".git", tmp_path / "saved-metadata"
    checkout_pointer = (tree.path / ".git").read_bytes()
    pointers = {name: (admin / name).read_bytes() for name in ("HEAD", "gitdir")}
    injected = False

    def command(program: str, cwd: Path, *args: str) -> str:
        nonlocal injected
        result = git_command(program, cwd, *args)
        if cwd == tree.path and args == ("status", "--porcelain") and not injected:
            injected = True
            if change == "linked_common":
                common.rename(saved)
                link_directory(common, saved)
            elif change == "missing_admin":
                admin.rename(saved)
            elif change in ("bad_pointer", "nested_pointer"):
                data = (
                    b"not a pointer\n"
                    if change == "bad_pointer"
                    else (f"gitdir: {admin / 'nested'}\n".encode())
                )
                rewrite_pointer(tree.path / ".git", data)
            elif change == "wrong_head":
                rewrite_pointer(admin / "HEAD", b"ref: refs/heads/clavilux/another\n")
            else:
                data = {
                    "wrong_back": b"another-checkout/.git\n",
                    "multiline_back": b"first\nsecond\n",
                    "oversize_back": b"x" * 8193,
                    "non_utf8_back": b"\xff",
                }[change]
                rewrite_pointer(admin / "gitdir", data)
        return result

    monkeypatch.setattr(worktrees, "_git", command)
    try:
        with pytest.raises(WorktreeError, match=message):
            removed(git_of(), project, "task")
        assert injected
        assert (tree.path / "README.md").read_text(encoding="utf-8") == "Hello.\n"
        if change == "missing_admin":
            assert (saved / "index").is_file()
        else:
            assert (admin / "index").is_file()
    finally:
        if change == "linked_common" and injected:
            unlink_directory(common)
            saved.rename(common)
        elif change == "missing_admin" and injected:
            saved.rename(admin)
    rewrite_pointer(tree.path / ".git", checkout_pointer)
    for filename, data in pointers.items():
        rewrite_pointer(admin / filename, data)
    removed(git_of(), project, "task", force=True)
    assert not tree.path.exists()
    assert not admin.exists()


def test_removal_rejects_a_checkout_pointer_redirected_after_admin_capture(
    project: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    tree, other = made(git_of(), project, "task"), made(git_of(), project, "other")
    admin, other_admin = metadata(tree), metadata(other)
    pointer = (tree.path / ".git").read_bytes()
    original_child = bound.Directory.child
    injected = False

    @contextlib.contextmanager
    def child(parent: bound.Directory, name: str) -> Generator[bound.Directory, None, None]:
        nonlocal injected
        with original_child(parent, name) as directory:
            yield directory
        if parent.path / name == admin and not injected:
            injected = True
            rewrite_pointer(tree.path / ".git", f"gitdir: {other_admin}\n".encode())

    monkeypatch.setattr(bound.Directory, "child", child)
    with pytest.raises(WorktreeError, match="no longer names its Git registration"):
        removed(git_of(), project, "task", force=True)
    assert injected
    for checkout in (tree, other):
        assert (checkout.path / "README.md").read_text(encoding="utf-8") == "Hello.\n"
    rewrite_pointer(tree.path / ".git", pointer)
    removed(git_of(), project, "task", force=True)
    assert listed(git_of(), project) == [other]


def test_removal_rejects_a_checkout_replaced_before_its_root_handle_is_opened(
    project: Path, tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    tree = made(git_of(), project, "task")
    saved, replacement = tmp_path / "saved", tmp_path / "replacement"
    replacement.mkdir()
    (replacement / "precious").write_bytes(b"keep")
    original_held = bound.held_directory
    injected = False

    @contextlib.contextmanager
    def held(path: Path, *, create: bool = False) -> Generator[bound.Directory, None, None]:
        nonlocal injected
        if path == tree.path and not injected:
            injected = True
            tree.path.rename(saved)
            replacement.rename(tree.path)
        with original_held(path, create=create) as directory:
            yield directory

    monkeypatch.setattr(bound, "held_directory", held)
    with pytest.raises(WorktreeError, match="changed before removal"):
        removed(git_of(), project, "task", force=True)
    assert injected
    assert (tree.path / "precious").read_bytes() == b"keep"
    assert sorted(path.name for path in tree.path.iterdir()) == ["precious"]
    assert (saved / "README.md").read_text(encoding="utf-8") == "Hello.\n"
    assert (saved / ".git").is_file()


def test_removal_rejects_pointer_bytes_changed_while_the_checkout_is_held(
    project: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    tree = made(git_of(), project, "task")
    pointer = (tree.path / ".git").read_bytes()
    original_read = bound.Directory.read_bytes
    injected = False

    def read(directory: bound.Directory, name: str, at_most: int) -> bytes:
        nonlocal injected
        if directory.path == tree.path and name == ".git" and not injected:
            injected = True
            rewrite_pointer(tree.path / ".git", pointer + b"another line\n")
        return original_read(directory, name, at_most)

    monkeypatch.setattr(bound.Directory, "read_bytes", read)
    with pytest.raises(WorktreeError, match="changed its Git registration"):
        removed(git_of(), project, "task", force=True)
    assert injected
    assert (tree.path / "README.md").read_text(encoding="utf-8") == "Hello.\n"
    assert (tree.path / ".git").read_bytes() == pointer + b"another line\n"
    rewrite_pointer(tree.path / ".git", pointer)
    removed(git_of(), project, "task", force=True)
    assert not tree.path.exists()


def test_creation_does_not_write_outside_excludes_after_the_info_directory_changes(
    project: Path, tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    info, saved = project / ".git" / "info", tmp_path / "saved-info"
    exclude = info / "exclude"
    before = exclude.read_bytes()
    outside = tmp_path / "outside-info"
    outside.mkdir()
    sentinel = outside / "exclude"
    sentinel.write_bytes(b"outside rules must survive\n")
    plain = cast("Callable[[Path], bool]", vars(worktrees)["_plain"])
    injected = False

    def inspect(path: Path) -> bool:
        nonlocal injected
        result = plain(path)
        if path == exclude and result and not injected:
            injected = True
            info.rename(saved)
            link_directory(info, outside)
        return result

    monkeypatch.setattr(worktrees, "_plain", inspect)
    try:
        with pytest.raises(WorktreeError, match="cannot be told to pass the worktrees over"):
            made(git_of(), project, "task")
        assert injected
        assert sentinel.read_bytes() == b"outside rules must survive\n"
        assert sorted(path.name for path in outside.iterdir()) == ["exclude"]
        assert (saved / "exclude").read_bytes() == before
        assert not (project / PLACE / "task").exists()
    finally:
        if injected:
            unlink_directory(info)
            saved.rename(info)
    assert "clavilux/task" not in git(project, "branch", "--list")


@pytest.mark.parametrize("race", ["changed", "appeared", "info_link", "write_failure"])
def test_exclude_publication_preserves_concurrent_rules_and_never_writes_through_links(
    project: Path, tmp_path: Path, monkeypatch: pytest.MonkeyPatch, race: str
) -> None:
    info, saved = project / ".git" / "info", tmp_path / "saved-info"
    exclude = info / "exclude"
    before = b"*.old\r\n"
    if race == "appeared":
        exclude.unlink()
    else:
        exclude.write_bytes(before)
    outside = tmp_path / "outside-info"
    outside.mkdir()
    sentinel = outside / "exclude"
    sentinel.write_bytes(b"outside rules\n")
    original_replace = bound.replace
    injected = False

    def partial_write(file: BinaryIO) -> None:
        file.write(b"partial publication")
        raise OSError("disk full before publication")

    def publish(
        path: Path,
        data: bytes,
        seen: tuple[int, int] | None,
        given_up: threading.Event | None = None,
    ) -> os.stat_result:
        nonlocal injected
        if path == exclude and not injected:
            injected = True
            if race in ("changed", "appeared"):
                exclude.write_bytes(b"concurrent rules must survive\n")
            elif race == "info_link":
                info.rename(saved)
                link_directory(info, outside)
            else:
                return bound.replace_stream(path, partial_write, seen, given_up)
        return original_replace(path, data, seen, given_up)

    monkeypatch.setattr(bound, "replace", publish)
    try:
        with pytest.raises(WorktreeError, match="cannot be told to pass the worktrees over"):
            made(git_of(), project, "task")
        assert injected
        assert sentinel.read_bytes() == b"outside rules\n"
        expected = b"concurrent rules must survive\n" if race in ("changed", "appeared") else before
        actual = saved / "exclude" if race == "info_link" else exclude
        assert actual.read_bytes() == expected
        assert sorted(path.name for path in actual.parent.iterdir()) == ["exclude"]
        assert sorted(path.name for path in outside.iterdir()) == ["exclude"]
        assert not (project / PLACE / "task").exists()
    finally:
        if injected and race == "info_link":
            unlink_directory(info)
            saved.rename(info)
    assert "clavilux/task" not in git(project, "branch", "--list")


@pytest.mark.parametrize("existing", [False, True])
def test_exclude_publication_preserves_text_newlines_and_creates_missing_info(
    project: Path, existing: bool
) -> None:
    info = project / ".git" / "info"
    exclude = info / "exclude"
    if existing:
        exclude.write_bytes(b"first\r\nsecond\rthird")
        expected = "first\nsecond\nthird\n/.clavilux/worktrees/\n"
    else:
        exclude.unlink()
        info.rmdir()
        expected = "/.clavilux/worktrees/\n"
    tree = made(git_of(), project, "task")
    assert exclude.read_bytes() == expected.replace("\n", os.linesep).encode()
    assert worktrees.registered(tree.path)


def test_creation_does_not_write_an_external_parent_record_after_registration_changes(
    project: Path, tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    saved, outside = tmp_path / "saved-admin", tmp_path / "outside-admin"
    outside.mkdir()
    sentinel = outside / "clavilux-parent.json"
    sentinel.write_bytes(b"outside parent record must survive")
    parent_file = cast("Callable[[Path], Path]", vars(worktrees)["_parent_file"])
    replaced: Path | None = None

    def record(path: Path) -> Path:
        nonlocal replaced
        file = parent_file(path)
        if replaced is None:
            replaced = file.parent
            file.parent.rename(saved)
            link_directory(file.parent, outside)
        return file

    monkeypatch.setattr(worktrees, "_parent_file", record)
    try:
        with pytest.raises(WorktreeError, match=r"parent record.*could not be written") as caught:
            made(git_of(), project, "task")
        assert replaced is not None
        assert caught.value.retained is not None
        assert caught.value.retained.path == project / PLACE / "task"
        assert caught.value.retained.path.is_dir()
        assert (saved / "gitdir").is_file()
        assert not (saved / "clavilux-parent.json").exists()
        assert sentinel.read_bytes() == b"outside parent record must survive"
        assert sorted(path.name for path in outside.iterdir()) == ["clavilux-parent.json"]
    finally:
        if replaced is not None:
            unlink_directory(replaced)
            saved.rename(replaced)
    removed(git_of(), project, "task", force=True)
    assert sentinel.read_bytes() == b"outside parent record must survive"
    assert listed(git_of(), project) == []


def test_creation_refuses_a_parent_record_created_by_someone_else(
    project: Path, tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    sentinel = tmp_path / "outside-parent-record"
    sentinel.write_bytes(b"another creator's record must survive")
    parent_file = cast("Callable[[Path], Path]", vars(worktrees)["_parent_file"])
    injected = False

    def record(path: Path) -> Path:
        nonlocal injected
        file = parent_file(path)
        if not injected:
            injected = True
            file.hardlink_to(sentinel)
        return file

    monkeypatch.setattr(worktrees, "_parent_file", record)
    with pytest.raises(WorktreeError, match=r"parent record.*could not be written") as caught:
        made(git_of(), project, "task")
    assert injected
    assert caught.value.retained is None
    assert sentinel.read_bytes() == b"another creator's record must survive"
    assert not (project / PLACE / "task").exists()
    assert listed(git_of(), project) == []
    assert "clavilux/task" not in git(project, "branch", "--list")


def test_parent_record_publication_failure_cleans_up_the_new_worktree(
    project: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    original_replace = bound.replace
    injected = False

    def partial_write(file: BinaryIO) -> None:
        file.write(b"partial parent record")
        raise OSError("disk full before publication")

    def publish(
        path: Path,
        data: bytes,
        seen: tuple[int, int] | None,
        given_up: threading.Event | None = None,
    ) -> os.stat_result:
        nonlocal injected
        if path.name == "clavilux-parent.json":
            injected = True
            return bound.replace_stream(path, partial_write, seen, given_up)
        return original_replace(path, data, seen, given_up)

    monkeypatch.setattr(bound, "replace", publish)
    with pytest.raises(
        WorktreeError, match=r"parent record.*disk full before publication"
    ) as caught:
        made(git_of(), project, "task")
    assert injected
    assert caught.value.retained is None
    assert listed(git_of(), project) == []
    assert not (project / PLACE / "task").exists()
    assert "clavilux/task" not in git(project, "branch", "--list")


# The worktrees that Columbina, as the program was called before, made


def columbina_worktree(project: Path, name: str) -> Path:
    """Make a worktree of a task where Columbina made them, with the record that it kept."""
    path = project / ".columbina" / "worktrees" / name
    branch = git(project, "branch", "--show-current")
    git(project, "worktree", "add", "--quiet", "-b", f"columbina/{name}", str(path))
    pointer = (path / ".git").read_text(encoding="utf-8").strip().removeprefix("gitdir: ")
    head = git(project, "rev-parse", "HEAD")
    record = {"parent_top": str(project), "branch": branch, "head": head}
    ((path / pointer).resolve() / "columbina-parent.json").write_text(
        json.dumps(record), encoding="utf-8"
    )
    return path


def test_the_worktrees_of_columbina_are_found_in_the_renamed_folder(project: Path) -> None:
    columbina_worktree(project, "old")

    (one,) = listed(git_of(), project)

    assert not (project / ".columbina").exists()
    assert (one.name, one.branch, one.path) == ("old", "columbina/old", project / PLACE / "old")
    # git knows it at its new place.
    assert git(one.path, "branch", "--show-current") == "columbina/old"
    assert "/.clavilux/worktrees/" in (project / ".git" / "info" / "exclude").read_text(
        encoding="utf-8"
    )


def test_the_work_of_a_worktree_of_columbina_is_merged_by_the_record_that_it_kept(
    project: Path,
) -> None:
    path = columbina_worktree(project, "old")
    (path / "made.txt").write_text("made\n", encoding="utf-8")

    merged(git_of(), project, "old")

    assert (project / "made.txt").read_text(encoding="utf-8") == "made\n"
    assert not (project / PLACE / "old").exists()
    assert git(project, "branch", "--list", "columbina/old") == ""


def test_a_folder_of_columbina_that_cannot_be_renamed_keeps_its_worktrees(
    project: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    path = columbina_worktree(project, "old")

    def refused(self: Path, target: Path) -> Path:
        raise PermissionError(13, "Permission denied")

    monkeypatch.setattr(Path, "rename", refused)

    (one,) = listed(git_of(), project)

    assert (one.name, one.branch, one.path) == ("old", "columbina/old", path)
    assert worktrees.registered_root(path) == path
