"""The photos and videos of a Photos library, their albums and folders, read as plain data.

:func:`read_library` reads a copy of the database (:mod:`clavilux.video.apple_photos.schema`)
and gives back what an import needs, with no call to the engine:

- **Which assets.** Photos and videos of the library itself. Left out are those in "Recently
  Deleted" (``ZTRASHEDSTATE`` 1), those of shared albums (``ZCLOUDBATCHPUBLISHDATE`` set),
  of iCloud links that were opened (``ZMOMENTSHARE``) and of "Shared with You" that were not
  saved to the library (``ZSYNDICATIONIDENTIFIER`` with ``ZSYNDICATIONHISTORY`` 0), and the
  hidden ones unless they are asked for. Of a burst only the frames that Photos shows are
  kept: one picked by the user (bit 8 of ``ZAVALANCHEPICKTYPE``), the key frame (bit 16), or
  one with no pick at all, which Photos gives a lone frame that has a burst; osxphotos keeps
  the same. An asset that is neither a photo nor a video, or whose file the library names
  oddly, is left out and told (:class:`LeftOut`).
- **Files.** The original is ``originals/<ZDIRECTORY>/<ZFILENAME>``, or, where ``ZDIRECTORY``
  is an absolute path, a file that the library only refers to, kept on the Mac: that path
  means nothing on Windows and is given as it is, marked ``referenced``. The video of a live
  photo is ``<name of the original>_3.mov`` beside it, or for a referenced one the path of its
  bookmark. The original and its video are named by the database and not looked for: whether
  Photos keeps the original on this Mac is ``cloud_only``. Apple's render of an edit is
  ``resources/renders/<first character of the UUID>/<UUID>_1_201_a.heic`` or ``.jpeg`` for a
  photo, ``_2_0_a.mov`` for a video and ``_2_100_a.mov`` for the video of an edited live photo;
  which one there is differs between versions, so these are looked for on disk, and given only
  where they are.
- **RAW+JPEG.** The RAW half of a pair (``ZDATASTORESUBTYPE`` 17) is
  ``<name of the original>_4.<extension>`` beside the original, the extension being the one
  macOS prefers for its type (:mod:`clavilux.video.apple_photos.raw`); of a referenced pair it
  is the path of its bookmark. It is named, not looked for. Which half Photos takes as the
  original is ``ZORIGINALRESOURCECHOICE`` (1 for the RAW), as osxphotos reads it. A RAW that
  was imported alone is the original itself, with no other half.
- **Time.** Core Data counts seconds from 2001-01-01 00:00 UTC (``TIME_DELTA`` of osxphotos,
  978307200 s after the Unix epoch). The time is given in UTC with the offset of the place it
  was taken at, ``ZTIMEZONEOFFSET``, and Apple's name of that zone.
- **Albums.** Plain albums of the user (``ZKIND`` 2) in their folders (4000), as a tree from
  the one top folder (3999), in the order of the sidebar (``Z_FOK_PARENTFOLDER``). Smart
  albums, shared albums, projects, imports and the albums of the system are not read. An
  album's assets are in the order that it is sorted by in Photos (``ZCUSTOMSORTKEY``): by
  hand (0, the order of the join table), by date (1, oldest first where
  ``ZCUSTOMSORTASCENDING`` is 1 and newest first where it is 0) or by title (5).
- **People.** On request, the names of the people that Photos recognised in each asset; only
  people with a name.

Text is put in Unicode's composed form (NFC), as Windows writes it. Paths are not changed.
"""

import math
import re
import sqlite3
import tempfile
import unicodedata
from collections import defaultdict
from collections.abc import Callable, Iterable, Iterator, Mapping, Sequence
from contextlib import closing
from dataclasses import dataclass
from datetime import UTC, datetime, timedelta, timezone
from pathlib import Path, PurePosixPath
from typing import Literal

from clavilux.video.apple_photos import schema
from clavilux.video.apple_photos.raw import compact_type, extension_of
from clavilux.video.apple_photos.schema import AppleLibraryError, Schema

