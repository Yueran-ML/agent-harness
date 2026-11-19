"""Photos libraries made by the tests: a folder and a ``Photos.sqlite`` with only what is read.

Two layouts stand for two versions of Photos whose tables are numbered differently, as
osxphotos lists them: Photos 5 of macOS 10.15 (``ZGENERICASSET``, ``Z_26ASSETS`` with
``Z_34ASSETS``, ``Z_37KEYWORDS``, faces by ``ZPERSON`` and ``ZASSET``, types of files as keys
of ``ZUNIFORMTYPEIDENTIFIER``) and Photos 10 of macOS 15 (``ZASSET``, ``Z_30ASSETS`` with
``Z_3ASSETS``, ``Z_47KEYWORDS``, ``ZADJUSTMENTSSTATE``, faces by ``ZPERSONFORFACE`` and
``ZASSETFORFACE``, types of files as codes in ``ZCOMPACTUTI``, and the columns of "Shared with
You"). The primary keys of the additional attributes of assets differ from those
of the assets, as they come to in a library that has lived a while.
"""

import plistlib
import sqlite3
from collections.abc import Generator, Mapping, Sequence
from contextlib import contextmanager
from dataclasses import dataclass, field
from pathlib import Path

__all__ = ["CATALINA", "SEQUOIA", "Layout", "Library", "made"]


@dataclass(frozen=True)
class Layout:
    """How one version of Photos lays its database out.

    Attributes:
        model: Its ``PLModelVersion``.
        assets: The table of assets.
        entities: The rows of ``Z_PRIMARYKEY``: name, number and the number of the parent.
        album: The number that names the table of albums' assets.
        asset: The number that names the assets of that table.
        keyword: The number that names the keywords of the table of keywords.
        adjusted: The column that marks an edit.
        face_person: The column of a face's person.
        face_asset: The column of a face's asset.
        file_type: The column of a resource that gives the type of its file.
        syndication: Whether there are the columns of "Shared with You".
    """

    model: int
    assets: str
    entities: tuple[tuple[str, int, int], ...]
    album: int
    asset: int
    keyword: int
    adjusted: str
    face_person: str
    face_asset: str
    file_type: str
    syndication: bool


CATALINA = Layout(
    model=13703,
    assets="ZGENERICASSET",
    entities=(
        ("AdditionalAssetAttributes", 1, 0),
        ("GenericAlbum", 25, 0),
        ("Album", 26, 25),
        ("Folder", 32, 25),
        ("GenericAsset", 34, 0),
        ("Asset", 35, 34),
        ("Keyword", 37, 0),
        ("Person", 45, 0),
    ),
    album=26,
    asset=34,
    keyword=37,
    adjusted="ZHASADJUSTMENTS",
    face_person="ZPERSON",
    face_asset="ZASSET",
    file_type="ZUNIFORMTYPEIDENTIFIER",
    syndication=False,
)

SEQUOIA = Layout(
    model=18301,
    assets="ZASSET",
    entities=(
        ("AdditionalAssetAttributes", 1, 0),
        ("Asset", 3, 0),
        ("GenericAlbum", 28, 0),
        ("Album", 30, 28),
        ("Folder", 39, 28),
        ("Keyword", 47, 0),
        ("Person", 55, 0),
    ),
    album=30,
    asset=3,
    keyword=47,
    adjusted="ZADJUSTMENTSSTATE",
    face_person="ZPERSONFORFACE",
    face_asset="ZASSETFORFACE",
    file_type="ZCOMPACTUTI",
    syndication=True,
)


