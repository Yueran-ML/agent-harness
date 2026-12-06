"""Files that are written whole or not at all, and kept through a crash: ``columbina.files``."""

import ast
import errno
import os
import sys
from pathlib import Path

import pytest

from columbina.files import replaced, synced
from support.links import link_file
from support.syncs import BARRIER, FULL, Asked, watched

POSIX = sys.platform != "win32"

ON_MACOS = pytest.mark.skipif(sys.platform != "darwin", reason="only macOS has F_FULLFSYNC")


def test_a_text_is_written_as_utf_8_with_line_feeds(tmp_path: Path) -> None:
    file = tmp_path / "a" / "b.json"

    replaced(file, "月\n")

    assert file.read_bytes() == "月\n".encode()


def test_bytes_are_written_as_they_are(tmp_path: Path) -> None:
    file = tmp_path / "picture.png"

    replaced(file, b"\x89PNG\r\n")

    assert file.read_bytes() == b"\x89PNG\r\n"


def test_the_file_that_was_there_is_put_in_its_place_and_nothing_is_left_beside_it(
    tmp_path: Path,
) -> None:
    file = tmp_path / "said.json"
    file.write_text("before", encoding="utf-8")

    replaced(file, "after")

    assert file.read_text(encoding="utf-8") == "after"
    assert sorted(path.name for path in tmp_path.iterdir()) == ["said.json"]


def test_a_file_that_cannot_be_put_in_its_place_leaves_the_place_as_it_was(
    tmp_path: Path,
) -> None:
    place = tmp_path / "said.json"
    place.mkdir()
    (place / "inside").write_text("kept", encoding="utf-8")

    # Each system says it in other words: a folder that is not empty, or no access.
    with pytest.raises(OSError):  # noqa: PT011
        replaced(place, "after")

    assert (place / "inside").read_text(encoding="utf-8") == "kept"
    assert sorted(path.name for path in tmp_path.iterdir()) == ["said.json"]


@pytest.mark.skipif(not POSIX, reason="only a system with modes says who may read a file")
def test_a_private_file_is_its_users_alone_and_another_is_as_the_system_makes_it(
    tmp_path: Path,
) -> None:
    replaced(tmp_path / "private", "secret", private=True)
    replaced(tmp_path / "open", "open")

    assert (tmp_path / "private").stat().st_mode & 0o777 == 0o600
    assert (tmp_path / "open").stat().st_mode & 0o777 == 0o666 & ~_umask()


def _umask() -> int:
    mask = os.umask(0)
    os.umask(mask)
    return mask


def test_where_the_file_is_a_link_the_file_that_it_leads_to_is_written(tmp_path: Path) -> None:
    real = tmp_path / "real.json"
    real.write_text("before", encoding="utf-8")
    link = tmp_path / "link.json"
    link_file(link, real)

    replaced(link, "after")

    assert link.is_symlink()
    assert real.read_text(encoding="utf-8") == "after"


# Syncs


