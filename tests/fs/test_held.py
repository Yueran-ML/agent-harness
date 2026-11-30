"""Directory operations stay anchored until their caller finishes using them."""

import os
import stat
import sys
from pathlib import Path
from types import SimpleNamespace
from typing import BinaryIO, cast

import pytest

from columbina.fs import bound
from support.links import link_directory


def test_directory_scopes_list_read_enter_and_remove_entries(tmp_path: Path) -> None:
    root = tmp_path / "root"
    with bound.held_directory(root / "sub", create=True) as inner:
        assert inner.path == root / "sub"
        assert inner.names() == ()
    (root / "sub" / "file").write_bytes(b"one")
    with bound.held_directory(root) as directory:
        assert directory.names() == ("sub",)
        assert stat.S_ISDIR(directory.status("sub").st_mode)
        with directory.child("sub") as child:
            assert child.names() == ("file",)
            assert child.status("file").st_size == 3
            child.unlink("file")
        directory.unlink("sub", directory=True)
        assert directory.names() == ()
        with pytest.raises(FileNotFoundError):
            directory.unlink("missing")
    root.rename(tmp_path / "released")


@pytest.mark.parametrize("name", ["", ".", "..", "../outside", "/outside", "a/b"])
def test_directory_operations_require_one_entry(tmp_path: Path, name: str) -> None:
    with bound.held_directory(tmp_path) as directory:
        with pytest.raises(ValueError, match="one directory entry"):
            directory.status(name)
        with pytest.raises(ValueError, match="one directory entry"):
            directory.unlink(name)
        with pytest.raises(ValueError, match="one directory entry"), directory.child(name):
            pytest.fail("an invalid child was opened")


def test_child_scopes_refuse_links_files_and_missing_directories(tmp_path: Path) -> None:
    (tmp_path / "ordinary").write_bytes(b"file")
    outside = tmp_path / "outside"
    outside.mkdir()
    link_directory(tmp_path / "link", outside)
    with bound.held_directory(tmp_path) as directory:
        with pytest.raises(bound.MovedError, match="link"), directory.child("link"):
            pytest.fail("a link was entered")
        with pytest.raises(NotADirectoryError), directory.child("ordinary"):
            pytest.fail("a file was entered")
        with pytest.raises(FileNotFoundError), directory.child("missing"):
            pytest.fail("a missing directory was created")
    with pytest.raises(FileNotFoundError), bound.held_directory(tmp_path / "missing"):
        pytest.fail("a missing directory was created")


def test_child_and_parent_handles_close_after_an_exception(tmp_path: Path) -> None:
    root = tmp_path / "root"
    (root / "child").mkdir(parents=True)
    with (
        pytest.raises(ValueError, match="stop"),
        bound.held_directory(root) as directory,
        directory.child("child"),
    ):
        raise ValueError("stop")
    (root / "child").rename(root / "moved")
    root.rename(tmp_path / "released")


