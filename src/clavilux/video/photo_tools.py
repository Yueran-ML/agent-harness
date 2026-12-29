"""The agent's tools of the Photo page (photo plan P22).

Photos listed, adjusted, framed, copied, developed, corrected, layered, selected, retouched, made
up, exported and looked at. Each tool is one call of the engine of the project, which keeps the
photos (``engine/PROTOCOL.md``, Photos). A change is one transaction, worked out from the project
as it is read and sent at that revision, as the tools of grades send theirs (again where another
client changed the project meanwhile): one step of the history. What the engine works out itself
runs as a job of it (``photo.job``: layers merged and flattened, selections and removals by
models, content-aware fill, one-click beauty, Upright), waited for until it finishes; its commit
is one step too. A new pixel or liquify layer, or a mask, starts from the empty set of its size
that the engine writes (``photo.empty``). An export of photos is a job of the render queue, which
the Deliver page shows.

Coordinates are pixels of the output, the photo as its version frames it: what ``photo_look``
shows of the whole photo at scale 1. The grade of a photo, or of an adjustment layer of it, is
graded with the tools of grades (``video_grade_*``), by the targets ``{"level": "photo",
"photo"}`` and ``{"level": "layer", "photo", "layer"}``.

No picture is decoded here: ``photo_look`` hands on the PNG that the engine drew, asking for one of
8 bits, then for one of half the scale, where it is larger than a model takes.
"""

import asyncio
import base64
import copy
import json
from collections.abc import Callable, Mapping, Sequence
from dataclasses import replace
from pathlib import Path
from typing import TYPE_CHECKING, Any, Literal, cast

from pydantic import BaseModel, ConfigDict, Field

from clavilux import pictures
from clavilux.llm import Picture
from clavilux.tools import Tool, ToolFailure, ToolRun
from clavilux.video import edits, grading, look
from clavilux.video.editing import receipt
from clavilux.video.engine import (
    Applied,
    Engine,
    EngineError,
    Progress,
    RenderJob,
    relay,
    tool_progress,
)

if TYPE_CHECKING:
    from clavilux.video import Videos
    from clavilux.video.engine import PhotoAnalysis, PhotoJobFinished, PhotoLook

__all__ = ["MOST_LOOKS", "JobError", "PhotoError", "photo_files", "tools_of"]

MOST_LOOKS = 6
"""How many times ``photo_look`` asks the engine at most for a picture that a model takes."""

_DEFAULT_PROJECT = ".clavilux/studio"
_LONG_SECONDS = 6 * 60 * 60.0
"""How long a tool that waits for a job of the engine may take."""

Check = Callable[[str, Literal["read", "write"]], Path]
"""Resolve a path once the session may read or write it; raises where it may not."""

_EFFECTS: dict[str, dict[str, Any]] = {
    "sharpen": {"amount": 0.4, "radius": 1.0, "detail": 0.25, "masking": 0.0},
    "noise": {
        "luminance": 0.0,
        "luminance_detail": 0.5,
        "luminance_contrast": 0.0,
        "color": 0.25,
        "color_detail": 0.5,
        "color_smoothness": 0.5,
    },
    "vignette": {
        "style": "highlight_priority",
        "amount": 0.0,
        "midpoint": 0.5,
        "roundness": 0.0,
        "feather": 0.5,
        "highlights": 0.0,
    },
    "grain": {"amount": 0.0, "size": 0.25, "roughness": 0.5},
}
"""The groups of the effects of a photo and their settings, each as the Effects tab first sets it
(Lightroom's defaults, ``engine/PROTOCOL.md``, Effects of photos)."""

_LENS_AMOUNTS = ("distortion", "tca", "vignetting", "manual_distortion", "manual_vignetting")
_TRANSFORM = ("vertical", "horizontal", "rotate", "scale", "aspect")

_SHAPES = frozenset(
    {"rect", "ellipse", "polygon", "wand", "range", "all", "none", "invert", "layer", "modify"}
)
"""The shapes that ``photo.select`` makes a selection of."""

_BY_MODELS = frozenset({"subject", "people", "object", "sky"})
"""The selections that a model makes, each a job of the engine of that kind."""

_BEAUTY_ITEMS = ("smoothing", "texture", "brighten", "eyes", "teeth", "blemishes", "moles")
"""The items of a beauty layer that the agent sets, the whole layer's."""
_FACE_BEAUTY = ("smoothing", "brighten", "eyes", "teeth")
"""Of them, those that a face may have of its own."""
_RESHAPE_ITEMS = ("eyes", "face", "chin", "body", "legs", "protect", "all_faces", "person")
"""The items of a reshape layer that the agent sets, the whole layer's."""
_FACE_RESHAPE = {"eyes": "eyes", "face": "face_slim", "chin": "chin"}
"""Of them, those that a face may have of its own, by the field of the face that holds each."""
_EDITED = {
    "beauty": ("smoothing", "texture", "brighten", "eyes", "teeth", "blemishes"),
    "reshape": ("eyes", "face", "chin", "body", "legs"),
}
"""The items of each layer that are kept as set by hand (``edited``) when a style is set again."""
_STARTED: dict[str, dict[str, Any]] = {
    "beauty": {
        "kind": "beauty",
        "smoothing": 0.0,
        "texture": 1.0,
        "brighten": 0.0,
        "eyes": 0.0,
        "teeth": 0.0,
        "blemishes": "off",
    },
    "reshape": {"kind": "reshape", "eyes": 0.0, "face": 0.0, "chin": 0.0, "body": 0.0, "legs": 0.0},
}
"""What a beauty layer and a reshape layer that the agent adds start from: nothing done."""
_UNWRITTEN = {"moles": False, "protect": 2, "all_faces": False}
"""Items of a beauty or reshape layer that are not written where they are as at first."""

_HINTS = {
    "missing": "photo_list lists the photos, and photo_layers the layers of one",
    "layer_locked": "photo_layers with action set and locked false unlocks the layer",
    "layer_kind": "of the grade layer only visible is set, and a layer keeps its kind",
    "layer_above_grade": "only pixel layers lie above the grade layer",
    "layer_unique": "a version has one beauty layer and one reshape layer at most",
    "photo_frame": "a crop lies within the photo, as photo_look shows it whole at scale 1",
    "model": (
        "a model that this needs is not installed: the user downloads it in the AI models of the "
        "settings"
    ),
    "stale": "the photo changed while the job ran, so nothing was applied: ask again",
    "not_yet": "this engine does not do it yet",
}
"""What a model can do about a refusal, by its reason or by what it names (the ``what`` of an
``out_of_range`` of the engine), where there is more to say."""


class PhotoError(Exception):
    """What is wrong with what a tool of photos was asked, said so that it can be put right."""


class JobError(Exception):
    """A job of the engine on a photo that did not finish as it was asked: failed or cancelled.

    Attributes:
        reason: Why, as the engine says it: ``model``, ``stale``, ``cancelled``, ``not_yet`` …
    """

    def __init__(self, message: str, reason: str) -> None:
        super().__init__(message)
        self.reason = reason


_FAILURES = (
    EngineError,
    JobError,
    PhotoError,
    grading.GradeError,
    look.LookError,
    ValueError,
    OSError,
)
"""What a tool of photos tells the model of, as a failure of the call."""


def _failing(error: Exception) -> ToolFailure:
    """The failure that a tool tells of ``error``, with what to do about it where there is more.

    A refusal of the engine is told by its reason, and helped by what it names where that has
    more to say: ``out_of_range`` names ``layer_locked``, ``layer_unique`` and the like.
    """
    hint: str | None = None
    if isinstance(error, EngineError):
        data = error.data or {}
        reason = str(data.get("reason", "engine"))
        hint = _HINTS.get(str(data.get("what")))
    elif isinstance(error, JobError):
        reason = error.reason
    elif isinstance(error, ValueError):
        reason = "photo"
    else:
        reason = type(error).__name__.removesuffix("Error") or "photo"
    hint = hint or _HINTS.get(reason)
    message = str(error) if hint is None else f"{error}; {hint}"
    return ToolFailure(message, code=f"VIDEO_{reason.upper()}")


def _compact(schema: dict[str, Any]) -> None:
    """Leave out of the schema of a tool what costs tokens and tells a model nothing.

    That is the ``null`` of an optional field (it is left out instead) and its default of
    ``null``.
    """
    properties = cast("dict[str, dict[str, Any]]", schema.get("properties", {}))
    for field in properties.values():
        among = field.get("anyOf")
        if isinstance(among, list):
            kept = [one for one in cast("list[Any]", among) if one != {"type": "null"}]
            if len(kept) == 1:
                del field["anyOf"]
                field.update(cast("dict[str, Any]", kept[0]))
            else:
                field["anyOf"] = kept
        if "default" in field and field["default"] is None:
            del field["default"]


# ---------------------------------------------------------------------------------------------
# What each tool takes
# ---------------------------------------------------------------------------------------------


class _Photos(BaseModel):
    model_config = ConfigDict(extra="forbid", json_schema_extra=_compact)

    project: str = Field(default=_DEFAULT_PROJECT, description="Project directory.")


class _Photo(_Photos):
    photo: str = Field(description="Photo id (photo_list).")


class _Rect(BaseModel):
    model_config = ConfigDict(extra="forbid")

    x: float = Field(ge=0)
    y: float = Field(ge=0)
    width: float = Field(gt=0)
    height: float = Field(gt=0)


