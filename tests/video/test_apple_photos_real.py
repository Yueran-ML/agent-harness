"""The reader on real libraries: the test libraries of osxphotos, of macOS 10.15, 14.6 and 27.

Only their databases are kept, outside the repository, each as
``<COLUMBINA_APPLE_FIXTURES>/<name>.photoslibrary/database/Photos.sqlite`` with its ``-wal`` and
``-shm``, downloaded from https://github.com/RhetTbull/osxphotos/tree/main/tests (MIT). No file
of an asset is there, so no render of an edit is found. A library that is not there is passed
over, and all of them where ``COLUMBINA_APPLE_FIXTURES`` names no folder.
"""

import os
from dataclasses import dataclass
from datetime import UTC, datetime
from pathlib import Path

import pytest

from columbina.video.apple_photos import Album, Folder, read_library

ELDER_PARK = "3DD2C897-F19E-4CA6-8C22-B027D5A71907"
TULIPS = "6191423D-8DB8-4D4C-92BE-9BBBA308AAC4"
KIDS = "D79B8D77-BFFC-460B-9312-034F2877D35B"
WEDDING = "E9BC5C36-7CD1-40A1-A72B-8B8FAC227D51"
CARRY = "F12384F6-CD17-4151-ACBA-AE0E3688539E"
PUMPKINS = "1EB2B765-0765-43BA-A90C-0D0580E6172C"
LATE = "7783E8E6-9CAC-40F3-BE22-81FB7051C266"
REFERENCED = "8E1D7BC9-9321-44F9-8CFB-4083F6B9232A"
HIDDEN = "A1DD1F98-2ECD-431F-9AC9-5AFEFE2D3A5C"
DELETED = ("71E3E212-00EB-430D-8A63-5E294B268554", "6FD38366-3BF2-407D-81FE-7153EB6125B6")
FAR_FUTURE = "8846E3E6-8AC8-4857-8448-E3D025784410"
RAW = (
    "D05A5FE3-15FB-49A1-A15D-AB3DA6F8B068",
    "A92D9C26-3A50-4197-9388-CB5F7DB9FA91",
    "4D521201-92AC-43E5-8F7C-59BC41C37A96",
    REFERENCED,
)

FOLDERS: list[object] = [
    ("Folder1", [("SubFolder1", []), ("SubFolder2", ["AlbumInFolder"])]),
    ("Folder2", ["Raw"]),
]
SHARED_TOP: list[object] = [
    "2019-10/11 Paris Clermont",
    "2018-10 - Sponsion, Museum, Frühstück, Römermuseum",
    "I have a deleted twin",
    "EmptyAlbum",
    "Test Album",
    "Test Album",
]
SHARED_CONTENTS: dict[str, tuple[str, ...]] = {
    "Pumpkin Farm": (PUMPKINS, CARRY, KIDS),
    "Raw": RAW,
    "AlbumInFolder": (ELDER_PARK, WEDDING),
    "EmptyAlbum": (),
}


@dataclass(frozen=True)
class Expected:
    """What osxphotos's tests and the databases themselves say of a library."""

    name: str
    model: int
    photos: str
    macos: str
    shown: int
    top: list[object]
    contents: dict[str, tuple[str, ...]]


LIBRARIES = [
    Expected(
        "Test-10.15.7.photoslibrary",
        13703,
        "5",
        "10.15",
        26,
        [
            "Água",
            "Sorted Manual",
            "Sorted Title",
            "Sorted Oldest First",
            "Sorted Newest First",
            "Multi Keyword",
            *SHARED_TOP,
            "Pumpkin Farm",
            *FOLDERS,
            ("Pumpkin Farm", []),
        ],
        {
            **SHARED_CONTENTS,
            "Sorted Manual": (LATE, ELDER_PARK, CARRY),
            "Sorted Title": (LATE, CARRY, ELDER_PARK),
            "Sorted Oldest First": (ELDER_PARK, CARRY, LATE),
            "Sorted Newest First": (LATE, CARRY, ELDER_PARK),
        },
    ),
    Expected(
        "Test-14.6.0.photoslibrary",
        17600,
        "9.6",
        "14.6",
        13,
        [*SHARED_TOP, *FOLDERS, ("Pumpkin Farm", []), "Pumpkin Farm"],
        SHARED_CONTENTS,
    ),
    Expected(
        "Test-27.0.0-dev-beta-3photoslibrary.photoslibrary",
        270009700,
        "12",
        "27.0",
        13,
        ["wedding", *SHARED_TOP, *FOLDERS, ("Pumpkin Farm", []), "Pumpkin Farm"],
        {**SHARED_CONTENTS, "wedding": (WEDDING, TULIPS)},
    ),
]