__all__ = [
    "Album",
    "AppleLibrary",
    "AppleLibraryError",
    "Asset",
    "Folder",
    "LeftOut",
    "Location",
    "read_library",
]

_PHOTO = 0
_VIDEO = 1
_LIVE = 2
"""``ZKINDSUBTYPE`` of a live photo."""

_ALBUM = 2
_FOLDER = 4000
_TOP = 3999
"""``ZKIND`` of a plain album, of a folder, and of the one folder that holds them all."""

_ORIGINAL = 1
_RAW = 17
_LIVE_VIDEO = 18
"""``ZDATASTORESUBTYPE`` of the original, of the RAW of a pair, and of the video of a live photo."""

_PICKED = 8
_KEY = 16
"""Bits of ``ZAVALANCHEPICKTYPE``: picked by the user, and the frame that stands for a burst."""

_BY_DATE = 1
_BY_TITLE = 5
"""``ZCUSTOMSORTKEY`` of an album sorted by date and by title; 0 is by hand."""

_HEIC_MODEL = 14000
"""From Photos 6 the render of an edited HEIC is a HEIC; Photos 5 renders JPEG (osxphotos)."""

_EPOCH = datetime(2001, 1, 1, tzinfo=UTC)
_DAY = 86400

_UUID = re.compile(r"[0-9A-Fa-f]{8}(?:-[0-9A-Fa-f]{4}){3}-[0-9A-Fa-f]{12}")
_UNSAFE = re.compile(r'[/\\:*?"<>|\x00-\x1f]')


@dataclass(frozen=True, slots=True)
class Location:
    """Where a photo was taken.

    Attributes:
        latitude: Degrees north, from -90 to 90.
        longitude: Degrees east, from -180 to 180.
    """

    latitude: float
    longitude: float


@dataclass(frozen=True, slots=True)
class Asset:
    """A photo or video of the library.

    Paths inside the library are relative to it, with ``/`` between names
    (:meth:`AppleLibrary.located` finds them on this computer).

    Attributes:
        uuid: Its id in Photos.
        kind: ``photo`` or ``video``.
        original: Its original file: inside the library, or, where ``referenced``, the
            absolute path on the Mac of a file that the library only refers to.
        referenced: Whether the original was left where it was on the Mac, outside the
            library, so that it has to be found by hand.
        original_name: The name that its file had when it was imported.
        raw: The RAW half of a RAW+JPEG pair, whose other half is ``original``: inside the
            library, or on the Mac where the asset is ``referenced``. ``None`` for an asset
            that is no pair, or whose RAW is of a type whose extension is not known.
        raw_type: The type of that RAW (``com.canon.cr2-raw-image``), where the pair has one.
        raw_original: Whether Photos takes the RAW of the pair as its original, rather than the
            JPEG (``Use RAW as Original``).
        cloud_only: Whether Photos keeps only a small copy on the Mac and the original in
            iCloud ("Optimize Mac Storage"): it has to be downloaded on the Mac first.
        adjusted: Whether it was edited in Photos.
        edited: Apple's render of its edit, a baked picture, where the library has it.
        live_video: The video of a live photo: inside the library, or on the Mac where the
            photo is ``referenced``.
        edited_live_video: Apple's render of the edit of that video, where the library has it.
        favorite: Whether it is a favourite.
        hidden: Whether it is hidden; only hidden assets that were asked for are read.
        title: Its title.
        description: Its caption.
        keywords: Its keywords, sorted.
        captured: When it was taken, in UTC.
        utc_offset: The offset from UTC of the place where it was taken, in seconds, at that
            time.
        time_zone: Apple's name of that zone: a zone of the tz database (``Europe/Paris``) or an
            offset (``GMT+0100``).
        location: Where it was taken.
        width: Its width as Photos shows it: upright, and edited.
        height: Its height as Photos shows it.
        people: The names of the people in it, sorted; only read when asked for.
    """

    uuid: str
    kind: Literal["photo", "video"]
    original: str
    referenced: bool
    original_name: str | None
    raw: str | None
    raw_type: str | None
    raw_original: bool
    cloud_only: bool
    adjusted: bool
    edited: str | None
    live_video: str | None
    edited_live_video: str | None
    favorite: bool
    hidden: bool
    title: str | None
    description: str | None
    keywords: tuple[str, ...]
    captured: datetime | None
    utc_offset: int | None
    time_zone: str | None
    location: Location | None
    width: int
    height: int
    people: tuple[str, ...] = ()

    @property
    def captured_local(self) -> datetime | None:
        """When it was taken, at the clock of the place, or in UTC where that is not known."""
        if self.captured is None or self.utc_offset is None:
            return self.captured
        return self.captured.astimezone(timezone(timedelta(seconds=self.utc_offset)))


