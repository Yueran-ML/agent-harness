"""The reader of Apple Photos libraries, on libraries that the tests make, of two versions."""

import sqlite3
from dataclasses import replace
from datetime import UTC, datetime, timedelta
from pathlib import Path
from typing import Any

import pytest

from columbina.video.apple_photos import (
    Album,
    AppleLibrary,
    AppleLibraryError,
    Asset,
    Folder,
    LeftOut,
    Location,
    read_library,
)
from support.apple_library import CATALINA, SEQUOIA, Layout, made

LAYOUTS = pytest.mark.parametrize("layout", [CATALINA, SEQUOIA], ids=["photos-5", "photos-10"])


def by_uuid(library: AppleLibrary) -> dict[str, Asset]:
    return {asset.uuid: asset for asset in library.assets}


def shown(items: tuple[Album | Folder, ...]) -> list[object]:
    """Albums as their titles, folders as their titles with what is in them."""
    return [
        (item.title, shown(item.items)) if isinstance(item, Folder) else item.title
        for item in items
    ]


def contents(library: AppleLibrary) -> dict[str, tuple[str, ...]]:
    return {album.title: album.assets for _, album in library.walk()}


@LAYOUTS
def test_albums_and_folders_are_a_tree_in_the_order_of_the_sidebar(
    tmp_path: Path, layout: Layout
) -> None:
    root = tmp_path / "Mine.photoslibrary"
    with made(root, layout) as library:
        one = library.asset(created=3.0, title="banana")
        two = library.asset(created=1.0, title="Apple")
        three = library.asset(created=2.0, title="cherry")
        everything = [one, two, three]
        library.album("Trips", everything, order=3072, places=[3072, 1024, 2048])
        family = library.folder("Family", order=2048)
        inner = library.folder("Inner", order=1024, parent=family)
        library.album("Oldest", everything, order=1024, parent=inner, sort=1, ascending=1)
        library.album("Newest", everything, order=2048, parent=family, sort=1, ascending=0)
        library.album("Titles", everything, order=3072, parent=family, sort=5)
        library.album("First", order=1024)
        library.album("Gone", everything, order=500, trashed=1)
        bin_ = library.collection(4000, "Bin", parent=library.top, order=600, trashed=1)
        library.album("In the bin", everything, order=1024, parent=bin_)
        for kind, title in [(1507, "Smart"), (1505, "Shared"), (1508, "Book"), (1506, None)]:
            library.album(title or "", everything, order=100, kind=kind)
        library.collection(4001, None, parent=library.top, order=50)

    read = read_library(root)

    assert shown(read.albums) == [
        "First",
        ("Family", [("Inner", ["Oldest"]), "Newest", "Titles"]),
        "Trips",
    ]
    assert [(folders, album.title) for folders, album in read.walk()] == [
        ((), "First"),
        (("Family", "Inner"), "Oldest"),
        (("Family",), "Newest"),
        (("Family",), "Titles"),
        ((), "Trips"),
    ]
    assert contents(read) == {
        "First": (),
        "Oldest": (two, three, one),
        "Newest": (one, three, two),
        "Titles": (two, one, three),
        "Trips": (two, three, one),
    }


@LAYOUTS
def test_an_album_sorted_by_date_keeps_its_hand_order_between_equal_times(
    tmp_path: Path, layout: Layout
) -> None:
    root = tmp_path / "Mine.photoslibrary"
    with made(root, layout) as library:
        late = library.asset(created=9.0)
        first = library.asset(created=5.0)
        second = library.asset(created=5.0)
        undated = library.asset(created=None)
        library.album("By date", [second, late, first, undated], order=1, sort=1, ascending=1)
        library.album("Unknown sort", [late, first], order=2, sort=7)

    read = contents(read_library(root))

    assert read["By date"] == (undated, second, first, late)
    assert read["Unknown sort"] == (late, first)


