"""Files that an iPhone and Photos write, made by the tests, with only what an import reads.

A JPEG is its head alone: ``APP1`` with EXIF whose maker note is Apple's, and its end. A HEIF is
``ftyp``, a ``meta`` with the item ``Exif`` (placed in the file, or in ``idat``) and ``mdat``.
A QuickTime movie is ``ftyp``, ``mdat`` and, at the end as cameras write it, a ``moov`` whose
``meta`` holds the keys of QuickTime with their values. A sidecar of XMP is as Photos writes
one. None of them is a picture or a movie that can be decoded.
"""

from collections.abc import Sequence
from typing import Literal
from xml.sax.saxutils import escape

__all__ = ["box", "full_box", "heif_with", "jpeg_with", "movie_with", "tiff_with", "xmp"]

CONTENT_KEY = b"com.apple.quicktime.content.identifier"


def box(kind: bytes, body: bytes) -> bytes:
    """A box of ISO BMFF."""
    return (8 + len(body)).to_bytes(4, "big") + kind + body


def full_box(kind: bytes, version: int, body: bytes) -> bytes:
    """A box with a version and flags."""
    return box(kind, bytes([version, 0, 0, 0]) + body)


def tiff_with(
    content_id: str | None,
    *,
    order: Literal["II", "MM"] = "MM",
    maker: bytes = b"Apple iOS\x00",
) -> bytes:
    """A TIFF of EXIF whose maker note is Apple's, with the id of a live photo where one is given.

    Its directories: the first points to that of EXIF, which holds the maker note; Apple's maker
    note has its own byte order (``MM``) and a directory at its byte 14, with tag 17 the id.
    """
    endian: Literal["little", "big"] = "little" if order == "II" else "big"

    def entry(tag: int, kind: int, count: int, value: int, *, big: bool = False) -> bytes:
        way: Literal["little", "big"] = "big" if big else endian
        return (
            tag.to_bytes(2, way)
            + kind.to_bytes(2, way)
            + count.to_bytes(4, way)
            + value.to_bytes(4, way)
        )

    if content_id is None:
        note = maker + b"\x00\x01MM" + (0).to_bytes(2, "big") + bytes(4)
    else:
        text = content_id.encode("ascii") + b"\x00"
        directory = (1).to_bytes(2, "big") + entry(17, 2, len(text), 32, big=True) + bytes(4)
        note = maker + b"\x00\x01MM" + directory + text
    exif_at = 8 + 18
    note_at = exif_at + 18
    first = (1).to_bytes(2, endian) + entry(0x8769, 4, 1, exif_at) + bytes(4)
    exif = (1).to_bytes(2, endian) + entry(0x927C, 7, len(note), note_at) + bytes(4)
    head = order.encode("ascii") + (42).to_bytes(2, endian) + (8).to_bytes(4, endian)
    return head + first + exif + note


def jpeg_with(content_id: str | None, *, order: Literal["II", "MM"] = "MM") -> bytes:
    """The head of a JPEG of an iPhone, a segment before its EXIF, and its end."""
    payload = b"Exif\x00\x00" + tiff_with(content_id, order=order)
    jfif = b"\xff\xe0" + (16).to_bytes(2, "big") + b"JFIF\x00\x01\x01\x00\x00\x01\x00\x01\x00\x00"
    app1 = b"\xff\xe1" + (len(payload) + 2).to_bytes(2, "big") + payload
    return b"\xff\xd8" + jfif + app1 + b"\xff\xd9"


