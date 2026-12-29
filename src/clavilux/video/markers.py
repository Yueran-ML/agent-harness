"""Timecode as the engine writes it, and where the markers of a timeline and of a clip are shown.

What :func:`clavilux.video.editing.Editor.info` tells of a timeline beside what the project
holds, so that the agent need not count either:

- **Timecode.** A timeline starts at a timecode of its own (``start_timecode``, see
  ``engine/PROTOCOL.md``, "The timecode that a timeline starts at"): frame ``k`` of it is the
  timecode ``k`` frames after that. :func:`timecode_text` writes one as ``Timecode::text`` of
  ``engine/crates/model/src/timecode.rs`` writes it, and must be kept the same: a second of
  timecode has the rate rounded to a whole number of frames, and drop-frame timecode, which
  only 29.97 frames a second and its whole multiples have, passes over two numbers (four at
  59.94) at the start of every minute but each tenth and is written with a ``;`` before its
  frames.
- **Markers.** A marker of a timeline is at a frame of the timeline. A marker of a clip is at a
  place of the source of the clip, in ticks of its media, or, of a title or a colour, a frame
  of the clip from its first; it is shown at the first frame of the clip that shows that place
  (:func:`marker_frame`, as ``Clip::marker_frame`` of ``marker.rs``), and one whose place the
  clip does not show is kept and not shown.
"""

from collections.abc import Mapping
from typing import Any, cast

from clavilux.video.edits import Rate, Timecode
from clavilux.video.retime import Course, course_of

__all__ = [
    "drops_frames",
    "frames_a_day",
    "marker_frame",
    "nominal",
    "start_of",
    "timecode_text",
    "told_markers",
]


def nominal(rate: Rate) -> int:
    """The whole number of frames that a second of timecode counts: 30 for 29.97."""
    return max(1, (rate.num + rate.den // 2) // rate.den)


def drops_frames(rate: Rate) -> bool:
    """Whether timecode may drop frames at ``rate``: 29.97 and its whole multiples only."""
    return (rate.num * 1001) % (rate.den * 30000) == 0


def _dropped(rate: Rate) -> int:
    """How many numbers drop-frame timecode passes over at the start of a minute."""
    return 2 * (nominal(rate) // 30)


def frames_a_day(rate: Rate, drop_frame: bool) -> int:
    """How many frames 24 hours of timecode have at ``rate``, dropping frames or not."""
    whole = nominal(rate) * 86400
    return whole - _dropped(rate) * (1440 - 144) if drop_frame else whole


def timecode_text(code: Timecode, rate: Rate) -> str:
    """A timecode as it is written at ``rate``: ``HH:MM:SS:FF``, or ``HH:MM:SS;FF``.

    With a ``;`` before the frames where it drops frames and the rate does, and three digits of
    frames above 100 frames a second. A number out of the day is written as the one within it.
    """
    fps = nominal(rate)
    drop = code.drop_frame and drops_frames(rate)
    number = code.frame % frames_a_day(rate, drop)
    if drop:
        # The numbers passed over before this frame are put back, so that it is counted as
        # timecode that drops none is.
        by = _dropped(rate)
        a_minute = fps * 60 - by
        ten_minutes = fps * 600 - by * 9
        whole, rest = divmod(number, ten_minutes)
        number += by * 9 * whole
        if rest >= by:
            number += by * ((rest - by) // a_minute)
    seconds, frames = divmod(number, fps)
    separator = ";" if drop else ":"
    width = 3 if fps > 100 else 2
    return (
        f"{seconds // 3600:02}:{seconds // 60 % 60:02}:{seconds % 60:02}"
        f"{separator}{frames:0{width}}"
    )


def start_of(timeline: Mapping[str, Any]) -> Timecode:
    """The timecode of the first frame of a timeline: ``00:00:00:00`` where it says none."""
    start: Any = timeline.get("start_timecode")
    if not isinstance(start, Mapping):
        return Timecode(frame=0)
    said = cast("Mapping[str, Any]", start)
    return Timecode(frame=int(said.get("frame", 0)), drop_frame=bool(said.get("drop_frame")))


def marker_frame(clip: Mapping[str, Any], at: int, rate: Rate) -> int | None:
    """The frame of the timeline at which a marker of ``clip`` at the place ``at`` is shown.

    The first frame of the clip in which that place of its source is on show, whatever its
    speed, its direction or its speed points; for a clip of a title or a colour, which has no
    source, ``at`` counts its own frames. ``None`` where the clip does not show the place: the
    marker is kept, and is shown again once the clip is trimmed back over it.
    """
    start, length = int(clip["start"]), int(clip["length"])
    source: Any = clip.get("source") or {}
    if source.get("kind") not in {"media", "nested", "multicam"} or not source.get("in"):
        return start + at if 0 <= at < length else None
    begins: Any = source["in"]
    course = course_of(clip)
    if course is None:
        speed: Any = clip.get("speed") or {"num": 1, "den": 1}
        num = int(speed["num"])
        try:
            course = Course.of(
                [(0, -num if clip.get("reverse") else num, int(speed["den"]))], length
            )
        except ValueError:
            return None
    frame = course.frame_of(at - int(begins["ticks"]), rate, int(begins["scale"]))
    return start + frame if frame is not None and 0 <= frame < length else None


def told_markers(
    timeline: Mapping[str, Any], clip: Mapping[str, Any] | None = None
) -> list[dict[str, Any]]:
    """The markers of a timeline, or of its clip ``clip``, with where each is shown.

    Each is the marker as the project holds it, with ``frame``, the frame of the timeline that
    it is shown at, and ``timecode``, that frame as the timeline writes it from the timecode
    that it starts at. A marker of a clip whose place the clip does not show has ``frame``
    ``None`` and no ``timecode``.
    """
    rate = Rate.model_validate(timeline["rate"])
    start = start_of(timeline)
    told: list[dict[str, Any]] = []
    of: Mapping[str, Any] = timeline if clip is None else clip
    marks = cast("list[Mapping[str, Any]]", of.get("markers") or [])
    for marker in marks:
        at = int(marker["at"])
        frame = at if clip is None else marker_frame(clip, at, rate)
        item: dict[str, Any] = {**marker, "frame": frame}
        if frame is not None:
            code = Timecode(frame=start.frame + frame, drop_frame=start.drop_frame)
            item["timecode"] = timecode_text(code, rate)
        told.append(item)
    return told