@LAYOUTS
def test_keywords_titles_and_captions(tmp_path: Path, layout: Layout) -> None:
    root = tmp_path / "Mine.photoslibrary"
    with made(root, layout) as library:
        tagged = library.asset(
            keywords=["Zoo", "apple", "Été"],
            title="Café",
            description="A caption",
            original_name="IMG_0001.HEIC",
        )
        other = library.asset(keywords=["apple"], title="")
        bare = library.asset()

    assets = by_uuid(read_library(root))

    assert assets[tagged].keywords == ("apple", "Zoo", "Été")
    assert assets[tagged].title == "Café"
    assert assets[tagged].description == "A caption"
    assert assets[tagged].original_name == "IMG_0001.HEIC"
    assert assets[other].keywords == ("apple",)
    assert assets[other].title is None
    assert assets[bare].keywords == ()
    assert assets[bare].description is None


@LAYOUTS
def test_favourites_are_kept_hidden_ones_on_request_and_deleted_ones_never(
    tmp_path: Path, layout: Layout
) -> None:
    root = tmp_path / "Mine.photoslibrary"
    with made(root, layout) as library:
        favourite = library.asset(favorite=True)
        plain = library.asset()
        hidden = library.asset(hidden=True)
        deleted = library.asset(trashed=1)
        hidden_and_deleted = library.asset(trashed=1, hidden=True)
        library.album("All", [favourite, plain, hidden, deleted, hidden_and_deleted], order=1)

    shown_only = read_library(root)
    with_hidden = read_library(root, include_hidden=True)

    assert set(by_uuid(shown_only)) == {favourite, plain}
    assert by_uuid(shown_only)[favourite].favorite
    assert not by_uuid(shown_only)[plain].favorite
    assert contents(shown_only)["All"] == (favourite, plain)
    assert set(by_uuid(with_hidden)) == {favourite, plain, hidden}
    assert by_uuid(with_hidden)[hidden].hidden
    assert not by_uuid(with_hidden)[plain].hidden
    assert contents(with_hidden)["All"] == (favourite, plain, hidden)


@LAYOUTS
def test_a_burst_gives_only_its_picked_and_key_frames(tmp_path: Path, layout: Layout) -> None:
    root = tmp_path / "Mine.photoslibrary"
    burst = "BBBBBBBB-0000-4000-8000-000000000001"
    with made(root, layout) as library:
        key = library.asset(burst=burst, pick=4 | 16 | 32)
        picked = library.asset(burst=burst, pick=8)
        passed_over = library.asset(burst=burst, pick=2)
        default_only = library.asset(burst=burst, pick=4)
        alone = library.asset(burst="BBBBBBBB-0000-4000-8000-000000000002", pick=0)
        unpicked = library.asset(burst="BBBBBBBB-0000-4000-8000-000000000003", pick=None)
        plain = library.asset()
        library.album("Burst", [passed_over, picked, key, default_only], order=1)

    read = read_library(root)

    assert set(by_uuid(read)) == {key, picked, alone, unpicked, plain}
    assert contents(read)["Burst"] == (picked, key)


