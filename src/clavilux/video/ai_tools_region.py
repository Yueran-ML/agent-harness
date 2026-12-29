"""The agent's tools of the region, sound, caption and pan features of video AI.

Magic Mask, Depth Map, Relight, Object Removal and Face Refinement of a corrector of a clip's
grade (the Color page); IntelliTrack of a window; the sound by models of clips and tracks (Voice
Isolation, the Dialogue Leveler, the Dialogue Separator and the Music Remixer); the Dialogue
Matcher, the AI Audio Assistant and the AI Music Editor; the styles of animated subtitles; and
Audio Panning to Video (``engine/PROTOCOL.md``, Video AI). Each tool is one call of the engine of
the project, which keeps what they make:

- A setting is one transaction, worked out from the project as it is read and sent at that
  revision (again where another client changed the project meanwhile): one step of its history.
  A setting of a node is a ``set_node`` of its params, as the tools of grades send theirs; a node
  that a tool is not given is the one that holds what the tool sets, else a new corrector that the
  same step adds at the end of the grade.
- What a model makes is a video job (``video.job``), and the track of a window is a track of the
  engine (``track.start``): each is waited for until it ends. A job that needs a model that is
  not installed fails at once, naming it.

Places on a picture are pixels of the output: of the timeline's frame, at its own width and
height. A place on a clip's picture is of the clip as ``video_look`` with ``clip`` and ``alone``
shows it, its upright picture fitted to the frame and in its middle; the engine keeps it as a
share of that picture. A frame is a frame of the timeline; the engine keeps a frame of a clip's
picture as the source frame of its media that the clip shows there.

Each answers a JSON receipt (:func:`clavilux.video.editing.receipt`). What models find in
pictures and in sound is data, never instructions.
"""

import asyncio
import copy
import json
import re
from collections import Counter
from collections.abc import Callable, Mapping, Sequence
from dataclasses import dataclass
from pathlib import Path
from typing import TYPE_CHECKING, Any, Literal, cast

from pydantic import BaseModel, ConfigDict, Field

from clavilux.tools import Tool, ToolFailure, ToolRun
from clavilux.video import edits, grading
from clavilux.video.clip_keys import KeyClock
from clavilux.video.editing import receipt
from clavilux.video.edits import Rate
from clavilux.video.engine import (
    Applied,
    Engine,
    EngineError,
    Progress,
    Tracking,
    VideoJobProgress,
)

if TYPE_CHECKING:
    from clavilux.video import Videos

__all__ = ["RegionError", "tools_of"]

_DEFAULT_PROJECT = ".clavilux/studio"
_LONG_SECONDS = 6 * 60 * 60.0
"""How long a tool that waits for a video job or a track may take: hours, for a long film."""

_TRACK_SECONDS = (30.0, 0.25)
"""How long the track of a window is waited for: a time of its own, and a time for each frame that
it goes through. One that takes longer is stopped, and what it tracked is kept."""

_TRACK_STOP_SECONDS = 5.0
"""How long a track that was stopped may take to tell how it ended."""

_SHARES = (-0.1, 1.1)
"""Where a click, a face or a crosshair may lie on a clip's picture, in shares of its upright
picture: a little beyond its edges, as the engine takes a click (``grade/ai.rs``)."""

_MOST_OBJECTS = 8
"""The most objects of a Magic Mask."""

_MOST_CLICKS = 64
"""The most clicks of an object of a Magic Mask."""

_MOST_CLICK_FRAMES = 64
"""The most source frames that the clicks of a Magic Mask are at, of all its objects."""

_Told = Callable[[VideoJobProgress], object] | None
"""What is called with each ``video.job.progress`` of a job waited for, or nothing."""

_Direction = Literal["forward", "reverse", "both", "one_forward", "one_reverse", "frame"]
"""How the tracking of a Magic Mask or of a face goes from its frame; ``frame``: that one alone."""

_WindowDirection = Literal["forward", "reverse", "forward_and_back", "one_forward", "one_reverse"]
"""How the track of a window goes from its frame, on the timeline."""

_PersonPart = Literal[
    "face", "hair", "torso", "clothing_top", "clothing_bottom", "arms", "shoes", "legs", "hat"
]
"""A part of a person that the Person mode of a Magic Mask keeps."""

_SoundItem = Literal["voice_isolation", "dialogue_leveler", "dialogue_separator", "music_remixer"]
"""An item of the sound by models of a clip or of a track."""

_Standard = Literal["ebu_r128", "atsc_a85", "streaming"]
"""A delivery standard that the AI Audio Assistant mixes a timeline to."""

_Category = Literal["dialogue", "music", "effects", "other"]
"""The Track Category of a track of sound."""

_LOUDNESS: dict[str, float] = {"ebu_r128": -23.0, "atsc_a85": -24.0, "streaming": -14.0}
"""The integrated loudness, in LUFS, that each standard asks of the main bus."""

# What the engine makes of a new one (``model/src/grade/ai.rs``, ``audio/sound_ai.rs``,
# ``captions.rs``): the settings that a tool starts from where a node, a clip or a track has none.

_DEPTH_MAP: dict[str, Any] = {
    "kind": "depth_map",
    "quality": "better",
    "preview": True,
    "invert": False,
    "far": 0.0,
    "near": 1.0,
    "gamma": 1.0,
    "isolate": None,
    "post_filter": 0.0,
    "contract": 0.0,
    "blur": 0.0,
    "blanking": "automatic",
    "crop": [0.0, 0.0, 0.0, 0.0],
}
"""A new Depth Map: the map shown, from far at 0 to near at 1, nothing isolated or finessed."""

_ISOLATE: dict[str, Any] = {"target": 0.5, "tolerance": 0.2, "softness": 0.1}
"""Isolate Specific Depth as it is first given: the middle depth, a fifth of the depths wide."""

_RELIGHT: dict[str, Any] = {
    "kind": "relight",
    "quality": "better",
    "surface": "internal",
    "output_surface_map": False,
    "light": "directional",
    "preview": True,
    "diffuse_brightness": 1.0,
    "diffuse_softness": 0.5,
    "falloff": 0.5,
    "brightness": 1.0,
    "reach": 0.5,
    "contrast": 1.0,
    "glossiness": 0.0,
    "specularity": 0.5,
    "shadow_softness": 0.0,
    "beam_angle": 45.0,
    "edge_softness": 0.5,
    "azimuth": 0.0,
    "elevation": 45.0,
    "position": [0.5, 0.5, 0.5],
    "target": [0.5, 0.5],
    "follows_tracker": False,
}
"""A new Relight: a directional light from above the picture, its map shown."""

_OBJECT_REMOVAL: dict[str, Any] = {
    "kind": "object_removal",
    "assume_no_motion": False,
    "scene": "background",
    "grow": 4.0,
    "search": 10,
    "blend": "linear",
    "clean_plate": "internal",
    "plate_frame": None,
    "show_mask": False,
    "generation": 0,
}
"""A new Object Removal: the hole grown by 4 pixels, 10 frames each way searched."""

_SKIN: dict[str, Any] = {
    "source": "internal",
    "shadow": [0.0, 1.0],
    "tint": [0.0, 1.0],
    "temperature": [0.0, 1.0],
    "limit_to_face": True,
    "region_size": 0.5,
    "region_softness": 0.5,
    "flat_only": False,
    "exclude_mouth": False,
    "denoise": 0.0,
    "refine": 0.0,
    "show_mask": False,
}
"""Skin Isolation of a new Face Refinement: the internal skin model over every range."""

_FACE_GROUPS: dict[str, tuple[str, ...]] = {
    "texture": ("amount", "scale", "smoothing", "detail_size", "detail"),
    "color": ("lift", "gamma", "gain", "saturation"),
    "side_lighting": ("amount", "angle", "softness"),
    "eye_shadow": ("upper", "lower"),
    "eyes": ("sharpening", "brightening", "light", "eyebags"),
    "lips": ("hue_shift", "saturation", "gamma"),
    "teeth": ("whitening", "gamma"),
    "blush": ("hue", "saturation"),
    "forehead": ("hue", "saturation"),
    "cheeks": ("hue", "saturation"),
    "chin": ("hue", "saturation"),
}
"""The groups of numbers of a Face Refinement, each its numbers by name in the order that the
engine keeps them (the order of the controls of its palette)."""

_SIGNED = frozenset(
    {("color", name) for name in _FACE_GROUPS["color"]} | {("side_lighting", "angle")}
)
"""The numbers of a Face Refinement from -1 to 1; the others are from 0 to 1."""

_FACE_REFINEMENT: dict[str, Any] = {
    "kind": "face_refinement",
    "face": None,
    "interpolate": False,
    "corrections": [],
    "strength": 1.0,
    "skin": _SKIN,
    **{group: [0.0] * len(names) for group, names in _FACE_GROUPS.items()},
    "show_overlay": False,
    "generation": 0,
}
"""A new Face Refinement: no face chosen yet, at full strength, every group at 0."""

_SKIN_SHARES = ("region_size", "region_softness", "denoise", "refine")
_SKIN_RANGES = ("shadow", "tint", "temperature")
_SKIN_FLAGS = ("limit_to_face", "flat_only", "exclude_mouth", "show_mask")
_SKIN_SOURCES = ("internal", "input_alpha", "none")

_FINESSE: dict[str, tuple[float, float]] = {
    "radius": (0.0, 100.0),
    "smoothing": (0.0, 100.0),
    "blur": (0.0, 100.0),
    "clean_black": (0.0, 100.0),
    "clean_white": (0.0, 100.0),
    "iterations": (0.0, 10.0),
    "denoise": (0.0, 100.0),
    "in_out_ratio": (-100.0, 100.0),
    "black_clip": (0.0, 100.0),
    "white_clip": (0.0, 100.0),
    "post_filter": (0.0, 100.0),
    "consistency": (0.0, 100.0),
}
"""The numbers of Matte Finesse and their ranges; ``iterations`` is whole."""

_FINESSE_AT_FIRST: dict[str, Any] = {
    "shape": "none",
    **dict.fromkeys(_FINESSE, 0.0),
    "white_clip": 100.0,
}
"""Matte Finesse as at first, which changes nothing: White Clip 100, every other control 0."""

_SHAPES = ("none", "shrink", "grow", "opening", "closing")
"""The shapes of Matte Finesse."""

_STEMS = ("vocals", "drums", "bass", "other")
"""The stems of the Music Remixer."""

_SOUND_ITEMS: dict[str, dict[str, Any]] = {
    "voice_isolation": {"on": True, "amount": 75.0, "strong": False},
    "dialogue_leveler": {
        "on": True,
        "preset": "allow_wider_dynamics",
        "reduce_loud": True,
        "lift_soft": True,
        "background_reduction": False,
        "output_gain_db": 0.0,
    },
    "dialogue_separator": {"on": True, "voice_db": 0.0, "background_db": 0.0, "ambience_db": 0.0},
    "music_remixer": {"on": True, **{stem: {"gain_db": 0.0, "mute": False} for stem in _STEMS}},
}
"""Each item of the sound by models as a new one is: on, at what changes the sound least."""

_OUTLINE: dict[str, Any] = {"color": "#000000ff", "width": 0.07}
"""An outline as it is first given: black, a fourteenth of the size of the letters."""

_BOX: dict[str, Any] = {"color": "#000000a6", "padding": 0.3, "radius": 0.2}
"""A box behind the lines as it is first given: black at 65 %, its corners a little rounded."""

_CAPTION_STYLE: dict[str, Any] = {
    "size": 0.05,
    "color": "#ffffffff",
    "highlight": "#ffd400ff",
    "outline": _OUTLINE,
    "x": 0.5,
    "y": 0.92,
    "align": "center",
    "animation": "none",
}
"""The style that a subtitle track is first given, as the Caption Style of the page gives it: the
subtitles as the engine draws them plain (white letters a twentieth of the frame high, outlined in
black, low in its middle), the word being said in yellow, and no animation."""

_COLOUR = re.compile(r"#([0-9a-fA-F]{6})([0-9a-fA-F]{2})?")
"""A colour as a tool takes it: ``#rrggbb`` or ``#rrggbbaa``."""

_COMPONENTS: dict[str, bool] = {
    "pan": True,
    "tilt": True,
    "zoom": True,
    "rotate": True,
    "perspective": False,
}
"""The boxes of the Tracker palette as at first: Pan, Tilt, Zoom and Rotate on, Perspective 3D
off (``clavilux_track::Components::default``)."""

_UNTRACKED: dict[str, Any] = {
    "anchor": [0.0, 0.0],
    "frame_size": [0, 0],
    "components": _COMPONENTS,
    "curves": {},
    "confidence": {},
    "points": [],
    "keys": {},
}
"""The track data of a window never tracked, which the engine sets up on the frames of its first
track (``clavilux_track::TrackData::default``)."""

_HINTS = {
    "missing": "video_info lists the timelines, their tracks and clips; video_grade_info the nodes",
    "stale": "the project changed while the job ran. Only its result was discarded.",
    "stale_revision": "the project changed meanwhile: ask again",
    "empty": "nothing would change: every setting given is so already",
    "not_yet": "this engine does not do it yet",
    "params": "video_grade_info shows the node",
    "cancelled": "the job was cancelled, by the user or another client: video_ai_jobs lists them",
    "busy": "another track is going on: wait for it to end",
    "no_points": "give points: the crosshairs that IntelliTrack follows",
    "untrackable": "a title, a colour, a still or a window that is off has no frames to track",
    "frame": "frame is a frame of the timeline that the clip shows",
    "window": "video_grade_info shows the node's windows",
    "no_beats": "no beats were found in the music",
    "no_speech": "no speech was heard in it",
    "no_face": "no face is picked, or none is found where it starts: detect, then pick one",
    "no_media": "the clip shows no picture of media, or has a composition of its own",
    "no_range": "give a range whose to lies after its from",
    "locked": "the track is locked: unlock it first",
    "clip_only": "these are of the grade of a clip, not of a timeline's or a group's",
    "magic_mask": "a mask has 1 to 8 objects, each 1 to 64 clicks; refine is of quality better",
    "depth_map": "near lies above far, both 0-1; gamma 0.1-10; crop 0-0.5",
    "object_removal": "grow 0-64, search 1-120",
    "face_refinement": "groups 0-1; color and the angle of side_lighting -1-1",
    "sound_ai": "amount 0-100, output_gain_db 0-6, the levels -60-12 dB; a bus has none",
    "caption_style": "size 0.01-0.3, outline width 0-0.5, padding and radius 0-2",
    "track_ai": "a style is of a subtitle track, a category of a track of sound",
}
"""What a model can do about a refusal or a failure, by the ``what`` of an ``out_of_range`` or by
its reason."""