@dataclass(frozen=True, slots=True)
class Album:
    """A plain album of the user.

    Attributes:
        uuid: Its id in Photos.
        title: Its name.
        assets: The ids of its assets that were read, in the order Photos shows them in.
    """

    uuid: str
    title: str
    assets: tuple[str, ...]


@dataclass(frozen=True, slots=True)
class Folder:
    """A folder of albums.

    Attributes:
        uuid: Its id in Photos.
        title: Its name.
        items: Its albums and folders, in the order of the sidebar.
    """

    uuid: str
    title: str
    items: "tuple[Album | Folder, ...]"


@dataclass(frozen=True, slots=True)
class LeftOut:
    """An asset that could not be read, and why.

    Attributes:
        uuid: Its id in Photos, as the library gives it.
        reason: Why it was left out, for a person.
    """

    uuid: str
    reason: str


@dataclass(frozen=True, slots=True)
class AppleLibrary:
    """What was read of a Photos library.

    Attributes:
        path: The folder of the library.
        model: Its ``PLModelVersion``.
        photos: The version of Photos that last wrote it, or ``None`` for one that this reader
            does not know (each name it read was checked all the same).
        macos: The release of macOS of that version.
        assets: Its photos and videos, in the order they were taken.
        albums: Its albums and folders at the top, in the order of the sidebar.
        left_out: The assets that could not be read.
    """

    path: Path
    model: int
    photos: str | None
    macos: str | None
    assets: tuple[Asset, ...]
    albums: tuple[Album | Folder, ...]
    left_out: tuple[LeftOut, ...] = ()

    def located(self, path: str) -> Path:
        """Return where a path inside the library is on this computer.

        Raises:
            ValueError: For an absolute path, which is one of the Mac.
        """
        if path.startswith("/"):
            raise ValueError(f"{path} is a path of the Mac, outside the library")
        return self.path.joinpath(*path.split("/"))

    def walk(self) -> Iterator[tuple[tuple[str, ...], Album]]:
        """Yield every album with the names of the folders it is in, outermost first."""
        return _walked(self.albums, ())


def read_library(
    path: Path | str,
    *,
    include_hidden: bool = False,
    people: bool = False,
    scan: Callable[[int], None] | None = None,
) -> AppleLibrary:
    """Read a Photos library of Photos 5 or later (macOS 10.15 or later).

    Nothing of the library is opened for writing: its database is copied and the copy read.
    This takes a while for a large library, whose database can be hundreds of megabytes.

    Args:
        path: The folder of the library, whose name ends in ``.photoslibrary``.
        include_hidden: Whether hidden photos and videos are read too.
        people: Whether the names of the people in them are read.
        scan: Reports the number of assets scanned.

    Raises:
        AppleLibraryError: If the library cannot be read, with the reason.
    """
    library = Path(path)
    database = _database_of(library)
    with tempfile.TemporaryDirectory(
        prefix="clavilux-photos-", ignore_cleanup_errors=True
    ) as scratch:
        copy = schema.copied(database, Path(scratch))
        try:
            with closing(schema.opened(copy)) as connection:
                model = schema.model_of(connection)
                names = schema.schema_of(connection, model, people=people)
                return _read(
                    library,
                    connection,
                    names,
                    include_hidden=include_hidden,
                    people=people,
                    scan=scan,
                )
        except sqlite3.Error as error:
            raise AppleLibraryError(
                f"The database of this library could not be read: {error}"
            ) from error


