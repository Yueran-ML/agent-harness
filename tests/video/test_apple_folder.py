"""A folder of pictures read with Apple's rules: live photos, edits, sidecars and albums."""

from pathlib import Path

import pytest

from columbina.video.apple_photos.files import Sidecar, picture_id, sidecar_of, video_id
from columbina.video.apple_photos.folder import plan_folder
from columbina.video.photo_import import APPLE_EDIT, PlannedAlbum, import_plan
from support.apple_files import heif_with, jpeg_with, movie_with, tiff_with, xmp
from support.photo_studio import PhotoStudio

LIVE = "6A1C8F2E-4B3D-4E5F-8A9B-0C1D2E3F4A5B"
OTHER = "0F1E2D3C-4B5A-4978-8695-A4B3C2D1E0F9"


def written(path: Path, data: bytes = b"made by a test") -> Path:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(data)
    return path


@pytest.mark.parametrize("order", ["MM", "II"])
def test_the_id_of_a_live_photo_is_read_from_a_jpeg(tmp_path: Path, order: str) -> None:
    said = written(tmp_path / "said.jpg", jpeg_with(LIVE, order="II" if order == "II" else "MM"))
    silent = written(tmp_path / "silent.jpg", jpeg_with(None))

    assert picture_id(said) == LIVE
    assert picture_id(silent) is None


@pytest.mark.parametrize("in_idat", [False, True], ids=["in-the-file", "in-idat"])
def test_the_id_of_a_live_photo_is_read_from_a_heif(tmp_path: Path, in_idat: bool) -> None:
    said = written(tmp_path / "said.heic", heif_with(LIVE, in_idat=in_idat))
    silent = written(tmp_path / "silent.heic", heif_with(None, in_idat=in_idat))

    assert picture_id(said) == LIVE
    assert picture_id(silent) is None


@pytest.mark.parametrize("full_meta", [False, True], ids=["quicktime", "mp4"])
def test_the_id_of_a_live_photo_is_read_from_a_movie(tmp_path: Path, full_meta: bool) -> None:
    said = written(tmp_path / "said.mov", movie_with(LIVE, full_meta=full_meta))
    silent = written(tmp_path / "silent.mov", movie_with(None, full_meta=full_meta))

    assert video_id(said) == LIVE
    assert video_id(silent) is None