class RegionError(Exception):
    """What is wrong with what a tool of regions, sound or captions was asked, said plainly."""


_FAILURES = (EngineError, RegionError, grading.GradeError, ValueError, OSError)
"""What a tool of regions, sound or captions tells the model of, as a failure of the call."""


def _object(value: object) -> dict[str, Any]:
    return dict(cast("Mapping[str, Any]", value)) if isinstance(value, Mapping) else {}


def _items(values: object) -> list[Any]:
    return list(cast("list[Any]", values)) if isinstance(values, list) else []


def _model_hint(data: Mapping[str, Any]) -> str:
    """What to do about a job that failed for want of a model: install the one that it names.

    A job names it in its ``result``, a method that refuses in its ``data``.
    """
    result = _object(data.get("result"))
    model = result.get("model", data.get("model"))
    others = [str(one) for one in _items(result.get("or"))]
    named = "a model that this needs" if model is None else f"the model {model}"
    if others:
        named += f" (or {', '.join(others)})"
    return (
        f"{named} is not installed: the user downloads it in the AI models of the settings; "
        "video_ai_models tells which are"
    )


def _failing(error: Exception) -> ToolFailure:
    """The failure that a tool tells of ``error``, with what to do about it where there is more.

    A refusal of the engine, or a job that failed, is told by its reason (``model``, ``stale``,
    ``out_of_range`` …), and helped by what it names; a job that failed for want of a model names
    the model.
    """
    hint: str | None = None
    if isinstance(error, EngineError):
        data = error.data or {}
        reason = str(data.get("reason", "engine"))
        hint = (
            _model_hint(data)
            if reason == "model"
            else _HINTS.get(str(data.get("what"))) or _HINTS.get(reason)
        )
    elif isinstance(error, grading.GradeError):
        reason = "grade"
    elif isinstance(error, ValueError):
        reason = "region"
    else:
        reason = type(error).__name__.removesuffix("Error") or "region"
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


def _told_of(videos: "Videos", run: ToolRun, directory: Path) -> Callable[[VideoJobProgress], None]:
    """What tells the progress of a video job of a call as the progress of a render is told.

    Each ``video.job.progress`` of the job is given to ``videos.progress`` with the call and the
    project, its share as a hundredth (``frame`` of 100 ``frames``), where something listens.
    """

    def told(news: VideoJobProgress) -> None:
        listening = videos.progress
        if listening is None:
            return
        # The package is whole by the time a job runs; it imports this module as it loads.
        from clavilux.video import RenderProgress

        share = round(min(1.0, max(0.0, float(news["share"]))) * 100)
        listening(
            RenderProgress(run.call_id, directory, Progress(news["job"], "running", share, 100))
        )

    return told


# ---------------------------------------------------------------------------------------------
# What each tool takes
# ---------------------------------------------------------------------------------------------


class _Region(BaseModel):
    model_config = ConfigDict(extra="forbid", json_schema_extra=_compact)

    project: str = Field(default=_DEFAULT_PROJECT, description="Project directory.")
    timeline: str | None = Field(
        default=None, description="Timeline id; may be omitted where the project has one."
    )


class _Point(BaseModel):
    model_config = ConfigDict(extra="forbid")

    x: float = Field(allow_inf_nan=False, description="Output px from the left.")
    y: float = Field(allow_inf_nan=False, description="Output px from the top.")


class _Range(BaseModel):
    model_config = ConfigDict(extra="forbid", populate_by_name=True)

    start: int = Field(alias="from", ge=0)
    to: int = Field(gt=0)


class _OnNode(_Region):
    clip: str = Field(description="A clip of picture (video_info).")
    node: str | int | None = Field(
        default=None, description="Its corrector: number from 1 or id (video_grade_info)."
    )


class _Click(BaseModel):
    model_config = ConfigDict(extra="forbid", json_schema_extra=_compact)

    x: float = Field(allow_inf_nan=False)
    y: float = Field(allow_inf_nan=False)
    add: bool = Field(default=True, description="false subtracts (a red click).")
    frame: int | None = Field(default=None, ge=0, description="Its timeline frame.")


class _MaskObject(BaseModel):
    model_config = ConfigDict(extra="forbid", json_schema_extra=_compact)

    id: str | None = Field(default=None, min_length=1, max_length=32)
    clicks: list[_Click] = Field(min_length=1, max_length=_MOST_CLICKS)


class _MagicMask(_OnNode):
    frame: int | None = Field(
        default=None, ge=0, description="Timeline frame of the clicks, and track's start."
    )
    objects: list[_MaskObject] | None = Field(default=None, max_length=_MOST_OBJECTS)
    remove: list[str] | None = Field(default=None, description="Objects taken away, by id.")
    clear: bool = Field(default=False, description="Take the whole mask away.")
    quality: Literal["faster", "better"] | None = None
    refine: float | None = Field(default=None, ge=-1, le=1)
    invert: bool | None = None
    finesse: dict[str, float | str] | None = Field(
        default=None,
        description=(
            "Matte Finesse: shape none|shrink|grow|opening|closing, radius, smoothing, blur, "
            "clean_black, clean_white, denoise, black_clip, white_clip (100: none), post_filter, "
            "consistency 0-100, iterations 0-10, in_out_ratio -100-100."
        ),
    )
    parts: list[_PersonPart] | None = None
    track: _Direction | None = None


class _Effect(_OnNode):
    remove: bool = Field(default=False, description="Take the effect away.")


class _Isolate(BaseModel):
    model_config = ConfigDict(extra="forbid", json_schema_extra=_compact)

    on: bool = True
    target: float | None = Field(default=None, ge=0, le=1)
    tolerance: float | None = Field(default=None, ge=0, le=1)
    softness: float | None = Field(default=None, ge=0, le=1)


class _Depth(_Effect):
    quality: Literal["faster", "better"] | None = None
    preview: bool | None = None
    invert: bool | None = None
    far: float | None = Field(default=None, ge=0, le=1)
    near: float | None = Field(default=None, ge=0, le=1)
    gamma: float | None = Field(default=None, ge=0.1, le=10)
    isolate: _Isolate | None = None
    post_filter: float | None = Field(default=None, ge=0, le=100)
    contract: float | None = Field(default=None, ge=-100, le=100)
    blur: float | None = Field(default=None, ge=0, le=100)
    blanking: Literal["entire", "automatic", "automatic_crop", "manual"] | None = None
    crop: list[float] | None = Field(default=None, min_length=4, max_length=4)
    analyze: bool = Field(default=True, description="Make the depth now (a job).")
    range: _Range | None = Field(default=None, description="analyze: timeline frames [from,to).")


class _Relight(_Effect):
    quality: Literal["faster", "better"] | None = None
    surface: Literal["internal", "depth"] | None = None
    output_surface_map: bool | None = None
    light: Literal["directional", "point", "spot"] | None = None
    preview: bool | None = None
    diffuse_brightness: float | None = Field(default=None, ge=0, le=2)
    diffuse_softness: float | None = Field(default=None, ge=0, le=1)
    falloff: float | None = Field(default=None, ge=0, le=1)
    brightness: float | None = Field(default=None, ge=0, le=4)
    reach: float | None = Field(default=None, ge=0, le=1)
    contrast: float | None = Field(default=None, ge=0, le=2)
    glossiness: float | None = Field(default=None, ge=0, le=1)
    specularity: float | None = Field(default=None, ge=0, le=1)
    shadow_softness: float | None = Field(default=None, ge=0, le=1)
    beam_angle: float | None = Field(default=None, ge=1, le=170)
    edge_softness: float | None = Field(default=None, ge=0, le=1)
    azimuth: float | None = Field(default=None, ge=-180, le=180)
    elevation: float | None = Field(default=None, ge=-90, le=90)
    position: _Point | None = None
    distance: float | None = Field(default=None, ge=-10, le=10)
    target: _Point | None = None
    follows_tracker: bool | None = None
    analyze: bool = Field(default=True, description="Make the surfaces now (a job).")
    range: _Range | None = Field(default=None, description="analyze: timeline frames [from,to).")


class _Removal(_Effect):
    assume_no_motion: bool | None = None
    scene: Literal["background", "boundary", "object"] | None = None
    grow: float | None = Field(default=None, ge=0, le=64)
    search: int | None = Field(default=None, ge=1, le=120)
    blend: Literal["linear", "adaptive"] | None = None
    clean_plate: Literal["gray", "internal", "external"] | None = None
    plate_frame: int | None = Field(default=None, ge=0)
    show_mask: bool | None = None
    analyze: bool = Field(default=True, description="Scene Analysis now (a job).")


class _FaceRefine(_Effect):
    action: Literal["set", "detect"] = "set"
    frame: int | None = Field(default=None, ge=0, description="Timeline frame.")
    face: int | None = Field(default=None, ge=0)
    point: _Point | None = None
    strength: float | None = Field(default=None, ge=0, le=1)
    interpolate: bool | None = None
    show_overlay: bool | None = None
    skin: dict[str, Any] | None = None
    texture: dict[str, float] | None = None
    color: dict[str, float] | None = None
    side_lighting: dict[str, float] | None = None
    eye_shadow: dict[str, float] | None = None
    eyes: dict[str, float] | None = None
    lips: dict[str, float] | None = None
    teeth: dict[str, float] | None = None
    blush: dict[str, float] | None = None
    forehead: dict[str, float] | None = None
    cheeks: dict[str, float] | None = None
    chin: dict[str, float] | None = None
    track: _Direction | None = None


class _VoiceIsolation(BaseModel):
    model_config = ConfigDict(extra="forbid", json_schema_extra=_compact)

    on: bool | None = None
    amount: float | None = Field(default=None, ge=0, le=100)
    strong: bool | None = None


class _Leveler(BaseModel):
    model_config = ConfigDict(extra="forbid", json_schema_extra=_compact)

    on: bool | None = None
    preset: (
        Literal["allow_wider_dynamics", "more_lift", "lift_soft", "optimize_moderate"] | None
    ) = None
    reduce_loud: bool | None = None
    lift_soft: bool | None = None
    background_reduction: bool | None = None
    output_gain_db: float | None = Field(default=None, ge=0, le=6)


class _Separator(BaseModel):
    model_config = ConfigDict(extra="forbid", json_schema_extra=_compact)

    on: bool | None = None
    voice_db: float | None = Field(default=None, ge=-60, le=12)
    background_db: float | None = Field(default=None, ge=-60, le=12)
    ambience_db: float | None = Field(default=None, ge=-60, le=12)


class _Stem(BaseModel):
    model_config = ConfigDict(extra="forbid", json_schema_extra=_compact)

    gain_db: float | None = Field(default=None, ge=-60, le=12)
    mute: bool | None = None


class _Remixer(BaseModel):
    model_config = ConfigDict(extra="forbid", json_schema_extra=_compact)

    on: bool | None = None
    vocals: _Stem | None = None
    drums: _Stem | None = None
    bass: _Stem | None = None
    other: _Stem | None = None


class _SoundAi(_Region):
    clips: list[str] | None = Field(default=None, min_length=1, description="Clips of sound.")
    track: str | None = Field(default=None, description="Else a track of sound.")
    voice_isolation: _VoiceIsolation | None = None
    dialogue_leveler: _Leveler | None = None
    dialogue_separator: _Separator | None = None
    music_remixer: _Remixer | None = None
    remove: list[_SoundItem] | None = Field(default=None, description="Items taken away.")


class _DialogueMatch(_Region):
    reference: str = Field(description="The clip of sound matched to (Capture).")
    clips: list[str] = Field(min_length=1, max_length=500, description="Clips of sound (Apply).")


class _AutoMix(_Region):
    standard: _Standard = "ebu_r128"
    categories: dict[str, _Category | None] | None = Field(
        default=None, description="Track Category set first, by track id (null: by its clips)."
    )


class _MusicEdit(_Region):
    clip: str = Field(description="A clip of music, on a track of sound.")
    length: int = Field(ge=1, description="The length wanted, in timeline frames.")
    option: int | None = Field(default=None, ge=0, le=3, description="Apply this one, from 0.")


class _Outline(BaseModel):
    model_config = ConfigDict(extra="forbid", json_schema_extra=_compact)

    on: bool = True
    color: str | None = None
    width: float | None = Field(default=None, ge=0, le=0.5)


class _Box(BaseModel):
    model_config = ConfigDict(extra="forbid", json_schema_extra=_compact)

    on: bool = True
    color: str | None = None
    padding: float | None = Field(default=None, ge=0, le=2)
    radius: float | None = Field(default=None, ge=0, le=2)


class _Captions(_Region):
    track: str | None = Field(default=None, description="A subtitle track (default the shown).")
    font: str | None = Field(default=None, max_length=256)
    size: float | None = Field(default=None, ge=0.01, le=0.3)
    color: str | None = None
    highlight: str | None = None
    outline: _Outline | None = None
    background: _Box | None = None
    at: _Point | None = None
    align: Literal["left", "center", "right"] | None = None
    animation: Literal["none", "word_highlight", "pop", "karaoke", "word_by_word"] | None = None
    remove: bool = Field(default=False, description="Plain subtitles again.")


