"""Directory operations stay anchored until their caller finishes using them."""

import errno
import os
import stat
import sys
from pathlib import Path
from types import SimpleNamespace
from typing import BinaryIO, cast

import pytest

from columbina.fs import bound
from support.links import link_directory, link_file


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
            assert os.path.samestat(child.stat(), (root / "sub").stat())
            assert child.names() == ("file",)
            assert child.status("file").st_size == 3
            child.unlink("file")
        directory.unlink("sub", directory=True)
        assert directory.names() == ()
        with pytest.raises(FileNotFoundError):
            directory.unlink("missing")
    root.rename(tmp_path / "released")


@pytest.mark.parametrize("at_most", [0, 1, 5, 8, 100])
def test_directory_byte_reads_respect_the_limit_and_keep_the_file(
    tmp_path: Path, at_most: int
) -> None:
    payload = b"ab\x00\xff\r\ncd"
    target = tmp_path / "file"
    target.write_bytes(payload)
    before = target.stat()
    with bound.held_directory(tmp_path) as directory:
        assert os.path.samestat(directory.stat(), tmp_path.stat())
        assert stat.S_ISDIR(directory.stat().st_mode)
        assert directory.read_bytes("file", at_most) == payload[:at_most]
        assert directory.read_bytes("file", len(payload)) == payload
    assert target.read_bytes() == payload
    assert os.path.samestat(before, target.stat())


def test_directory_read_rejects_negative_limits_and_nonfiles(tmp_path: Path) -> None:
    (tmp_path / "file").write_bytes(b"keep")
    (tmp_path / "folder").mkdir()
    with bound.held_directory(tmp_path) as directory:
        with pytest.raises(ValueError, match="read limit cannot be negative"):
            directory.read_bytes("file", -1)
        with pytest.raises(bound.NotAFileError):
            directory.read_bytes("folder", 1)
        with pytest.raises(FileNotFoundError):
            directory.read_bytes("missing", 1)
        assert directory.read_bytes("file", 4) == b"keep"
    (tmp_path / "folder").rename(tmp_path / "released")


def test_directory_read_does_not_follow_a_file_link(tmp_path: Path) -> None:
    root = tmp_path / "root"
    root.mkdir()
    outside = tmp_path / "outside"
    outside.write_bytes(b"outside")
    link_file(root / "linked", outside)
    with bound.held_directory(root) as directory, pytest.raises(OSError, match="linked"):
        directory.read_bytes("linked", 100)
    assert outside.read_bytes() == b"outside"
    assert (root / "linked").is_symlink()


@pytest.mark.parametrize("payload", [b"", b"new\x00bytes\xff"])
def test_directory_write_new_creates_exact_bytes_and_releases_the_file(
    tmp_path: Path, payload: bytes
) -> None:
    with bound.held_directory(tmp_path) as directory:
        assert directory.write_new("created", payload) is None
        assert directory.read_bytes("created", len(payload) + 1) == payload
        assert directory.status("created").st_size == len(payload)
        (tmp_path / "created").rename(tmp_path / "released")
    assert (tmp_path / "released").read_bytes() == payload


@pytest.mark.parametrize("operation", ["read", "write"])
def test_directory_byte_operations_close_the_descriptor_if_stream_creation_fails(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch, operation: str
) -> None:
    target = tmp_path / "file"
    if operation == "read":
        target.write_bytes(b"keep")
    descriptors: list[int] = []

    def failed_stream(descriptor: int, mode: str) -> BinaryIO:
        assert mode == ("rb" if operation == "read" else "wb")
        descriptors.append(descriptor)
        raise OSError("stream creation failed")

    with bound.held_directory(tmp_path) as directory:
        with monkeypatch.context() as patch:
            patch.setattr(os, "fdopen", failed_stream)
            if operation == "read":
                with pytest.raises(OSError, match="stream creation failed"):
                    directory.read_bytes("file", 1)
            else:
                with pytest.raises(OSError, match="stream creation failed"):
                    directory.write_new("file", b"new")
        assert len(descriptors) == 1
        with pytest.raises(OSError, match=rf"\[(?:Errno {errno.EBADF}|WinError 6)\]") as closed:
            os.fstat(descriptors[0])
        assert closed.value.errno == errno.EBADF or getattr(closed.value, "winerror", None) == 6
        assert target.read_bytes() == (b"keep" if operation == "read" else b"")
        target.rename(tmp_path / "released")