def _database_of(library: Path) -> Path:
    """Return the folder of the database of a library of Photos 5 or later."""
    if not library.is_dir():
        raise AppleLibraryError(
            f"{library} is not a folder: a Photos library is a folder whose name ends in "
            ".photoslibrary."
        )
    database = library / "database"
    if (database / schema.DATABASE).is_file():
        return database
    if (
        (library / "Masters").is_dir()
        or (database / "photos.db").is_file()
        or (database / "Library.apdb").is_file()
    ):
        raise AppleLibraryError(
            "This library was last opened in Photos 4 or earlier (macOS 10.14 or older), "
            "whose libraries this reader does not read. Open it once in Photos on macOS 10.15 "
            "or later, which brings it up to date, and copy it again."
        )
    raise AppleLibraryError(
        f"{library} is not a Photos library: it has no database/{schema.DATABASE}."
    )


@dataclass(frozen=True, slots=True)
class _Known:
    """What is read of a library before its assets, by the primary keys of the database."""

    library: Path
    schema: Schema
    keywords: Mapping[int, tuple[str, ...]]
    cloud: frozenset[int]
    live: Mapping[int, str]
    raws: Mapping[int, "_Raw"]
    people: Mapping[int, tuple[str, ...]]


def _read(
    library: Path,
    connection: sqlite3.Connection,
    names: Schema,
    *,
    include_hidden: bool,
    people: bool,
    scan: Callable[[int], None] | None = None,
) -> AppleLibrary:
    known = _Known(
        library=library,
        schema=names,
        keywords=_keywords(connection, names),
        cloud=_cloud(connection),
        live=_referenced_live(connection),
        raws=_raws(connection, names),
        people=_people(connection, names) if people else {},
    )
    columns = _asset_columns(names)
    assets: dict[str, Asset] = {}
    left_out: list[LeftOut] = []
    count = 0
    for count, values in enumerate(
        connection.execute(_assets_query(names, columns, include_hidden)), 1
    ):
        if scan and count % 100 == 0:
            scan(count)
        made = _asset(dict(zip((key for key, _ in columns), values, strict=True)), known)
        if isinstance(made, LeftOut):
            left_out.append(made)
        elif made is not None:
            assets.setdefault(made.uuid, made)
    if scan:
        scan(count)
    version = names.version
    return AppleLibrary(
        path=library,
        model=names.model,
        photos=version.photos if version else None,
        macos=version.macos if version else None,
        assets=tuple(assets.values()),
        albums=_albums(connection, names, assets),
        left_out=tuple(left_out),
    )


def _asset_columns(names: Schema) -> tuple[tuple[str, str], ...]:
    """What is read of each asset: its key in a row, and the column it is read from."""
    return (
        ("pk", "a.Z_PK"),
        ("uuid", "a.ZUUID"),
        ("folder", "a.ZDIRECTORY"),
        ("file", "a.ZFILENAME"),
        ("kind", "a.ZKIND"),
        ("subtype", "a.ZKINDSUBTYPE"),
        ("favorite", "a.ZFAVORITE"),
        ("hidden", "a.ZHIDDEN"),
        ("created", "a.ZDATECREATED"),
        ("latitude", "a.ZLATITUDE"),
        ("longitude", "a.ZLONGITUDE"),
        ("width", "a.ZWIDTH"),
        ("height", "a.ZHEIGHT"),
        ("burst", "a.ZAVALANCHEUUID"),
        ("pick", "a.ZAVALANCHEPICKTYPE"),
        ("uti", "a.ZUNIFORMTYPEIDENTIFIER"),
        ("adjusted", f"a.{names.adjusted}"),
        ("attributes", "b.Z_PK"),
        ("title", "b.ZTITLE"),
        ("original_name", "b.ZORIGINALFILENAME"),
        ("raw_choice", "b.ZORIGINALRESOURCECHOICE"),
        ("utc_offset", "b.ZTIMEZONEOFFSET"),
        ("zone", "b.ZTIMEZONENAME"),
        ("description", "d.ZLONGDESCRIPTION"),
    )


