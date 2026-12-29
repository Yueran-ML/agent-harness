"""A folder of pictures as the plan of an import, read with the rules of Apple's files.

What iCloud for Windows, an iPhone over USB, icloudpd and an export of Photos on the Mac leave
in a folder is read so (P8, step 1 of the plan), folder by folder, its folders within it too:

- **A live photo** is a HEIC or JPEG and a MOV of the same name (``IMG_1234.HEIC`` and
  ``IMG_1234.MOV``): the photo plays the movie as its live part. Where both files say the id of
  their live photo (:mod:`clavilux.video.apple_photos.files`) and the ids differ, they are no
  pair, and the movie is a video of its own.
- **An edit** of Photos on an iPhone is ``IMG_E1234.*`` beside ``IMG_1234.*``, and one of iCloud
  for Windows ``IMG_1234 (Edited).*``: it becomes the version :data:`APPLE_EDIT` of the
  original, the one shown, with the movie of its own name as its live part.
- **A sidecar** ``.AAE`` holds the settings of the edit, which are Apple's own: it is passed
  over. A sidecar ``.xmp`` (``IMG_1234.xmp`` or ``IMG_1234.HEIC.xmp``) gives the photo its
  keywords, title, caption and place.
- **Everything else** that is a picture is a plain photo, and a movie that is no live part a
  video, added as media. Other files are passed over, and so are folders whose names begin
  with a dot. So are the files whose names begin with ``._``. macOS writes one beside a file
  that has attributes of its own where the disk cannot keep them, as on a card or a stick of
  exFAT or FAT and on some shares of the network. It is named after the file, ending and all
  (``._IMG_1234.HEIC``), and it holds those attributes, never a picture. A card that a Mac
  wrote to brings them to Windows as well.
- **Albums**, where they are asked for: the folder becomes an album of its name, and each
  folder within it that holds photos an album inside the album of the folder that it is in.
"""

import os
import re
from collections.abc import Callable, Sequence
from dataclasses import dataclass
from pathlib import Path

from clavilux.video.apple_photos.files import Sidecar, picture_id, sidecar_of, video_id
from clavilux.video.photo_import import (
    APPLE_EDIT,
    Plan,
    PlannedAlbum,
    PlannedLook,
    PlannedPhoto,
    PlannedVideo,
)

__all__ = ["PICTURES", "VIDEOS", "plan_folder"]

PICTURES = frozenset({
    ".heic", ".heif", ".jpg", ".jpeg", ".png", ".tif", ".tiff", ".webp", ".avif",
    ".dng", ".cr2", ".cr3", ".nef", ".nrw", ".arw", ".raf", ".orf", ".rw2", ".pef", ".srw",
})  # fmt: skip
"""The endings of the files that are pictures. A RAW is planned as any picture: the engine
tells that it cannot read it yet, and it is left out."""

VIDEOS = frozenset({".mov", ".mp4", ".m4v"})
"""The endings of the files that are movies."""

_LIVE_PICTURES = frozenset({".heic", ".heif", ".jpg", ".jpeg"})
_LIVE_VIDEOS = frozenset({".mov"})
_SIDECAR = ".xmp"
_EDITED = (
    re.compile(r"(?P<letters>[A-Za-z]+)_E(?P<number>\d+)"),
    re.compile(r"(?P<base>.+?) ?\(edited\)", re.IGNORECASE),
)


@dataclass(frozen=True, slots=True)
class Reading:
    """What is read of the files themselves, which a test may stand in for.

    Attributes:
        picture_id: The id of the live photo that a picture says, if any.
        video_id: The id of the live photo that a movie says, if any.
        sidecar: What a sidecar of XMP says.
    """

    picture_id: Callable[[Path], str | None] = picture_id
    video_id: Callable[[Path], str | None] = video_id
    sidecar: Callable[[Path], Sidecar | None] = sidecar_of


def plan_folder(
    root: Path,
    *,
    albums: bool = True,
    reading: Reading | None = None,
    language: str = "zh-CN",
    scan: Callable[[int], None] | None = None,
) -> Plan:
    """Plan the import of a folder and the folders within it.

    It reads the heads of the pictures and movies that may be live photos, and the sidecars,
    so it is best run off the loop.

    Args:
        root: The folder, a whole path.
        albums: Whether the folders become albums.
        reading: How the files are read.
        language: Language of album labels.
        scan: Reports the number of files scanned.

    Raises:
        NotADirectoryError: ``root`` is no folder.
    """
    if not root.is_dir():
        raise NotADirectoryError(f"{root} is not a folder")
    read = reading or Reading()
    photos: list[PlannedPhoto] = []
    videos: list[PlannedVideo] = []
    notes: list[str] = []
    held: dict[Path, list[str]] = {}
    label = {"en": "Apple edit", "ja": "Apple 編集"}.get(language, APPLE_EDIT)
    for folder, names in _folders(root, notes, scan):
        made, moving = _plan(root, folder, names, read, notes, label)
        photos += made
        videos += moving
        held[folder] = [photo.key for photo in made]
    tree = (_album(root, root, held),) if albums else ()
    return Plan(
        photos=tuple(photos),
        videos=tuple(videos),
        albums=tuple(album for album in tree if album is not None),
        notes=tuple(notes),
    )