class _Area(BaseModel):
    model_config = ConfigDict(extra="forbid")

    x: int = Field(ge=0)
    y: int = Field(ge=0)
    width: int = Field(ge=1)
    height: int = Field(ge=1)


class _Profile(BaseModel):
    model_config = ConfigDict(extra="forbid")

    maker: str
    model: str


class _PhotoList(_Photos):
    album: str | None = Field(default=None, description="Only the photos of this album (id).")
    offset: int = Field(default=0, ge=0, description="Photos to skip: next of the page before.")
    limit: int | None = Field(default=None, ge=1, le=500, description="100 unless given.")


class _PhotoAdjust(_Photo):
    basic: dict[str, float] | None = Field(
        default=None,
        description=(
            "Sliders of the Photo tab, the others kept: temperature, tint, exposure (stops, -5 to "
            "5), contrast, highlights, shadows, whites, blacks, texture, clarity, dehaze, "
            "vibrance, saturation (-100 to 100); 0 changes nothing."
        ),
    )
    layer: str | None = Field(
        default=None, description="An adjustment layer: basic sets its own sliders."
    )
    effects: dict[str, dict[str, Any] | None] | None = Field(
        default=None,
        description=(
            "Groups by name, each the settings given (the rest kept), null to take it away: "
            "sharpen {amount 0-1.5, radius 0.5-3, detail, masking}; noise {luminance, "
            "luminance_detail, luminance_contrast, color, color_detail, color_smoothness}; "
            "vignette {style highlight_priority|color_priority|paint_overlay, amount -1-1, "
            "midpoint, roundness -1-1, feather, highlights}; grain {amount, size, roughness}. "
            "Shares 0-1 unless said."
        ),
    )


class _PhotoFrame(_Photo):
    crop: _Rect | None = Field(
        default=None,
        description="Keep this rectangle of the photo as it is framed now (output px).",
    )
    whole: bool = Field(default=False, description="Take the crop away.")
    angle: float | None = Field(
        default=None,
        ge=-45,
        le=45,
        description="Straighten clockwise. Crop separately to avoid blank corners.",
    )
    turn: Literal["right", "left"] | None = Field(
        default=None, description="A quarter turn as it is seen, the crop turned with it."
    )
    flip: Literal["horizontal", "vertical"] | None = None
    reset: bool = Field(default=False, description="The whole picture, upright, as it is.")


_Part = Literal[
    "frame", "basic", "grade", "preset", "raw", "lens", "effects", "beauty", "reshape",
    "rating", "flag", "label", "keywords", "title", "caption",
]  # fmt: skip
_COPIED: tuple[_Part, ...] = ("basic", "grade", "lens", "effects")
"""What ``photo_copy_settings`` copies where its parts are not given: the look, not the frame,
the beauty, the reshaping (a deformation, B6) or what is written of the photo."""


class _PhotoCopy(_Photo):
    to: list[str] = Field(min_length=1, description="The photos pasted onto.")
    parts: list[_Part] = Field(
        default_factory=lambda: list(_COPIED),
        min_length=1,
        description="Default basic, grade, lens, effects.",
    )
    sliders: list[str] | None = Field(default=None, description="Of basic: only these.")


class _PhotoRaw(_Photo):
    action: Literal["get", "set"] = "get"
    raw: dict[str, bool | float | str | None] | None = Field(
        default=None,
        description=(
            'set: settings by id, merged into the version\'s, e.g. {"exposure": 0.5}; null takes '
            "one away."
        ),
    )
    whole: bool = Field(default=False, description="set: the version keeps raw alone.")


class _PhotoLens(_Photo):
    action: Literal["set", "clear", "upright"] = "set"
    profile: Literal["auto", "none"] | _Profile | None = None
    distortion: float | None = Field(default=None, ge=0, le=2)
    tca: float | None = Field(default=None, ge=0, le=2)
    vignetting: float | None = Field(default=None, ge=0, le=2)
    manual_distortion: float | None = Field(default=None, ge=-1, le=1)
    manual_vignetting: float | None = Field(default=None, ge=-1, le=1)
    vertical: float | None = Field(default=None, ge=-1, le=1)
    horizontal: float | None = Field(default=None, ge=-1, le=1)
    rotate: float | None = Field(default=None, ge=-10, le=10)
    scale: float | None = Field(default=None, ge=0.5, le=1.5)
    aspect: float | None = Field(default=None, ge=-1, le=1)
    constrain: bool | None = None
    mode: Literal["auto", "level", "vertical", "full"] | None = Field(
        default=None, description="upright: the mode of Upright."
    )


class _PhotoLayers(_Photo):
    action: Literal["list", "add", "remove", "move", "set", "duplicate", "merge", "flatten"] = (
        "list"
    )
    kind: Literal["pixel", "adjust", "smooth", "liquify"] | None = None
    layer: str | None = Field(default=None, description="Layer id.")
    index: int | None = Field(
        default=None, ge=0, description="Place in the stack, from 0 at the bottom."
    )
    name: str | None = Field(default=None, max_length=100)
    opacity: float | None = Field(default=None, ge=0, le=1)
    blend: edits.Composite | None = None
    visible: bool | None = None
    locked: bool | None = None
    mask: Literal["selection", "reveal", "hide", "none", "enable", "disable"] | None = None
    strength: float | None = Field(default=None, ge=0, le=1)
    texture: float | None = Field(default=None, ge=0, le=1)
    radius: float | None = Field(default=None, ge=0.5, le=500)
    discard_hidden: bool = True


class _PhotoSelect(_Photo):
    shape: dict[str, Any] = Field(description="{kind, ...}: see the description.")
    mode: Literal["replace", "add", "subtract", "intersect"] = "replace"
    feather: float | None = Field(default=None, ge=0, description="Pixels.")
    antialias: bool | None = None


class _PhotoRetouch(_Photo):
    action: Literal["fill", "remove"]
    point: tuple[float, float] | None = Field(
        default=None, description="remove: the object under it (output px), not the selection."
    )
    name: str | None = Field(default=None, max_length=100, description="Of a layer made.")


class _PhotoBeauty(_Photo):
    action: Literal["faces", "auto", "set", "analyze", "skin"] = "faces"
    style: Literal["natural", "refined"] | None = None
    strength: float | None = Field(default=None, ge=0, le=1)
    deform: bool = Field(default=False, description="auto: also reshape faces as the style does.")
    beauty: dict[str, float | bool | str] | None = None
    reshape: dict[str, float | bool | str] | None = None
    faces: list[str] | None = Field(default=None, description="Face ids (action faces).")
    off: list[str] | None = None
    on: list[str] | None = None


class _PhotoExport(_Photos):
    photos: list[str] = Field(min_length=1)
    folder: str = Field(default="out/photos", description="Made where it is missing.")
    format: Literal["jpeg", "png", "tiff"] = "jpeg"
    quality: int | None = Field(default=None, ge=1, le=100, description="Of a JPEG; 90.")
    bits: Literal[8, 16] | None = None
    space: Literal["srgb", "display_p3", "adobe_rgb"] | None = None
    size: dict[str, Any] | None = Field(
        default=None,
        description=(
            '{"mode": "original"} (default), {"mode": "long_edge"|"short_edge", "pixels"}, '
            '{"mode": "fit", "width", "height"} or {"mode": "percent", "percent"}.'
        ),
    )
    enlarge: bool | None = None
    strip_gps: bool | None = None
    name: str | None = Field(
        default=None, description="{name} {photo} {version} {index} {title} {date}; {name}."
    )
    suffix: str | None = None
    overwrite: bool | None = None
    retouched_flag: bool | None = Field(default=None, description="Mark as retouched in its XMP.")
    wait_seconds: int = Field(default=600, ge=0, le=3600)


class _PhotoLook(_Photo):
    area: _Area | None = Field(
        default=None, description="Output px; the whole photo where left out."
    )
    scale: float | None = Field(
        default=None, gt=0, le=8, description="1 with an area, else fitted to 1024."
    )
    bits: Literal[16, 8] = 16
    version: int | None = Field(default=None, ge=0, description="A version, from 0.")


# ---------------------------------------------------------------------------------------------
# A project's photos, as the engine writes them
# ---------------------------------------------------------------------------------------------


def _object(value: object) -> dict[str, Any]:
    return dict(cast("Mapping[str, Any]", value)) if isinstance(value, Mapping) else {}


def _items(values: object) -> list[Any]:
    return list(cast("list[Any]", values)) if isinstance(values, list) else []


def _photo_in(project: Mapping[str, Any], id: str) -> dict[str, Any]:
    """A photo of the project.

    Raises:
        PhotoError: There is none of that id.
    """
    for photo in map(_object, _items(project.get("photos"))):
        if photo.get("id") == id:
            return photo
    raise PhotoError(f"there is no photo {id}; photo_list lists the photos")


def _look_of(photo: Mapping[str, Any]) -> dict[str, Any]:
    """The look of the current version of a photo.

    Raises:
        PhotoError: Its current version is not one of its versions.
    """
    versions = _items(photo.get("versions"))
    version = photo.get("version", 0)
    if type(version) is not int or not 0 <= version < len(versions):
        raise PhotoError(f"photo {photo.get('id')} has no version {version}")
    return _object(versions[version])


