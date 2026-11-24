"""An engine of a project of photos, of only what an import of photos asks of it.

It answers ``project``, ``inspected`` and ``apply`` as :class:`columbina.video.engine.Engine`
does, with the rules of the engine that an import meets (``engine/PROTOCOL.md``, Photos): a
photo is of media whose picture is a still, a live video of media whose picture moves, a version
starts from a still; an album's parent and photos are there; ``$names`` of media, photos and
albums are named by the operations after them; a transaction is done whole or not at all.

A file is read by its ending: a picture of :data:`STILLS` is a still, a movie of :data:`MOVING`
moves, and any other file, or one that is not there, cannot be read (``-32002``, naming it, as
the engine names the first that it cannot read). A test makes it refuse a transaction with
``refuse``, and stop before one with ``stop_at``.
"""

import asyncio
import copy
from collections.abc import Callable, Mapping, Sequence
from pathlib import Path
from typing import Any, Self, cast

from columbina.video.engine import Applied, EngineError

__all__ = ["MOVING", "STILLS", "PhotoStudio"]

STILLS = frozenset({".jpg", ".jpeg", ".heic", ".png", ".tif", ".tiff", ".dng"})
MOVING = frozenset({".mov", ".mp4"})


def _refused(index: int, what: str, message: str) -> EngineError:
    return EngineError(
        message, code=-32001, data={"index": index, "reason": "out_of_range", "what": what}
    )


