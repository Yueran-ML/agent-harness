"""The database of a Photos library: a copy opened read-only, and the names it is read by.

The library of the user is never opened. ``database/Photos.sqlite`` is copied together with
its write-ahead log (``-wal``) and its index of that log (``-shm``) into a folder of our own,
and the copy is opened read-only: SQLite reads the pages that Photos left in the log, and
opening a database in WAL mode where it lies would make or change its ``-shm`` and could
checkpoint the log into it.

Which tables and columns to read depends on the version of Photos that last wrote the
library. The version is ``PLModelVersion`` in the plist of ``Z_METADATA``. The tables that
join two entities are named after the numbers of those entities, so they are found from
``Z_PRIMARYKEY``, the list of the entities of the library; where that fails for a version that
osxphotos knows, its names (:mod:`columbina.video.apple_photos.versions`) are tried. Every
table and column that the reader uses is checked with ``PRAGMA table_info`` before a query
is run, and a library where one of them is missing is refused with its name, never read by
a guess.
"""

import plistlib
import re
import shutil
import sqlite3
from collections.abc import Mapping, Sequence
from dataclasses import dataclass
from pathlib import Path
from typing import cast

from columbina.video.apple_photos.versions import (
    FIRST_MODEL,
    SYNDICATION_MODEL,
    Version,
    known,
    nearest,
)

__all__ = [
    "DATABASE",
    "AppleLibraryError",
    "Schema",
    "copied",
    "described",
    "model_of",
    "opened",
    "schema_of",
]

DATABASE = "Photos.sqlite"
"""The name of the database of a library of Photos 5 or later, in its folder ``database``."""

_COMPANIONS = ("-wal", "-shm")

_IDENTIFIER = re.compile(r"Z[A-Z0-9_]*")
"""What every table and column that is put into a query looks like: Core Data's own names."""

_ENTITY = re.compile(r"[A-Za-z][A-Za-z0-9]*")

_MOST_TOLD = 6
"""How many missing tables and columns an error names before it only counts the rest."""


class AppleLibraryError(Exception):
    """A Photos library that cannot be read, and why, said so that a person can act on it."""


@dataclass(frozen=True, slots=True)
class Schema:
    """The names that one library is read by, each of them checked against it.

    Attributes:
        model: Its ``PLModelVersion``.
        version: The version of Photos that osxphotos knows it as, or ``None`` for a model that
            osxphotos lacks, read with the names of the newest version below it.
        assets: The table of photos and videos (``ZGENERICASSET``, later ``ZASSET``).
        albums: The table of albums and folders.
        album_join: The table that puts assets in albums.
        album_join_album: Its column of albums.
        album_join_asset: Its column of assets.
        album_join_order: Its column of the order that the user gave an album.
        keyword_join: The table that gives assets keywords.
        keyword_join_attributes: Its column of the additional attributes of assets.
        keyword_join_keyword: Its column of keywords.
        adjusted: The column of the table of assets that is not 0 for an edited asset.
        face_person: The column of ``ZDETECTEDFACE`` that names a face's person.
        face_asset: The column of ``ZDETECTEDFACE`` that names a face's asset.
        file_type: The column of ``ZINTERNALRESOURCE`` that gives the type of a file.
        syndication: Whether the library has the columns of "Shared with You".
    """

    model: int
    version: Version | None
    assets: str
    albums: str
    album_join: str
    album_join_album: str
    album_join_asset: str
    album_join_order: str
    keyword_join: str
    keyword_join_attributes: str
    keyword_join_keyword: str
    adjusted: str
    face_person: str
    face_asset: str
    file_type: str
    syndication: bool


def copied(database: Path, into: Path) -> Path:
    """Copy the database of a library and its log into a folder, and return the copy.

    Args:
        database: The folder ``database`` of the library.
        into: A folder of our own, empty.

    Raises:
        AppleLibraryError: If a file could not be copied.
    """
    copy = into / DATABASE
    for suffix in ("", *_COMPANIONS):
        source = database / f"{DATABASE}{suffix}"
        if suffix and not source.is_file():
            continue
        try:
            shutil.copyfile(source, into / source.name)
        except OSError as error:
            raise AppleLibraryError(
                f"{source} could not be copied to be read: {error.strerror or error}"
            ) from error
    return copy


def opened(copy: Path) -> sqlite3.Connection:
    """Open a copied database read-only. The caller closes it."""
    connection = sqlite3.connect(f"{copy.as_uri()}?mode=ro", uri=True)
    try:
        connection.execute("PRAGMA query_only = ON")
    except sqlite3.Error:
        connection.close()
        raise
    return connection


def described(model: int, version: Version | None) -> str:
    """Name the version of Photos that made a library, for a person."""
    if version is None:
        return f"a version of Photos that this reader does not know (model {model})"
    return f"Photos {version.photos} of macOS {version.macos} (model {model})"


