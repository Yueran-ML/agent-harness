"""What osxphotos found out about each version of the database of Apple Photos.

Photos keeps its library in a Core Data store, ``database/Photos.sqlite``. Core Data names a
table that joins two entities after the numbers of those entities, and every release of
macOS so far has renumbered them, so the table that puts photos in albums is ``Z_26ASSETS``
on macOS 10.15 and ``Z_34ASSETS`` on 27. The reader finds the numbers in ``Z_PRIMARYKEY`` of
each library first (:mod:`columbina.video.apple_photos.schema`); this table is what it
falls back on, and where it learns the names that the numbers do not give: the table of
assets, the column that marks an edit, the columns that tie a face to its person and its
photo, and the column that gives the type of a file of an asset.

Only facts are copied, none of its code, from osxphotos as its main branch on GitHub stood in
November 2026 (https://github.com/RhetTbull/osxphotos):

- the ranges of ``PLModelVersion`` of each version of Photos, from ``_PHOTOS_5_MODEL_VERSION``
  to ``_PHOTOS_12_3_MODEL_VERSION`` in ``osxphotos/_constants.py``;
- the names of tables and columns, from ``_DB_TABLE_NAMES`` in the same file (the keys
  ``ASSET``, ``ALBUM_JOIN``, ``ALBUM_SORT_ORDER``, ``ASSET_ALBUM_JOIN``, ``KEYWORD_JOIN``,
  ``HAS_ADJUSTMENTS``, ``DETECTED_FACE_PERSON_FK``, ``DETECTED_FACE_ASSET_FK`` and
  ``UTI_ORIGINAL``);
- the first model with the columns of syndication, ``_PHOTOS_SYNDICATION_MODEL_VERSION``;
- the releases of macOS, from the comments beside them and the README of osxphotos.

osxphotos is under the MIT License, whose notice follows:

    MIT License

    Copyright (c) 2019-2026 Rhet Turnbull

    Permission is hereby granted, free of charge, to any person obtaining a copy
    of this software and associated documentation files (the "Software"), to deal
    in the Software without restriction, including without limitation the rights
    to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
    copies of the Software, and to permit persons to whom the Software is
    furnished to do so, subject to the following conditions:

    The above copyright notice and this permission notice shall be included in all
    copies or substantial portions of the Software.

    THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
    IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
    FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
    AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
    LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
    OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
    SOFTWARE.
"""

from dataclasses import dataclass

__all__ = [
    "FIRST_MODEL",
    "SYNDICATION_MODEL",
    "VERSIONS",
    "Version",
    "known",
    "nearest",
]

FIRST_MODEL = 13000
"""The lowest ``PLModelVersion`` of Photos 5 (macOS 10.15), the first with ``Photos.sqlite``."""

SYNDICATION_MODEL = 15323
"""The first model with the columns of "Shared with You" (macOS 12.0.1); betas before it differ."""


@dataclass(frozen=True, slots=True)
class Version:
    """A version of the database of Photos, as osxphotos knows it.

    Attributes:
        photos: The version of Photos, as osxphotos numbers it ("9.6" for macOS 14.6).
        macos: The release of macOS that it came with.
        lowest: Its lowest ``PLModelVersion``.
        highest: Its highest ``PLModelVersion``.
        asset_table: The table of photos and videos.
        album: The number of the entity Album, which names the table that puts assets in albums
            (``Z_<album>ASSETS``) and its column of albums (``Z_<album>ALBUMS``).
        asset: The number of the entity that the albums' table names its assets after
            (``Z_<asset>ASSETS``, ordered by ``Z_FOK_<asset>ASSETS``).
        attributes: The number of the entity AdditionalAssetAttributes, which names the table
            of keywords (``Z_<attributes>KEYWORDS``) and its column of assets.
        keyword: The number of the entity Keyword, which names that table's column of keywords.
        adjusted: The column of the table of assets that is not 0 for an edited asset.
        face_person: The column of ``ZDETECTEDFACE`` that names a face's person.
        face_asset: The column of ``ZDETECTEDFACE`` that names a face's asset.
        file_type: The column of ``ZINTERNALRESOURCE`` that gives the type of a file: a key
            of the table ``ZUNIFORMTYPEIDENTIFIER`` (``ZUNIFORMTYPEIDENTIFIER``), or, from
            Photos 7, a code of Photos (``ZCOMPACTUTI``, see
            :data:`columbina.video.apple_photos.raw.COMPACT_RAW_TYPES`).
    """

    photos: str
    macos: str
    lowest: int
    highest: int
    asset_table: str
    album: int
    asset: int
    attributes: int
    keyword: int
    adjusted: str
    face_person: str
    face_asset: str
    file_type: str


def _version(
    photos: str,
    macos: str,
    models: tuple[int, int],
    joins: tuple[int, int, int],
    *,
    asset_table: str = "ZASSET",
    adjusted: str = "ZHASADJUSTMENTS",
    faces: tuple[str, str] = ("ZPERSONFORFACE", "ZASSETFORFACE"),
    file_type: str = "ZCOMPACTUTI",
) -> Version:
    album, asset, keyword = joins
    return Version(
        photos=photos,
        macos=macos,
        lowest=models[0],
        highest=models[1],
        asset_table=asset_table,
        album=album,
        asset=asset,
        attributes=1,
        keyword=keyword,
        adjusted=adjusted,
        face_person=faces[0],
        face_asset=faces[1],
        file_type=file_type,
    )


_OLD_FACES = ("ZPERSON", "ZASSET")
_KEYED_TYPE = "ZUNIFORMTYPEIDENTIFIER"
_STATE = "ZADJUSTMENTSSTATE"

VERSIONS: tuple[Version, ...] = (
    _version(
        "5",
        "10.15",
        (13000, 13999),
        (26, 34, 37),
        asset_table="ZGENERICASSET",
        faces=_OLD_FACES,
        file_type=_KEYED_TYPE,
    ),
    _version("6", "11", (14000, 14999), (26, 3, 36), faces=_OLD_FACES, file_type=_KEYED_TYPE),
    _version("7", "12", (15000, 15999), (27, 3, 38), faces=_OLD_FACES),
    _version("8", "13", (16000, 16999), (28, 3, 40), faces=_OLD_FACES),
    _version("9", "14.0-14.5", (17000, 17599), (28, 3, 40)),
    _version("9.6", "14.6", (17600, 17999), (29, 3, 41)),
    _version("9.9", "15.0 beta 1", (18000, 18200), (31, 3, 48), adjusted=_STATE),
    _version("10", "15", (18201, 18999), (30, 3, 47), adjusted=_STATE),
    _version("11", "26.0", (19063, 19319), (32, 3, 51), adjusted=_STATE),
    _version("11.1", "26.1", (19320, 19999), (33, 3, 52), adjusted=_STATE),
    _version("12", "27.0", (270000000, 270299999), (34, 3, 53), adjusted=_STATE),
    _version("12.3", "27.3", (270300000, 270999999), (35, 3, 54), adjusted=_STATE),
)
"""Every version that osxphotos knows, oldest first."""


def known(model: int) -> Version | None:
    """Return the version whose range holds a model, or ``None`` for one that osxphotos lacks."""
    return next((one for one in VERSIONS if one.lowest <= model <= one.highest), None)


def nearest(model: int) -> Version | None:
    """Return the newest version that is not newer than a model, or ``None`` below them all.

    A library of a model that osxphotos lacks is read with the names of this version, each of
    them checked against the library before it is used.
    """
    return next((one for one in reversed(VERSIONS) if one.lowest <= model), None)