def _assets_query(names: Schema, columns: Sequence[tuple[str, str]], include_hidden: bool) -> str:
    conditions = [
        "a.ZTRASHEDSTATE IS NOT 1",
        "a.ZCLOUDBATCHPUBLISHDATE IS NULL",
        "COALESCE(a.ZMOMENTSHARE, 0) = 0",
    ]
    if names.syndication:
        conditions.append(
            "NOT (b.ZSYNDICATIONIDENTIFIER IS NOT NULL AND b.ZSYNDICATIONHISTORY = 0)"
        )
    if not include_hidden:
        conditions.append("a.ZHIDDEN IS NOT 1")
    return (
        f"SELECT {', '.join(column for _, column in columns)} "
        f"FROM {names.assets} AS a "
        "LEFT JOIN ZADDITIONALASSETATTRIBUTES AS b ON b.ZASSET = a.Z_PK "
        "LEFT JOIN ZASSETDESCRIPTION AS d ON d.Z_PK = b.ZASSETDESCRIPTION "
        f"WHERE {' AND '.join(conditions)} "
        "ORDER BY a.ZDATECREATED, a.Z_PK"
    )


def _asset(row: Mapping[str, object], known: _Known) -> Asset | LeftOut | None:
    """Make an asset of a row, or say why it is left out; ``None`` for a frame of a burst."""
    uuid = _raw(row["uuid"])
    if uuid is None or not _UUID.fullmatch(uuid):
        return LeftOut(uuid or "", "its id in Photos is not a UUID")
    pick = _int(row["pick"]) or 0
    if _raw(row["burst"]) is not None and pick and not pick & (_PICKED | _KEY):
        return None
    kind = _int(row["kind"])
    if kind not in (_PHOTO, _VIDEO):
        return LeftOut(uuid, f"it is neither a photo nor a video (its kind is {row['kind']})")
    folder, file = _raw(row["folder"]), _raw(row["file"])
    if folder is None or file is None:
        return LeftOut(uuid, "the library names no file for it")
    referenced = folder.startswith("/")
    if not referenced and not (_plain(folder) and _plain(file)):
        return LeftOut(uuid, f"its file is not named as a library names files: {folder}/{file}")
    pk = _int(row["pk"]) or 0
    photo = kind == _PHOTO
    adjusted = _flag(row["adjusted"])
    live = photo and _int(row["subtype"]) == _LIVE
    original = f"{folder.rstrip('/')}/{file}" if referenced else f"originals/{folder}/{file}"
    if photo:
        renders = (f"{uuid}_1_201_a.jpeg", f"{uuid}_1_201_a.heic")
        if known.schema.model >= _HEIC_MODEL and row["uti"] == "public.heic":
            renders = renders[::-1]
    else:
        renders = (f"{uuid}_2_0_a.mov",)
    if not live:
        live_video = None
    elif referenced:
        live_video = known.live.get(pk)
    else:
        live_video = f"originals/{folder}/{PurePosixPath(file).stem}_3.mov"
    pair = known.raws.get(pk)
    if pair is None:
        raw = None
    elif referenced:
        raw = pair.mac
    elif (extension := extension_of(pair.type)) is not None:
        raw = f"originals/{folder}/{PurePosixPath(file).stem}_4.{extension}"
    else:
        raw = None
    attributes = _int(row["attributes"])
    offset = _int(row["utc_offset"])
    return Asset(
        uuid=uuid,
        kind="photo" if photo else "video",
        original=original,
        referenced=referenced,
        original_name=_text(row["original_name"]),
        raw=raw,
        raw_type=pair.type if pair is not None else None,
        raw_original=pair is not None and _int(row["raw_choice"]) == 1,
        cloud_only=not referenced and pk in known.cloud,
        adjusted=adjusted,
        edited=_render(known.library, uuid, renders) if adjusted else None,
        live_video=live_video,
        edited_live_video=(
            _render(known.library, uuid, (f"{uuid}_2_100_a.mov",)) if live and adjusted else None
        ),
        favorite=_flag(row["favorite"]),
        hidden=_flag(row["hidden"]),
        title=_text(row["title"]),
        description=_text(row["description"]),
        keywords=known.keywords.get(attributes, ()) if attributes is not None else (),
        captured=_captured(row["created"]),
        utc_offset=offset if offset is not None and abs(offset) < _DAY else None,
        time_zone=_raw(row["zone"]),
        location=_location(row["latitude"], row["longitude"]),
        width=_int(row["width"]) or 0,
        height=_int(row["height"]) or 0,
        people=known.people.get(pk, ()),
    )