@LAYOUTS
def test_apples_renders_are_found_and_live_videos_named(tmp_path: Path, layout: Layout) -> None:
    root = tmp_path / "Mine.photoslibrary"

    def renders(uuid: str, name: str) -> str:
        return f"resources/renders/{uuid[0]}/{uuid}{name}"

    with made(root, layout) as library:
        heic = library.asset(adjusted=1, uti="public.heic")
        library.put(renders(heic, "_1_201_a.heic"))
        jpeg = library.asset(adjusted=1)
        library.put(renders(jpeg, "_1_201_a.jpeg"))
        both = library.asset(adjusted=1, uti="public.heic")
        library.put(renders(both, "_1_201_a.heic"))
        library.put(renders(both, "_1_201_a.jpeg"))
        unrendered = library.asset(adjusted=1)
        stale = library.asset(adjusted=0)
        library.put(renders(stale, "_1_201_a.jpeg"))
        video = library.asset(kind=1, adjusted=1, uti="com.apple.quicktime-movie")
        library.put(renders(video, "_2_0_a.mov"))
        live = library.asset(subtype=2, adjusted=1, uti="public.heic")
        library.put(renders(live, "_1_201_a.heic"))
        library.put(renders(live, "_2_100_a.mov"))
        still_live = library.asset(subtype=2, file="IMG_0003.HEIC")

    read = read_library(root)
    assets = by_uuid(read)

    assert assets[heic].edited == renders(heic, "_1_201_a.heic")
    assert assets[jpeg].edited == renders(jpeg, "_1_201_a.jpeg")
    preferred = "_1_201_a.heic" if layout is SEQUOIA else "_1_201_a.jpeg"
    assert assets[both].edited == renders(both, preferred)
    assert assets[unrendered].adjusted
    assert assets[unrendered].edited is None
    assert not assets[stale].adjusted
    assert assets[stale].edited is None
    assert assets[video].kind == "video"
    assert assets[video].edited == renders(video, "_2_0_a.mov")
    assert assets[video].live_video is None
    assert assets[live].live_video == f"originals/{live[0]}/{live}_3.mov"
    assert assets[live].edited_live_video == renders(live, "_2_100_a.mov")
    assert assets[still_live].live_video == f"originals/{still_live[0]}/IMG_0003_3.mov"
    assert assets[still_live].edited_live_video is None
    assert assets[jpeg].live_video is None
    edited = assets[heic].edited
    assert edited is not None
    assert read.located(edited) == root / "resources" / "renders" / heic[0] / f"{heic}_1_201_a.heic"
    assert read.located(assets[jpeg].original).is_relative_to(root / "originals")


@LAYOUTS
def test_time_counts_from_2001_with_the_offset_of_the_place(tmp_path: Path, layout: Layout) -> None:
    root = tmp_path / "Mine.photoslibrary"
    with made(root, layout) as library:
        start = library.asset(created=0.0, utc_offset=0, zone="GMT")
        adelaide = library.asset(created=519637736.518, utc_offset=34200, zone="Australia/Adelaide")
        before = library.asset(created=-86400.0, utc_offset=-14400, zone="GMT-0400")
        unknown = library.asset(created=None, utc_offset=None, zone=None)
        far = library.asset(created=123456789012345.0)
        odd = library.asset(created=60.0, utc_offset=90000)

    assets = by_uuid(read_library(root))

    assert assets[start].captured == datetime(2001, 1, 1, tzinfo=UTC)
    there = assets[adelaide]
    captured = there.captured
    assert captured == datetime(2017, 6, 20, 7, 48, 56, 518000, tzinfo=UTC)
    assert captured is not None
    assert captured.timestamp() == pytest.approx(519637736.518 + 978307200, abs=1e-3)
    assert there.utc_offset == 34200
    assert there.time_zone == "Australia/Adelaide"
    local = there.captured_local
    assert local is not None
    assert local == captured
    assert local.utcoffset() == timedelta(hours=9, minutes=30)
    assert (local.hour, local.minute, local.second) == (17, 18, 56)
    assert assets[before].captured == datetime(2000, 12, 31, tzinfo=UTC)
    assert assets[before].time_zone == "GMT-0400"
    assert assets[unknown].captured is None
    assert assets[unknown].captured_local is None
    assert assets[unknown].utc_offset is None
    assert assets[unknown].time_zone is None
    assert assets[far].captured is None
    assert assets[odd].utc_offset is None
    assert assets[odd].captured_local == datetime(2001, 1, 1, 0, 1, tzinfo=UTC)


@LAYOUTS
def test_a_place_is_given_only_where_photos_has_one(tmp_path: Path, layout: Layout) -> None:
    root = tmp_path / "Mine.photoslibrary"
    with made(root, layout) as library:
        paris = library.asset(latitude=48.8566, longitude=2.3522)
        none = library.asset()
        null = library.asset(latitude=None, longitude=None)
        off_the_globe = library.asset(latitude=95.0, longitude=10.0)
        dateline = library.asset(latitude=-17.0, longitude=-180.0)

    assets = by_uuid(read_library(root))

    assert assets[paris].location == Location(48.8566, 2.3522)
    assert assets[none].location is None
    assert assets[null].location is None
    assert assets[off_the_globe].location is None
    assert assets[dateline].location == Location(-17.0, -180.0)
    assert (assets[paris].width, assets[paris].height) == (4032, 3024)


