"""The types of the RAW half of a RAW+JPEG pair, and the extensions of their files.

Photos keeps the RAW of a pair beside the original, as ``<name of the original>_4.<extension>``
(osxphotos looks for ``<stem>_4`` there; its test libraries hold ``<UUID>_4.cr2``). The database
gives the type of that file, not its name: from Photos 7 as a code of Photos in
``ZINTERNALRESOURCE.ZCOMPACTUTI``, before as a key of the table ``ZUNIFORMTYPEIDENTIFIER``.
The extension is the one that macOS prefers for the type.

Only facts are copied, none of the code:

- the codes of RAW types in ``ZCOMPACTUTI`` (9 to 22), and that a type without a code is kept as
  ``_`` and its identifier, from ``COMPACT_UTI_CODES`` in ``osxphotos/photosdb/photosdb_utils.py``
  of osxphotos (https://github.com/RhetTbull/osxphotos), whose notice is in
  :mod:`columbina.video.apple_photos.versions`;
- the preferred extension of each RAW type, from ``src/utitools/uti.csv`` of utitools
  (https://github.com/RhetTbull/utitools), as their main branches stood in November 2026.

utitools is under the MIT License, whose notice follows:

    The MIT License (MIT)

    Copyright (c) 2024 Rhet Turnbull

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

__all__ = ["COMPACT_RAW_TYPES", "RAW_EXTENSIONS", "compact_type", "extension_of"]

COMPACT_RAW_TYPES: dict[str, str] = {
    "9": "com.adobe.raw-image",
    "10": "com.sony.arw-raw-image",
    "11": "com.canon.cr2-raw-image",
    "12": "com.canon.crw-raw-image",
    "13": "com.olympus.raw-image",
    "14": "com.panasonic.rw2-raw-image",
    "15": "com.panasonic.raw-image",
    "16": "com.pentax.raw-image",
    "17": "com.nikon.raw-image",
    "18": "com.samsung.raw-image",
    "19": "com.leafamerica.raw-image",
    "20": "com.hasselblad.3fr-raw-image",
    "21": "com.fuji.raw-image",
    "22": "com.hasselblad.fff-raw-image",
}
"""The RAW types by their code in ``ZCOMPACTUTI``."""

RAW_EXTENSIONS: dict[str, str] = {
    "com.adobe.raw-image": "dng",
    "com.canon.cr2-raw-image": "cr2",
    "com.canon.cr3-raw-image": "cr3",
    "com.canon.crw-raw-image": "crw",
    "com.dxo.raw-image": "dxo",
    "com.epson.raw-image": "erf",
    "com.fuji.raw-image": "raf",
    "com.hasselblad.3fr-raw-image": "3fr",
    "com.hasselblad.fff-raw-image": "fff",
    "com.kodak.raw-image": "dcr",
    "com.konicaminolta.raw-image": "mrw",
    "com.leafamerica.raw-image": "mos",
    "com.leica.pwl-raw-image": "pwl",
    "com.leica.rwl-raw-image": "rwl",
    "com.nikon.nrw-raw-image": "nrw",
    "com.nikon.raw-image": "nef",
    "com.olympus.raw-image": "orf",
    "com.panasonic.raw-image": "raw",
    "com.panasonic.rw2-raw-image": "rw2",
    "com.pentax.raw-image": "pef",
    "com.phaseone.raw-image": "iiq",
    "com.samsung.raw-image": "srw",
    "com.sony.arw-raw-image": "arw",
    "com.sony.raw-image": "srf",
    "com.sony.sr2-raw-image": "sr2",
}
"""The extension that macOS prefers for each RAW type."""


def compact_type(code: object) -> str | None:
    """Return the type of a value of ``ZCOMPACTUTI``, ``None`` for a code that is not of RAW."""
    if isinstance(code, int) and not isinstance(code, bool):
        code = str(code)
    if not isinstance(code, str):
        return None
    if code.startswith("_"):
        return code[1:] or None
    return COMPACT_RAW_TYPES.get(code)


def extension_of(raw_type: str | None) -> str | None:
    """Return the extension of the file of a RAW type, or ``None`` for a type not known."""
    return RAW_EXTENSIONS.get(raw_type) if raw_type is not None else None