def _render(library: Path, uuid: str, names: Iterable[str]) -> str | None:
    """Return the first of Apple's renders of an asset that the library has, if any."""
    for name in names:
        relative = f"resources/renders/{uuid[0]}/{name}"
        if library.joinpath(*relative.split("/")).is_file():
            return relative
    return None


def _keywords(connection: sqlite3.Connection, names: Schema) -> dict[int, tuple[str, ...]]:
    """The keywords of assets, by the primary key of their additional attributes."""
    found: defaultdict[int, set[str]] = defaultdict(set)
    rows = connection.execute(
        f"SELECT j.{names.keyword_join_attributes}, k.ZTITLE "
        f"FROM {names.keyword_join} AS j "
        f"JOIN ZKEYWORD AS k ON k.Z_PK = j.{names.keyword_join_keyword}"
    ).fetchall()
    for attributes, title in rows:
        number, text = _int(attributes), _text(title)
        if number is not None and text is not None:
            found[number].add(text)
    return {number: _sorted(texts) for number, texts in found.items()}


def _cloud(connection: sqlite3.Connection) -> frozenset[int]:
    """The assets whose original Photos does not keep on the Mac."""
    rows = connection.execute(
        "SELECT DISTINCT ZASSET FROM ZINTERNALRESOURCE "
        f"WHERE ZDATASTORESUBTYPE = {_ORIGINAL} AND ZLOCALAVAILABILITY IS NOT 1"
    ).fetchall()
    return frozenset(number for (value,) in rows if (number := _int(value)) is not None)


def _referenced_live(connection: sqlite3.Connection) -> dict[int, str]:
    """Where on the Mac the videos of referenced live photos are, by asset."""
    rows = connection.execute(
        "SELECT r.ZASSET, v.ZNAME, b.ZPATHRELATIVETOVOLUME "
        "FROM ZINTERNALRESOURCE AS r "
        "JOIN ZFILESYSTEMBOOKMARK AS b ON b.ZRESOURCE = r.Z_PK "
        "JOIN ZFILESYSTEMVOLUME AS v ON v.Z_PK = r.ZFILESYSTEMVOLUME "
        f"WHERE r.ZDATASTORESUBTYPE = {_LIVE_VIDEO}"
    ).fetchall()
    found: dict[int, str] = {}
    for asset, volume, inside in rows:
        number, name, relative = _int(asset), _raw(volume), _raw(inside)
        if number is not None and name is not None and relative is not None:
            found.setdefault(number, f"/Volumes/{name}/{relative.lstrip('/')}")
    return found


@dataclass(frozen=True, slots=True)
class _Raw:
    """The RAW half of a pair, as the database gives it.

    Attributes:
        type: Its type, if the database gives one.
        mac: Where it is on the Mac, if it has a bookmark: the RAW of a referenced pair.
    """

    type: str | None
    mac: str | None


