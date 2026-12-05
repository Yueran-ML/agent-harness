"""Repository discovery and copy boundaries refuse changed filesystem entries."""

import os
import stat
from collections.abc import Callable
from pathlib import Path
from types import SimpleNamespace
from typing import cast

import pytest

from columbina import worktrees
from columbina.worktrees import PLACE, WorktreeError, copy_size, made, merged
from support.git_repos import git, needs_git
from support.links import link_directory
from test_worktrees import copy_ignored, git_command, git_of, rewrite_pointer
from test_worktrees import project as project

pytestmark = needs_git


def admin(path: Path) -> Path:
    pointer = (path / ".git").read_text(encoding="utf-8").strip()
    assert pointer.startswith("gitdir: ")
    return Path(pointer.removeprefix("gitdir: "))


def test_common_root_refuses_linked_metadata(project: Path, tmp_path: Path) -> None:
    saved = tmp_path / "saved-git"
    (project / ".git").rename(saved)
    before = (saved / "HEAD").read_bytes()
    link_directory(project / ".git", saved)
    with pytest.raises(WorktreeError, match="reached through a link"):
        worktrees.common_top(project)
    assert (saved / "HEAD").read_bytes() == before


def test_common_root_refuses_a_linked_registration(project: Path, tmp_path: Path) -> None:
    tree = made(git_of(), project, "task")
    member = admin(tree.path)
    saved = tmp_path / "saved-registration"
    member.rename(saved)
    before = (saved / "HEAD").read_bytes()
    link_directory(member, saved)
    with pytest.raises(WorktreeError, match="reached through a link"):
        worktrees.common_top(tree.path)
    assert (saved / "HEAD").read_bytes() == before


def test_common_root_requires_its_own_back_pointer(project: Path) -> None:
    tree = made(git_of(), project, "task")
    rewrite_pointer(admin(tree.path) / "gitdir", str(project / ".git").encode() + b"\n")
    with pytest.raises(WorktreeError, match="matching common-repository registration"):
        worktrees.common_top(tree.path)
    assert tree.path.is_dir()