@LAYOUTS
def test_referenced_originals_and_originals_kept_in_icloud(tmp_path: Path, layout: Layout) -> None:
    root = tmp_path / "Mine.photoslibrary"
    with made(root, layout) as library:
        referenced = library.asset(
            folder="/Users/me/Pictures/Trip", file="IMG 1.JPG", local=-1, original_name="IMG 1.JPG"
        )
        odd_name = library.asset(folder="/Users/me/Pictures", file="What? <1>.jpg")
        live = library.asset(folder="/Volumes/Photos/2019", file="IMG_2.HEIC", subtype=2)
        library.resource(live, 18, volume="Photos", path="2019/IMG_2.MOV")
        unbookmarked = library.asset(folder="/Volumes/Photos/2019", file="IMG_3.HEIC", subtype=2)
        in_icloud = library.asset(local=-1)
        unknown = library.asset(local=None)
        here = library.asset(local=1)

    read = read_library(root)
    assets = by_uuid(read)

    assert assets[referenced].referenced
    assert assets[referenced].original == "/Users/me/Pictures/Trip/IMG 1.JPG"
    assert not assets[referenced].cloud_only
    assert assets[odd_name].original == "/Users/me/Pictures/What? <1>.jpg"
    assert assets[live].live_video == "/Volumes/Photos/2019/IMG_2.MOV"
    assert assets[unbookmarked].live_video is None
    assert assets[in_icloud].cloud_only
    assert not assets[in_icloud].referenced
    assert assets[in_icloud].original == f"originals/{in_icloud[0]}/{in_icloud}.jpeg"
    assert assets[unknown].cloud_only
    assert not assets[here].cloud_only
    assert read.left_out == ()
    with pytest.raises(ValueError, match="path of the Mac"):
        read.located(assets[referenced].original)


@LAYOUTS
def test_the_raw_half_of_a_pair_is_named_beside_its_original(
    tmp_path: Path, layout: Layout
) -> None:
    """Photos 5 keeps types as identifiers, Photos 10 as codes; neither file is on disk."""
    root = tmp_path / "Mine.photoslibrary"
    stored = {
        "com.canon.cr2-raw-image": "11",
        "com.nikon.raw-image": "17",
        "com.canon.cr3-raw-image": "_com.canon.cr3-raw-image",
        "com.example.new-raw-image": "_com.example.new-raw-image",
    }

    def kept(raw_type: str) -> str:
        return stored[raw_type] if layout is SEQUOIA else raw_type

    with made(root, layout) as library:
        jpeg_first = library.asset()
        library.resource(jpeg_first, 17, filetype=kept("com.canon.cr2-raw-image"))
        raw_first = library.asset(raw_original=True)
        library.resource(raw_first, 17, filetype=kept("com.nikon.raw-image"))
        newer = library.asset(file="IMG_0007.JPG")
        library.resource(newer, 17, filetype=kept("com.canon.cr3-raw-image"))
        unknown = library.asset()
        library.resource(unknown, 17, filetype=kept("com.example.new-raw-image"))
        untyped = library.asset()
        library.resource(untyped, 17)
        referenced = library.asset(folder="/Users/me/Pictures", file="IMG_5.JPG", local=-1)
        library.resource(
            referenced,
            17,
            filetype=kept("com.canon.cr2-raw-image"),
            volume="Macintosh HD",
            path="Users/me/Pictures/IMG_5.CR2",
        )
        alone = library.asset(file="IMG_8.dng", uti="com.adobe.raw-image", raw_original=True)

    assets = by_uuid(read_library(root))

    assert assets[jpeg_first].raw == f"originals/{jpeg_first[0]}/{jpeg_first}_4.cr2"
    assert assets[jpeg_first].raw_type == "com.canon.cr2-raw-image"
    assert not assets[jpeg_first].raw_original
    assert assets[jpeg_first].original == f"originals/{jpeg_first[0]}/{jpeg_first}.jpeg"
    assert assets[raw_first].raw == f"originals/{raw_first[0]}/{raw_first}_4.nef"
    assert assets[raw_first].raw_original
    assert assets[newer].raw == f"originals/{newer[0]}/IMG_0007_4.cr3"
    assert assets[newer].raw_type == "com.canon.cr3-raw-image"
    assert assets[unknown].raw is None
    assert assets[unknown].raw_type == "com.example.new-raw-image"
    assert (assets[untyped].raw, assets[untyped].raw_type) == (None, None)
    assert assets[referenced].referenced
    assert assets[referenced].raw == "/Volumes/Macintosh HD/Users/me/Pictures/IMG_5.CR2"
    assert assets[referenced].raw_type == "com.canon.cr2-raw-image"
    assert (assets[alone].raw, assets[alone].raw_type) == (None, None)
    assert not assets[alone].raw_original
    assert not (root / "originals").exists()