def _layers(look: Mapping[str, Any]) -> list[dict[str, Any]]:
    return [_object(one) for one in _items(look.get("layers"))]


def _content(layer: Mapping[str, Any]) -> dict[str, Any]:
    return _object(layer.get("content"))


def _layer_in(look: Mapping[str, Any], photo: str, id: str) -> tuple[int, dict[str, Any]]:
    """A layer of a version, and its place in the stack.

    Raises:
        PhotoError: The version has no such layer.
    """
    for at, layer in enumerate(_layers(look)):
        if layer.get("id") == id:
            return at, layer
    raise PhotoError(f"photo {photo} has no layer {id}; photo_layers lists its layers")


def _of_kind(look: Mapping[str, Any], kind: str) -> dict[str, Any] | None:
    """The layer of a kind of a version that has one at most (beauty, reshape), if it has it."""
    return next((one for one in _layers(look) if _content(one).get("kind") == kind), None)


def _media_of(project: Mapping[str, Any], id: object) -> dict[str, Any]:
    return _object(
        next(
            (one for one in map(_object, _items(project.get("media"))) if one.get("id") == id),
            None,
        )
    )


def photo_files(project: Mapping[str, Any], photos: Sequence[str]) -> list[str]:
    """The files that an export of photos reads.

    The file of the media of each photo and, where its current version starts from other
    media, the file of that.

    Raises:
        PhotoError: There is no such photo, or it has no current version.
    """
    files: list[str] = []
    for id in photos:
        photo = _photo_in(project, id)
        for media in {photo.get("media"), _look_of(photo).get("media")}:
            path = _media_of(project, media).get("path")
            if isinstance(path, str) and path:
                files.append(path)
    return files


def _upright(project: Mapping[str, Any], photo: Mapping[str, Any]) -> tuple[int, int]:
    """The size of the picture that a photo's current version starts from, as its media shows it.

    Its width and height, turned as the rotation of the media turns them.

    Raises:
        PhotoError: Its media says no size.
    """
    look = _look_of(photo)
    media = _media_of(project, look.get("media") or photo.get("media"))
    video = _object(_object(media.get("facts")).get("video"))
    width, height = video.get("width"), video.get("height")
    if type(width) is not int or type(height) is not int or width < 1 or height < 1:
        raise PhotoError(f"the media of photo {photo.get('id')} says no size of its picture")
    rotation = video.get("rotation")
    turned = type(rotation) is int and rotation % 180 == 90
    if turned:
        width, height = height, width
    layer = _of_kind(look, "reshape")
    if layer and layer.get("visible") is not False:
        content = _content(layer)
        band = _items(content.get("band"))
        if len(band) == 2:
            legs = float(content.get("legs") or 0)
            height += round(0.12 * legs * (float(band[1]) - float(band[0])))
    return width, height


def _sliders_moved(grade: Mapping[str, Any]) -> dict[str, float]:
    """The sliders of the node of the Photo tab of a grade that are not at 0."""
    nodes = _items(grade.get("nodes"))
    first = _object(nodes[0]) if nodes else {}
    if first.get("kind") != "photo":
        return {}
    params = _object(first.get("params"))
    return {name: params[name] for name, _, _ in edits.PHOTO_BASIC if params.get(name)}


def _layers_told(look: Mapping[str, Any]) -> list[dict[str, Any]]:
    """The layers of a version in short, from the top down, as a layers panel shows them."""
    told: list[dict[str, Any]] = []
    for layer in reversed(_layers(look)):
        content = _content(layer)
        kind = content.get("kind")
        one: dict[str, Any] = {"id": layer.get("id"), "kind": kind}
        if layer.get("name"):
            one["name"] = layer["name"]
        for key, plain in (
            ("opacity", 1.0),
            ("blend", "normal"),
            ("visible", True),
            ("locked", False),
        ):
            if layer.get(key, plain) != plain:
                one[key] = layer[key]
        mask = _object(layer.get("mask"))
        if mask:
            one["mask"] = "on" if mask.get("enabled", True) else "off"
        if kind == "smooth":
            one.update({key: content.get(key) for key in ("strength", "texture", "radius")})
        elif kind == "adjust":
            grade = _object(content.get("grade"))
            one["grade"] = grading.brief(grade)
            if moved := _sliders_moved(grade):
                one["basic"] = moved
        elif kind == "pixel" and content.get("generated"):
            one["generated"] = True
        told.append(one)
    return told


def _stack_told(project: Mapping[str, Any], id: str) -> dict[str, Any]:
    """The layers and the selection of the current version of a photo."""
    photo = _photo_in(project, id)
    look = _look_of(photo)
    told: dict[str, Any] = {
        "photo": id,
        "version": photo.get("version"),
        "layers": _layers_told(look),
        "selection": look.get("selection") is not None,
    }
    if not told["layers"]:
        told["note"] = "no layers: the version is its picture and its grade alone"
    return told


def _added(done: Applied) -> str | None:
    """The id of the layer that a transaction added, if it added one."""
    for op in done.done:
        if op.get("op") == "add_layer":
            return str(_object(op.get("layer")).get("id"))
    return None


# ---------------------------------------------------------------------------------------------
# Jobs of the engine
# ---------------------------------------------------------------------------------------------


async def _job(
    engine: Engine, photo: str, job: Mapping[str, Any], *, name: str | None = None
) -> "PhotoJobFinished":
    """Run a job of the engine on a photo and wait for its end (``photo.job``).

    Returns:
        What ``photo.job.finished`` told of it: its ``job``, the ``revision`` of its commit and
        its ``result``.

    Raises:
        JobError: It failed, or was cancelled.
        EngineError: The engine refused it.
    """
    finished = await engine.photo_job(
        photo,
        job,
        name=name,
        told=lambda event: relay(
            Progress(
                event["job"], "running", round(event["share"] * 100), 100, stage=event["stage"]
            )
        ),
    )
    outcome = finished["outcome"]
    if outcome != "done":
        said = finished.get("message") or f"it ended {outcome}"
        raise JobError(
            f"the job {job.get('kind')} of photo {photo} did not finish: {said}",
            finished.get("reason") or outcome,
        )
    return finished


def _ended(finished: "PhotoJobFinished") -> dict[str, Any]:
    """What a receipt tells of a job that finished: its id, the revision of its commit."""
    told: dict[str, Any] = {"job": finished["job"]}
    revision = finished.get("revision")
    if revision is not None:
        told["revision"] = revision
    return told


def _result(finished: "PhotoJobFinished") -> dict[str, Any]:
    """What a job that finished made, by its kind."""
    return dict(finished.get("result") or {})


# ---------------------------------------------------------------------------------------------
# photo_list, photo_adjust, photo_frame, photo_copy_settings, photo_raw, photo_lens
# ---------------------------------------------------------------------------------------------


async def _listed(args: _PhotoList, engine: Engine) -> dict[str, Any]:
    """A page of the photos of the project, with its albums."""
    page = await engine.photos_list(album=args.album, offset=args.offset, limit=args.limit)
    after = page["offset"] + len(page["photos"])
    albums = [
        {**{k: v for k, v in album.items() if k != "photos"}, "count": len(album["photos"])}
        for album in page["albums"]
    ]
    return {**page, "albums": albums, "next": {"offset": after} if after < page["total"] else None}


def _effects_merged(
    now: Mapping[str, Any], given: Mapping[str, Mapping[str, Any] | None]
) -> dict[str, Any] | None:
    """The effects of a version once ``given`` is laid over ``now``.

    A group given ``None`` is taken away; one given settings has them over what it has, or over
    what the Effects tab first sets. Effects of no group are none.

    Raises:
        PhotoError: A group or a setting is none of the effects'.
    """
    merged = {group: _object(value) for group, value in now.items() if value is not None}
    for group, settings in given.items():
        if group not in _EFFECTS:
            raise PhotoError(f"{group} is no group of effects: {', '.join(_EFFECTS)}")
        if settings is None:
            merged.pop(group, None)
            continue
        wrong = sorted(set(settings) - set(_EFFECTS[group]))
        if wrong:
            raise PhotoError(
                f"{', '.join(wrong)} is not of {group}, whose settings are "
                + ", ".join(_EFFECTS[group])
            )
        merged[group] = {**(merged.get(group) or _EFFECTS[group]), **settings}
    return merged or None


def _adjustment(look: Mapping[str, Any], photo: str, layer: str) -> dict[str, Any]:
    """An adjustment layer of a version.

    Raises:
        PhotoError: There is no such layer, or it is no adjustment layer.
    """
    _, found = _layer_in(look, photo, layer)
    kind = _content(found).get("kind")
    if kind != "adjust":
        raise PhotoError(
            f"layer {layer} of photo {photo} is a {kind} layer: only an adjustment layer has "
            "sliders; photo_layers adds one"
        )
    return found


