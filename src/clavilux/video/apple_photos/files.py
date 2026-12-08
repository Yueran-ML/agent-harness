"""What Apple writes into its files that an import reads: the id of a live photo, and XMP.

**The id of a live photo.** An iPhone writes the same id into the two files of a live photo:
into the picture as the tag 17 (``ContentIdentifier``) of Apple's maker note of its EXIF, and
into the video as the QuickTime metadata ``com.apple.quicktime.content.identifier``.
:func:`picture_id` reads it from a JPEG (the ``Exif`` segment ``APP1``) and from a HEIF (the
item ``Exif`` of its ``meta`` box, which ``iloc`` places); :func:`video_id` from a QuickTime
movie (the ``keys`` and ``ilst`` of the ``meta`` box of its ``moov``). Apple's maker note
begins ``Apple iOS``, its byte order follows at byte 12, and its directory at byte 14, with
offsets from its start (as ExifTool reads it).

**XMP.** A sidecar ``.xmp`` that Photos writes beside an exported original holds its keywords
(``dc:subject``), title (``dc:title``), caption (``dc:description``) and place
(``exif:GPSLatitude``, ``exif:GPSLongitude``), :func:`sidecar_of`.

Every file is data from elsewhere: each is read only so far (a megabyte of the head of a
picture, sixteen of the metadata of a movie, one of a sidecar), every size and offset is held to
what was read, and a sidecar that declares a document type, and so could hold entities, is not
parsed. What cannot be read is ``None``, never an error.
"""

import re
import xml.etree.ElementTree as ElementTree
from collections.abc import Iterator
from dataclasses import dataclass
from pathlib import Path
from typing import BinaryIO, Literal

__all__ = ["Sidecar", "picture_id", "sidecar_of", "video_id"]

_HEAD_MOST = 1 << 20
"""How much of the head of a JPEG is read for its EXIF, and the most of an item of a HEIF."""

_BOX_MOST = 16 << 20
"""The largest box of a movie or a HEIF that is read whole."""

_SIDECAR_MOST = 1 << 20

_ENTRIES_MOST = 1024
"""The most entries of a directory of EXIF that are read."""

_CONTENT_ID = 17
_EXIF_POINTER = 0x8769
_MAKER_NOTE = 0x927C
_APPLE = b"Apple iOS\x00"
_CONTENT_KEY = b"com.apple.quicktime.content.identifier"

_SIZES = {1: 1, 2: 1, 3: 2, 4: 4, 5: 8, 6: 1, 7: 1, 8: 2, 9: 4, 10: 8, 11: 4, 12: 8, 13: 4}
"""The bytes of one value of each type of TIFF."""

_Order = Literal["little", "big"]
_Entry = tuple[int, int, bytes]
"""An entry of a directory of TIFF: its type, its count, and the four bytes of its value."""

_RDF = "{http://www.w3.org/1999/02/22-rdf-syntax-ns#}"
_DC = "{http://purl.org/dc/elements/1.1/}"
_EXIF = "{http://ns.adobe.com/exif/1.0/}"
_XML = "{http://www.w3.org/XML/1998/namespace}"
_COORDINATE = re.compile(
    r"\s*(\d{1,3}),(\d{1,2}(?:\.\d+)?)(?:,(\d{1,2}(?:\.\d+)?))?\s*([NSEWnsew])\s*"
)
_DECIMAL = re.compile(r"\s*([+-]?\d{1,3}(?:\.\d+)?)\s*")


@dataclass(frozen=True, slots=True)
class Sidecar:
    """What a sidecar of XMP says of its picture.

    Attributes:
        keywords: Its keywords, in order.
        title: Its title.
        caption: Its caption.
        place: Where it was taken: degrees north and east.
    """

    keywords: tuple[str, ...] = ()
    title: str | None = None
    caption: str | None = None
    place: tuple[float, float] | None = None


