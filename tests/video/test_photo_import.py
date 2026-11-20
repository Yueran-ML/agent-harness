"""Photos taken into the project in batches: a library of Apple Photos, and plans of files."""

import asyncio
from pathlib import Path
from typing import Any

import pytest

from columbina.video.apple_photos import read_library
from columbina.video.apple_photos.mapping import plan_library
from columbina.video.photo_import import (
    APPLE_EDIT,
    HIDDEN_ALBUM,
    Plan,
    PlannedAlbum,
    PlannedLook,
    PlannedPhoto,
    PlannedVideo,
    Progress,
    import_plan,
    taken_of,
)
from support.apple_library import CATALINA, SEQUOIA, Layout, made
from support.photo_studio import PhotoStudio

LAYOUTS = pytest.mark.parametrize("layout", [CATALINA, SEQUOIA], ids=["photos-5", "photos-10"])
UNIX_OF_2001 = 978307200


def original(uuid: str, ending: str = "jpeg") -> str:
    return f"originals/{uuid[0]}/{uuid}.{ending}"


def render(uuid: str, name: str) -> str:
    return f"resources/renders/{uuid[0]}/{uuid}{name}"


def pictures(folder: Path, *names: str) -> list[Path]:
    folder.mkdir(parents=True, exist_ok=True)
    made_ = [folder / name for name in names]
    for path in made_:
        path.write_bytes(b"a picture of a test")
    return made_


def names_of(photo: dict[str, Any]) -> list[str]:
    return [look["name"] for look in photo["versions"]]


@LAYOUTS
async def test_a_library_becomes_photos_versions_and_albums_as_the_plan_says(
    tmp_path: Path, layout: Layout
) -> None:
    root = tmp_path / "Mine.photoslibrary"
    with made(root, layout) as library:
        plain = library.asset(
            created=600_000_000.0,
            utc_offset=3600,
            zone="Europe/Paris",
            latitude=48.8566,
            longitude=2.3522,
            title="Tour",
            description="A caption",
            keywords=["Paris"],
            favorite=True,
        )
        edited = library.asset(adjusted=1, created=600_000_100.0)
        live = library.asset(subtype=2, adjusted=1, uti="public.heic", created=600_000_200.0)
        hidden = library.asset(hidden=True, created=600_000_300.0)
        video = library.asset(kind=1, created=600_000_400.0)
        library.asset(local=-1, original_name="IMG_9.HEIC")
        library.asset(folder="/Users/me/Pictures", file="IMG_8.JPG", original_name="IMG_8.JPG")
        unrendered = library.asset(adjusted=1, original_name="IMG_7.JPG")
        ada = library.person("Ada Lovelace")
        library.face(ada, plain)
        trips = library.folder("Trips", order=1024)
        library.album("Paris", [plain, edited], order=1024, parent=trips, places=[2048, 1024])
        library.album("Live", [live, video], order=2048)
        for uuid in (plain, edited, live, hidden, unrendered):
            library.put(original(uuid))
        library.put(f"originals/{live[0]}/{live}_3.mov")
        library.put(original(video, "mov"))
        library.put(render(edited, "_1_201_a.jpeg"))
        library.put(render(live, "_1_201_a.heic"))
        library.put(render(live, "_2_100_a.mov"))

    studio = PhotoStudio()
    report = await import_plan(
        studio, plan_library(read_library(root, include_hidden=True, people=True))
    )

    assert (report.photos, report.videos, report.already) == (5, 1, 0)
    assert {(one.name, one.kind) for one in report.left_out} == {
        ("IMG_9.HEIC", "icloud"),
        ("IMG_8.JPG", "referenced"),
    }
    assert any("IMG_7.JPG" in note and "render" in note for note in report.notes)
    first = studio.photo_of(root / original(plain))
    assert first["flag"] == "pick"
    assert first["keywords"] == ["Paris", "人物/Ada Lovelace"]
    assert (first["title"], first["caption"]) == ("Tour", "A caption")
    assert first["time"] == {"utc": 600_000_000 + UNIX_OF_2001, "offset": 60}
    assert first["place"] == {"latitude": 48.8566, "longitude": 2.3522}
    assert (names_of(first), first["version"]) == (["Version 1"], 0)
    second = studio.photo_of(root / original(edited))
    assert (names_of(second), second["version"]) == (["Version 1", APPLE_EDIT], 1)
    assert studio.path_of(second["versions"][1]["media"]) == root / render(edited, "_1_201_a.jpeg")
    third = studio.photo_of(root / original(live))
    assert studio.path_of(third["live_video"]) == root / f"originals/{live[0]}/{live}_3.mov"
    assert studio.path_of(third["versions"][1]["media"]) == root / render(live, "_1_201_a.heic")
    assert studio.path_of(third["versions"][1]["live_video"]) == root / render(live, "_2_100_a.mov")
    assert names_of(studio.photo_of(root / original(unrendered))) == ["Version 1"]
    ids = {studio.path_of(one["media"]): one["id"] for one in studio.photos()}
    trip, paris = studio.album("Trips"), studio.album("Paris")
    assert "parent" not in trip
    assert paris["parent"] == trip["id"]
    assert paris["photos"] == [ids[root / original(edited)], ids[root / original(plain)]]
    assert studio.album("Live")["photos"] == [ids[root / original(live)]]
    assert studio.album(HIDDEN_ALBUM)["photos"] == [ids[root / original(hidden)]]
    assert [one["name"] for one in studio.albums()] == ["Trips", "Paris", "Live", HIDDEN_ALBUM]
    movie = next(
        one for one in studio.state["media"] if one["path"] == str(root / original(video, "mov"))
    )
    assert all(one["media"] != movie["id"] for one in studio.photos())