def _folders(
    root: Path, notes: list[str], scan: Callable[[int], None] | None = None
) -> list[tuple[Path, list[str]]]:
    """Every folder from ``root`` down with the names of its files, in order of their names."""
    found: list[tuple[Path, list[str]]] = []
    libraries = (".photoslibrary", ".photolibrary", ".aplibrary")
    if any(part.lower().endswith(libraries) for part in root.parts):
        raise NotADirectoryError("This is a Photos library. Import it with --library instead.")

    def unreadable(error: OSError) -> None:
        if error.filename is None or Path(error.filename) == root:
            raise error
        notes.append(f"Could not read {error.filename}: {error.strerror}")

    count = 0
    for at, folders, files in os.walk(root, onerror=unreadable):
        last = count
        count += len(files)
        if scan and count // 100 > last // 100:
            scan(count)
        for one in list(folders):
            if one.lower().endswith(libraries):
                notes.append(f"Skipped Photos library {Path(at) / one}. Use --library to import.")
                folders.remove(one)
        folders[:] = sorted((one for one in folders if not one.startswith(".")), key=str.casefold)
        found.append((Path(at), sorted(files, key=str.casefold)))
    if scan:
        scan(count)
    return found


def _album(root: Path, folder: Path, held: dict[Path, list[str]]) -> PlannedAlbum | None:
    """The album of a folder, with the albums of those within it; none where it holds no photo."""
    inner = sorted(
        (one for one in held if one.parent == folder and one != folder),
        key=lambda one: one.name.casefold(),
    )
    albums = tuple(
        album for album in (_album(root, one, held) for one in inner) if album is not None
    )
    photos = tuple(held.get(folder, ()))
    if not photos and not albums:
        return None
    return PlannedAlbum(folder.name or str(folder), photos, albums)


def _edited_of(stem: str) -> str | None:
    """The name of the original of an edit of Apple, from the name of the edit."""
    for pattern in _EDITED:
        matched = pattern.fullmatch(stem)
        if matched is None:
            continue
        found = matched.groupdict()
        if "base" in found:
            return found["base"]
        return f"{found['letters']}_{found['number']}"
    return None


def _plan(
    root: Path,
    folder: Path,
    names: Sequence[str],
    read: Reading,
    notes: list[str],
    label: str = APPLE_EDIT,
) -> tuple[list[PlannedPhoto], list[PlannedVideo]]:
    """The photos and videos of the files of one folder."""
    pictures: list[Path] = []
    movies: list[Path] = []
    sidecars: dict[str, Path] = {}
    for name in names:
        if name.startswith("._"):
            # What macOS wrote beside a file on a disk without attributes, see the module.
            continue
        path = folder / name
        ending = path.suffix.casefold()
        if ending in PICTURES:
            pictures.append(path)
        elif ending in VIDEOS:
            movies.append(path)
        elif ending == _SIDECAR:
            sidecars.setdefault(name[: -len(_SIDECAR)].casefold(), path)
    by_stem: dict[str, list[Path]] = {}
    for picture in pictures:
        by_stem.setdefault(picture.stem.casefold(), []).append(picture)
    # An edit goes with its original, where the original is there; the first edit of it only.
    edit_of: dict[Path, Path] = {}
    for picture in pictures:
        base = _edited_of(picture.stem)
        originals = by_stem.get(base.casefold(), []) if base is not None else []
        if originals and originals[0] not in edit_of and originals[0] != picture:
            edit_of[originals[0]] = picture
    edits = set(edit_of.values())
    lives: dict[Path, Path] = {}
    for movie in movies:
        if movie.suffix.casefold() not in _LIVE_VIDEOS:
            continue
        picture = next(
            (
                one
                for one in by_stem.get(movie.stem.casefold(), [])
                if one.suffix.casefold() in _LIVE_PICTURES and one not in lives
            ),
            None,
        )
        if picture is None:
            continue
        said, told = read.picture_id(picture), read.video_id(movie)
        if said is not None and told is not None and said.casefold() != told.casefold():
            notes.append(
                f"{_relative(root, picture)} and {_relative(root, movie)} are of different live "
                "photos: the movie is imported as a video"
            )
            continue
        lives[picture] = movie
    photos: list[PlannedPhoto] = []
    for picture in pictures:
        if picture in edits:
            continue
        edit = edit_of.get(picture)
        looks: tuple[PlannedLook, ...] = ()
        if edit is not None:
            looks = (PlannedLook(label, edit, lives.get(edit)),)
        sidecar = _sidecar(picture, sidecars, read) or (
            _sidecar(edit, sidecars, read) if edit is not None else None
        )
        photos.append(
            PlannedPhoto(
                key=str(picture),
                name=_relative(root, picture),
                original=picture,
                live_video=lives.get(picture),
                looks=looks,
                current=1 if looks else 0,
                keywords=sidecar.keywords if sidecar else (),
                title=sidecar.title if sidecar else None,
                caption=sidecar.caption if sidecar else None,
                place=sidecar.place if sidecar else None,
            )
        )
    used = set(lives.values())
    videos = [
        PlannedVideo(str(movie), _relative(root, movie), movie)
        for movie in movies
        if movie not in used
    ]
    return photos, videos


def _sidecar(picture: Path, sidecars: dict[str, Path], read: Reading) -> Sidecar | None:
    """The sidecar of a picture: of its whole name (``IMG_1234.HEIC.xmp``), or of its stem."""
    path = sidecars.get(picture.name.casefold()) or sidecars.get(picture.stem.casefold())
    return read.sidecar(path) if path is not None else None


def _relative(root: Path, path: Path) -> str:
    """A file as the user knows it: from the folder that was chosen."""
    try:
        return path.relative_to(root).as_posix()
    except ValueError:
        return str(path)
