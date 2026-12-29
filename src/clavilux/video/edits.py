"""Edits and operations of a project of the engine, written as the engine reads them.

**Edits** are what an editor does to a timeline, named as DaVinci Resolve names them: insert,
overwrite, replace, place on top, append, ripple delete, blade, the four trims, transitions,
speed, speed points and subtitles. The engine works an edit out into operations at the moment it
is applied, by its own rules: which tracks a ripple moves, what is locked, how far a trim may
go. None of those rules is worked out here; ``engine/crates/model/src/edit`` of the repository
has them, and ``engine/PROTOCOL.md`` says them. A function here only writes the object of JSON
that ``transaction.apply`` takes for one edit, ``{"edit": "ripple_delete", ...}``, so that what
is sent has the form that the engine reads.

**Operations** are the changes that the history of the project is made of; most are written by
the engine as it works edits out, and a client writes few of them itself: a timeline or a bin
added, the settings of a timeline, a track, a clip or media set; the markers of a timeline or
of a clip; and the photos of the Photo page, their versions and their albums (schema 6). Those
are here too, as ``{"op": "set_clip", ...}``.

**Values.** Times in media are :class:`Time`, ticks of the scale of the duration of the media.
Times on a timeline are whole frames. A field that the engine may be given as ``null`` and may
also be left out, such as the track of an insert, is left out where it is :data:`LEFT_OUT`.

An object written here may be given to :meth:`clavilux.video.engine.Engine.apply` beside others,
as one transaction.
"""

import copy
import enum
import itertools
from collections.abc import Iterable, Mapping, Sequence
from fractions import Fraction
from typing import Annotated, Any, Final, Literal, cast

from pydantic import (
    Field,
    SerializerFunctionWrapHandler,
    field_validator,
    model_serializer,
    model_validator,
)

from clavilux.data import Data

__all__ = [
    "FIRST_VERSION",
    "GRADE_LAYER",
    "LEFT_OUT",
    "MARKER_COLORS",
    "PHOTO_LABELS",
    "PRESET_FULL",
    "Alignment",
    "AttributeItem",
    "AudioParamName",
    "Background",
    "ChainOf",
    "ColorSource",
    "Composite",
    "Crop",
    "CrossfadeLevel",
    "CueItem",
    "CueWord",
    "Edge",
    "FusionKind",
    "Key",
    "KeyInterp",
    "Keys",
    "LaneThen",
    "MarkerColor",
    "MediaSource",
    "NestedSource",
    "PhotoFlag",
    "PhotoLabel",
    "Rate",
    "Retime",
    "Shadow",
    "SignedSpeed",
    "Source",
    "Span",
    "Speed",
    "SpeedPoint",
    "Stroke",
    "Timecode",
    "TitleSource",
    "TitleStyle",
    "TrackCategory",
    "TrackKind",
    "Transform",
    "TransitionKind",
    "add_album",
    "add_bin",
    "add_bus",
    "add_cue",
    "add_fusion_node",
    "add_insert",
    "add_layer",
    "add_marker",
    "add_photos",
    "add_smart_bin",
    "add_speed_point",
    "add_timeline",
    "add_track",
    "add_track_group",
    "add_transition",
    "add_vca",
    "add_version",
    "adjust_layer",
    "append",
    "apply_photo_preset",
    "blade",
    "choose_version",
    "clear_lanes",
    "clear_speed_point",
    "clip_gain_keys",
    "clip_gain_range",
    "close_gap",
    "connect_fusion",
    "copy_effects",
    "cues_from",
    "disconnect_fusion",
    "fade_to_playhead",
    "first_composition",
    "freeze_frame",
    "fusion_link",
    "fusion_node",
    "hour_timecode",
    "insert",
    "insert_move",
    "lane_draw",
    "lane_points",
    "lane_range",
    "layer_grade",
    "layer_mask",
    "lift",
    "liquify_layer",
    "location",
    "marker",
    "move",
    "move_album",
    "move_insert",
    "move_layer",
    "move_photos",
    "move_track",
    "new_look",
    "new_photo",
    "nudge_clip_gain",
    "of_color",
    "of_media",
    "of_nested",
    "of_title",
    "overwrite",
    "paste_attributes",
    "paste_photo_settings",
    "photo_grade",
    "photo_lens",
    "photo_settings",
    "pixel_layer",
    "place_on_top",
    "preset_look",
    "put_photos",
    "remove_album",
    "remove_attributes",
    "remove_bin",
    "remove_bus",
    "remove_cue",
    "remove_fusion_node",
    "remove_layer",
    "remove_marker",
    "remove_media",
    "remove_photos",
    "remove_smart_bin",
    "remove_timeline",
    "remove_track",
    "remove_track_group",
    "remove_transition",
    "remove_vca",
    "remove_version",
    "rename_version",
    "replace",
    "reset_photo_settings",
    "reset_speed",
    "reverse_segment",
    "ripple_delete",
    "ripple_delete_range",
    "ripple_overwrite",
    "roll",
    "set_album",
    "set_bin",
    "set_bus",
    "set_clip",
    "set_clip_ai",
    "set_clip_keys",
    "set_cue",
    "set_fusion",
    "set_fusion_keys",
    "set_fusion_node",
    "set_insert",
    "set_lane",
    "set_layer",
    "set_marker",
    "set_markers",
    "set_media",
    "set_media_ai",
    "set_person",
    "set_photo_effects",
    "set_photo_frame",
    "set_photo_lens",
    "set_photo_preset_amount",
    "set_photo_raw",
    "set_photo_selection",
    "set_photos",
    "set_project_ai",
    "set_retime",
    "set_segment_speed",
    "set_smart_bin",
    "set_speaker",
    "set_speed",
    "set_speed_points",
    "set_stabilize",
    "set_stabilize_settings",
    "set_timeline",
    "set_timeline_audio",
    "set_track",
    "set_track_ai",
    "set_track_audio",
    "set_track_group",
    "set_transition",
    "set_vca",
    "set_version",
    "slide",
    "slip",
    "smart_insert",
    "smooth_layer",
    "splice_clip_keys",
    "splice_fusion_keys",
    "switch_angle",
    "take_photos",
    "taken",
    "track",
    "trim",
    "untangled",
    "whole_frame",
    "without_photo_node",
]

TrackKind = Literal["video", "audio", "subtitle"]
"""What a track holds: picture, sound or subtitles."""

CrossfadeLevel = Literal[-3, 0, 3]
"""The level of a side of a crossfade in dB: -3 (``t^1.5``), 0 (linear) or +3 (equal power)."""

AudioParamName = Literal["gain_db", "pan"]
"""A setting of the sound of a clip that has keyframes: its volume or its pan."""

KeyInterp = Literal["linear", "ease_in", "ease_out"]
"""How the value goes from a keyframe of the sound of a clip to the next."""

AttributeItem = Literal["volume", "plugins", "equalizer"]
"""What Paste Attributes and Remove Attributes take of the sound of a clip."""

ChainOf = dict[str, str]
"""A chain of inserts, as ``of`` names it: ``{"track": id}``, ``{"bus": id}`` or
``{"clip": id}``; or what a lane is of: ``{"track": id}``, ``{"bus": id}`` or ``{"vca": id}``."""

LaneThen = Literal["keep", "reset", "hold"]
"""What a setting is left at once its lanes are cleared."""

TransitionKind = Literal["dissolve", "dip_black", "dip_white", "crossfade", "smooth_cut"]
"""How one clip gives way to another: ``dissolve``, ``dip_black``, ``dip_white`` and
``smooth_cut`` (a Smooth Cut, whose in-betweens optical flow or Speed Warp makes) on tracks of
picture, ``crossfade`` on tracks of sound."""

TrackCategory = Literal["dialogue", "music", "effects", "other"]
"""The Track Category of a track of sound, which the AI Audio Assistant reads before the classes
of its clips."""

Alignment = Literal["start", "center", "end"]
"""Where a transition lies about its cut."""

Edge = Literal["in", "out"]
"""An edge of a clip: its start or its end."""

MarkerColor = Literal[
    "blue", "cyan", "green", "yellow", "red", "pink", "purple", "fuchsia", "rose", "lavender",
    "sky", "mint", "lemon", "sand", "cocoa", "cream",
]  # fmt: skip
"""The colour of a marker: one of the sixteen of DaVinci Resolve's markers."""

MARKER_COLORS: Final[tuple[MarkerColor, ...]] = (
    "blue", "cyan", "green", "yellow", "red", "pink", "purple", "fuchsia", "rose", "lavender",
    "sky", "mint", "lemon", "sand", "cocoa", "cream",
)  # fmt: skip
"""The colours of a marker, in the order of DaVinci Resolve's menu, as the engine lists them."""

FusionKind = Literal[
    "media_in", "media_out", "merge", "transform", "background", "rectangle", "ellipse",
    "polygon", "magic_mask", "depth_map", "relight", "object_removal", "blur", "mosaic",
    "delta_keyer", "tracker", "planar_tracker", "text_plus",
]  # fmt: skip
"""A kind of node of a composition, the graph of the Fusion page that makes a clip's picture."""


class _LeftOut(enum.Enum):
    LEFT_OUT = "left out"


LEFT_OUT: Final = _LeftOut.LEFT_OUT
"""A field that is not written at all, as distinct from one written as ``null``. The track of an
edit that is left out is the first track of its kind, and one that is ``None`` is not used; a
setting of an operation that is left out stays as it is."""

_Kept = Literal[_LeftOut.LEFT_OUT]