async def _adjusted(args: _PhotoAdjust, engine: Engine) -> dict[str, Any]:
    """The sliders of the Photo tab and the effects of a photo set, in one step."""
    if not args.basic and args.effects is None:
        raise PhotoError("give basic, the sliders, or effects, the groups that change")
    if args.layer is not None and not args.basic:
        raise PhotoError("layer is of basic: the sliders of an adjustment layer")
    names = [name for name, _, _ in edits.PHOTO_BASIC]
    wrong = sorted(set(args.basic or {}) - set(names))
    if wrong:
        raise PhotoError(f"{', '.join(wrong)}: not a slider of the Photo tab: {', '.join(names)}")

    def build(project: Mapping[str, Any]) -> list[dict[str, Any]]:
        look = _look_of(_photo_in(project, args.photo))
        ops: list[dict[str, Any]] = []
        if args.basic:
            if args.layer is not None:
                _adjustment(look, args.photo, args.layer)
            ops.append(edits.set_photo_basic(args.photo, layer=args.layer, **args.basic))
        if args.effects is not None:
            merged = _effects_merged(_object(look.get("effects")), args.effects)
            ops.append(edits.set_photo_effects(args.photo, merged))
        return ops

    done, project = await grading.applied(engine, build)
    look = _look_of(_photo_in(project, args.photo))
    grade = (
        _content(_adjustment(look, args.photo, args.layer))["grade"]
        if args.layer is not None
        else look.get("grade")
    )
    told: dict[str, Any] = {
        "revision": done.revision,
        "photo": args.photo,
        "basic": _sliders_moved(_object(grade)),
        "effects": look.get("effects"),
    }
    if args.layer is not None:
        told["layer"] = args.layer
    return told


def _turned(frame: Mapping[str, Any], canvas: tuple[int, int], by: int) -> dict[str, Any]:
    """A frame turned a quarter clockwise (``by`` 1) or anticlockwise (-1) as it is seen.

    One more or one fewer quarter turn, its flips changing places, its straightening as it was,
    and its crop turned with the canvas, of ``canvas`` before the turn: as the crop tool of the
    Photo page turns it.
    """
    crop = _object(frame.get("crop"))
    turned: dict[str, Any] | None = None
    if crop:
        width, height = canvas
        x, y, w, h = (float(crop[key]) for key in ("x", "y", "width", "height"))
        turned = (
            {"x": height - y - h, "y": x, "width": h, "height": w}
            if by == 1
            else {"x": y, "y": width - x - w, "width": h, "height": w}
        )
    return {
        **frame,
        "crop": turned,
        "turns": (int(frame.get("turns") or 0) + by) % 4,
        "flip_horizontal": bool(frame.get("flip_vertical")),
        "flip_vertical": bool(frame.get("flip_horizontal")),
    }


def _flipped(frame: Mapping[str, Any], canvas: tuple[int, int], axis: str) -> dict[str, Any]:
    """A frame flipped as it is seen, as the crop tool of the Photo page flips it.

    Its flip changed, its straightening the other way, its crop mirrored on the canvas of
    ``canvas``.
    """
    crop = _object(frame.get("crop"))
    angle = float(frame.get("angle") or 0.0)
    flipped: dict[str, Any] = {**frame, "angle": -angle if angle else 0.0}
    if crop:
        if axis == "horizontal":
            crop["x"] = canvas[0] - float(crop["x"]) - float(crop["width"])
        else:
            crop["y"] = canvas[1] - float(crop["y"]) - float(crop["height"])
        flipped["crop"] = crop
    key = "flip_horizontal" if axis == "horizontal" else "flip_vertical"
    flipped[key] = not frame.get(key)
    return flipped


def _framed_as(args: _PhotoFrame, project: Mapping[str, Any]) -> dict[str, Any]:
    """The frame that ``args`` makes of the current version of a photo, whole.

    Raises:
        PhotoError: What is asked does not go together.
    """
    photo = _photo_in(project, args.photo)
    frame = dict(_object(_look_of(photo).get("frame")))
    if args.reset:
        frame = edits.whole_frame()
    if args.turn is not None or args.flip is not None:
        width, height = _upright(project, photo)
        if args.turn is not None:
            turns = int(frame.get("turns") or 0)
            canvas = (height, width) if turns % 2 == 1 else (width, height)
            frame = _turned(frame, canvas, 1 if args.turn == "right" else -1)
        if args.flip is not None:
            turns = int(frame.get("turns") or 0)
            canvas = (height, width) if turns % 2 == 1 else (width, height)
            frame = _flipped(frame, canvas, args.flip)
    if args.angle is not None:
        frame["angle"] = args.angle
    if args.whole:
        frame["crop"] = None
    if args.crop is not None:
        now = _object(frame.get("crop"))
        x0, y0 = float(now.get("x", 0.0)), float(now.get("y", 0.0))
        frame["crop"] = {
            "x": x0 + args.crop.x,
            "y": y0 + args.crop.y,
            "width": args.crop.width,
            "height": args.crop.height,
        }
    return frame


async def _framed(args: _PhotoFrame, engine: Engine) -> dict[str, Any]:
    """The frame of a photo changed, in one step."""
    if args.crop is not None and (args.whole or args.reset or args.turn or args.flip):
        raise PhotoError(
            "crop is in pixels of the photo as it is framed now: crop alone, or with angle, and "
            "turn, flip or reset in a call of its own"
        )
    if (
        args.crop is None
        and args.angle is None
        and not (args.whole or args.reset or args.turn or args.flip)
    ):
        raise PhotoError("give crop, whole, angle, turn, flip or reset")

    def build(project: Mapping[str, Any]) -> list[dict[str, Any]]:
        return [{"op": "set_photo_frame", "photo": args.photo, "frame": _framed_as(args, project)}]

    done, project = await grading.applied(engine, build)
    frame = _look_of(_photo_in(project, args.photo)).get("frame")
    result = {"revision": done.revision, "photo": args.photo, "frame": frame}
    if args.angle and args.crop is None:
        result["note"] = (
            "Straightening can expose blank corners. Inspect photo_look and crop the result."
        )
    return result


async def _copied(args: _PhotoCopy, engine: Engine) -> dict[str, Any]:
    """The parts of the settings of a photo pasted onto others, in one step."""
    if args.photo in args.to:
        raise PhotoError("to names the photos pasted onto, which are not the one copied")

    copied = list(args.parts)

    def build(project: Mapping[str, Any]) -> list[dict[str, Any]]:
        photo = _photo_in(project, args.photo)
        copied[:] = args.parts
        if "preset" in copied and _look_of(photo).get("preset") is None:
            copied.remove("preset")
            if not copied:
                raise PhotoError("The source photo has no preset to copy.")
        for other in args.to:
            _photo_in(project, other)
        upright = _upright(project, photo) if "frame" in args.parts else None
        settings = edits.photo_settings(
            photo, upright=upright, parts=args.parts, sliders=args.sliders
        )
        return [edits.paste_photo_settings(args.to, settings)]

    done, _ = await grading.applied(engine, build)
    return {
        "revision": done.revision,
        "from": args.photo,
        "to": list(args.to),
        "parts": copied,
        "skipped": [] if copied == args.parts else ["preset: source has no preset"],
        "operations": len(done.done),
    }


def _merged(
    kept: Mapping[str, Any] | None, given: Mapping[str, bool | float | str | None], *, whole: bool
) -> dict[str, Any] | None:
    """What a version develops its camera raw with once ``given`` is merged into ``kept``.

    With ``whole`` it is ``given`` alone; a setting given ``None`` is taken away, and where
    nothing is left it is ``None``: as its file says.
    """
    settings: dict[str, Any] = {} if whole or not kept else dict(kept)
    for name, value in given.items():
        if value is None:
            settings.pop(name, None)
        else:
            settings[name] = value
    return settings or None


async def _developed(args: _PhotoRaw, engine: Engine) -> dict[str, Any]:
    """How a photo's camera raw is developed (the Raw tab), told or set in one step."""
    _, project = await engine.project()
    photo = _photo_in(project, args.photo)
    media = str(_look_of(photo).get("media") or photo.get("media"))
    said = await engine.raw_get(media=media)
    if said.get("raw") is not True:
        raise PhotoError(f"photo {args.photo} is not camera raw: its file is developed by none")
    plugin = _object(said.get("said"))
    of_file = {key: plugin[key] for key in ("format", "specs", "camera") if key in plugin}
    if args.action == "get":
        if args.raw is not None or args.whole:
            raise PhotoError("get tells the settings: leave raw and whole out")
        settings = _look_of(photo).get("raw")
        return {"photo": args.photo, "media": media, "raw": settings, "file": of_file}
    if args.raw is None:
        raise PhotoError('set takes raw, settings by their ids, such as {"exposure": 0.5}')
    given = args.raw

    def build(project: Mapping[str, Any]) -> list[dict[str, Any]]:
        kept = _object(_look_of(_photo_in(project, args.photo)).get("raw"))
        return [edits.set_photo_raw(args.photo, _merged(kept, given, whole=args.whole))]

    done, after = await grading.applied(engine, build)
    settings = _look_of(_photo_in(after, args.photo)).get("raw")
    return {"revision": done.revision, "photo": args.photo, "raw": settings}