def model_of(connection: sqlite3.Connection) -> int:
    """Return the ``PLModelVersion`` of a library.

    Raises:
        AppleLibraryError: If the library has none, or one older than Photos 5.
    """
    if not {"Z_VERSION", "Z_PLIST"} <= _columns(connection, "Z_METADATA"):
        raise AppleLibraryError(
            "This is not a library of Photos 5 or later: its database has no table Z_METADATA "
            "with the version of the library."
        )
    row = connection.execute(
        "SELECT Z_PLIST FROM Z_METADATA ORDER BY Z_VERSION DESC LIMIT 1"
    ).fetchone()
    blob: object = row[0] if row is not None else None
    model: object = None
    if isinstance(blob, bytes):
        try:
            plist: object = plistlib.loads(blob)
        except Exception:  # the plist is data from elsewhere: anything wrong with it
            plist = None
        if isinstance(plist, dict):
            model = cast("dict[str, object]", plist).get("PLModelVersion")
    if isinstance(model, str) and model.isdecimal():
        model = int(model)
    if not isinstance(model, int) or isinstance(model, bool):
        raise AppleLibraryError(
            "The version of this library cannot be read: Z_METADATA holds no PLModelVersion."
        )
    if model < FIRST_MODEL:
        raise AppleLibraryError(
            f"This library is of model {model}, older than Photos 5 (macOS 10.15), whose "
            "libraries this reader does not read. Open it once in Photos on macOS 10.15 or "
            "later, which brings it up to date, and copy it again."
        )
    return model


def schema_of(connection: sqlite3.Connection, model: int, *, people: bool) -> Schema:
    """Find the names to read a library by, and check each of them against it.

    The names are found from ``Z_PRIMARYKEY`` first; for a version that osxphotos knows, its
    names are tried next. The first that the library has every table and column of is used.

    Args:
        connection: The opened copy.
        model: The library's ``PLModelVersion``, from :func:`model_of`.
        people: Whether the tables of faces and persons are read too.

    Raises:
        AppleLibraryError: Naming the version and the tables or columns that are missing,
            if neither set of names fits.
    """
    version = known(model)
    basis = version or nearest(model)
    if basis is None:  # model_of refuses such a model already
        raise AppleLibraryError(f"This library is of model {model}, older than Photos 5.")
    candidates: list[Schema] = []
    found, why = _discovered(connection, model, version, basis)
    if found is not None:
        candidates.append(found)
    if version is not None:
        listed = _listed(model, version)
        if listed != found:
            candidates.append(listed)
    first: list[str] = []
    for candidate in candidates:
        missing = _missing(connection, _needs(candidate, people=people))
        if not missing:
            return candidate
        first = first or missing
    problems = [*([why] if why else []), *first]
    told = problems[:_MOST_TOLD]
    rest = len(problems) - len(told)
    more = f", and {rest} more" if rest else ""
    raise AppleLibraryError(
        f"This library was made by {described(model, version)}, and its database is not as "
        f"this reader expects: {'; '.join(told)}{more}."
    )


def _columns(connection: sqlite3.Connection, table: str) -> frozenset[str]:
    """Return the columns of a table, none if there is no such table."""
    if not _IDENTIFIER.fullmatch(table):
        return frozenset()
    rows = connection.execute(f'PRAGMA table_info("{table}")').fetchall()
    return frozenset(row[1] for row in rows if isinstance(row[1], str))


def _missing(connection: sqlite3.Connection, needs: Mapping[str, Sequence[str]]) -> list[str]:
    """Name each table and column of ``needs`` that the library lacks."""
    problems: list[str] = []
    for table, wanted in needs.items():
        have = _columns(connection, table)
        if not have:
            problems.append(f"there is no table {table}")
            continue
        problems += [
            f"there is no column {table}.{column}"
            for column in wanted
            if column not in have or not _IDENTIFIER.fullmatch(column)
        ]
    return problems