def test_a_code_of_photos_that_is_no_raw_type_gives_no_raw(tmp_path: Path) -> None:
    root = tmp_path / "Mine.photoslibrary"
    with made(root, SEQUOIA) as library:
        newer_code = library.asset()
        library.resource(newer_code, 17, filetype="40")
        numbered = library.asset()
        library.resource(numbered, 17, filetype="21")

    assets = by_uuid(read_library(root))

    assert (assets[newer_code].raw, assets[newer_code].raw_type) == (None, None)
    assert assets[numbered].raw == f"originals/{numbered[0]}/{numbered}_4.raf"
    assert assets[numbered].raw_type == "com.fuji.raw-image"


@LAYOUTS
def test_assets_that_cannot_be_read_are_left_out_and_told(tmp_path: Path, layout: Layout) -> None:
    root = tmp_path / "Mine.photoslibrary"
    with made(root, layout) as library:
        good = library.asset()
        strange = library.asset(kind=3)
        climbing = library.asset(folder="..", file="x.jpeg")
        nested = library.asset(file="a/b.jpeg")
        nameless = library.asset(file="")
        library.asset("not-a-uuid")

    read = read_library(root)

    assert [asset.uuid for asset in read.assets] == [good]
    assert [one.uuid for one in read.left_out] == [
        strange,
        climbing,
        nested,
        nameless,
        "not-a-uuid",
    ]
    reasons = {one.uuid: one.reason for one in read.left_out}
    assert "kind is 3" in reasons[strange]
    assert "../x.jpeg" in reasons[climbing]
    assert "a/b.jpeg" in reasons[nested]
    assert "no file" in reasons[nameless]
    assert read.left_out[-1] == LeftOut("not-a-uuid", "its id in Photos is not a UUID")


@LAYOUTS
def test_people_are_read_only_on_request_and_only_with_a_name(
    tmp_path: Path, layout: Layout
) -> None:
    root = tmp_path / "Mine.photoslibrary"
    with made(root, layout) as library:
        ada = library.person("Ada Lovelace", "Ada")
        bob = library.person(None, "Bob")
        nobody = library.person("", None)
        blank = library.person("  ", "")
        group = library.asset()
        for person in (ada, bob, nobody, blank, ada):
            library.face(person, group)
        alone = library.asset()

    without = by_uuid(read_library(root))
    with_people = by_uuid(read_library(root, people=True))

    assert without[group].people == ()
    assert with_people[group].people == ("Ada Lovelace", "Bob")
    assert with_people[alone].people == ()


@LAYOUTS
def test_the_tables_of_people_are_needed_only_when_people_are_asked_for(
    tmp_path: Path, layout: Layout
) -> None:
    root = tmp_path / "Mine.photoslibrary"
    with made(root, layout, without=("ZPERSON", "ZDETECTEDFACE")) as library:
        mine = library.asset()

    assert [asset.uuid for asset in read_library(root).assets] == [mine]
    with pytest.raises(AppleLibraryError, match="there is no table ZPERSON"):
        read_library(root, people=True)