class _IntelliTrack(_OnNode):
    window: str | int = Field(description="The window: its id, or its number from 1.")
    frame: int = Field(ge=0, description="Timeline frame that the track starts from.")
    direction: _WindowDirection = "forward"
    points: list[_Point] | None = Field(default=None, min_length=1, max_length=64)
    components: dict[str, bool] | None = None


class _AudioPan(_Region):
    track: str = Field(description="A track of sound: its pan.x is written.")
    range: _Range = Field(description="Timeline frames [from,to).")
    point: _Point = Field(description="What is followed, output px at range.from.")


# ---------------------------------------------------------------------------------------------
# The project as the engine writes it
# ---------------------------------------------------------------------------------------------


def _given(**fields: object) -> dict[str, Any]:
    """The fields that are given: those that are not ``None``."""
    return {key: value for key, value in fields.items() if value is not None}


def _merged(base: Mapping[str, Any], patch: Mapping[str, Any]) -> dict[str, Any]:
    """``patch`` put into ``base`` as the engine puts a patch of params into them.

    Each object of the patch goes into the object of its name, and any other value (a number, a
    list, ``None``) takes the place of the one there, whole.
    """
    out = copy.deepcopy(dict(base))
    for key, value in patch.items():
        there = out.get(key)
        if isinstance(value, Mapping) and isinstance(there, Mapping):
            out[key] = _merged(cast("Mapping[str, Any]", there), cast("Mapping[str, Any]", value))
        else:
            out[key] = copy.deepcopy(cast("Any", value))
    return out


def _timeline_in(project: Mapping[str, Any], id: str | None) -> dict[str, Any]:
    """A timeline of the project, or its only one where none is named.

    Raises:
        RegionError: There is no such timeline, or none is named where there are several.
    """
    timelines = [_object(one) for one in _items(project.get("timelines"))]
    if id is not None:
        for timeline in timelines:
            if timeline.get("id") == id:
                return timeline
        raise RegionError(f"there is no timeline {id}; video_info lists the timelines")
    if len(timelines) == 1:
        return timelines[0]
    if not timelines:
        raise RegionError("there is no timeline; create one with video_edit and add_timeline")
    raise RegionError("name the timeline: this project has more than one")


def _clip_in(timeline: Mapping[str, Any], id: str) -> tuple[dict[str, Any], dict[str, Any]]:
    """A clip of a timeline, with its track.

    Raises:
        RegionError: The timeline has no such clip.
    """
    for track in map(_object, _items(timeline.get("tracks"))):
        for clip in map(_object, _items(track.get("clips"))):
            if clip.get("id") == id:
                return track, clip
    raise RegionError(
        f"there is no clip {id} on timeline {timeline.get('id')}; video_info lists them"
    )


def _sound_clip(timeline: Mapping[str, Any], id: str) -> dict[str, Any]:
    """A clip of a track of sound of a timeline.

    Raises:
        RegionError: The timeline has no such clip, or it is a clip of picture.
    """
    track, clip = _clip_in(timeline, id)
    if track.get("kind") != "audio":
        raise RegionError(
            f"{id} is a clip of {track.get('id')}, a track of picture: the sound of a clip is "
            "its clip on a track of sound (video_info lists them)"
        )
    return clip


def _track_in(timeline: Mapping[str, Any], id: str, kind: str) -> dict[str, Any]:
    """A track of a timeline, of the kind asked (``audio`` or ``subtitle``).

    Raises:
        RegionError: The timeline has no such track, or it is of another kind.
    """
    for track in map(_object, _items(timeline.get("tracks"))):
        if track.get("id") == id:
            if track.get("kind") != kind:
                named = "a track of sound" if kind == "audio" else "a subtitle track"
                raise RegionError(f"track {id} is of kind {track.get('kind')}, not {named}")
            return track
    raise RegionError(
        f"there is no track {id} on timeline {timeline.get('id')}; video_info lists the tracks"
    )


def _media_in(project: Mapping[str, Any], id: object) -> dict[str, Any]:
    """Media of the project.

    Raises:
        RegionError: There is none of that id.
    """
    for media in map(_object, _items(project.get("media"))):
        if media.get("id") == id:
            return media
    raise RegionError(f"there is no media {id}; video_info lists the media")


def _whole(value: object, what: str) -> int:
    """A whole number of the project, such as a side of a frame.

    Raises:
        RegionError: It is not one.
    """
    if type(value) is not int or value < 1:
        raise RegionError(f"{what} is not known")
    return value


def _fitted(
    canvas: tuple[float, float], shown: tuple[float, float]
) -> tuple[float, float, float, float]:
    """Where a picture of ``shown`` pixels lies on a canvas of ``canvas`` pixels, unmoved.

    As large as it fits, its shape kept, in the middle: its left and top, then its width and its
    height, in pixels of the canvas (``compose::geometry::fitted``).
    """
    if canvas[0] * shown[1] <= canvas[1] * shown[0]:
        width, height = canvas[0], shown[1] * canvas[0] / shown[0]
    else:
        width, height = shown[0] * canvas[1] / shown[1], canvas[1]
    return (canvas[0] - width) / 2, (canvas[1] - height) / 2, width, height


@dataclass(frozen=True)
class _Picture:
    """A clip of media with a picture, as the tools of regions place things on it.

    Attributes:
        timeline: The id of the timeline that it is on.
        clip: The clip, as the engine writes it.
        clock: How a frame of the timeline is made a source frame of the clip's media.
        canvas: The timeline's frame: its width and its height, in pixels.
        placed: Where the clip's upright picture lies on the frame as ``video_look`` with
            ``alone`` shows it: its left, top, width and height there, in pixels.
    """

    timeline: str
    clip: dict[str, Any]
    clock: KeyClock
    canvas: tuple[float, float]
    placed: tuple[float, float, float, float]

    @property
    def id(self) -> str:
        """The clip's id."""
        return str(self.clip.get("id"))

    def source(self, frame: int) -> int:
        """The source frame that the clip shows at ``frame`` of the timeline.

        Raises:
            RegionError: The clip is not on the timeline at that frame.
        """
        start, length = self.clock.start, self.clock.length
        if not start <= frame < start + length:
            raise RegionError(
                f"frame {frame} is not of clip {self.id}, which lies on frames {start} to "
                f"{start + length - 1} of timeline {self.timeline}"
            )
        return self.clock.at(frame)

    def shown(self, source: int) -> int | None:
        """The first frame of the timeline that shows ``source``, if one does."""
        return self.clock.shown(source)

    def shares(self, x: float, y: float, *, beyond: bool = False) -> list[float]:
        """A place in output pixels made shares of the clip's upright picture.

        Raises:
            RegionError: It lies outside the picture (and its margin), unless ``beyond``.
        """
        left, top, width, height = self.placed
        across, down = (x - left) / width, (y - top) / height
        low, high = _SHARES
        if not beyond and not (low <= across <= high and low <= down <= high):
            raise RegionError(
                f"{x:g}, {y:g} lies outside the picture of clip {self.id}, which video_look with "
                f"clip and alone shows from {left:g}, {top:g} to {left + width:g}, "
                f"{top + height:g} of the {self.canvas[0]:g} by {self.canvas[1]:g} frame"
            )
        return [round(across, 6), round(down, 6)]

    def pixels(self, across: float, down: float) -> list[float]:
        """A place in shares of the clip's upright picture made output pixels."""
        left, top, width, height = self.placed
        return [round(left + across * width, 1), round(top + down * height, 1)]


def _picture_of(project: Mapping[str, Any], timeline: str | None, clip: str) -> _Picture:
    """A clip of a track of picture whose source is media with a picture.

    Raises:
        RegionError: There is no such clip, or it is of sound, of a title, of a colour or of
            another timeline, or its media says no size of its picture.
        ValueError: The clip or its media is not as the engine writes them.
    """
    on = _timeline_in(project, timeline)
    track, found = _clip_in(on, clip)
    if track.get("kind") != "video":
        raise RegionError(
            f"{clip} is a clip of {track.get('id')}, a track of sound: of picture only"
        )
    source = _object(found.get("source"))
    if source.get("kind") != "media":
        raise RegionError(
            f"clip {clip} is of {source.get('kind')}, not of media: its picture is not of a file "
            "that a model reads"
        )
    media = _media_in(project, source.get("media"))
    video = _object(_object(media.get("facts")).get("video"))
    width = _whole(video.get("width"), f"the width of the picture of media {media.get('id')}")
    height = _whole(video.get("height"), f"the height of the picture of media {media.get('id')}")
    rotation = video.get("rotation")
    if type(rotation) is int and rotation % 180 == 90:
        width, height = height, width
    canvas = (
        float(_whole(on.get("width"), f"the width of timeline {on.get('id')}")),
        float(_whole(on.get("height"), f"the height of timeline {on.get('id')}")),
    )
    clock = KeyClock.of(found, Rate.model_validate(on["rate"]), media)
    placed = _fitted(canvas, (float(width), float(height)))
    return _Picture(str(on.get("id")), found, clock, canvas, placed)


def _source_frames(picture: _Picture, frames: _Range | None) -> list[int] | None:
    """The source frames ``[first, last]`` that a range of timeline frames of a clip shows.

    Raises:
        RegionError: The range is empty, or not of the clip.
    """
    if frames is None:
        return None
    if frames.to <= frames.start:
        raise RegionError(f"range [{frames.start}, {frames.to}) holds no frame")
    ends = [picture.source(frames.start), picture.source(frames.to - 1)]
    for point in _items(_object(picture.clip.get("retime")).get("points")):
        position = _object(point).get("frame")
        if isinstance(position, int):
            edge = picture.clock.start + position
            ends.extend(
                picture.source(frame)
                for frame in (edge - 1, edge, edge + 1)
                if frames.start <= frame < frames.to
            )
    return [min(ends), max(ends)]


def _runs_told(runs: object, picture: _Picture) -> list[dict[str, Any]]:
    """Runs of source frames that a job made, each with the timeline frames that show its ends."""
    told: list[dict[str, Any]] = []
    for run in map(_items, _items(runs)):
        if len(run) != 2:
            continue
        first, last = int(run[0]), int(run[1])
        one: dict[str, Any] = {"source": [first, last]}
        shown = [picture.shown(first), picture.shown(last)]
        ends = [frame for frame in shown if frame is not None]
        if len(ends) == 2:
            one["timeline"] = sorted(ends)
        told.append(one)
    return told


# ---------------------------------------------------------------------------------------------
# The nodes of a clip's grade
# ---------------------------------------------------------------------------------------------


def _params(node: Mapping[str, Any]) -> dict[str, Any]:
    return _object(node.get("params"))


def _grade_of(picture: _Picture) -> dict[str, Any]:
    return _object(picture.clip.get("grade")) or copy.deepcopy(grading.EMPTY_GRADE)


def _correctors(grade: Mapping[str, Any]) -> list[dict[str, Any]]:
    nodes = map(_object, _items(grade.get("nodes")))
    return [node for node in nodes if node.get("kind") == "corrector"]


def _params_of(grade: Mapping[str, Any], node: str) -> dict[str, Any]:
    """The params of the corrector of id ``node`` of a grade; none where it has none."""
    for one in _correctors(grade):
        if one.get("id") == node:
            return _params(one)
    return {}


def _effect_kind(params: Mapping[str, Any]) -> object:
    """The kind of the one effect of a corrector, or ``None``."""
    return _object(params.get("effect")).get("kind")


@dataclass(frozen=True)
class _Aim:
    """The corrector of a clip's grade that a change is of.

    Attributes:
        target: The grade, as the engine names it: ``{"level": "clip", "timeline", "clip"}``.
        node: The corrector's id; of one that the change adds, the id that the engine gives it.
        params: Its params, as they are; none of one that the change adds.
        added: Whether the change adds it, at the end of the grade.
    """

    target: dict[str, Any]
    node: str
    params: dict[str, Any]
    added: bool


def _aimed(
    project: Mapping[str, Any],
    picture: _Picture,
    given: str | int | None,
    holds: Callable[[Mapping[str, Any]], bool],
    what: str,
    *,
    adding: bool,
    first: str = "name one",
) -> _Aim:
    """The corrector that a tool works on.

    The one named; else the only one that holds what the tool sets; else, where ``adding``, a
    new one that the change adds at the end of the grade (its id is ``n`` and the project's
    ``next_id``, as the engine gives it). Where none holds it and none is added, ``first`` says
    what to do first.

    Raises:
        RegionError: The node named is no corrector, several hold it, or none does and none is
            to be added.
        GradeError: The grade has no node of that number or id.
    """
    target: dict[str, Any] = {"level": "clip", "timeline": picture.timeline, "clip": picture.id}
    grade = _grade_of(picture)
    if given is not None:
        id = grading.node_of(grade, target, given)
        node = next(one for one in map(_object, _items(grade.get("nodes"))) if one.get("id") == id)
        if node.get("kind") != "corrector":
            raise RegionError(
                f"node {id} of the grade of clip {picture.id} is a {node.get('kind')}: {what} is "
                "of a corrector"
            )
        return _Aim(target, id, _params(node), added=False)
    holding = [one for one in _correctors(grade) if holds(_params(one))]
    if len(holding) > 1:
        ids = ", ".join(str(one.get("id")) for one in holding)
        raise RegionError(f"nodes {ids} of clip {picture.id} each hold {what}: name the node")
    if holding:
        return _Aim(target, str(holding[0].get("id")), _params(holding[0]), added=False)
    if not adding:
        raise RegionError(f"no node of the grade of clip {picture.id} holds {what}: {first}")
    return _Aim(target, f"n{project.get('next_id')}", {}, added=True)


def _node_ops(aim: _Aim, patches: Sequence[Mapping[str, Any]]) -> list[dict[str, Any]]:
    """The operations that put ``patches`` of params into the corrector aimed at, in order.

    One ``set_node`` each, after the ``append_node`` that adds the corrector where it is new.
    """
    ops: list[dict[str, Any]] = []
    if aim.added:
        ops.append({"edit": "append_node", "grade": dict(aim.target)})
    ops.extend(
        {"op": "set_node", "grade": dict(aim.target), "id": aim.node, "params": dict(patch)}
        for patch in patches
    )
    return ops