def _lens_of(now: Mapping[str, Any], args: _PhotoLens) -> dict[str, Any]:
    """The lens corrections of a version once what ``args`` gives is laid over them.

    Over those of a version that sets none where it has none
    (:func:`clavilux.video.edits.photo_lens`). A value of the Transform given by hand forgets
    the Upright mode that set it last.

    Raises:
        PhotoError: Nothing is given.
    """
    given = [name for name in (*_LENS_AMOUNTS, *_TRANSFORM) if getattr(args, name) is not None]
    if not given and args.profile is None and args.constrain is None:
        raise PhotoError("set takes a profile, an amount, a value of the Transform or constrain")
    lens = copy.deepcopy(dict(now)) if now else edits.photo_lens()
    if isinstance(args.profile, str):
        lens["profile"] = {"kind": args.profile}
    elif args.profile is not None:
        lens["profile"] = {
            "kind": "named",
            "maker": args.profile.maker,
            "model": args.profile.model,
        }
    for name in _LENS_AMOUNTS:
        if getattr(args, name) is not None:
            lens[name] = getattr(args, name)
    transform = _object(lens.get("transform"))
    moved = [name for name in _TRANSFORM if getattr(args, name) is not None]
    for name in moved:
        transform[name] = getattr(args, name)
    if moved:
        transform.pop("upright", None)
    lens["transform"] = transform
    if args.constrain:
        lens["constrain"] = True
    elif args.constrain is not None:
        lens.pop("constrain", None)
    return lens


async def _corrected(args: _PhotoLens, engine: Engine) -> dict[str, Any]:
    """The lens corrections of a photo set, taken away, or made upright by the job ``upright``."""
    if args.action == "upright":
        if args.mode is None:
            raise PhotoError("upright takes mode: auto, level, vertical or full")
        finished = await _job(engine, args.photo, {"kind": "upright", "mode": args.mode})
        _, project = await engine.project()
        lens = _look_of(_photo_in(project, args.photo)).get("lens")
        return {**_ended(finished), "photo": args.photo, "lens": lens}
    if args.mode is not None:
        raise PhotoError("mode is of upright")

    def build(project: Mapping[str, Any]) -> list[dict[str, Any]]:
        if args.action == "clear":
            return [edits.set_photo_lens(args.photo, None)]
        now = _object(_look_of(_photo_in(project, args.photo)).get("lens"))
        return [edits.set_photo_lens(args.photo, _lens_of(now, args))]

    done, project = await grading.applied(engine, build)
    lens = _look_of(_photo_in(project, args.photo)).get("lens")
    return {"revision": done.revision, "photo": args.photo, "lens": lens}


# ---------------------------------------------------------------------------------------------
# photo_layers, photo_select, photo_retouch
# ---------------------------------------------------------------------------------------------


async def _empty_of(args: _PhotoLayers, engine: Engine) -> str | None:
    """The hash of the empty set that a layer or a mask that ``args`` makes starts from.

    The engine writes it for the picture of the current version (``photo.empty``); none where
    ``args`` makes no pixel or liquify layer and no mask.
    """
    if args.action == "add" and args.kind == "pixel":
        said = await engine.photo_empty(args.photo, "rgba16f", cell=1)
    elif args.action == "add" and args.kind == "liquify":
        said = await engine.photo_empty(args.photo, "rg16f", cell=4)
    elif args.action == "set" and args.mask in ("reveal", "hide"):
        fill: Literal[0, 255] = 255 if args.mask == "reveal" else 0
        said = await engine.photo_empty(args.photo, "r8", cell=1, fill=fill)
    else:
        return None
    return said["hash"]


def _layer_added(args: _PhotoLayers, empty: str | None) -> dict[str, Any]:
    """The layer that ``add`` adds, of its kind.

    Raises:
        PhotoError: No kind is given, or settings of another kind.
    """
    name = args.name or ""
    smooth = {
        key: value
        for key, value in (
            ("strength", args.strength),
            ("texture", args.texture),
            ("radius", args.radius),
        )
        if value is not None
    }
    if args.kind is None:
        raise PhotoError("add takes kind: pixel, adjust, smooth or liquify")
    if smooth and args.kind != "smooth":
        raise PhotoError("strength, texture and radius are of a layer of skin smoothing")
    if args.kind == "pixel":
        return edits.pixel_layer(str(empty), name=name)
    if args.kind == "liquify":
        return edits.liquify_layer(str(empty), name=name)
    if args.kind == "smooth":
        return edits.smooth_layer(name=name, **smooth)
    return edits.adjust_layer(name=name)


def _mask_of(
    args: _PhotoLayers, look: Mapping[str, Any], layer: Mapping[str, Any], empty: str | None
) -> object:
    """The mask that ``set`` gives a layer: one, ``None`` for none, or left out.

    Raises:
        PhotoError: A mask is asked of a selection or a mask that is not there.
    """
    if args.mask is None:
        return edits.LEFT_OUT
    if args.mask == "none":
        return None
    if args.mask in ("reveal", "hide"):
        return edits.layer_mask(str(empty))
    if args.mask == "selection":
        selection = _object(look.get("selection"))
        if not selection:
            raise PhotoError(f"photo {args.photo} has nothing selected; photo_select selects")
        return edits.layer_mask(str(selection["mask"]))
    mask = _object(layer.get("mask"))
    if not mask:
        raise PhotoError(f"layer {args.layer} has no mask to {args.mask}")
    return edits.layer_mask(str(mask["pixels"]), enabled=args.mask == "enable")


def _layer_set(
    args: _PhotoLayers, look: Mapping[str, Any], layer: Mapping[str, Any], empty: str | None
) -> dict[str, Any]:
    """The ``set_layer`` that ``set`` sends.

    Raises:
        PhotoError: Nothing is given, or settings of skin smoothing of another kind of layer.
    """
    content: dict[str, Any] | None = None
    smooth = {
        key: value
        for key, value in (
            ("strength", args.strength),
            ("texture", args.texture),
            ("radius", args.radius),
        )
        if value is not None
    }
    if smooth:
        if _content(layer).get("kind") != "smooth":
            raise PhotoError("strength, texture and radius are of a layer of skin smoothing")
        content = {**_content(layer), **smooth}
    mask = _mask_of(args, look, layer, empty)
    given = (args.name, args.opacity, args.blend, args.visible, args.locked, content)
    if all(value is None for value in given) and mask is edits.LEFT_OUT:
        raise PhotoError("set takes name, opacity, blend, visible, locked, mask or smoothing")
    return edits.set_layer(
        args.photo,
        str(layer["id"]),
        name=args.name,
        opacity=args.opacity,
        blend=args.blend,
        visible=args.visible,
        locked=args.locked,
        mask=cast("Any", mask),
        content=content,
    )


def _add_checked(args: _PhotoLayers) -> None:
    """Refuse an ``add`` given what ``set`` alone gives a layer, once it is there.

    Raises:
        PhotoError: Its opacity, blend, visibility, lock or mask is given.
    """
    given = [
        name
        for name, value in (
            ("opacity", args.opacity),
            ("blend", args.blend),
            ("visible", args.visible),
            ("locked", args.locked),
            ("mask", args.mask),
        )
        if value is not None
    ]
    if given:
        raise PhotoError(
            f"add takes kind, name, index and the settings of smoothing, not {', '.join(given)}: "
            "set gives them once the layer is added"
        )


def _layer_op(args: _PhotoLayers, project: Mapping[str, Any], empty: str | None) -> dict[str, Any]:
    """The operation that ``add``, ``remove``, ``move``, ``set`` or ``duplicate`` sends.

    Raises:
        PhotoError: What it needs is not given, or names what is not there.
    """
    look = _look_of(_photo_in(project, args.photo))
    if args.action == "add":
        return edits.add_layer(args.photo, _layer_added(args, empty), index=args.index)
    if args.layer is None:
        raise PhotoError(f"{args.action} takes layer, its id")
    at, layer = _layer_in(look, args.photo, args.layer)
    if args.action == "remove":
        return edits.remove_layer(args.photo, args.layer)
    if args.action == "move":
        if args.index is None:
            raise PhotoError("move takes index: the place in the stack without the layer")
        return edits.move_layer(args.photo, args.layer, args.index)
    if args.action == "set":
        return _layer_set(args, look, layer, empty)
    if _content(layer).get("kind") == "grade":
        raise PhotoError("the grade layer is not duplicated: an adjustment layer is graded too")
    duplicate = copy.deepcopy(layer)
    duplicate["id"] = ""
    duplicate["name"] = f"{layer.get('name') or args.layer} copy"[:100]
    return edits.add_layer(args.photo, duplicate, index=at + 1)


async def _layered(args: _PhotoLayers, engine: Engine) -> dict[str, Any]:
    """The layers of the current version of a photo told, or changed in one step."""
    if args.action == "list":
        _, project = await engine.project()
        return _stack_told(project, args.photo)
    if args.action in ("merge", "flatten"):
        if args.action == "merge":
            if args.layer is None:
                raise PhotoError("merge takes layer: it is merged into the layer below it")
            job: dict[str, Any] = {"kind": "merge", "layer": args.layer}
        else:
            job = {"kind": "flatten", "discard_hidden": args.discard_hidden}
        finished = await _job(engine, args.photo, job)
        _, project = await engine.project()
        return {**_ended(finished), **_stack_told(project, args.photo)}
    if args.action == "add":
        _add_checked(args)
    empty = await _empty_of(args, engine)

    def build(project: Mapping[str, Any]) -> list[dict[str, Any]]:
        return [_layer_op(args, project, empty)]

    done, project = await grading.applied(engine, build)
    told: dict[str, Any] = {"revision": done.revision}
    if (added := _added(done)) is not None:
        told["added"] = added
    return {**told, **_stack_told(project, args.photo)}