def picture_id(path: Path) -> str | None:
    """Return the id of the live photo that a JPEG or a HEIF is the picture of, if it says one."""
    try:
        with path.open("rb") as file:
            head = file.read(12)
            file.seek(0)
            if head[:2] == b"\xff\xd8":
                tiff = _jpeg_exif(file.read(_HEAD_MOST))
            elif head[4:8] == b"ftyp":
                tiff = _heif_exif(file)
            else:
                return None
    except OSError:
        return None
    return _content_id(tiff) if tiff else None


def video_id(path: Path) -> str | None:
    """Return the id of the live photo that a QuickTime movie is the video of, if it says one."""
    try:
        with path.open("rb") as file:
            moov = _top_box(file, b"moov")
    except OSError:
        return None
    if moov is None:
        return None
    meta = next((body for kind, body in _boxes(moov) if kind == b"meta"), None)
    return _quicktime_id(meta) if meta is not None else None


def sidecar_of(path: Path) -> Sidecar | None:
    """Read a sidecar of XMP, or ``None`` where it cannot be read."""
    try:
        with path.open("rb") as file:
            data = file.read(_SIDECAR_MOST + 1)
    except OSError:
        return None
    if len(data) > _SIDECAR_MOST or re.search(rb"<!\s*(DOCTYPE|ENTITY)", data, re.IGNORECASE):
        return None
    try:
        root = ElementTree.fromstring(data)
    except ElementTree.ParseError:
        return None
    keywords: list[str] = []
    title = caption = None
    latitude = longitude = None
    for description in root.iter(f"{_RDF}Description"):
        for subject in description.iter(f"{_DC}subject"):
            for item in subject.iter(f"{_RDF}li"):
                text = (item.text or "").strip()
                if text and text not in keywords:
                    keywords.append(text)
        title = title or _alternative(description.find(f"{_DC}title"))
        caption = caption or _alternative(description.find(f"{_DC}description"))
        if latitude is None:
            latitude = _coordinate(description, "GPSLatitude", 90)
        if longitude is None:
            longitude = _coordinate(description, "GPSLongitude", 180)
    place = (latitude, longitude) if latitude is not None and longitude is not None else None
    return Sidecar(tuple(keywords), title, caption, place)


def _alternative(element: ElementTree.Element | None) -> str | None:
    """The text of a property of alternatives in languages: ``x-default``, else the first."""
    if element is None:
        return None
    items = list(element.iter(f"{_RDF}li"))
    chosen = next((one for one in items if one.get(f"{_XML}lang") == "x-default"), None)
    chosen = chosen if chosen is not None else (items[0] if items else element)
    text = (chosen.text or "").strip()
    return text or None


def _coordinate(description: ElementTree.Element, name: str, most: int) -> float | None:
    """A coordinate of GPS of XMP, ``DDD,MM,SSk`` or ``DDD,MM.mmk``, as signed degrees."""
    given = description.get(f"{_EXIF}{name}")
    if given is None:
        child = description.find(f"{_EXIF}{name}")
        given = child.text if child is not None else None
    if not given:
        return None
    matched = _COORDINATE.fullmatch(given)
    if matched is not None:
        degrees, minutes, seconds, way = matched.groups()
        value = float(degrees) + float(minutes) / 60 + float(seconds or 0) / 3600
        value = -value if way.upper() in "SW" else value
    elif (decimal := _DECIMAL.fullmatch(given)) is not None:
        value = float(decimal.group(1))
    else:
        return None
    return value if -most <= value <= most else None


def _jpeg_exif(data: bytes) -> bytes | None:
    """The TIFF of the EXIF of a JPEG, from the segments before its picture."""
    at = 2
    while at + 4 <= len(data):
        if data[at] != 0xFF:
            return None
        marker = data[at + 1]
        if marker == 0xFF:
            at += 1
            continue
        if marker == 0x01 or 0xD0 <= marker <= 0xD8:
            at += 2
            continue
        if marker in (0xD9, 0xDA):
            return None
        length = int.from_bytes(data[at + 2 : at + 4], "big")
        if length < 2:
            return None
        body = data[at + 4 : at + 2 + length]
        if marker == 0xE1 and body.startswith(b"Exif\x00\x00"):
            return body[6:]
        at += 2 + length
    return None