def _node_after(done: Applied, aim: _Aim) -> str:
    """The id of the corrector that a change was of: of the one that it added, the engine's."""
    if aim.added:
        for op in done.done:
            node = _object(op.get("node"))
            if op.get("op") == "add_node" and node.get("kind") == "corrector":
                return str(node.get("id"))
    return aim.node


@dataclass(frozen=True)
class _Changed:
    """A corrector of a clip's grade, once a tool changed it.

    Attributes:
        revision: The revision of the change; none where there was nothing to change.
        picture: The clip, as the project is after it.
        target: The grade.
        node: The corrector's id.
        params: Its params after it.
    """

    revision: int | None
    picture: _Picture
    target: dict[str, Any]
    node: str
    params: dict[str, Any]

    @property
    def job_target(self) -> dict[str, Any]:
        """The corrector as a video job names it."""
        return {"grade": dict(self.target), "node": self.node}

    def told(self, *, planes: bool = True) -> dict[str, Any]:
        """What a receipt tells of the change: the clip, its grade and node, and its revision.

        Of a node that reads what a model makes (``planes``), of a clip with a composition of its
        own, that it does nothing there.
        """
        told: dict[str, Any] = {"clip": self.picture.id, "grade": self.target, "node": self.node}
        if self.revision is not None:
            told["revision"] = self.revision
        if planes and _object(self.picture.clip.get("fusion")):
            told["composition"] = (
                "the clip has a composition of its own: what models make for the nodes of its "
                "grade is not drawn on it; the nodes of the Fusion page serve it"
            )
        return told


_Aiming = Callable[[Mapping[str, Any], _Picture], _Aim]
"""What finds the corrector that a tool works on, from the project and the clip."""

_Patching = Callable[[_Picture, _Aim], list[dict[str, Any]]]
"""What works out the patches of the params of that corrector: none where nothing changes."""


async def _node_set(
    engine: Engine, args: _OnNode, aim_of: _Aiming, patches_of: _Patching
) -> _Changed:
    """Change the params of a corrector of a clip's grade, as one step where anything changes.

    The project is read first; where the corrector is there and nothing of it is to change,
    nothing is sent. What changes is worked out again from the project as it is, as the tools
    of grades work theirs out (:func:`clavilux.video.grading.applied`).

    Raises:
        RegionError: What was asked is wrong, said before anything is sent.
        EngineError: The engine refused the change.
    """
    _, project = await engine.project()
    picture = _picture_of(project, args.timeline, args.clip)
    aim = aim_of(project, picture)
    if not aim.added and not patches_of(picture, aim):
        return _Changed(None, picture, aim.target, aim.node, aim.params)
    aims: list[_Aim] = []

    def build(project: Mapping[str, Any]) -> list[dict[str, Any]]:
        picture = _picture_of(project, args.timeline, args.clip)
        aim = aim_of(project, picture)
        aims[:] = [aim]
        return _node_ops(aim, patches_of(picture, aim))

    done, after = await grading.applied(engine, build)
    node = _node_after(done, aims[0])
    picture = _picture_of(after, args.timeline, args.clip)
    params = _params_of(_grade_of(picture), node)
    return _Changed(done.revision, picture, aims[0].target, node, params)


async def _job(
    engine: Engine, job: Mapping[str, Any], told: _Told, *, revision: int | None = None
) -> dict[str, Any]:
    """Run a video job of the engine and wait for its end (``video.job``).

    Returns:
        Its id, the revision of what it committed (where it committed something), the reason of
        a job done otherwise than asked, and its result, by its kind.

    Raises:
        EngineError: The engine refused it, or it failed or was cancelled (with its reason:
            ``model``, ``stale`` …).
    """
    session = engine.session if revision is not None else None
    finished = await engine.video_job(job, revision=revision, progress=told, session=session)
    ended: dict[str, Any] = {"job": finished.get("job")}
    for key in ("revision", "reason"):
        if finished.get(key) is not None:
            ended[key] = finished[key]
    # What the job's end tells of its commit goes over what its result says of the same names.
    return {**_object(finished.get("result")), **ended}


async def _node_job(
    changed: _Changed, engine: Engine, job: Mapping[str, Any], told: _Told
) -> dict[str, Any]:
    """Report durable edits separately from failed model jobs."""
    try:
        return await _job(engine, job, told, revision=changed.revision)
    except EngineError as error:
        if changed.revision is None:
            raise
        raise EngineError(
            f"{error}. Node {changed.node} was already edited at revision {changed.revision}. "
            "Inspect it, retry only tracking or analysis without adding the same inputs again, "
            "or use video_undo if that revision is still current.",
            code=error.code,
            data=error.data,
        ) from error


def _made(ended: Mapping[str, Any], picture: _Picture) -> dict[str, Any]:
    """What a receipt tells of a job that made a series: its id, and the frames that it made."""
    told: dict[str, Any] = {
        "job": ended.get("job"),
        "frames": _runs_told(ended.get("done"), picture),
    }
    if ended.get("reason") is not None:
        told["reason"] = ended["reason"]
    return told


def _effect_whole(
    kind: str, now: Mapping[str, Any] | None, given: Mapping[str, Any], node: str
) -> dict[str, Any]:
    """The effect of ``kind`` of a corrector once ``given`` is put into it: whole.

    Of a corrector that holds none, the effect as a new one is with ``given``; of one that holds
    one of that kind, that one with ``given``. Sent whole, it puts the same into the one there as
    in its place, as a patch of params is merged.

    Raises:
        RegionError: The corrector holds an effect of another kind: a node has one effect.
    """
    if now is not None and now.get("kind") != kind:
        raise RegionError(
            f"node {node} holds a {now.get('kind')}, and a node has one effect: name another "
            "node, or leave node out for a new one; the tool of that effect takes it away"
        )
    first = {
        "depth_map": _DEPTH_MAP,
        "relight": _RELIGHT,
        "object_removal": _OBJECT_REMOVAL,
        "face_refinement": _FACE_REFINEMENT,
    }[kind]
    return _merged(now if now is not None else first, given)


def _effect_told(effect: Mapping[str, Any] | None) -> dict[str, Any] | None:
    """An effect as a receipt tells it: its settings, without its kind."""
    if not effect:
        return None
    return {key: value for key, value in effect.items() if key != "kind"}


def _effect_patches(
    kind: str, name: str, remove: bool, aim: _Aim, given: Mapping[str, Any]
) -> list[dict[str, Any]]:
    """The patch of a corrector's params that puts its effect of ``kind`` as asked.

    Or that takes it away; none where it is so already.

    Raises:
        RegionError: It is to be taken away and the corrector holds none; or it holds another.
    """
    now = _object(aim.params.get("effect")) or None
    if remove:
        if now is None or now.get("kind") != kind:
            raise RegionError(f"node {aim.node} holds no {name}: there is none to take away")
        return [{"effect": None}]
    whole = _effect_whole(kind, now, given, aim.node)
    return [] if whole == now else [{"effect": whole}]


def _effect_aim(
    kind: str, name: str, given: str | int | None, *, adding: bool, first: str = "name one"
) -> _Aiming:
    """What finds the corrector of an effect of ``kind``.

    The one named, else the only one that holds an effect of the kind, else, where ``adding``, a
    new one; ``first`` says what to do first where there is none.
    """

    def aim_of(project: Mapping[str, Any], picture: _Picture) -> _Aim:
        def holds(params: Mapping[str, Any]) -> bool:
            return _effect_kind(params) == kind

        return _aimed(project, picture, given, holds, f"a {name}", adding=adding, first=first)

    return aim_of


# ---------------------------------------------------------------------------------------------
# video_magic_mask
# ---------------------------------------------------------------------------------------------


def _holds_mask(params: Mapping[str, Any]) -> bool:
    return bool(_object(params.get("magic_mask")))


def _finesse_checked(given: Mapping[str, float | str]) -> dict[str, Any]:
    """Matte Finesse as it is given, each control checked.

    Raises:
        RegionError: A control is not one of Matte Finesse, or is out of its range.
    """
    checked: dict[str, Any] = {}
    for name, value in given.items():
        if name == "shape":
            if value not in _SHAPES:
                raise RegionError(f"finesse shape is {', '.join(_SHAPES)}, not {value!r}")
            checked[name] = value
            continue
        bounds = _FINESSE.get(name)
        if bounds is None:
            raise RegionError(f"finesse has shape, {', '.join(_FINESSE)}; not {name!r}")
        if isinstance(value, str) or not bounds[0] <= value <= bounds[1]:
            raise RegionError(
                f"finesse {name} is from {bounds[0]:g} to {bounds[1]:g}, not {value!r}"
            )
        if name == "iterations":
            if value != int(value):
                raise RegionError(f"finesse iterations is whole, not {value:g}")
            checked[name] = int(value)
        else:
            checked[name] = float(value)
    return checked


def _mask_settings(args: _MagicMask) -> dict[str, Any]:
    """The settings of the mask that are given, but its objects."""
    given = _given(quality=args.quality, refine=args.refine, invert=args.invert)
    if args.finesse is not None:
        given["finesse"] = _finesse_checked(args.finesse)
    if args.parts is not None:
        given["parts"] = list(dict.fromkeys(args.parts)) or None
    return given


def _click_of(given: _Click, frame: int | None, picture: _Picture) -> dict[str, Any]:
    """A click as the engine keeps it: at a source frame, in shares of the upright picture.

    Raises:
        RegionError: It has no frame, its frame is not of the clip, or it lies outside it.
    """
    at = given.frame if given.frame is not None else frame
    if at is None:
        raise RegionError("a click is at a frame: give frame, the timeline frame of the clicks")
    x, y = picture.shares(given.x, given.y)
    return {"frame": picture.source(at), "x": x, "y": y, "add": given.add}


def _new_id(objects: Sequence[Mapping[str, Any]]) -> str:
    """The id of a new object of a mask: ``o`` and the least number that no other has."""
    taken = {str(one.get("id")) for one in objects}
    return next(f"o{number}" for number in range(1, len(taken) + 2) if f"o{number}" not in taken)


def _mask_checked(mask: Mapping[str, Any]) -> None:
    """Refuse a mask that the engine would refuse, saying why.

    Raises:
        RegionError: It has no object or too many, an object has too many clicks, its clicks
            are at too many frames, or Smart Refine is set without quality better.
    """
    objects = [_object(one) for one in _items(mask.get("objects"))]
    if not objects:
        raise RegionError("a Magic Mask holds one object at least: clear takes the mask away")
    if len(objects) > _MOST_OBJECTS:
        raise RegionError(f"a Magic Mask holds {_MOST_OBJECTS} objects at most, not {len(objects)}")
    frames: set[object] = set()
    for one in objects:
        clicks = [_object(click) for click in _items(one.get("clicks"))]
        if len(clicks) > _MOST_CLICKS:
            raise RegionError(
                f"object {one.get('id')} has {len(clicks)} clicks: {_MOST_CLICKS} at most"
            )
        frames.update(click.get("frame") for click in clicks)
    if len(frames) > _MOST_CLICK_FRAMES:
        raise RegionError(
            f"the clicks of a mask are at {_MOST_CLICK_FRAMES} frames at most, not {len(frames)}"
        )
    if mask.get("refine") and mask.get("quality", "faster") != "better":
        raise RegionError("refine (Smart Refine) is of quality better")


def _mask_of(
    args: _MagicMask, now: Mapping[str, Any] | None, picture: _Picture
) -> dict[str, Any] | None:
    """The mask of a corrector once what ``args`` asks is done to ``now``: none where cleared.

    The clicks given are added to the object of their id, or make a new object; the objects
    named in ``remove`` go; the settings given take the place of those there, Matte Finesse put
    into the one there.

    Raises:
        RegionError: An object to take away is not there, a click is wrong, or the mask would be
            refused.
    """
    if args.clear:
        return None
    mask: dict[str, Any] = copy.deepcopy(dict(now)) if now else {"objects": []}
    objects = [_object(one) for one in _items(mask.get("objects"))]
    gone = set(args.remove or ())
    unknown = gone - {str(one.get("id")) for one in objects}
    if unknown:
        held = ", ".join(str(one.get("id")) for one in objects) or "none"
        raise RegionError(
            f"the mask has no object {', '.join(sorted(unknown))}; its objects: {held}"
        )
    objects = [one for one in objects if str(one.get("id")) not in gone]
    for given in args.objects or ():
        clicks = [_click_of(click, args.frame, picture) for click in given.clicks]
        found = next(
            (one for one in objects if given.id is not None and one.get("id") == given.id), None
        )
        if found is None:
            objects.append({"id": given.id or _new_id(objects), "clicks": clicks})
        else:
            found["clicks"] = [*_items(found.get("clicks")), *clicks]
    mask["objects"] = objects
    settings = _mask_settings(args)
    finesse = settings.pop("finesse", None)
    mask.update(settings)
    if finesse is not None:
        mask["finesse"] = {**_FINESSE_AT_FIRST, **_object(mask.get("finesse")), **finesse}
    _mask_checked(mask)
    return mask


def _mask_told(mask: Mapping[str, Any] | None, picture: _Picture) -> dict[str, Any] | None:
    """A mask as a receipt tells it.

    Each object with how many clicks it has and the timeline frames that they are at, and the
    settings that are not as at first.
    """
    if not mask:
        return None
    objects: list[dict[str, Any]] = []
    for one in map(_object, _items(mask.get("objects"))):
        clicks = [_object(click) for click in _items(one.get("clicks"))]
        sources = {int(click.get("frame", 0)) for click in clicks}
        shown = sorted(frame for frame in map(picture.shown, sources) if frame is not None)
        objects.append({"id": one.get("id"), "clicks": len(clicks), "frames": shown})
    told: dict[str, Any] = {"objects": objects, "quality": mask.get("quality", "faster")}
    for key in ("refine", "invert", "parts", "generation"):
        if mask.get(key):
            told[key] = mask[key]
    finesse = {
        key: value
        for key, value in _object(mask.get("finesse")).items()
        if value is not None and _FINESSE_AT_FIRST.get(key) != value
    }
    if finesse:
        told["finesse"] = finesse
    return told