def located(name: str) -> Path:
    named = os.environ.get("COLUMBINA_APPLE_FIXTURES")
    if not named:
        pytest.skip("COLUMBINA_APPLE_FIXTURES names no folder of Photos libraries")
    library = Path(named) / name
    if not (library / "database" / "Photos.sqlite").is_file():
        pytest.skip(f"{library} has no database/Photos.sqlite")
    return library


def shown(items: tuple[Album | Folder, ...]) -> list[object]:
    return [
        (item.title, shown(item.items)) if isinstance(item, Folder) else item.title
        for item in items
    ]


@pytest.mark.parametrize("expected", LIBRARIES, ids=[one.macos for one in LIBRARIES])
def test_a_real_library_is_read_as_osxphotos_reads_it(expected: Expected) -> None:
    root = located(expected.name)
    files = sorted((root / "database").iterdir())
    before = {file.name: (file.read_bytes(), file.stat().st_mtime_ns) for file in files}

    read = read_library(root)
    with_hidden = read_library(root, include_hidden=True, people=True)

    after = {file.name: (file.read_bytes(), file.stat().st_mtime_ns) for file in files}
    assert after == before
    assert (read.model, read.photos, read.macos) == (
        expected.model,
        expected.photos,
        expected.macos,
    )
    assert read.left_out == ()
    assert len(read.assets) == expected.shown
    assert len(with_hidden.assets) == expected.shown + 1
    assets = {asset.uuid: asset for asset in read.assets}
    everything = {asset.uuid: asset for asset in with_hidden.assets}
    assert HIDDEN not in assets
    assert everything[HIDDEN].hidden
    assert everything[HIDDEN].referenced
    assert everything[HIDDEN].original == "/Volumes/MacBook Mojave/Users/Shared/Pumpkins4.jpg"
    assert not set(DELETED) & set(everything)
    assert not any(asset.cloud_only for asset in with_hidden.assets)

    elder_park = assets[ELDER_PARK]
    assert elder_park.kind == "photo"
    assert elder_park.title == "Elder Park"
    assert elder_park.original == f"originals/3/{ELDER_PARK}.jpeg"
    assert elder_park.captured == datetime(2017, 6, 20, 7, 48, 56, 518000, tzinfo=UTC)
    assert (elder_park.utc_offset, elder_park.time_zone) == (34200, "Australia/Adelaide")
    local = elder_park.captured_local
    assert local is not None
    assert (local.hour, local.minute) == (17, 18)
    location = elder_park.location
    assert location is not None
    assert location.latitude == pytest.approx(-34.91889167)
    assert location.longitude == pytest.approx(138.59686167)
    assert (elder_park.width, elder_park.height) == (2754, 2754)
    assert assets[PUMPKINS].location is None

    tulips = assets[TULIPS]
    assert tulips.keywords == ("flowers", "wedding")
    assert tulips.title == "Tulips tied together at a flower shop"
    assert tulips.description == "Wedding tulips"
    assert tulips.adjusted
    assert tulips.edited is None
    assert assets[KIDS].keywords == ("Kids",)
    assert assets[WEDDING].favorite
    assert not assets[KIDS].favorite

    referenced = assets[REFERENCED]
    assert referenced.referenced
    assert referenced.original == "/Users/rhet/Downloads/IMG_2000.JPG"
    assert referenced.original_name == "IMG_2000.JPG"
    assert not referenced.cloud_only
    assert assets[FAR_FUTURE].captured is None
    assert referenced.raw == "/Volumes/MacBook Catalina Latest/Users/rhet/Downloads/IMG_2000.CR2"
    assert referenced.raw_type == "com.canon.cr2-raw-image"
    raw_alone, jpeg_original, raw_original = (assets[uuid] for uuid in RAW[:3])
    assert jpeg_original.raw == f"originals/A/{jpeg_original.uuid}_4.cr2"
    assert jpeg_original.raw_type == "com.canon.cr2-raw-image"
    assert not jpeg_original.raw_original
    assert raw_original.raw == f"originals/4/{raw_original.uuid}_4.cr2"
    assert raw_original.raw_original
    assert (raw_alone.raw, raw_alone.raw_type, raw_alone.raw_original) == (None, None, False)
    assert elder_park.raw is None
    assert assets[FAR_FUTURE].title is None

    assert shown(read.albums) == expected.top
    contents = {album.title: album.assets for _, album in read.walk()}
    for title, members in expected.contents.items():
        assert contents[title] == members, title
    assert [folders for folders, album in read.walk() if album.title == "AlbumInFolder"] == [
        ("Folder1", "SubFolder2")
    ]

    assert read.assets[0].people == ()
    assert everything[KIDS].people == ("Katie",)
    assert everything[PUMPKINS].people == ("Katie", "Suzy")
    assert everything[CARRY].people == ("Katie", "Suzy")
    assert everything[WEDDING].people == ("Maria",)
    assert everything[ELDER_PARK].people == ()
