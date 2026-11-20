"""A reader of Apple Photos libraries (``.photoslibrary``) of Photos 5 or later, macOS 10.15 on.

A library copied from a Mac is a folder on Windows. :func:`read_library` reads it without
writing anything into it, and gives back plain data for an import: the photos and videos
with their files, the RAW halves of RAW+JPEG pairs, Apple's renders of their edits, the
videos of live photos, favourites,
keywords, titles, captions, times with their zones, places and sizes; the albums in their
folders, in Apple's order; and, when asked, the names of the people in them. The settings
of Apple's edits are a private format and are not read.

Photos 4 and earlier (macOS 10.14 and older, a ``Masters`` folder and no ``Photos.sqlite``)
are refused, and so is a library whose database lacks a table or column that the reader
uses, with its name (:class:`AppleLibraryError`).
"""

from columbina.video.apple_photos.library import (
    Album,
    AppleLibrary,
    Asset,
    Folder,
    LeftOut,
    Location,
    read_library,
)
from columbina.video.apple_photos.schema import AppleLibraryError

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