async def test_the_raw_of_a_pair_is_a_version_or_the_original_or_is_told(tmp_path: Path) -> None:
    root = tmp_path / "Mine.photoslibrary"
    with made(root, CATALINA) as library:
        jpeg_first = library.asset()
        library.resource(jpeg_first, 17, filetype="com.adobe.raw-image")
        raw_first = library.asset(raw_original=True)
        library.resource(raw_first, 17, filetype="com.adobe.raw-image")
        unreadable = library.asset(original_name="IMG_3.JPG")
        library.resource(unreadable, 17, filetype="com.canon.cr2-raw-image")
        renamed = library.asset()
        library.resource(renamed, 17, filetype="com.example.new-raw-image")
        lost = library.asset(original_name="IMG_5.JPG")
        library.resource(lost, 17, filetype="com.adobe.raw-image")
        for uuid in (jpeg_first, raw_first, unreadable, renamed, lost):
            library.put(original(uuid))
        for uuid in (jpeg_first, raw_first, renamed):
            library.put(f"originals/{uuid[0]}/{uuid}_4.dng")
        library.put(f"originals/{unreadable[0]}/{unreadable}_4.cr2")

    studio = PhotoStudio()
    report = await import_plan(studio, plan_library(read_library(root)))

    assert report.photos == 5
    paired = studio.photo_of(root / original(jpeg_first))
    assert names_of(paired) == ["Version 1", "RAW"]
    assert studio.path_of(paired["versions"][1]["media"]).name == f"{jpeg_first}_4.dng"
    assert paired["version"] == 0
    raw = studio.photo_of(root / f"originals/{raw_first[0]}/{raw_first}_4.dng")
    assert names_of(raw) == ["Version 1", "JPEG"]
    assert studio.path_of(raw["versions"][1]["media"]) == root / original(raw_first)
    assert names_of(studio.photo_of(root / original(unreadable))) == ["Version 1"]
    assert any("IMG_3.JPG" in note and "_4.cr2" in note for note in report.notes)
    found = studio.photo_of(root / original(renamed))
    assert studio.path_of(found["versions"][1]["media"]).name == f"{renamed}_4.dng"
    assert any("IMG_5.JPG" in note and "not in the library" in note for note in report.notes)
    assert report.left_out == []


async def test_photos_go_in_batches_each_one_step_and_what_is_done_is_told(
    tmp_path: Path,
) -> None:
    files = pictures(tmp_path / "in", *(f"p{n}.jpg" for n in range(7)))
    keys = tuple(str(path) for path in files)
    plan = Plan(
        photos=tuple(PlannedPhoto(str(path), path.name, path) for path in files),
        albums=(PlannedAlbum("All", tuple(reversed(keys))),),
    )
    studio = PhotoStudio()
    told: list[Progress] = []

    report = await import_plan(studio, plan, batch=3, told=told.append)

    sizes = [
        sum(len(op["photos"]) for op in ops if op["op"] == "add_photos")
        for ops in studio.transactions
    ]
    assert sizes == [0, 3, 3, 1, 0]
    assert [ops[0]["op"] for ops in studio.transactions] == [
        "add_album",
        "add_media",
        "add_media",
        "add_media",
        "set_album",
    ]
    assert report.steps == 5
    assert [(one.phase, one.done, one.total) for one in told] == [
        ("albums", 1, 1),
        ("photos", 0, 7),
        ("photos", 3, 7),
        ("photos", 6, 7),
        ("photos", 7, 7),
        ("order", 1, 1),
    ]
    ids = {studio.path_of(one["media"]): one["id"] for one in studio.photos()}
    assert studio.album("All")["photos"] == [ids[path] for path in reversed(files)]