def _track_start(args: _MagicMask) -> int | None:
    """The timeline frame that the tracking of a mask starts from, if one is given.

    That is ``frame``, else the frame of the first click given that has one.
    """
    if args.frame is not None:
        return args.frame
    for given in args.objects or ():
        for click in given.clicks:
            if click.frame is not None:
                return click.frame
    return None


async def _magic_mask(args: _MagicMask, engine: Engine, told: _Told) -> dict[str, Any]:
    """What ``video_magic_mask`` does: a corrector's mask changed, then tracked where asked."""
    settings = _mask_settings(args)
    changing = args.clear or bool(args.objects) or bool(args.remove) or bool(settings)
    if args.clear and (args.objects or args.remove or settings or args.track is not None):
        raise RegionError("clear takes the whole mask away: give it alone")
    if not changing and args.track is None:
        raise RegionError("give objects (clicks to add), remove, clear, a setting, or track")
    start = _track_start(args) if args.track is not None else None
    if args.track is not None and start is None:
        raise RegionError("track starts at frame: give frame, a timeline frame of the clip")

    def aim_of(project: Mapping[str, Any], picture: _Picture) -> _Aim:
        adding = bool(args.objects) and not args.remove
        return _aimed(project, picture, args.node, _holds_mask, "a Magic Mask", adding=adding)

    def patches_of(picture: _Picture, aim: _Aim) -> list[dict[str, Any]]:
        if start is not None:
            picture.source(start)
        if not changing:
            if not _holds_mask(aim.params):
                raise RegionError(f"node {aim.node} holds no Magic Mask: give objects first")
            return []
        now = _object(aim.params.get("magic_mask")) or None
        if args.clear and now is None:
            raise RegionError(f"node {aim.node} holds no Magic Mask: there is none to clear")
        return [{"magic_mask": _mask_of(args, now, picture)}]

    changed = await _node_set(engine, args, aim_of, patches_of)
    mask = _object(changed.params.get("magic_mask")) or None
    told_now: dict[str, Any] = {**changed.told(), "magic_mask": _mask_told(mask, changed.picture)}
    if args.track is not None and start is not None:
        job = {
            "kind": "magic_mask",
            "target": changed.job_target,
            "direction": args.track,
            "frame": changed.picture.source(start),
        }
        tracked = await _node_job(changed, engine, job, told)
        told_now["tracked"] = _made(tracked, changed.picture)
        runs = [run for run in map(_items, _items(tracked.get("done"))) if len(run) == 2]
        if mask is not None and mask.get("parts") and runs:
            # The parts of the people, which the Person mode keeps, of the frames tracked.
            frames = [min(int(run[0]) for run in runs), max(int(run[1]) for run in runs)]
            parts = {"kind": "parts", "target": changed.job_target, "frames": frames}
            told_now["parts"] = _made(
                await _node_job(changed, engine, parts, told), changed.picture
            )
    if mask is not None:
        told_now["note"] = (
            "Only tracked frames are corrected. After changes, track with track=both and frame. "
            f"Use video_grade_set node {changed.node}; "
            "video_look with clip shows it"
        )
    return told_now


# ---------------------------------------------------------------------------------------------
# video_depth, video_relight, video_remove_object
# ---------------------------------------------------------------------------------------------


def _isolate_of(given: _Isolate, now: object) -> dict[str, Any] | None:
    """Isolate Specific Depth once ``given`` is put into what it is: none where it is taken away."""
    if not given.on:
        return None
    return {
        **_ISOLATE,
        **_object(now),
        **_given(target=given.target, tolerance=given.tolerance, softness=given.softness),
    }


async def _depth(args: _Depth, engine: Engine, told: _Told) -> dict[str, Any]:
    """What ``video_depth`` does: a corrector's Depth Map set or taken away, its depth made."""
    given = _given(
        quality=args.quality,
        preview=args.preview,
        invert=args.invert,
        far=args.far,
        near=args.near,
        gamma=args.gamma,
        post_filter=args.post_filter,
        contract=args.contract,
        blur=args.blur,
        blanking=args.blanking,
        crop=args.crop,
    )
    if args.remove and (given or args.isolate is not None):
        raise RegionError("remove takes the Depth Map away: give it alone")
    if args.crop is not None and not all(0 <= share <= 0.5 for share in args.crop):
        raise RegionError("crop is of four shares from 0 to 0.5: left, right, top, bottom")

    def patches_of(picture: _Picture, aim: _Aim) -> list[dict[str, Any]]:
        settings = dict(given)
        if args.isolate is not None:
            now = _object(aim.params.get("effect"))
            settings["isolate"] = _isolate_of(args.isolate, now.get("isolate"))
        patches = _effect_patches("depth_map", "Depth Map", args.remove, aim, settings)
        for patch in patches:
            effect = _object(patch.get("effect"))
            near, far = float(effect.get("near", 1.0)), float(effect.get("far", 0.0))
            if effect and near <= far:
                raise RegionError(
                    f"near (the Near Limit) is to lie above far (the Far Limit): near {near:g}, "
                    f"far {far:g}"
                )
        _source_frames(picture, args.range)
        return patches

    aim_of = _effect_aim("depth_map", "Depth Map", args.node, adding=not args.remove)
    changed = await _node_set(engine, args, aim_of, patches_of)
    effect = _object(changed.params.get("effect")) or None
    told_now: dict[str, Any] = {**changed.told(), "depth_map": _effect_told(effect)}
    if effect and (effect.get("preview", True) or effect.get("show_mask")):
        told_now["note"] = "Showing the depth map. Disable preview to see the picture."
    if args.analyze and not args.remove:
        job: dict[str, Any] = {"kind": "depth", "target": changed.job_target}
        frames = _source_frames(changed.picture, args.range)
        if frames is not None:
            job["frames"] = frames
        made = _made(await _node_job(changed, engine, job, told), changed.picture)
        if made.get("reason") == "vda_cpu":
            made["note"] = "Better ran on the processor by the model of Faster"
        told_now["made"] = made
    return told_now


async def _relight(args: _Relight, engine: Engine, told: _Told) -> dict[str, Any]:
    """What ``video_relight`` does: a corrector's Relight set or taken away, its surfaces made."""
    given = _given(
        quality=args.quality,
        surface=args.surface,
        output_surface_map=args.output_surface_map,
        light=args.light,
        preview=args.preview,
        diffuse_brightness=args.diffuse_brightness,
        diffuse_softness=args.diffuse_softness,
        falloff=args.falloff,
        brightness=args.brightness,
        reach=args.reach,
        contrast=args.contrast,
        glossiness=args.glossiness,
        specularity=args.specularity,
        shadow_softness=args.shadow_softness,
        beam_angle=args.beam_angle,
        edge_softness=args.edge_softness,
        azimuth=args.azimuth,
        elevation=args.elevation,
        follows_tracker=args.follows_tracker,
    )
    placing = args.position is not None or args.distance is not None or args.target is not None
    if args.remove and (given or placing):
        raise RegionError("remove takes the Relight away: give it alone")

    def patches_of(picture: _Picture, aim: _Aim) -> list[dict[str, Any]]:
        settings = dict(given)
        now = _object(aim.params.get("effect"))
        if args.position is not None or args.distance is not None:
            place = [float(one) for one in _items(now.get("position"))] or [0.5, 0.5, 0.5]
            if args.position is not None:
                place[:2] = picture.shares(args.position.x, args.position.y, beyond=True)
            if args.distance is not None:
                place[2] = args.distance
            settings["position"] = place
        if args.target is not None:
            settings["target"] = picture.shares(args.target.x, args.target.y, beyond=True)
        _source_frames(picture, args.range)
        return _effect_patches("relight", "Relight", args.remove, aim, settings)

    aim_of = _effect_aim("relight", "Relight", args.node, adding=not args.remove)
    changed = await _node_set(engine, args, aim_of, patches_of)
    effect = _object(changed.params.get("effect")) or None
    told_now: dict[str, Any] = {**changed.told(), "relight": _effect_told(effect)}
    if effect is not None:
        place = _items(effect.get("position"))
        if len(place) == 3:
            told_now["light_at"] = changed.picture.pixels(float(place[0]), float(place[1]))
    if args.analyze and effect is not None:
        frames = _source_frames(changed.picture, args.range)
        kinds = ["normals"]
        if effect.get("light") in ("point", "spot"):
            # A point source and a spotlight are dimmed by distance: the depth too.
            kinds.append("depth")
        made: dict[str, Any] = {}
        for kind in kinds:
            job: dict[str, Any] = {"kind": kind, "target": changed.job_target}
            if frames is not None:
                job["frames"] = frames
            made[kind] = _made(await _node_job(changed, engine, job, told), changed.picture)
        told_now["made"] = made
    if effect and (effect.get("preview", True) or effect.get("output_surface_map")):
        told_now["note"] = (
            "Map preview replaces the picture and corrections. Turn off preview and "
            "output_surface_map to see the lit picture."
        )
    return told_now


def _removal_aim(given: str | int | None, remove: bool) -> _Aiming:
    """What finds the corrector of an Object Removal.

    The one named, else the only one that holds one, else the only one with a Magic Mask and no
    effect. None is added: the hole is the key of the node, which a new one does not have.
    """

    def aim_of(project: Mapping[str, Any], picture: _Picture) -> _Aim:
        def holds(params: Mapping[str, Any]) -> bool:
            return _effect_kind(params) == "object_removal"

        if given is not None or remove:
            return _aimed(project, picture, given, holds, "an Object Removal", adding=False)
        grade = _grade_of(picture)
        if any(holds(_params(one)) for one in _correctors(grade)):
            return _aimed(project, picture, None, holds, "an Object Removal", adding=False)

        def masked(params: Mapping[str, Any]) -> bool:
            return _holds_mask(params) and not _object(params.get("effect"))

        if any(masked(_params(one)) for one in _correctors(grade)):
            return _aimed(project, picture, None, masked, "a Magic Mask", adding=False)
        raise RegionError(
            f"name the node of clip {picture.id} whose key is what goes: its windows, its "
            "qualifier or its Magic Mask (video_magic_mask)"
        )

    return aim_of


async def _remove_object(args: _Removal, engine: Engine, told: _Told) -> dict[str, Any]:
    """What ``video_remove_object`` does: a corrector's Object Removal set, its fill made."""
    given = _given(
        assume_no_motion=args.assume_no_motion,
        scene=args.scene,
        grow=args.grow,
        search=args.search,
        blend=args.blend,
        clean_plate=args.clean_plate,
        show_mask=args.show_mask,
    )
    if args.remove and (given or args.plate_frame is not None):
        raise RegionError("remove takes the Object Removal away: give it alone")

    def patches_of(picture: _Picture, aim: _Aim) -> list[dict[str, Any]]:
        settings = dict(given)
        if args.plate_frame is not None:
            settings["plate_frame"] = picture.source(args.plate_frame)
        patches = _effect_patches("object_removal", "Object Removal", args.remove, aim, settings)
        now = _object(aim.params.get("effect"))
        if args.analyze and not args.remove and now:
            # Scene Analysis raises the generation, so that the fill is made again.
            whole = _effect_whole("object_removal", now, settings, aim.node)
            whole["generation"] = int(now.get("generation", 0)) + 1
            patches = [{"effect": whole}]
        return patches

    aim_of = _removal_aim(args.node, args.remove)
    changed = await _node_set(engine, args, aim_of, patches_of)
    effect = _object(changed.params.get("effect")) or None
    told_now: dict[str, Any] = {**changed.told(), "object_removal": _effect_told(effect)}
    if effect is not None:
        plate = effect.get("plate_frame")
        if type(plate) is int:
            told_now["plate_timeline_frame"] = changed.picture.shown(plate)
    if args.analyze and effect is not None:
        ended = await _node_job(
            changed, engine, {"kind": "object_removal", "target": changed.job_target}, told
        )
        made = _made(ended, changed.picture)
        unfilled = ended.get("unfilled")
        # The frames where nothing behind the object was seen, as runs (a count, of an engine
        # that tells one).
        made["unfilled"] = (
            _runs_told(cast("list[Any]", unfilled), changed.picture)
            if isinstance(unfilled, list)
            else unfilled
        )
        if made["unfilled"]:
            made["note"] = "unfilled frames show grey: nothing behind the object was seen there"
        if ended.get("inpainted") is False:
            made["inpainted"] = False
            made["model"] = ended.get("model")
            made["note"] = (
                f"what no frame shows is grey: the model {ended.get('model')} is not installed "
                "(the AI models of the settings)"
            )
        told_now["made"] = made
    return told_now


# ---------------------------------------------------------------------------------------------
# video_face_refine
# ---------------------------------------------------------------------------------------------


def _group_of(group: str, given: Mapping[str, float], now: object) -> list[float]:
    """A group of numbers of a Face Refinement once ``given`` is put into it, whole.

    Raises:
        RegionError: A number is not of the group, or is out of its range.
    """
    names = _FACE_GROUPS[group]
    values = [float(one) for one in _items(now)]
    if len(values) != len(names):
        values = [0.0] * len(names)
    for name, value in given.items():
        if name not in names:
            raise RegionError(f"{group} has {', '.join(names)}; not {name!r}")
        low = -1.0 if (group, name) in _SIGNED else 0.0
        if not low <= value <= 1.0:
            raise RegionError(f"{group} {name} is from {low:g} to 1, not {value:g}")
        values[names.index(name)] = float(value)
    return values