def test_on_macos_the_disk_is_asked_to_put_what_its_cache_holds_on_the_medium(
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    asked = watched(monkeypatch, "darwin")

    synced(7)

    assert asked == [Asked("fcntl", 7, FULL)]


UNSUPPORTED = sorted({errno.ENOTSUP, errno.EOPNOTSUPP, errno.EINVAL, errno.ENOTTY})
"""What macOS answers where a file system cannot sync in the way that is asked. Linux has one
number for the first two."""

NAMES = [errno.errorcode[number] for number in UNSUPPORTED]


@pytest.mark.parametrize("refusal", UNSUPPORTED, ids=NAMES)
def test_on_macos_a_file_system_that_cannot_empty_the_cache_is_asked_for_a_barrier(
    monkeypatch: pytest.MonkeyPatch, refusal: int
) -> None:
    asked = watched(monkeypatch, "darwin", {FULL: refusal})

    synced(7)

    assert asked == [Asked("fcntl", 7, FULL), Asked("fcntl", 7, BARRIER)]


@pytest.mark.parametrize("refusal", UNSUPPORTED, ids=NAMES)
def test_on_macos_a_file_system_that_can_do_neither_is_synced_as_fsync_syncs(
    monkeypatch: pytest.MonkeyPatch, refusal: int
) -> None:
    asked = watched(monkeypatch, "darwin", {FULL: errno.ENOTSUP, BARRIER: refusal})

    synced(7)

    assert asked == [Asked("fcntl", 7, FULL), Asked("fcntl", 7, BARRIER), Asked("fsync", 7)]


@pytest.mark.parametrize(
    ("refused", "asked_before"),
    [
        pytest.param({FULL: errno.EIO}, [Asked("fcntl", 7, FULL)], id="the cache"),
        pytest.param(
            {FULL: errno.ENOTSUP, BARRIER: errno.EIO},
            [Asked("fcntl", 7, FULL), Asked("fcntl", 7, BARRIER)],
            id="the barrier",
        ),
    ],
)
def test_on_macos_any_other_failure_of_a_sync_is_raised_as_it_comes(
    monkeypatch: pytest.MonkeyPatch, refused: dict[int, int], asked_before: list[Asked]
) -> None:
    asked = watched(monkeypatch, "darwin", refused)

    # The words of the error differ from system to system, and its number does not.
    with pytest.raises(OSError) as failed:  # noqa: PT011
        synced(7)

    assert failed.value.errno == errno.EIO
    assert asked == asked_before


@pytest.mark.parametrize("platform", ["linux", "win32"], ids=["linux", "windows"])
def test_elsewhere_fsync_does_it_all(monkeypatch: pytest.MonkeyPatch, platform: str) -> None:
    asked = watched(monkeypatch, platform)

    synced(7)

    assert asked == [Asked("fsync", 7)]


def test_what_was_written_is_synced_on_this_machine(tmp_path: Path) -> None:
    path = tmp_path / "kept.jsonl"
    with path.open("wb") as file:
        file.write(b"kept\n")
        file.flush()

        synced(file.fileno())

    assert path.read_bytes() == b"kept\n"


@ON_MACOS
def test_on_this_mac_a_file_and_its_directory_are_synced_with_the_cache_of_the_disk(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    assert sys.platform == "darwin"
    import fcntl

    asked: list[int] = []
    really = fcntl.fcntl

    def asking(descriptor: int, command: int, argument: int = 0) -> int:
        asked.append(command)
        return really(descriptor, command, argument)

    monkeypatch.setattr(fcntl, "fcntl", asking)
    with (tmp_path / "kept").open("wb") as file:
        file.write(b"kept")
        file.flush()
        synced(file.fileno())
    directory = os.open(tmp_path, os.O_RDONLY)
    try:
        synced(directory)
    finally:
        os.close(directory)

    assert asked == [fcntl.F_FULLFSYNC, fcntl.F_FULLFSYNC]


SOURCE = Path(__file__).resolve().parents[1] / "src" / "columbina"
"""The package whose files are synced."""


def fsyncs(path: Path) -> list[int]:
    """The lines of a module that name ``os.fsync``, or import ``fsync`` from ``os``."""
    tree = ast.parse(path.read_text(encoding="utf-8"), filename=str(path))
    return [
        node.lineno
        for node in ast.walk(tree)
        if (
            isinstance(node, ast.Attribute)
            and node.attr == "fsync"
            and isinstance(node.value, ast.Name)
            and node.value.id == "os"
        )
        or (
            isinstance(node, ast.ImportFrom)
            and node.module == "os"
            and any(alias.name == "fsync" for alias in node.names)
        )
    ]


def test_every_sync_of_the_package_goes_through_synced() -> None:
    # On macOS os.fsync leaves what was written in the cache of the disk. Only synced asks more.
    found = {
        str(path.relative_to(SOURCE)): lines
        for path in sorted(SOURCE.rglob("*.py"))
        if path != SOURCE / "files.py" and (lines := fsyncs(path))
    }

    assert found == {}
    assert fsyncs(SOURCE / "files.py")