@pytest.mark.skipif(sys.platform != "win32", reason="Windows reparse attributes")
def test_a_child_with_an_unknown_reparse_tag_is_not_entered(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    (tmp_path / "child").mkdir()

    def status(directory: bound.Directory, name: str) -> os.stat_result:
        assert name == "child"
        return cast(
            os.stat_result,
            SimpleNamespace(
                st_mode=stat.S_IFDIR,
                st_file_attributes=stat.FILE_ATTRIBUTE_REPARSE_POINT,
                st_reparse_tag=0x80000000,
            ),
        )

    monkeypatch.setattr(bound.Directory, "status", status)
    with (
        bound.held_directory(tmp_path) as directory,
        pytest.raises(bound.MovedError, match="link"),
        directory.child("child"),
    ):
        pytest.fail("an unknown reparse point was entered")


def test_streamed_replacement_keeps_metadata_from_the_open_source(tmp_path: Path) -> None:
    source = tmp_path / "source"
    source.write_bytes(b"source")
    if sys.platform != "win32":
        source.chmod(0o640)
    os.utime(source, ns=(1_700_000_000_000_000_000, 1_700_000_100_000_000_000))
    metadata = source.stat()
    target = tmp_path / "deep" / "target"

    def write(output: BinaryIO) -> None:
        output.write(b"first")
        output.write(b"second")

    written = bound.replace_stream(target, write, None, metadata=metadata)
    assert target.read_bytes() == b"firstsecond"
    assert written.st_mtime_ns == metadata.st_mtime_ns
    assert target.stat().st_mtime_ns == metadata.st_mtime_ns
    if sys.platform != "win32":
        assert stat.S_IMODE(target.stat().st_mode) == 0o640


def test_failed_stream_leaves_the_original_and_no_temporary_file(tmp_path: Path) -> None:
    target = tmp_path / "target"
    target.write_bytes(b"original")
    before = target.stat()

    def write(output: BinaryIO) -> None:
        output.write(b"partial")
        raise OSError("copy stopped")

    with pytest.raises(OSError, match="copy stopped"):
        bound.replace_stream(target, write, (before.st_size, before.st_mtime_ns))
    assert target.read_bytes() == b"original"
    assert sorted(path.name for path in tmp_path.iterdir()) == ["target"]


def test_failed_metadata_leaves_the_original_and_no_temporary_file(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    target = tmp_path / "target"
    target.write_bytes(b"original")
    before = target.stat()

    def failed(*args: object, **kwargs: object) -> None:
        raise OSError("metadata failed")

    monkeypatch.setattr(os, "utime", failed)
    with pytest.raises(OSError, match="metadata failed"):
        bound.replace_stream(
            target,
            lambda output: output.write(b"copy"),
            (before.st_size, before.st_mtime_ns),
            metadata=before,
        )
    assert target.read_bytes() == b"original"
    assert sorted(path.name for path in tmp_path.iterdir()) == ["target"]


def test_read_only_copy_metadata_does_not_prevent_cleanup_after_publication_fails(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    source, target = tmp_path / "source", tmp_path / "target"
    source.write_bytes(b"copy")
    source.chmod(stat.S_IREAD)
    metadata = source.stat()
    target.write_bytes(b"original")
    before = target.stat()

    def failed(*args: object, **kwargs: object) -> None:
        raise OSError("publication failed")

    monkeypatch.setattr(os, "replace", failed)
    try:
        with pytest.raises(OSError, match="publication failed"):
            bound.replace_stream(
                target,
                lambda output: output.write(b"copy"),
                (before.st_size, before.st_mtime_ns),
                metadata=metadata,
            )
        assert target.read_bytes() == b"original"
        assert stat.S_IMODE(target.stat().st_mode) == stat.S_IMODE(before.st_mode)
        assert sorted(path.name for path in tmp_path.iterdir()) == ["source", "target"]
    finally:
        source.chmod(stat.S_IREAD | stat.S_IWRITE)


def test_a_temporary_file_is_removed_when_its_identity_cannot_be_read(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    target = tmp_path / "target"
    target.write_bytes(b"original")
    before = target.stat()

    def failed(descriptor: int) -> os.stat_result:
        raise OSError("identity unavailable")

    monkeypatch.setattr(os, "fstat", failed)
    with pytest.raises(OSError, match="identity unavailable"):
        bound.replace_stream(
            target,
            lambda output: output.write(b"copy"),
            (before.st_size, before.st_mtime_ns),
            metadata=before,
        )
    assert target.read_bytes() == b"original"
    assert sorted(path.name for path in tmp_path.iterdir()) == ["target"]


@pytest.mark.skipif(sys.platform != "win32", reason="Windows read-only cleanup")
def test_read_only_cleanup_does_not_change_a_replacement_inode(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    target, outside = tmp_path / "target", tmp_path / "outside"
    target.write_bytes(b"original")
    before = target.stat()
    outside.write_bytes(b"keep")
    outside.chmod(stat.S_IREAD)
    metadata = outside.stat()
    temporary: Path | None = None

    def replaced(source: str | Path, destination: str | Path) -> None:
        nonlocal temporary
        temporary = Path(source)
        temporary.chmod(stat.S_IREAD | stat.S_IWRITE)
        temporary.unlink()
        temporary.hardlink_to(outside)
        raise OSError("publication failed")

    monkeypatch.setattr(os, "replace", replaced)
    try:
        with pytest.raises(OSError, match="publication failed"):
            bound.replace_stream(
                target,
                lambda output: output.write(b"copy"),
                (before.st_size, before.st_mtime_ns),
                metadata=metadata,
            )
        assert target.read_bytes() == b"original"
        assert outside.read_bytes() == b"keep"
        assert not outside.stat().st_mode & stat.S_IWRITE
        assert stat.S_IMODE(target.stat().st_mode) == stat.S_IMODE(before.st_mode)
    finally:
        outside.chmod(stat.S_IREAD | stat.S_IWRITE)
        if temporary is not None:
            temporary.unlink(missing_ok=True)


def test_stream_replacement_cannot_follow_a_final_file_link(tmp_path: Path) -> None:
    # A hard link also names an outside inode; replacing its directory entry
    # must not truncate that inode as opening the destination with wb would.
    outside = tmp_path / "outside"
    outside.write_bytes(b"keep")
    target = tmp_path / "target"
    target.hardlink_to(outside)
    before = target.stat()
    bound.replace_stream(
        target, lambda output: output.write(b"copied"), (before.st_size, before.st_mtime_ns)
    )
    assert target.read_bytes() == b"copied"
    assert outside.read_bytes() == b"keep"