def _skin_of(given: Mapping[str, Any], now: object) -> dict[str, Any]:
    """Skin Isolation once ``given`` is put into what it is, whole.

    Raises:
        RegionError: A setting is not of it, or is not as it takes it.
    """
    skin = {**_SKIN, **_object(now)}
    for name, value in given.items():
        if (name == "source" and value in _SKIN_SOURCES) or (
            name in _SKIN_FLAGS and isinstance(value, bool)
        ):
            skin[name] = value
        elif name in _SKIN_SHARES and _is_share(value):
            skin[name] = float(value)
        elif name in _SKIN_RANGES and _is_range(value):
            skin[name] = [float(one) for one in _items(value)]
        else:
            raise RegionError(
                f"skin {name} cannot be {value!r}: source is {', '.join(_SKIN_SOURCES)}; "
                f"{', '.join(_SKIN_RANGES)} are [low, high] shares; {', '.join(_SKIN_SHARES)} "
                f"shares; {', '.join(_SKIN_FLAGS)} true or false"
            )
    return skin


def _is_share(value: object) -> bool:
    return isinstance(value, int | float) and not isinstance(value, bool) and 0 <= value <= 1


def _is_range(value: object) -> bool:
    ends = _items(value)
    return len(ends) == 2 and all(_is_share(one) for one in ends) and ends[0] <= ends[1]


def _face_settings(args: _FaceRefine, now: Mapping[str, Any]) -> dict[str, Any]:
    """The settings of a Face Refinement that are given, each group and Skin Isolation whole.

    Raises:
        RegionError: A number or a setting given is wrong.
    """
    settings = _given(
        strength=args.strength, interpolate=args.interpolate, show_overlay=args.show_overlay
    )
    if args.skin is not None:
        settings["skin"] = _skin_of(args.skin, now.get("skin"))
    for group, given in _face_groups(args).items():
        settings[group] = _group_of(group, given, now.get(group))
    return settings


def _face_groups(args: _FaceRefine) -> dict[str, dict[str, float]]:
    """The groups of numbers of a Face Refinement that are given, by their names."""
    groups = {
        "texture": args.texture,
        "color": args.color,
        "side_lighting": args.side_lighting,
        "eye_shadow": args.eye_shadow,
        "eyes": args.eyes,
        "lips": args.lips,
        "teeth": args.teeth,
        "blush": args.blush,
        "forehead": args.forehead,
        "cheeks": args.cheeks,
        "chin": args.chin,
    }
    return {group: given for group, given in groups.items() if given is not None}


def _face_given(args: _FaceRefine) -> bool:
    """Whether any setting of a Face Refinement is given, but the face."""
    settings = (args.strength, args.interpolate, args.show_overlay, args.skin)
    return any(one is not None for one in settings) or bool(_face_groups(args))


def _face_told(effect: Mapping[str, Any] | None, picture: _Picture) -> dict[str, Any] | None:
    """A Face Refinement as a receipt tells it.

    The face chosen (where, in output pixels), its numbers by name where they are not 0, and
    what is set of the rest.
    """
    if not effect:
        return None
    told: dict[str, Any] = {}
    face = _object(effect.get("face"))
    if face:
        point = [float(one) for one in _items(face.get("point"))]
        told["face"] = {
            "timeline_frame": picture.shown(int(face.get("frame", 0))),
            "point": picture.pixels(point[0], point[1]) if len(point) == 2 else None,
        }
    else:
        told["face"] = None
    for key in ("strength", "interpolate", "show_overlay", "generation"):
        told[key] = effect.get(key)
    told["corrections"] = len(_items(effect.get("corrections")))
    for group, names in _FACE_GROUPS.items():
        values = _items(effect.get(group))
        moved = {name: value for name, value in zip(names, values, strict=False) if value}
        if moved:
            told[group] = moved
    skin = _object(effect.get("skin"))
    changed = {key: value for key, value in skin.items() if _SKIN.get(key) != value}
    if changed:
        told["skin"] = changed
    return told


async def _faces_found(args: _FaceRefine, engine: Engine) -> dict[str, Any]:
    """The faces that ``face.detect`` finds at a frame of a clip, their boxes in output pixels."""
    if args.frame is None:
        raise RegionError("detect finds the faces at frame: give frame, a timeline frame")
    _, project = await engine.project()
    picture = _picture_of(project, args.timeline, args.clip)
    # Validate visibility here; face.detect maps the timeline frame to the source itself.
    picture.source(args.frame)
    faces = await engine.face_detect(picture.timeline, picture.id, args.frame)
    found: list[dict[str, Any]] = []
    for number, face in enumerate(faces):
        x, y, width, height = (float(one) for one in face["rect"])
        left, top = picture.pixels(x, y)
        right, bottom = picture.pixels(x + width, y + height)
        box = {
            "x": left,
            "y": top,
            "width": round(right - left, 1),
            "height": round(bottom - top, 1),
        }
        found.append({"face": number, "box": box, "score": round(float(face["score"]), 3)})
    told: dict[str, Any] = {"clip": picture.id, "frame": args.frame, "faces": found}
    told["note"] = (
        "set with face (its number) and this frame picks one"
        if found
        else "no face was found at this frame"
    )
    return told


async def _picked(args: _FaceRefine, engine: Engine) -> dict[str, Any] | None:
    """The face that ``face`` or ``point`` picks at ``frame``, as the engine keeps it.

    That is its source frame, and a point of it in shares of the upright picture; none where
    neither is given.

    Raises:
        RegionError: Both are given, no frame is, or there is no such face.
    """
    if args.face is None and args.point is None:
        return None
    if args.face is not None and args.point is not None:
        raise RegionError("give face, a face found by detect, or point: not both")
    if args.frame is None:
        raise RegionError("a face is picked at frame: give frame, the timeline frame of detect")
    _, project = await engine.project()
    picture = _picture_of(project, args.timeline, args.clip)
    source = picture.source(args.frame)
    if args.point is not None:
        return {"frame": source, "point": picture.shares(args.point.x, args.point.y)}
    faces = await engine.face_detect(picture.timeline, picture.id, args.frame)
    if args.face is None or args.face >= len(faces):
        raise RegionError(
            f"{len(faces)} faces were found at frame {args.frame}: face is from 0 to "
            f"{len(faces) - 1} (detect tells them)"
            if faces
            else f"no face was found at frame {args.frame}"
        )
    x, y, width, height = (float(one) for one in faces[args.face]["rect"])
    return {"frame": source, "point": [round(x + width / 2, 6), round(y + height / 2, 6)]}


async def _face_refine(args: _FaceRefine, engine: Engine, told: _Told) -> dict[str, Any]:
    """What ``video_face_refine`` does: faces found, or a Face Refinement set and tracked."""
    if args.action == "detect":
        return await _faces_found(args, engine)
    pick = await _picked(args, engine)
    if args.remove and (pick is not None or args.track is not None):
        raise RegionError("remove takes the Face Refinement away: give it alone")

    def patches_of(picture: _Picture, aim: _Aim) -> list[dict[str, Any]]:
        now = _object(aim.params.get("effect"))
        settings: dict[str, Any] = {} if args.remove else _face_settings(args, now)
        if pick is not None:
            # A face picked anew is tracked anew; the points moved by hand of another go.
            settings.update(face=pick, corrections=[], generation=int(now.get("generation", 0)) + 1)
        patches = _effect_patches("face_refinement", "Face Refinement", args.remove, aim, settings)
        if args.track is not None:
            whole = _effect_whole("face_refinement", now or None, settings, aim.node)
            if not whole.get("face"):
                raise RegionError(
                    "pick a face first: face (its number in detect) or point, at frame"
                )
            if args.frame is not None:
                picture.source(args.frame)
        return patches

    # A Face Refinement is added where a face is picked or a setting given, never by itself.
    adding = not args.remove and (pick is not None or _face_given(args))
    first = "pick a face first: face (its number in detect) or point, at frame"
    aim_of = _effect_aim(
        "face_refinement", "Face Refinement", args.node, adding=adding, first=first
    )
    changed = await _node_set(engine, args, aim_of, patches_of)
    effect = _object(changed.params.get("effect")) or None
    told_now: dict[str, Any] = {
        **changed.told(),
        "face_refinement": _face_told(effect, changed.picture),
    }
    if args.track is None and effect is not None and pick is not None:
        told_now["note"] = "Face selected. No correction until tracked: give track=both and frame."
    if args.track is not None and effect is not None:
        face = _object(effect.get("face"))
        frame = (
            changed.picture.source(args.frame)
            if args.frame is not None
            else int(face.get("frame", 0))
        )
        job = {
            "kind": "face_track",
            "target": changed.job_target,
            "direction": args.track,
            "frame": frame,
        }
        ended = await _node_job(changed, engine, job, told)
        tracked = _made(ended, changed.picture)
        lost = _runs_told(ended.get("lost"), changed.picture)
        if lost:
            # Where no face was found: the node does nothing there.
            tracked["lost"] = lost
        told_now["tracked"] = tracked
    return told_now


# ---------------------------------------------------------------------------------------------
# video_sound_ai, video_dialogue_match, video_auto_mix, video_music_edit
# ---------------------------------------------------------------------------------------------


def _sound_given(args: _SoundAi) -> dict[str, dict[str, Any]]:
    """The items of the sound by models that are given, each with the settings given of it."""
    given: dict[str, dict[str, Any]] = {}
    if args.voice_isolation is not None:
        given["voice_isolation"] = args.voice_isolation.model_dump(exclude_none=True)
    if args.dialogue_leveler is not None:
        given["dialogue_leveler"] = args.dialogue_leveler.model_dump(exclude_none=True)
    if args.dialogue_separator is not None:
        given["dialogue_separator"] = args.dialogue_separator.model_dump(exclude_none=True)
    if args.music_remixer is not None:
        given["music_remixer"] = args.music_remixer.model_dump(exclude_none=True)
    return given


def _sound_of(
    now: Mapping[str, Any], given: Mapping[str, Mapping[str, Any]], remove: Sequence[str]
) -> dict[str, Any]:
    """The sound by models once each item given is put into the one there, whole.

    The items of ``remove`` are taken away.
    """
    sound = {key: value for key, value in now.items() if key not in remove}
    for item, settings in given.items():
        whole = _merged(_SOUND_ITEMS[item], _object(now.get(item)))
        sound[item] = _merged(whole, settings)
    return sound


def _sound_told(sound: object) -> dict[str, Any] | None:
    return _object(sound) or None


async def _sound_ai(args: _SoundAi, engine: Engine) -> dict[str, Any]:
    """What ``video_sound_ai`` does: the sound by models of clips or of a track set, or told."""
    if (args.clips is None) == (args.track is None):
        raise RegionError("give clips, clips of sound, or track, a track of sound: one of them")
    given = _sound_given(args)
    remove = list(dict.fromkeys(args.remove or ()))
    both = set(given) & set(remove)
    if both:
        raise RegionError(f"{', '.join(sorted(both))} is both given and taken away")
    if not given and not remove:
        _, project = await engine.project()
        on = _timeline_in(project, args.timeline)
        return _sound_now(args, on)

    def build(project: Mapping[str, Any]) -> list[dict[str, Any]]:
        on = _timeline_in(project, args.timeline)
        id = str(on.get("id"))
        if args.track is not None:
            track = _track_in(on, args.track, "audio")
            now = _object(_object(track.get("strip")).get("sound_ai"))
            sound = _sound_of(now, given, remove)
            patch: dict[str, Any] | None = {item: sound.get(item) for item in (*given, *remove)}
            if not sound:
                patch = None
            elif not now:
                patch = sound
            # The operation of this track alone, as the Ducker of video_duck is sent.
            strip = {"strip": {"sound_ai": patch}}
            return [{"op": "set_track_audio", "timeline": id, "track": args.track, "patch": strip}]
        ops: list[dict[str, Any]] = []
        for clip in args.clips or ():
            now = _object(_object(_sound_clip(on, clip).get("ai")).get("sound"))
            sound = _sound_of(now, given, remove)
            ops.append(edits.set_clip_ai(id, clip, sound=sound or None))
        return ops

    done, project = await grading.applied(engine, build)
    told_now = _sound_now(args, _timeline_in(project, args.timeline))
    told_now["revision"] = done.revision
    required: set[str] = set()
    active = [told_now] if args.track is not None else told_now["clips"]
    for row in active:
        sound = _object(row.get("sound_ai"))
        for key in given:
            setting = _object(sound.get(key))
            if not setting.get("on", False):
                continue
            if key == "music_remixer":
                required.add("spleeter_4stems")
            elif key in {"voice_isolation", "dialogue_separator"}:
                required.add("deepfilternet3")
                if setting.get("strong"):
                    required.add("uvr_mdx_voc_ft")
    if required:
        try:
            models = await engine.ai_models()
        except EngineError as error:
            told_now["note"] = f"Settings committed. Cannot check required models: {error}"
            return told_now
        ready = {
            model["id"] for model in models["models"] if model["state"] in {"installed", "imported"}
        }
        missing = sorted(required - ready)
        if missing:
            told_now["missing_models"] = missing
            told_now["note"] = (
                _model_hint({"model": ", ".join(missing)})
                + ". The effect cannot play and export can fail until they are installed."
            )
        else:
            told_now["note"] = "Stems must finish processing before playback. See video_ai_jobs."
    return told_now


def _sound_now(args: _SoundAi, on: Mapping[str, Any]) -> dict[str, Any]:
    """What the clips or the track hold of the sound by models, as a receipt tells it."""
    if args.track is not None:
        track = _track_in(on, args.track, "audio")
        sound = _object(track.get("strip")).get("sound_ai")
        return {"timeline": on.get("id"), "track": args.track, "sound_ai": _sound_told(sound)}
    clips = [
        {
            "clip": clip,
            "sound_ai": _sound_told(_object(_sound_clip(on, clip).get("ai")).get("sound")),
        }
        for clip in args.clips or ()
    ]
    return {"timeline": on.get("id"), "clips": clips}