@pytest.mark.parametrize("kind", ["file", "directory", "hardlink", "symlink"])
def test_directory_write_new_never_overwrites_an_existing_entry(tmp_path: Path, kind: str) -> None:
    root = tmp_path / "root"
    root.mkdir()
    outside = tmp_path / "outside"
    outside.write_bytes(b"keep outside")
    entry = root / "existing"
    if kind == "file":
        entry.write_bytes(b"keep file")
    elif kind == "directory":
        entry.mkdir()
        (entry / "marker").write_bytes(b"keep directory")
    elif kind == "hardlink":
        entry.hardlink_to(outside)
    else:
        link_file(entry, outside)
    before = entry.lstat()
    with bound.held_directory(root) as directory:
        with pytest.raises((FileExistsError, PermissionError)):
            directory.write_new("existing", b"replacement")
        assert directory.names() == ("existing",)
    assert os.path.samestat(before, entry.lstat())
    assert outside.read_bytes() == b"keep outside"
    if kind == "directory":
        assert (entry / "marker").read_bytes() == b"keep directory"
    elif kind == "file":
        assert entry.read_bytes() == b"keep file"
    else:
        assert entry.read_bytes() == b"keep outside"


def test_directory_byte_operations_reject_names_that_leave_the_held_directory(
    tmp_path: Path,
) -> None:
    root = tmp_path / "root"
    root.mkdir()
    outside = tmp_path / "outside"
    outside.write_bytes(b"keep")
    with bound.held_directory(root) as directory:
        for name in ("", ".", "..", "../outside", "nested/file", str(outside)):
            with pytest.raises(ValueError, match="one directory entry"):
                directory.read_bytes(name, 1)
            with pytest.raises(ValueError, match="one directory entry"):
                directory.write_new(name, b"replacement")
        assert directory.names() == ()
    assert outside.read_bytes() == b"keep"


def test_child_scope_rejects_a_directory_swapped_after_status(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    root = tmp_path / "root"
    original, replacement = root / "child", root / "replacement"
    original.mkdir(parents=True)
    replacement.mkdir()
    (original / "marker").write_bytes(b"original")
    (replacement / "marker").write_bytes(b"replacement")
    original_status = bound.Directory.status
    exchanged = False

    def status(directory: bound.Directory, name: str) -> os.stat_result:
        nonlocal exchanged
        before = original_status(directory, name)
        if directory.path == root and name == "child" and not exchanged:
            original.rename(root / "saved")
            replacement.rename(original)
            exchanged = True
        return before

    monkeypatch.setattr(bound.Directory, "status", status)
    with bound.held_directory(root) as directory:
        with (
            pytest.raises(bound.MovedError, match="changed while it was opened"),
            directory.child("child"),
        ):
            pytest.fail("the replacement directory was exposed to the caller")
        assert exchanged
        assert directory.names() == ("child", "saved")
        assert (root / "saved" / "marker").read_bytes() == b"original"
        assert (root / "child" / "marker").read_bytes() == b"replacement"
        # The rejected child must release its handle, even while its parent stays held.
        (root / "child").rename(root / "released-child")
    root.rename(tmp_path / "released-root")


@pytest.mark.skipif(sys.platform == "win32", reason="POSIX directory descriptors survive rename")
def test_directory_byte_operations_stay_on_the_held_inode_after_rename(tmp_path: Path) -> None:
    root, moved = tmp_path / "root", tmp_path / "moved"
    root.mkdir()
    (root / "file").write_bytes(b"original")
    with bound.held_directory(root) as directory:
        before = directory.stat()
        root.rename(moved)
        root.mkdir()
        (root / "file").write_bytes(b"replacement")
        assert os.path.samestat(before, directory.stat())
        assert os.path.samestat(directory.stat(), moved.stat())
        assert not os.path.samestat(directory.stat(), root.stat())
        assert directory.read_bytes("file", 100) == b"original"
        directory.write_new("created", b"anchored")
        assert (moved / "created").read_bytes() == b"anchored"
        assert not (root / "created").exists()
    assert (root / "file").read_bytes() == b"replacement"


def test_directory_byte_read_refuses_a_pipe_without_waiting_for_a_writer(tmp_path: Path) -> None:
    if sys.platform == "win32":
        pytest.skip("POSIX named pipes")
    os.mkfifo(tmp_path / "pipe")
    with bound.held_directory(tmp_path) as directory:
        with pytest.raises(bound.NotAFileError):
            directory.read_bytes("pipe", 1)
        directory.unlink("pipe")
        directory.write_new("regular", b"ok")
        assert directory.read_bytes("regular", 2) == b"ok"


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


def test_child_status_without_windows_attributes_still_checks_its_inode(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    child = tmp_path / "child"
    child.mkdir()
    (child / "marker").write_bytes(b"same inode")
    original_status = bound.Directory.status

    def status(directory: bound.Directory, name: str) -> os.stat_result:
        found = original_status(directory, name)
        return cast(
            os.stat_result,
            SimpleNamespace(st_mode=found.st_mode, st_dev=found.st_dev, st_ino=found.st_ino),
        )

    monkeypatch.setattr(bound.Directory, "status", status)
    with bound.held_directory(tmp_path) as directory, directory.child("child") as held:
        assert os.path.samestat(held.stat(), child.stat())
        assert held.read_bytes("marker", 100) == b"same inode"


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