class Time(Data):
    """A place in media: ``ticks`` of ``1 / scale`` of a second, in the scale of its duration.

    Attributes:
        ticks: How many ticks.
        scale: How many ticks make a second.
    """

    ticks: int
    scale: int = Field(gt=0)

    @classmethod
    def at(cls, us: int, scale: int) -> "Time":
        """The place ``us`` microseconds in, in ticks of ``scale``, rounded down."""
        return cls(ticks=us * scale // 1_000_000, scale=scale)


class Rate(Data):
    """A rate of frames: ``num / den`` frames a second, as ``30000/1001``.

    Attributes:
        num: The frames.
        den: The seconds that they take.
    """

    num: int = Field(gt=0)
    den: int = Field(gt=0)


class Timecode(Data):
    """The number of a frame from ``00:00:00:00``, and whether it is written dropping frames.

    The number counts frames at the rate of the timeline or of the media that it is of; a second
    of timecode has that rate rounded to a whole number of frames (30 at 29.97). Only 29.97
    frames a second and its whole multiples drop frames (``01:00:00;00``); the engine refuses
    ``drop_frame`` at any other rate, and a number that is not within the day.

    Attributes:
        frame: The number of the frame.
        drop_frame: Whether it is written dropping frames.
    """

    frame: int = Field(ge=0)
    drop_frame: bool = False


def hour_timecode(rate: Rate) -> Timecode:
    """``01:00:00:00`` at ``rate``, without drop-frame: where a new timeline starts.

    As one of DaVinci Resolve starts, and as the engine counts it (``Timecode::hour``): 3600
    seconds of the rate rounded to a whole number of frames.
    """
    return Timecode(frame=max(1, (rate.num + rate.den // 2) // rate.den) * 3600)


class Speed(Data):
    """How fast a clip plays its source: ``num / den`` times as fast as it was recorded.

    Attributes:
        num: The numerator.
        den: The denominator.
    """

    num: int = Field(gt=0)
    den: int = Field(gt=0)

    @classmethod
    def of(cls, speed: Fraction | int) -> "Speed":
        """The speed of a fraction, as ``Fraction(1, 2)`` for half the speed."""
        speed = Fraction(speed)
        return cls(num=speed.numerator, den=speed.denominator)


class SignedSpeed(Data):
    """How fast a segment of a clip with speed points plays its source, and which way.

    ``num / den`` times as fast as it was recorded: above 0 forward, below 0 backward, and
    ``0/1`` not at all, which is a freeze. The engine takes a speed that plays from 1/100 to 100
    either way.

    Attributes:
        num: The numerator, which has the sign.
        den: The denominator.
    """

    num: int
    den: int = Field(gt=0)

    @classmethod
    def of(cls, speed: Fraction | int) -> "SignedSpeed":
        """The speed of a fraction, as ``Fraction(-1, 2)`` for half the speed, backward."""
        speed = Fraction(speed)
        return cls(num=speed.numerator, den=speed.denominator)


class SpeedPoint(Data):
    """A speed point of a clip: where a segment of it begins, and how fast the segment plays.

    Attributes:
        frame: The frame of the clip that the segment begins at, counted from the first frame
            of the clip, 0.
        speed: How fast the segment plays, to the next speed point or to the end of the clip.
    """

    frame: int = Field(ge=0)
    speed: SignedSpeed = SignedSpeed(num=1, den=1)


class Retime(Data):
    """The speed points of a clip whose speed changes on the way (Retime Controls).

    They are in the order of their frames, the first at frame 0, each at a later frame than the
    one before it and before the end of the clip, 1024 at the most; the engine refuses any
    others. The segments are one path through the source: each goes on from where the one
    before it stopped.
    """

    points: list[SpeedPoint] = Field(min_length=1, max_length=1024)


class Key(Data):
    """A keyframe of a setting of a clip's picture.

    Attributes:
        frame: The frame of the clip's media whose picture it is at, numbered at the media's
            own rate from 0; of a title, a colour or a still, the frame of the clip from its
            first, 0. The keys of the clip's grade count the same frames.
        value: What the setting is there.
        interp: How it goes on to the next key: ``"linear"``, ``"hold"``, or
            ``{"bezier": {"out": [t, dv], "in": [t, dv]}}``.
    """

    frame: int
    value: float
    interp: Literal["linear", "hold"] | dict[str, Any] = "linear"


class Keys(Data):
    """A setting with keyframes, in the order of their frames, one at least."""

    keys: list[Key]


_Size = Annotated[int, Field(ge=1)] | Annotated[float, Field(ge=1, allow_inf_nan=False)] | Keys
"""The size of a title: a number from 1 on, kept whole where it is given whole so that it is
written as the engine writes it, or keys."""

_COLOR = r"^#[0-9a-f]{8}$"
"""A colour as the engine writes it, ``#rrggbbaa``: alpha last, in lower case."""


class _Sparse(Data):
    """Data whose settings that it is without are left out where it is written.

    So does the engine write a title: it leaves out the parts of a style that the title has not,
    and the settings that a span does not change; a title without them is written as it was
    before there were any.
    """

    @model_serializer(mode="wrap")
    def _without_what_it_has_not(self, handler: SerializerFunctionWrapHandler) -> dict[str, Any]:
        written = cast("dict[str, Any]", handler(self))
        return {key: value for key, value in written.items() if value is not None}


def _within(param: float | Keys, low: float, high: float, what: str) -> float | Keys:
    """A setting of a part of a title, a number or keys, each of whose values is in its range."""
    values = [key.value for key in param.keys] if isinstance(param, Keys) else [param]
    if any(not low <= value <= high for value in values):
        raise ValueError(f"{what} is {low:g} to {high:g}")
    return param


class Stroke(_Sparse):
    """An outline drawn about the letters of a title.

    Attributes:
        color: Its colour, as ``#rrggbbaa``: black in a new one.
        width: How wide it is, in pixels of the timeline: from 0 to 256, or :class:`Keys`.
    """

    color: str = Field(default="#000000ff", pattern=_COLOR)
    width: float | Keys = 4

    @field_validator("width")
    @classmethod
    def _width_within(cls, width: float | Keys) -> float | Keys:
        return _within(width, 0, 256, "the width of a stroke")


class Shadow(_Sparse):
    """A shadow of the letters of a title, drawn under them.

    Attributes:
        color: Its colour, as ``#rrggbbaa``: black at half its opacity in a new one.
        x: How far it is moved right of the letters, in pixels of the timeline: from -1024 to
            1024, or :class:`Keys`.
        y: How far it is moved down, likewise.
        blur: How far it is blurred, in pixels: from 0 to 256, or :class:`Keys`.
    """

    color: str = Field(default="#00000080", pattern=_COLOR)
    x: float | Keys = 4
    y: float | Keys = 4
    blur: float | Keys = 4

    @field_validator("x", "y")
    @classmethod
    def _offset_within(cls, offset: float | Keys) -> float | Keys:
        return _within(offset, -1024, 1024, "the offset of a shadow")

    @field_validator("blur")
    @classmethod
    def _blur_within(cls, blur: float | Keys) -> float | Keys:
        return _within(blur, 0, 256, "the blur of a shadow")


class Background(_Sparse):
    """A box drawn under the text of a title.

    Attributes:
        color: Its colour, as ``#rrggbbaa``: black at 60% of its opacity in a new one.
        padding: How far it reaches beyond the text on every side, in pixels of the timeline:
            from 0 to 1024, or :class:`Keys`.
        radius: How round its corners are, in pixels: from 0 to 512, or :class:`Keys`.
    """

    color: str = Field(default="#00000099", pattern=_COLOR)
    padding: float | Keys = 16
    radius: float | Keys = 8

    @field_validator("padding")
    @classmethod
    def _padding_within(cls, padding: float | Keys) -> float | Keys:
        return _within(padding, 0, 1024, "the padding of a background")

    @field_validator("radius")
    @classmethod
    def _radius_within(cls, radius: float | Keys) -> float | Keys:
        return _within(radius, 0, 512, "the radius of a background")


class Span(_Sparse):
    """A run of the text of a title that is drawn its own way.

    Its characters are counted from 0 by Unicode scalars, as a ``str`` of Python counts them. It
    is given with its ``from`` by :meth:`pydantic.BaseModel.model_validate`.

    Attributes:
        from_: Its first character.
        to: The character after its last.
        color: The colour of its letters, as ``#rrggbbaa``, in place of the title's.
        scale: How much larger its letters are than the title's: from 0.1 to 10.
        bold: Whether its letters are bold.
        italic: Whether they lean.
        font: The family of its font, in place of the title's.
    """

    from_: int = Field(alias="from", ge=0)
    to: int
    color: str | None = Field(default=None, pattern=_COLOR)
    scale: float | None = Field(default=None, ge=0.1, le=10, allow_inf_nan=False)
    bold: bool | None = None
    italic: bool | None = None
    font: str | None = None

    @model_validator(mode="after")
    def _not_empty(self) -> "Span":
        if self.to <= self.from_:
            raise ValueError("a span ends after it begins")
        return self


class TitleStyle(_Sparse):
    """How the text of a title is drawn.

    Its size and the place of its anchor are each a number, or :class:`Keys`, as the settings
    of a :class:`Transform` are; its font, its colour and its alignment are as they are given
    on every frame. It may also have a stroke, a shadow and a background, each given whole, and
    spans; a title without them is written as it was before them.

    Attributes:
        font: The family of the font, or empty for the one that the engine chooses.
        size: The height of its letters in pixels of the timeline: from 1 to 4096, which need
            not be a whole number.
        color: The colour of its letters, as ``#rrggbbaa``.
        x: Where its anchor is across the picture: 0 at the left edge, 1 at the right.
        y: Where its anchor is down the picture: 0 at the top edge, 1 at the bottom.
        align: Which side of the text the anchor is on.
        stroke: An outline about its letters, or none.
        shadow: A shadow of its letters, or none.
        background: A box under its text, or none.
        spans: Runs of its text drawn their own way, in the order of the text, none over
            another, 256 at the most; none is written as none.
    """

    font: str = ""
    size: _Size = 72
    color: str = Field(default="#ffffffff", pattern=r"^#[0-9a-f]{8}$")
    x: float | Keys = 0.5
    y: float | Keys = 0.5
    align: Literal["left", "center", "right"] = "center"
    stroke: Stroke | None = None
    shadow: Shadow | None = None
    background: Background | None = None
    spans: list[Span] | None = Field(default=None, max_length=256)

    @field_validator("size")
    @classmethod
    def _size_as_the_engine_keeps_it(cls, size: float | Keys) -> float | Keys:
        if isinstance(size, Keys):
            # The engine holds each key of a size to what a size may be.
            if any(not key.value >= 1 for key in size.keys):
                raise ValueError("each key of the size of a title is 1 at the least")
            return size
        # The engine writes a whole size with no keys without a fraction, as it did before a
        # size took keys: so is it written here, whichever way it was given.
        return int(size) if float(size).is_integer() else size

    @field_validator("spans")
    @classmethod
    def _spans_in_order(cls, spans: list[Span] | None) -> list[Span] | None:
        if not spans:
            return None
        if any(after.from_ < before.to for before, after in itertools.pairwise(spans)):
            raise ValueError("spans are in the order of the text, none over another")
        return spans


class Transform(Data):
    """Where the picture of a clip is put on the picture of its timeline.

    Each setting is a number, or :class:`Keys`.

    Attributes:
        x: How far it is moved right, as a share of the width of the timeline.
        y: How far it is moved down, as a share of the height.
        scale: How much larger it is made, about its middle.
        rotation: How far it is turned clockwise, in degrees.
        opacity: How opaque it is: from 0, not seen, to 1.
    """

    x: float | Keys = 0.0
    y: float | Keys = 0.0
    scale: float | Keys = 1.0
    rotation: float | Keys = 0.0
    opacity: float | Keys = 1.0


class Crop(Data):
    """How much of the picture of a clip is cut away at each side.

    Each setting is a number from 0 to 1, or :class:`Keys`.

    Attributes:
        left: The share of the width of the picture cut away at the left.
        right: The share of the width cut away at the right.
        top: The share of the height cut away at the top.
        bottom: The share of the height cut away at the bottom.
        softness: The share of the height over which each cut edge fades.
    """

    left: float | Keys = 0.0
    right: float | Keys = 0.0
    top: float | Keys = 0.0
    bottom: float | Keys = 0.0
    softness: float | Keys = 0.0


Composite = Literal[
    "normal", "add", "color", "color_burn", "color_dodge", "darken", "darker_color",
    "difference", "divide", "exclusion", "hard_mix", "hardlight", "hue", "lighten",
    "lighter_color", "linear_burn", "linear_dodge", "linear_light", "luminosity", "multiply",
    "overlay", "pin_light", "saturation", "screen", "softlight", "subtract", "vivid_light",
]  # fmt: skip
"""How the picture of a clip is laid over the tracks below it: DaVinci's composite modes."""

RetimeProcess = Literal["nearest", "frame_blend", "optical_flow"]
"""What a clip shows at a frame whose place in its source lies between two pictures of its media:
DaVinci's Retime Process. ``nearest`` is the one picture that the place is in, which a clip
shows where it says nothing; ``frame_blend`` mixes that picture with the one after it by how far
between them the place lies; ``optical_flow`` moves each of the two along the motion between them
to where it would be at the place before it mixes them so, and shows what moves once, not twice.
Frame Blend and Optical Flow show two pictures at the same frames, and one where Nearest does."""


class MediaSource(Data):
    """Media that an edit puts on a timeline.

    From ``from_`` to ``to``, ``to`` not included: from its mark in, or its start, to its mark
    out, or its end, where they are not given; or for ``length`` frames from ``from_``. A mark out
    is where the range marked ends, the start of the frame after its Out frame, so that the Out
    frame is in it, as DaVinci Resolve's Out point is the last frame of the range.

    Attributes:
        media: The media.
        from_: Where in it the clip begins.
        to: Where in it the clip ends: the start of the frame after its last.
        length: How many frames the clip lasts, if not as far as ``to``.
    """

    kind: Literal["media"] = "media"
    media: str
    from_: Time | None = Field(default=None, alias="from")
    to: Time | None = None
    length: int | None = None


class TitleSource(Data):
    """A title that an edit puts on a track of picture.

    Attributes:
        text: What it says.
        style: How it is drawn.
        length: How many frames it lasts.
    """

    kind: Literal["title"] = "title"
    text: str
    style: TitleStyle = TitleStyle()
    length: int

    @model_validator(mode="after")
    def _spans_within_the_text(self) -> "TitleSource":
        # The engine refuses a span past the end of the text (``out_of_range``, ``spans``).
        spans = self.style.spans
        if spans and spans[-1].to > len(self.text):
            raise ValueError("a span of a title goes past the end of its text")
        return self


class ColorSource(Data):
    """A colour that an edit puts on a track of picture, filling it.

    Attributes:
        color: The colour, as ``#rrggbbaa``.
        length: How many frames it lasts.
    """

    kind: Literal["color"] = "color"
    color: str = Field(pattern=r"^#[0-9a-f]{8}$")
    length: int


Source = MediaSource | TitleSource | ColorSource
"""What an edit puts on a timeline."""


class NestedSource(Data):
    """A track of another timeline of the project, which a clip is cut from.

    It is the ``source`` of a clip as the project keeps it (``PROTOCOL.md``, a stored
    ``source`` of the kind ``nested``), and no source of an edit command: a clip is given it
    by ``insert_clip``, or by :func:`set_clip` where it is cut from that timeline already. The
    track is of the kind of the track of the clip, and that timeline does not show the timeline
    of the clip, itself or through others.

    Attributes:
        timeline: The other timeline.
        track: The track of it: one angle, where the tracks of that timeline are the angles.
        in_: Where in that timeline the clip begins, from its first frame.
    """

    kind: Literal["nested"] = "nested"
    timeline: str
    track: str
    in_: Time = Field(alias="in")


class CueWord(Data):
    """A word of a subtitle made from a transcript, which a styled track shows as it is said.

    It is the characters ``from_`` to ``to`` of the text of the subtitle, counted from 0 by
    Unicode scalars as a ``str`` of Python counts them, said from frame ``at`` after the first of
    the subtitle for ``length`` frames. The words of a subtitle are in order, none over another,
    and within its text and its frames; the engine refuses any others. It is given with its
    ``from`` by :meth:`pydantic.BaseModel.model_validate`, or by :meth:`of`.

    Attributes:
        from_: Its first character.
        to: The character after its last.
        at: The frame of the subtitle that it is said from.
        length: How many frames it is said for.
    """

    from_: int = Field(alias="from", ge=0)
    to: int = Field(ge=0)
    at: int = Field(ge=0)
    length: int = Field(ge=0)

    @classmethod
    def of(cls, first: int, end: int, at: int, length: int) -> "CueWord":
        """The characters ``first`` to ``end``, said from frame ``at`` for ``length`` frames."""
        return cls.model_validate({"from": first, "to": end, "at": at, "length": length})


class CueItem(Data):
    """A subtitle of :func:`cues_from`.

    Attributes:
        start: The frame that it is first shown at.
        length: How many frames it is shown for.
        text: What it says.
        words: Its words, where it is made from a transcript; none are written where it has none.
    """

    start: int
    length: int
    text: str
    words: list[CueWord] | None = None


def of_media(
    media: str, *, start: Time | None = None, end: Time | None = None, length: int | None = None
) -> MediaSource:
    """Media to put on a timeline: from ``start`` to ``end``, or for ``length`` frames."""
    return MediaSource.model_validate({"media": media, "from": start, "to": end, "length": length})


def of_title(text: str, length: int, style: TitleStyle | None = None) -> TitleSource:
    """A title to put on a track of picture, for ``length`` frames."""
    return TitleSource(text=text, length=length, style=style or TitleStyle())


def of_color(color: str, length: int) -> ColorSource:
    """A colour, ``#rrggbbaa``, to put on a track of picture, for ``length`` frames."""
    return ColorSource(color=color, length=length)


def of_nested(timeline: str, track: str, start: Time) -> NestedSource:
    """A track of another timeline for a clip to be cut from, from ``start`` in that timeline."""
    return NestedSource.model_validate({"timeline": timeline, "track": track, "in": start})


def _json(value: Data) -> dict[str, Any]:
    return value.model_dump(mode="json", by_alias=True, exclude_none=True)


def _given(written: dict[str, Any], **fields: object) -> dict[str, Any]:
    """Add the fields that are not left out, and those that are ``None`` as ``null``."""
    for key, value in fields.items():
        if value is LEFT_OUT:
            continue
        written[key] = _json(value) if isinstance(value, Data) else value
    return written


def _set(written: dict[str, Any], **fields: object) -> dict[str, Any]:
    """Add the settings that are given: those that are ``None`` are left as they are."""
    return _given(written, **{key: value for key, value in fields.items() if value is not None})


def _whole(value: Mapping[str, Any] | _Kept | None) -> dict[str, Any] | _Kept | None:
    """A setting given whole, as a dictionary of its own; ``None`` and left out as they are."""
    if value is None or value is LEFT_OUT:
        return value
    return dict(value)


# Putting a source on a timeline


def _placed(
    edit: str,
    timeline: str,
    source: Source,
    at: int | None,
    video_track: str | _Kept | None,
    audio_track: str | _Kept | None,
) -> dict[str, Any]:
    written: dict[str, Any] = {"edit": edit, "timeline": timeline, "source": _json(source)}
    if at is not None:
        written["at"] = at
    return _given(written, video_track=video_track, audio_track=audio_track)


def insert(
    timeline: str,
    source: Source,
    at: int,
    *,
    video_track: str | _Kept | None = LEFT_OUT,
    audio_track: str | _Kept | None = LEFT_OUT,
) -> dict[str, Any]:
    """Insert: every track that is not locked is cut at ``at``, and what follows moves on.

    The picture of media goes on ``video_track`` and its sound on ``audio_track``, linked: a
    track that is left out is the first of its kind, and one that is ``None`` is not used.
    """
    return _placed("insert", timeline, source, at, video_track, audio_track)


def overwrite(
    timeline: str,
    source: Source,
    at: int,
    *,
    video_track: str | _Kept | None = LEFT_OUT,
    audio_track: str | _Kept | None = LEFT_OUT,
) -> dict[str, Any]:
    """Overwrite: the source goes over what is on its tracks from ``at``; nothing moves."""
    return _placed("overwrite", timeline, source, at, video_track, audio_track)


def replace(
    timeline: str,
    source: Source,
    at: int,
    *,
    video_track: str | _Kept | None = LEFT_OUT,
    audio_track: str | _Kept | None = LEFT_OUT,
) -> dict[str, Any]:
    """Replace: the clip at ``at`` shows the source instead, where it is and for as long."""
    return _placed("replace", timeline, source, at, video_track, audio_track)


def smart_insert(
    timeline: str,
    source: Source,
    at: int,
    *,
    video_track: str | _Kept | None = LEFT_OUT,
    audio_track: str | _Kept | None = LEFT_OUT,
) -> dict[str, Any]:
    """Smart insert: an insert at the cut nearest to ``at``."""
    return _placed("smart_insert", timeline, source, at, video_track, audio_track)


def ripple_overwrite(
    timeline: str,
    source: Source,
    at: int,
    *,
    video_track: str | _Kept | None = LEFT_OUT,
    audio_track: str | _Kept | None = LEFT_OUT,
) -> dict[str, Any]:
    """Ripple overwrite: the source takes the place of the clip at ``at``, for as long as it lasts.

    What follows moves by the difference.
    """
    return _placed("ripple_overwrite", timeline, source, at, video_track, audio_track)


def place_on_top(timeline: str, source: Source, at: int) -> dict[str, Any]:
    """Place on top: on the first free track above everything at ``at``, or on a new one."""
    return _placed("place_on_top", timeline, source, at, LEFT_OUT, LEFT_OUT)


def append(
    timeline: str,
    source: Source,
    *,
    video_track: str | _Kept | None = LEFT_OUT,
    audio_track: str | _Kept | None = LEFT_OUT,
) -> dict[str, Any]:
    """Append at end: after the last clip of its tracks."""
    return _placed("append", timeline, source, None, video_track, audio_track)


# Taking away, cutting and moving


def lift(timeline: str, clips: Sequence[str], *, linked: bool = True) -> dict[str, Any]:
    """Lift: the clips are taken away and leave gaps; with those linked to them, if ``linked``."""
    return {"edit": "lift", "timeline": timeline, "clips": list(clips), "linked": linked}


def ripple_delete(timeline: str, clips: Sequence[str], *, linked: bool = True) -> dict[str, Any]:
    """Ripple delete: the clips are taken away and the gaps closed, on every unlocked track."""
    return {"edit": "ripple_delete", "timeline": timeline, "clips": list(clips), "linked": linked}


def ripple_delete_range(
    timeline: str, start: int, end: int, *, tracks: Sequence[str] | None = None
) -> dict[str, Any]:
    """Frames ``start`` to ``end``, the end not included, are cut out and the gap closed.

    On the tracks given, or on every track that is not locked: what lies over the frames on
    other tracks is cut with them, so it stays in step.
    """
    written: dict[str, Any] = {
        "edit": "ripple_delete_range",
        "timeline": timeline,
        "from": start,
        "to": end,
    }
    if tracks is not None:
        written["tracks"] = list(tracks)
    return written


def close_gap(
    timeline: str,
    track: str,
    at: int,
    *,
    straddling: Literal["refuse", "stay"] | None = None,
) -> dict[str, Any]:
    """The gap that frame ``at`` of ``track`` is in is closed, on every unlocked track.

    Where a clip of another unlocked track lies across a frame of the gap, the engine refuses
    with ``ripple_blocked`` (``straddling="refuse"``, the default, which is not written). With
    ``straddling="stay"`` such clips stay where they are, as the Cut page closes up its Track 1:
    what starts at the end of the gap or later still moves back on every unlocked track, and the
    edit is refused with ``ripple_blocked`` only where a clip would then run into one that stays.
    """
    written: dict[str, Any] = {"edit": "close_gap", "timeline": timeline, "track": track, "at": at}
    if straddling == "stay":
        written["straddling"] = straddling
    return written


def blade(
    timeline: str, at: int, *, tracks: Sequence[str] | None = None, linked: bool = True
) -> dict[str, Any]:
    """Cut clips and subtitle cues across ``at`` on the given tracks or every unlocked track."""
    written: dict[str, Any] = {"edit": "blade", "timeline": timeline, "at": at}
    if tracks is not None:
        written["tracks"] = list(tracks)
    written["linked"] = linked
    return written


def move(
    timeline: str,
    clips: Sequence[str],
    delta: int,
    *,
    to_track: str | None = None,
    overwrite: bool = False,
    linked: bool = True,
) -> dict[str, Any]:
    """The clips move ``delta`` frames later, and to ``to_track`` with the first of them.

    Every clip that moves, the linked ones too, goes as many tracks along its own kind as
    ``to_track`` is from the track of the first: the sound of a picture moved from V1 to V2 goes
    from A1 to A2. No track is made: the engine refuses with ``no_track`` where a clip has no track
    to go to, and with ``locked`` where it would go on a locked one. Where something is in the way
    it refuses with ``no_room``, unless ``overwrite``.
    """
    written: dict[str, Any] = {
        "edit": "move",
        "timeline": timeline,
        "clips": list(clips),
        "delta": delta,
    }
    if to_track is not None:
        written["to_track"] = to_track
    written.update(overwrite=overwrite, linked=linked)
    return written


def insert_move(
    timeline: str, clips: Sequence[str], at: int, *, linked: bool = True
) -> dict[str, Any]:
    """The clips are taken away, the gaps closed, and they are inserted at ``at``."""
    return {
        "edit": "insert_move",
        "timeline": timeline,
        "clips": list(clips),
        "at": at,
        "linked": linked,
    }


# Trims


def trim(
    timeline: str,
    clip: str,
    edge: Edge,
    delta: int,
    *,
    ripple: bool = False,
    linked: bool = True,
) -> dict[str, Any]:
    """An edge of a clip moves ``delta`` frames later; with ``ripple``, what follows moves too."""
    return {
        "edit": "trim",
        "timeline": timeline,
        "clip": clip,
        "edge": edge,
        "delta": delta,
        "ripple": ripple,
        "linked": linked,
    }


def roll(
    timeline: str, left: str, right: str, delta: int, *, linked: bool = True
) -> dict[str, Any]:
    """Roll: the cut between two clips that meet moves ``delta`` frames later."""
    return {
        "edit": "roll",
        "timeline": timeline,
        "left": left,
        "right": right,
        "delta": delta,
        "linked": linked,
    }


def slip(timeline: str, clip: str, delta: int, *, linked: bool = True) -> dict[str, Any]:
    """Slip: a clip shows its source ``delta`` frames later, and stays where it is."""
    return {"edit": "slip", "timeline": timeline, "clip": clip, "delta": delta, "linked": linked}


def slide(timeline: str, clip: str, delta: int, *, linked: bool = True) -> dict[str, Any]:
    """Slide: a clip moves ``delta`` frames between its neighbours, which give and take them."""
    return {"edit": "slide", "timeline": timeline, "clip": clip, "delta": delta, "linked": linked}


# Transitions and speed


def add_transition(
    timeline: str,
    left: str,
    right: str,
    length: int,
    *,
    kind: TransitionKind | None = None,
    align: Alignment = "center",
) -> dict[str, Any]:
    """A transition at the cut between two clips that meet.

    Without a ``kind``, a dissolve on a track of picture and a crossfade on one of sound.
    """
    written: dict[str, Any] = {
        "edit": "add_transition",
        "timeline": timeline,
        "left": left,
        "right": right,
    }
    if kind is not None:
        written["kind"] = kind
    written.update(length=length, align=align)
    return written


def set_transition(
    timeline: str,
    id: str,
    *,
    kind: TransitionKind | None = None,
    length: int | None = None,
    align: Alignment | None = None,
    fade_in_level_db: CrossfadeLevel | None = None,
    fade_out_level_db: CrossfadeLevel | None = None,
    smooth: Mapping[str, Any] | _Kept | None = LEFT_OUT,
) -> dict[str, Any]:
    """The settings of a transition that are given.

    ``fade_in_level_db`` and ``fade_out_level_db`` are the levels of the two sides of a crossfade
    only: -3, 0 or 3 dB. ``smooth`` is the settings of a Smooth Cut only, ``{"mode": "faster" |
    "better", "speed_warp": bool}``, or ``None`` to take them away; one of that kind without them
    is made as Better, by Speed Warp.
    """
    written = _set(
        {"edit": "set_transition", "timeline": timeline, "id": id},
        kind=kind,
        length=length,
        align=align,
        fade_in_level_db=fade_in_level_db,
        fade_out_level_db=fade_out_level_db,
    )
    return _given(written, smooth=_whole(smooth))


def remove_transition(timeline: str, id: str) -> dict[str, Any]:
    """A transition is taken away."""
    return {"edit": "remove_transition", "timeline": timeline, "id": id}


def set_speed(
    timeline: str,
    clip: str,
    speed: Speed,
    *,
    reverse: bool | None = None,
    ripple: bool = False,
    linked: bool = True,
) -> dict[str, Any]:
    """A clip plays the same stretch of its source at another speed.

    So it lasts more or fewer frames; with ``ripple`` what follows moves with its end.
    ``reverse`` is left as it is where it is ``None``. A clip with speed points is refused
    (``out_of_range``, ``retimed``): :func:`reset_speed` takes them away first, and
    :func:`set_segment_speed` sets the speed of one segment.
    """
    written: dict[str, Any] = {
        "edit": "set_speed",
        "timeline": timeline,
        "clip": clip,
        "speed": _json(speed),
    }
    if reverse is not None:
        written["reverse"] = reverse
    written.update(ripple=ripple, linked=linked)
    return written


# Speed points: the edits of the Retime Controls
#
# ``at`` is a frame of the clip that is named, counted from its first, from 0 to its length less
# one (``out_of_range``, ``frame``). With ``linked``, the clips linked to it take the change at
# the same frame of the timeline. A title, a colour and a still are refused (``out_of_range``,
# ``retime_source``). The sound of a clip follows its speed points, and is silent in a freeze.


def add_speed_point(timeline: str, clip: str, at: int, *, linked: bool = True) -> dict[str, Any]:
    """Add Speed Point: a speed point at frame ``at`` of a clip.

    The segment that the frame is in becomes two of its speed, and no picture moves. A clip of
    one speed has speed points from then on. Where a speed point is at the frame already,
    nothing is done, and the edit alone in a transaction is refused as ``empty``.
    """
    return {
        "edit": "add_speed_point",
        "timeline": timeline,
        "clip": clip,
        "at": at,
        "linked": linked,
    }


def set_segment_speed(
    timeline: str,
    clip: str,
    at: int,
    speed: Speed,
    *,
    ripple: bool = False,
    linked: bool = True,
) -> dict[str, Any]:
    """Change Speed of one segment: the one that frame ``at`` of a clip is in plays at ``speed``.

    It plays the way that it went and shows what it showed, so it and the clip last more frames
    or fewer; with ``ripple`` what follows moves with the end of the clip. ``speed`` has no
    sign: :func:`reverse_segment` turns a segment round. A freeze that is given a speed plays
    forward over the frames that it had. A speed that is not from 1/100 to 100 is refused
    (``out_of_range``, ``speed``).
    """
    return {
        "edit": "set_segment_speed",
        "timeline": timeline,
        "clip": clip,
        "at": at,
        "speed": _json(speed),
        "ripple": ripple,
        "linked": linked,
    }


def freeze_frame(
    timeline: str,
    clip: str,
    at: int,
    hold: int,
    *,
    ripple: bool = False,
    linked: bool = True,
) -> dict[str, Any]:
    """Freeze Frame: the picture of frame ``at`` of a clip is held for ``hold`` frames more.

    The freeze lies between two speed points, and the clip lasts ``hold`` frames more and shows
    all that it showed; with ``ripple`` what follows moves with its end. Its sound is silent
    through the freeze. A ``hold`` of less than one frame is refused (``out_of_range``,
    ``hold``).
    """
    return {
        "edit": "freeze_frame",
        "timeline": timeline,
        "clip": clip,
        "at": at,
        "hold": hold,
        "ripple": ripple,
        "linked": linked,
    }


def reverse_segment(timeline: str, clip: str, at: int, *, linked: bool = True) -> dict[str, Any]:
    """Reverse Segment: the segment that frame ``at`` of a clip is in plays the other way.

    It keeps its speed, and the clip its length. The first segment shows what it showed, the
    last first; any other goes back from where the one before it stopped, and is refused with
    ``out_of_source`` where the media has nothing there. A freeze stays as it is.
    """
    return {
        "edit": "reverse_segment",
        "timeline": timeline,
        "clip": clip,
        "at": at,
        "linked": linked,
    }


def clear_speed_point(timeline: str, clip: str, at: int, *, linked: bool = True) -> dict[str, Any]:
    """Clear Speed Point: the speed point at the left of the segment that frame ``at`` is in.

    That segment and the one before it become one of one speed, which goes in a straight line
    through what the two showed; the clip keeps its length. The first segment has no speed
    point to clear (``out_of_range``, ``speed_point``), and a speed that plays and is not from
    1/100 to 100 is refused (``speed``, or ``retime_unit``).
    """
    return {
        "edit": "clear_speed_point",
        "timeline": timeline,
        "clip": clip,
        "at": at,
        "linked": linked,
    }


def reset_speed(
    timeline: str, clip: str, *, ripple: bool = False, linked: bool = True
) -> dict[str, Any]:
    """Reset to 100%: a clip plays at the speed of its source, forward, with no speed points.

    It lasts as many frames as show once what it showed; with ``ripple`` what follows moves
    with its end. :func:`set_speed` takes the clip again after it.
    """
    return {
        "edit": "reset_speed",
        "timeline": timeline,
        "clip": clip,
        "ripple": ripple,
        "linked": linked,
    }


def set_speed_points(
    timeline: str,
    clip: str,
    retime: Retime,
    *,
    keep: Literal["start", "end"] = "start",
    linked: bool = True,
) -> dict[str, Any]:
    """The speed points of a clip set whole, the clip lasting as long as it did.

    It is what a drag of a speed point sends at each move. ``keep`` says which end of the path
    stays where it is in the media: ``start``, where the first frame of the clip begins, or
    ``end``, where its last frame ends; the clip then begins in its media where that keeps the
    end at its tick, which :func:`set_retime` does not see to. With ``linked``, the clips linked
    to it that start with it, last as long and play as it did take the same speed points. Sent
    again, it sets them once more and changes nothing. Refused as :func:`set_retime` is.
    """
    return {
        "edit": "set_speed_points",
        "timeline": timeline,
        "clip": clip,
        "retime": _json(retime),
        "keep": keep,
        "linked": linked,
    }


# Subtitles and tracks


def add_cue(timeline: str, track: str, start: int, length: int, text: str) -> dict[str, Any]:
    """A subtitle on a track of subtitles, shown from frame ``start`` for ``length`` frames."""
    return {
        "edit": "add_cue",
        "timeline": timeline,
        "track": track,
        "start": start,
        "length": length,
        "text": text,
    }


def set_cue(
    timeline: str,
    id: str,
    *,
    start: int | None = None,
    length: int | None = None,
    text: str | None = None,
    words: Sequence[CueWord] | None = None,
) -> dict[str, Any]:
    """The settings of a subtitle that are given.

    ``words`` are its words whole, none for none. A ``start``, ``length`` or ``text`` given
    without them takes the words of the subtitle away, as the engine does.
    """
    written = _set(
        {"edit": "set_cue", "timeline": timeline, "id": id}, start=start, length=length, text=text
    )
    if words is not None:
        written["words"] = [_json(word) for word in words]
    return written


def remove_cue(timeline: str, id: str) -> dict[str, Any]:
    """A subtitle is taken away."""
    return {"edit": "remove_cue", "timeline": timeline, "id": id}


def cues_from(timeline: str, track: str, items: Sequence[CueItem]) -> dict[str, Any]:
    """These subtitles go on a track of subtitles, in place of all that are on it."""
    return {
        "edit": "cues_from",
        "timeline": timeline,
        "track": track,
        "items": [_json(item) for item in items],
    }


def untangled(items: Iterable[CueItem]) -> list[CueItem]:
    """Subtitles in the order in which they are shown, none of them over the next.

    Each ends where the next begins, if it would end later, and one then shown for no frame is
    left out: the engine refuses subtitles of a track that overlap. One that is made shorter
    loses its words, as the engine takes them from a subtitle whose length changes; one that is
    not keeps them.
    """
    shown = sorted(items, key=lambda one: one.start)
    kept: list[CueItem] = []
    for place, one in enumerate(shown):
        end = one.start + one.length
        if place + 1 < len(shown):
            end = min(end, shown[place + 1].start)
        if end > one.start:
            same = end == one.start + one.length
            kept.append(
                CueItem(
                    start=one.start,
                    length=end - one.start,
                    text=one.text,
                    words=one.words if same else None,
                )
            )
    return kept


def add_track(
    timeline: str,
    kind: TrackKind,
    *,
    index: int | None = None,
    name: str | None = None,
    language: str | None = None,
) -> dict[str, Any]:
    """An empty track: after the last of its kind, unless ``index`` places it among them."""
    return _set(
        {"edit": "add_track", "timeline": timeline, "kind": kind},
        index=index,
        name=name,
        language=language,
    )


def remove_track(timeline: str, track: str) -> dict[str, Any]:
    """A track is taken away, with everything on it."""
    return {"edit": "remove_track", "timeline": timeline, "track": track}


# Operations


def track(
    kind: TrackKind,
    *,
    id: str = "",
    name: str = "",
    language: str = "",
    enabled: bool = True,
) -> dict[str, Any]:
    """An empty track, as :func:`add_timeline` takes it: the engine names one with no ``id``.

    A timeline shows one subtitle track at a time: of several subtitle tracks, at most one is
    ``enabled``, and the engine refuses a timeline with more as ``subtitle_shown``.
    """
    written: dict[str, Any] = {
        "id": id,
        "kind": kind,
        "name": name,
        "enabled": enabled,
        "locked": False,
    }
    if kind == "subtitle":
        written.update(language=language, cues=[])
    else:
        written.update(clips=[], transitions=[])
    return written


def add_timeline(
    name: str,
    rate: Rate,
    *,
    id: str = "",
    width: int = 1920,
    height: int = 1080,
    sample_rate: int = 48000,
    tracks: Sequence[dict[str, Any]] = (),
    start_timecode: Timecode | _Kept | None = LEFT_OUT,
    markers: Sequence[Mapping[str, Any]] = (),
) -> dict[str, Any]:
    """A timeline, with the tracks of :func:`track`. Its ``id`` may be a ``$name``.

    It starts at ``start_timecode``: where that is left out, at ``01:00:00:00`` at its rate
    (:func:`hour_timecode`), as a new timeline does; where it is ``None``, the field is not
    written, and the engine starts the timeline at ``00:00:00:00``, as one that was made before
    a timeline could start elsewhere. ``markers`` are those of :func:`marker`, at frames of the
    timeline; none are written where there are none.
    """
    timeline: dict[str, Any] = {
        "id": id,
        "name": name,
        "rate": _json(rate),
        "width": width,
        "height": height,
        "sample_rate": sample_rate,
        "tracks": list(tracks),
    }
    start = hour_timecode(rate) if start_timecode is LEFT_OUT else start_timecode
    if start is not None:
        timeline["start_timecode"] = _json(start)
    if markers:
        timeline["markers"] = [dict(one) for one in markers]
    return {"op": "add_timeline", "timeline": timeline}


def remove_timeline(id: str) -> dict[str, Any]:
    """A timeline is taken away, with everything on it."""
    return {"op": "remove_timeline", "id": id}


def set_timeline(
    id: str,
    *,
    name: str | None = None,
    rate: Rate | None = None,
    width: int | None = None,
    height: int | None = None,
    sample_rate: int | None = None,
    start_timecode: Timecode | None = None,
) -> dict[str, Any]:
    """The settings of a timeline that are given.

    ``start_timecode`` is the timecode of its first frame: its frames stay where they are, and
    are shown and exported from another timecode. One that drops frames is taken only at 29.97
    frames a second and its whole multiples, so a ``rate`` that drops none is given with a
    timecode that drops none.
    """
    return _set(
        {"op": "set_timeline", "id": id},
        name=name,
        rate=rate,
        width=width,
        height=height,
        sample_rate=sample_rate,
        start_timecode=start_timecode,
    )


def set_track(
    timeline: str,
    id: str,
    *,
    name: str | None = None,
    enabled: bool | None = None,
    locked: bool | None = None,
    language: str | None = None,
    mute: bool | None = None,
    solo: bool | None = None,
    solo_safe: bool | None = None,
    color: str | _Kept | None = LEFT_OUT,
) -> dict[str, Any]:
    """The settings of a track that are given.

    ``mute``, ``solo`` and ``solo_safe`` are of a track of sound only: ``enabled`` ``False`` does
    not read it at all, and ``mute`` silences it.
    """
    written = _set(
        {"op": "set_track", "timeline": timeline, "id": id},
        name=name,
        enabled=enabled,
        locked=locked,
        language=language,
        mute=mute,
        solo=solo,
        solo_safe=solo_safe,
    )
    if color is not LEFT_OUT:
        written["color"] = color
    return written


def move_track(timeline: str, id: str, index: int) -> dict[str, Any]:
    """Move an existing track to its final zero-based index in the complete track list."""
    return {"op": "move_track", "timeline": timeline, "id": id, "index": index}


def set_clip(
    timeline: str,
    id: str,
    *,
    enabled: bool | None = None,
    link: str | _Kept | None = LEFT_OUT,
    transform: Transform | None = None,
    crop: Crop | None = None,
    composite: Composite | None = None,
    retime_process: RetimeProcess | None = None,
    gain_db: float | None = None,
    pan: float | None = None,
    fade_in: int | None = None,
    fade_out: int | None = None,
    source: TitleSource | ColorSource | NestedSource | None = None,
    audio_fade_in: Mapping[str, Any] | _Kept | None = LEFT_OUT,
    audio_fade_out: Mapping[str, Any] | _Kept | None = LEFT_OUT,
    eq: Mapping[str, Any] | None = None,
    effects: Sequence[Mapping[str, Any]] | None = None,
    pitch_correction: bool | None = None,
    pitch: Mapping[str, Any] | None = None,
    channels: Sequence[Mapping[str, Any]] | _Kept | None = LEFT_OUT,
    name: str | _Kept | None = LEFT_OUT,
) -> dict[str, Any]:
    """The settings of a clip that are given.

    ``link`` is the group of linked clips that it is in: ``None`` takes it out of its group, and
    an empty id puts it in a new one. A clip of a title or a colour may be given another
    ``source`` of its kind; its length is the clip's, and that of the source is not used. A
    clip that is cut from a track of another timeline may be given another track of that
    timeline, or another place in it (:func:`of_nested`, :func:`switch_angle`). Its
    speed is set with :func:`set_speed`, which keeps the stretch of its source. Its
    ``transform`` and its ``crop`` are each given whole; ``composite`` is its composite mode.
    ``retime_process`` is what it shows between two pictures of its media, as where it plays
    slower than its media: ``"nearest"``, the one picture; ``"frame_blend"``, the two mixed; or
    ``"optical_flow"``, the two moved along the motion between them and mixed.

    Of its sound (schema 4): ``audio_fade_in`` and ``audio_fade_out`` (an ``AudioFade``
    ``{"length", "curve", "skew"}``, or ``None`` for a straight fade over the frames), ``eq``
    (whole, 4 bands), ``effects`` (whole), ``pitch_correction``, ``pitch``, and ``channels`` (as
    many maps as its track has channels, or ``None`` for the media's channels mixed as libav
    mixes them).

    ``name`` is a name of its own, of 1 to 100 characters, in this timeline only; ``None`` takes
    it away, and the clip is shown and exported by the name of its media again.
    """
    written = _set(
        {"op": "set_clip", "timeline": timeline, "id": id},
        enabled=enabled,
        transform=transform,
        crop=crop,
        composite=composite,
        retime_process=retime_process,
        gain_db=gain_db,
        pan=pan,
        fade_in=fade_in,
        fade_out=fade_out,
        eq=None if eq is None else dict(eq),
        effects=None if effects is None else [dict(one) for one in effects],
        pitch_correction=pitch_correction,
        pitch=None if pitch is None else dict(pitch),
    )
    if source is not None:
        written["source"] = {key: value for key, value in _json(source).items() if key != "length"}
    sound = {"audio_fade_in": audio_fade_in, "audio_fade_out": audio_fade_out, "channels": channels}
    for key, value in sound.items():
        if isinstance(value, Mapping):
            written[key] = dict(value)
        elif value is not LEFT_OUT and value is not None:
            written[key] = [dict(one) for one in value]
        elif value is None:
            written[key] = None
    return _given(written, link=link, name=name)


def switch_angle(timeline: str, id: str, source: Mapping[str, Any], track: str) -> dict[str, Any]:
    """Cut a clip from another track of the timeline that it is cut from: another angle.

    ``source`` is the ``source`` of the clip as the project has it, of the kind ``nested``; the
    clip keeps that timeline and the place in it that it begins at, so that it shows the same
    moment from the other track. The engine refuses a track that is not there (``missing``) or
    is not of the kind of the track of the clip (``wrong_track``).

    Raises:
        ValueError: The clip is not cut from a track of another timeline.
    """
    if source.get("kind") != "nested":
        raise ValueError("only a clip that is cut from a track of another timeline has angles")
    begins = Time.model_validate(source["in"])
    return set_clip(timeline, id, source=of_nested(str(source["timeline"]), track, begins))


# Markers


def marker(
    at: int,
    *,
    id: str = "",
    length: int = 0,
    color: MarkerColor = "blue",
    name: str = "",
    note: str = "",
) -> dict[str, Any]:
    """A marker, as the engine writes one: at a place, for a length, with a colour and a text.

    Of a timeline, ``at`` is a frame of the timeline, from 0. Of a clip of media it is a place in
    the media, in ticks of the scale of its duration from its start, as the ``in`` of the clip
    is, so that the marker stays on its moment of the source however the clip is moved, trimmed
    or cut; of a clip of a title or a colour it is a frame of the clip, from its first.
    ``length`` is in the same unit, 0 for a point. The engine gives a marker with no ``id`` one,
    and refuses a second marker at the place of another of the same timeline or clip.
    """
    return {"id": id, "at": at, "length": length, "color": color, "name": name, "note": note}


def _of_clip(written: dict[str, Any], clip: str | None) -> dict[str, Any]:
    """An operation on markers, of the clip ``clip`` where one is given, else of the timeline."""
    if clip is not None:
        written["clip"] = clip
    return written


def add_marker(
    timeline: str,
    at: int,
    *,
    clip: str | None = None,
    id: str = "",
    length: int = 0,
    color: MarkerColor = "blue",
    name: str = "",
    note: str = "",
) -> dict[str, Any]:
    """A marker is put on a timeline, or on its clip ``clip`` (see :func:`marker`).

    Its ``id`` may be a ``$name``, which the operations after it in the batch name it by.
    """
    made = marker(at, id=id, length=length, color=color, name=name, note=note)
    return _of_clip({"op": "add_marker", "timeline": timeline, "marker": made}, clip)


def remove_marker(timeline: str, id: str, *, clip: str | None = None) -> dict[str, Any]:
    """A marker is taken away from a timeline, or from its clip ``clip``."""
    return _of_clip({"op": "remove_marker", "timeline": timeline, "id": id}, clip)


def set_marker(
    timeline: str,
    id: str,
    *,
    clip: str | None = None,
    at: int | None = None,
    length: int | None = None,
    color: MarkerColor | None = None,
    name: str | None = None,
    note: str | None = None,
) -> dict[str, Any]:
    """The settings of a marker that are given; another ``at`` moves it."""
    written = _of_clip({"op": "set_marker", "timeline": timeline, "id": id}, clip)
    return _set(written, at=at, length=length, color=color, name=name, note=note)


def set_markers(
    timeline: str, markers: Sequence[Mapping[str, Any]], *, clip: str | None = None
) -> dict[str, Any]:
    """All the markers of a timeline, or of its clip ``clip``, set whole: none takes them away.

    Each is one of :func:`marker`; the engine gives those with no ``id`` one, and puts them in
    the order of their places.
    """
    written = {"op": "set_markers", "timeline": timeline, "markers": [dict(one) for one in markers]}
    return _of_clip(written, clip)


def set_clip_keys(timeline: str, id: str, path: str, param: float | Keys) -> dict[str, Any]:
    """A number, or keys, in place of a setting of a clip that takes keys.

    ``path`` names the setting in the clip: ``transform.x``, ``transform.y``,
    ``transform.scale``, ``transform.rotation`` or ``transform.opacity``, and ``crop.left``,
    ``crop.right``, ``crop.top``, ``crop.bottom`` or ``crop.softness``; and, of a clip whose
    source is a title only, ``title.size``, ``title.x`` or ``title.y``, a setting of its style,
    or ``title.stroke.width``, ``title.shadow.x``, ``title.shadow.y``, ``title.shadow.blur``,
    ``title.background.padding`` or ``title.background.radius``, of a part of its style that it
    has.
    """
    written = _json(param) if isinstance(param, Keys) else param
    return {"op": "set_clip_keys", "timeline": timeline, "id": id, "path": path, "param": written}


def splice_clip_keys(
    timeline: str, id: str, path: str, at: int, remove: int, keys: Sequence[Key]
) -> dict[str, Any]:
    """``keys`` in place of ``remove`` keys of a setting of a clip, from its key ``at`` on.

    A key is added, moved, changed or taken away without the others being sent. A setting that
    is a number becomes the keys that are put; a setting keeps one key at least.
    """
    return {
        "op": "splice_clip_keys",
        "timeline": timeline,
        "id": id,
        "path": path,
        "at": at,
        "remove": remove,
        "keys": [_json(key) for key in keys],
    }


def set_retime(
    timeline: str, id: str, retime: Retime | None, *, length: int | None = None
) -> dict[str, Any]:
    """The speed points of a clip, whole; ``None`` for the speed of its source, forward.

    ``length`` is the new length of the clip in frames, for a change that makes it longer or
    shorter; where it is ``None`` the clip keeps its length. Where the clip begins on its
    timeline and in its media stays, and nothing is moved out of its way: the edits of the
    Retime Controls (:func:`set_segment_speed` and the others) see to those. Speed points of
    one speed are kept as the speed of the clip. Refused for a title, a colour or a still
    (``out_of_range``, ``retime_source``), for speed points that are not those of a clip of
    that length (``retime``, ``speed``, ``retime_unit``), where the clip would show what is not
    in its media (``out_of_source``), and where it would cover another clip of its track
    (``overlap``).
    """
    written: dict[str, Any] = {
        "op": "set_retime",
        "timeline": timeline,
        "id": id,
        "retime": None if retime is None else _json(retime),
    }
    if length is not None:
        written["length"] = length
    return written


# The composition of a clip (the Fusion page)
#
# A composition is ``{"nodes": [...], "links": [...]}``: the graph of nodes that makes the picture
# of a clip of a track of picture (``engine/PROTOCOL.md``, Compositions). Its operations name the
# clip by its timeline and its id; each but ``set_fusion`` is refused on a clip that has none.


def fusion_link(source: str, to: str, input: str) -> dict[str, str]:
    """A link of a composition: from the output of node ``source`` into ``input`` of node ``to``.

    The inputs are ``input``, ``background``, ``foreground``, ``mask``, ``garbage_matte`` and
    ``solid_matte``, as the kind of ``to`` has them. Among the links of :func:`add_fusion_node`
    the node that is added is named by the id that it is given: ``""``, or its ``$name``.
    """
    return {"from": source, "to": to, "input": input}


def fusion_node(
    kind: FusionKind,
    params: Mapping[str, Any],
    *,
    id: str = "",
    label: str = "",
    pass_through: bool = False,
    pos: Mapping[str, float] | None = None,
) -> dict[str, Any]:
    """A node of a composition, whole, as ``add_fusion_node`` and ``set_fusion`` take one.

    ``params`` holds every setting of its kind (``{}`` for a ``media_in`` and a ``media_out``):
    the engine fills none in. An empty ``id`` is for the engine to make one, in
    ``add_fusion_node``; it may be a ``$name`` there. ``pos`` is where it lies in the node
    editor, ``{"x", "y"}``, or ``None`` for the editor to lay it out.
    """
    return {
        "id": id,
        "kind": kind,
        "label": label,
        "pass_through": pass_through,
        "pos": None if pos is None else dict(pos),
        "params": dict(params),
    }


def first_composition() -> dict[str, Any]:
    """The composition that the Fusion page gives a clip at first, which shows the clip as it is.

    A ``media_in`` linked straight to the ``media_out``, by the ids that DaVinci gives them. The
    engine gives a clip none of its own accord: a client sends this one with :func:`set_fusion`
    before the first change of a clip that has none, in the same transaction.
    """
    return {
        "nodes": [
            fusion_node("media_in", {}, id="MediaIn1"),
            fusion_node("media_out", {}, id="MediaOut1"),
        ],
        "links": [fusion_link("MediaIn1", "MediaOut1", "input")],
    }


def set_fusion(timeline: str, clip: str, value: Mapping[str, Any] | None) -> dict[str, Any]:
    """A composition in place of the one that a clip has; ``None`` takes its composition away.

    A clip without a composition shows its source. The nodes of ``value`` have their ids.
    """
    return {
        "op": "set_fusion",
        "timeline": timeline,
        "clip": clip,
        "value": None if value is None else dict(value),
    }


def add_fusion_node(
    timeline: str,
    clip: str,
    node: Mapping[str, Any],
    *,
    index: int | None = None,
    links: Sequence[Mapping[str, str]] | None = None,
) -> dict[str, Any]:
    """A node added to the composition of a clip, with the links that come from it or go into it.

    ``node`` is one of :func:`fusion_node`. Each of ``links`` names the new node at one of its
    ends, by the id that the node is given (``""``, or its ``$name``); a link into an input that
    has one takes its place, so a node is laid into a chain by one operation. ``index`` is its
    place among the nodes, the last where it is ``None``.
    """
    written: dict[str, Any] = {
        "op": "add_fusion_node",
        "timeline": timeline,
        "clip": clip,
        "node": dict(node),
    }
    if index is not None:
        written["index"] = index
    if links is not None:
        written["links"] = [dict(link) for link in links]
    return written


def remove_fusion_node(
    timeline: str, clip: str, id: str, *, links: Sequence[Mapping[str, str]] | None = None
) -> dict[str, Any]:
    """A node taken away from the composition of a clip, with its links.

    Nothing is linked in its place: what it fed is left without a picture. ``links`` are put
    instead where they are given; each goes into an input that the node fed, and none touches
    the node. The ``media_out`` is not taken away.
    """
    written: dict[str, Any] = {
        "op": "remove_fusion_node",
        "timeline": timeline,
        "clip": clip,
        "id": id,
    }
    if links is not None:
        written["links"] = [dict(link) for link in links]
    return written


def connect_fusion(timeline: str, clip: str, link: Mapping[str, str]) -> dict[str, Any]:
    """A link of the composition of a clip, in place of the one that its input had, if any."""
    return {"op": "connect_fusion", "timeline": timeline, "clip": clip, "link": dict(link)}


def disconnect_fusion(timeline: str, clip: str, to: str, input: str) -> dict[str, Any]:
    """The link into ``input`` of node ``to`` of the composition of a clip, taken away."""
    return {
        "op": "disconnect_fusion",
        "timeline": timeline,
        "clip": clip,
        "to": to,
        "input": input,
    }


def set_fusion_node(
    timeline: str,
    clip: str,
    id: str,
    *,
    label: str | None = None,
    pass_through: bool | None = None,
    pos: Mapping[str, float] | _Kept | None = LEFT_OUT,
    params: Mapping[str, Any] | None = None,
) -> dict[str, Any]:
    """The settings of a node of a composition that are given.

    ``params`` is a patch of the node's settings: an object goes into the object of its name,
    any other value (a number, a word, the list of the points of a polygon) in place of the
    one there. ``pos`` ``None`` leaves the node for the editor to lay out. ``pass_through`` is
    Fusion's Pass Through: the node hands on the picture of its first input as it is.
    """
    written = _set(
        {"op": "set_fusion_node", "timeline": timeline, "clip": clip, "id": id},
        label=label,
        pass_through=pass_through,
        params=None if params is None else dict(params),
    )
    if isinstance(pos, Mapping):
        written["pos"] = dict(pos)
    elif pos is None:
        written["pos"] = None
    return written


def set_fusion_keys(timeline: str, clip: str, path: str, param: float | Keys) -> dict[str, Any]:
    """A number, or keys, in place of a setting of a node of a composition that takes keys.

    ``path`` is the id of the node, a dot, and the path of the setting in its settings:
    ``n4.blend``, ``n4.center.x``, ``n10.size.x``; a number of a point of a polygon is named by
    the place of the point, from 0: ``n9.points.2.x``. The frames of the keys are those that
    the other keys of the clip count (:class:`Key`).
    """
    written = _json(param) if isinstance(param, Keys) else param
    return {
        "op": "set_fusion_keys",
        "timeline": timeline,
        "clip": clip,
        "path": path,
        "param": written,
    }


def splice_fusion_keys(
    timeline: str, clip: str, path: str, at: int, remove: int, keys: Sequence[Key]
) -> dict[str, Any]:
    """``keys`` in place of ``remove`` keys of a setting of a node, from its key ``at`` on.

    ``path`` is as in :func:`set_fusion_keys`. A key is added, moved, changed or taken away
    without the others being sent. A setting that is a number becomes the keys that are put; a
    setting keeps one key at least.
    """
    return {
        "op": "splice_fusion_keys",
        "timeline": timeline,
        "clip": clip,
        "path": path,
        "at": at,
        "remove": remove,
        "keys": [_json(key) for key in keys],
    }


# The stabilizer of a clip (the Inspector of the Edit and Cut pages)
#
# A stabilizer is ``{"method", "camera_lock", "zoom", "cropping_ratio", "smooth", "strength",
# "analysis"?}`` (``engine/PROTOCOL.md``, The stabilizer), of a clip of a track of picture. Its
# operations name the clip by its timeline and its id; a clip of sound has none (``wrong_track``,
# ``what`` ``stabilize``), and a number out of its range is refused as ``out_of_range`` with
# ``what`` ``stabilize.cropping_ratio``, ``stabilize.smooth`` or ``stabilize.strength``.


def set_stabilize(timeline: str, clip: str, value: Mapping[str, Any] | None) -> dict[str, Any]:
    """The stabilizer of a clip, whole, its analysis with it; ``None`` takes it away.

    A clip without a stabilizer shows its source as it is. One that sets what the clip has
    already changes nothing, and makes no step.
    """
    return {
        "op": "set_stabilize",
        "timeline": timeline,
        "clip": clip,
        "value": None if value is None else dict(value),
    }


def set_stabilize_settings(timeline: str, clip: str, settings: Mapping[str, Any]) -> dict[str, Any]:
    """The controls of the stabilizer of a clip that are given, the others and its analysis kept.

    ``settings`` holds some of ``method``, ``camera_lock``, ``zoom``, ``cropping_ratio``,
    ``smooth`` and ``strength``. A clip that has no stabilizer is given one with the controls
    that the Inspector shows at first, and those given in their place. Nothing changes, and no
    step is made, where every one given is what the clip has.
    """
    return {
        "op": "set_stabilize_settings",
        "timeline": timeline,
        "clip": clip,
        "settings": dict(settings),
    }


def add_bin(name: str, *, id: str = "", parent: str | None = None) -> dict[str, Any]:
    """A bin of the media pool, in ``parent`` or at the root. Its ``id`` may be a ``$name``."""
    return {"op": "add_bin", "bin": {"id": id, "name": name, "parent": parent}}


def set_bin(
    id: str, *, name: str | None = None, parent: str | _Kept | None = LEFT_OUT
) -> dict[str, Any]:
    """The settings of a bin that are given: ``parent`` ``None`` puts it at the root."""
    return _given(_set({"op": "set_bin", "id": id}, name=name), parent=parent)


def remove_bin(id: str) -> dict[str, Any]:
    """A bin that holds nothing is taken away."""
    return {"op": "remove_bin", "id": id}


def set_media(
    id: str,
    *,
    name: str | None = None,
    still: bool | None = None,
    width: int | None = None,
    height: int | None = None,
    rotation: int | None = None,
    mirror: bool | None = None,
    bin: str | _Kept | None = LEFT_OUT,
    mark_in: Time | _Kept | None = LEFT_OUT,
    mark_out: Time | _Kept | None = LEFT_OUT,
) -> dict[str, Any]:
    """The settings of media that are given: ``None`` is the root for ``bin``, none for a mark.

    ``mark_out`` is where the range marked ends: to mark frame ``n`` as the Out, give the start
    of frame ``n + 1``, and the Out frame is in the range, as in DaVinci Resolve. ``width``,
    ``height``, ``rotation`` (degrees clockwise: 0, 90, 180 or 270) and ``mirror`` set the
    picture as its file is read again, as ``media.refresh`` sets them.
    """
    return _given(
        _set(
            {"op": "set_media", "id": id},
            name=name,
            still=still,
            width=width,
            height=height,
            rotation=rotation,
            mirror=mirror,
        ),
        bin=bin,
        mark_in=mark_in,
        mark_out=mark_out,
    )


def set_media_slate(
    id: str,
    *,
    camera: str | _Kept | None = LEFT_OUT,
    angle: str | _Kept | None = LEFT_OUT,
    scene: str | _Kept | None = LEFT_OUT,
    shot: str | _Kept | None = LEFT_OUT,
    take: str | _Kept | None = LEFT_OUT,
) -> dict[str, Any]:
    """What a person writes of media, each field that is given, or ``None`` to take it away.

    The fields are its camera, angle, scene, shot and take, each a text of 1 to 255 characters.
    Several media are set by one operation each in one transaction, which is one undo step. A
    multicam clip names its angles by ``angle`` or ``camera``.
    """
    return _given(
        {"op": "set_media_slate", "id": id},
        camera=camera,
        angle=angle,
        scene=scene,
        shot=shot,
        take=take,
    )


def remove_media(id: str) -> dict[str, Any]:
    """Media that no clip uses is taken away from the project."""
    return {"op": "remove_media", "id": id}


# The sound of a timeline (schema 4, the Fairlight page)
#
# A patch is merged into the object that it names as the engine merges it: each object in it into
# the object of that name, any other value (a number, a list, ``None``) in place of the one there.
# Times of lanes are times of the timeline, :class:`Time` in any scale (that of its samples, say);
# keyframes of the sound of a clip are times of its media.


def set_track_audio(
    timeline: str, track: str, patch: Mapping[str, Any], *, follow_groups: bool = True
) -> dict[str, Any]:
    """A patch of the sound of a track.

    It names its ``format``, ``channels``, ``order``, ``mute``, ``solo``, ``solo_safe``, ``adc``,
    ``automation_arm`` and ``strip`` (``fader_db`` -100 to 10, where -100 or below is -inf,
    ``pan``, ``eq``, ``dynamics``, ``sends``, ``outputs``, ``inserts``, ``track_fx``). The other
    tracks of an active group that it is in follow, unless ``follow_groups`` is ``False``.
    """
    written: dict[str, Any] = {
        "edit": "set_track_audio",
        "timeline": timeline,
        "track": track,
        "patch": dict(patch),
    }
    if not follow_groups:
        written["follow_groups"] = False
    return written


def add_bus(timeline: str, bus: Mapping[str, Any], *, index: int | None = None) -> dict[str, Any]:
    """A bus of a timeline; one with an empty ``id`` is given the next ``B<n>``.

    A bus that outputs to no bus is a main output.
    """
    return _set({"op": "add_bus", "timeline": timeline, "bus": dict(bus)}, index=index)


def set_bus(timeline: str, id: str, patch: Mapping[str, Any]) -> dict[str, Any]:
    """A patch of a bus; soloed while the solo is exclusive, it takes the solo off the others."""
    return {"edit": "set_bus", "timeline": timeline, "id": id, "patch": dict(patch)}


def remove_bus(timeline: str, id: str) -> dict[str, Any]:
    """A bus that nothing outputs, sends or listens to is taken away."""
    return {"op": "remove_bus", "timeline": timeline, "id": id}


def add_vca(timeline: str, vca: Mapping[str, Any], *, index: int | None = None) -> dict[str, Any]:
    """A VCA of a timeline; one with an empty ``id`` is given the next ``VCA<n>``."""
    return _set({"op": "add_vca", "timeline": timeline, "vca": dict(vca)}, index=index)


def set_vca(timeline: str, id: str, patch: Mapping[str, Any]) -> dict[str, Any]:
    """A patch of a VCA."""
    return {"op": "set_vca", "timeline": timeline, "id": id, "patch": dict(patch)}


def remove_vca(timeline: str, id: str) -> dict[str, Any]:
    """A VCA that nothing is a member of is taken away."""
    return {"op": "remove_vca", "timeline": timeline, "id": id}


def add_track_group(
    timeline: str, group: Mapping[str, Any], *, index: int | None = None
) -> dict[str, Any]:
    """A group of tracks of sound, ``{"id": "", "name", "members", "linked"}``."""
    return _set({"op": "add_track_group", "timeline": timeline, "group": dict(group)}, index=index)


def set_track_group(timeline: str, id: str, patch: Mapping[str, Any]) -> dict[str, Any]:
    """A patch of a group of tracks."""
    return {"op": "set_track_group", "timeline": timeline, "id": id, "patch": dict(patch)}


def remove_track_group(timeline: str, id: str) -> dict[str, Any]:
    """A group of tracks is taken away; its tracks stay."""
    return {"op": "remove_track_group", "timeline": timeline, "id": id}


def set_timeline_audio(timeline: str, patch: Mapping[str, Any]) -> dict[str, Any]:
    """A patch of the settings of the sound of a timeline.

    It names ``follows_edit``, the monitored bus, the meters and the loudness.
    """
    return {"op": "set_timeline_audio", "timeline": timeline, "patch": dict(patch)}


def add_insert(
    timeline: str, of: ChainOf, insert: Mapping[str, Any], *, index: int | None = None
) -> dict[str, Any]:
    """An insert put in a chain at ``index``, or at its end.

    It is written ``{"effect": {"kind": "limiter", ...}}``; one of a strip with an empty id is
    given the next ``fx<n>`` of the strip.
    """
    return _set(
        {"op": "add_insert", "timeline": timeline, "of": dict(of), "insert": dict(insert)},
        index=index,
    )


def set_insert(
    timeline: str, of: ChainOf, slot: int, insert: Mapping[str, Any] | None
) -> dict[str, Any]:
    """The insert at ``slot`` of a chain replaced, or taken away (``None``), with its lanes."""
    written = None if insert is None else dict(insert)
    return {"edit": "set_insert", "timeline": timeline, "of": dict(of), "slot": slot,
            "insert": written}  # fmt: skip


def move_insert(
    timeline: str, of: ChainOf, from_: int, to: int, *, to_of: ChainOf | None = None
) -> dict[str, Any]:
    """The insert at ``from_`` of a chain moved to ``to``, of the same chain or of ``to_of``."""
    written: dict[str, Any] = {
        "edit": "move_insert", "timeline": timeline, "of": dict(of), "from": from_, "to": to,
    }  # fmt: skip
    if to_of is not None:
        written["to_of"] = dict(to_of)
    return written


def copy_effects(timeline: str, from_: ChainOf, to: Sequence[ChainOf]) -> dict[str, Any]:
    """The inserts of one chain put in place of all those of others."""
    return {"edit": "copy_effects", "timeline": timeline, "from": dict(from_),
            "to": [dict(one) for one in to]}  # fmt: skip


def clip_gain_keys(
    timeline: str,
    clip: str,
    action: Literal["add", "remove", "move", "set_interp"],
    at: Time,
    *,
    param: AudioParamName = "gain_db",
    value: float | None = None,
    to: Time | None = None,
    interp: KeyInterp | None = None,
) -> dict[str, Any]:
    """A keyframe of the volume (or the pan) of a clip, named by its time ``at`` in its media.

    It is added (at the value there where ``value`` is not given), taken away, moved ``to``
    another time, or given another way to the next.
    """
    written = {"edit": "clip_gain_keys", "timeline": timeline, "clip": clip, "action": action,
               "at": _json(at)}  # fmt: skip
    if param != "gain_db":
        written["param"] = param
    return _set(written, value=value, to=to, interp=interp)


def clip_gain_range(
    timeline: str, clip: str, from_: Time, to: Time, delta_db: float
) -> dict[str, Any]:
    """The volume of a clip raised or lowered between two times of its media."""
    return {"edit": "clip_gain_range", "timeline": timeline, "clip": clip, "from": _json(from_),
            "to": _json(to), "delta_db": delta_db}  # fmt: skip


def nudge_clip_gain(
    timeline: str, clips: Sequence[str], delta_db: float, *, linked: bool = True
) -> dict[str, Any]:
    """The volume of clips of sound moved by ``delta_db``, keyframes and all."""
    return {"edit": "nudge_clip_gain", "timeline": timeline, "clips": list(clips),
            "delta_db": delta_db, "linked": linked}  # fmt: skip


def paste_attributes(
    timeline: str, from_: str, to: Sequence[str], items: Sequence[AttributeItem]
) -> dict[str, Any]:
    """The volume (keyframes and all), the effects or the equalizer of a clip put on others."""
    return {"edit": "paste_attributes", "timeline": timeline, "from": from_, "to": list(to),
            "items": list(items)}  # fmt: skip


def remove_attributes(
    timeline: str, clips: Sequence[str], items: Sequence[AttributeItem]
) -> dict[str, Any]:
    """The volume, the effects or the equalizer of clips put back as a new clip has them."""
    return {"edit": "remove_attributes", "timeline": timeline, "clips": list(clips),
            "items": list(items)}  # fmt: skip


def fade_to_playhead(timeline: str, clips: Sequence[str], side: Edge, at: int) -> dict[str, Any]:
    """Clips faded in from their start to frame ``at``, or out from it to their end."""
    return {"edit": "fade_to_playhead", "timeline": timeline, "clips": list(clips), "side": side,
            "at": at}  # fmt: skip


def set_lane(
    timeline: str, of: ChainOf, path: str, lane: Mapping[str, Any] | None
) -> dict[str, Any]:
    """The lane of the setting ``path`` put in place, or taken away (``None``).

    A lane is written ``{"points": [{"at", "value"}, ...], "kind"?}``.
    """
    written = None if lane is None else dict(lane)
    return {"op": "set_lane", "timeline": timeline, "of": dict(of), "path": path, "lane": written}


def lane_range(
    timeline: str,
    of: ChainOf,
    path: str,
    from_: Time,
    to: Time,
    action: Literal["delete", "cut", "paste", "shift_value", "thin"],
    *,
    points: Sequence[tuple[Time, float]] = (),
    delta: float | None = None,
    tolerance: float | None = None,
) -> dict[str, Any]:
    """A range of a lane taken away, pasted over, raised or lowered, or thinned.

    ``points`` are pasted at times from ``from_``, ``delta`` raises or lowers the values; the
    values outside the range are kept.
    """
    written: dict[str, Any] = {"edit": "lane_range", "timeline": timeline, "of": dict(of),
                               "path": path, "from": _json(from_), "to": _json(to),
                               "action": action}  # fmt: skip
    if points:
        written["points"] = [_point(time, value) for time, value in points]
    return _set(written, delta=delta, tolerance=tolerance)


def lane_points(
    timeline: str,
    of: ChainOf,
    path: str,
    action: Literal["add", "remove", "move"],
    *,
    points: Sequence[tuple[Time, float | None]] = (),
    at: Sequence[Time] = (),
    by: Time | None = None,
    delta: float | None = None,
    grouped: bool = False,
) -> dict[str, Any]:
    """Points of the lane of the setting ``path`` (``fader_db``, ``pan.x``, ``mute``, ...).

    They are added (a point without a value keeps the curve there), or those at the times ``at``
    are taken away, or moved ``by`` a time and ``delta`` of value.
    """
    written: dict[str, Any] = {"edit": "lane_points", "timeline": timeline, "of": dict(of),
                               "path": path, "action": action}  # fmt: skip
    if action == "add":
        written["points"] = [_point(time, value) for time, value in points]
    else:
        written["at"] = [_json(time) for time in at]
    if grouped:
        written["grouped"] = True
    return _set(written, by=by, delta=delta)


def _point(at: Time, value: float | None) -> dict[str, Any]:
    point: dict[str, Any] = {"at": _json(at)}
    if value is not None:
        point["value"] = value
    return point


def lane_draw(
    timeline: str,
    of: ChainOf,
    path: str,
    from_: Time,
    to: Time,
    points: Sequence[tuple[Time, float]],
    *,
    tolerance: float | None = None,
    grouped: bool = False,
) -> dict[str, Any]:
    """Points drawn in place of a range of a lane, thinned; after ``to`` the lane is as it was.

    ``grouped`` draws the lanes of the same setting of the other tracks of an active group too,
    as the engine of plan T16b does; one before it refuses the field.
    """
    written: dict[str, Any] = {
        "edit": "lane_draw",
        "timeline": timeline,
        "of": dict(of),
        "path": path,
        "from": _json(from_),
        "to": _json(to),
        "points": [_point(time, value) for time, value in points],
    }
    if grouped:
        written["grouped"] = True
    return _set(written, tolerance=tolerance)


def clear_lanes(
    timeline: str,
    of: ChainOf,
    *,
    paths: Sequence[str] | None = None,
    then: LaneThen | None = None,
    at: Time | None = None,
) -> dict[str, Any]:
    """The lanes of ``paths``, or all, taken away, their settings left as ``then`` says."""
    written: dict[str, Any] = {"edit": "clear_lanes", "timeline": timeline, "of": dict(of)}
    if paths is not None:
        written["paths"] = list(paths)
    return _set(written, then=then, at=at)


# Photos and albums (schema 6, the Photo page)
#
# A photo is a still of the media pool with versions of its own, each a look: a name, a grade and
# a frame (how it is turned, flipped, straightened and cropped in its own pixels); one of them is
# current. An album lists photos, each once, in the order of a filmstrip. The grade of a photo is
# changed by the operations and edits of grades, with the target ``photo_grade(id)``. The
# engine's ``engine/PROTOCOL.md`` ("Photos") says what each operation does and refuses.

PhotoFlag = Literal["none", "pick", "reject"]
"""Whether a photo is picked or rejected."""

PhotoLabel = Literal[
    "orange", "apricot", "yellow", "lime", "olive", "green", "teal", "navy",
    "blue", "purple", "violet", "pink", "tan", "beige", "brown", "chocolate",
]  # fmt: skip
"""The colour label of a photo: one of the sixteen clip colours of DaVinci Resolve."""

PHOTO_LABELS: Final[tuple[PhotoLabel, ...]] = (
    "orange", "apricot", "yellow", "lime", "olive", "green", "teal", "navy",
    "blue", "purple", "violet", "pink", "tan", "beige", "brown", "chocolate",
)  # fmt: skip
"""The colour labels, in the order of the menu, Orange to Chocolate."""

FIRST_VERSION: Final = "Version 1"
"""The name of the first version of a photo, as DaVinci Resolve names a first version."""


def whole_frame() -> dict[str, Any]:
    """The frame of a new photo: the whole picture, upright, not flipped or straightened."""
    return {
        "crop": None,
        "angle": 0.0,
        "turns": 0,
        "flip_horizontal": False,
        "flip_vertical": False,
    }


def new_look(
    name: str, *, media: str | None = None, live_video: str | None = None
) -> dict[str, Any]:
    """A look named ``name`` that changes nothing: a grade with no node, and the whole picture.

    With ``media`` it starts from that still in place of the photo's own (Apple's render of an
    edit, the JPEG of a pair of RAW and JPEG); with ``live_video`` it plays that video as the
    live part in place of the photo's (Apple's render of the edit of a live photo).
    """
    grade = {"nodes": [], "links": [{"from": "source", "to": "output", "kind": "rgb", "input": 0}]}
    look: dict[str, Any] = {"name": name, "grade": grade, "frame": whole_frame()}
    if media is not None:
        look["media"] = media
    if live_video is not None:
        look["live_video"] = live_video
    return look


def taken(utc: int, offset: int | None = None) -> dict[str, int]:
    """When a photo was taken, set by hand over what its file says.

    ``utc`` is seconds since 1970 in UTC, and ``offset`` the minutes east of UTC of the clock of
    the place (60 for UTC+01:00), where it is known.
    """
    return {"utc": utc} if offset is None else {"utc": utc, "offset": offset}


def location(latitude: float, longitude: float, altitude: float | None = None) -> dict[str, float]:
    """Where a photo was taken: degrees north and east, and metres above the sea if known."""
    place = {"latitude": latitude, "longitude": longitude}
    if altitude is not None:
        place["altitude"] = altitude
    return place


def new_photo(media: str, *, id: str = "", live_video: str | None = None) -> dict[str, Any]:
    """A photo of the still ``media`` as a client adds it.

    It has one version, and is unrated, not flagged and with no label. Its ``id`` is empty for the
    engine to give it one, or a ``$name``. With ``live_video`` it is a live photo, which plays
    that video as its live part.
    """
    photo: dict[str, Any] = {
        "id": id,
        "media": media,
        "versions": [new_look(FIRST_VERSION)],
        "version": 0,
        "rating": 0,
        "flag": "none",
        "label": None,
    }
    if live_video is not None:
        photo["live_video"] = live_video
    return photo


def photo_grade(photo: str) -> dict[str, str]:
    """The ``grade`` target of the current version of a photo, for the operations of grades."""
    return {"level": "photo", "photo": photo}


def layer_grade(photo: str, layer: str) -> dict[str, str]:
    """The ``grade`` target of adjustment layer ``layer`` of the current version of a photo.

    The operations and edits of grades change its grade as they change a photo's: it takes no keys,
    and its first node may be the node of the Photo tab (:func:`set_photo_basic` with ``layer``).
    """
    return {"level": "layer", "photo": photo, "layer": layer}


PHOTO_BASIC: Final[tuple[tuple[str, float, float], ...]] = (
    ("temperature", -100.0, 100.0),
    ("tint", -100.0, 100.0),
    ("exposure", -5.0, 5.0),
    ("contrast", -100.0, 100.0),
    ("highlights", -100.0, 100.0),
    ("shadows", -100.0, 100.0),
    ("whites", -100.0, 100.0),
    ("blacks", -100.0, 100.0),
    ("texture", -100.0, 100.0),
    ("clarity", -100.0, 100.0),
    ("dehaze", -100.0, 100.0),
    ("vibrance", -100.0, 100.0),
    ("saturation", -100.0, 100.0),
)
"""The sliders of the Photo tab, in the order of Lightroom's Basic panel, with their lowest and
highest values: Exposure in stops, the rest from -100 to 100. Each is 0 at first, which changes
nothing (PROTOCOL.md, "The Photo tab")."""


def _sliders(settings: Mapping[str, float]) -> dict[str, float]:
    """The sliders given, checked against their bounds, in the order of the Basic panel.

    Raises:
        ValueError: One is not a slider of the Photo tab, or is out of its bounds.
    """
    bounds = {name: (low, high) for name, low, high in PHOTO_BASIC}
    for name in settings:
        if name not in bounds:
            raise ValueError(
                f"{name} is not a slider of the Photo tab: "
                + ", ".join(name for name, _, _ in PHOTO_BASIC)
            )
    out: dict[str, float] = {}
    for name, low, high in PHOTO_BASIC:
        if name in settings:
            value = float(settings[name])
            if not low <= value <= high:
                raise ValueError(f"{name} is from {low:g} to {high:g}, not {value:g}")
            out[name] = value
    return out


def photo_basic(**settings: float) -> dict[str, float]:
    """The settings of a node of the Photo tab (its ``params``): the sliders given, the others 0.

    Raises:
        ValueError: One is not a slider of the Photo tab, or is out of its bounds.
    """
    return {name: 0.0 for name, _, _ in PHOTO_BASIC} | _sliders(settings)


def set_photo_basic(photo: str, *, layer: str | None = None, **settings: float) -> dict[str, Any]:
    """The edit that the Photo tab sends: the sliders given of a photo, the others kept.

    They are set on the node of the Photo tab of the grade of the current version of ``photo``,
    or, with ``layer``, of the grade of that adjustment layer of it (:func:`layer_grade`); where
    the grade has none, the engine adds it, first, fed by the source, with those sliders and the
    others at 0. It is worked out into one ``add_node`` or one ``set_node``. A drag of a slider
    sends it again and again in a gesture.

    Raises:
        ValueError: No slider is given, one is not a slider of the Photo tab, or one is out of its
            bounds.
    """
    given = _sliders(settings)
    if not given:
        raise ValueError("give one slider of the Photo tab at least, such as exposure=0.5")
    return _set({"edit": "set_photo_basic", "photo": photo, "settings": given}, layer=layer)


PRESET_FULL: Final = 100.0
"""The amount of a preset of the Photo page as it is: all of it."""


def _amount(amount: float) -> float:
    value = float(amount)
    if not 0.0 <= value <= PRESET_FULL:
        raise ValueError(f"an amount is from 0 to 100, not {value:g}")
    return value


def preset_look(
    *, basic: Mapping[str, float] | None = None, grade: Mapping[str, Any] | None = None
) -> dict[str, Any]:
    """The look of a preset of the Photo page.

    It is the sliders of the Photo tab that it sets, each to its value, and the nodes that go after
    a photo's own (a grade from the source to the output).

    Raises:
        ValueError: It sets nothing, or a slider is not one of the Photo tab or out of its
            bounds.
    """
    look: dict[str, Any] = {}
    if basic is not None:
        sliders = _sliders(basic)
        if not sliders:
            raise ValueError("a look sets one slider at least where it sets sliders")
        look["basic"] = sliders
    if grade is not None:
        look["grade"] = dict(grade)
    if not look:
        raise ValueError("a look sets sliders, nodes, or both")
    return look


def apply_photo_preset(
    photos: Sequence[str],
    preset: str,
    look: Mapping[str, Any],
    *,
    name: str = "",
    amount: float = PRESET_FULL,
) -> dict[str, Any]:
    """The edit that applies a preset of the Photo page to the current version of each photo.

    The sliders that its ``look`` sets go from what they are to its values, its nodes go after
    the grade's own, each by the ``amount`` (0 to 100), in place of the last preset applied where
    that one is as it left it; and the version keeps it, so that its amount can be moved again.
    It is one step to undo, however many photos. The engine's ``photo_presets.apply`` makes it of
    a preset of the library by its id.

    Raises:
        ValueError: No photo, one twice, or an amount out of 0 to 100.
    """
    chosen = list(photos)
    if not chosen or len(set(chosen)) != len(chosen):
        raise ValueError("name one photo at least, each once")
    return {
        "edit": "apply_photo_preset",
        "photos": chosen,
        "preset": {"id": preset, "name": name, "look": dict(look)},
        "amount": _amount(amount),
    }


def set_photo_preset_amount(photos: Sequence[str], amount: float) -> dict[str, Any]:
    """The edit that moves the amount of the last preset applied to the current version of photos.

    Each photo has one, as it left it (the engine refuses it otherwise, ``preset_changed``). A
    drag of the amount sends it again and again in a gesture.

    Raises:
        ValueError: No photo, one twice, or an amount out of 0 to 100.
    """
    chosen = list(photos)
    if not chosen or len(set(chosen)) != len(chosen):
        raise ValueError("name one photo at least, each once")
    return {"edit": "set_photo_preset_amount", "photos": chosen, "amount": _amount(amount)}


PHOTO_SETTING_PARTS: Final[tuple[str, ...]] = (
    "frame",
    "basic",
    "grade",
    "preset",
    "raw",
    "lens",
    "effects",
    "beauty",
    "reshape",
    "rating",
    "flag",
    "label",
    "keywords",
    "title",
    "caption",
)
"""The parts of the settings of a photo that ``paste_photo_settings`` pastes, in the order of the
dialog of Copy Settings (PROTOCOL.md, "Copying the settings of photos")."""

_LOOK_PARTS: Final = ("basic", "grade", "preset")

_BEAUTY_OWN: Final = ("kind", "analysis", "faces", "spots", "rejected")
"""What copied settings leave out of a beauty layer's content: its kind, and what is of its own
picture (its analysis, its faces, its spots and those taken away)."""

_RESHAPE_OWN: Final = ("kind", "analysis", "faces", "band", "person")
"""What copied settings leave out of a reshape layer's content: its kind, and what is of its own
picture (its analysis, its faces, the band of its legs and its person)."""


def _layer_settings(
    look: Mapping[str, Any], kind: str, own: Sequence[str]
) -> dict[str, Any] | None:
    """The settings of the layer of ``kind`` of ``look`` without ``own``; none where it has none."""
    layers: Sequence[Mapping[str, Any]] = look.get("layers") or []
    for layer in layers:
        content: Mapping[str, Any] = layer["content"]
        if content.get("kind") == kind:
            return {key: copy.deepcopy(value) for key, value in content.items() if key not in own}
    return None


def _parts(parts: Iterable[str]) -> list[str]:
    chosen = list(dict.fromkeys(parts))
    wrong = [part for part in chosen if part not in PHOTO_SETTING_PARTS]
    if wrong:
        raise ValueError(
            f"{', '.join(wrong)} is not a part of the settings of a photo: "
            + ", ".join(PHOTO_SETTING_PARTS)
        )
    return chosen


def _slider_names(sliders: Iterable[str] | None) -> list[str]:
    names = [name for name, _, _ in PHOTO_BASIC]
    if sliders is None:
        return names
    given = set(sliders)
    wrong = given - set(names)
    if wrong:
        raise ValueError(
            f"{', '.join(sorted(wrong))} is not a slider of the Photo tab: " + ", ".join(names)
        )
    return [name for name in names if name in given]


def without_photo_node(grade: Mapping[str, Any]) -> dict[str, Any]:
    """A grade without its node of the Photo tab: what came into it linked into what it fed.

    It is what Copy Settings copies of a photo's grade as the nodes after its node of the Photo
    tab (``Grade::without_photo_node`` of the engine).
    """
    nodes = list(grade.get("nodes", []))
    links = list(grade.get("links", []))
    tab = nodes[0] if nodes and nodes[0].get("kind") == "photo" else None
    if tab is None:
        return {"nodes": nodes, "links": links}
    into = next(
        (
            link["from"]
            for link in links
            if link["to"] == tab["id"] and link["kind"] == "rgb" and link["input"] == 0
        ),
        None,
    )
    kept = [link for link in links if tab["id"] not in (link["from"], link["to"])]
    if into is not None:
        kept += [
            {**link, "from": into}
            for link in links
            if link["from"] == tab["id"] and link["kind"] == "rgb"
        ]
    kept.sort(key=lambda link: (link["to"], link["kind"] != "rgb", link["input"]))
    return {"nodes": nodes[1:], "links": kept}


def photo_settings(
    photo: Mapping[str, Any],
    *,
    upright: tuple[int, int] | None = None,
    parts: Iterable[str] = _LOOK_PARTS,
    sliders: Iterable[str] | None = None,
) -> dict[str, Any]:
    """What Copy Settings copies of the parts named of the current version of ``photo``.

    ``photo`` is a photo of the project as the engine writes it. ``frame`` is its frame with the
    size of its canvas, which ``upright`` (the width and height of its picture as its media is
    shown) gives where it has a crop; ``basic`` the sliders named (every one where ``sliders`` is
    none), each 0 where the grade has no node of the Photo tab; ``grade`` its nodes after the node
    of the Photo tab; ``preset`` the last preset applied to it, where there is one, which can be
    moved where it is pasted where it was as it left it and its sliders and its nodes are pasted
    with it; ``raw`` how its camera raw is developed (none where the version sets nothing, as its
    file says); ``lens`` and ``effects`` its lens corrections and its effects, whole (none where
    it has none); ``beauty`` and ``reshape`` the settings of its beauty and its reshape layer,
    without what is of its own picture (none where it has none; the reshaping is a deformation,
    copied only where it is named); and what is written of it. :func:`paste_photo_settings` pastes
    them.

    Raises:
        ValueError: A part or a slider is not one, or the photo has a crop and no ``upright``.
    """
    chosen = _parts(parts)
    look = photo["versions"][photo["version"]]
    grade = look["grade"]
    settings: dict[str, Any] = {}
    if "frame" in chosen:
        frame = dict(look["frame"])
        if frame.get("crop") is not None:
            if upright is None:
                raise ValueError("give the upright size of the picture of a photo that has a crop")
            width, height = upright
            turned = frame.get("turns", 0) % 2 == 1
            frame["canvas"] = {
                "width": float(height if turned else width),
                "height": float(width if turned else height),
            }
        settings["frame"] = frame
    if "basic" in chosen:
        nodes = grade.get("nodes", [])
        params: Mapping[str, float] = (
            nodes[0]["params"] if nodes and nodes[0].get("kind") == "photo" else {}
        )
        settings["basic"] = {name: float(params.get(name, 0.0)) for name in _slider_names(sliders)}
    if "grade" in chosen:
        settings["grade"] = without_photo_node(grade)
    if "preset" in chosen and look.get("preset") is not None:
        settings["preset"] = dict(look["preset"])
    if "raw" in chosen:
        settings["raw"] = dict(look["raw"]) if look.get("raw") else None
    for part in ("lens", "effects"):
        if part in chosen:
            settings[part] = copy.deepcopy(look[part]) if look.get(part) is not None else None
    if "beauty" in chosen:
        settings["beauty"] = _layer_settings(look, "beauty", _BEAUTY_OWN)
    if "reshape" in chosen:
        settings["reshape"] = _layer_settings(look, "reshape", _RESHAPE_OWN)
    for part in ("rating", "flag", "label"):
        if part in chosen:
            settings[part] = photo.get(part)
    if "keywords" in chosen:
        settings["keywords"] = list(photo.get("keywords", []))
    for part in ("title", "caption"):
        if part in chosen:
            settings[part] = photo.get(part, "")
    return settings


def reset_photo_settings(
    parts: Iterable[str] = PHOTO_SETTING_PARTS, *, sliders: Iterable[str] | None = None
) -> dict[str, Any]:
    """The settings of the parts named of a photo that nobody touched: what Reset Settings pastes.

    They are the whole picture, the sliders named (every one where ``sliders`` is none) at 0, no
    node after the node of the Photo tab, the last preset taken away, the camera raw developed as
    its file says, no lens corrections, effects, beauty layer or reshape layer, and no rating,
    flag, label, keywords, title or caption.

    Raises:
        ValueError: A part or a slider is not one.
    """
    chosen = _parts(parts)
    neutral: dict[str, Any] = {
        "frame": whole_frame(),
        "basic": dict.fromkeys(_slider_names(sliders), 0.0),
        "grade": {
            "nodes": [],
            "links": [{"from": "source", "to": "output", "kind": "rgb", "input": 0}],
        },
        "preset": None,
        "raw": None,
        "lens": None,
        "effects": None,
        "beauty": None,
        "reshape": None,
        "rating": 0,
        "flag": "none",
        "label": None,
        "keywords": [],
        "title": "",
        "caption": "",
    }
    return {part: neutral[part] for part in PHOTO_SETTING_PARTS if part in chosen}


def paste_photo_settings(photos: Sequence[str], settings: Mapping[str, Any]) -> dict[str, Any]:
    """The edit that pastes settings onto the current version of each photo, each part given whole.

    Copy Settings and Paste Settings, Sync Settings (those of the current photo onto the others
    chosen) and Reset Settings (:func:`reset_photo_settings`) of the Photo page all send it. A crop
    goes where it lay, of its own shape, on a picture of another size; the nodes go after each
    photo's own node of the Photo tab; ``preset`` ``None`` takes the last preset away. It is one
    step to undo, however many photos (:func:`photo_settings` makes the settings of a photo).

    Raises:
        ValueError: No photo, one twice, no part, a part that is not one, or a slider out of its
            bounds.
    """
    chosen = list(photos)
    if not chosen or len(set(chosen)) != len(chosen):
        raise ValueError("name one photo at least, each once")
    given = dict(settings)
    if not given:
        raise ValueError(
            "give one part of the settings at least: " + ", ".join(PHOTO_SETTING_PARTS)
        )
    _parts(given)
    if "basic" in given:
        given["basic"] = _sliders(given["basic"])
        if not given["basic"]:
            raise ValueError("give one slider of the Photo tab at least where sliders are given")
    return {"edit": "paste_photo_settings", "photos": chosen, "settings": given}


def add_photos(
    media: Sequence[str],
    *,
    album: str | None = None,
    at: int | None = None,
    names: Sequence[str] | None = None,
) -> dict[str, Any]:
    """A photo of each of the stills ``media``, in their order, at the end of the project's.

    With ``album``, they go into it in a row from ``at`` (its end where none). ``names`` gives the
    photos ``$names`` that later operations of the transaction name them by.

    Raises:
        ValueError: ``names`` is not one name for each photo.
    """
    ids = list(names) if names is not None else ["" for _ in media]
    if len(ids) != len(media):
        raise ValueError("give one name for each photo")
    photos: list[dict[str, Any]] = []
    for k, (one, id) in enumerate(zip(media, ids, strict=True)):
        placed: dict[str, Any] = {"photo": new_photo(one, id=id)}
        if album is not None:
            placed["albums"] = [{"album": album} if at is None else {"album": album, "at": at + k}]
        photos.append(placed)
    return {"op": "add_photos", "photos": photos}


def remove_photos(photos: Sequence[str]) -> dict[str, Any]:
    """Photos taken away from the project and from every album; their media stays."""
    return {"op": "remove_photos", "photos": list(photos)}


def set_photos(
    photos: Sequence[str],
    *,
    rating: int | None = None,
    flag: PhotoFlag | None = None,
    label: PhotoLabel | _Kept | None = LEFT_OUT,
    keywords: Sequence[str] | None = None,
    title: str | None = None,
    caption: str | None = None,
    time: Mapping[str, int] | _Kept | None = LEFT_OUT,
    place: Mapping[str, float] | _Kept | None = LEFT_OUT,
    live_video: str | _Kept | None = LEFT_OUT,
) -> dict[str, Any]:
    """The settings given of several photos at once, each the same.

    The rating is of 0 to 5 stars; ``keywords`` is the whole list, ``[]`` for none, and
    ``title`` and ``caption`` ``""`` for none; ``time`` (:func:`taken`) and ``place``
    (:func:`location`) win over what the file says, and ``None`` gives it back; ``None`` takes
    the label or the live video away. A setting left out stays as it is.
    """
    return {
        "op": "set_photos",
        "photos": [
            _given(
                _set(
                    {"id": id},
                    rating=rating,
                    flag=flag,
                    keywords=None if keywords is None else list(keywords),
                    title=title,
                    caption=caption,
                ),
                label=label,
                time=None if time is None else time if time is LEFT_OUT else dict(time),
                place=None if place is None else place if place is LEFT_OUT else dict(place),
                live_video=live_video,
            )
            for id in photos
        ],
    }


def set_photo_frame(
    photo: str,
    *,
    crop: tuple[float, float, float, float] | None = None,
    angle: float = 0.0,
    turns: int = 0,
    flip_horizontal: bool = False,
    flip_vertical: bool = False,
) -> dict[str, Any]:
    """The frame of the current version of a photo, whole.

    The picture is turned by ``turns`` quarter turns clockwise, flipped, straightened by ``angle``
    degrees clockwise (-45 to 45), and cropped to ``crop`` (x, y, width, height in pixels of the
    turned picture), or not where it is none.
    """
    frame: dict[str, Any] = {
        "crop": None,
        "angle": angle,
        "turns": turns,
        "flip_horizontal": flip_horizontal,
        "flip_vertical": flip_vertical,
    }
    if crop is not None:
        x, y, width, height = crop
        frame["crop"] = {"x": x, "y": y, "width": width, "height": height}
    return {"op": "set_photo_frame", "photo": photo, "frame": frame}


LENS_BOUNDS: Final[dict[str, tuple[float, float]]] = {
    "distortion": (0.0, 2.0),
    "tca": (0.0, 2.0),
    "vignetting": (0.0, 2.0),
    "manual_distortion": (-1.0, 1.0),
    "manual_vignetting": (-1.0, 1.0),
    "vertical": (-1.0, 1.0),
    "horizontal": (-1.0, 1.0),
    "rotate": (-10.0, 10.0),
    "scale": (0.5, 1.5),
    "aspect": (-1.0, 1.0),
}
"""The bounds of the settings of the lens corrections of a photo, as the engine checks them: the
amounts of the profile from 0 to 2 (1 as measured), one's own and the Transform from -1 to 1, its
Rotate in degrees and its Scale a factor."""


def photo_lens(
    *,
    profile: str | tuple[str, str] = "auto",
    distortion: float = 1.0,
    tca: float = 1.0,
    vignetting: float = 1.0,
    manual_distortion: float = 0.0,
    manual_vignetting: float = 0.0,
    vertical: float = 0.0,
    horizontal: float = 0.0,
    rotate: float = 0.0,
    scale: float = 1.0,
    aspect: float = 0.0,
) -> dict[str, Any]:
    """The whole lens corrections of a version of a photo, as Lightroom sets them.

    ``profile`` is ``"auto"`` (the profile that the file leads to: of the Lensfun database that is
    installed, else what a DNG holds), ``"none"``, or the maker and the model of a lens of the
    database, as ``photo.lens`` lists them. ``distortion``, ``tca`` (lateral chromatic aberration)
    and ``vignetting`` are how much of the profile's corrections are taken out; the manual ones are
    one's own (more than 0 takes out barrel distortion, lightens the corners); the rest is the
    Transform of the perspective.

    Raises:
        ValueError: The profile is none of these, or a setting is out of its bounds.
    """
    given = {
        "distortion": distortion,
        "tca": tca,
        "vignetting": vignetting,
        "manual_distortion": manual_distortion,
        "manual_vignetting": manual_vignetting,
        "vertical": vertical,
        "horizontal": horizontal,
        "rotate": rotate,
        "scale": scale,
        "aspect": aspect,
    }
    checked: dict[str, float] = {}
    for name, value in given.items():
        low, high = LENS_BOUNDS[name]
        if not low <= float(value) <= high:
            raise ValueError(f"{name} is from {low:g} to {high:g}, not {float(value):g}")
        checked[name] = float(value)
    if isinstance(profile, tuple):
        maker, model = profile
        if not model.strip():
            raise ValueError(
                "a profile named is a maker and a model, such as ('Canon', 'Canon EF 50mm f/1.8')"
            )
        named: dict[str, str] = {"kind": "named", "maker": maker, "model": model}
    elif profile in ("auto", "none"):
        named = {"kind": profile}
    else:
        raise ValueError(f"the profile is 'auto', 'none' or (maker, model), not {profile!r}")
    transform = {
        name: checked[name] for name in ("vertical", "horizontal", "rotate", "scale", "aspect")
    }
    return {
        "profile": named,
        "distortion": checked["distortion"],
        "tca": checked["tca"],
        "vignetting": checked["vignetting"],
        "manual_distortion": checked["manual_distortion"],
        "manual_vignetting": checked["manual_vignetting"],
        "transform": transform,
    }


def set_photo_lens(photo: str, lens: Mapping[str, Any] | None) -> dict[str, Any]:
    """The lens corrections of the current version of a photo, whole, or none.

    The lens is one of :func:`photo_lens`; with ``None`` the photo is drawn as it was before any
    was set.
    """
    return {"op": "set_photo_lens", "photo": photo, "lens": None if lens is None else dict(lens)}


def add_version(
    photo: str, *, look: Mapping[str, Any] | None = None, index: int | None = None
) -> dict[str, Any]:
    """A version of a photo at ``index`` (the end where none).

    It is ``look``, or a copy of the current one named ``Version N``. The current version stays
    the current one.
    """
    written: dict[str, Any] = {"op": "add_version", "photo": photo}
    if look is not None:
        written["look"] = dict(look)
    return _set(written, index=index)


def remove_version(photo: str, index: int) -> dict[str, Any]:
    """A version of a photo that is not its current one, taken away."""
    return {"op": "remove_version", "photo": photo, "index": index}


def rename_version(photo: str, index: int, name: str) -> dict[str, Any]:
    """A version of a photo renamed."""
    return {"op": "set_version", "photo": photo, "index": index, "name": name}


def set_version(
    photo: str,
    index: int,
    *,
    name: str | None = None,
    media: str | _Kept | None = LEFT_OUT,
    live_video: str | _Kept | None = LEFT_OUT,
    preset: Mapping[str, Any] | _Kept | None = LEFT_OUT,
) -> dict[str, Any]:
    """The settings given of a version of a photo.

    They are its name, the still that it starts from (``None``: the photo's own; its frame is to
    be one of that picture), the video that it plays as the live part (``None``: the photo's),
    and the last preset of the Photo page applied to it, whole (``None``: none).
    """
    written = _set({"op": "set_version", "photo": photo, "index": index}, name=name)
    kept = dict(preset) if isinstance(preset, Mapping) else preset
    return _given(written, media=media, live_video=live_video, preset=kept)


def choose_version(photo: str, index: int) -> dict[str, Any]:
    """The current version of a photo: the one that it shows and that its grade is."""
    return {"op": "choose_version", "photo": photo, "index": index}


def set_photo_raw(photo: str, raw: Mapping[str, float | bool | str] | None) -> dict[str, Any]:
    """How the current version of a photo develops the camera raw that it starts from, whole.

    ``raw`` holds values by the ids of the settings that ``raw.get`` lists for the photo
    (``white_balance``, ``temperature``, ``tint``, ``exposure``, ``highlight_recovery``,
    ``debayer``); none, or no setting, develops it as its file says.
    """
    return {"op": "set_photo_raw", "photo": photo, "raw": None if raw is None else dict(raw)}


def add_album(
    name: str,
    *,
    photos: Sequence[str] = (),
    parent: str | None = None,
    id: str = "",
    index: int | None = None,
) -> dict[str, Any]:
    """An album of photos of the project, each once, inside ``parent`` or at the top level.

    It goes at ``index`` among the albums there, or after them. Its ``id`` may be a ``$name``,
    and ``parent`` one given by an operation before it: a folder of Apple Photos is added so,
    then each album inside it with the folder's name as its ``parent``.
    """
    album: dict[str, Any] = {"id": id, "name": name, "photos": list(photos)}
    if parent is not None:
        album["parent"] = parent
    return _set({"op": "add_album", "album": album}, index=index)


def remove_album(id: str) -> dict[str, Any]:
    """An album taken away with the albums inside it; their photos stay in the project."""
    return {"op": "remove_album", "id": id}


def set_album(
    id: str, *, name: str | None = None, photos: Sequence[str] | None = None
) -> dict[str, Any]:
    """The settings of an album that are given: its name, or its photos, whole, in order."""
    return _set(
        {"op": "set_album", "id": id}, name=name, photos=None if photos is None else list(photos)
    )


def move_album(id: str, index: int, *, parent: str | _Kept | None = LEFT_OUT) -> dict[str, Any]:
    """An album moved, with the albums inside it, to ``index`` among the albums beside it.

    It goes inside ``parent``, or to the top level where it is ``None``; left out, it stays
    inside the album that it is in.
    """
    return _given({"op": "move_album", "id": id}, parent=parent) | {"index": index}


def put_photos(album: str, photos: Sequence[str], *, at: int | None = None) -> dict[str, Any]:
    """Photos that an album does not hold, put into it in a row from ``at`` (its end if none)."""
    return _set({"op": "put_photos", "album": album, "photos": list(photos)}, at=at)


def take_photos(album: str, photos: Sequence[str]) -> dict[str, Any]:
    """Photos taken out of an album; they stay in the project."""
    return {"op": "take_photos", "album": album, "photos": list(photos)}


def move_photos(album: str, photos: Sequence[str], at: int) -> dict[str, Any]:
    """Photos of an album moved, in their order, to ``at`` of its list as it is without them."""
    return {"op": "move_photos", "album": album, "photos": list(photos), "at": at}


# The layers, the selection and the effects of a version of a photo (PROTOCOL.md, "Layers of
# photos")
#
# A version may hold a stack of layers above its picture: pixel layers, adjustment layers (a grade
# done to what is below them), skin smoothing, liquify, beauty and reshape layers, and the grade
# layer, where the version's own grade is done; the layers below the grade layer are graded with
# the picture, and only pixel layers lie above it. A version may also hold what is selected of its
# picture and its effects. A bitmap (the pixels of a pixel layer, a mask, a selection, the field
# of a liquify layer) is a set of tiles of the project's pixel store, named by its hash of 64
# hexadecimal digits; the engine's ``photo.empty`` makes the empty one that a new pixel or liquify
# layer, or a mask, starts from.

GRADE_LAYER: Final = "grade"
"""The id of the grade layer of every stack of layers."""

IDENTITY_TRANSFORM: Final[tuple[float, ...]] = (1.0, 0.0, 0.0, 1.0, 0.0, 0.0)
"""The affine map ``[a, b, c, d, e, f]`` that leaves a pixel layer where it is: not written."""

SMOOTH_BOUNDS: Final[dict[str, tuple[float, float]]] = {
    "strength": (0.0, 1.0),
    "texture": (0.0, 1.0),
    "radius": (0.5, 500.0),
}
"""The bounds of the settings of a layer of skin smoothing, as the engine checks them: its
strength and how much of the fine texture it keeps as shares, and its radius in pixels of the
picture."""


def _no_node() -> dict[str, Any]:
    return {"nodes": [], "links": [{"from": "source", "to": "output", "kind": "rgb", "input": 0}]}


def _layer(content: dict[str, Any], name: str) -> dict[str, Any]:
    """A layer of ``content`` with an empty id, which the engine fills in, named ``name``."""
    layer: dict[str, Any] = {"id": "", "content": content}
    if name:
        layer["name"] = name
    return layer


def pixel_layer(
    pixels: str,
    *,
    name: str = "",
    transform: Sequence[float] | None = None,
    retouch: bool = False,
) -> dict[str, Any]:
    """A pixel layer of the set ``pixels`` (tiles of ``rgba16f``, of any size), to be added.

    ``transform`` is the affine map ``[a, b, c, d, e, f]`` of its pixels to the picture's
    (x' = a*x + c*y + e, y' = b*x + d*y + f), the identity where it is none; ``retouch`` marks the
    layer that the retouching tools paint into.

    Raises:
        ValueError: The transform is not six numbers.
    """
    content: dict[str, Any] = {"kind": "pixel", "pixels": pixels}
    if transform is not None:
        placed = tuple(float(value) for value in transform)
        if len(placed) != len(IDENTITY_TRANSFORM):
            raise ValueError(f"a transform is six numbers [a, b, c, d, e, f], not {len(placed)}")
        if placed != IDENTITY_TRANSFORM:
            content["transform"] = list(placed)
    if retouch:
        content["retouch"] = True
    return _layer(content, name)


def adjust_layer(grade: Mapping[str, Any] | None = None, *, name: str = "") -> dict[str, Any]:
    """An adjustment layer, to be added: ``grade`` done to what is below it (none: no node).

    Its grade is changed afterwards by the operations and edits of grades with the target
    :func:`layer_grade`, as a photo's is; its first node may be the node of the Photo tab.
    """
    return _layer({"kind": "adjust", "grade": _no_node() if grade is None else dict(grade)}, name)


def smooth_layer(
    *, strength: float = 0.35, texture: float = 1.0, radius: float = 20.0, name: str = ""
) -> dict[str, Any]:
    """A layer of skin smoothing by frequency separation, done to what is below it, to be added.

    ``strength`` is how much of the middle frequencies it takes away and ``texture`` how much of
    the fine texture it keeps (1: all of it), each from 0 to 1; ``radius`` is the scale of its low
    pass in pixels of the picture (0.5 to 500). A mask keeps it to the skin.

    Raises:
        ValueError: A setting is out of its bounds.
    """
    given = {"strength": strength, "texture": texture, "radius": radius}
    checked: dict[str, float] = {}
    for key, value in given.items():
        low, high = SMOOTH_BOUNDS[key]
        if not low <= float(value) <= high:
            raise ValueError(f"{key} is from {low:g} to {high:g}, not {float(value):g}")
        checked[key] = float(value)
    return _layer({"kind": "smooth", **checked}, name)


def liquify_layer(field: str, *, freeze: str | None = None, name: str = "") -> dict[str, Any]:
    """A liquify layer, to be added: the field ``field`` warps what is below it.

    The field is a set of ``rg16f`` of cells of 4 pixels of the picture, and ``freeze`` one of
    ``r8`` of the same cells: what the tools of liquify may not move.
    """
    content: dict[str, Any] = {"kind": "liquify", "field": field}
    if freeze is not None:
        content["freeze"] = freeze
    return _layer(content, name)


def layer_mask(pixels: str, *, enabled: bool = True) -> dict[str, Any]:
    """The mask of a layer: the set ``pixels`` (``r8`` of the picture's size, 255 showing it).

    One that is not ``enabled`` draws the layer as if it had none. A selection is a mask as it is:
    ``layer_mask(selection["mask"])``.
    """
    return {"pixels": pixels} if enabled else {"pixels": pixels, "enabled": False}


def add_layer(photo: str, layer: Mapping[str, Any], *, index: int | None = None) -> dict[str, Any]:
    """A layer added to the current version of a photo.

    It goes at ``index`` of the layers as they are once it is in, or, where none is given, where
    the engine puts a layer of its kind: a beauty layer at the bottom, a reshape layer right above
    it, the layer of the retouching tools right below the lowest liquify or reshape layer, and any
    other right below the grade layer. A version of no layer gets the grade layer with it. A layer
    of :func:`pixel_layer`, :func:`adjust_layer`, :func:`smooth_layer` or :func:`liquify_layer` has
    an empty id, which the engine fills in; a copy of a layer is added so.
    """
    return _set({"op": "add_layer", "photo": photo, "layer": dict(layer)}, index=index)


def remove_layer(photo: str, layer: str) -> dict[str, Any]:
    """A layer that is not the grade layer, taken away from the current version of a photo.

    Where the grade layer is then left alone and shown, the version has no layers again.
    """
    return {"op": "remove_layer", "photo": photo, "layer": layer}


def set_layer(
    photo: str,
    layer: str,
    *,
    name: str | None = None,
    opacity: float | None = None,
    blend: Composite | None = None,
    visible: bool | None = None,
    locked: bool | None = None,
    mask: Mapping[str, Any] | _Kept | None = LEFT_OUT,
    content: Mapping[str, Any] | None = None,
) -> dict[str, Any]:
    """The settings given of a layer of the current version of a photo, the others kept.

    They are its ``name`` (``""`` for none), its ``opacity`` (0 to 1), how it is laid over what is
    below it (``blend``), whether it is ``visible`` and ``locked``, its ``mask`` (one of
    :func:`layer_mask`; ``None`` takes it away), and its ``content``, whole, of its own kind (one
    of a beauty or reshape layer with no analysis keeps the layer's own). The grade layer takes
    ``visible`` alone, and a locked layer no mask, opacity, blend or content. A drag of the opacity
    sends it again and again in a gesture.

    Raises:
        ValueError: The opacity is not from 0 to 1.
    """
    if opacity is not None and not 0.0 <= float(opacity) <= 1.0:
        raise ValueError(f"opacity is from 0 to 1, not {float(opacity):g}")
    written = _set(
        {"op": "set_layer", "photo": photo, "layer": layer},
        name=name,
        opacity=None if opacity is None else float(opacity),
        blend=blend,
        visible=visible,
        locked=locked,
        content=None if content is None else dict(content),
    )
    return _given(written, mask=dict(mask) if isinstance(mask, Mapping) else mask)


def move_layer(photo: str, layer: str, index: int) -> dict[str, Any]:
    """A layer of the current version of a photo moved to ``index`` of its layers without it.

    The grade layer moves as any other, so long as only pixel layers are then above it.
    """
    return {"op": "move_layer", "photo": photo, "layer": layer, "index": index}


def set_photo_selection(photo: str, mask: str | None) -> dict[str, Any]:
    """What is selected of the current version of a photo, whole: the set ``mask``, or nothing.

    The set is of ``r8``, of the size of the picture, 255 selected; ``None`` selects nothing. The
    engine's ``photo.select`` makes one of shapes, of a colour or of a layer.
    """
    selection = None if mask is None else {"mask": mask}
    return {"op": "set_photo_selection", "photo": photo, "selection": selection}


def set_photo_effects(photo: str, effects: Mapping[str, Any] | None) -> dict[str, Any]:
    """The effects and detail of the current version of a photo, whole, or none.

    ``effects`` holds the groups that are set, each whole: ``sharpen`` (``amount`` 0 to 1.5,
    ``radius`` 0.5 to 3 pixels of the output, ``detail`` and ``masking`` 0 to 1), ``noise``
    (``luminance``, ``luminance_detail``, ``luminance_contrast``, ``color``, ``color_detail`` and
    ``color_smoothness``, each 0 to 1), ``vignette`` (``style`` ``highlight_priority``,
    ``color_priority`` or ``paint_overlay``, ``amount`` and ``roundness`` -1 to 1, ``midpoint``,
    ``feather`` and ``highlights`` 0 to 1) and ``grain`` (``amount``, ``size`` and ``roughness`` 0
    to 1). A group that is ``None`` is not set, and effects of no group are none.
    """
    groups: dict[str, Any] = {}
    if effects is not None:
        groups = {key: value for key, value in effects.items() if value is not None}
    return {"op": "set_photo_effects", "photo": photo, "effects": groups or None}


# The AI features of video (PROTOCOL.md, "Operations of video AI")
#
# What media, a clip, a track and the project hold of them. A setting that is left out
# (:data:`LEFT_OUT`) stays as it is and one that is ``None`` is taken away; a list is given
# whole, and an empty one is none. The values are plain JSON, as the engine writes them
# (``crates/model/src/ai.rs`` and its neighbours); the engine checks them. Speakers and people
# are given their ids by whoever adds them (``sp-`` or ``pe-`` and 8 hexadecimal digits), a smart
# bin by the engine (``f`` and a number) where it comes with none.


def set_media_ai(
    id: str,
    *,
    transcript: Mapping[str, Any] | _Kept | None = LEFT_OUT,
    people: Sequence[str] | None = None,
    sound: Mapping[str, Any] | _Kept | None = LEFT_OUT,
    beats: Mapping[str, Any] | _Kept | None = LEFT_OUT,
    super_scale: Mapping[str, Any] | _Kept | None = LEFT_OUT,
    scaled: Mapping[str, Any] | _Kept | None = LEFT_OUT,
) -> dict[str, Any]:
    """What media holds of the AI features, each setting that is given.

    ``transcript`` names a transcript of the pixel store (``{digest, language, engine, of,
    speakers?}``); ``people`` the named people of the project seen in it, each once, in the
    order of the list of the project; ``sound`` the class of its sound (``{category, labels?,
    model}``, ``"model": "manual"`` where it is set by hand); ``beats`` its beats (``{digest,
    bpm, meter, model}``); ``super_scale`` its Super Scale (``{factor, enhanced?, sharpness,
    noise}``). ``scaled`` is the file that Super Scale made of it, which the engine records
    itself. Giving nothing is refused as ``empty``.
    """
    written = _given(
        {"op": "set_media_ai", "id": id},
        transcript=_whole(transcript),
        sound=_whole(sound),
        beats=_whole(beats),
        super_scale=_whole(super_scale),
        scaled=_whole(scaled),
    )
    if people is not None:
        written["people"] = list(people)
    return written


def set_clip_ai(
    timeline: str,
    clip: str,
    *,
    motion: Mapping[str, Any] | _Kept | None = LEFT_OUT,
    sound: Mapping[str, Any] | _Kept | None = LEFT_OUT,
) -> dict[str, Any]:
    """What a clip sets of the AI features, each setting that is given.

    ``motion`` is its Motion Estimation and Motion Range (``{estimation?, range?}``), of a clip
    of a track of picture; ``sound`` its sound by models (``{voice_isolation?,
    dialogue_leveler?, dialogue_separator?, music_remixer?}``), of a clip of sound. A clip that
    sets none follows the project, and its track.
    """
    return _given(
        {"op": "set_clip_ai", "timeline": timeline, "clip": clip},
        motion=_whole(motion),
        sound=_whole(sound),
    )


def set_project_ai(
    *,
    speakers: Sequence[Mapping[str, Any]] | None = None,
    voices: str | _Kept | None = LEFT_OUT,
    people: Sequence[Mapping[str, Any]] | None = None,
    faces: str | _Kept | None = LEFT_OUT,
    subtitles: Mapping[str, Any] | None = None,
    speaker_detection: bool | None = None,
    auto_bins: Mapping[str, bool] | None = None,
    frame_interpolation: Mapping[str, str] | None = None,
    output_super_scale: Mapping[str, Any] | _Kept | None = LEFT_OUT,
) -> dict[str, Any]:
    """What the project holds of the AI features, each setting that is given, whole.

    ``speakers`` (``{id, name?}``) and ``people`` (``{id, name?, role?}``) are the lists whole:
    a person that media names stays (``in_use``). ``voices`` and ``faces`` are digests of
    analyses of the pixel store. ``subtitles`` are the Subtitles and Transcription settings
    (``{max_line, min_duration_ms, max_per_second, lines, gap_frames, language?}``);
    ``speaker_detection`` is Speaker Detection; ``auto_bins`` the Automatic Smart Bins
    (``{people?, sound?}``); ``frame_interpolation`` the motion of clips that set none
    (``{motion?, range?}``); ``output_super_scale`` the Super Scale of Output Scaling
    (``{mode, enhanced?, sharpness, noise}``). Its smart bins are set by :func:`add_smart_bin`,
    :func:`set_smart_bin` and :func:`remove_smart_bin`.
    """
    written = _given(
        {"op": "set_project_ai"},
        voices=voices,
        faces=faces,
        output_super_scale=_whole(output_super_scale),
    )
    if speakers is not None:
        written["speakers"] = [dict(one) for one in speakers]
    if people is not None:
        written["people"] = [dict(one) for one in people]
    if subtitles is not None:
        written["subtitles"] = dict(subtitles)
    if speaker_detection is not None:
        written["speaker_detection"] = speaker_detection
    if auto_bins is not None:
        written["auto_bins"] = dict(auto_bins)
    if frame_interpolation is not None:
        written["frame_interpolation"] = dict(frame_interpolation)
    return written


def set_speaker(id: str, name: str) -> dict[str, Any]:
    """The name of a speaker of the project: empty for its default one, Speaker 1 and on."""
    return {"op": "set_speaker", "id": id, "name": name}


def set_person(id: str, *, name: str | None = None, role: str | None = None) -> dict[str, Any]:
    """The name and the role of a person of the project that are given: empty for none.

    A person who is not named writes no keyword on the media that it is seen in.
    """
    return _set({"op": "set_person", "id": id}, name=name, role=role)


def add_smart_bin(
    name: str,
    rules: Sequence[Mapping[str, str]],
    *,
    id: str = "",
    match_all: bool = True,
    index: int | None = None,
) -> dict[str, Any]:
    """A smart bin of the media pool, of the media that its rules take, at ``index`` of them.

    Each rule is ``{field, test, value}``: a ``field`` of media (``name``, ``people``,
    ``sound_category``, ``transcript``, ``duration``, ...), a ``test`` (``is``, ``is_not``,
    ``contains``, ``excludes``, ``starts_with``, ``above``, ``below``) and a text of 0 to 200
    characters. With ``match_all`` every rule must hold, else any. Its ``id`` may be a
    ``$name``; with none the engine gives it ``f`` and a number.
    """
    bin: dict[str, Any] = {"id": id, "name": name}
    if not match_all:
        bin["all"] = False
    bin["rules"] = [dict(rule) for rule in rules]
    written: dict[str, Any] = {"op": "add_smart_bin", "bin": bin}
    if index is not None:
        written["index"] = index
    return written


def remove_smart_bin(id: str) -> dict[str, Any]:
    """A smart bin is taken away; the media that it took stay where they are."""
    return {"op": "remove_smart_bin", "id": id}


def set_smart_bin(
    id: str,
    *,
    name: str | None = None,
    match_all: bool | None = None,
    rules: Sequence[Mapping[str, str]] | None = None,
) -> dict[str, Any]:
    """The name, the matching and the rules of a smart bin that are given, the rules whole."""
    written = _set({"op": "set_smart_bin", "id": id}, name=name, all=match_all)
    if rules is not None:
        written["rules"] = [dict(rule) for rule in rules]
    return written


def set_track_ai(
    timeline: str,
    track: str,
    *,
    caption_style: Mapping[str, Any] | _Kept | None = LEFT_OUT,
    category: TrackCategory | _Kept | None = LEFT_OUT,
) -> dict[str, Any]:
    """The style of the captions of a track of subtitles, or the category of a track of sound.

    ``caption_style`` is ``{font?, size, color, highlight, outline?, background?, x, y, align,
    animation}``: a track without one shows its subtitles as plain subtitles. ``category`` is
    the Track Category that the AI Audio Assistant reads before the classes of the clips.
    """
    return _given(
        {"op": "set_track_ai", "timeline": timeline, "track": track},
        caption_style=_whole(caption_style),
        category=category,
    )