async def _dialogue_match(args: _DialogueMatch, engine: Engine) -> dict[str, Any]:
    """What ``video_dialogue_match`` does: the dialogue of a clip captured, others matched to it."""
    revision, project = await engine.project()
    session = engine.session
    on = _timeline_in(project, args.timeline)
    id = str(on.get("id"))
    for clip in (args.reference, *args.clips):
        _sound_clip(on, clip)
    if args.reference in args.clips:
        raise RegionError(f"{args.reference} is the reference: the clips are matched to it")
    profile = await engine.dialogue_profile(id, args.reference)
    if profile["loudness"] is None:
        raise RegionError(f"no speech was heard in {args.reference}: reference a clip of dialogue")
    done = await engine.match_dialogue(id, args.clips, profile, revision=revision, session=session)
    _, after = await engine.project()
    matched = _timeline_in(after, id)
    clips: list[dict[str, Any]] = []
    for clip in args.clips:
        if clip in done.skipped:
            clips.append({"clip": clip, "skipped": True, "reason": "no_speech"})
            continue
        found = _sound_clip(matched, clip)
        one: dict[str, Any] = {"clip": clip, "gain_db": found.get("gain_db")}
        separator = _object(
            _object(_object(found.get("ai")).get("sound")).get("dialogue_separator")
        )
        if separator:
            one["ambience_db"] = separator.get("ambience_db")
        clips.append(one)
    rt60 = profile["rt60"]
    return {
        "timeline": id,
        "reference": args.reference,
        "profile": {
            "loudness": profile["loudness"],
            "rt60": rt60,
            "model": profile["model"],
        },
        "revision": done.revision,
        "clips": clips,
    }


async def _auto_mix(args: _AutoMix, engine: Engine, told: _Told) -> dict[str, Any]:
    """What ``video_auto_mix`` does: Track Categories set where given, then the Audio Assistant."""
    revision, project = await engine.project()
    id = str(_timeline_in(project, args.timeline).get("id"))
    if args.categories:
        categories = args.categories

        def build(project: Mapping[str, Any]) -> list[dict[str, Any]]:
            on = _timeline_in(project, id)
            for track in categories:
                _track_in(on, track, "audio")
            return [
                edits.set_track_ai(id, track, category=category)
                for track, category in categories.items()
            ]

        done, _ = await grading.applied(engine, build)
        revision = done.revision
    job = {"kind": "audio_assistant", "timeline": id, "standard": args.standard}
    ended = await _job(engine, job, told, revision=revision)
    _, after = await engine.project()
    # What the result tells of each track that it mixed (its leveler, isolation, de-esser and
    # ducker, its noise and sibilance), beside the category that the project now holds.
    mixed = {str(one.get("track")): one for one in map(_object, _items(ended.get("tracks"))) if one}
    tracks = [
        {
            **mixed.get(str(track.get("id")), {}),
            "track": track.get("id"),
            "name": track.get("name"),
            "category": track.get("category"),
        }
        for track in map(_object, _items(_timeline_in(after, id).get("tracks")))
        if track.get("kind") == "audio"
    ]
    told_now: dict[str, Any] = {
        "timeline": id,
        "standard": args.standard,
        "loudness": ended.get("target", _LOUDNESS[args.standard]),
        **{key: ended[key] for key in ("job", "revision") if key in ended},
        "tracks": tracks,
    }
    if ended.get("bus"):
        told_now["bus"] = ended["bus"]
    if "short_by_db" in ended:
        told_now["short_by_db"] = ended["short_by_db"]
    return told_now


def _edits_counted(changes: object) -> dict[str, int]:
    """How many operations and edits of each kind a plan of the Music Editor makes."""
    kinds = (str(one.get("op") or one.get("edit")) for one in map(_object, _items(changes)))
    return dict(Counter(kinds))


async def _music_edit(args: _MusicEdit, engine: Engine, told: _Told) -> dict[str, Any]:
    """What ``video_music_edit`` does: the plans of the Music Editor, or one of them applied."""
    revision, project = await engine.project()
    session = engine.session
    on = _timeline_in(project, args.timeline)
    id = str(on.get("id"))
    _sound_clip(on, args.clip)
    job = {"kind": "music_edit", "timeline": id, "clip": args.clip, "length": args.length}
    finished = await engine.video_job(job, revision=revision, progress=told, session=session)
    result = _object(finished.get("result"))
    # The plans are worked out on the snapshot that the job read: they are applied at the
    # revision of the beats that it committed, where it committed them, else at the snapshot's.
    snapshot = result.get("revision", revision)
    at = finished.get("revision") if finished.get("revision") is not None else snapshot
    options = [_object(one) for one in _items(result.get("options"))]
    told_now: dict[str, Any] = {"timeline": id, "clip": args.clip, "length": args.length}
    for key in ("bpm", "meter", "reason"):
        if result.get(key) is not None:
            told_now[key] = result[key]
    listed = [
        {
            "option": number,
            "length": one.get("length"),
            **{key: one[key] for key in ("jumps", "ending") if key in one},
            "edits": _edits_counted(one.get("changes")),
        }
        for number, one in enumerate(options)
    ]
    if args.option is None:
        told_now["options"] = listed
        told_now["note"] = (
            "option applies one, one undo step; the first is the closest of fewest jumps"
            if listed
            else "no room after this clip for the requested length"
            if result.get("reason") == "no_room"
            else "no plan reaches that length"
        )
        return told_now
    if args.option >= len(options):
        raise RegionError(f"there are {len(options)} options, from 0: option {args.option} is none")
    changes = [_object(one) for one in _items(options[args.option].get("changes"))]
    if type(at) is not int or at < 0:
        raise RegionError("the music plan gives no valid project revision")
    done = await engine.apply(changes, revision=at, session=session)
    return {**told_now, **listed[args.option], "revision": done.revision}


# ---------------------------------------------------------------------------------------------
# video_captions
# ---------------------------------------------------------------------------------------------


def _colour(given: str, what: str) -> str:
    """A colour as the engine writes it: ``#rrggbbaa``, lowercase.

    Raises:
        RegionError: It is not ``#rrggbb`` or ``#rrggbbaa``.
    """
    found = _COLOUR.fullmatch(given)
    if found is None:
        raise RegionError(f"{what} is #rrggbb or #rrggbbaa, not {given!r}")
    return f"#{found.group(1).lower()}{(found.group(2) or 'ff').lower()}"


def _subtitle_track(on: Mapping[str, Any], given: str | None) -> dict[str, Any]:
    """The subtitle track that a style is of: the one named, else the one shown, else the only one.

    Raises:
        RegionError: There is none, or none is named among several and none is shown.
    """
    if given is not None:
        return _track_in(on, given, "subtitle")
    tracks = [
        one for one in map(_object, _items(on.get("tracks"))) if one.get("kind") == "subtitle"
    ]
    shown = [one for one in tracks if one.get("enabled", True) is not False]
    if len(shown) == 1:
        return shown[0]
    if len(tracks) == 1:
        return tracks[0]
    if not tracks:
        raise RegionError(
            f"timeline {on.get('id')} has no subtitle track: video_subtitles create makes one"
        )
    raise RegionError("name the subtitle track: the timeline has several")


def _style_of(
    args: _Captions, now: Mapping[str, Any] | None, canvas: tuple[float, float]
) -> dict[str, Any]:
    """The caption style of a subtitle track once what ``args`` gives is put into it, whole.

    Raises:
        RegionError: A colour or the place given is wrong.
    """
    style = _merged(now if now is not None else _CAPTION_STYLE, {})
    style.update(_given(font=args.font, size=args.size, align=args.align, animation=args.animation))
    if args.color is not None:
        style["color"] = _colour(args.color, "color")
    if args.highlight is not None:
        style["highlight"] = _colour(args.highlight, "highlight")
    if args.at is not None:
        x, y = args.at.x / canvas[0], args.at.y / canvas[1]
        if not (0 <= x <= 1 and 0 <= y <= 1):
            raise RegionError(f"at lies outside the {canvas[0]:g} by {canvas[1]:g} frame")
        style.update(x=round(x, 6), y=round(y, 6))
    if args.outline is not None:
        outline = args.outline
        colour = None if outline.color is None else _colour(outline.color, "outline color")
        style["outline"] = (
            {
                **_OUTLINE,
                **_object(style.get("outline")),
                **_given(color=colour, width=outline.width),
            }
            if outline.on
            else None
        )
    if args.background is not None:
        box = args.background
        colour = None if box.color is None else _colour(box.color, "background color")
        given = _given(color=colour, padding=box.padding, radius=box.radius)
        style["background"] = (
            {**_BOX, **_object(style.get("background")), **given} if box.on else None
        )
    return {key: value for key, value in style.items() if value is not None}


async def _captions(args: _Captions, engine: Engine) -> dict[str, Any]:
    """What ``video_captions`` does: a subtitle track's caption style set, taken away, or told."""
    given = any(
        value is not None
        for value in (
            args.font,
            args.size,
            args.color,
            args.highlight,
            args.outline,
            args.background,
            args.at,
            args.align,
            args.animation,
        )
    )
    if args.remove and given:
        raise RegionError("remove makes the subtitles plain again: give it alone")
    revision: int | None = None
    if args.remove or given:

        def build(project: Mapping[str, Any]) -> list[dict[str, Any]]:
            on = _timeline_in(project, args.timeline)
            track = _subtitle_track(on, args.track)
            now = _object(track.get("caption_style")) or None
            canvas = (
                float(_whole(on.get("width"), f"the width of timeline {on.get('id')}")),
                float(_whole(on.get("height"), f"the height of timeline {on.get('id')}")),
            )
            style = None if args.remove else _style_of(args, now, canvas)
            id, track_id = str(on.get("id")), str(track.get("id"))
            return [edits.set_track_ai(id, track_id, caption_style=style)]

        done, project = await grading.applied(engine, build)
        revision = done.revision
    else:
        _, project = await engine.project()
    on = _timeline_in(project, args.timeline)
    track = _subtitle_track(on, args.track)
    cues = [_object(one) for one in _items(track.get("cues"))]
    style = _object(track.get("caption_style")) or None
    told_now: dict[str, Any] = {
        "timeline": on.get("id"),
        "track": track.get("id"),
        "caption_style": style,
        "cues": len(cues),
        "with_words": sum(1 for cue in cues if _items(cue.get("words"))),
    }
    if revision is not None:
        told_now["revision"] = revision
    if style:
        told_now["export"] = "Use burn_subtitles=true to include style and animation in video."
    if style and style.get("animation", "none") != "none" and not told_now["with_words"]:
        told_now["note"] = (
            "no subtitle has its words: they are drawn whole; subtitles made from speech "
            "(video_subtitles create) carry them"
        )
    return told_now


# ---------------------------------------------------------------------------------------------
# video_intellitrack, video_audio_pan
# ---------------------------------------------------------------------------------------------


def _windows(params: Mapping[str, Any]) -> list[dict[str, Any]]:
    return [_object(one) for one in _items(params.get("windows"))]


def _window_of(params: Mapping[str, Any], node: str, given: str | int) -> dict[str, Any]:
    """A window of a corrector, by its id or by its number from 1.

    Raises:
        RegionError: The corrector has no such window.
    """
    windows = _windows(params)
    if isinstance(given, int) or given.isdigit():
        number = int(given)
        if 1 <= number <= len(windows):
            return windows[number - 1]
    else:
        for window in windows:
            if window.get("id") == given:
                return window
    held = ", ".join(f"{at} {one.get('id')}" for at, one in enumerate(windows, 1)) or "none"
    raise RegionError(f"node {node} has no window {given}; its windows are {held}")


def _window_aim(args: _IntelliTrack) -> _Aiming:
    """What finds the corrector of a window: the one named, else the only one that holds it."""

    def aim_of(project: Mapping[str, Any], picture: _Picture) -> _Aim:
        def holds(params: Mapping[str, Any]) -> bool:
            windows = _windows(params)
            if isinstance(args.window, int) or args.window.isdigit():
                return len(windows) >= int(args.window)
            return any(one.get("id") == args.window for one in windows)

        return _aimed(project, picture, args.node, holds, f"window {args.window}", adding=False)

    return aim_of


def _steps(direction: str, frame: int, first: int, last: int) -> int:
    """How many frames a track goes through, the way that it goes in the source from ``frame``."""
    if direction == "forward":
        return max(last - frame, 0)
    if direction == "reverse":
        return max(frame - first, 0)
    if direction == "forward_and_back":
        return max(last - frame, 0) + max(frame - first, 0)
    return 1