def test_checkout_disagreement_prevents_creation(
    project: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    original = worktrees.common_top

    def changed(path: Path) -> Path:
        # Model conflicting discovery answers from Git and filesystem metadata.
        return original(path) / "different-repository"

    monkeypatch.setattr(worktrees, "common_top", changed)
    before = git(project, "rev-parse", "HEAD")
    with pytest.raises(WorktreeError, match="does not match its common repository"):
        made(git_of(), project, "task")
    assert git(project, "rev-parse", "HEAD") == before
    assert not (project / PLACE / "task").exists()


def test_registration_reader_refuses_a_directory_link_before_reading(tmp_path: Path) -> None:
    target = tmp_path / "outside"
    target.mkdir()
    marker = target / "sentinel"
    marker.write_bytes(b"keep")
    pointer = tmp_path / "gitdir"
    link_directory(pointer, target)
    read_line = cast("Callable[[Path], object]", vars(worktrees)["_line"])
    with pytest.raises(WorktreeError, match="link, not Git registration data"):
        read_line(pointer)
    assert marker.read_bytes() == b"keep"


def test_registration_requires_a_real_common_git_directory(tmp_path: Path) -> None:
    checkout = tmp_path / PLACE / "task"
    checkout.mkdir(parents=True)
    (checkout / ".git").write_bytes(b"gitdir: missing\n")
    assert worktrees.registered_root(checkout) is None
    (tmp_path / ".git").write_bytes(b"not a directory")
    assert worktrees.registered_root(checkout) is None


def test_creation_does_not_update_an_exclude_file_through_a_link(
    project: Path, tmp_path: Path
) -> None:
    original = project / ".git" / "info"
    original.rename(tmp_path / "original-info")
    outside = tmp_path / "outside-info"
    outside.mkdir()
    sentinel = outside / "exclude"
    sentinel.write_bytes(b"outside excludes\n")
    link_directory(original, outside)
    with pytest.raises(WorktreeError, match="cannot be updated"):
        made(git_of(), project, "task")
    assert sentinel.read_bytes() == b"outside excludes\n"
    assert not (project / PLACE / "task").exists()


def test_copy_globs_stop_at_ordinary_files(project: Path) -> None:
    (project / ".worktreeinclude").write_bytes(b"node_modules/left/pad.js/*\n")
    assert copy_size(git_of(), project) == 0


def test_copy_globs_recheck_a_directory_before_recursing(
    project: Path, tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    (project / ".worktreeinclude").write_bytes(b"node_modules/*\n")
    directory = project / "node_modules"
    outside = tmp_path / "outside"
    outside.mkdir()
    (outside / "sentinel").write_bytes(b"keep")
    original = Path.lstat
    swapped = False

    def status(path: Path) -> os.stat_result:
        nonlocal swapped
        value = original(path)
        if path == directory and not swapped:
            swapped = True
            directory.rename(project / "original-modules")
            link_directory(directory, outside)
        return value

    monkeypatch.setattr(Path, "lstat", status)
    with pytest.raises(WorktreeError, match="cannot be traversed for copies"):
        copy_size(git_of(), project)
    assert swapped
    assert (outside / "sentinel").read_bytes() == b"keep"


def test_copy_include_file_cannot_be_a_directory_link(project: Path, tmp_path: Path) -> None:
    outside = tmp_path / "outside"
    outside.mkdir()
    link_directory(project / ".worktreeinclude", outside)
    with pytest.raises(WorktreeError, match="link and cannot be read"):
        copy_size(git_of(), project)
    assert list(outside.iterdir()) == []


def test_copy_plan_refuses_nonregular_files_before_opening(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    source, destination = tmp_path / "source", tmp_path / "destination"
    source.mkdir()
    destination.mkdir()
    file = source / "special"
    file.write_bytes(b"keep")
    original = Path.lstat

    def status(path: Path) -> os.stat_result:
        if path == file:
            # A filesystem reports a special entry; no pipe/device is opened.
            return cast(
                "os.stat_result",
                SimpleNamespace(st_mode=stat.S_IFIFO, st_file_attributes=0, st_reparse_tag=0),
            )
        return original(path)

    monkeypatch.setattr(Path, "lstat", status)
    with pytest.raises(WorktreeError, match="not a regular file or directory"):
        copy_ignored(source, destination, ["special"])
    assert list(destination.iterdir()) == []
    assert file.read_bytes() == b"keep"


@pytest.mark.parametrize("side", ["source", "target"])
def test_copy_does_not_enter_a_link_on_either_side(tmp_path: Path, side: str) -> None:
    source, destination, outside = (tmp_path / name for name in ("source", "target", "outside"))
    for directory in (source, destination, outside):
        directory.mkdir()
    (outside / "file").write_bytes(b"keep outside")
    if side == "source":
        link_directory(source / "linked", outside)
        paths = ["linked/file"]
        message = "has a link on the way"
    else:
        (source / "file").write_bytes(b"source")
        link_directory(destination / "file", outside)
        paths = ["file"]
        message = "has become a link"
    with pytest.raises(WorktreeError, match=message):
        copy_ignored(source, destination, paths)
    assert (outside / "file").read_bytes() == b"keep outside"
    assert sorted(item.name for item in outside.iterdir()) == ["file"]


def test_parent_record_is_not_written_after_checkout_loses_registration(
    project: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    def command(program: str, cwd: Path, *args: str) -> str:
        result = git_command(program, cwd, *args)
        if args[:1] == ("checkout",):
            rewrite_pointer(cwd / ".git", b"not a Git pointer\n")
        return result

    monkeypatch.setattr(worktrees, "_git", command)
    with pytest.raises(WorktreeError, match="no longer has its Git registration") as failed:
        made(git_of(), project, "task")
    assert failed.value.retained is not None
    assert failed.value.retained.path == project / PLACE / "task"
    assert not (project / ".git" / "worktrees" / "task" / "columbina-parent.json").exists()


def test_copy_size_is_checked_again_after_checkout(
    project: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    (project / ".worktreeinclude").write_bytes(b".env\n")

    def command(program: str, cwd: Path, *args: str) -> str:
        result = git_command(program, cwd, *args)
        if args[:1] == ("checkout",):
            (project / ".env").write_bytes(b"more bytes\n")
        return result

    monkeypatch.setattr(worktrees, "_git", command)
    with pytest.raises(WorktreeError, match="need 11 bytes; only 6 remain"):
        made(git_of(), project, "task", max_copied_bytes=6)
    assert (project / ".env").read_bytes() == b"more bytes\n"
    assert worktrees.listed(git_of(), project) == []


def test_creation_rechecks_parent_metadata_after_discovery(
    project: Path, tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    checkout = cast("Callable[[str, Path], Path]", vars(worktrees)["_checkout"])
    saved = tmp_path / "saved-git"

    def moved(program: str, cwd: Path) -> Path:
        result = checkout(program, cwd)
        (project / ".git").rename(saved)
        link_directory(project / ".git", saved)
        return result

    monkeypatch.setattr(worktrees, "_checkout", moved)
    with pytest.raises(WorktreeError, match=r"parent checkout.*linked Git metadata"):
        made(git_of(), project, "task")
    assert not (project / PLACE / "task").exists()
    assert (saved / "HEAD").is_file()


def test_creation_does_not_use_a_linked_destination_parent(project: Path, tmp_path: Path) -> None:
    outside = tmp_path / "outside"
    outside.mkdir()
    (project / ".columbina").mkdir()
    link_directory(project / PLACE, outside)
    with pytest.raises(WorktreeError, match="cannot hold a worktree"):
        made(git_of(), project, "task")
    assert list(outside.iterdir()) == []


def test_failed_checkout_creation_reports_without_trying_to_remove_a_nonexistent_tree(
    project: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    def command(program: str, cwd: Path, *args: str) -> str:
        if args[:2] == ("worktree", "add"):
            raise WorktreeError("creation refused before a directory exists")
        return git_command(program, cwd, *args)

    monkeypatch.setattr(worktrees, "_git", command)
    with pytest.raises(WorktreeError, match="creation refused") as failed:
        made(git_of(), project, "task")
    assert failed.value.retained is None
    assert worktrees.listed(git_of(), project) == []


def test_legacy_merge_target_cannot_use_linked_git_metadata(project: Path, tmp_path: Path) -> None:
    tree = made(git_of(), project, "task")
    (admin(tree.path) / "columbina-parent.json").unlink()
    target = tmp_path / "target"
    target.mkdir()
    link_directory(target / ".git", project / ".git")
    before = git(project, "rev-parse", "HEAD")
    with pytest.raises(WorktreeError, match=r"parent checkout.*linked Git metadata"):
        merged(git_of(), project, "task", target=target)
    assert git(project, "rev-parse", "HEAD") == before
    assert tree.path.is_dir()


def test_merge_reports_an_index_lock_without_a_conflict_or_partial_merge(
    project: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    tree = made(git_of(), project, "task")
    before = git(project, "rev-parse", "HEAD")
    original = (project / "README.md").read_bytes()
    (tree.path / "README.md").write_bytes(b"changed in child\n")
    lock = project / ".git" / "index.lock"
    lock.write_bytes(b"owned by this test")
    tried = cast("Callable[..., tuple[bool, str, str]]", vars(worktrees)["_tried"])
    failures: list[str] = []

    def command(program: str, cwd: Path, *args: str) -> tuple[bool, str, str]:
        result = tried(program, cwd, *args)
        if args[:1] == ("merge",) and not result[0]:
            failures.append(result[2])
        return result

    monkeypatch.setattr(worktrees, "_tried", command)
    try:
        with pytest.raises(WorktreeError) as caught:
            merged(git_of(), project, "task")
    finally:
        lock.unlink()
    assert len(failures) == 1
    assert failures[0]
    assert str(caught.value) == (
        f"the work of task was not merged: {failures[0]}. The worktree is still at {tree.path}"
    )
    assert git(project, "rev-parse", "HEAD") == before
    assert not (project / ".git" / "MERGE_HEAD").exists()
    assert (project / "README.md").read_bytes() == original
    assert (tree.path / "README.md").read_bytes() == b"changed in child\n"