class PhotoStudio:
    """The engine of one project of photos.

    Attributes:
        state: The project: its media, photos and albums.
        transactions: The operations of every transaction that was applied, in order.
        inspections: The paths of every ``inspected``, in order.
        refuse: Why a transaction is refused, from its operations; ``None`` where it is not.
        stop_at: The number of transactions after which the next is not applied: the import
            is cancelled there, as a user stops it.
    """

    def __init__(self) -> None:
        self.state: dict[str, Any] = {"media": [], "photos": [], "albums": []}
        self.transactions: list[list[dict[str, Any]]] = []
        self.inspections: list[list[Path]] = []
        self.refuse: Callable[[Sequence[Mapping[str, Any]]], str | None] = lambda ops: None
        self.stop_at: int | None = None
        self._next = 1

    async def __aenter__(self) -> Self:
        return self

    async def __aexit__(self, *_: object) -> None:
        return None

    async def project(self) -> tuple[int, dict[str, Any]]:
        """Return the revision and the project."""
        return len(self.transactions), copy.deepcopy(self.state)

    async def inspected(
        self, paths: Sequence[Path], *, stills: bool = False
    ) -> list[dict[str, Any]]:
        """Read files as media, refusing all where one cannot be read.

        As stills or not alike: every file of ``STILLS`` is a still here.
        """
        del stills
        self.inspections.append(list(paths))
        for path in paths:
            ending = path.suffix.casefold()
            if not path.is_file() or ending not in STILLS | MOVING:
                reason = "not_found" if not path.is_file() else "unsupported"
                raise EngineError(
                    f"a file cannot be read: {path}",
                    code=-32002,
                    data={"path": str(path), "reason": reason, "message": f"it is {reason}"},
                )
        return [_media(path) for path in paths]

    async def apply(self, ops: Sequence[Mapping[str, Any]]) -> Applied:
        """Apply a transaction whole, or refuse it and change nothing."""
        if self.stop_at is not None and len(self.transactions) >= self.stop_at:
            raise asyncio.CancelledError
        reason = self.refuse(ops)
        if reason is not None:
            raise EngineError(reason, code=-32001, data={"index": 0, "reason": reason})
        project = copy.deepcopy(self.state)
        names: dict[str, str] = {}
        for index, op in enumerate(copy.deepcopy([dict(one) for one in ops])):
            self._one(project, op, names, index)
        self.state = project
        self.transactions.append([dict(one) for one in copy.deepcopy(list(ops))])
        return Applied(revision=len(self.transactions), done=[], next_id=self._next, names=names)

    def media(self, id: str) -> dict[str, Any]:
        """Media of the project by its id."""
        return next(one for one in self.state["media"] if one["id"] == id)

    def path_of(self, id: str) -> Path:
        """The file of media of the project."""
        return Path(self.media(id)["path"])

    def media_paths(self) -> list[Path]:
        """The files of the media of the project, in order."""
        return [Path(one["path"]) for one in self.state["media"]]

    def photos(self) -> list[dict[str, Any]]:
        """The photos of the project, in order."""
        return cast("list[dict[str, Any]]", self.state["photos"])

    def albums(self) -> list[dict[str, Any]]:
        """The albums of the project, in order."""
        return cast("list[dict[str, Any]]", self.state["albums"])

    def photo_of(self, path: Path) -> dict[str, Any]:
        """The photo whose media is a file."""
        return next(one for one in self.photos() if self.path_of(one["media"]) == path)

    def album(self, name: str) -> dict[str, Any]:
        """The first album of a name."""
        return next(one for one in self.albums() if one["name"] == name)

    def _id(self, letter: str, given: str, names: dict[str, str]) -> str:
        made = f"{letter}{self._next}"
        self._next += 1
        if given.startswith("$"):
            names[given] = made
        return made

    def _one(
        self, project: dict[str, Any], op: dict[str, Any], names: dict[str, str], index: int
    ) -> None:
        def named(value: object) -> str:
            text = str(value)
            return names.get(text, text) if text.startswith("$") else text

        def picture(id: str) -> dict[str, Any] | None:
            media = next((one for one in project["media"] if one["id"] == id), None)
            if media is None:
                raise EngineError("missing media", code=-32001, data={"reason": "missing"})
            return cast("dict[str, Any] | None", media["facts"].get("video"))

        kind = op["op"]
        if kind == "add_media":
            media = op["media"]
            media["id"] = self._id("m", str(media["id"]), names)
            project["media"].append(media)
        elif kind == "add_photos":
            for placed in op["photos"]:
                photo = placed["photo"]
                photo["media"] = named(photo["media"])
                if not (picture(photo["media"]) or {}).get("still"):
                    raise _refused(index, "photo_media", "a photo of media that is no still")
                if "live_video" in photo:
                    photo["live_video"] = named(photo["live_video"])
                    if (picture(photo["live_video"]) or {"still": True}).get("still"):
                        raise _refused(index, "live_video", "a live video that does not move")
                for look in photo["versions"]:
                    if "media" in look:
                        look["media"] = named(look["media"])
                        if not (picture(look["media"]) or {}).get("still"):
                            raise _refused(index, "photo_media", "a version of no still")
                    if "live_video" in look:
                        look["live_video"] = named(look["live_video"])
                if not 0 <= photo["version"] < len(photo["versions"]):
                    raise _refused(index, "versions", "no such current version")
                photo["id"] = self._id("p", str(photo["id"]), names)
                project["photos"].append(photo)
        elif kind == "add_album":
            album = op["album"]
            parent = album.get("parent")
            if parent is not None:
                album["parent"] = named(parent)
                if all(one["id"] != album["parent"] for one in project["albums"]):
                    raise EngineError("missing album", code=-32001, data={"reason": "missing"})
            album["id"] = self._id("l", str(album["id"]), names)
            album["photos"] = [named(one) for one in album.get("photos", [])]
            project["albums"].append(album)
        elif kind == "set_album":
            album = next(one for one in project["albums"] if one["id"] == op["id"])
            photos = [named(one) for one in op["photos"]]
            there = {one["id"] for one in project["photos"]}
            if len(set(photos)) != len(photos) or not set(photos) <= there:
                raise _refused(index, "album_photos", "photos that are not there, or twice")
            if photos == album["photos"]:
                raise EngineError("nothing changes", code=-32001, data={"reason": "empty"})
            album["photos"] = photos
        else:
            raise AssertionError(f"an import does not send {kind}")


def _media(path: Path) -> dict[str, Any]:
    still = path.suffix.casefold() in STILLS
    video: dict[str, Any] = {
        "width": 64,
        "height": 48,
        "rate": {"num": 25, "den": 1},
        "codec": "mjpeg" if still else "hevc",
        "bits": 8,
        "rotation": 0,
    }
    if still:
        video["still"] = True
    return {
        "id": "",
        "path": str(path),
        "name": path.name,
        "bin": None,
        "identity": {"size": path.stat().st_size, "modified_us": 0, "digest": "0" * 64},
        "facts": {"duration": {"ticks": 1, "scale": 25}, "video": video},
    }