@LAYOUTS
def test_shared_albums_and_icloud_links_are_not_of_the_library(
    tmp_path: Path, layout: Layout
) -> None:
    root = tmp_path / "Mine.photoslibrary"
    with made(root, layout) as library:
        mine = library.asset()
        library.asset(shared=True)
        library.asset(moment=True)

    assert [asset.uuid for asset in read_library(root).assets] == [mine]


def test_shared_with_you_is_read_once_it_is_saved_to_the_library(tmp_path: Path) -> None:
    root = tmp_path / "Mine.photoslibrary"
    with made(root, SEQUOIA) as library:
        mine = library.asset()
        library.asset(syndication="message", saved=0)
        saved = library.asset(syndication="message", saved=1)

    assert {asset.uuid for asset in read_library(root).assets} == {mine, saved}


def test_the_join_tables_are_named_by_the_entities_of_the_library(tmp_path: Path) -> None:
    """A library numbered unlike osxphotos's table is read by the numbers of Z_PRIMARYKEY."""
    root = tmp_path / "Mine.photoslibrary"
    renumbered = replace(
        SEQUOIA,
        entities=tuple(
            (name, 31 if name == "Album" else number, parent)
            for name, number, parent in SEQUOIA.entities
        ),
        album=31,
    )
    with made(root, renumbered) as library:
        mine = library.asset(keywords=["kept"])
        library.album("Renumbered", [mine], order=1)

    read = read_library(root)

    assert (read.photos, read.macos) == ("10", "15")
    assert contents(read) == {"Renumbered": (mine,)}
    assert by_uuid(read)[mine].keywords == ("kept",)


def test_the_names_of_osxphotos_are_used_where_the_entities_say_too_little(
    tmp_path: Path,
) -> None:
    root = tmp_path / "Mine.photoslibrary"
    unlisted = replace(
        SEQUOIA,
        entities=tuple(entity for entity in SEQUOIA.entities if entity[0] != "Keyword"),
    )
    with made(root, unlisted) as library:
        mine = library.asset(keywords=["kept"])

    assert by_uuid(read_library(root))[mine].keywords == ("kept",)


def test_a_version_newer_than_osxphotos_knows_is_read_when_every_name_is_there(
    tmp_path: Path,
) -> None:
    root = tmp_path / "Mine.photoslibrary"
    with made(root, replace(SEQUOIA, model=280_000_000)) as library:
        mine = library.asset(adjusted=2)
        library.album("New", [mine], order=1)

    read = read_library(root)

    assert (read.model, read.photos, read.macos) == (280_000_000, None, None)
    assert by_uuid(read)[mine].adjusted
    assert contents(read) == {"New": (mine,)}


@pytest.mark.parametrize(
    ("layout", "without", "told"),
    [
        (
            CATALINA,
            "ZGENERICALBUM.Z_FOK_PARENTFOLDER",
            ["Photos 5 of macOS 10.15 (model 13703)", "column ZGENERICALBUM.Z_FOK_PARENTFOLDER"],
        ),
        (
            SEQUOIA,
            "Z_30ASSETS",
            ["Photos 10 of macOS 15 (model 18301)", "there is no table Z_30ASSETS"],
        ),
        (
            replace(SEQUOIA, model=280_000_000),
            "ZASSET.ZADJUSTMENTSSTATE",
            ["does not know (model 280000000)", "column ZASSET.ZADJUSTMENTSSTATE"],
        ),
        (CATALINA, "Z_METADATA", ["no table Z_METADATA"]),
    ],
    ids=["column", "join-table", "newer-version", "metadata"],
)
def test_a_database_unlike_its_version_is_refused_with_what_is_missing(
    tmp_path: Path, layout: Layout, without: str, told: list[str]
) -> None:
    root = tmp_path / "Mine.photoslibrary"
    with made(root, layout, without=(without,)) as library:
        library.asset()

    with pytest.raises(AppleLibraryError) as raised:
        read_library(root)

    for words in told:
        assert words in str(raised.value)