async def _selected(args: _PhotoSelect, engine: Engine) -> dict[str, Any]:
    """The selection of a photo made of a shape (``photo.select``) or by a model (a job)."""
    kind = args.shape.get("kind")
    if kind in _BY_MODELS:
        if args.feather is not None or args.antialias is not None:
            raise PhotoError("feather and antialias are of shapes: a model's selection takes mode")
        job = dict(args.shape)
        if args.mode != "replace":
            job["mode"] = args.mode
        finished = await _job(engine, args.photo, job)
        return {**_ended(finished), "photo": args.photo, "empty": _result(finished).get("empty")}
    if kind not in _SHAPES:
        kinds = ", ".join(sorted(_SHAPES | _BY_MODELS))
        raise PhotoError(f"shape is {{kind, ...}}, kind one of {kinds}, not {kind!r}")
    said = await engine.photo_select(
        args.photo, args.shape, mode=args.mode, feather=args.feather, antialias=args.antialias
    )
    return {"photo": args.photo, **said}


async def _retouched(args: _PhotoRetouch, engine: Engine) -> dict[str, Any]:
    """Content-aware fill or removal by a model of what is selected (or under a point)."""
    if args.action == "fill" and args.point is not None:
        raise PhotoError("point is of remove: fill fills what is selected")
    if args.point is None:
        _, project = await engine.project()
        if _look_of(_photo_in(project, args.photo)).get("selection") is None:
            also = ", or give point" if args.action == "remove" else ""
            raise PhotoError(
                f"photo {args.photo} has nothing selected: select it with photo_select{also}"
            )
    job: dict[str, Any] = {"kind": args.action}
    if args.point is not None:
        job["point"] = list(args.point)
    finished = await _job(engine, args.photo, job, name=args.name)
    return {**_ended(finished), "photo": args.photo, "layer": _result(finished).get("layer")}


# ---------------------------------------------------------------------------------------------
# photo_beauty
# ---------------------------------------------------------------------------------------------


def _face_entry(content: dict[str, Any], face: str) -> dict[str, Any]:
    """The entry of a face in the faces of a beauty or reshape content, made where there is none."""
    faces = [_object(one) for one in _items(content.get("faces"))]
    entry = next((one for one in faces if one.get("face") == face), None)
    if entry is None:
        entry = {"face": face}
        faces.append(entry)
    content["faces"] = faces
    return entry


def _faces_kept(content: dict[str, Any]) -> None:
    """Leave out of a content the faces that hold nothing of their own."""
    faces = [one for one in map(_object, _items(content.get("faces"))) if len(one) > 1]
    if faces:
        content["faces"] = faces
    else:
        content.pop("faces", None)


def _edited(content: dict[str, Any], kind: str, items: Sequence[str]) -> None:
    """Keep in ``edited`` the items set by hand, each once, that a style set again keeps."""
    edited = [str(one) for one in _items(content.get("edited"))]
    edited += [item for item in items if item in _EDITED[kind] and item not in edited]
    if edited:
        content["edited"] = edited


def _set_items(
    content: dict[str, Any], kind: str, items: Mapping[str, Any], faces: Sequence[str] | None
) -> None:
    """Set the items given of a beauty or reshape content.

    They are the whole layer's, or those of the faces named, each face on its own.

    Raises:
        PhotoError: An item is none of the layer's, or not one that a face has of its own.
    """
    known = _BEAUTY_ITEMS if kind == "beauty" else _RESHAPE_ITEMS
    wrong = sorted(set(items) - set(known))
    if wrong:
        raise PhotoError(f"{', '.join(wrong)}: not of {kind}, whose items are {', '.join(known)}")
    if faces is None:
        for item, value in items.items():
            # The protection of the background is a level, 1 or 2, which JSON may write 2.0.
            kept = int(value) if item == "protect" and not isinstance(value, str) else value
            if item in _UNWRITTEN and _UNWRITTEN[item] == kept:
                content.pop(item, None)
            else:
                content[item] = kept
        _edited(content, kind, list(items))
        return
    of_faces = _FACE_BEAUTY if kind == "beauty" else tuple(_FACE_RESHAPE)
    alone = sorted(set(items) - set(of_faces))
    if alone:
        raise PhotoError(f"{', '.join(alone)} is of the whole {kind}: a face has {of_faces}")
    for face in faces:
        entry = _face_entry(content, face)
        for item, value in items.items():
            entry[item if kind == "beauty" else _FACE_RESHAPE[item]] = value


def _switched(content: dict[str, Any], off: Sequence[str], on: Sequence[str]) -> None:
    """Turn the beauty or reshaping of faces off, or on again."""
    for face in off:
        _face_entry(content, face)["off"] = True
    for face in on:
        _face_entry(content, face).pop("off", None)
    _faces_kept(content)


def _legs(content: dict[str, Any], analysis: "PhotoAnalysis", person: str | None) -> dict[str, Any]:
    """Write into a reshape content the person whose legs are stretched, and the band of them.

    The band is the rows of the upright picture that the legs are stretched over, as the
    analysis of the photo tells it (``photo.analysis``): of the person named, else of the one
    that the content has, else of the largest.

    Raises:
        PhotoError: The person named is not in the analysis.
    """
    if not analysis["analysed"]:
        raise PhotoError("Run photo_beauty with action analyze before setting legs or person.")
    people = analysis["people"]
    wanted = person if person is not None else content.get("person")
    chosen = next((one for one in people if one["id"] == wanted), None)
    if chosen is None and person is not None:
        raise PhotoError(f"there is no person {person} in the photo; action faces lists them")
    if chosen is None and people:
        chosen = people[0]
    if chosen is None:
        raise PhotoError("No person was found. Existing reshape settings are unchanged.")
    content["person"] = chosen["id"]
    band = chosen.get("band")
    if band is None:
        content.pop("band", None)
        return {"legs": f"the legs of {chosen['id']} are not seen whole: they stretch nothing"}
    content["band"] = [float(one) for one in band]
    return {"person": chosen["id"], "band": content["band"]}


def _in_force(look: Mapping[str, Any], face: str) -> dict[str, Any]:
    """What the beauty and the reshaping of a version set for a face.

    Each item that does something, by ``beauty.<item>`` and ``reshape.<item>``; none of a layer
    that is hidden, or where the face is off.
    """
    told: dict[str, Any] = {}
    for layer in _layers(look):
        content = _content(layer)
        kind = content.get("kind")
        if kind not in ("beauty", "reshape") or layer.get("visible") is False:
            continue
        faces = map(_object, _items(content.get("faces")))
        entry = _object(next((one for one in faces if one.get("face") == face), None))
        if entry.get("off"):
            continue
        if kind == "beauty":
            pairs = [(item, entry.get(item, content.get(item))) for item in _FACE_BEAUTY]
            pairs += [(item, content.get(item)) for item in ("texture", "blemishes", "moles")]
        else:
            pairs = [
                (item, entry.get(field, content.get(item))) for item, field in _FACE_RESHAPE.items()
            ]
        for item, value in pairs:
            if value not in (None, 0, 0.0, False, "off") and not (item == "texture" and value == 1):
                told[f"{kind}.{item}"] = value
    return told


def _changed(
    before: Mapping[str, Any], after: Mapping[str, Any], faces: Sequence[str]
) -> list[dict[str, Any]]:
    """Per face, what a change of a version did to it.

    Each item that differs, before and after; a face that nothing changed of is left out.
    """
    told: list[dict[str, Any]] = []
    for face in faces:
        was, now = _in_force(before, face), _in_force(after, face)
        changed = {
            item: [was.get(item), now.get(item)]
            for item in sorted(set(was) | set(now))
            if was.get(item) != now.get(item)
        }
        if changed:
            told.append({"face": face, "changed": changed})
    return told


async def _faces_told(engine: Engine, photo: str) -> dict[str, Any]:
    """The faces and the people found in a photo, and what its beauty and reshaping set of each."""
    analysis = await engine.photo_analysis(photo)
    _, project = await engine.project()
    look = _look_of(_photo_in(project, photo))
    told: dict[str, Any] = {
        "photo": photo,
        "analysed": analysis["analysed"],
        "faces": [{**one, "set": _in_force(look, one["id"])} for one in analysis["faces"]],
        "people": list(analysis["people"]),
    }
    for kind in ("beauty", "reshape"):
        layer = _of_kind(look, kind)
        if layer is not None:
            content = _content(layer)
            told[kind] = {
                key: value
                for key, value in content.items()
                if key not in ("kind", "analysis", "faces", "spots", "rejected")
            }
    hints = analysis.get("reshape")
    if hints is not None:
        told["hints"] = hints
    if not analysis["analysed"]:
        told["note"] = (
            "nothing is analysed yet: action analyze finds the faces and the people (it runs "
            "models)"
        )
    return told


_Beautified = tuple[list[dict[str, Any]], dict[str, Any], dict[str, Any]]
"""The operations that ``photo_beauty`` sends, the look as they leave it, and what is told of
the legs."""