def _heif_exif(file: BinaryIO) -> bytes | None:
    """The TIFF of the item ``Exif`` of a HEIF."""
    meta = _top_box(file, b"meta")
    if meta is None or len(meta) < 4:
        return None
    children = dict(_boxes(meta, 4))
    item = _exif_item(children.get(b"iinf"))
    places = _places(children.get(b"iloc"), item) if item is not None else None
    if not places:
        return None
    method, extents = places
    payload = b""
    for offset, length in extents:
        if length <= 0 or len(payload) + length > _HEAD_MOST:
            return None
        if method == 0:
            file.seek(offset)
            part = file.read(length)
        elif method == 1:
            part = children.get(b"idat", b"")[offset : offset + length]
        else:
            return None
        if len(part) != length:
            return None
        payload += part
    if len(payload) < 4:
        return None
    start = 4 + int.from_bytes(payload[:4], "big")
    return payload[start:] or None


def _exif_item(iinf: bytes | None) -> int | None:
    """The id of the item ``Exif`` that ``iinf`` names."""
    if iinf is None or len(iinf) < 6:
        return None
    start = 6 if iinf[0] == 0 else 8
    for kind, body in _boxes(iinf, start):
        if kind != b"infe" or len(body) < 4 or body[0] < 2:
            continue
        wide = 4 if body[0] >= 3 else 2
        at = 4 + wide + 2
        if body[at : at + 4] == b"Exif":
            return int.from_bytes(body[4 : 4 + wide], "big")
    return None


def _places(iloc: bytes | None, item: int) -> tuple[int, list[tuple[int, int]]] | None:
    """How an item is made (0 from the file, 1 from ``idat``) and its extents, from ``iloc``."""
    if iloc is None or len(iloc) < 8:
        return None
    version = iloc[0]
    offset_size, length_size = iloc[4] >> 4, iloc[4] & 15
    base_size = iloc[5] >> 4
    index_size = iloc[5] & 15 if version in (1, 2) else 0
    at = 6
    wide = 2 if version < 2 else 4
    count, at = _number(iloc, at, wide)
    for _ in range(min(count, _ENTRIES_MOST)):
        id, at = _number(iloc, at, wide)
        method = 0
        if version in (1, 2):
            method, at = _number(iloc, at, 2)
            method &= 15
        _, at = _number(iloc, at, 2)
        base, at = _number(iloc, at, base_size)
        extents_count, at = _number(iloc, at, 2)
        extents: list[tuple[int, int]] = []
        for _ in range(min(extents_count, _ENTRIES_MOST)):
            _, at = _number(iloc, at, index_size)
            offset, at = _number(iloc, at, offset_size)
            length, at = _number(iloc, at, length_size)
            extents.append((base + offset, length))
        if at > len(iloc):
            return None
        if id == item:
            return method, extents
    return None


def _number(data: bytes, at: int, size: int) -> tuple[int, int]:
    """A big-endian number of ``size`` bytes at ``at`` (0 of none), and where the next begins."""
    return int.from_bytes(data[at : at + size], "big") if size else 0, at + size


def _boxes(data: bytes, start: int = 0) -> Iterator[tuple[bytes, bytes]]:
    """The boxes of ISO BMFF in bytes, each its type and what it holds."""
    at = start
    while at + 8 <= len(data):
        size = int.from_bytes(data[at : at + 4], "big")
        kind = data[at + 4 : at + 8]
        body = at + 8
        if size == 1:
            size = int.from_bytes(data[at + 8 : at + 16], "big")
            body = at + 16
        elif size == 0:
            size = len(data) - at
        if size < body - at or at + size > len(data):
            return
        yield kind, data[body : at + size]
        at += size


