"""A library of Apple Photos as the plan of an import into the project (§4.2 of the plan).

Each thing of Apple Photos becomes this of the project:

- **The original**: the media of the photo and its ``Version 1``, where it lies; nothing is
  copied.
- **Apple's render of an edit**: a version :data:`APPLE_EDIT` that starts from the render
  (``Look.media``), and is the version shown.
- **The video of a live photo**: the ``live_video`` of the photo; that of an edited live photo,
  the ``live_video`` of the version :data:`APPLE_EDIT`.
- **The RAW of a pair of RAW and JPEG**: a version ``RAW``; where Photos takes the RAW as the
  original, the photo's own picture, and the JPEG a version ``JPEG``. A RAW that the engine
  cannot read yet is left out of the photo, and told.
- **A favourite**: the ``pick`` flag. **Keywords, title and caption**: the same.
- **The time**, with the offset of the place: ``time``, the offset in minutes. **The place**:
  ``place``.
- **Albums and folders**: albums inside one another in Apple's order; a folder is an album that
  holds albums.
- **A hidden photo**, where they are asked for: the photo, and in the album
  :data:`HIDDEN_ALBUM` too. **The people**, where they are asked for: the keywords
  :data:`PEOPLE` and the name.
- **A video**: media of the media pool, in no album.

An original that is only in iCloud, and one that the library refers to on a disk of the Mac,
are left out and told. Where the RAW of a pair is not where its name says, the file of the
folder of the original whose name begins ``<name of the original>_4`` is taken, as osxphotos
looks for it.
"""

from collections.abc import Sequence
from pathlib import Path, PurePosixPath

from columbina.video.apple_photos.library import Album, AppleLibrary, Asset, Folder
from columbina.video.photo_import import (
    APPLE_EDIT,
    HIDDEN_ALBUM,
    PEOPLE,
    Omitted,
    Plan,
    PlannedAlbum,
    PlannedLook,
    PlannedPhoto,
    PlannedVideo,
    taken_of,
)

__all__ = ["plan_library"]

_IN_ICLOUD = (
    "the original is in iCloud only: download the originals to the Mac first (in Photos, "
    "Settings, iCloud, Download Originals to this Mac), then copy the library again"
)


def plan_library(library: AppleLibrary) -> Plan:
    """Plan the import of what was read of a library.

    It looks for the RAW of a pair on disk where the name that the database gives is not there,
    so it is best run off the loop.
    """
    photos: list[PlannedPhoto] = []
    videos: list[PlannedVideo] = []
    left_out = [Omitted(one.uuid, one.reason, "apple") for one in library.left_out]
    notes: list[str] = []
    hidden: list[str] = []
    listings: dict[Path, list[str]] = {}
    for asset in library.assets:
        name = asset.original_name or PurePosixPath(asset.original).name
        if asset.referenced:
            reason = (
                f"the file is on the Mac, outside the library, at {asset.original}: find it "
                "and import it from its folder"
            )
            left_out.append(Omitted(name, reason, "referenced"))
            continue
        if asset.cloud_only:
            left_out.append(Omitted(name, _IN_ICLOUD, "icloud"))
            continue
        original = library.located(asset.original)
        if asset.kind == "video":
            videos.append(PlannedVideo(asset.uuid, name, original))
            continue
        photos.append(_photo(library, asset, name, original, listings, notes))
        if asset.hidden:
            hidden.append(asset.uuid)
    planned = {photo.key for photo in photos}
    albums = [_album(item, planned) for item in library.albums]
    if hidden:
        albums.append(PlannedAlbum(HIDDEN_ALBUM, tuple(hidden)))
    return Plan(
        photos=tuple(photos),
        videos=tuple(videos),
        albums=tuple(albums),
        left_out=tuple(left_out),
        notes=tuple(notes),
    )


def _photo(
    library: AppleLibrary,
    asset: Asset,
    name: str,
    original: Path,
    listings: dict[Path, list[str]],
    notes: list[str],
) -> PlannedPhoto:
    looks: tuple[PlannedLook, ...] = ()
    if asset.edited is not None:
        live = _located(library, asset.edited_live_video)
        looks = (PlannedLook(APPLE_EDIT, library.located(asset.edited), live),)
    elif asset.adjusted:
        notes.append(f"{name}: Apple's render of its edit is not in the library; it is left out")
    raw = _raw(library, asset, original, listings)
    if raw is None and (asset.raw is not None or asset.raw_type is not None):
        notes.append(f"{name}: the RAW of its pair is not in the library; it is left out")
    captured = asset.captured
    location = asset.location
    return PlannedPhoto(
        key=asset.uuid,
        name=name,
        original=original,
        live_video=_located(library, asset.live_video),
        looks=looks,
        current=1 if looks else 0,
        raw=raw,
        raw_original=asset.raw_original and raw is not None,
        flag="pick" if asset.favorite else "none",
        keywords=(*asset.keywords, *(PEOPLE + person for person in asset.people)),
        title=asset.title,
        caption=asset.description,
        taken=None if captured is None else taken_of(captured.timestamp(), asset.utc_offset),
        place=None if location is None else (location.latitude, location.longitude),
    )


def _located(library: AppleLibrary, path: str | None) -> Path | None:
    return None if path is None else library.located(path)


def _raw(
    library: AppleLibrary, asset: Asset, original: Path, listings: dict[Path, list[str]]
) -> Path | None:
    """The RAW of a pair: where its name says, or else the file of its folder named after it."""
    if asset.raw is None and asset.raw_type is None:
        return None
    if asset.raw is not None:
        named = library.located(asset.raw)
        if named.is_file():
            return named
    folder = original.parent
    if folder not in listings:
        try:
            listings[folder] = sorted(child.name for child in folder.iterdir() if child.is_file())
        except OSError:
            listings[folder] = []
    start = f"{original.stem}_4.".casefold()
    found = next((one for one in listings[folder] if one.casefold().startswith(start)), None)
    return None if found is None else folder / found


def _album(item: Album | Folder, planned: set[str]) -> PlannedAlbum:
    """An album or folder of Apple Photos as an album of the plan, with the photos planned."""
    if isinstance(item, Folder):
        return PlannedAlbum(item.title, (), _albums(item.items, planned))
    return PlannedAlbum(item.title, tuple(key for key in item.assets if key in planned))


def _albums(items: Sequence[Album | Folder], planned: set[str]) -> tuple[PlannedAlbum, ...]:
    return tuple(_album(item, planned) for item in items)