def _raws(connection: sqlite3.Connection, names: Schema) -> dict[int, _Raw]:
    """The RAW halves of RAW+JPEG pairs, by asset."""
    keyed = names.file_type == "ZUNIFORMTYPEIDENTIFIER"
    typed = "u.ZIDENTIFIER" if keyed else f"r.{names.file_type}"
    joined = (
        "LEFT JOIN ZUNIFORMTYPEIDENTIFIER AS u ON u.Z_PK = r.ZUNIFORMTYPEIDENTIFIER "
        if keyed
        else ""
    )
    rows = connection.execute(
        f"SELECT r.ZASSET, {typed}, v.ZNAME, b.ZPATHRELATIVETOVOLUME "
        "FROM ZINTERNALRESOURCE AS r "
        f"{joined}"
        "LEFT JOIN ZFILESYSTEMBOOKMARK AS b ON b.ZRESOURCE = r.Z_PK "
        "LEFT JOIN ZFILESYSTEMVOLUME AS v ON v.Z_PK = r.ZFILESYSTEMVOLUME "
        f"WHERE r.ZDATASTORESUBTYPE = {_RAW} "
        "ORDER BY r.Z_PK"
    ).fetchall()
    found: dict[int, _Raw] = {}
    for asset, kind, volume, inside in rows:
        number, name, relative = _int(asset), _raw(volume), _raw(inside)
        if number is None:
            continue
        mac = f"/Volumes/{name}/{relative.lstrip('/')}" if name and relative else None
        raw_type = _raw(kind) if keyed else compact_type(kind)
        found.setdefault(number, _Raw(raw_type, mac))
    return found


def _people(connection: sqlite3.Connection, names: Schema) -> dict[int, tuple[str, ...]]:
    """The names of the people in assets, by asset; people without a name are left out."""
    found: defaultdict[int, set[str]] = defaultdict(set)
    rows = connection.execute(
        f"SELECT f.{names.face_asset}, p.ZFULLNAME, p.ZDISPLAYNAME "
        "FROM ZDETECTEDFACE AS f "
        f"JOIN ZPERSON AS p ON p.Z_PK = f.{names.face_person}"
    ).fetchall()
    for asset, full, shown in rows:
        number = _int(asset)
        name = (_text(full) or "").strip() or (_text(shown) or "").strip()
        if number is not None and name:
            found[number].add(name)
    return {number: _sorted(named) for number, named in found.items()}


@dataclass(frozen=True, slots=True)
class _Collection:
    """An album or folder, as its row gives it."""

    pk: int
    uuid: str
    title: str
    kind: int
    order: float
    sort: int | None
    ascending: int | None


def _albums(
    connection: sqlite3.Connection, names: Schema, assets: Mapping[str, Asset]
) -> tuple[Album | Folder, ...]:
    """The tree of albums and folders under the top folder of the library."""
    rows = connection.execute(
        "SELECT Z_PK, ZUUID, ZTITLE, ZKIND, ZPARENTFOLDER, Z_FOK_PARENTFOLDER, ZTRASHEDSTATE, "
        f"ZCUSTOMSORTKEY, ZCUSTOMSORTASCENDING FROM {names.albums}"
    ).fetchall()
    tops: list[int] = []
    children: defaultdict[int, list[_Collection]] = defaultdict(list)
    for pk, uuid, title, kind, parent, order, trashed, sort, ascending in rows:
        number, made, above, text = _int(pk), _int(kind), _int(parent), _raw(uuid)
        if number is None or _flag(trashed):
            continue
        if made == _TOP:
            tops.append(number)
        elif made in (_ALBUM, _FOLDER) and above is not None and text is not None:
            children[above].append(
                _Collection(
                    pk=number,
                    uuid=text,
                    title=_text(title) or "",
                    kind=made,
                    order=_order(order),
                    sort=_int(sort),
                    ascending=_int(ascending),
                )
            )
    if len(tops) != 1:
        raise AppleLibraryError(
            f"The albums of this library cannot be read: it has {len(tops)} top folders of "
            "albums, where Photos keeps one."
        )
    members: defaultdict[int, list[tuple[float, int, str]]] = defaultdict(list)
    joined = connection.execute(
        f"SELECT j.{names.album_join_album}, x.ZUUID, j.{names.album_join_order} "
        f"FROM {names.album_join} AS j "
        f"JOIN {names.assets} AS x ON x.Z_PK = j.{names.album_join_asset}"
    ).fetchall()
    for index, (album, uuid, order) in enumerate(joined):
        number, text = _int(album), _raw(uuid)
        if number is not None and text is not None and text in assets:
            members[number].append((_order(order), index, text))

    def items(parent: int, seen: set[int]) -> tuple[Album | Folder, ...]:
        made: list[Album | Folder] = []
        for child in sorted(children.get(parent, ()), key=lambda one: (one.order, one.pk)):
            if child.pk in seen:
                continue
            seen.add(child.pk)
            if child.kind == _FOLDER:
                made.append(Folder(child.uuid, child.title, items(child.pk, seen)))
            else:
                ordered = _ordered(child, members.get(child.pk, []), assets)
                made.append(Album(child.uuid, child.title, ordered))
        return tuple(made)

    return items(tops[0], {tops[0]})