def _beauty_ops(
    args: _PhotoBeauty, look: Mapping[str, Any], analysis: "PhotoAnalysis"
) -> _Beautified:
    """The operations that ``set`` sends, the look as they leave it, and what is told of the legs.

    Raises:
        PhotoError: Items that are none of a layer's.
    """
    ops: list[dict[str, Any]] = []
    told: dict[str, Any] = {}
    layers = _layers(look)
    for kind, items in (("beauty", args.beauty), ("reshape", args.reshape)):
        layer = _of_kind(look, kind)
        if items is None and layer is None:
            continue
        content = copy.deepcopy(_content(layer)) if layer is not None else dict(_STARTED[kind])
        given = dict(items or {})
        person = given.pop("person", None) if kind == "reshape" else None
        if given:
            _set_items(content, kind, given, args.faces)
        _switched(content, args.off or [], args.on or [])
        if kind == "reshape" and args.faces is None and ("legs" in given or person is not None):
            told = _legs(content, analysis, None if person is None else str(person))
        if layer is None:
            ops.append(edits.add_layer(args.photo, {"id": "", "content": content}))
            layers.append({"id": "", "content": content})
        elif content != _content(layer):
            ops.append(edits.set_layer(args.photo, str(layer["id"]), content=content))
            for one in layers:
                if one.get("id") == layer.get("id"):
                    one["content"] = content
    return ops, {**look, "layers": layers}, told


async def _beautified(args: _PhotoBeauty, engine: Engine) -> dict[str, Any]:
    """The beauty of a photo: its faces told, one-click beauty, its items set, faces analysed."""
    if args.action == "faces":
        return await _faces_told(engine, args.photo)
    if args.action == "skin":
        skin: dict[str, Any] = {"kind": "skin"}
        if args.strength is not None:
            skin["strength"] = args.strength
        finished = await _job(engine, args.photo, skin)
        return {**_ended(finished), "photo": args.photo, "layer": _result(finished).get("layer")}
    if args.action == "analyze":
        finished = await _job(engine, args.photo, {"kind": "analyze", "force": True})
        return {**_ended(finished), **await _faces_told(engine, args.photo)}
    if args.action == "auto":
        if args.style is None:
            raise PhotoError("auto takes style: natural or refined")
        job: dict[str, Any] = {"kind": "beauty", "style": args.style, "deform": args.deform}
        if args.strength is not None:
            job["strength"] = args.strength
        if args.faces is not None:
            job["faces"] = list(args.faces)
        finished = await _job(engine, args.photo, job)
        result = _result(finished)
        return {
            **_ended(finished),
            "photo": args.photo,
            "layers": result.get("layers"),
            "faces": _items(result.get("faces")),
        }
    if args.style is not None or args.strength is not None:
        raise PhotoError("style and strength are of auto, which keeps the items set by hand")
    if args.beauty is None and args.reshape is None and not (args.off or args.on):
        raise PhotoError("set takes beauty or reshape items, or faces off or on")
    analysis = await engine.photo_analysis(args.photo)
    if analysis["analysed"]:
        known = {face["id"] for face in analysis["faces"]}
        requested = set(args.faces or ()) | set(args.off or ()) | set(args.on or ())
        if requested - known:
            raise PhotoError(
                f"Unknown faces {sorted(requested - known)}. Available faces: {sorted(known)}"
            )
    built: list[_Beautified] = []
    looks: list[dict[str, Any]] = []

    def build(project: Mapping[str, Any]) -> list[dict[str, Any]]:
        look = _look_of(_photo_in(project, args.photo))
        made = _beauty_ops(args, look, analysis)
        built[:], looks[:] = [made], [look]
        if not made[0] and all(_of_kind(look, kind) is None for kind in ("beauty", "reshape")):
            raise PhotoError(
                f"photo {args.photo} has no beauty or reshape layer to turn faces off or on in: "
                "set items first, or auto"
            )
        if not made[0]:
            raise PhotoError("that is set already: nothing changes")
        return made[0]

    done, _ = await grading.applied(engine, build)
    _, after, legs = built[0]
    faces = [one["id"] for one in analysis["faces"]]
    named = [*(args.faces or []), *(args.off or []), *(args.on or [])]
    faces += [face for face in named if face not in faces]
    told: dict[str, Any] = {
        "revision": done.revision,
        "photo": args.photo,
        "faces": _changed(looks[0], after, faces),
    }
    if args.faces is None and (args.beauty or args.reshape):
        told["layers"] = {
            name: _content(layer)
            for name in ("beauty", "reshape")
            if (layer := _of_kind(after, name)) is not None
        }
    if legs:
        told["legs"] = legs
    if not analysis["analysed"]:
        told["note"] = "no face is analysed yet: the engine analyses the photo and then draws it"
    return told


# ---------------------------------------------------------------------------------------------
# photo_export, photo_look
# ---------------------------------------------------------------------------------------------

_EXPORTED = (
    "quality",
    "bits",
    "space",
    "size",
    "enlarge",
    "strip_gps",
    "name",
    "suffix",
    "overwrite",
    "retouched_flag",
)
"""The settings of ``photo.export`` that the tool hands on where they are given."""


async def _exported(
    args: _PhotoExport, engine: Engine, folder: Path, check: Check
) -> dict[str, Any]:
    """Photos written into a folder as files: a job of the render queue, waited for.

    Every file that it reads is one that the session may read; the folder is one that it may
    write, checked before.
    """
    _, project = await engine.project()
    for file in photo_files(project, args.photos):
        check(file, "read")
    settings: dict[str, Any] = {
        "photos": list(args.photos),
        "folder": str(folder),
        "format": args.format,
    }
    for key in _EXPORTED:
        if getattr(args, key) is not None:
            settings[key] = getattr(args, key)
    (job,) = await engine.queue_renders([{"kind": "photos", "settings": settings}])
    run = await engine.start_render_queue([job.id])
    told: dict[str, Any] = {"job": job.id, "folder": str(folder)}
    ended: list[RenderJob] = []
    try:
        if args.wait_seconds > 0:
            async with asyncio.timeout(args.wait_seconds):
                ended = await run.finished(relay)
    except TimeoutError:
        ended = []
    finally:
        await run.aclose()
    found = next((one for one in ended if one.id == job.id), None)
    if found is None:
        queue = await engine.render_queue()
        found = next((one for one in queue.jobs if one.id == job.id), None)
        if found is None:
            told.update(status="unknown", note="Job is no longer in the render queue.")
            return told
        if found.status in ("queued", "rendering", "waiting", "running"):
            told["status"] = found.status
            told["note"] = (
                "the export goes on in the render queue: video_render_queue "
                "with action wait follows it"
            )
            return told
    told["status"] = found.status
    result = found.result or {}
    for key in ("files", "failed", "message"):
        if result.get(key) is not None:
            told[key] = result[key]
    if found.error is not None:
        told["error"] = found.error
    return told


def _look_told(said: "PhotoLook", png: bytes) -> dict[str, Any]:
    """What the receipt of ``photo_look`` tells of the picture that the engine drew."""
    return {
        "photo": said["photo"],
        "version": said["version"],
        "width": said["width"],
        "height": said["height"],
        "area": said["area"],
        "scale": said["scale"],
        "bits": said["bits"],
        "bytes": len(png),
        "stats": said["stats"],
        "shows": (
            f"the photo as the Photo page shows it, R'G'B' of {said['bits']} bits a channel; the "
            "picture is beside this text"
        ),
    }


async def _looked(args: _PhotoLook, engine: Engine) -> look.Looked:
    """A part of a photo as the Photo page shows it, as a picture that a model takes.

    The engine is asked again with 8 bits, then with half the scale, while the PNG is larger
    than a model takes (:data:`clavilux.pictures.MOST_BYTES`), :data:`MOST_LOOKS` times at most.

    Raises:
        LookError: Even the last is larger than a model takes.
    """
    area = None if args.area is None else args.area.model_dump()
    bits: int = args.bits
    scale = args.scale
    smaller: list[dict[str, Any]] = []
    for _ in range(MOST_LOOKS):
        said = await engine.photo_look(
            args.photo, area=area, scale=scale, bits=bits, version=args.version
        )
        png = base64.b64decode(said["png"])
        if len(png) <= pictures.MOST_BYTES:
            told = _look_told(said, png)
            if smaller:
                told["asked_again"] = smaller
            picture = Picture(media_type="image/png", data=said["png"])
            return look.Looked(receipt(told), (picture,))
        smaller.append(
            {
                "bits": said["bits"],
                "scale": said["scale"],
                "bytes": len(png),
                "why": "larger than a model takes",
            }
        )
        if said["bits"] == 16:
            bits = 8
        else:
            scale = said["scale"] / 2
    last = smaller[-1]
    raise look.LookError(
        f"the picture of photo {args.photo} is larger than a model takes "
        f"({pictures.MOST_BYTES // 1_000_000} MB) after {MOST_LOOKS} asks: the last was "
        f"{last['bytes']} bytes at {last['bits']} bits and scale {last['scale']:g}; ask a smaller "
        "area"
    )


# ---------------------------------------------------------------------------------------------
# The tools
# ---------------------------------------------------------------------------------------------


async def _done(args: _Photos, engine: Engine) -> dict[str, Any]:
    """Do what a tool of photos that answers a receipt asks."""
    if isinstance(args, _PhotoList):
        return await _listed(args, engine)
    if isinstance(args, _PhotoAdjust):
        return await _adjusted(args, engine)
    if isinstance(args, _PhotoFrame):
        return await _framed(args, engine)
    if isinstance(args, _PhotoCopy):
        return await _copied(args, engine)
    if isinstance(args, _PhotoRaw):
        return await _developed(args, engine)
    if isinstance(args, _PhotoLens):
        return await _corrected(args, engine)
    if isinstance(args, _PhotoLayers):
        return await _layered(args, engine)
    if isinstance(args, _PhotoSelect):
        return await _selected(args, engine)
    if isinstance(args, _PhotoRetouch):
        return await _retouched(args, engine)
    assert isinstance(args, _PhotoBeauty)
    return await _beautified(args, engine)