async def test_an_import_that_was_stopped_goes_on_and_one_run_again_adds_nothing(
    tmp_path: Path,
) -> None:
    files = pictures(tmp_path / "in", *(f"p{n}.jpg" for n in range(7)))
    plan = Plan(
        photos=tuple(PlannedPhoto(str(path), path.name, path) for path in files),
        albums=(
            PlannedAlbum("Twin", tuple(str(path) for path in files[:2])),
            PlannedAlbum("Twin", tuple(str(path) for path in files[2:])),
        ),
    )
    studio = PhotoStudio()
    studio.stop_at = 2

    with pytest.raises(asyncio.CancelledError):
        await import_plan(studio, plan, batch=3)

    assert len(studio.photos()) == 3
    studio.stop_at = None
    report = await import_plan(studio, plan, batch=3)
    assert (report.already, report.photos, report.albums) == (3, 4, 0)
    assert len(studio.photos()) == 7
    ids = {studio.path_of(one["media"]): one["id"] for one in studio.photos()}
    twins = [one for one in studio.albums() if one["name"] == "Twin"]
    assert [one["photos"] for one in twins] == [
        [ids[path] for path in files[:2]],
        [ids[path] for path in files[2:]],
    ]
    again = await import_plan(studio, plan, batch=3)
    assert (again.photos, again.already, again.albums, again.steps) == (0, 7, 0, 0)
    assert len(studio.media_paths()) == 7


async def test_files_that_cannot_be_imported_are_told_and_the_others_are_imported(
    tmp_path: Path,
) -> None:
    good, raw, movie, refused = pictures(
        tmp_path, "good.jpg", "IMG_1.CR2", "clip.mov", "refused.jpg"
    )
    gone = tmp_path / "gone.jpg"
    plan = Plan(
        photos=tuple(
            PlannedPhoto(str(path), path.name, path, title=path.stem)
            for path in (good, gone, raw, movie, refused)
        )
    )
    studio = PhotoStudio()
    studio.refuse = lambda ops: (
        "out_of_range"
        if any(
            placed["photo"].get("title") == "refused"
            for op in ops
            if op["op"] == "add_photos"
            for placed in op["photos"]
        )
        else None
    )

    report = await import_plan(studio, plan)

    assert [studio.path_of(one["media"]) for one in studio.photos()] == [good]
    assert {(one.name, one.kind) for one in report.left_out} == {
        ("gone.jpg", "missing"),
        ("IMG_1.CR2", "unreadable"),
        ("clip.mov", "not_still"),
        ("refused.jpg", "refused"),
    }
    assert report.photos == 1


async def test_a_look_or_live_video_that_cannot_be_read_leaves_the_photo_without_it(
    tmp_path: Path,
) -> None:
    photo, still_video = pictures(tmp_path, "photo.heic", "still.jpg")
    plan = Plan(
        photos=(
            PlannedPhoto(
                str(photo),
                photo.name,
                photo,
                live_video=still_video,
                looks=(PlannedLook(APPLE_EDIT, tmp_path / "missing.jpeg"),),
                current=1,
            ),
        )
    )
    studio = PhotoStudio()

    report = await import_plan(studio, plan)

    made_ = studio.photo_of(photo)
    assert "live_video" not in made_
    assert (names_of(made_), made_["version"]) == (["Version 1"], 0)
    assert len(report.notes) == 2


async def test_albums_keep_to_the_depth_and_names_that_the_engine_takes(tmp_path: Path) -> None:
    (deep_photo,) = pictures(tmp_path, "deep.jpg")
    album = PlannedAlbum("L18", (str(deep_photo),))
    for level in range(17, 0, -1):
        album = PlannedAlbum(f"L{level}", (), (album,))
    plan = Plan(
        photos=(PlannedPhoto(str(deep_photo), deep_photo.name, deep_photo),),
        albums=(album, PlannedAlbum("x" * 120)),
    )
    studio = PhotoStudio()

    report = await import_plan(studio, plan)

    names = [one["name"] for one in studio.albums()]
    assert names == [*(f"L{level}" for level in range(1, 17)), "x" * 100]
    assert studio.album("L16")["photos"] == [studio.photos()[0]["id"]]
    assert any("16 levels" in note for note in report.notes)


async def test_videos_are_media_once(tmp_path: Path) -> None:
    clip, other = pictures(tmp_path, "clip.mov", "other.mp4")
    plan = Plan(
        photos=(),
        videos=(PlannedVideo(str(clip), clip.name, clip), PlannedVideo(str(other), "o", other)),
    )
    studio = PhotoStudio()

    first = await import_plan(studio, plan)
    second = await import_plan(studio, plan)

    assert (first.videos, second.videos, second.steps) == (2, 0, 0)
    assert sorted(studio.media_paths()) == sorted([clip, other])
    assert studio.photos() == []


def test_the_time_of_a_photo_is_whole_seconds_and_minutes_of_offset() -> None:
    assert taken_of(1.9, 3600) == (1, 60)
    assert taken_of(-0.5, -16200) == (-1, -270)
    assert taken_of(10.0, None) == (10, None)
    assert taken_of(10.0, 19 * 3600) == (10, None)


async def test_a_batch_of_no_size_is_refused(tmp_path: Path) -> None:
    with pytest.raises(ValueError, match="one photo"):
        await import_plan(PhotoStudio(), Plan(photos=()), batch=0)
