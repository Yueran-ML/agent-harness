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

An original that is only in iCloud is left out and told. One that the library refers to on a
disk of the Mac, outside the library, is taken where it lies, with its live video and the RAW of
its pair where the library says they are, if the import runs on macOS and the file is there and
can be reached; otherwise it is left out and told too. A live video of the Mac that is not there
or cannot be reached is left out of its photo, and told, and so is a RAW of a pair of the Mac that
is not there or cannot be reached, where no file of the folder of its original is taken for it.
Where the RAW of a pair is not where its name says, the file of the folder of the original whose
name begins ``<name of the original>_4`` is taken, as osxphotos looks for it.
"""

import sys
from collections.abc import Sequence
from pathlib import Path, PurePosixPath

from clavilux.video.apple_photos.library import Album, AppleLibrary, Asset, Folder
from clavilux.video.photo_import import (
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


def plan_library(library: AppleLibrary, *, language: str = "zh-CN") -> Plan:
    """Plan the import of what was read of a library.

    It looks for the RAW of a pair on disk where the name that the database gives is not there,
    and on macOS for the originals that the library refers to, for their live videos and for the
    RAWs of their pairs, so it is best run off the loop.
    """
    photos: list[PlannedPhoto] = []
    label, hidden_album, people = {
        "en": ("Apple edit", "Hidden (Apple)", "People/"),
        "ja": ("Apple 編集", "非表示 (Apple)", "人物/"),
    }.get(language, (APPLE_EDIT, HIDDEN_ALBUM, PEOPLE))
    videos: list[PlannedVideo] = []
    left_out = [Omitted(one.uuid, one.reason, "apple") for one in library.left_out]
    notes: list[str] = []
    hidden: list[str] = []
    listings: dict[Path, list[str]] = {}
    for asset in library.assets:
        name = asset.original_name or PurePosixPath(asset.original).name
        if asset.referenced:
            found = _referenced(asset.original)
            if found is None:
                left_out.append(Omitted(name, _unreached(asset.original), "referenced"))
                continue
            original = found
        elif asset.cloud_only:
            left_out.append(Omitted(name, _IN_ICLOUD, "icloud"))
            continue
        else:
            original = library.located(asset.original)
        if asset.kind == "video":
            notes.append(
                f"{name}: original video only. Apple edits, favourites, titles, keywords "
                "and video album membership are not imported."
            )
            videos.append(PlannedVideo(asset.uuid, name, original))
            continue
        photos.append(_photo(library, asset, name, original, listings, notes, label, people))
        if asset.hidden:
            hidden.append(asset.uuid)
    planned = {photo.key for photo in photos}
    albums = [_album(item, planned) for item in library.albums]
    if hidden:
        albums.append(PlannedAlbum(hidden_album, tuple(hidden)))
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
    label: str = APPLE_EDIT,
    people: str = PEOPLE,
) -> PlannedPhoto:
    looks: tuple[PlannedLook, ...] = ()
    if asset.edited is not None:
        live = _located(library, asset.edited_live_video)
        looks = (PlannedLook(label, library.located(asset.edited), live),)
    elif asset.adjusted:
        notes.append(f"{name}: Apple's render of its edit is not in the library; it is left out")
    live_video = _live_video(library, asset)
    if live_video is None and asset.live_video is not None:
        notes.append(
            f"{name}: its live video at {asset.live_video} is not there or cannot be reached; "
            "it is left out"
        )
    raw = _raw(library, asset, original, listings)
    if raw is None and asset.raw is not None and asset.raw.startswith("/"):
        notes.append(
            f"{name}: the RAW of its pair at {asset.raw} is not there or cannot be reached; "
            "it is left out"
        )
    elif raw is None and (asset.raw is not None or asset.raw_type is not None):
        notes.append(f"{name}: the RAW of its pair is not in the library; it is left out")
    captured = asset.captured
    location = asset.location
    return PlannedPhoto(
        key=asset.uuid,
        name=name,
        original=original,
        live_video=live_video,
        looks=looks,
        current=1 if looks else 0,
        raw=raw,
        raw_original=asset.raw_original and raw is not None,
        flag="pick" if asset.favorite else "none",
        keywords=(*asset.keywords, *(people + person for person in asset.people)),
        title=asset.title,
        caption=asset.description,
        taken=None if captured is None else taken_of(captured.timestamp(), asset.utc_offset),
        place=None if location is None else (location.latitude, location.longitude),
    )


def _referenced(path: str) -> Path | None:
    """Return the file outside the library that an asset refers to, on macOS if it can be reached.

    The path is one of the Mac that the library was made on, and leads nowhere on another system.
    """
    if sys.platform != "darwin":
        return None
    found = Path(path)
    return found if _reached(found) else None


def _reached(path: Path) -> bool:
    """Tell whether a file of the Mac outside the library is there, and can be reached.

    A folder on the way that may not be searched, such as one of another user, keeps the file out
    of reach as a disk that is not connected does.
    """
    try:
        return path.is_file()
    except OSError:
        return False


def _unreached(path: str) -> str:
    """Say for a person why an original that the library refers to is left out.

    On macOS it was looked for where the library says it is, and it is not there or cannot be
    reached. On another system the path of the Mac leads nowhere, and it was not looked for.
    """
    if sys.platform == "darwin":
        return (
            f"the original is kept outside the library at {path}, and is not there or cannot be "
            "reached: connect the disk that holds it, or let this user read its folder, and "
            "import the library again, or find it and import it from its folder"
        )
    return (
        f"the file is on the Mac, outside the library, at {path}: find it and import it from its "
        "folder"
    )


def _located(library: AppleLibrary, path: str | None) -> Path | None:
    return None if path is None else _placed(library, path)


def _placed(library: AppleLibrary, path: str) -> Path:
    """Where a file of an asset is: inside the library, or on the Mac where its path is absolute.

    Only an asset whose original the library refers to names files of the Mac, and it is planned
    on macOS alone (:func:`_referenced`).
    """
    return Path(path) if path.startswith("/") else library.located(path)


def _live_video(library: AppleLibrary, asset: Asset) -> Path | None:
    """The video of a live photo: inside the library, or on the Mac if it can be reached."""
    if asset.live_video is None:
        return None
    found = _placed(library, asset.live_video)
    # A live video of the Mac may be out of reach, as an original of the Mac may be.
    if asset.live_video.startswith("/") and not _reached(found):
        return None
    return found


def _raw(
    library: AppleLibrary, asset: Asset, original: Path, listings: dict[Path, list[str]]
) -> Path | None:
    """The RAW of a pair: where its name says, or else the file of its folder named after it."""
    if asset.raw is None and asset.raw_type is None:
        return None
    if asset.raw is not None:
        named = _placed(library, asset.raw)
        # A RAW of the Mac may be out of reach, as an original of the Mac may be.
        there = _reached(named) if asset.raw.startswith("/") else named.is_file()
        if there:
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