def _top_box(file: BinaryIO, wanted: bytes) -> bytes | None:
    """What a box at the top of a file holds, where it is not larger than is read whole."""
    file.seek(0, 2)
    end = file.tell()
    at = 0
    while at + 8 <= end:
        file.seek(at)
        header = file.read(16)
        if len(header) < 8:
            return None
        size = int.from_bytes(header[:4], "big")
        body = at + 8
        if size == 1:
            if len(header) < 16:
                return None
            size = int.from_bytes(header[8:16], "big")
            body = at + 16
        elif size == 0:
            size = end - at
        if size < body - at or at + size > end:
            return None
        if header[4:8] == wanted:
            if size - (body - at) > _BOX_MOST:
                return None
            file.seek(body)
            return file.read(at + size - body)
        at += size
    return None


def _quicktime_id(meta: bytes) -> str | None:
    """The content id of the metadata of a movie: ``keys`` names it, ``ilst`` holds its value.

    QuickTime writes ``meta`` with no version, MP4 as a full box with four bytes of one: both
    are tried.
    """
    for start in (0, 4):
        children = dict(_boxes(meta, start))
        keys, items = children.get(b"keys"), children.get(b"ilst")
        if keys is None or items is None:
            continue
        index = _key_index(keys)
        if index is None:
            return None
        for kind, body in _boxes(items):
            if int.from_bytes(kind, "big") != index:
                continue
            for inner, data in _boxes(body):
                if inner == b"data" and len(data) >= 8:
                    text = data[8:].decode("utf-8", "replace").strip("\x00 ")
                    return text or None
        return None
    return None


def _key_index(keys: bytes) -> int | None:
    """The place, from 1, of the content id among the keys of the metadata of a movie."""
    if len(keys) < 8:
        return None
    count = int.from_bytes(keys[4:8], "big")
    at = 8
    for index in range(1, min(count, _ENTRIES_MOST) + 1):
        size = int.from_bytes(keys[at : at + 4], "big")
        if size < 8 or at + size > len(keys):
            return None
        if keys[at + 8 : at + size] == _CONTENT_KEY:
            return index
        at += size
    return None


def _content_id(tiff: bytes) -> str | None:
    """The content id of Apple's maker note of a TIFF of EXIF."""
    order = _order(tiff[:2])
    if order is None or len(tiff) < 8:
        return None
    first = _directory(tiff, int.from_bytes(tiff[4:8], order), order)
    pointer = first.get(_EXIF_POINTER)
    if pointer is None:
        return None
    exif = _directory(tiff, int.from_bytes(pointer[2], order), order)
    entry = exif.get(_MAKER_NOTE)
    note = _value(tiff, entry, order) if entry is not None else None
    if note is None or not note.startswith(_APPLE):
        return None
    note_order = _order(note[12:14])
    if note_order is None:
        return None
    entry = _directory(note, 14, note_order).get(_CONTENT_ID)
    value = _value(note, entry, note_order) if entry is not None else None
    if value is None:
        return None
    text = value.split(b"\x00", 1)[0].decode("ascii", "replace").strip()
    return text or None


def _order(mark: bytes) -> _Order | None:
    return "little" if mark == b"II" else "big" if mark == b"MM" else None


def _directory(data: bytes, offset: int, order: _Order) -> dict[int, _Entry]:
    """The entries of a directory of TIFF by their tags; none where it is not within ``data``."""
    entries: dict[int, _Entry] = {}
    if offset < 0 or offset + 2 > len(data):
        return entries
    count = int.from_bytes(data[offset : offset + 2], order)
    for index in range(min(count, _ENTRIES_MOST)):
        at = offset + 2 + 12 * index
        if at + 12 > len(data):
            break
        tag = int.from_bytes(data[at : at + 2], order)
        kind = int.from_bytes(data[at + 2 : at + 4], order)
        count_of = int.from_bytes(data[at + 4 : at + 8], order)
        entries.setdefault(tag, (kind, count_of, data[at + 8 : at + 12]))
    return entries


def _value(data: bytes, entry: _Entry, order: _Order) -> bytes | None:
    """The bytes of the value of an entry: in it where they fit, else at its offset."""
    kind, count, field = entry
    size = _SIZES.get(kind, 0) * count
    if size <= 0 or size > len(data):
        return None
    if size <= 4:
        return field[:size]
    start = int.from_bytes(field, order)
    if start + size > len(data):
        return None
    return data[start : start + size]