def _needs(schema: Schema, *, people: bool) -> dict[str, tuple[str, ...]]:
    """Every table that the reader reads, with the columns that it reads of it."""
    syndication = ("ZSYNDICATIONIDENTIFIER", "ZSYNDICATIONHISTORY") if schema.syndication else ()
    needs: dict[str, tuple[str, ...]] = {
        schema.assets: (
            "Z_PK",
            "ZUUID",
            "ZDIRECTORY",
            "ZFILENAME",
            "ZKIND",
            "ZKINDSUBTYPE",
            "ZFAVORITE",
            "ZHIDDEN",
            "ZTRASHEDSTATE",
            "ZDATECREATED",
            "ZLATITUDE",
            "ZLONGITUDE",
            "ZWIDTH",
            "ZHEIGHT",
            "ZAVALANCHEUUID",
            "ZAVALANCHEPICKTYPE",
            "ZUNIFORMTYPEIDENTIFIER",
            "ZCLOUDBATCHPUBLISHDATE",
            "ZMOMENTSHARE",
            schema.adjusted,
        ),
        "ZADDITIONALASSETATTRIBUTES": (
            "Z_PK",
            "ZASSET",
            "ZTITLE",
            "ZORIGINALFILENAME",
            "ZTIMEZONEOFFSET",
            "ZTIMEZONENAME",
            "ZASSETDESCRIPTION",
            "ZORIGINALRESOURCECHOICE",
            *syndication,
        ),
        "ZASSETDESCRIPTION": ("Z_PK", "ZLONGDESCRIPTION"),
        "ZKEYWORD": ("Z_PK", "ZTITLE"),
        schema.keyword_join: (schema.keyword_join_attributes, schema.keyword_join_keyword),
        schema.albums: (
            "Z_PK",
            "ZUUID",
            "ZTITLE",
            "ZKIND",
            "ZPARENTFOLDER",
            "Z_FOK_PARENTFOLDER",
            "ZTRASHEDSTATE",
            "ZCUSTOMSORTKEY",
            "ZCUSTOMSORTASCENDING",
        ),
        schema.album_join: (
            schema.album_join_album,
            schema.album_join_asset,
            schema.album_join_order,
        ),
        "ZINTERNALRESOURCE": (
            "Z_PK",
            "ZASSET",
            "ZDATASTORESUBTYPE",
            "ZLOCALAVAILABILITY",
            "ZFILESYSTEMVOLUME",
            schema.file_type,
        ),
        "ZFILESYSTEMBOOKMARK": ("ZRESOURCE", "ZPATHRELATIVETOVOLUME"),
        "ZFILESYSTEMVOLUME": ("Z_PK", "ZNAME"),
    }
    if schema.file_type == "ZUNIFORMTYPEIDENTIFIER":
        needs["ZUNIFORMTYPEIDENTIFIER"] = ("Z_PK", "ZIDENTIFIER")
    if people:
        needs["ZPERSON"] = ("Z_PK", "ZFULLNAME", "ZDISPLAYNAME")
        needs["ZDETECTEDFACE"] = (schema.face_person, schema.face_asset)
    return needs


def _named(
    model: int,
    version: Version | None,
    basis: Version,
    tables: tuple[str, str],
    numbers: tuple[int, int, int, int],
) -> Schema:
    """The names of a library whose entities have these numbers."""
    assets, albums = tables
    album, asset, attributes, keyword = numbers
    return Schema(
        model=model,
        version=version,
        assets=assets,
        albums=albums,
        album_join=f"Z_{album}ASSETS",
        album_join_album=f"Z_{album}ALBUMS",
        album_join_asset=f"Z_{asset}ASSETS",
        album_join_order=f"Z_FOK_{asset}ASSETS",
        keyword_join=f"Z_{attributes}KEYWORDS",
        keyword_join_attributes=f"Z_{attributes}ASSETATTRIBUTES",
        keyword_join_keyword=f"Z_{keyword}KEYWORDS",
        adjusted=basis.adjusted,
        face_person=basis.face_person,
        face_asset=basis.face_asset,
        file_type=basis.file_type,
        syndication=model >= SYNDICATION_MODEL,
    )


def _listed(model: int, version: Version) -> Schema:
    """The names that osxphotos gives a version."""
    numbers = (version.album, version.asset, version.attributes, version.keyword)
    return _named(model, version, version, (version.asset_table, "ZGENERICALBUM"), numbers)


def _discovered(
    connection: sqlite3.Connection, model: int, version: Version | None, basis: Version
) -> tuple[Schema | None, str | None]:
    """The names that the entities of ``Z_PRIMARYKEY`` give, or why there are none.

    Core Data names the table of an entity after the root of its hierarchy (``ZGENERICASSET``
    holds the assets of Photos 5, whose entity Asset is a kind of GenericAsset), and names a
    table that joins two entities ``Z_<entity><relationship>``, after the numbers of the
    entities that declare the relationship: albums put assets in ``Z_<Album>ASSETS``, in the
    columns ``Z_<Album>ALBUMS`` and ``Z_<root of Asset>ASSETS``, and the additional attributes
    of assets have keywords in ``Z_<AdditionalAssetAttributes>KEYWORDS``.
    """
    if not {"Z_ENT", "Z_NAME", "Z_SUPER"} <= _columns(connection, "Z_PRIMARYKEY"):
        return None, "there is no table Z_PRIMARYKEY with the entities of the library"
    entities: dict[str, tuple[int, int]] = {}
    names: dict[int, str] = {}
    for number, name, parent in connection.execute(
        "SELECT Z_ENT, Z_NAME, Z_SUPER FROM Z_PRIMARYKEY"
    ).fetchall():
        if isinstance(number, int) and isinstance(name, str) and _ENTITY.fullmatch(name):
            entities[name] = (number, parent if isinstance(parent, int) else 0)
            names[number] = name

    def root(name: str) -> str:
        seen = {name}
        while (parent := entities[name][1]) in names and names[parent] not in seen:
            name = names[parent]
            seen.add(name)
        return name

    wanted = ("Album", "Asset", "AdditionalAssetAttributes", "Keyword")
    lacking = [name for name in wanted if name not in entities]
    if lacking:
        return None, f"Z_PRIMARYKEY names no entity {', '.join(lacking)}"
    asset_root = root("Asset")
    numbers = (
        entities["Album"][0],
        entities[asset_root][0],
        entities["AdditionalAssetAttributes"][0],
        entities["Keyword"][0],
    )
    tables = (f"Z{asset_root.upper()}", f"Z{root('Album').upper()}")
    return _named(model, version, basis, tables, numbers), None