def _tables(layout: Layout) -> dict[str, tuple[str, ...]]:
    syndication = ("ZSYNDICATIONIDENTIFIER", "ZSYNDICATIONHISTORY") if layout.syndication else ()
    return {
        "Z_METADATA": ("Z_VERSION", "Z_UUID", "Z_PLIST"),
        "Z_PRIMARYKEY": ("Z_ENT", "Z_NAME", "Z_SUPER", "Z_MAX"),
        layout.assets: (
            "Z_PK",
            "Z_ENT",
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
            layout.adjusted,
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
        "Z_1KEYWORDS": ("Z_1ASSETATTRIBUTES", f"Z_{layout.keyword}KEYWORDS"),
        "ZGENERICALBUM": (
            "Z_PK",
            "Z_ENT",
            "ZUUID",
            "ZTITLE",
            "ZKIND",
            "ZPARENTFOLDER",
            "Z_FOK_PARENTFOLDER",
            "ZTRASHEDSTATE",
            "ZCUSTOMSORTKEY",
            "ZCUSTOMSORTASCENDING",
        ),
        f"Z_{layout.album}ASSETS": (
            f"Z_{layout.album}ALBUMS",
            f"Z_{layout.asset}ASSETS",
            f"Z_FOK_{layout.asset}ASSETS",
        ),
        "ZINTERNALRESOURCE": (
            "Z_PK",
            "ZASSET",
            "ZDATASTORESUBTYPE",
            "ZLOCALAVAILABILITY",
            "ZFILESYSTEMVOLUME",
            layout.file_type,
        ),
        "ZUNIFORMTYPEIDENTIFIER": ("Z_PK", "ZIDENTIFIER"),
        "ZFILESYSTEMBOOKMARK": ("Z_PK", "ZRESOURCE", "ZPATHRELATIVETOVOLUME"),
        "ZFILESYSTEMVOLUME": ("Z_PK", "ZNAME"),
        "ZPERSON": ("Z_PK", "ZFULLNAME", "ZDISPLAYNAME"),
        "ZDETECTEDFACE": ("Z_PK", layout.face_person, layout.face_asset),
    }


@dataclass
class Library:
    """A library being made: its folder, and its database open for writing.

    Attributes:
        root: The folder of the library.
        layout: Its version.
        connection: Its database.
        top: The primary key of the folder that holds all albums.
        pks: The primary key of each asset, by its UUID.
        columns: The columns of each table that was made.
        last: The last primary key given out.
    """

    root: Path
    layout: Layout
    connection: sqlite3.Connection
    top: int = 0
    pks: dict[str, int] = field(default_factory=dict[str, int])
    columns: dict[str, tuple[str, ...]] = field(default_factory=dict[str, tuple[str, ...]])
    last: int = 0

    def _key(self) -> int:
        self.last += 1
        return self.last

    def insert(self, table: str, values: Mapping[str, object]) -> None:
        """Put a row in a table, with the values of the columns that the table has."""
        have = self.columns.get(table)
        if have is None:
            return
        kept = {column: value for column, value in values.items() if column in have}
        names = ", ".join(kept)
        marks = ", ".join("?" for _ in kept)
        self.connection.execute(
            f"INSERT INTO {table} ({names}) VALUES ({marks})", tuple(kept.values())
        )

    def asset(
        self,
        uuid: str | None = None,
        *,
        kind: int = 0,
        subtype: int = 0,
        folder: str | None = None,
        file: str | None = None,
        favorite: bool = False,
        hidden: bool = False,
        trashed: int = 0,
        created: float | None = 600_000_000.0,
        utc_offset: int | None = 0,
        zone: str | None = "GMT",
        latitude: float | None = -180.0,
        longitude: float | None = -180.0,
        width: int = 4032,
        height: int = 3024,
        burst: str | None = None,
        pick: int | None = None,
        adjusted: int = 0,
        uti: str = "public.jpeg",
        title: str | None = None,
        description: str | None = None,
        keywords: Sequence[str] = (),
        original_name: str | None = None,
        local: int | None = 1,
        shared: bool = False,
        moment: bool = False,
        syndication: str | None = None,
        saved: int = 0,
        raw_original: bool = False,
    ) -> str:
        """Add an asset, and return its UUID."""
        pk = self._key()
        uuid = uuid or f"{pk:08X}-0000-4000-8000-{pk:012X}"
        folder = uuid[0] if folder is None else folder
        file = file if file is not None else f"{uuid}.{'mov' if kind == 1 else 'jpeg'}"
        self.pks[uuid] = pk
        self.insert(
            self.layout.assets,
            {
                "Z_PK": pk,
                "Z_ENT": 3,
                "ZUUID": uuid,
                "ZDIRECTORY": folder,
                "ZFILENAME": file,
                "ZKIND": kind,
                "ZKINDSUBTYPE": subtype,
                "ZFAVORITE": int(favorite),
                "ZHIDDEN": int(hidden),
                "ZTRASHEDSTATE": trashed,
                "ZDATECREATED": created,
                "ZLATITUDE": latitude,
                "ZLONGITUDE": longitude,
                "ZWIDTH": width,
                "ZHEIGHT": height,
                "ZAVALANCHEUUID": burst,
                "ZAVALANCHEPICKTYPE": pick,
                "ZUNIFORMTYPEIDENTIFIER": uti,
                "ZCLOUDBATCHPUBLISHDATE": 700_000_000.0 if shared else None,
                "ZMOMENTSHARE": 9 if moment else None,
                self.layout.adjusted: adjusted,
            },
        )
        attributes = pk + 1000
        described = None
        if description is not None:
            described = self._key()
            self.insert("ZASSETDESCRIPTION", {"Z_PK": described, "ZLONGDESCRIPTION": description})
        self.insert(
            "ZADDITIONALASSETATTRIBUTES",
            {
                "Z_PK": attributes,
                "ZASSET": pk,
                "ZTITLE": title,
                "ZORIGINALFILENAME": original_name,
                "ZTIMEZONEOFFSET": utc_offset,
                "ZTIMEZONENAME": zone,
                "ZASSETDESCRIPTION": described,
                "ZSYNDICATIONIDENTIFIER": syndication,
                "ZSYNDICATIONHISTORY": saved,
                "ZORIGINALRESOURCECHOICE": int(raw_original),
            },
        )
        for keyword in keywords:
            found = self.connection.execute(
                "SELECT Z_PK FROM ZKEYWORD WHERE ZTITLE = ?", (keyword,)
            ).fetchone()
            number = int(found[0]) if found else self._key()
            if not found:
                self.insert("ZKEYWORD", {"Z_PK": number, "ZTITLE": keyword})
            self.insert(
                "Z_1KEYWORDS",
                {"Z_1ASSETATTRIBUTES": attributes, f"Z_{self.layout.keyword}KEYWORDS": number},
            )
        self.resource(uuid, 0)
        self.resource(uuid, 1, local=local)
        return uuid

    def resource(
        self,
        uuid: str,
        subtype: int,
        *,
        local: int | None = 1,
        volume: str | None = None,
        path: str | None = None,
        filetype: str | None = None,
    ) -> None:
        """Add a resource of an asset, with a bookmark on a volume of the Mac if it has one.

        ``filetype`` is what the layout keeps of the type of its file: an identifier, which
        Photos 5 keeps in a row of ``ZUNIFORMTYPEIDENTIFIER``, or a code of ``ZCOMPACTUTI``.
        """
        pk = self._key()
        typed: object = filetype
        if filetype is not None and self.layout.file_type == "ZUNIFORMTYPEIDENTIFIER":
            typed = self._key()
            self.insert("ZUNIFORMTYPEIDENTIFIER", {"Z_PK": typed, "ZIDENTIFIER": filetype})
        volume_pk = None
        if volume is not None:
            volume_pk = self._key()
            self.insert("ZFILESYSTEMVOLUME", {"Z_PK": volume_pk, "ZNAME": volume})
        self.insert(
            "ZINTERNALRESOURCE",
            {
                "Z_PK": pk,
                "ZASSET": self.pks[uuid],
                "ZDATASTORESUBTYPE": subtype,
                "ZLOCALAVAILABILITY": local,
                "ZFILESYSTEMVOLUME": volume_pk,
                self.layout.file_type: typed,
            },
        )
        if path is not None:
            self.insert(
                "ZFILESYSTEMBOOKMARK",
                {"Z_PK": self._key(), "ZRESOURCE": pk, "ZPATHRELATIVETOVOLUME": path},
            )

    def collection(
        self,
        kind: int,
        title: str | None,
        *,
        parent: int | None,
        order: int | None,
        sort: int = 0,
        ascending: int = 1,
        trashed: int = 0,
    ) -> int:
        """Add a row of ``ZGENERICALBUM``, and return its primary key."""
        pk = self._key()
        self.insert(
            "ZGENERICALBUM",
            {
                "Z_PK": pk,
                "Z_ENT": self.layout.album,
                "ZUUID": f"{pk:08X}-1111-4000-8000-{pk:012X}",
                "ZTITLE": title,
                "ZKIND": kind,
                "ZPARENTFOLDER": parent,
                "Z_FOK_PARENTFOLDER": order,
                "ZTRASHEDSTATE": trashed,
                "ZCUSTOMSORTKEY": sort,
                "ZCUSTOMSORTASCENDING": ascending,
            },
        )
        return pk

    def folder(self, title: str, *, order: int, parent: int | None = None) -> int:
        """Add a folder of albums, at the top unless it is in another."""
        return self.collection(4000, title, parent=parent or self.top, order=order)

    def album(
        self,
        title: str,
        assets: Sequence[str] = (),
        *,
        order: int,
        parent: int | None = None,
        kind: int = 2,
        sort: int = 0,
        ascending: int = 1,
        trashed: int = 0,
        places: Sequence[int] | None = None,
    ) -> int:
        """Add an album with assets, put by hand at ``places`` (1024, 2048 and on by default)."""
        pk = self.collection(
            kind,
            title,
            parent=parent or self.top,
            order=order,
            sort=sort,
            ascending=ascending,
            trashed=trashed,
        )
        places = places if places is not None else [1024 * (n + 1) for n in range(len(assets))]
        for uuid, place in zip(assets, places, strict=True):
            self.insert(
                f"Z_{self.layout.album}ASSETS",
                {
                    f"Z_{self.layout.album}ALBUMS": pk,
                    f"Z_{self.layout.asset}ASSETS": self.pks[uuid],
                    f"Z_FOK_{self.layout.asset}ASSETS": place,
                },
            )
        return pk

    def person(self, full: str | None, shown: str | None = None) -> int:
        """Add a person, and return its primary key."""
        pk = self._key()
        self.insert("ZPERSON", {"Z_PK": pk, "ZFULLNAME": full, "ZDISPLAYNAME": shown})
        return pk

    def face(self, person: int, uuid: str) -> None:
        """Say that a person is in an asset."""
        self.insert(
            "ZDETECTEDFACE",
            {
                "Z_PK": self._key(),
                self.layout.face_person: person,
                self.layout.face_asset: self.pks[uuid],
            },
        )

    def put(self, relative: str, data: bytes = b"made by a test") -> Path:
        """Write a file into the library, at a path relative to it."""
        path = self.root.joinpath(*relative.split("/"))
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(data)
        return path

    def commit(self) -> None:
        """Write what was added."""
        self.connection.commit()


@contextmanager
def made(
    root: Path,
    layout: Layout,
    *,
    without: Sequence[str] = (),
    metadata: Mapping[str, object] | None = None,
    wal: bool = False,
) -> Generator[Library]:
    """Make a library in ``root`` and yield it; its database is closed afterwards.

    Args:
        root: The folder of the library, which is made.
        layout: The version of Photos to lay the database out as.
        without: Tables (``ZPERSON``) and columns (``ZGENERICALBUM.ZTITLE``) to leave out.
        metadata: The plist of ``Z_METADATA``, if not one with the layout's model.
        wal: Whether the database keeps a write-ahead log, as Photos does.
    """
    (root / "database").mkdir(parents=True)
    connection = sqlite3.connect(root / "database" / "Photos.sqlite")
    try:
        if wal:
            connection.execute("PRAGMA journal_mode=WAL")
        library = Library(root=root, layout=layout, connection=connection)
        for table, columns in _tables(layout).items():
            if table in without:
                continue
            kept = tuple(column for column in columns if f"{table}.{column}" not in without)
            library.columns[table] = kept
            connection.execute(f"CREATE TABLE {table} ({', '.join(kept)})")
        plist = {"PLModelVersion": layout.model} if metadata is None else dict(metadata)
        library.insert(
            "Z_METADATA",
            {
                "Z_VERSION": 1,
                "Z_UUID": "test",
                "Z_PLIST": plistlib.dumps(plist, fmt=plistlib.FMT_BINARY),
            },
        )
        for name, number, parent in layout.entities:
            library.insert(
                "Z_PRIMARYKEY", {"Z_ENT": number, "Z_NAME": name, "Z_SUPER": parent, "Z_MAX": 0}
            )
        library.collection(3998, None, parent=None, order=None)
        library.top = library.collection(3999, None, parent=None, order=None)
        library.commit()
        yield library
        library.commit()
    finally:
        connection.close()