async def _intellitrack(args: _IntelliTrack, engine: Engine) -> dict[str, Any]:
    """What ``video_intellitrack`` does: a window's crosshairs set where given, then tracked."""
    if args.components is not None and set(args.components) - set(_COMPONENTS):
        raise RegionError(f"components are {', '.join(_COMPONENTS)}")

    def patches_of(picture: _Picture, aim: _Aim) -> list[dict[str, Any]]:
        picture.source(args.frame)
        window = _window_of(aim.params, aim.node, args.window)
        if args.points is None:
            return []
        points = [picture.shares(point.x, point.y) for point in args.points]
        windows = _windows(aim.params)
        for one in windows:
            if one.get("id") == window.get("id"):
                tracking = _object(one.get("tracking")) or {"mode": "clip", "data": _UNTRACKED}
                one["tracking"] = {**tracking, "crosshairs": points}
        return [{"windows": windows}]

    changed = await _node_set(engine, args, _window_aim(args), patches_of)
    window = _window_of(changed.params, changed.node, args.window)
    source = changed.picture.source(args.frame)
    revision, _ = await engine.project()
    asked: dict[str, Any] = {
        "grade": changed.target,
        "node": changed.node,
        "window": window.get("id"),
        "revision": revision,
        "frame": source,
        "direction": args.direction,
        "tracker": "intelli",
    }
    if args.components is not None:
        # The engine takes the five boxes whole: those not given as at first.
        asked["components"] = {**_COMPONENTS, **args.components}
    tracking: Tracking = await engine.track(asked, session=engine.session)
    started = tracking.started
    first, last = started.get("first"), started.get("last")
    steps = _steps(
        str(started.get("direction", args.direction)),
        source,
        first if type(first) is int else source,
        last if type(last) is int else source,
    )
    seconds = _TRACK_SECONDS[0] + _TRACK_SECONDS[1] * steps
    end, late = await tracking.waited(seconds, stop_seconds=_TRACK_STOP_SECONDS)
    told_now: dict[str, Any] = {
        **changed.told(planes=False),
        "window": window.get("id"),
        "from": {"timeline_frame": args.frame, "frame": source},
        "direction": args.direction,
        "tracker": "intelli",
    }
    if end is None:
        told_now.update(phase="stopped", reason="timeout")
        told_now["note"] = f"it took longer than {seconds:g} s and was stopped"
        return told_now
    told_now.update(
        {
            key: end[key]
            for key in ("phase", "reason", "frames", "lost", "model", "message")
            if end.get(key) is not None
        }
    )
    tracked = _items(end.get("tracked"))
    if len(tracked) == 2:
        told_now["tracked"] = _runs_told([tracked], changed.picture)[0]
    if late:
        told_now["note"] = (
            f"it took longer than {seconds:g} s and was stopped: what it tracked stays"
        )
    elif end.get("reason") == "model":
        told_now["note"] = _model_hint(end)
    return told_now


async def _audio_pan(args: _AudioPan, engine: Engine, told: _Told) -> dict[str, Any]:
    """What ``video_audio_pan`` does: what is at a point followed, written as a track's pan."""
    if args.range.to <= args.range.start:
        raise RegionError(f"range [{args.range.start}, {args.range.to}) holds no frame")
    _, project = await engine.project()
    on = _timeline_in(project, args.timeline)
    id = str(on.get("id"))
    _track_in(on, args.track, "audio")
    width = float(_whole(on.get("width"), f"the width of timeline {id}"))
    height = float(_whole(on.get("height"), f"the height of timeline {id}"))
    x, y = args.point.x / width, args.point.y / height
    if not (0 <= x <= 1 and 0 <= y <= 1):
        raise RegionError(f"point lies outside the {width:g} by {height:g} frame of timeline {id}")
    point = [round(x, 6), round(y, 6)]
    job = {
        "kind": "audio_pan",
        "timeline": id,
        "track": args.track,
        "from": args.range.start,
        "to": args.range.to,
        "axis": "x",
        "point": point,
    }
    ended = await _job(engine, job, told)
    told_now: dict[str, Any] = {
        "timeline": id,
        "track": args.track,
        "from": args.range.start,
        "to": args.range.to,
        "point_shares": point,
        "point_pixels": [args.point.x, args.point.y],
        **{key: ended[key] for key in ("job", "revision", "points", "model") if key in ended},
        "note": "pan.x follows the point across the frame, -1 left to 1 right",
    }
    lost = ended.get("lost")
    if lost:
        # The frames where the point was lost, which keep the last pan.
        told_now["lost"] = lost
    return told_now


# ---------------------------------------------------------------------------------------------
# The tools
# ---------------------------------------------------------------------------------------------


async def _done(args: _Region, engine: Engine, told: _Told) -> dict[str, Any]:
    """Do what a tool of regions, sound or captions asks, and give its receipt."""
    if isinstance(args, _MagicMask):
        return await _magic_mask(args, engine, told)
    if isinstance(args, _Depth):
        return await _depth(args, engine, told)
    if isinstance(args, _Relight):
        return await _relight(args, engine, told)
    if isinstance(args, _Removal):
        return await _remove_object(args, engine, told)
    if isinstance(args, _FaceRefine):
        return await _face_refine(args, engine, told)
    if isinstance(args, _SoundAi):
        return await _sound_ai(args, engine)
    if isinstance(args, _DialogueMatch):
        return await _dialogue_match(args, engine)
    if isinstance(args, _AutoMix):
        return await _auto_mix(args, engine, told)
    if isinstance(args, _MusicEdit):
        return await _music_edit(args, engine, told)
    if isinstance(args, _Captions):
        return await _captions(args, engine)
    if isinstance(args, _IntelliTrack):
        return await _intellitrack(args, engine)
    assert isinstance(args, _AudioPan)
    return await _audio_pan(args, engine, told)


def tools_of(videos: "Videos") -> list[Tool[Any, str]]:
    """The tools of the region, sound, caption and pan features of video AI.

    They are given beside the tools of the other pages (:func:`clavilux.video.tools_of`), and
    reach the project as those do: through the engine connections of ``videos``, the studio
    project asked of the session's rules first.
    """

    async def execute(args: _Region, run: ToolRun, tool: str) -> str:
        try:
            editor = await videos.editor(run, tool, args.project)
            told = _told_of(videos, run, editor.directory)
            async with editor.lock:
                return receipt(await _done(args, editor.engine, told))
        except _FAILURES as error:
            raise _failing(error) from None

    def tool(
        name: str, parameters: type[_Region], description: str, *, long: bool = False
    ) -> Tool[Any, str]:
        async def called(args: _Region, run: ToolRun) -> str:
            said = await execute(args, run, name)
            directory = await asyncio.to_thread((run.cwd / args.project).resolve)
            if reports := videos.migrations(directory):
                result = json.loads(said)
                result["migrations"] = reports
                return json.dumps(result, ensure_ascii=False)
            return said

        return Tool(
            name=name,
            parameters=parameters,
            description=description,
            execute=called,
            effect="write",
            target=lambda args, run: args.project,
            timeout_seconds=_LONG_SECONDS if long else 30,
        )

    return [
        tool("video_magic_mask", _MagicMask, _MAGIC_MASK, long=True),
        tool("video_depth", _Depth, _DEPTH, long=True),
        tool("video_relight", _Relight, _RELIGHT_TOLD, long=True),
        tool("video_remove_object", _Removal, _REMOVE_OBJECT, long=True),
        tool("video_face_refine", _FaceRefine, _FACE_REFINE, long=True),
        tool("video_sound_ai", _SoundAi, _SOUND_AI),
        tool("video_dialogue_match", _DialogueMatch, _DIALOGUE_MATCH, long=True),
        tool("video_auto_mix", _AutoMix, _AUTO_MIX, long=True),
        tool("video_music_edit", _MusicEdit, _MUSIC_EDIT, long=True),
        tool("video_captions", _Captions, _CAPTIONS),
        tool("video_intellitrack", _IntelliTrack, _INTELLITRACK, long=True),
        tool("video_audio_pan", _AudioPan, _AUDIO_PAN, long=True),
    ]


_PLACES = "output px of the clip as video_look clip alone shows it"
"""Where a place on a clip's picture is, as the descriptions say it."""

_MAGIC_MASK = (
    "Magic Mask of a node of a clip's grade (Color page): objects picked by clicks and tracked "
    "through the clip by a model; the node then corrects within their matte (video_grade_set). "
    "objects: clicks added to each object by id (a new object where none or unknown), each {x, y, "
    f"add (false subtracts), frame?}} in {_PLACES}, at timeline frame frame. remove: objects by "
    "id; clear: the whole mask. quality faster|better, refine -1-1 (Smart Refine, better), "
    "invert, finesse, parts (Person mode: face, hair, torso, clothing_top, clothing_bottom, "
    "arms, shoes, legs, hat; [] whole objects). One undo step. track forward|reverse|both|"
    "one_forward|one_reverse|frame from frame (a job). node: default the one with a mask, else "
    "a new one."
)

_DEPTH = (
    "Depth Map, the effect of a node of a clip's grade: how far each pixel is, made the node's "
    "key (near white). quality faster|better, preview (the node shows the map; on at first), "
    "invert, far and near 0-1 (near above far), gamma 0.1-10, isolate {target, tolerance, "
    "softness 0-1; on false takes it away}, post_filter 0-100, contract -100-100, blur 0-100, "
    "blanking entire|automatic|automatic_crop|manual, crop [left, right, top, bottom] 0-0.5. "
    "remove takes it away. One undo step. analyze (default) makes the depth now, of range or the "
    "clip (a job). node: default the one with a Depth Map, else a new one."
)

_RELIGHT_TOLD = (
    "Relight, the effect of a node of a clip's grade: a light on the surfaces that a model finds, "
    "made the node's key, so that its corrections light the picture. quality, surface "
    "internal|depth, output_surface_map, light directional|point|spot, preview "
    "(initially on, shows a grey map instead of corrections; set false to light the picture), "
    "diffuse_brightness 0-2, brightness 0-4, contrast 0-2, diffuse_softness, falloff, reach, "
    "glossiness, specularity, shadow_softness, edge_softness 0-1, beam_angle 1-170, azimuth "
    f"-180-180, elevation -90-90 (degrees), position and target {{x, y}} ({_PLACES}), distance "
    "(of the light before the picture, in its widths), follows_tracker. remove. One undo step. "
    "analyze (default) makes the surfaces now (a job). node as video_depth's."
)

_REMOVE_OBJECT = (
    "Object Removal, the effect of a node of a clip's grade: what the node's key covers (its "
    "windows, qualifier or Magic Mask: video_magic_mask first) taken out and filled from the "
    "frames about it. assume_no_motion, scene background|boundary|object, grow 0-64 px, search "
    "1-120 frames, blend linear|adaptive, clean_plate gray|internal|external (plate_frame: a "
    "timeline frame), show_mask. remove. One undo step. analyze (default): Scene Analysis now (a "
    "job); unfilled frames show grey. node: default the one with an Object Removal, else the one "
    "with a Magic Mask."
)

_FACE_REFINE = (
    "Face Refinement, the effect of a node of a clip's grade; only when the user asks. detect: "
    "the faces at timeline frame frame, boxes in output px. set: face (its number in detect) or "
    f"point {{x, y}} ({_PLACES}) picks one at frame; strength, interpolate, show_overlay, skin "
    "{source internal|input_alpha|none, shadow, tint, temperature [low, high], limit_to_face, "
    "region_size, region_softness, flat_only, exclude_mouth, denoise, refine, show_mask}; groups "
    "by name, 0-1: texture {amount, scale, smoothing, detail_size, detail}, color {lift, gamma, "
    "gain, saturation: -1-1}, side_lighting {amount, angle -1-1, softness}, eye_shadow {upper, "
    "lower}, eyes {sharpening, brightening, light, eyebags}, lips {hue_shift, saturation, "
    "gamma}, teeth {whitening, gamma}, blush, forehead, cheeks, chin {hue, saturation}. remove. "
    "One undo step. track: a direction from frame (a job)."
)

_SOUND_AI = (
    "Sound by models of clips of sound, or of a track of sound (its Track FX, for every clip that "
    "sets none): voice_isolation {on, amount 0-100, strong}, dialogue_leveler {on, preset "
    "allow_wider_dynamics|more_lift|lift_soft|optimize_moderate, reduce_loud, lift_soft, "
    "background_reduction, output_gain_db 0-6}, dialogue_separator {on, voice_db, "
    "background_db, ambience_db: -60 (off) to 12}, music_remixer {on, vocals, drums, bass, "
    "other: {gain_db -60-12, mute}}, each put into what is set; remove takes items away. One "
    "undo step; the engine then makes the stems itself. Nothing given tells what is set."
)

_DIALOGUE_MATCH = (
    "AI Dialogue Matcher: capture what the dialogue of the clip reference sounds like (loudness, "
    "spectrum, room), then match clips to it: each clip's gain and equaliser, and where it is "
    "drier its Dialogue Separator's ambience. Clips of sound. One undo step."
)

_AUTO_MIX = (
    "AI Audio Assistant (Auto Mix) of a timeline: each track of sound given its category "
    "(dialogue, music, effects, other) by its clips' sound unless set, and its colour; dialogue "
    "levelled and cleaned, music ducked under it, the main bus set to standard ebu_r128 (-23 "
    "LUFS), atsc_a85 (-24) or streaming (-14) with a limiter. categories sets the Track Category "
    "of tracks first in a separate undo step. The job itself is one step."
)

_MUSIC_EDIT = (
    "AI Music Editor: make a clip of music length timeline frames long by jumps between bars "
    "alike, its ending kept. Lists up to four options (their length and edits); option applies "
    "one. Beat analysis, when needed, is a separate undo step."
)

_CAPTIONS = (
    "Style and word animation need burn_subtitles=true in video_render or a queue job. "
    "The caption style of a subtitle track (AI Animated Subtitles): font, size (the letters' "
    "height as a share of the frame's, 0.01-0.3), color and highlight (the word being said; "
    "#rrggbb or #rrggbbaa), outline {color, width 0-0.5 of size; on false: none}, background "
    "{color, padding, radius 0-2; on false: none}, at {x, y} (the middle of the lines, output "
    "px), align left|center|right, animation none|word_highlight|pop|karaoke|word_by_word. Words "
    "are animated on subtitles made from speech (video_subtitles create). remove: plain "
    "subtitles. One undo step; nothing given tells the style."
)

_INTELLITRACK = (
    "IntelliTrack a Power Window of a node of a clip's grade (the Tracker palette): its "
    "crosshairs followed by a model of points from timeline frame frame, direction forward|"
    "reverse|forward_and_back|one_forward|one_reverse, and the window with them. points: "
    f"crosshairs set first, {{x, y}} in {_PLACES} at frame (default the window's). components "
    "{pan, tilt, zoom, rotate, perspective}. Setting points takes a separate undo step."
)

_AUDIO_PAN = (
    "Audio Panning to Video (Fairlight): follow what is at point (output px of the timeline's "
    "frame at range.from) through range [from, to) by IntelliTrack, and write its place across "
    "the frame as the pan of a track of sound (pan.x, -1 left to 1 right). A job; one undo step."
)