def heif_with(content_id: str | None, *, in_idat: bool = False) -> bytes:
    """A HEIF whose item ``Exif`` holds the id, in ``mdat`` (``iloc`` version 1) or ``idat``."""
    payload = (6).to_bytes(4, "big") + b"Exif\x00\x00" + tiff_with(content_id)
    ftyp = box(b"ftyp", b"heic" + bytes(4) + b"mif1heic")
    hdlr = full_box(b"hdlr", 0, bytes(4) + b"pict" + bytes(12) + b"\x00")
    infe = full_box(b"infe", 2, (1).to_bytes(2, "big") + bytes(2) + b"Exif" + b"\x00")
    picture = full_box(b"infe", 2, (2).to_bytes(2, "big") + bytes(2) + b"hvc1" + b"\x00")
    iinf = full_box(b"iinf", 0, (2).to_bytes(2, "big") + picture + infe)

    def iloc(offset: int) -> bytes:
        item = (
            (1).to_bytes(2, "big")
            + (1 if in_idat else 0).to_bytes(2, "big")
            + bytes(2)
            + (1).to_bytes(2, "big")
            + offset.to_bytes(4, "big")
            + len(payload).to_bytes(4, "big")
        )
        return full_box(b"iloc", 1, bytes([0x44, 0x00]) + (1).to_bytes(2, "big") + item)

    if in_idat:
        meta = full_box(b"meta", 0, hdlr + iinf + iloc(0) + box(b"idat", payload))
        return ftyp + meta + box(b"mdat", bytes(16))
    sized = full_box(b"meta", 0, hdlr + iinf + iloc(0))
    at = len(ftyp) + len(sized) + 8
    return ftyp + full_box(b"meta", 0, hdlr + iinf + iloc(at)) + box(b"mdat", payload)


def movie_with(content_id: str | None, *, full_meta: bool = False) -> bytes:
    """A QuickTime movie whose metadata says the id, its ``moov`` after its ``mdat``.

    ``meta`` is written as QuickTime writes it, with no version, or as a full box of MP4.
    """

    def key(name: bytes) -> bytes:
        return (8 + len(name)).to_bytes(4, "big") + b"mdta" + name

    def value(index: int, text: str) -> bytes:
        data = box(b"data", (1).to_bytes(4, "big") + bytes(4) + text.encode("utf-8"))
        return box(index.to_bytes(4, "big"), data)

    names: Sequence[bytes] = [b"com.apple.quicktime.location.ISO6709"]
    values = value(1, "+48.8566+002.3522/")
    if content_id is not None:
        names = [*names, CONTENT_KEY]
        values += value(2, content_id)
    keys = full_box(b"keys", 0, len(names).to_bytes(4, "big") + b"".join(key(n) for n in names))
    hdlr = full_box(b"hdlr", 0, bytes(4) + b"mdta" + bytes(12) + b"\x00")
    inside = hdlr + keys + box(b"ilst", values)
    meta = full_box(b"meta", 0, inside) if full_meta else box(b"meta", inside)
    moov = box(b"moov", box(b"mvhd", bytes(100)) + meta)
    return box(b"ftyp", b"qt  " + bytes(4) + b"qt  ") + box(b"mdat", bytes(64)) + moov


def xmp(
    *,
    keywords: Sequence[str] = (),
    title: str | None = None,
    caption: str | None = None,
    latitude: str | None = None,
    longitude: str | None = None,
    as_elements: bool = False,
) -> bytes:
    """A sidecar of XMP as Photos writes one; the place in attributes, or in elements."""
    place = ""
    elements = ""
    for name, given in (("GPSLatitude", latitude), ("GPSLongitude", longitude)):
        if given is None:
            continue
        if as_elements:
            elements += f"<exif:{name}>{escape(given)}</exif:{name}>"
        else:
            place += f' exif:{name}="{escape(given)}"'
    if keywords:
        items = "".join(f"<rdf:li>{escape(one)}</rdf:li>" for one in keywords)
        elements += f"<dc:subject><rdf:Bag>{items}</rdf:Bag></dc:subject>"
    for name, given in (("title", title), ("description", caption)):
        if given is not None:
            elements += (
                f'<dc:{name}><rdf:Alt><rdf:li xml:lang="en">other</rdf:li>'
                f'<rdf:li xml:lang="x-default">{escape(given)}</rdf:li></rdf:Alt></dc:{name}>'
            )
    return (
        '<?xpacket begin="" id="W5M0MpCehiHzreSzNTczkc9d"?>\n'
        '<x:xmpmeta xmlns:x="adobe:ns:meta/">'
        '<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">'
        '<rdf:Description rdf:about="" xmlns:dc="http://purl.org/dc/elements/1.1/" '
        f'xmlns:exif="http://ns.adobe.com/exif/1.0/"{place}>{elements}</rdf:Description>'
        "</rdf:RDF></x:xmpmeta>\n"
        '<?xpacket end="w"?>'
    ).encode()