def test_files_that_say_no_id_or_cannot_be_read_give_none(tmp_path: Path) -> None:
    whole = jpeg_with(LIVE)
    other_maker = b"\xff\xd8\xff\xe1" + (len(b"Exif\x00\x00") + 2 + 60).to_bytes(2, "big")
    cases = {
        "cut.jpg": whole[: len(whole) // 2],
        "plain.jpg": b"\xff\xd8\xff\xd9",
        "canon.jpg": b"\xff\xd8\xff\xe1"
        + (len(tiff_with(LIVE, maker=b"Canon\x00\x00\x00\x00\x00")) + 8).to_bytes(2, "big")
        + b"Exif\x00\x00"
        + tiff_with(LIVE, maker=b"Canon\x00\x00\x00\x00\x00"),
        "noise.jpg": other_maker + bytes(60),
        "text.heic": b"not a picture at all",
        "cut.heic": heif_with(LIVE)[:60],
        "cut.mov": movie_with(LIVE)[:-20],
        "huge.mov": (2**31).to_bytes(4, "big") + b"moov" + bytes(32),
    }
    for name, data in cases.items():
        path = written(tmp_path / name, data)
        found = video_id(path) if name.endswith(".mov") else picture_id(path)
        assert found is None, name
    assert picture_id(tmp_path / "gone.jpg") is None
    assert video_id(tmp_path / "gone.mov") is None


def test_a_sidecar_gives_keywords_a_title_a_caption_and_a_place(tmp_path: Path) -> None:
    attributes = written(
        tmp_path / "a.xmp",
        xmp(
            keywords=["Paris", "Été", "Paris"],
            title="La Tour",
            caption="Au soir & <tard>",
            latitude="48,51.396N",
            longitude="2,21.132E",
        ),
    )
    elements = written(
        tmp_path / "b.xmp",
        xmp(latitude="33,52,7.2S", longitude="151,12,30W", as_elements=True),
    )
    decimal = written(tmp_path / "c.xmp", xmp(latitude="-0.5", longitude="181"))

    first = sidecar_of(attributes)
    assert first is not None
    assert first.keywords == ("Paris", "Été")
    assert (first.title, first.caption) == ("La Tour", "Au soir & <tard>")
    assert first.place == pytest.approx((48.8566, 2.3522))
    second = sidecar_of(elements)
    assert second is not None
    assert second.place == pytest.approx((-(33 + 52 / 60 + 7.2 / 3600), -(151 + 12.5 / 60)))
    assert sidecar_of(decimal) == Sidecar()


def test_a_sidecar_that_could_hold_entities_or_cannot_be_read_gives_none(tmp_path: Path) -> None:
    entities = written(
        tmp_path / "laughs.xmp",
        b'<?xml version="1.0"?><!DOCTYPE x [<!ENTITY a "aaaa">]><x>&a;</x>',
    )
    broken = written(tmp_path / "broken.xmp", b"<x:xmpmeta><rdf:RDF>")
    large = written(tmp_path / "large.xmp", b" " * ((1 << 20) + 1))

    assert sidecar_of(entities) is None
    assert sidecar_of(broken) is None
    assert sidecar_of(large) is None
    assert sidecar_of(tmp_path / "gone.xmp") is None


def make_folder(root: Path) -> None:
    written(root / "IMG_0001.HEIC", heif_with(LIVE))
    written(root / "IMG_0001.MOV", movie_with(LIVE))
    written(root / "IMG_0002.JPG", jpeg_with(LIVE))
    written(root / "IMG_0002.MOV", movie_with(OTHER))
    written(root / "IMG_0003.HEIC")
    written(root / "IMG_0003.MOV")
    written(root / "IMG_0004.JPG")
    written(root / "IMG_E0004.JPG")
    written(root / "IMG_E0004.MOV")
    written(root / "IMG_0005.JPG")
    written(root / "IMG_0005 (Edited).JPG")
    written(root / "IMG_0005.AAE")
    written(root / "IMG_0006.JPG")
    written(root / "IMG_0006.xmp", xmp(keywords=["Sea"], title="Shore", latitude="10,30N"))
    written(root / "IMG_0007.HEIC")
    written(root / "IMG_0007.JPG")
    written(root / "IMG_E0099.JPG")
    written(root / "notes.txt")
    written(root / ".trash" / "IMG_0010.JPG")
    written(root / "Trip" / "IMG_0008.PNG")
    written(root / "Trip" / "Day 2" / "IMG_0009.jpg")
    written(root / "Trip" / "Day 2" / "clip.mp4")
    (root / "Empty").mkdir()


def test_a_folder_is_planned_with_apples_rules(tmp_path: Path) -> None:
    root = tmp_path / "From iPhone"
    make_folder(root)

    plan = plan_folder(root)

    by_name = {photo.name: photo for photo in plan.photos}
    assert sorted(by_name) == [
        "IMG_0001.HEIC",
        "IMG_0002.JPG",
        "IMG_0003.HEIC",
        "IMG_0004.JPG",
        "IMG_0005.JPG",
        "IMG_0006.JPG",
        "IMG_0007.HEIC",
        "IMG_0007.JPG",
        "IMG_E0099.JPG",
        "Trip/Day 2/IMG_0009.jpg",
        "Trip/IMG_0008.PNG",
    ]
    assert by_name["IMG_0001.HEIC"].live_video == root / "IMG_0001.MOV"
    assert by_name["IMG_0002.JPG"].live_video is None
    assert by_name["IMG_0003.HEIC"].live_video == root / "IMG_0003.MOV"
    fourth = by_name["IMG_0004.JPG"]
    assert fourth.looks[0].name == APPLE_EDIT
    assert (fourth.looks[0].still, fourth.looks[0].live_video) == (
        root / "IMG_E0004.JPG",
        root / "IMG_E0004.MOV",
    )
    assert fourth.current == 1
    assert by_name["IMG_0005.JPG"].looks[0].still == root / "IMG_0005 (Edited).JPG"
    sixth = by_name["IMG_0006.JPG"]
    assert (sixth.keywords, sixth.title, sixth.caption) == (("Sea",), "Shore", None)
    assert sixth.place is None
    assert by_name["IMG_E0099.JPG"].looks == ()
    assert [video.name for video in plan.videos] == ["IMG_0002.MOV", "Trip/Day 2/clip.mp4"]
    assert any("IMG_0002.JPG" in note and "different live" in note for note in plan.notes)
    (top,) = plan.albums
    assert top.name == "From iPhone"
    assert len(top.photos) == 9
    assert top.albums == (
        PlannedAlbum(
            "Trip",
            (str(root / "Trip" / "IMG_0008.PNG"),),
            (PlannedAlbum("Day 2", (str(root / "Trip" / "Day 2" / "IMG_0009.jpg"),)),),
        ),
    )
    assert plan_folder(root, albums=False).albums == ()
    with pytest.raises(NotADirectoryError):
        plan_folder(root / "IMG_0004.JPG")


async def test_a_folder_is_imported_as_it_was_planned(tmp_path: Path) -> None:
    root = tmp_path / "From iPhone"
    make_folder(root)
    studio = PhotoStudio()

    report = await import_plan(studio, plan_folder(root))

    assert report.photos == 11
    assert report.videos == 2
    live = studio.photo_of(root / "IMG_0001.HEIC")
    assert studio.path_of(live["live_video"]) == root / "IMG_0001.MOV"
    edited = studio.photo_of(root / "IMG_0004.JPG")
    assert [look["name"] for look in edited["versions"]] == ["Version 1", APPLE_EDIT]
    assert edited["version"] == 1
    assert studio.path_of(edited["versions"][1]["live_video"]) == root / "IMG_E0004.MOV"
    assert studio.photo_of(root / "IMG_0006.JPG")["keywords"] == ["Sea"]
    trip = studio.album("Trip")
    assert trip["parent"] == studio.album("From iPhone")["id"]
    assert studio.album("Day 2")["parent"] == trip["id"]
    assert all(not path.name.startswith("IMG_0010") for path in studio.media_paths())


APPLE_DOUBLE = b"\x00\x05\x16\x07\x00\x02\x00\x00" + b"Mac OS X        " + bytes(4096 - 24)
"""What macOS writes beside a file on a disk that cannot keep its attributes: their header."""


def test_what_macos_writes_beside_the_files_of_a_card_is_passed_over(tmp_path: Path) -> None:
    root = tmp_path / "DCIM"
    written(root / "IMG_0001.HEIC", heif_with(LIVE))
    written(root / "IMG_0001.MOV", movie_with(LIVE))
    written(root / "IMG_0002.JPG", jpeg_with(None))
    for name in ("._IMG_0001.HEIC", "._IMG_0001.MOV", "._IMG_0002.JPG", "._IMG_0002.xmp"):
        written(root / name, APPLE_DOUBLE)
    # Another name that begins with a dot is the user's own, as it always was.
    written(root / ".cover.jpg", jpeg_with(None))

    plan = plan_folder(root)

    assert [(photo.name, photo.live_video) for photo in plan.photos] == [
        (".cover.jpg", None),
        ("IMG_0001.HEIC", root / "IMG_0001.MOV"),
        ("IMG_0002.JPG", None),
    ]
    assert plan.videos == ()
    assert plan.notes == ()