def _text(args: _Photos, said: str | look.Looked) -> str:
    """What the model reads of a result: the receipt, or the one beside the picture."""
    return said if isinstance(said, str) else said.text


def tools_of(videos: "Videos") -> list[Tool[Any, str | look.Looked]]:
    """The tools of the Photo page, each a call of the engine of the project.

    They are given beside the tools of the other pages (:func:`clavilux.video.tools_of`), and
    reach the project as those do: through the engine connections of ``videos``, every file
    that they read or write asked of the session's rules first.
    """

    async def execute(args: _Photos, run: ToolRun, tool: str) -> str | look.Looked:
        from clavilux.video import RenderProgress

        def progress(item: Progress) -> None:
            if videos.progress is not None:
                videos.progress(RenderProgress(run.call_id, run.cwd / args.project, item))

        token = tool_progress.set(progress)
        try:
            folder = (
                videos.checked(run, tool, args.folder, "write")
                if isinstance(args, _PhotoExport)
                else None
            )
            editor = await videos.editor(run, tool, args.project)
            async with editor.lock:
                if isinstance(args, _PhotoLook):
                    return await _looked(args, editor.engine)
                if isinstance(args, _PhotoExport):
                    assert folder is not None
                    await asyncio.to_thread(folder.mkdir, parents=True, exist_ok=True)

                    def check(path: str, kind: Literal["read", "write"]) -> Path:
                        return videos.checked(run, tool, path, kind)

                    return receipt(await _exported(args, editor.engine, folder, check))
                return receipt(await _done(args, editor.engine))
        except _FAILURES as error:
            raise _failing(error) from None
        finally:
            tool_progress.reset(token)

    def tool(
        name: str,
        parameters: type[_Photos],
        description: str,
        *,
        effect: Literal["read", "write"] = "write",
        long: bool = False,
    ) -> Tool[Any, str | look.Looked]:
        async def called(args: _Photos, run: ToolRun) -> str | look.Looked:
            said = await execute(args, run, name)
            directory = await asyncio.to_thread((run.cwd / args.project).resolve)
            if reports := videos.migrations(directory):
                result = json.loads(_text(args, said))
                result["migrations"] = reports
                merged = json.dumps(result, ensure_ascii=False)
                return merged if isinstance(said, str) else replace(said, text=merged)
            return said

        return Tool(
            name=name,
            parameters=parameters,
            description=description,
            execute=called,
            render=_text,
            effect=effect,
            target=lambda args, run: args.project,
            timeout_seconds=_LONG_SECONDS if long else 30,
        )

    return [
        tool("photo_list", _PhotoList, _LIST, effect="read"),
        tool("photo_adjust", _PhotoAdjust, _ADJUST),
        tool("photo_frame", _PhotoFrame, _FRAME),
        tool("photo_copy_settings", _PhotoCopy, _COPY),
        tool("photo_raw", _PhotoRaw, _RAW),
        tool("photo_lens", _PhotoLens, _LENS, long=True),
        tool("photo_layers", _PhotoLayers, _LAYERS, long=True),
        tool("photo_select", _PhotoSelect, _SELECT, long=True),
        tool("photo_retouch", _PhotoRetouch, _RETOUCH, long=True),
        tool("photo_beauty", _PhotoBeauty, _BEAUTY, long=True),
        tool("photo_export", _PhotoExport, _EXPORT, long=True),
        tool("photo_look", _PhotoLook, _LOOK, effect="read"),
    ]


_LIST = (
    "The photos of the Photo page by pages, with the albums as a tree: each photo's id, media, "
    "file, size, rating, flag, label, current version of versions, how many layers, whether "
    "it was edited and has a selection. next.offset asks the next page. Coordinates of every "
    "photo tool are pixels of the output: the photo as its version frames it (photo_look). "
    "Grade a photo, or an adjustment layer, with the video_grade_* tools: grade "
    '{"level": "photo", "photo": id} or {"level": "layer", "photo": id, "layer": id}.'
)

_ADJUST = (
    "Set the sliders of the Photo tab of a photo's current version (Lightroom's Basic panel), "
    "or with layer of an adjustment layer, and its effects (Lightroom's Detail and Effects: "
    "sharpening, noise reduction, post-crop vignetting, grain), one undo step. Tells the "
    "sliders moved and the effects after. Check the result with photo_look."
)

_FRAME = (
    "Frame a photo's current version, one undo step: crop keeps a rectangle of the photo as "
    "it is framed now (output px; photo_look shows them), whole takes the crop away, angle "
    "straightens, turn turns a quarter as seen and flip flips as seen (the crop with them), "
    "Rotation or flips can shift the image under existing layers, masks and selections. "
    "reset is the whole picture upright. Tells the frame after, its crop in pixels of the "
    "turned picture."
)

_COPY = (
    "Copy Settings and Paste: parts of one photo's current version onto others (to), one undo "
    "step. parts: frame, basic (sliders), grade (its nodes), preset, raw, lens, effects, "
    "beauty, reshape (a deformation: only when the user asks), rating, flag, label, "
    "keywords, title, caption; default basic, grade, lens, effects."
)

_RAW = (
    "Camera raw of a photo as the Raw tab develops it. get: the version's settings and what "
    "the file takes (file.specs: ids, ranges; file.camera: its own values). set: merge raw "
    "into the version's settings (whole: raw alone; {} with whole: as the file says), one "
    "undo step; out of range is refused."
)

_LENS = (
    "Lens corrections of a photo's current version (Lightroom's Lens Corrections and "
    "Transform), one undo step. set merges what is given: profile auto|none|{maker, model}, "
    "distortion, tca, vignetting (0-2, 1 as measured), manual_distortion, manual_vignetting, "
    "vertical, horizontal, aspect (-1-1), rotate (degrees), scale; constrain crops to the "
    "picture. Lens correction and Upright can shift the image under layers and masks. "
    "clear takes them away. upright (mode auto|level|vertical|full) sets the "
    "Transform from the lines of the picture (a job)."
)

_LAYERS = (
    "The layers of a photo's current version (Photoshop's), bottom to top; one undo step. "
    "list (default): the stack from the top. add kind pixel (empty), adjust (a grade done to "
    "what is below: grade it with video_grade_* level layer, or photo_adjust layer), smooth "
    "(skin smoothing: strength, texture, radius px) or liquify, at index or where its kind "
    "goes. remove, move (index without it), duplicate. set: name, opacity, blend, visible, "
    "locked, mask selection (what is selected), reveal, hide, none, enable or disable. merge: "
    "layer into the one below; flatten: the layers below the grade layer into one (jobs)."
)

_SELECT = (
    "Select a part of a photo's current version, one undo step; mode replace, add, subtract or "
    "intersect; feather px. shape: {kind: rect|ellipse, x, y, width, height}; {kind: "
    "polygon, points: [[x, y], ...]}; {kind: wand, x, y, tolerance?, contiguous?}; {kind: "
    'range, qualifier}; {kind: all|none|invert}; {kind: layer, layer, of: "mask"|"alpha"}; '
    "{kind: modify, by: expand|contract|feather|smooth, px}; by models: {kind: subject}, "
    "{kind: people, parts?: [person, face_skin, body_skin, hair, clothes, others, "
    "background]}, {kind: object, points, box?}, {kind: sky, point?}. Output px."
)

_RETOUCH = (
    "Retouch what is selected of a photo, into its Retouch layer, one undo step: fill is "
    "content-aware fill; remove takes it away with a generative model (MI-GAN; marked "
    "generated), or the object under point. Select first with photo_select. A job: it waits."
)

_BEAUTY = (
    "Beauty of the faces of a photo (smoothing, brighter skin, bright eyes, white teeth, "
    "blemishes) and reshaping (eyes, face, chin, body, legs). Use it only when the user asks "
    "for it. faces (default): the faces and people found and what is set of each. analyze: "
    "find them again (models). auto: one-click beauty, style natural|refined at strength; "
    "deform also reshapes the faces. set: beauty {smoothing 0-0.85, texture 0.8-1, brighten, "
    "eyes, teeth, blemishes off|red|red_and_dark, moles} and reshape {eyes, face, chin, body, "
    "legs, protect 1|2, all_faces, person}, of faces on their own where faces names them; off "
    "and on turn faces off and on. Setting legs or person writes the person's band from the "
    "analysis. Tells per face what changed. skin: a masked smoothing layer at strength (0-1)."
)

_EXPORT = (
    "Export photos as files into folder (made where missing), each its current version as the "
    "Photo page shows it: format jpeg|png|tiff, quality, bits 8|16, space, size, name, suffix, "
    "overwrite, strip_gps. A job of the render queue (the Deliver page shows it), waited for "
    "wait_seconds; tells the files written, or that it goes on."
)

_LOOK = (
    "Look at a photo as the Photo page shows it: the whole photo fitted to 1024, or area at "
    "its own pixels (output px, at most 2048 a side), at 16 bits a channel (or 8), as a "
    "picture beside the receipt, with R, G, B min, mean, max and the shares clipped to black "
    "and white. A picture too large for a model is asked again at 8 bits, then smaller."
)