def _ordered(
    album: _Collection, members: Sequence[tuple[float, int, str]], assets: Mapping[str, Asset]
) -> tuple[str, ...]:
    """The assets of an album in the order that Photos shows them in."""
    by_hand = list(dict.fromkeys(uuid for _, _, uuid in sorted(members)))
    descending = album.ascending == 0
    if album.sort == _BY_DATE and album.ascending in (0, 1):
        return tuple(sorted(by_hand, key=lambda uuid: _when(assets[uuid]), reverse=descending))
    if album.sort == _BY_TITLE:
        return tuple(
            sorted(
                by_hand, key=lambda uuid: (assets[uuid].title or "").casefold(), reverse=descending
            )
        )
    return tuple(by_hand)


def _walked(
    items: Iterable[Album | Folder], folders: tuple[str, ...]
) -> Iterator[tuple[tuple[str, ...], Album]]:
    for item in items:
        if isinstance(item, Folder):
            yield from _walked(item.items, (*folders, item.title))
        else:
            yield folders, item


def _when(asset: Asset) -> float:
    return asset.captured.timestamp() if asset.captured is not None else -math.inf


def _captured(value: object) -> datetime | None:
    """The time of a count of seconds from 2001, in UTC; ``None`` for no time or one past 9999."""
    seconds = _number(value)
    if seconds is None or not math.isfinite(seconds):
        return None
    try:
        return _EPOCH + timedelta(seconds=seconds)
    except OverflowError:
        return None


def _location(latitude: object, longitude: object) -> Location | None:
    """A place, or ``None`` for none: Photos writes -180 for both where it has none."""
    north, east = _number(latitude), _number(longitude)
    if north is None or east is None or not (-90 <= north <= 90 and -180 <= east <= 180):
        return None
    return Location(north, east)


def _order(value: object) -> float:
    number = _number(value)
    return number if number is not None and math.isfinite(number) else math.inf


def _plain(name: str) -> bool:
    """Whether a name inside the library is one name of a file, which cannot lead out of it."""
    return name not in (".", "..") and not _UNSAFE.search(name)


def _sorted(texts: Iterable[str]) -> tuple[str, ...]:
    return tuple(sorted(texts, key=lambda text: (text.casefold(), text)))


def _raw(value: object) -> str | None:
    return value if isinstance(value, str) and value else None


def _text(value: object) -> str | None:
    return unicodedata.normalize("NFC", value) if isinstance(value, str) and value else None


def _int(value: object) -> int | None:
    return value if isinstance(value, int) and not isinstance(value, bool) else None


def _number(value: object) -> float | None:
    if isinstance(value, bool) or not isinstance(value, int | float):
        return None
    return float(value)


def _flag(value: object) -> bool:
    number = _number(value)
    return number is not None and number != 0