@pytest.mark.parametrize(
    ("metadata", "told"),
    [
        ({"Other": 1}, "holds no PLModelVersion"),
        ({"PLModelVersion": True}, "holds no PLModelVersion"),
        ({"PLModelVersion": 4025}, "older than Photos 5"),
    ],
    ids=["none", "not-a-number", "photos-4"],
)
def test_the_version_of_the_library_must_be_that_of_photos_5_or_later(
    tmp_path: Path, metadata: dict[str, object], told: str
) -> None:
    root = tmp_path / "Mine.photoslibrary"
    with made(root, CATALINA, metadata=metadata):
        pass

    with pytest.raises(AppleLibraryError, match=told):
        read_library(root)


def test_a_version_written_as_text_is_read(tmp_path: Path) -> None:
    root = tmp_path / "Mine.photoslibrary"
    with made(root, CATALINA, metadata={"PLModelVersion": "13703"}) as library:
        mine = library.asset()

    read = read_library(root)

    assert (read.model, read.photos) == (13703, "5")
    assert [asset.uuid for asset in read.assets] == [mine]


def test_a_library_with_two_top_folders_of_albums_is_refused(tmp_path: Path) -> None:
    root = tmp_path / "Mine.photoslibrary"
    with made(root, CATALINA) as library:
        library.collection(3999, None, parent=None, order=None)

    with pytest.raises(AppleLibraryError, match="2 top folders"):
        read_library(root)


def test_libraries_of_photos_4_and_folders_that_are_no_library_are_refused(
    tmp_path: Path,
) -> None:
    old = tmp_path / "Old.photoslibrary"
    (old / "Masters" / "2018").mkdir(parents=True)
    (old / "database").mkdir()
    (old / "database" / "photos.db").write_bytes(b"")
    plain = tmp_path / "Pictures"
    plain.mkdir()
    file = tmp_path / "picture.jpeg"
    file.write_bytes(b"")
    garbage = tmp_path / "Broken.photoslibrary"
    (garbage / "database").mkdir(parents=True)
    (garbage / "database" / "Photos.sqlite").write_bytes(b"not a database at all" * 100)

    with pytest.raises(AppleLibraryError, match="Photos 4 or earlier"):
        read_library(old)
    with pytest.raises(AppleLibraryError, match="not a Photos library"):
        read_library(plain)
    with pytest.raises(AppleLibraryError, match="not a folder"):
        read_library(file)
    with pytest.raises(AppleLibraryError, match="could not be read"):
        read_library(garbage)


@pytest.mark.parametrize("wal", [False, True], ids=["journal", "write-ahead-log"])
def test_the_database_is_copied_and_the_library_never_opened(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch, wal: bool
) -> None:
    """With a log, everything of this database is still in its log: it is read only if copied."""
    root = tmp_path / "Mine.photoslibrary"
    opened: list[str] = []
    connect = sqlite3.connect

    def recorded(database: Any, *arguments: Any, **named: Any) -> sqlite3.Connection:
        opened.append(str(database))
        return connect(database, *arguments, **named)

    with made(root, CATALINA, wal=wal) as library:
        mine = library.asset()
        library.album("In the log", [mine], order=1)
        library.commit()
        files = sorted((root / "database").iterdir())
        names = {file.name for file in files}
        if wal:
            assert {"Photos.sqlite-wal", "Photos.sqlite-shm"} <= names
        before = {file.name: (file.read_bytes(), file.stat().st_mtime_ns) for file in files}
        monkeypatch.setattr(sqlite3, "connect", recorded)
        read = read_library(root)
        monkeypatch.undo()
        after = {
            file.name: (file.read_bytes(), file.stat().st_mtime_ns)
            for file in sorted((root / "database").iterdir())
        }

    assert after == before
    assert contents(read) == {"In the log": (mine,)}
    assert opened
    assert all("mode=ro" in one and root.as_uri() not in one for one in opened)
