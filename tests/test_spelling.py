"""How the disk spells a path: the names that it holds as it spells them, the rest as written."""

import ctypes
import sys
import unicodedata
from pathlib import Path
from types import SimpleNamespace

import pytest

from columbina import spelling
from columbina.spelling import real, spelled
from support.links import link_directory
from support.spellings import needs_accents_ignored, needs_case_ignored

ON_MACOS = pytest.mark.skipif(sys.platform != "darwin", reason="only macOS asks the disk")


@pytest.fixture
def top(tmp_path: Path) -> Path:
    directory = tmp_path / "Top"
    (directory / "Docs").mkdir(parents=True)
    (directory / "Docs" / "Notes.txt").write_text("notes", encoding="utf-8")
    return real(directory)


@ON_MACOS
@needs_case_ignored
def test_a_name_in_another_case_is_spelled_as_the_disk_spells_it(top: Path) -> None:
    assert spelled(top / "DOCS" / "notes.TXT") == top / "Docs" / "Notes.txt"


@ON_MACOS
@needs_case_ignored
def test_the_names_that_are_not_there_are_kept_as_they_are_written(top: Path) -> None:
    assert spelled(top / "docs" / "New" / "a.txt") == top / "Docs" / "New" / "a.txt"


@ON_MACOS
@needs_accents_ignored
def test_an_accent_is_spelled_the_way_the_disk_stores_it(top: Path) -> None:
    composed = "caf" + chr(0xE9)
    stored = unicodedata.normalize("NFD", composed)
    (top / stored).mkdir()

    assert spelled(top / composed / "a.txt") == top / stored / "a.txt"


def test_a_link_on_the_way_is_not_followed(top: Path) -> None:
    link_directory(top / "Link", top / "Docs")

    assert spelled(top / "LINK" / "notes.txt") == top / "LINK" / "notes.txt"


def test_a_path_that_is_not_whole_is_given_back_as_it_is() -> None:
    assert spelled(Path("DOCS/notes.txt")) == Path("DOCS/notes.txt")


def test_a_name_that_no_disk_can_hold_is_kept_as_it_is_written(top: Path) -> None:
    unheld = top / "Docs" / f"a{chr(0)}b.txt"

    assert spelled(unheld) == unheld


AS_WRITTEN = ["DOCS/notes.TXT", "docs/New/a.txt", "LINK/notes.txt"]


@pytest.mark.parametrize(
    ("platform", "found"),
    [
        pytest.param(
            "darwin",
            ["Docs/Notes.txt", "Docs/New/a.txt", "LINK/notes.txt"],
            marks=[ON_MACOS, needs_case_ignored],
            id="macos",
        ),
        pytest.param("linux", AS_WRITTEN, id="linux"),
        pytest.param("win32", AS_WRITTEN, id="windows"),
    ],
)
def test_the_disk_is_asked_on_macos_alone(
    top: Path, monkeypatch: pytest.MonkeyPatch, platform: str, found: list[str]
) -> None:
    link_directory(top / "Link", top / "Docs")
    monkeypatch.setattr(sys, "platform", platform)

    spellings = [spelled(top / written).relative_to(top).as_posix() for written in AS_WRITTEN]

    assert spellings == found
    assert spelled(Path("DOCS/notes.txt")) == Path("DOCS/notes.txt")


@ON_MACOS
def test_a_path_that_the_disk_says_nothing_about_is_given_back_as_it_is(
    top: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    def silent(path: Path) -> Path | None:
        return None

    monkeypatch.setattr(spelling, "_asked", silent)

    assert spelled(top / "DOCS") == top / "DOCS"


@ON_MACOS
def test_a_way_that_leads_elsewhere_when_the_disk_is_asked_is_given_back_as_it_is(
    top: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    def elsewhere(path: Path) -> Path | None:
        # As if a directory on the way became a link between the two looks.
        return path / "elsewhere"

    monkeypatch.setattr(spelling, "_asked", elsewhere)

    assert spelled(top / "DOCS") == top / "DOCS"


@ON_MACOS
@needs_case_ignored
def test_a_file_that_goes_away_before_the_disk_is_asked_is_given_back_as_it_is(
    top: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    libc = ctypes.CDLL(None)
    libc.realpath.argtypes = (ctypes.c_char_p, ctypes.c_char_p)
    libc.realpath.restype = ctypes.c_char_p

    def realpath(path: bytes, answer: ctypes.Array[ctypes.c_char]) -> bytes | None:
        # The file goes away between the look at the path and the question. The C library
        # then leaves in the answer the path where it stopped, spelled in part as the disk does.
        (top / "Docs" / "Notes.txt").unlink()
        return libc.realpath(path, answer)

    monkeypatch.setattr(spelling, "_libc", SimpleNamespace(realpath=realpath))

    assert spelled(top / "DOCS" / "NOTES.TXT") == top / "DOCS" / "NOTES.TXT"


@needs_case_ignored
def test_a_real_path_follows_the_links_and_has_the_spelling_of_the_disk(top: Path) -> None:
    link_directory(top / "Link", top / "DOCS")

    assert real(top / "link" / "notes.txt") == top / "Docs" / "Notes.txt"


def test_a_real_path_that_has_to_be_there_and_is_not_is_an_error(top: Path) -> None:
    assert real(top / "Gone") == top / "Gone"
    with pytest.raises(FileNotFoundError):
        real(top / "Gone", strict=True)
