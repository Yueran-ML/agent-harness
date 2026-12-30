"""The engine that has a project of video open, as the agent reaches it.

**The engine.** ``clavilux-engine`` is a program of its own, and the only one that writes a
project: the desktop and the agent are its clients, send it changes, and are told of every
change in one order. Its protocol is ``engine/PROTOCOL.md`` of the repository, JSON-RPC 2.0 over
a named pipe of Windows or a socket of Unix, one message a line. :class:`Engine` is one
connection to it.

**What it is asked.** A transaction holds operations and edits (:mod:`clavilux.video.edits`),
and is one step of the history of the project. A timeline is rendered by the engine too, in the
background, :meth:`Engine.render`: what it tells of the render is followed by the
:class:`Rendering` that is returned. A track runs there too, :meth:`Engine.track`, followed by
the :class:`Tracking` that is returned. So do the jobs of video AI, :meth:`Engine.video_job`,
whose end is waited for: they belong to the project, and what is told of them is told to every
client.

**Reaching it.** The engine that has a project open says where it listens in ``engine.lock`` of
the project. That address is tried first, and once more a moment later, since it may name an
engine that has just ended. Where no engine answers, one is started with ``--headless``: it
belongs to nobody, and ends by itself once no client has been connected for a while (30 seconds
unless it is told otherwise). Two clients that start one at once are sorted out by the engine:
the second is told where the first listens.

**Addresses.** A project may come from anywhere, and so may its ``engine.lock``. An address is
opened only if it is one where an engine listens: on Windows a pipe of this machine named
``clavilux-engine-`` and 16 hexadecimal digits, never a pipe of another machine, to which
Windows would sign in; elsewhere a socket named with 16 hexadecimal digits and ``.sock`` in a
directory that an engine makes its sockets in, of the name that it gives one
(``clavilux-<uid>`` of this user, or ``clavilux``), which is this user's and which no other
user may open. What is at the address is a socket of this user itself, or nothing yet, and
never a link or a file: a project may bring a directory of that name, with a link in it that
leads to any socket at all. Where that directory is follows the environment that the engine
was started with (``TMPDIR``, ``XDG_RUNTIME_DIR``), which need not be this one's: the
desktop's engine has the ``TMPDIR`` of the session of macOS, which a program run by cron, or
by ``env -i``, has not. The same holds for an address that an engine says it, or another
engine, listens at.

**The program.** The engine is looked for the way :mod:`clavilux.programs` looks for a
program, :func:`program_of`: the path that the config gives, or ``CLAVILUX_ENGINE``, or the
search path, and never in a working directory. It is run in its own directory, and not in the
directory of the project. A packaged engine has the libraries of FFmpeg that it reads media
with beside it, where the system finds them: Windows in the directory of a program, macOS where
the engine names them (``@loader_path``). A build for development is also given those of
``FFMPEG_DIR``, :func:`_environment`. It logs into a file of its own in ``cache/`` of the
project, ``engine-<time>-<digits>.log``, which it writes itself, also once this program has
ended; the newest 20 are kept.
"""

import asyncio
import base64
import contextlib
import copy
import itertools
import json
import os
import random
import re
import secrets
import signal
import stat
import struct
import subprocess
import sys
import tempfile
import threading
import weakref
from collections import deque
from collections.abc import AsyncIterator, Callable, Mapping, Sequence
from contextvars import ContextVar
from dataclasses import dataclass, field
from datetime import UTC, datetime
from pathlib import Path
from typing import IO, Any, Literal, NotRequired, Self, TypedDict, cast

import clavilux
from clavilux import programs

__all__ = [
    "FAILED",
    "FEATURES",
    "NOT_FOUND",
    "NOT_HERE",
    "PROTOCOL",
    "STUDIO_PLATFORMS",
    "UNEXPECTED",
    "UNREACHABLE",
    "UNSTARTED",
    "AiDevice",
    "AiModel",
    "AiModelState",
    "AiModels",
    "AiRuntime",
    "AlbumKind",
    "AnalysedFace",
    "AnalysedPerson",
    "Applied",
    "AudioCodec",
    "AutoBin",
    "BinMembers",
    "Changed",
    "Changes",
    "Channel",
    "Chroma",
    "DetectedFace",
    "DialogueProfile",
    "EmptySet",
    "Engine",
    "EngineError",
    "ExchangeFormat",
    "ExchangeSource",
    "KeyAlign",
    "ListedPerson",
    "ListedPhoto",
    "ListedVideoJob",
    "LookArea",
    "LookClipped",
    "LookStats",
    "Lut",
    "LutKind",
    "LutLibrary",
    "LutRoot",
    "LutStatus",
    "MediaBeats",
    "MediaTranscript",
    "NodeSide",
    "NoiseAnalysis",
    "Normalization",
    "NormalizeMode",
    "Paged",
    "PeopleList",
    "PersonAssigned",
    "PersonSample",
    "PhotoAlbum",
    "PhotoAnalysis",
    "PhotoFlag",
    "PhotoJobFinished",
    "PhotoJobOutcome",
    "PhotoJobProgress",
    "PhotoLook",
    "PhotoSelected",
    "PhotosPage",
    "PixelFormat",
    "PoolAdded",
    "PresetSettings",
    "Progress",
    "QueueRun",
    "RenderAudio",
    "RenderJob",
    "RenderJobKind",
    "RenderJobStatus",
    "RenderPreset",
    "RenderQueue",
    "RenderState",
    "Rendering",
    "ReshapeHints",
    "SceneProbabilities",
    "SelectMode",
    "SelectionCopied",
    "SmartBinMembers",
    "SoundAnalysis",
    "Statistics",
    "StillFormat",
    "StillKeyframes",
    "StillLevel",
    "StillMode",
    "SubtitleFile",
    "SubtitlesImported",
    "SyncMethod",
    "TextCut",
    "TimelineTranscript",
    "TimelineWord",
    "Tracking",
    "TranscriptFormat",
    "TranscriptStep",
    "VideoCache",
    "VideoCacheKind",
    "VideoJobProgress",
    "VideoJobState",
    "VideoLane",
    "VideoSeries",
    "not_found",
    "probabilities_of",
    "program_of",
    "unsupported",
]

PROTOCOL = 2
"""The version of the protocol that is spoken."""

FEATURES = 1
"""The least ``features`` that an engine must tell in ``hello`` for this agent to speak with it
(``PROTOCOL.md``, ``hello``). An engine that does not tell it, one built before 0.2.0, is of
features 0, and is said to be older than this agent instead of failing later on a method or a field
that it does not know."""

UNREACHABLE = -1
"""The code of an :class:`EngineError` when no engine could be reached, or the connection to it
was lost or closed. A call that failed so may or may not have been done."""

UNSTARTED = -2
"""The code of an :class:`EngineError` when the engine could not be started."""

UNEXPECTED = -3
"""The code of an :class:`EngineError` when the engine answered what the protocol does not say,
or more than can be read, or has another project open."""

FAILED = -4
"""The code of an :class:`EngineError` when a job of video AI that was waited for ended without
being done, failed or cancelled: its ``data`` is what ``video.job.finished`` told of it, with its
``reason`` (``model``, ``stale``, ``cancelled`` …) among it."""

_NAME = "clavilux-engine"

NOT_FOUND = (
    "no clavilux-engine program was found: point CLAVILUX_ENGINE at the clavilux-engine "
    "program in the desktop app's resources/engine folder, or build it with "
    "`cargo build --release -p "
    "clavilux-server` in engine/ of the repository, and name it with CLAVILUX_ENGINE or put "
    "it on the search path. A program that lies in the working directory is not taken"
)
"""What is said where :func:`program_of` finds no engine, and none was named."""

_READ_BYTES = 1 << 30
"""The longest line that is read from the engine, without its newline: the engine sends a whole
project in one line, transcripts and all."""

_WRITE_BYTES = 16 * 1024 * 1024
"""The longest request that the engine reads, without its newline."""

_CONNECT_SECONDS = 5.0
"""How long connecting may take: a pipe of Windows that is busy is tried again for ever."""

_LISTENING_SECONDS = 20.0
"""How long an engine that was started may take to say where it listens: again after each step
that it says it made in reading the project (``project_recovery`` with a ``progress`` that grew),
up to ``_RECOVERY_MOST_SECONDS`` in all."""

_RECOVERY_MOST_SECONDS = 600.0
"""The longest that an engine that keeps reading its project is waited for: ten minutes."""

_TRIES = 8
"""How many times an engine is looked for and started before it is given up."""

_KEPT_LINES = 64
"""How many lines of its log an engine that ended before it listened is judged by."""

_KEPT_LOGS = 20
"""How many logs of engines are kept in the cache of a project."""

_YIELD_SECONDS = 5.0
"""How long an engine that yielded the project may take to be followed by the one it yielded to,
before one is started here."""

_YIELD_LOOK_SECONDS = 0.1
"""How often ``engine.lock`` is read meanwhile."""

_STOP_SECONDS = 5.0
"""How long a render that its caller gave up on while it was being started may take to be told
of, so that it is cancelled."""

_LISTENED = 1024
"""How many things told a reader of :meth:`Engine.changes` may leave unread before the oldest
are dropped."""

_LIBRARIES_MISSING = 0xC0000135
"""How a program of Windows ends when a library that it needs is not found."""

_NOT_LOADED = re.compile(rb"dyld(?:\[\d+\])?: Library not loaded: (.+)")
"""What dyld of macOS says on stderr of a library of a program that it could not load, before
the program runs at all, and then ends the program with SIGABRT: the name of the library."""

_REASON = re.compile(rb"\s+Reason: (.+)")
"""What dyld says of why two lines after that: ``Reason: tried: '…' (no such file)``."""

_PIPE = re.compile(r"\\\\\.\\pipe\\clavilux-engine-[0-9a-f]{16}")
_SOCKET = re.compile(r"[0-9a-f]{16}\.sock")


class EngineError(Exception):
    """The engine refused, or could not be reached.

    Attributes:
        code: The code of the error of JSON-RPC that the engine answered, such as ``-32001`` for
            a transaction that was refused, or :data:`UNREACHABLE`, :data:`UNSTARTED` or
            :data:`UNEXPECTED` for what went wrong on this side. A request that cannot be sent
            is refused here as the engine would refuse it: ``-32600`` when it is longer than the
            engine reads, ``-32602`` when it cannot be written in JSON.
        data: What the engine said of it, as it said it: the ``index`` and ``reason`` of an
            operation that was refused, the ``path`` of a file that cannot be read.
    """

    def __init__(self, message: str, *, code: int, data: Mapping[str, Any] | None = None) -> None:
        super().__init__(message)
        self.code = code
        self.data = data


@dataclass(frozen=True)
class Applied:
    """A change that the engine made to the project, as it answered it.

    Attributes:
        revision: The revision of the project that the change made.
        done: The operations as they were done, with every id that the engine gave.
        next_id: The ``next_id`` of the project after the change. A copy of the project that
            ``done`` is applied to is given it first, or it would refuse the new ids.
        names: The id that each ``$name`` of the transaction was given.
        clamped: The places in the transaction of the edits that went only as far as they could,
            as a trim that met the end of its media. An undo or a redo clamps nothing.
    """

    revision: int
    done: list[dict[str, Any]]
    next_id: int
    names: dict[str, str] = field(default_factory=dict[str, str])
    clamped: list[int] = field(default_factory=list[int])
    made_by: str | None = None
    sidecars_kept: list[str] = field(default_factory=list[str])
    skipped: list[str] = field(default_factory=list[str])


@dataclass(frozen=True)
class Paged:
    """A page of a list of the project, as ``timeline.clips`` and ``media.list`` answer it.

    Attributes:
        revision: The revision of the project that the page is of: a change between two pages
            shows in it, and the pages are then read again from the first.
        total: How many items the filters left, of every page.
        items: The items of the page, each as the project writes it (a clip and a cue with the
            id of its ``track``).
    """

    revision: int
    total: int
    items: list[dict[str, Any]]


@dataclass(frozen=True)
class Changed:
    """What the engine told every client, or what this side found out about the project.

    Attributes:
        method: ``project.changed``, ``engine.error``, ``transport.state``, ``media.proxy`` or
            ``render.progress``, as the engine sends them, or ``engine.yielding``, which an
            engine tells before it ends for the desktop's to take the project over. Or
            ``project.fetched``: the whole project was asked for anew, after a change was missed
            or the connection was made again, and its params are the answer of ``project.get``;
            a copy of the project starts again from it, and the changes after it follow. An
            engine that was started anew counts its revisions from 0 again. Or
            ``changes.missed``: the reader left so much unread that the oldest things told were
            dropped, ``missed`` of them; a copy starts again from :meth:`Engine.project`.
        params: What it said.
    """

    method: str
    params: dict[str, Any]
    # Local receive order, outside the RPC params and unaffected by reader scheduling.
    _sound_order: int = field(default=0, repr=False, compare=False)

    @property
    def revision(self) -> int | None:
        """The revision of the project that it tells of, if it tells of one."""
        said = self.params.get("revision")
        return said if isinstance(said, int) and not isinstance(said, bool) else None


SoundAnalysis = Literal[
    "audio.analyze",
    "audio.normalize",
    "audio.level_match",
    "audio.level_profile",
    "audio.noise_learn",
]
"""An analysis of sound that the engine runs as a job (:meth:`Engine.analyze_sound`)."""

SyncMethod = Literal["multicam.create", "timeline.auto_align", "media.auto_sync_audio"]
"""A sync of media that the engine runs as a job where it reads sound (:meth:`Engine.sync`)."""

RenderState = Literal["running", "done", "failed", "cancelled"]
"""Where a render stands: one that is not ``running`` is over."""

_RENDER_STATES: tuple[RenderState, ...] = ("running", "done", "failed", "cancelled")


class Thumbnail(tuple[int, int, bytes]):
    """Keep three-value unpacking while carrying the engine's preview quality."""

    provisional: bool
    transfer: str | None


@dataclass(frozen=True)
class Progress:
    """How far a render of the engine has come, as ``render.progress`` tells it.

    Attributes:
        job: The render that it tells of.
        state: ``running``, or how it ended: ``done``, ``failed`` or ``cancelled``.
        frame: How many frames are written.
        frames: How many frames it writes in all.
        fps: How many frames it writes a second, lately.
        path: The file that it wrote, once it is done.
        encoder: The encoder of FFmpeg that it wrote with (``h264_nvenc``, ``prores_ks``).
        fallback: Whether the film was not written by an encoder of the graphics card as it
            was asked: Windows wrote it (Media Foundation, ``h264_mf`` or ``hevc_mf``),
            VideoToolbox of macOS was allowed the processor (``h264_videotoolbox`` or
            ``hevc_videotoolbox``, as the graphics names it), or ProRes was written in the place
            of the codec asked for.
        message: Why it failed, or what it could not do (Audio Normalization of a film
            without sound, a standard that it could not meet).
        measuring: While Audio Normalization measures the sound, before the first frame is
            written: ``{"pass", "passes", "frame", "frames"}``, the pass and how many samples of
            it are measured.
        normalization: Once Audio Normalization has measured: ``{"standard", "mode",
            "target", "true_peak_max", "gain_db", "ceiling_db", "before", "after", "met"}``
            (``PROTOCOL.md``, The sound of an export).
        clips: Of an export of each clip as a file of its own: ``{"index", "count", "clip",
            "frame", "frames"}``, the number of the film that is being written (from 1) of how
            many, its clip, and the frames written of all the films, of how many. ``frame``,
            ``frames`` and ``path`` are then of that film.
        written: Of such an export, the films that are finished, in the order that they were
            written; an export that is cancelled or fails keeps them.
        light_pass: While the film is drawn once before it is written, to measure its light
            or the statistics of its scenes: ``{"frame", "frames"}``, how far that pass is.
        light: At the end of a film of PQ, the light of its content: ``{"max_cll",
            "max_fall", "written", "stream"}``, what was measured of the frames written, what
            the file says, and whether the encoder was told it before the first frame
            (``PROTOCOL.md``, The HDR of an export).
        vivid: At the end of a film with HDR Vivid metadata: ``{"frames", "statistics",
            "curve", "verified"}``, that it was written and read back.
    """

    job: str
    state: RenderState
    frame: int = 0
    frames: int = 0
    fps: float = 0.0
    path: str | None = None
    encoder: str | None = None
    message: str | None = None
    measuring: dict[str, Any] | None = None
    normalization: dict[str, Any] | None = None
    fallback: bool = False
    clips: dict[str, Any] | None = None
    written: tuple[str, ...] = ()
    light_pass: dict[str, Any] | None = None
    light: dict[str, Any] | None = None
    vivid: dict[str, Any] | None = None
    stage: str | None = None
    missing_luts: tuple[dict[str, Any], ...] = ()

    @property
    def over(self) -> bool:
        """Whether the render has ended, one way or another."""
        return self.state != "running"

    @classmethod
    def of(cls, params: Mapping[str, Any]) -> "Progress | None":
        """Read what ``render.progress`` says; ``None`` where it is not what the protocol says."""
        job, state = params.get("job"), params.get("state")
        if not isinstance(job, str) or state not in _RENDER_STATES:
            return None

        def whole(key: str) -> int:
            said = params.get(key)
            return said if type(said) is int else 0

        def text(key: str) -> str | None:
            said = params.get(key)
            return said if isinstance(said, str) else None

        def told(key: str) -> dict[str, Any] | None:
            said = params.get(key)
            return dict(cast("Mapping[str, Any]", said)) if isinstance(said, Mapping) else None

        files = params.get("written")
        written = (
            tuple(one for one in cast("list[object]", files) if isinstance(one, str))
            if isinstance(files, list)
            else ()
        )
        fps = params.get("fps")
        return cls(
            job=job,
            state=state,
            frame=whole("frame"),
            frames=whole("frames"),
            fps=float(fps) if isinstance(fps, (int, float)) and not isinstance(fps, bool) else 0.0,
            path=text("path"),
            encoder=text("encoder"),
            message=text("message"),
            measuring=told("measuring"),
            normalization=told("normalization"),
            fallback=params.get("fallback") is True,
            clips=told("clips"),
            written=written,
            light_pass=told("light_pass"),
            light=told("light"),
            vivid=told("vivid"),
            stage=text("stage"),
            missing_luts=tuple(
                dict(cast("Mapping[str, Any]", lut))
                for lut in params.get("missing_luts") or ()
                if isinstance(lut, Mapping)
            ),
        )


tool_progress: ContextVar[Callable[[Progress], object] | None] = ContextVar(
    "video_tool_progress", default=None
)


def relay(item: Progress) -> None:
    if (listener := tool_progress.get()) is not None:
        listener(item)


AudioCodec = Literal["aac", "pcm_s24le", "pcm_f32le", "flac", "mp3", "opus"]
"""How the sound of an export is written: AAC (in ``.mp4``, ``.mov``, ``.m4a``), PCM of 24 bits
(in ``.mov``, ``.wav``, ``.mxf``) or of floats (in ``.mov``, ``.wav``), FLAC (in ``.mp4``,
``.flac``), MP3 (in ``.mp4``, ``.mov``, ``.mp3``) or Opus (in ``.mp4``, ``.opus``)."""

NormalizeMode = Literal["normalize", "optimize"]
"""Audio Normalization of the Deliver page: a gain to whichever of the target and the highest
true peak it meets first, or to the target with a limiter of true peaks after it."""


@dataclass(frozen=True)
class Normalization:
    """Audio Normalization of one export, never of the project.

    See ``PROTOCOL.md``, The sound of an export.

    Attributes:
        standard: An id of the table of loudness standards (``ebu-r128``, ``spotify``).
        mode: How the loudness is brought to the target.
        target: In LUFS, from -60 to 0; the standard's target where it is not given.
    """

    standard: str
    mode: NormalizeMode = "normalize"
    target: float | None = None

    def params(self) -> dict[str, Any]:
        """As ``render.start`` takes it."""
        said: dict[str, Any] = {"standard": self.standard, "mode": self.mode}
        if self.target is not None:
            said["target"] = self.target
        return said


@dataclass(frozen=True)
class RenderAudio:
    """The sound of an export, each setting the engine's default where it is not given.

    See ``PROTOCOL.md``, The sound of an export.

    Attributes:
        bus: The bus rendered, a main output or the bus monitored; by default the bus monitored.
            The file has the channels of its format.
        rate: Samples a second, 7350 to 192000; by default the timeline's.
        codec: By default the codec of the file: PCM of 24 bits in a ``.wav`` or an ``.mxf``,
            FLAC, MP3 and Opus each in its own file, and AAC else.
        bitrate: Of AAC, MP3 and Opus: 128000, 192000 (the default), 256000 or 320000.
        normalize: Audio Normalization of this export, of one bus.
        buses: In the place of ``bus``: 1 to 16 buses, each a track of sound of the film, in
            this order, named after its bus. Of a film only.
        split_channels: Whether each channel of each bus is a track of its own, of one channel,
            named after its bus and its speaker. Of a film only.

    Raises:
        ValueError: Both a bus and buses.
    """

    bus: str | None = None
    rate: int | None = None
    codec: AudioCodec | None = None
    bitrate: int | None = None
    normalize: Normalization | None = None
    buses: Sequence[str] | None = None
    split_channels: bool = False

    def __post_init__(self) -> None:
        if self.bus is not None and self.buses is not None:
            raise ValueError("the sound of an export is its bus, or its buses: not both")

    def params(self) -> dict[str, Any]:
        """As ``render.start`` takes it: only what is given."""
        said: dict[str, Any] = {}
        for key in ("bus", "rate", "codec", "bitrate"):
            value = getattr(self, key)
            if value is not None:
                said[key] = value
        if self.buses is not None:
            said["buses"] = list(self.buses)
        if self.split_channels:
            said["split_channels"] = True
        if self.normalize is not None:
            said["normalize"] = self.normalize.params()
        return said


RenderProfile = Literal[
    "proxy",
    "lt",
    "422",
    "hq",
    "4444",
    "4444xq",
    "baseline",
    "main",
    "high",
    "main10",
    "dnxhr_lb",
    "dnxhr_sq",
    "dnxhr_hq",
    "dnxhr_hqx",
    "dnxhr_444",
]
"""A profile of the picture of an export: of ProRes, 422 Proxy, 422 LT, 422, 422 HQ, 4444 or
4444 XQ; of H.264, Baseline, Main or High; of HEVC, Main (8 bits) or Main 10 (10 bits); of
DNxHR, LB, SQ, HQ (8 bits), HQX (10 bits) or 444."""

SubtitleFormat = Literal["srt", "vtt", "embedded", "burned"]
"""How the subtitle tracks of an export are written: as SRT beside the film, as WebVTT beside
it, as tracks of the film itself (``.mp4`` and ``.mov``), or burned into its picture."""

RateConversion = Literal["nearest", "blend", "flow"]
"""How a frame of a film of another rate than its timeline's is made: the frame of the timeline
nearest its time, the two about it mixed (Frame Blend), or moved along the motion between them
and mixed (Optical Flow)."""

RenderScaling = Literal["fit", "fill", "stretch"]
"""How the picture of a timeline is made the size of the picture of a file: the whole of it as
large as fits, with bars; the picture filled, what lies beyond it cut away; or the whole
stretched over the whole."""


@dataclass(frozen=True)
class RenderPicture:
    """What else the picture of an export is encoded by, the engine's own where it is not given.

    See ``PROTOCOL.md``, Rendering a timeline and The picture of an export. An export that
    gives none of it is rendered as it always was.

    Attributes:
        profile: The profile of the picture; of ProRes that of the quality (422, 422 LT, 422
            Proxy) by default, of H.264 High, of HEVC Main or Main 10 as its bits say.
        alpha: Whether the film has alpha, nothing where the timeline has nothing: of the
            profiles ``4444`` and ``4444xq`` alone.
        size: The width and height of the picture of the file, each even, from 2 to 16384; that
            of the timeline by default.
        scaling: How the picture of the timeline is made that size; fitted by default.
        bitrate: The mean bits a second of H.264 or HEVC; a constant quality by default.
        max_bitrate: The most bits a second; one and a half times the mean by default.
        keyframe_interval: The most frames from a key frame to the next, of H.264 or HEVC;
            about 2 s of them by default.
        b_frames: The most B-frames between two frames that are not, of H.264 or HEVC.
        encoder: The encoder, as libavcodec names it (``hevc_nvenc``); the first that opens by
            default.
        start_timecode: The timecode of the first frame (``01:00:00:00``); none by default.
        rate: The frames a second of the film, as a numerator and a denominator (``(30000,
            1001)``), from 1 to 240; that of the timeline by default. The film lasts as long as
            the frames rendered do: it is no change of speed, and the sound is untouched.
        rate_conversion: How a frame of a film of another rate is made; the nearest frame of
            the timeline by default.

    Raises:
        ValueError: A way to scale without a size, a most without a mean of bits, or a
            conversion without a rate.
    """

    profile: RenderProfile | None = None
    alpha: bool = False
    size: tuple[int, int] | None = None
    scaling: RenderScaling | None = None
    bitrate: int | None = None
    max_bitrate: int | None = None
    keyframe_interval: int | None = None
    b_frames: int | None = None
    encoder: str | None = None
    start_timecode: str | None = None
    rate: tuple[int, int] | None = None
    rate_conversion: RateConversion | None = None

    def __post_init__(self) -> None:
        if self.scaling is not None and self.size is None:
            raise ValueError("a picture is scaled to a size: give the size too")
        if self.max_bitrate is not None and self.bitrate is None:
            raise ValueError("the most bits a second go with their mean: give the bitrate too")
        if self.rate_conversion is not None and self.rate is None:
            raise ValueError("a film is converted to a rate: give the rate too")

    def params(self) -> dict[str, Any]:
        """As ``render.start`` takes it: only what is given."""
        said: dict[str, Any] = {}
        if self.profile is not None:
            said["profile"] = self.profile
        if self.alpha:
            said["alpha"] = True
        if self.size is not None:
            size: dict[str, Any] = {"width": self.size[0], "height": self.size[1]}
            if self.scaling is not None:
                size["scaling"] = self.scaling
            said["size"] = size
        if self.bitrate is not None:
            rate = {"average": self.bitrate}
            if self.max_bitrate is not None:
                rate["max"] = self.max_bitrate
            said["bitrate"] = rate
        for key in ("keyframe_interval", "b_frames", "encoder", "start_timecode"):
            value = getattr(self, key)
            if value is not None:
                said[key] = value
        if self.rate is not None:
            said["rate"] = {"num": self.rate[0], "den": self.rate[1]}
        if self.rate_conversion is not None:
            said["rate_conversion"] = self.rate_conversion
        return said


VividStatistics = Literal["frame", "scene"]
"""What the statistics of the HDR Vivid metadata of a frame are of: its own picture, or its
whole scene (the frames between two cuts), measured in a pass before the film is written."""

VividCurve = Literal["display", "base", "given"]
"""The curve of HDR Vivid metadata: none, a display making its own of the statistics; the base
curve of each display of ``targets``, said outright; or the sets of parameters of ``sets``."""


@dataclass(frozen=True)
class RenderVivid:
    """HDR Vivid metadata of an export (T/UWA 005.1), which is not certified.

    Of a film whose output is of PQ, written as HEVC of 10 bits into ``.mp4`` or ``.mov``; the
    engine refuses it of anything else. See ``PROTOCOL.md``, The HDR of an export. Whoever
    offers it to a person names it "HDR Vivid metadata (uncertified)", in the words of each
    language that ``PROTOCOL.md`` gives, and shows no logo.

    Attributes:
        enabled: Whether the metadata is written.
        statistics: What the statistics of each frame are of; its own picture by default.
        curve: The curve; left to the display by default.
        targets: Of ``base``: the most nits of one or two displays, each more than 100 and no
            more than 10000.
        sets: Of ``given``: one or two sets of tone mapping parameters, each ``{"target",
            "base"?, "splines"?}`` by the codes of the syntax.
        saturation: The gains of colour saturation, no more than seven, each the gain times
            128.

    Raises:
        ValueError: Displays without the curve ``base``, or sets without the curve ``given``.
    """

    enabled: bool = True
    statistics: VividStatistics | None = None
    curve: VividCurve | None = None
    targets: tuple[float, ...] | None = None
    sets: tuple[Mapping[str, Any], ...] | None = None
    saturation: tuple[int, ...] | None = None

    def __post_init__(self) -> None:
        if self.targets is not None and self.curve != "base":
            raise ValueError("the displays are those of the curve base: give curve='base' too")
        if self.sets is not None and self.curve != "given":
            raise ValueError("the sets are those of the curve given: give curve='given' too")

    def params(self) -> dict[str, Any]:
        """As the ``hdr.vivid`` of ``render.start`` takes it: only what is given."""
        said: dict[str, Any] = {"enabled": self.enabled}
        if self.statistics is not None:
            said["statistics"] = self.statistics
        if self.curve is not None:
            said["curve"] = self.curve
        if self.targets is not None:
            said["targets"] = list(self.targets)
        if self.sets is not None:
            said["sets"] = [dict(one) for one in self.sets]
        if self.saturation is not None:
            said["saturation"] = list(self.saturation)
        return said


@dataclass(frozen=True)
class RenderHdr:
    """The HDR of an export, of a film whose output is of PQ.

    See ``PROTOCOL.md``, The HDR of an export. An export that gives none of it measures the
    light of its content as it is written, and its file alone says it.

    Attributes:
        light: The light of the content known before the first frame, so that the encoder is
            told it for the stream too: ``"measure"``, in a pass of its own over the range
            (about twice as long), or ``(max_cll, max_fall)`` in nits.
        vivid: HDR Vivid metadata.
    """

    light: Literal["measure"] | tuple[int, int] | None = None
    vivid: RenderVivid | None = None

    def params(self) -> dict[str, Any]:
        """As the ``hdr`` of ``render.start`` takes it: only what is given."""
        said: dict[str, Any] = {}
        if isinstance(self.light, tuple):
            said["light"] = {"max_cll": self.light[0], "max_fall": self.light[1]}
        elif self.light is not None:
            said["light"] = self.light
        if self.vivid is not None:
            said["vivid"] = self.vivid.params()
        return said


BurnAnchor = Literal[
    "top_left",
    "top",
    "top_right",
    "left",
    "center",
    "right",
    "bottom_left",
    "bottom",
    "bottom_right",
]
"""One of the nine places of a picture that what is burned in is put by: that place of the
thing lies at that place of the picture, a margin in from the edges that it lies on."""


def _placed(thing: object) -> dict[str, Any]:
    """Where a thing that is burned in is put, as ``render.start`` takes it: only what is given."""
    said: dict[str, Any] = {}
    for key in ("anchor", "x", "y", "size", "opacity"):
        value = getattr(thing, key)
        if value is not None:
            said[key] = value
    return said


@dataclass(frozen=True)
class Watermark:
    """A watermark burned into the picture of an export: a picture of a file, or a line of text.

    See ``PROTOCOL.md``, What is burned into the picture.

    Attributes:
        image: A still with its alpha (PNG, TIFF, OpenEXR), by an absolute path.
        text: One line of 1 to 256 characters, white.
        anchor: The place that it is put by; the bottom right by default.
        x: How far it is moved to the right, as a share of the width, from -1 to 1.
        y: How far it is moved down, as a share of the height, from -1 to 1.
        size: The width of a picture as a share of the width of the picture of the file (0.01 to
            1; 0.15 by default), or the height of the letters of a text as a share of its height
            (0.01 to 0.5; 0.04 by default).
        opacity: Above 0 and at most 1; opaque by default.

    Raises:
        ValueError: Neither a picture nor a text, or both.
    """

    image: Path | None = None
    text: str | None = None
    anchor: BurnAnchor | None = None
    x: float | None = None
    y: float | None = None
    size: float | None = None
    opacity: float | None = None

    def __post_init__(self) -> None:
        if (self.image is None) == (self.text is None):
            raise ValueError("a watermark is a picture or a text: one of the two")

    def params(self) -> dict[str, Any]:
        """As ``render.start`` takes it: only what is given."""
        said: dict[str, Any] = {}
        if self.image is not None:
            said["image"] = str(self.image)
        if self.text is not None:
            said["text"] = self.text
        said.update(_placed(self))
        return said


@dataclass(frozen=True)
class BurnData:
    """A line of data burned into the picture of an export, its parts in this order.

    See ``PROTOCOL.md``, What is burned into the picture.

    Attributes:
        timecode: The record timecode: the start timecode of the export counted on by the frames
            of the film (from ``00:00:00:00`` where the export has none).
        source_timecode: The timecode of the source of the clip on top, where its media says
            one.
        clip_name: The name of the clip seen on top of the others that has one.
        frame: The number of the frame of the film, from 0.
        text: One line of 1 to 256 characters.
        background: Whether a box of half-opaque black lies behind the line; it does by default.
        anchor: The place that the line is put by; the middle of the bottom by default.
        x: How far it is moved to the right, as a share of the width, from -1 to 1.
        y: How far it is moved down, as a share of the height, from -1 to 1.
        size: The height of its letters as a share of the height of the picture (0.01 to 0.5;
            0.035 by default).
        opacity: Above 0 and at most 1; opaque by default.

    Raises:
        ValueError: No part at all.
    """

    timecode: bool = False
    source_timecode: bool = False
    clip_name: bool = False
    frame: bool = False
    text: str | None = None
    background: bool | None = None
    anchor: BurnAnchor | None = None
    x: float | None = None
    y: float | None = None
    size: float | None = None
    opacity: float | None = None

    def __post_init__(self) -> None:
        parts = (self.timecode, self.source_timecode, self.clip_name, self.frame)
        if not any(parts) and self.text is None:
            raise ValueError("the data burned in have a part: one at the least")

    def params(self) -> dict[str, Any]:
        """As ``render.start`` takes it: only what is given."""
        said: dict[str, Any] = {}
        for key in ("timecode", "source_timecode", "clip_name", "frame"):
            if getattr(self, key):
                said[key] = True
        if self.text is not None:
            said["text"] = self.text
        if self.background is not None:
            said["background"] = self.background
        said.update(_placed(self))
        return said


@dataclass(frozen=True)
class BurnIn:
    """What is burned into the picture of an export beside its subtitles.

    The subtitles of the subtitle tracks of an export are burned in by ``burned`` among its
    ``subtitle_formats``. See ``PROTOCOL.md``, What is burned into the picture.

    Attributes:
        watermark: A picture or a line of text.
        data: A line of the timecode, the name of the clip, the number of the frame or a text.
    """

    watermark: Watermark | None = None
    data: BurnData | None = None

    def params(self) -> dict[str, Any]:
        """As ``render.start`` takes it: only what is given."""
        said: dict[str, Any] = {}
        if self.watermark is not None:
            said["watermark"] = self.watermark.params()
        if self.data is not None:
            said["data"] = self.data.params()
        return said


@dataclass(frozen=True)
class RenderClips:
    """An export of each clip of the frames rendered as a file of its own (Individual Clips).

    Each film is of its clip alone, with its own grade and effects and the sound of the clips
    linked with it: nothing of the other tracks, no transition and no subtitle. The films lie
    in the folder of the path of the export, with its extension; that path itself is not
    written. See ``PROTOCOL.md``, Each clip as a file of its own.

    Attributes:
        tracks: The tracks of picture whose clips are rendered; the lowest by default.
        handles: The frames that each film has before the first frame of its clip and after
            its last, where the source has them, 0 to 1000; none by default.
        name: The name of each file without its extension, in which ``{stem}`` is the name of
            the file of the path, ``{index}`` the number of the clip, ``{clip}`` its name,
            ``{reel}`` the name of its reel and ``{track}`` its track; ``{stem}_{index}`` by
            default.
    """

    tracks: Sequence[str] | None = None
    handles: int | None = None
    name: str | None = None

    def params(self) -> dict[str, Any]:
        """As ``render.start`` takes it: only what is given."""
        said: dict[str, Any] = {}
        if self.tracks is not None:
            said["tracks"] = list(self.tracks)
        if self.handles is not None:
            said["handles"] = self.handles
        if self.name is not None:
            said["name"] = self.name
        return said


def _render_params(
    timeline: str,
    path: Path,
    *,
    codec: str,
    quality: str,
    frames: tuple[int, int] | None,
    subtitle_tracks: Sequence[str],
    revision: int | None,
    audio: RenderAudio | None,
    video: bool,
    picture: RenderPicture | None,
    subtitle_formats: Sequence[SubtitleFormat] | None,
    burn_in: BurnIn | None,
    clips: RenderClips | None,
    hdr: RenderHdr | None = None,
) -> dict[str, Any]:
    """What ``render.start`` and ``render.files`` are asked of an export: only what is given."""
    params: dict[str, Any] = {
        "timeline": timeline,
        "path": str(path),
        "subtitle_tracks": list(subtitle_tracks),
    }
    if video:
        params["codec"] = codec
        params["quality"] = quality
    else:
        params["video"] = None
    if audio is not None:
        params["audio"] = audio.params()
    if picture is not None:
        params.update(picture.params())
    if subtitle_formats is not None:
        params["subtitle_formats"] = list(subtitle_formats)
    if burn_in is not None:
        params["burn_in"] = burn_in.params()
    if clips is not None:
        params["mode"] = "clips"
        said = clips.params()
        if said:
            params["clips"] = said
    if hdr is not None and hdr.params():
        params["hdr"] = hdr.params()
    if frames is not None:
        params["range"] = {"from": frames[0], "to": frames[1]}
    if revision is not None:
        params["revision"] = revision
    return params


RenderJobStatus = Literal["queued", "rendering", "done", "failed", "cancelled", "interrupted"]
"""Where a job of the render queue stands: it waits, it renders, or it ended (``interrupted``:
its engine ended while it rendered)."""

_JOB_STATUSES: tuple[RenderJobStatus, ...] = (
    "queued",
    "rendering",
    "done",
    "failed",
    "cancelled",
    "interrupted",
)

RenderJobKind = Literal["timeline", "photos"]
"""What a job renders: a timeline (its settings are the params of ``render.start``) or photos
(those of ``photo.export``)."""


def _text(said: Mapping[str, Any], key: str) -> str | None:
    value = said.get(key)
    return value if isinstance(value, str) else None


def _told(said: Mapping[str, Any], key: str) -> dict[str, Any] | None:
    value = said.get(key)
    return dict(cast("Mapping[str, Any]", value)) if isinstance(value, Mapping) else None


@dataclass(frozen=True)
class RenderJob:
    """A job of the render queue of a project (``PROTOCOL.md``, The render queue).

    Attributes:
        id: ``job-<n>``, never given twice in a project.
        name: What it is shown by: the name of its timeline, where none was given.
        kind: A timeline, or photos.
        settings: What it renders: the params of ``render.start`` (or of ``photo.export``)
            without ``revision``. The name of the file of its ``path`` may hold variables
            (``{timeline}``, ``{preset}``, ``{date}``, ``{counter}`` …), filled as it starts.
        status: Where it stands.
        added: When it was added, in RFC 3339, UTC.
        utc_offset: The minutes that the clock of whoever added it is ahead of UTC.
        preset: The name of the preset that it was made from, to read.
        output: The file that it writes (of photos, and of a job that renders each clip as a
            file of its own, the folder): as its name is made now, as it was made when the job
            started, then the file that was written.
        files: Every file that it writes, as the engine says them of its settings
            (``render.files``): the film, or the film of each clip, and what is written beside
            it; then the films that were written. None, of photos.
        progress: ``{"frame", "frames", "fps"}``, once it has rendered.
        started: When it started, and
        ended: when it ended.
        revision: The revision of the project that it rendered: the snapshot is taken when the
            job starts, not when it is added.
        render: While it renders, the job of its export.
        result: Once it is done: what its export told last (``path``, ``frames``, ``encoder``,
            ``message`` …) and the ``bytes`` of its file.
        error: Why it failed, or was stopped.
    """

    id: str
    name: str
    kind: RenderJobKind
    settings: dict[str, Any]
    status: RenderJobStatus
    added: str
    utc_offset: int = 0
    preset: str | None = None
    output: str | None = None
    progress: dict[str, Any] | None = None
    started: str | None = None
    ended: str | None = None
    revision: int | None = None
    render: str | None = None
    result: dict[str, Any] | None = None
    error: str | None = None
    files: tuple[str, ...] = ()

    @property
    def over(self) -> bool:
        """Whether the job has ended, one way or another: it may be tried again."""
        return self.status not in ("queued", "rendering")

    @classmethod
    def of(cls, said: Mapping[str, Any]) -> "RenderJob | None":
        """Read a job as the engine lists it; ``None`` where it is not what the protocol says."""
        id, name, added = said.get("id"), said.get("name"), said.get("added")
        kind, status, settings = said.get("kind"), said.get("status"), said.get("settings")
        if not (isinstance(id, str) and isinstance(name, str) and isinstance(added, str)):
            return None
        if kind not in ("timeline", "photos") or status not in _JOB_STATUSES:
            return None
        if not isinstance(settings, Mapping):
            return None
        offset, revision = said.get("utc_offset"), said.get("revision")
        listed = said.get("files")
        files = (
            tuple(one for one in cast("list[object]", listed) if isinstance(one, str))
            if isinstance(listed, list)
            else ()
        )
        return cls(
            id=id,
            name=name,
            kind=kind,
            settings=dict(cast("Mapping[str, Any]", settings)),
            status=status,
            added=added,
            utc_offset=offset if type(offset) is int else 0,
            preset=_text(said, "preset"),
            output=_text(said, "output"),
            progress=_told(said, "progress"),
            started=_text(said, "started"),
            ended=_text(said, "ended"),
            revision=revision if type(revision) is int else None,
            render=_text(said, "render"),
            result=_told(said, "result"),
            error=_text(said, "error"),
            files=files,
        )


@dataclass(frozen=True)
class RenderQueue:
    """The render queue of a project, as ``render.queue.list`` answers it.

    Attributes:
        jobs: Its jobs, in the order they are rendered.
        running: Whether a run goes on: ``render.start`` is refused as ``busy`` meanwhile.
        serial: How many times the queue changed since its engine started: of two tellings,
            the one of the greater serial is the later.
        set_aside: The file that a ``renders.json`` that was no table was set aside as.
    """

    jobs: tuple[RenderJob, ...]
    running: bool
    serial: int
    set_aside: str | None = None

    def job(self, id: str) -> RenderJob | None:
        """The job ``id``, if it is in the queue."""
        return next((job for job in self.jobs if job.id == id), None)

    @classmethod
    def of(cls, said: Mapping[str, Any]) -> "RenderQueue":
        """Read the queue as the engine answers or tells it.

        Raises:
            EngineError: It is not what the protocol says.
        """
        listed, running, serial = said.get("jobs"), said.get("running"), said.get("serial")
        if not isinstance(listed, list) or type(running) is not bool or type(serial) is not int:
            raise _unexpected("render.queue.list")
        return cls(
            jobs=tuple(_jobs(cast("list[object]", listed), "render.queue.list")),
            running=running,
            serial=serial,
            set_aside=_text(said, "set_aside"),
        )


def _jobs(listed: object, method: str) -> list[RenderJob]:
    """Read the jobs of an answer.

    Raises:
        EngineError: One of them is not a job.
    """
    if not isinstance(listed, list):
        raise _unexpected(method)
    jobs: list[RenderJob] = []
    for one in cast("list[object]", listed):
        job = RenderJob.of(cast("Mapping[str, Any]", one)) if isinstance(one, Mapping) else None
        if job is None:
            raise _unexpected(method)
        jobs.append(job)
    return jobs


@dataclass(frozen=True)
class RenderPreset:
    """A render preset: the settings of an export under a name (``PROTOCOL.md``, Render presets).

    The presets of the studio are one table in the engine; this client has no copy of it.

    Attributes:
        id: Of the studio's, ``builtin:<key>``; of the user's, the name of its file.
        name: What it is shown by.
        builtin: Whether it comes with the studio: it is then not changed.
        group: ``bilibili``, ``douyin``, ``youtube``, ``master`` or ``audio`` of the studio's,
            ``user`` of the user's.
        extension: The extension of the file that it writes, which says its container.
        settings: Params of ``render.start``, those that are of no one export.
        note: What it is for, and where its numbers are from.
        official: Of the studio's: whether its numbers are those that its platform publishes.
        high_rate_bitrate: The ``bitrate`` of a timeline of more than 30 frames a second.
        keyframe_seconds: The seconds from a key frame to the next.
        quick_export: Whether Quick Export offers it.
    """

    id: str
    name: str
    builtin: bool
    group: str
    extension: str
    settings: dict[str, Any]
    note: str = ""
    official: bool | None = None
    high_rate_bitrate: dict[str, Any] | None = None
    keyframe_seconds: float | None = None
    quick_export: bool = False

    @classmethod
    def of(cls, said: Mapping[str, Any]) -> "RenderPreset | None":
        """Read a preset as the engine lists it; ``None`` where it is not one."""
        id, name, group = said.get("id"), said.get("name"), said.get("group")
        builtin, extension, settings = (
            said.get("builtin"),
            said.get("extension"),
            said.get("settings"),
        )
        if not (isinstance(id, str) and isinstance(name, str) and isinstance(group, str)):
            return None
        if type(builtin) is not bool or not isinstance(extension, str):
            return None
        if not isinstance(settings, Mapping):
            return None
        official, seconds = said.get("official"), said.get("keyframe_seconds")
        return cls(
            id=id,
            name=name,
            builtin=builtin,
            group=group,
            extension=extension,
            settings=dict(cast("Mapping[str, Any]", settings)),
            note=_text(said, "note") or "",
            official=official if type(official) is bool else None,
            high_rate_bitrate=_told(said, "high_rate_bitrate"),
            keyframe_seconds=(
                float(seconds)
                if isinstance(seconds, (int, float)) and not isinstance(seconds, bool)
                else None
            ),
            quick_export=said.get("quick_export") is True,
        )


def _preset(said: object, method: str) -> RenderPreset:
    """Read a preset of an answer.

    Raises:
        EngineError: It is not one.
    """
    preset = RenderPreset.of(cast("Mapping[str, Any]", said)) if isinstance(said, Mapping) else None
    if preset is None:
        raise _unexpected(method)
    return preset


@dataclass(frozen=True)
class PresetSettings:
    """What a render preset gives an export of a timeline, as ``render.presets.apply`` answers.

    Attributes:
        preset: The name of the preset.
        extension: The extension of the file to write.
        settings: The params of ``render.start`` of that timeline by the preset, lacking only
            what is of the one export: its ``path``, its ``range``, its ``subtitle_tracks`` and
            ``replace``.
        warnings: What a person is to be told: ``{"warning": "crop" | "enlarged", "message",
            "timeline", "size"}`` (a vertical preset on a landscape timeline is cut to its
            middle).
    """

    preset: str
    extension: str
    settings: dict[str, Any]
    warnings: tuple[dict[str, Any], ...] = ()

    def job(
        self,
        path: Path | str,
        *,
        name: str | None = None,
        frames: tuple[int, int] | None = None,
        subtitle_tracks: Sequence[str] = (),
        replace: bool = False,
    ) -> dict[str, Any]:
        """A job of the render queue that renders these settings into ``path``.

        Args:
            path: The file to write, an absolute path of the preset's extension. Its name may
                hold variables (``{timeline}``, ``{preset}``, ``{codec}``, ``{resolution}``,
                ``{fps}``, ``{date}``, ``{time}``, ``{counter}``), filled as the job starts.
            name: The name of the job; that of its timeline if it is not given.
            frames: The frames to render, the first and the one after the last; all if it is
                not given.
            subtitle_tracks: The subtitle tracks written beside the film.
            replace: Whether a file that is there already is written over.

        Returns:
            What :meth:`Engine.queue_renders` takes.
        """
        settings: dict[str, Any] = {**self.settings, "path": str(path)}
        if frames is not None:
            settings["range"] = {"from": frames[0], "to": frames[1]}
        if subtitle_tracks:
            settings["subtitle_tracks"] = list(subtitle_tracks)
        if replace:
            settings["replace"] = True
        job: dict[str, Any] = {"settings": settings, "preset": self.preset}
        if name is not None:
            job["name"] = name
        return job


View = Literal["timeline", "source"]
"""A monitor of the engine: the timeline monitor or the source monitor."""

NodeSide = Literal["input", "output"]
"""The picture going into a node of a grade, or coming out of it."""

StillLevel = Literal["clip", "pre_clip", "post_clip"]
"""Which grade of its clip a still keeps: the Node Editor's mode (``PROTOCOL.md``, The Gallery)."""

StillFormat = Literal["auto", "png", "exr"]
"""How a still's picture is written: ``auto`` is a PNG of 16 bits where every value is within
0..1, else an OpenEXR of half floats."""

StillMode = Literal["apply", "append"]
"""Apply Grade (in place of a grade) or Append Node Graph (after its nodes)."""

StillKeyframes = Literal["none", "source_timecode", "start_frame"]
"""Apply Grades Using: without keys (the setting at the frame grabbed), or with them aligned by
source timecode or by start frames."""

KeyAlign = Literal["source_timecode", "start_frame"]
"""How keys copied to another clip are put on its frames."""

AlbumKind = Literal["stills", "powergrade", "memories"]
"""An album of the project's stills, of the PowerGrades that every project shares, or the
project's one album of the memories A-H, which the Gallery does not list."""

_CHANNELS = ("red", "green", "blue", "luma")


@dataclass(frozen=True)
class Channel:
    """The least, most and mean of a channel over a frame: R', G', B' or luma.

    They are signals from 0 to 1, or beyond where the frame is.
    """

    min: float
    max: float
    mean: float


@dataclass(frozen=True)
class Chroma:
    """The chroma of a frame in Cb and Cr, as the vectorscope shows it unzoomed.

    Cb and Cr are from -0.5 to 0.5 within the gamut.

    Attributes:
        centroid: The means of Cb and Cr: a cast where it is off the centre.
        spread: Their standard deviations.
        radius: The root mean square distance from the centroid.
        saturation: The mean distance from the centre.
        hue: The angle of the centroid in degrees counterclockwise from Cb, 0 to 360 (the skin
            tone line is at 123).
    """

    centroid: tuple[float, float]
    spread: tuple[float, float]
    radius: float
    saturation: float
    hue: float


@dataclass(frozen=True)
class Statistics:
    """The figures of every pixel of the frame that a monitor shows.

    They are what ``scopes.statistics`` answers (``PROTOCOL.md``, Scopes).

    Attributes:
        view: The monitor; ``None`` of a frame drawn off screen.
        frame: The frame shown: of the timeline, or of the media for the source monitor.
        width: Its width in pixels.
        height: Its height.
        samples: How many pixels were measured.
        red: R'.
        green: G'.
        blue: B'.
        luma: Luma, of Rec.709's coefficients until the project's colour settings say otherwise.
        chroma: Its chroma.
        percentiles: For each of ``red``, ``green``, ``blue`` and ``luma``, the signal below which
            ``"1"``, ``"50"`` and ``"99"`` percent of the pixels are.
        histogram: For each channel, how many pixels are in each of ``bins`` levels from 0 to 1.
        bins: How many levels the histogram has.
        timeline: The timeline of a frame drawn off screen or of a node.
        node: Of the picture at a node, ``{"grade", "node", "at"}``.
    """

    view: View | None
    frame: int
    width: int
    height: int
    samples: int
    red: Channel
    green: Channel
    blue: Channel
    luma: Channel
    chroma: Chroma
    percentiles: dict[str, dict[str, float]]
    histogram: dict[str, list[int]]
    bins: int
    timeline: str | None = None
    node: dict[str, Any] | None = None


@dataclass(frozen=True)
class LutRoot:
    """A folder that LUTs are looked for in: the project's, or one of the library.

    Attributes:
        place: ``project`` or ``library``.
        path: The folder, as the engine has it.
        exists: Whether it is there.
    """

    place: Literal["project", "library"]
    path: str
    exists: bool


LutKind = Literal["1d", "3d", "shaper+3d"]
"""What tables a ``.cube`` has, as ``luts.list`` tells it."""

LutStatus = Literal["ok", "error", "unchecked"]
"""Whether a ``.cube`` parses, as ``luts.list`` tells it."""

LutSize = Literal[17, 33, 65]
"""The points on an edge of a cube that ``grade.export_lut`` bakes, as Generate LUT offers."""

ExchangeFormat = Literal["otio", "fcpxml", "edl", "marker_edl", "marker_csv", "cdl", "ccc"]
"""What ``timeline.export`` writes a timeline as: OpenTimelineIO, FCPXML 1.10, the CMX 3600 EDL
of one track of picture, the EDL or the CSV of its markers, or the ASC CDLs of the clips of a
track alone, as a ``ColorDecisionList`` or a ``ColorCorrectionCollection``."""

ExchangeSource = Literal["otio", "otioz", "edl", "fcpxml"]
"""What ``timeline.import`` reads a file as, where its name does not say."""


@dataclass(frozen=True)
class Lut:
    """A ``.cube`` file under a root, by the name that a corrector's ``lut`` gives it.

    Attributes:
        name: Its path from its root, ``/`` between folders.
        root: The index of its root in :attr:`LutLibrary.roots`.
        size: Its size in bytes.
        modified_us: When it was last written, in microseconds since 1970 (UTC).
        shadowed: Whether a root before it has a file of the same name, which a node of that
            name reads instead.
        kind: Its tables: ``1d``, ``3d``, or ``shaper+3d`` (a 1D shaper before the cube, as
            Resolve writes them); ``None`` where it cannot be told, or the engine does not say.
        status: Whether it parses as the engine reads it when it grades: ``ok``; ``error``
            (``message`` says why), a file that cannot be used; or ``unchecked``, not parsed by
            the list (its time ran out, or the file is very long), and so for an engine from
            before the list said it.
        message: Why it does not parse, where ``status`` is ``error``.
    """

    name: str
    root: int
    size: int
    modified_us: int | None
    shadowed: bool
    kind: LutKind | None = None
    status: LutStatus = "unchecked"
    message: str | None = None


@dataclass(frozen=True)
class LutLibrary:
    """The roots of LUTs and the LUTs in them, as ``luts.list`` answers them.

    The roots are in the order that a name is looked for in them.

    Attributes:
        roots: The folder of the project, then each folder of the library.
        luts: The LUTs, by root, then by name.
        truncated: Whether there were more than the engine lists.
    """

    roots: list[LutRoot]
    luts: list[Lut]
    truncated: bool


class Rendering:
    """A render that the engine does in the background, as :meth:`Engine.render` started it.

    What the engine tells of it is heard from before it was started, so none of it is missed.
    :meth:`progress` passes it on until the render is over, and :meth:`finished` waits for that.
    The render goes on in the engine whether or not it is followed here: :meth:`cancel` stops it.

    Attributes:
        job: What the engine knows the render by.
    """

    def __init__(self, engine: "Engine", job: str, heard: "Changes") -> None:
        self.job = job
        self._engine = engine
        self._heard = heard
        self._last: Progress | None = None

    @property
    def last(self) -> Progress | None:
        """What was told of the render last, if anything was."""
        return self._last

    async def progress(self) -> AsyncIterator[Progress]:
        """Pass on what the engine tells of the render, up to and with how it ended.

        Raises:
            EngineError: The connection to the engine was lost, or it was closed. The render may
                go on in the engine all the same.
        """
        if self._last is not None and self._last.over:
            yield self._last
            return
        try:
            async for told in self._heard:
                if told.method != "render.progress":
                    continue
                progress = Progress.of(told.params)
                if progress is None or progress.job != self.job:
                    continue
                self._last = progress
                yield progress
                if progress.over:
                    return
        finally:
            if self._last is not None and self._last.over:
                await self._heard.aclose()
        raise EngineError(
            f"the connection to the engine was closed before render {self.job} ended",
            code=UNREACHABLE,
        )

    async def finished(self, told: Callable[[Progress], object] | None = None) -> Progress:
        """Wait for the render to end, and return how it ended.

        Args:
            told: What is called with each thing told of it, as it comes, the last included.

        Raises:
            EngineError: The connection to the engine was lost, or it was closed.
        """
        async for progress in self.progress():
            if told is not None:
                told(progress)
        return cast("Progress", self._last)

    async def cancel(self) -> None:
        """Ask the engine to stop the render. Its end is told as ``cancelled``, unless it ended.

        Raises:
            EngineError: The engine refused, as for a render that it does not know.
        """
        await self._engine._call("render.cancel", {"job": self.job})  # pyright: ignore[reportPrivateUsage]

    async def aclose(self) -> None:
        """Hear nothing more of the render. It goes on in the engine."""
        await self._heard.aclose()


class QueueRun:
    """A run of the render queue, as :meth:`Engine.start_render_queue` started it.

    What the engine tells of the queue is heard from before the run was asked for, so none of it
    is missed. :meth:`progress` passes on what the exports of its jobs tell until the run is
    over, and :meth:`finished` waits for that. The run goes on in the engine whether or not it
    is followed here: :meth:`stop` ends it.

    Attributes:
        jobs: The jobs of the run, by their ids.
    """

    def __init__(
        self, engine: "Engine", jobs: Sequence[str], serial: int, heard: "Changes"
    ) -> None:
        self.jobs = tuple(jobs)
        self._engine = engine
        self._serial = serial
        self._heard = heard
        self._over: RenderQueue | None = None

    def ended(self, queue: RenderQueue) -> None:
        """Say that the run was over already, with the queue as it was then."""
        self._over = queue

    @property
    def over(self) -> RenderQueue | None:
        """The queue as it was when the run was over, once it is."""
        return self._over

    async def progress(self) -> AsyncIterator[Progress]:
        """Pass on what the engine tells of the jobs of the run, until the run is over.

        Each is as ``render.progress`` tells it, with ``job`` the job of the queue. A job that
        cannot be started tells nothing: how each job ended is in the queue (:attr:`over`).

        Raises:
            EngineError: The connection to the engine was lost, or it was closed. The run may go
                on in the engine all the same.
        """
        if self._over is not None:
            return
        try:
            async for told in self._heard:
                if told.method == "render.queue.progress":
                    progress = Progress.of(told.params)
                    if progress is not None and progress.job in self.jobs:
                        yield progress
                elif told.method == "render.queue.changed":
                    queue = RenderQueue.of(told.params)
                    # Told by several threads of the engine, in any order: one from before the
                    # run was started says nothing of it.
                    if queue.serial >= self._serial and not queue.running:
                        self._over = queue
                        return
        finally:
            if self._over is not None:
                await self._heard.aclose()
        raise EngineError(
            "the connection to the engine was closed before the run of the render queue ended",
            code=UNREACHABLE,
        )

    async def finished(self, told: Callable[[Progress], object] | None = None) -> list[RenderJob]:
        """Wait for the run to be over, and return its jobs as they are then.

        A job that was removed meanwhile is left out; one that the run was stopped before is
        still ``queued``.

        Args:
            told: What is called with each thing told of the jobs, as it comes.

        Raises:
            EngineError: The connection to the engine was lost, or it was closed.
        """
        async for progress in self.progress():
            if told is not None:
                told(progress)
        queue = cast("RenderQueue", self._over)
        return [job for job in queue.jobs if job.id in self.jobs]

    async def stop(self) -> str | None:
        """End the run: the job that renders is cancelled, the others go on waiting.

        Returns:
            The job that was rendering, if one was.
        """
        return await self._engine.stop_render_queue()

    async def aclose(self) -> None:
        """Hear nothing more of the run. It goes on in the engine."""
        await self._heard.aclose()


class Tracking:
    """A track that the engine runs in the background, as :meth:`Engine.track` started it.

    What the engine tells of it, ``track.progress`` as it goes and ``track.state`` at its end, it
    tells the connection that started it alone; it is heard from before the track was asked for,
    so none of it is missed. :meth:`ended` waits for the end, and may be waited on again after a
    wait that was given up on. The track goes on in the engine whether or not it is followed
    here: :meth:`stop` ends it between frames, and what it tracked is kept.

    Attributes:
        job: What the engine knows the track by.
        started: What ``track.start`` answered: ``first``, ``last``, ``frame_size``,
            ``direction`` and, of the patterns of a Tracker, ``trackers``; or what
            ``track.stabilize`` answered: ``first``, ``last``, ``frame_size`` and ``method``.
    """

    def __init__(self, engine: "Engine", started: dict[str, Any], heard: "Changes") -> None:
        self.job = str(started["job"])
        self.started = started
        self._engine = engine
        self._heard = heard
        self._last: dict[str, Any] | None = None
        self._end: dict[str, Any] | None = None

    @property
    def last(self) -> dict[str, Any] | None:
        """What ``track.progress`` told of the track last, if it told anything."""
        return self._last

    async def ended(self) -> dict[str, Any]:
        """Wait for the track to end, and return what ``track.state`` told of it.

        Raises:
            EngineError: The connection to the engine was lost, or it was closed. The engine
                ends a track whose connection went.
        """
        if self._end is not None:
            return self._end
        async for told in self._heard:
            if told.params.get("job") != self.job:
                continue
            if told.method == "track.progress":
                self._last = told.params
                relay(
                    Progress(
                        self.job,
                        "running",
                        int(told.params.get("frame") or 0),
                        int(told.params.get("frames") or 0),
                        stage="tracking",
                    )
                )
            elif told.method == "track.state":
                self._end = told.params
                await self._heard.aclose()
                return told.params
        raise EngineError(
            f"the connection to the engine was closed before track {self.job} ended",
            code=UNREACHABLE,
        )

    async def stop(self) -> None:
        """Ask the engine to end the track between frames. Its end is told as ``stopped``.

        Raises:
            EngineError: The engine refused, as for a track that is over (``job``).
        """
        await self._engine._call("track.stop", {"job": self.job})  # pyright: ignore[reportPrivateUsage]

    async def waited(
        self, seconds: float, *, stop_seconds: float = _STOP_SECONDS
    ) -> tuple[dict[str, Any] | None, bool]:
        """How the track ended, waited for ``seconds`` at most, and whether it took longer.

        One that takes longer is stopped, and how it ended then is waited for ``stop_seconds``
        more; one whose wait is given up on, as when the call is cancelled, is stopped too.
        Nothing more of the track is heard after.

        Returns:
            What ``track.state`` told, or ``None`` where a track that was stopped told nothing in
            time; and whether it was stopped for taking longer than ``seconds``.
        """
        try:
            with contextlib.suppress(TimeoutError):
                async with asyncio.timeout(seconds):
                    return await self.ended(), False
            # It ends between frames. One that ended meanwhile is no longer the engine's to
            # stop, and its end has been told.
            with contextlib.suppress(EngineError):
                await self.stop()
            with contextlib.suppress(TimeoutError):
                async with asyncio.timeout(stop_seconds):
                    return await self.ended(), True
            return None, True
        except asyncio.CancelledError:
            with contextlib.suppress(EngineError, TimeoutError):
                async with asyncio.timeout(stop_seconds):
                    await self.stop()
            raise
        finally:
            await self.aclose()

    async def aclose(self) -> None:
        """Hear nothing more of the track. It goes on in the engine."""
        await self._heard.aclose()


# Photos, as the agent reaches them (PROTOCOL.md, "The agent's look at photos", "Selections of
# photos", "The pixel store of a project", "Jobs on photos", "Beauty of photos", "Inference").
# Each answer is kept as the engine wrote it, checked against what the protocol says, and typed.

SelectMode = Literal["replace", "add", "subtract", "intersect"]
"""How what ``photo.select`` selects is put together with the selection that the version has: in
its place, the more of either, the old where the new leaves it, or the less of the two
(Photoshop's New, Add, Subtract and Intersect)."""

PixelFormat = Literal["rgba16f", "r8", "rg16f"]
"""A format of the sets of the pixel store of a project: the pixels of a pixel layer (four half
floats, premultiplied, linear BT.2020), a mask, a selection or a freeze mask (a byte), or the
field of a liquify layer (two half floats, a displacement)."""

PhotoFlag = Literal["none", "pick", "reject"]
"""The flag of a photo."""

PhotoJobOutcome = Literal["done", "cancelled", "failed"]
"""How a job on a photo ended: what it made is applied only where it is ``done``."""

AiDevice = Literal["cpu", "gpu"]
"""Where inference runs: on the processor, or on the graphics card, through DirectML on Windows
and through CoreML on macOS."""

AiModelState = Literal["missing", "installed", "imported", "corrupt", "unpinned", "partial"]
"""How the files of a model, or of a runtime, stand on this machine: none there, all there and
checked, taken in by hand, one of them not what the registry says, one whose SHA-256 is not
pinned yet (it cannot be downloaded, only taken in by hand), or some of them there."""

_PHOTO_FLAGS: tuple[PhotoFlag, ...] = ("none", "pick", "reject")
_OUTCOMES: tuple[PhotoJobOutcome, ...] = ("done", "cancelled", "failed")
_DEVICES: tuple[AiDevice, ...] = ("cpu", "gpu")
_MODEL_STATES: tuple[AiModelState, ...] = (
    "missing",
    "installed",
    "imported",
    "corrupt",
    "unpinned",
    "partial",
)

_HASH = re.compile(r"[0-9a-f]{64}")
"""The form of the hash of a set of the pixel store: 64 lowercase hexadecimal digits."""


class PhotoAlbum(TypedDict):
    """An album of photos of the project, as ``photos.list`` tells it.

    Attributes:
        id: ``l`` and a number.
        name: What it is shown by.
        parent: The album that it is inside; left out (or ``None``) at the top level.
        photos: Its photos, in the order of its filmstrip.
    """

    id: str
    name: str
    parent: NotRequired[str | None]
    photos: list[str]


class ListedPhoto(TypedDict):
    """A photo of the project, as ``photos.list`` tells it.

    Attributes:
        id: ``p`` and a number.
        media: The still that its current version is drawn from: the version's own, or the
            photo's.
        file: The file of that still.
        width: How wide its current version is as its frame shows it, in output pixels, and
        height: how high.
        rating: Its stars, 0 (unrated) to 5.
        flag: Its flag.
        label: Its colour label, or ``None``.
        version: The place of its current version among its versions, from 0, of
        versions: how many it has.
        layers: How many layers its current version has, its grade layer not counted.
        edited: Whether its current version is edited.
        selection: Whether its current version has a selection.
    """

    id: str
    media: str
    file: str
    width: int
    height: int
    rating: int
    flag: PhotoFlag
    label: str | None
    version: int
    versions: int
    layers: int
    edited: bool
    selection: bool


class PhotosPage(TypedDict):
    """The albums of the project and a page of its photos, as ``photos.list`` answers them.

    Attributes:
        albums: Every album of the project, in the order of the tree: each album, then the
            albums inside it, then the next beside it.
        photos: The photos of the page, in the order of the project, or of the album asked.
        total: How many photos there are, of every page.
        offset: How many were skipped before the first of the page.
    """

    albums: list[PhotoAlbum]
    photos: list[ListedPhoto]
    total: int
    offset: int


class LookArea(TypedDict):
    """A part of a photo in whole output pixels, the photo as its frame shows it."""

    x: int
    y: int
    width: int
    height: int


class LookClipped(TypedDict):
    """The shares of the pixels of each channel of a look that are clipped.

    Attributes:
        shadows: To black, of red, green and blue, and
        highlights: to white.
    """

    shadows: list[float]
    highlights: list[float]


class LookStats(TypedDict):
    """The figures of a picture that ``photo.look`` drew, by channel: red, green, then blue.

    Values are from 0 to 1, as the PNG holds them.

    Attributes:
        min: The least value of each channel,
        mean: the mean value of each, and
        max: the most.
        clipped: The shares of each that are clipped.
    """

    min: list[float]
    mean: list[float]
    max: list[float]
    clipped: LookClipped


class PhotoLook(TypedDict):
    """A part of a photo as the Photo page shows it, as ``photo.look`` drew it for the agent.

    Attributes:
        photo: The photo.
        version: The place of the version drawn among its versions.
        width: How wide the picture is, in its own pixels, and
        height: how high.
        area: What of the photo it shows.
        scale: How many of its pixels an output pixel was drawn as.
        bits: The bits of a channel of the PNG.
        png: The picture, a PNG of R'G'B', in base64 (it is checked to be one).
        stats: Its figures.
    """

    photo: str
    version: int
    width: int
    height: int
    area: LookArea
    scale: float
    bits: Literal[16, 8]
    png: str
    stats: LookStats


class PhotoSelected(TypedDict):
    """What ``photo.select`` answers.

    Attributes:
        revision: The revision of the project after it: of its one step, or the revision that
            was where nothing changed.
        empty: Whether nothing is selected now: the version then has no selection.
        bounds: What is selected now lies within: ``[x, y, width, height]`` in output pixels;
            ``None`` where nothing is.
    """

    revision: int
    empty: bool
    bounds: list[float] | None


class SelectionCopied(TypedDict):
    """What ``photo.selection.copy`` answers.

    Attributes:
        layer: The new pixel layer, as the project writes a layer, its id empty: it is not
            added. :func:`clavilux.video.edits.add_layer` adds it, to this photo or another.
        revision: Of a cut, the revision of the step that cleared the pixels from their layer.
    """

    layer: dict[str, Any]
    revision: NotRequired[int]


class EmptySet(TypedDict):
    """The empty set of the pixel store that a new pixel or liquify layer, or a mask, starts from.

    Attributes:
        hash: What it is named by: 64 lowercase hexadecimal digits.
        width: How many samples wide it is, and
        height: how high.
        cell: How many pixels of the picture a sample is, each way: 1, a sample centred on each
            pixel; or 4, a sample on each corner of cells of 4 pixels (a field of a liquify
            layer, its freeze mask).
    """

    hash: str
    width: int
    height: int
    cell: int


class PhotoJobProgress(TypedDict):
    """How far a job on a photo has come, as ``photo.job.progress`` tells it.

    Attributes:
        job: The job: ``pj`` and a number.
        photo: The photo that it is on.
        kind: Its kind: ``subject``, ``merge`` …
        stage: Where it is: ``queued`` first, then ``reading`` (the picture), ``model`` (running
            a model), ``faces``, ``people``, ``parts`` (of an analysis), ``filling`` or
            ``writing``.
        share: How far it is, from 0 to 1.
    """

    job: str
    photo: str
    kind: str
    stage: str
    share: float


class PhotoJobFinished(TypedDict):
    """How a job on a photo ended, as ``photo.job.finished`` tells it.

    Attributes:
        job: The job: ``pj`` and a number.
        photo: The photo that it was on.
        kind: Its kind.
        outcome: How it ended.
        revision: The revision of the one step that it made, where it changed the project.
        reason: Why it failed: ``stale`` (what it read changed meanwhile, and nothing was
            applied), ``model`` (a model that it needs is not installed), ``too_large``,
            ``refused`` (the project refused what it made), ``not_yet`` …; ``cancelled`` of one
            that was cancelled.
        message: What the engine said of why it failed.
        result: What it made, by its kind (``{"layer"}``, ``{"empty"}``, ``{"version",
            "media"}`` …), or of a failure what more there is to say of it (``{"model"}`` of the
            model that is not installed, ``{"most_factor"}``).
    """

    job: str
    photo: str
    kind: str
    outcome: PhotoJobOutcome
    revision: NotRequired[int]
    reason: NotRequired[str]
    message: NotRequired[str]
    result: NotRequired[dict[str, Any] | None]


class AnalysedFace(TypedDict):
    """A face of the analysis of a photo, as ``photo.analysis`` tells it.

    Attributes:
        id: ``f1`` (the widest), ``f2`` …
        rect: Where it is: ``[x, y, width, height]`` in output pixels.
        width: How wide the face is from one side to the other (its F).
        score: How sure its finding is, from 0 to 1.
        subject: Whether it is of a subject: at least 0.4 times as wide as the widest face.
        yaw: How it is turned, in degrees: left or right,
        pitch: up or down, and
        roll: about the line of sight.
    """

    id: str
    rect: list[float]
    width: float
    score: float
    subject: bool
    yaw: float
    pitch: float
    roll: float


class AnalysedPerson(TypedDict):
    """A person of the analysis of a photo, as ``photo.analysis`` tells it.

    Attributes:
        id: ``b1`` (the largest), ``b2`` …
        rect: Where the person is: ``[x, y, width, height]`` in output pixels.
        score: How sure the finding is, from 0 to 1.
        band: The rows of the upright picture that the legs of the person are stretched over,
            ``[y0, y1]``: what a reshape layer that sets ``legs`` or ``person`` writes as its
            ``band``. Left out (or ``None``) where the legs are not seen.
    """

    id: str
    rect: list[float]
    score: float
    band: NotRequired[list[float] | None]


class ReshapeHints(TypedDict):
    """What the reshape layer of a version bends and stretches that a user may not want.

    Attributes:
        bent: How many straight lines of the background the reshaping of the body bends.
        legs_faces: How many faces of other people lie inside the band of the legs, and are
            stretched with them.
    """

    bent: int
    legs_faces: int


class PhotoAnalysis(TypedDict):
    """The analysis of the faces and the people of a photo, as ``photo.analysis`` answers it.

    It is of the current version of the photo.

    Attributes:
        photo: The photo.
        analysed: Whether its picture has an analysis: none is made by ``photo.analysis`` (the
            job ``analyze`` makes one, and the engine makes one for a beauty or a reshape layer
            by itself).
        faces: The faces found, the widest first.
        people: The people found, the largest first.
        reshape: Of its reshape layer, what it bends and stretches; left out without one.
    """

    photo: str
    analysed: bool
    faces: list[AnalysedFace]
    people: list[AnalysedPerson]
    reshape: NotRequired[ReshapeHints]


class AiRuntime(TypedDict):
    """The runtime of inference (ONNX Runtime), as ``ai.models`` tells it.

    Attributes:
        available: Whether models can be run now.
        device: Where they run: on the device loaded, else the one that they would run on.
        wanted: Where the user wants them run: on the processor unless set. Another runtime
            than the one loaded is taken at the next start of the engine.
        loaded: The runtime loaded, ``{"version", "device"}``; ``None`` before one is.
        cpu: The runtime of the processor that the app ships, ``{"path", "version"}``;
            ``None`` where it is not there.
        gpu: The runtime of the card, ``{"installed", "version"}``, downloaded when it is
            asked for.
        problem: Why models do not run as wanted, where they do not: ``no_runtime``,
            ``old_runtime``, ``runtime_failed``, ``gpu_missing``, ``gpu_failed`` or ``restart``.
        detail: What happened, in words, with the paths and the versions concerned.
        memory: What the models loaded take, ``{"models"}`` in bytes (estimated), and what the
            engine takes of the card, ``card`` (``{"used", "budget"}``), where that is known.
    """

    available: bool
    device: AiDevice
    wanted: AiDevice
    loaded: dict[str, Any] | None
    cpu: dict[str, Any] | None
    gpu: dict[str, Any]
    problem: NotRequired[str]
    detail: NotRequired[str]
    memory: dict[str, Any]


class AiModel(TypedDict):
    """A model of the registry of inference, as ``ai.models`` tells it with its state here.

    Attributes:
        id: What it is known by: ``birefnet_lite``, ``migan`` …
        version: Its version.
        title: What it is shown by.
        purpose: The kinds of the jobs on photos that need it: ``subject``, ``remove`` …;
            left out where none does, as the registry leaves it out.
        licence: Its licence.
        notice: What its card asks to be said of it, where it asks something.
        source: Where its card is, where the registry says.
        memory: The bytes that it takes while it is loaded, estimated, where the registry
            says.
        files: Its files, each with its ``name``, ``size`` and ``sha256`` (``None`` until they
            are pinned), ``urls``, ``role`` (``licence`` of a licence that goes with it), where
            it is (``path``) or is being downloaded (``part``), and its ``state``.
        state: How its files stand here: ``installed`` and ``imported`` can be run.
        loaded: Whether it is loaded now, to be run.
        licence_missing: ``True`` where it was taken in by hand without the files of its
            licence.
    """

    id: str
    version: str
    title: str
    purpose: NotRequired[list[str]]
    licence: str
    notice: NotRequired[str]
    source: NotRequired[str]
    memory: NotRequired[int]
    files: list[dict[str, Any]]
    state: AiModelState
    loaded: bool
    licence_missing: NotRequired[bool]


class AiModels(TypedDict):
    """The runtime of inference and the models of its registry, as ``ai.models`` answers.

    Attributes:
        runtime: The runtime, and where it runs.
        runtimes: The runtimes of the registry that are downloaded when they are asked for (that
            of DirectML, for the card, on Windows; none on macOS, where the runtime of the
            processor runs the card too, with CoreML), each with its ``state`` and its ``files``.
        models: The models of the registry, each with how it stands here.
    """

    runtime: AiRuntime
    runtimes: list[dict[str, Any]]
    models: list[AiModel]


def _is_text(value: object) -> bool:
    return isinstance(value, str)


def _is_whole(value: object) -> bool:
    return type(value) is int


def _is_number(value: object) -> bool:
    return isinstance(value, (int, float)) and not isinstance(value, bool)


def _is_yes(value: object) -> bool:
    return type(value) is bool


def _is_texts(value: object) -> bool:
    return isinstance(value, list) and all(_is_text(one) for one in cast("list[object]", value))


def _is_numbers(value: object) -> bool:
    return isinstance(value, list) and all(_is_number(one) for one in cast("list[object]", value))


def _is_rect(value: object) -> bool:
    return _is_numbers(value) and len(cast("list[object]", value)) == 4


def _is_pair(value: object) -> bool:
    return _is_numbers(value) and len(cast("list[object]", value)) == 2


def _is_object(value: object) -> bool:
    return isinstance(value, dict)


def _is_flag(value: object) -> bool:
    return value in _PHOTO_FLAGS


def _is_device(value: object) -> bool:
    return value in _DEVICES


def _is_bits(value: object) -> bool:
    return _is_whole(value) and value in (8, 16)


def _is_cell(value: object) -> bool:
    return _is_whole(value) and value in (1, 4)


def _is_hash(value: object) -> bool:
    return isinstance(value, str) and _HASH.fullmatch(value) is not None


def _is_state(value: object) -> bool:
    return value in _MODEL_STATES


def _is_outcome(value: object) -> bool:
    return value in _OUTCOMES


def _is_object_or_none(value: object) -> bool:
    return value is None or isinstance(value, dict)


def _is_text_or_none(value: object) -> bool:
    return value is None or isinstance(value, str)


def _is_rect_or_none(value: object) -> bool:
    return value is None or _is_rect(value)


def _is_png(value: object) -> bool:
    """Whether ``value`` is a PNG in base64."""
    if not isinstance(value, str):
        return False
    try:
        data = base64.b64decode(value, validate=True)
    except ValueError:
        return False
    return data.startswith(b"\x89PNG\r\n\x1a\n")


def _held(said: Mapping[str, Any], method: str, **kinds: Callable[[object], bool]) -> None:
    """Refuse an answer of ``method`` where a key of ``kinds`` is not there, or is not of its kind.

    Raises:
        EngineError: It is not what the protocol says.
    """
    for key, kind in kinds.items():
        if key not in said or not kind(said[key]):
            raise _unexpected(method)


def _maybe(said: Mapping[str, Any], method: str, **kinds: Callable[[object], bool]) -> None:
    """Refuse an answer of ``method`` where a key of ``kinds`` that it writes is not of its kind.

    A key that is left out, or written ``null``, is taken.

    Raises:
        EngineError: It is not what the protocol says.
    """
    for key, kind in kinds.items():
        if said.get(key) is not None and not kind(said[key]):
            raise _unexpected(method)


def _photos_page(said: dict[str, Any]) -> PhotosPage:
    """Check the answer of ``photos.list``.

    Raises:
        EngineError: It is not what the protocol says.
    """
    method = "photos.list"
    _held(said, method, total=_is_whole, offset=_is_whole)
    for album in _objects(said.get("albums"), method):
        _held(album, method, id=_is_text, name=_is_text, photos=_is_texts)
        _maybe(album, method, parent=_is_text)
    for row in _objects(said.get("photos"), method):
        _held(row, method, id=_is_text, media=_is_text, file=_is_text, flag=_is_flag)
        _held(row, method, label=_is_text_or_none, edited=_is_yes, selection=_is_yes)
        _held(row, method, width=_is_whole, height=_is_whole, rating=_is_whole)
        _held(row, method, version=_is_whole, versions=_is_whole, layers=_is_whole)
    return cast("PhotosPage", said)


def _photo_look(said: dict[str, Any]) -> PhotoLook:
    """Check the answer of ``photo.look``.

    Raises:
        EngineError: It is not what the protocol says, or its PNG is none.
    """
    method = "photo.look"
    _held(said, method, photo=_is_text, version=_is_whole, width=_is_whole, height=_is_whole)
    _held(said, method, scale=_is_number, bits=_is_bits, png=_is_png, area=_is_object)
    _held(said["area"], method, x=_is_whole, y=_is_whole, width=_is_whole, height=_is_whole)
    stats = _object(said.get("stats"), method)
    _held(stats, method, min=_is_numbers, mean=_is_numbers, max=_is_numbers)
    clipped = _object(stats.get("clipped"), method)
    _held(clipped, method, shadows=_is_numbers, highlights=_is_numbers)
    return cast("PhotoLook", said)


def _photo_selected(said: dict[str, Any]) -> PhotoSelected:
    """Check the answer of ``photo.select``.

    Raises:
        EngineError: It is not what the protocol says.
    """
    _held(said, "photo.select", revision=_is_whole, empty=_is_yes, bounds=_is_rect_or_none)
    return cast("PhotoSelected", said)


def _selection_copied(said: dict[str, Any]) -> SelectionCopied:
    """Check the answer of ``photo.selection.copy``: a pixel layer, and the revision of a cut.

    Raises:
        EngineError: It is not what the protocol says.
    """
    method = "photo.selection.copy"
    content = _object(_object(said.get("layer"), method).get("content"), method)
    if content.get("kind") != "pixel":
        raise _unexpected(method)
    _maybe(said, method, revision=_is_whole)
    return cast("SelectionCopied", said)


def _empty_set(said: dict[str, Any]) -> EmptySet:
    """Check the answer of ``photo.empty``.

    Raises:
        EngineError: It is not what the protocol says.
    """
    method = "photo.empty"
    _held(said, method, hash=_is_hash, width=_is_whole, height=_is_whole, cell=_is_cell)
    return cast("EmptySet", said)


def _job_progress(params: Mapping[str, Any]) -> PhotoJobProgress | None:
    """Read ``photo.job.progress``; ``None`` where it is not what the protocol says."""
    texts = all(_is_text(params.get(key)) for key in ("job", "photo", "kind", "stage"))
    if not texts or not _is_number(params.get("share")):
        return None
    return cast("PhotoJobProgress", dict(params))


def _job_finished(params: Mapping[str, Any]) -> PhotoJobFinished | None:
    """Read ``photo.job.finished``; ``None`` where it is not what the protocol says."""
    texts = all(_is_text(params.get(key)) for key in ("job", "photo", "kind"))
    if not texts or not _is_outcome(params.get("outcome")):
        return None
    for key, kind in (
        ("revision", _is_whole),
        ("reason", _is_text),
        ("message", _is_text),
        ("result", _is_object),
    ):
        if params.get(key) is not None and not kind(params[key]):
            return None
    return cast("PhotoJobFinished", dict(params))


def _photo_analysis(said: dict[str, Any]) -> PhotoAnalysis:
    """Check the answer of ``photo.analysis``.

    Raises:
        EngineError: It is not what the protocol says.
    """
    method = "photo.analysis"
    _held(said, method, photo=_is_text, analysed=_is_yes)
    for face in _objects(said.get("faces"), method):
        _held(face, method, id=_is_text, rect=_is_rect, subject=_is_yes)
        _held(face, method, width=_is_number, score=_is_number)
        _held(face, method, yaw=_is_number, pitch=_is_number, roll=_is_number)
    for person in _objects(said.get("people"), method):
        _held(person, method, id=_is_text, rect=_is_rect, score=_is_number)
        _maybe(person, method, band=_is_pair)
    if said.get("reshape") is not None:
        _held(_object(said["reshape"], method), method, bent=_is_whole, legs_faces=_is_whole)
    return cast("PhotoAnalysis", said)


def _ai_models(said: dict[str, Any]) -> AiModels:
    """Check the answer of ``ai.models``.

    Raises:
        EngineError: It is not what the protocol says.
    """
    method = "ai.models"
    runtime = _object(said.get("runtime"), method)
    _held(runtime, method, available=_is_yes, device=_is_device, wanted=_is_device)
    _held(runtime, method, loaded=_is_object_or_none, cpu=_is_object_or_none)
    _held(runtime, method, gpu=_is_object, memory=_is_object)
    _maybe(runtime, method, problem=_is_text, detail=_is_text)
    for entry in _objects(said.get("runtimes"), method):
        _held(entry, method, id=_is_text, state=_is_state)
        _ = _objects(entry.get("files"), method)
    for model in _objects(said.get("models"), method):
        _held(model, method, id=_is_text, version=_is_text, title=_is_text)
        _held(model, method, state=_is_state, loaded=_is_yes)
        _ = _objects(model.get("files"), method)
        # The registry leaves out a purpose of none, and a source or a memory that it lacks.
        _maybe(model, method, purpose=_is_texts, licence_missing=_is_yes)
    return cast("AiModels", said)


# Video AI, as the agent reaches it (PROTOCOL.md, "Video AI": "Video jobs", "The cache of AI",
# "Transcripts", "Speakers", "Subtitles from audio", "Text-based editing", "Scene cuts", "People",
# "Smart bins, sound classes and beats", "Super Scale and UltraNR", "Dialogue Leveler and
# Dialogue Matcher", "Face Refinement"). Each answer is kept as the engine wrote it, checked
# against what the protocol says, and typed.

VideoJobState = Literal["queued", "running"]
"""Where a video job that has not ended stands: waiting in its lane, or running."""

VideoLane = Literal["gpu", "cpu"]
"""The lane of a video job: that of the graphics card, where its main model runs there, or that
of the processor. Each lane runs one job at a time."""

TranscriptFormat = Literal["text", "srt", "vtt"]
"""What a transcript is exported as: a line of text a sentence, with its timecode and its speaker,
or subtitles of SRT or of WebVTT broken from its words."""

SubtitleFile = Literal["srt", "vtt"]
"""What a track of subtitles is exported as: the text of a file of SRT or of WebVTT. Not
:data:`SubtitleFormat`, which says how an export writes its subtitle tracks."""

_VIDEO_JOB_STATES: tuple[VideoJobState, ...] = ("queued", "running")
_VIDEO_LANES: tuple[VideoLane, ...] = ("gpu", "cpu")


class VideoJobProgress(TypedDict):
    """How far a video job has come, as ``video.job.progress`` tells it to every client.

    Attributes:
        job: The job: ``vj`` and a number.
        kind: Its kind: ``transcribe``, ``scene_cuts`` …
        subject: What it is of: ``{"media"}`` (an id, or a list of them), ``{"timeline"}``,
            ``{"timeline", "clip"}``, or ``{"timeline", "clip", "node"}`` of a node of a grade or
            of a composition.
        stage: Where it is: ``queued`` first, then the stages of its kind.
        share: How far it is within the stage, from 0 to 1.
        done: Of a kind that makes a series, the runs of what is made, ``[[first, last], …]``
            (source frames, or blocks of sound), so that what is analysed can be drawn.
        eta: How many seconds it has left, as its kind estimates them.
        own: ``True`` of a job that the engine asked itself, to fill what the project asks.
    """

    job: str
    kind: str
    subject: dict[str, Any]
    stage: str
    share: float
    done: NotRequired[list[list[int]]]
    eta: NotRequired[float]
    own: NotRequired[bool]


class ListedVideoJob(TypedDict):
    """A video job that has not ended, as ``video.jobs`` lists it.

    Attributes:
        job: The job: ``vj`` and a number.
        kind: Its kind.
        subject: What it is of, as :class:`VideoJobProgress` says.
        lane: The lane that it waits or runs in.
        state: Whether it waits (``queued``) or runs.
        stage: Where it is, as it was told last.
        share: How far it is within the stage, from 0 to 1.
        own: Whether the engine asked it itself.
        asker: The kind of client that asked it: ``desktop``, ``agent`` or ``cli``; left out of
            one that the engine asked.
    """

    job: str
    kind: str
    subject: dict[str, Any]
    lane: VideoLane
    state: VideoJobState
    stage: str
    share: float
    own: bool
    asker: NotRequired[str]


class VideoCacheKind(TypedDict):
    """What the cache of AI holds of one kind of series, as ``video.cache`` tells it.

    Attributes:
        kind: The kind of the series: ``scene``, ``mask``, ``depth``, ``stems`` …
        bytes: How many bytes they take.
        series: How many series of the kind there are.
    """

    kind: str
    bytes: int
    series: int


class VideoCache(TypedDict):
    """The cache of AI of the project (``cache/ai/``), as ``video.cache`` answers it.

    It holds the series of results by frame and by block of sound that the video jobs make: what
    is deleted of it is made again where it is wanted.

    Attributes:
        bytes: How many bytes it takes.
        room: How many it may take before the least used are deleted.
        kinds: What it holds, by the kind of the series.
    """

    bytes: int
    room: int
    kinds: list[VideoCacheKind]


class VideoSeries(TypedDict):
    """What is held of a series that a job would make, as ``video.series`` tells it.

    Attributes:
        media: The media that the series is of.
        done: The runs of its items that are held, ``[[first, last], …]``: source frames, or
            blocks of sound.
    """

    media: str
    done: list[list[int]]


class MediaTranscript(TypedDict):
    """The transcript of media, as ``media.transcript`` answers it.

    Attributes:
        media: The media.
        transcript: The transcript as the pixel store of the project keeps it: its ``version``,
            ``kind``, the identity digest of the ``media`` that it was made of, ``language``,
            ``engine``, ``words`` (each with ``start_us`` and ``end_us`` in media time and its
            ``text``, and where they hold ``joined``, ``silence``, ``deleted``, ``speaker`` and
            ``confidence``) and ``sentences`` (``[first word, end)``); ``None`` where the media
            has none.
        digest: What the project names it by, where it names one.
        stale: ``True`` where it was made of another file than the media's now.
    """

    media: str
    transcript: dict[str, Any] | None
    digest: NotRequired[str]
    stale: NotRequired[bool]


class TranscriptStep(TypedDict):
    """A transcript changed, as ``transcript.edit`` and ``transcript.import`` answer it.

    Attributes:
        revision: The revision of the step that changed it.
        digest: What the media's transcript is named by now.
    """

    revision: int
    digest: str


TimelineWord = TypedDict(
    "TimelineWord",
    {
        "clip": str,
        "track": str,
        "media": str,
        "word": int,
        "from": int,
        "to": int,
        "text": str,
        "joined": NotRequired[bool],
        "silence": NotRequired[bool],
        "deleted": NotRequired[bool],
        "speaker": NotRequired[str],
    },
)
"""A word that a timeline plays, as ``timeline.transcript`` tells it: the ``clip`` that plays it,
its ``track`` and its ``media``; its place among the words of the media's transcript (``word``,
from 0); the frames of the timeline that it is said over, ``from`` to ``to``; its ``text``; and,
where they hold, that it is ``joined`` to the word before it with no space, a ``silence``,
``deleted``, and its ``speaker``."""


class TimelineTranscript(TypedDict):
    """The words that a timeline plays, as ``timeline.transcript`` answers them.

    Attributes:
        revision: The revision of the project that they are of.
        words: The words, in the order of the timeline: by their first frame, then by the place
            of their track.
        pending: The clips whose media has no transcript yet.
    """

    revision: int
    words: list[TimelineWord]
    pending: list[str]


class TextCut(TypedDict):
    """Words cut out of a timeline as one step, as ``timeline.text_edit`` answers it.

    Attributes:
        revision: The revision of the step.
        removed: How many frames of the timeline were taken out.
    """

    revision: int
    removed: int


class SubtitlesImported(TypedDict):
    """Subtitles read into a track as one step, as ``subtitles.import`` answers it.

    Attributes:
        revision: The revision of the step.
        track: The subtitle track that holds them: a new one, or the one whose were replaced.
        cues: How many subtitles it holds.
    """

    revision: int
    track: str
    cues: int


SceneProbabilities = TypedDict(
    "SceneProbabilities",
    {"media": str, "method": str, "from": int, "values": str, "done": list[list[int]]},
)
"""The probabilities of a cut of media, as ``scene.probabilities`` answers them: of ``media``,
found by ``method`` (``model``, by TransNetV2, or ``classic``), of each source frame from
``from``, as ``values``: the base64 of 32-bit floats of little endian, which
:func:`probabilities_of` reads; and ``done``, the runs of source frames that its series holds."""


class PoolAdded(TypedDict):
    """Shots of media added to the media pool as one step, as ``scene.add_to_pool`` answers it.

    Attributes:
        revision: The revision of the step.
        added: The new media, one a shot, in the order of the shots.
    """

    revision: int
    added: list[str]


class PersonSample(TypedDict):
    """Where the face that is shown of a person was seen.

    Attributes:
        media: The media that it was seen in,
        frame: at this source frame,
        rect: there: ``[x, y, width, height]`` in shares of the upright picture.
    """

    media: str
    frame: int
    rect: list[float]


class ListedFace(PersonSample):
    """A track of faces, with its source sample and whether it was assigned by hand."""

    track: int
    manual: bool


class ListedPerson(TypedDict):
    """A person of the project, as ``people.list`` lists it.

    Attributes:
        id: ``pe-`` and 8 hexadecimal digits where a job or a page made it.
        name: Its name; empty for one that is not named.
        role: Its role, as the People Management window shows it; empty for none.
        media: The media that its faces were seen in.
        tracks: How many tracks of faces are its.
        faces: The tracks, their samples and manual assignments.
        sample: Where the face that is shown of it was seen; left out (or ``None``) where it has
            no face.
    """

    id: str
    name: str
    role: str
    media: list[str]
    tracks: int
    faces: list[ListedFace]
    sample: NotRequired[PersonSample | None]


class PeopleList(TypedDict):
    """The people of the project, as ``people.list`` answers them: no face leaves the project.

    Attributes:
        people: The people, named or not, in the order found.
        unassigned: How many tracks of faces are of no person.
        others: Those unassigned tracks and their samples.
    """

    people: list[ListedPerson]
    unassigned: int
    others: list[ListedFace]


class PersonAssigned(TypedDict):
    """Tracks of faces given to a person as one step, as ``people.assign`` answers it.

    Attributes:
        revision: The revision of the step.
        person: The person that they are of now: the one named, or the new one; ``None`` where
            they were untagged.
    """

    revision: int
    person: str | None


class BinMembers(TypedDict):
    """The media that a smart bin of the project holds, as ``smart_bins.members`` tells it.

    Attributes:
        id: The smart bin.
        media: The media that falls in it by its rules, in the order of the project.
    """

    id: str
    media: list[str]


class AutoBin(TypedDict):
    """A collection that the engine makes by itself, as ``smart_bins.members`` tells it.

    Attributes:
        id: ``people:`` and the id of a person, ``sound:`` and a category of sound, or
            ``sound_label:`` and a label of sound.
        name: What it is shown by.
        media: The media that it holds.
    """

    id: str
    name: str
    media: list[str]


class SmartBinMembers(TypedDict):
    """What each smart bin and automatic collection holds, as ``smart_bins.members`` answers.

    Attributes:
        bins: Each smart bin of the project, in its order.
        auto: The collections of people and of sounds that the project's Automatic Smart Bins
            turn on.
    """

    bins: list[BinMembers]
    auto: list[AutoBin]


class MediaBeats(TypedDict):
    """The beats of media, as ``media.beats`` answers them.

    Attributes:
        beats_us: When each beat is, in microseconds of media time, in order.
        downbeats: The places in ``beats_us`` of the first beats of bars.
        bpm: The tempo, in beats a minute.
        meter: How many beats a bar has: 3 or 4, or 0 where it is not told.
    """

    beats_us: list[int]
    downbeats: list[int]
    bpm: float
    meter: int


class NoiseAnalysis(TypedDict):
    """The noise of a frame of a clip, as ``video.nr_analyze`` measures it for UltraNR.

    Attributes:
        luma: The Luma Threshold that the noise asks for, from 0 to 100.
        chroma: The Chroma Threshold that it asks for, from 0 to 100.
        patch: The patch of the picture that was measured: the one given, or the flattest found;
            ``[x, y, width, height]`` in shares of the upright picture.
    """

    luma: float
    chroma: float
    patch: list[float]


class DialogueProfile(TypedDict):
    """What the dialogue of a clip sounds like, as ``sound.dialogue_profile`` captures it.

    It is given to ``sound.match_dialogue`` as it was answered.

    Attributes:
        loudness: Its integrated loudness over its speech, in LUFS; ``None`` where none is heard.
        spectrum: Its long-term level by third of an octave, 31 bands from 20 Hz to 20 kHz, in
            dB; ``None`` of a band that holds nothing.
        rt60: How long its reverberation takes to fall by 60 dB, in seconds; ``None`` where that
            cannot be told.
        model: What measured it: ``dsp/1``.
    """

    loudness: float | None
    spectrum: list[float | None]
    rt60: float | None
    model: str


class DetectedFace(TypedDict):
    """A face found at a frame of a clip, as ``face.detect`` tells it.

    Attributes:
        rect: Where it is: ``[x, y, width, height]`` in shares of the upright picture.
        score: How sure the finding is, from 0 to 1.
    """

    rect: list[float]
    score: float


def _is_wholes(value: object) -> bool:
    return isinstance(value, list) and all(_is_whole(one) for one in cast("list[object]", value))


def _is_runs(value: object) -> bool:
    """Whether ``value`` is runs of whole numbers: ``[[first, last], …]``."""
    return isinstance(value, list) and all(
        _is_wholes(one) and len(cast("list[object]", one)) == 2
        for one in cast("list[object]", value)
    )


def _is_number_or_none(value: object) -> bool:
    return value is None or _is_number(value)


def _is_levels(value: object) -> bool:
    """Whether ``value`` is levels: numbers, or ``None`` of one that is no number."""
    return isinstance(value, list) and all(
        _is_number_or_none(one) for one in cast("list[object]", value)
    )


def _is_lane(value: object) -> bool:
    return value in _VIDEO_LANES


def _is_job_state(value: object) -> bool:
    return value in _VIDEO_JOB_STATES


def _is_floats(value: object) -> bool:
    """Whether ``value`` is 32-bit floats in base64: whole groups of four bytes."""
    if not isinstance(value, str):
        return False
    try:
        data = base64.b64decode(value, validate=True)
    except ValueError:
        return False
    return len(data) % 4 == 0


def _video_job_progress(params: Mapping[str, Any]) -> VideoJobProgress | None:
    """Read ``video.job.progress``; ``None`` where it is not what the protocol says."""
    texts = all(_is_text(params.get(key)) for key in ("job", "kind", "stage"))
    if not texts or not _is_object(params.get("subject")) or not _is_number(params.get("share")):
        return None
    for key, kind in (("done", _is_runs), ("eta", _is_number), ("own", _is_yes)):
        if params.get(key) is not None and not kind(params[key]):
            return None
    return cast("VideoJobProgress", dict(params))


def _video_job_finished(params: Mapping[str, Any]) -> dict[str, Any]:
    """Read ``video.job.finished`` of a job that is waited for: what it told, where it was done.

    Raises:
        EngineError: The job failed or was cancelled (:data:`FAILED`, with what was told of it
            as ``data``), or what was told is not what the protocol says (:data:`UNEXPECTED`).
    """
    told = "video.job.finished"
    _held(params, told, job=_is_text, kind=_is_text, subject=_is_object, outcome=_is_outcome)
    _maybe(params, told, revision=_is_whole, reason=_is_text, message=_is_text)
    _maybe(params, told, result=_is_object, own=_is_yes)
    said = dict(params)
    if said["outcome"] == "done":
        return said
    ended = "was cancelled" if said["outcome"] == "cancelled" else "failed"
    reason, message = said.get("reason"), said.get("message")
    why = f": {reason}" if isinstance(reason, str) and reason != "cancelled" else ""
    if isinstance(message, str):
        why += f" ({message})"
    raise EngineError(f"the {said['kind']} job {said['job']} {ended}{why}", code=FAILED, data=said)


def _listed_video_jobs(said: dict[str, Any]) -> list[ListedVideoJob]:
    """Check the answer of ``video.jobs``.

    Raises:
        EngineError: It is not what the protocol says.
    """
    method = "video.jobs"
    jobs = _objects(said.get("jobs"), method)
    for job in jobs:
        _held(job, method, job=_is_text, kind=_is_text, subject=_is_object, stage=_is_text)
        _held(job, method, lane=_is_lane, state=_is_job_state, share=_is_number, own=_is_yes)
        _maybe(job, method, asker=_is_text)
    return cast("list[ListedVideoJob]", jobs)


def _video_cache(said: dict[str, Any]) -> VideoCache:
    """Check the answer of ``video.cache``.

    Raises:
        EngineError: It is not what the protocol says.
    """
    method = "video.cache"
    _held(said, method, bytes=_is_whole, room=_is_whole)
    for one in _objects(said.get("kinds"), method):
        _held(one, method, kind=_is_text, bytes=_is_whole, series=_is_whole)
    return cast("VideoCache", said)


def _video_series(said: dict[str, Any]) -> list[VideoSeries]:
    """Check the answer of ``video.series``.

    Raises:
        EngineError: It is not what the protocol says.
    """
    method = "video.series"
    series = _objects(said.get("series"), method)
    for one in series:
        _held(one, method, media=_is_text, done=_is_runs)
    return cast("list[VideoSeries]", series)


def _media_transcript(said: dict[str, Any]) -> MediaTranscript:
    """Check the answer of ``media.transcript``: the words of its transcript among it.

    Raises:
        EngineError: It is not what the protocol says.
    """
    method = "media.transcript"
    _held(said, method, media=_is_text, transcript=_is_object_or_none)
    _maybe(said, method, digest=_is_hash, stale=_is_yes)
    if said["transcript"] is not None:
        for word in _objects(_object(said["transcript"], method).get("words"), method):
            _held(word, method, start_us=_is_whole, end_us=_is_whole, text=_is_text)
    return cast("MediaTranscript", said)


def _transcript_step(said: dict[str, Any], method: str) -> TranscriptStep:
    """Check the answer of ``transcript.edit`` or ``transcript.import``.

    Raises:
        EngineError: It is not what the protocol says.
    """
    _held(said, method, revision=_is_whole, digest=_is_hash)
    return cast("TranscriptStep", said)


def _timeline_transcript(said: dict[str, Any]) -> TimelineTranscript:
    """Check the answer of ``timeline.transcript``.

    Raises:
        EngineError: It is not what the protocol says.
    """
    method = "timeline.transcript"
    _held(said, method, revision=_is_whole, pending=_is_texts)
    for word in _objects(said.get("words"), method):
        _held(word, method, clip=_is_text, track=_is_text, media=_is_text, text=_is_text)
        _held(word, method, word=_is_whole, to=_is_whole)
        _maybe(word, method, joined=_is_yes, silence=_is_yes, deleted=_is_yes, speaker=_is_text)
        # `from` is no name of a keyword argument.
        if not _is_whole(word.get("from")):
            raise _unexpected(method)
    return cast("TimelineTranscript", said)


def _text_cut(said: dict[str, Any]) -> TextCut:
    """Check the answer of ``timeline.text_edit``.

    Raises:
        EngineError: It is not what the protocol says.
    """
    _held(said, "timeline.text_edit", revision=_is_whole, removed=_is_whole)
    return cast("TextCut", said)


def _subtitles_imported(said: dict[str, Any]) -> SubtitlesImported:
    """Check the answer of ``subtitles.import``.

    Raises:
        EngineError: It is not what the protocol says.
    """
    _held(said, "subtitles.import", revision=_is_whole, track=_is_text, cues=_is_whole)
    return cast("SubtitlesImported", said)


def _scene_probabilities(said: dict[str, Any]) -> SceneProbabilities:
    """Check the answer of ``scene.probabilities``.

    Raises:
        EngineError: It is not what the protocol says.
    """
    method = "scene.probabilities"
    _held(said, method, media=_is_text, values=_is_floats, done=_is_runs)
    # `method` and `from` are no names of keyword arguments of `_held`.
    if not _is_text(said.get("method")) or not _is_whole(said.get("from")):
        raise _unexpected(method)
    return cast("SceneProbabilities", said)


def _pool_added(said: dict[str, Any]) -> PoolAdded:
    """Check the answer of ``scene.add_to_pool``.

    Raises:
        EngineError: It is not what the protocol says.
    """
    _held(said, "scene.add_to_pool", revision=_is_whole, added=_is_texts)
    return cast("PoolAdded", said)


def _people_list(said: dict[str, Any]) -> PeopleList:
    """Check the answer of ``people.list``.

    Raises:
        EngineError: It is not what the protocol says.
    """
    method = "people.list"
    _held(said, method, unassigned=_is_whole)
    for person in _objects(said.get("people"), method):
        _held(person, method, id=_is_text, name=_is_text, role=_is_text, media=_is_texts)
        _held(person, method, tracks=_is_whole)
        for face in _objects(person.get("faces"), method):
            _held(face, method, media=_is_text, frame=_is_whole, rect=_is_rect)
            _held(face, method, track=_is_whole, manual=_is_yes)
        if person.get("sample") is not None:
            sample = _object(person["sample"], method)
            _held(sample, method, media=_is_text, frame=_is_whole, rect=_is_rect)
    for face in _objects(said.get("others"), method):
        _held(face, method, media=_is_text, frame=_is_whole, rect=_is_rect)
        _held(face, method, track=_is_whole, manual=_is_yes)
    return cast("PeopleList", said)


def _person_assigned(said: dict[str, Any]) -> PersonAssigned:
    """Check the answer of ``people.assign``.

    Raises:
        EngineError: It is not what the protocol says.
    """
    _held(said, "people.assign", revision=_is_whole, person=_is_text_or_none)
    return cast("PersonAssigned", said)


def _smart_bin_members(said: dict[str, Any]) -> SmartBinMembers:
    """Check the answer of ``smart_bins.members``.

    Raises:
        EngineError: It is not what the protocol says.
    """
    method = "smart_bins.members"
    for one in _objects(said.get("bins"), method):
        _held(one, method, id=_is_text, media=_is_texts)
    for one in _objects(said.get("auto"), method):
        _held(one, method, id=_is_text, name=_is_text, media=_is_texts)
    return cast("SmartBinMembers", said)


def _media_beats(said: dict[str, Any]) -> MediaBeats:
    """Check the answer of ``media.beats``.

    Raises:
        EngineError: It is not what the protocol says.
    """
    method = "media.beats"
    _held(said, method, beats_us=_is_wholes, downbeats=_is_wholes)
    _held(said, method, bpm=_is_number, meter=_is_whole)
    return cast("MediaBeats", said)


def _noise_analysis(said: dict[str, Any]) -> NoiseAnalysis:
    """Check the answer of ``video.nr_analyze``.

    Raises:
        EngineError: It is not what the protocol says.
    """
    _held(said, "video.nr_analyze", luma=_is_number, chroma=_is_number, patch=_is_rect)
    return cast("NoiseAnalysis", said)


def _dialogue_profile(said: dict[str, Any]) -> DialogueProfile:
    """Check the answer of ``sound.dialogue_profile``, and read its profile.

    Raises:
        EngineError: It is not what the protocol says.
    """
    method = "sound.dialogue_profile"
    profile = _object(said.get("profile"), method)
    _held(profile, method, loudness=_is_number_or_none, spectrum=_is_levels)
    _held(profile, method, rt60=_is_number_or_none, model=_is_text)
    return cast("DialogueProfile", profile)


def _detected_faces(said: dict[str, Any]) -> list[DetectedFace]:
    """Check the answer of ``face.detect``, and read its faces.

    Raises:
        EngineError: It is not what the protocol says.
    """
    method = "face.detect"
    faces = _objects(said.get("faces"), method)
    for face in faces:
        _held(face, method, rect=_is_rect, score=_is_number)
    return cast("list[DetectedFace]", faces)


class TranscriptText(str):
    """Keep the engine's incomplete-source warnings alongside the export text."""

    pending: list[str]
    stale: list[str]

    def __new__(cls, said: dict[str, Any]) -> Self:
        text = super().__new__(cls, _text_of(said, "transcript.export"))
        text.pending = list(said.get("pending") or [])
        text.stale = list(said.get("stale") or [])
        return text


def _text_of(said: dict[str, Any], method: str) -> str:
    """The ``text`` of an answer of ``method``: what a file would hold.

    Raises:
        EngineError: It is not there, or is no text.
    """
    _held(said, method, text=_is_text)
    return str(said["text"])


def probabilities_of(said: SceneProbabilities) -> list[float]:
    """The probabilities of a cut that ``scene.probabilities`` answered, read out of their base64.

    One is of each source frame of the media from that of ``from`` on, and lies from 0 (no cut)
    to 1.
    """
    data = base64.b64decode(said["values"], validate=True)
    return list(struct.unpack(f"<{len(data) // 4}f", data))


def program_of(configured: str | None, search: str, outside: Sequence[Path]) -> str | None:
    """Where the engine is: the configured path, CLAVILUX_ENGINE, or the search path.

    A path that the config or the environment gives is taken as it is, if it is whole and the
    way to it leads through none of the directories ``outside``; it is never looked for
    elsewhere. Without one, ``clavilux-engine`` is looked for on the search path, never in the
    working directory or the other ``outside`` places, the same rule as for ffmpeg's
    :func:`~clavilux.video.media.located`. This blocks.

    Args:
        configured: The path of the program that the config of the plugin gives, if any.
        search: The search path, as the environment has it.
        outside: The directories that the program must not come from: the directory that this
            program was started in, and the working directory of a session.

    Returns:
        The whole path of the program, or ``None`` if there is none that may be run. Then
        :func:`not_found` says why.
    """
    named = configured or os.environ.get("CLAVILUX_ENGINE")
    if not named:
        return programs.found(_NAME, search, outside)
    program = Path(named).expanduser()
    apart = [Path(os.path.realpath(place)) for place in outside]
    if (
        program.is_absolute()
        and program.is_file()
        and os.access(program, os.X_OK)
        and programs.trusted(program, apart)
    ):
        return str(program)
    return None


STUDIO_PLATFORMS = frozenset({"win32", "darwin"})
"""Where the editing studio runs, as ``sys.platform`` names it: Windows and macOS, whose packages
bring the engine (``resources/engine``, and ``Clavilux.app/Contents/Resources/engine``), which
the desktop names to the service by ``CLAVILUX_ENGINE``. The rest of the agent runs everywhere."""

NOT_HERE = "video editing currently needs Windows or macOS"
"""What is said instead of editing on any other platform."""


def unsupported() -> str | None:
    """Say why video cannot be edited on this machine, or return None where it can."""
    return None if sys.platform in STUDIO_PLATFORMS else NOT_HERE


def not_found(configured: str | None) -> str:
    """Say why :func:`program_of` found no engine, given what the config named."""
    named = configured or os.environ.get("CLAVILUX_ENGINE")
    if not named:
        return NOT_FOUND
    given = "the config of the video plugin" if configured else "CLAVILUX_ENGINE"
    return (
        f"{given} names {named} as the clavilux-engine program, and it is not taken: it has to "
        "be the whole path of a program, and the way to it may not lead through the working "
        "directory"
    )


def _argv(program: str, directory: Path, idle_seconds: int | None) -> list[str]:
    """What the engine is started with: always headless, as an agent has no window to give it."""
    argv = [program, "--project", str(directory), "--headless"]
    if idle_seconds is not None:
        argv += ["--idle-seconds", str(idle_seconds)]
    return argv


if sys.platform == "win32":  # pragma: windows only

    def _engine_at(address: str) -> bool:
        return _PIPE.fullmatch(address) is not None

else:  # pragma: posix only

    def _engine_at(address: str) -> bool:
        """Whether a socket is named as an engine names one, in a directory that it makes them in.

        That is ``clavilux`` in ``XDG_RUNTIME_DIR``, or ``clavilux-<uid>`` of this user in
        ``TMPDIR`` or ``/tmp``, of the environment that the engine was started with, which need
        not be this one's. The engine takes the directory only where it is this user's and no
        other user may open it, and so is it judged here.

        What is at the address has to be a socket of this user too. A directory of such a name
        may come with a project, this user's once it is unpacked, and hold under the name of a
        socket a link that leads to any socket at all, or a file. Where nothing is there, the
        address is taken: ``engine.lock`` may name one where nobody listens yet, or any more,
        and nothing answers there. This blocks.
        """
        where = Path(address)
        if not where.is_absolute() or _SOCKET.fullmatch(where.name) is None:
            return False
        uid = os.geteuid()
        if where.parent.name not in ("clavilux", f"clavilux-{uid}"):
            return False
        try:
            made = where.parent.lstat()
        except (OSError, ValueError):
            return False
        # A directory, not a link to one, of this user, that the group and others cannot open.
        if not stat.S_ISDIR(made.st_mode) or made.st_uid != uid or made.st_mode & 0o077:
            return False
        try:
            there = where.lstat()
        except FileNotFoundError:
            return True
        except (OSError, ValueError):
            return False
        # A socket, not a link to one, of this user.
        return stat.S_ISSOCK(there.st_mode) and there.st_uid == uid


def _address(said: object) -> str | None:
    """Return what was said, if it is an address where an engine listens, and none other.

    This blocks.
    """
    return said if isinstance(said, str) and _engine_at(said) else None


def _locked(directory: Path) -> str | None:
    """Return the address that ``engine.lock`` of a project names, if it names one.

    This blocks.
    """
    try:
        said: object = json.loads((directory / "engine.lock").read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return None
    return (
        _address(cast("dict[str, object]", said).get("address")) if isinstance(said, dict) else None
    )


async def _moment() -> None:
    """Wait the moment after which an address that did not answer is looked up again."""
    await asyncio.sleep(random.uniform(0.05, 0.1))


class _Wire(asyncio.Protocol):
    """One connection to the engine: what it sends cut into lines.

    Only what came since the last look is looked through for the end of a line.
    """

    def __init__(
        self,
        heard: Callable[["_Wire", bytes], None],
        lost: Callable[["_Wire", EngineError], None],
    ) -> None:
        self._heard = heard
        self._lost = lost
        self._buffer = bytearray()
        self._looked = 0
        self._ended = False
        self.transport: asyncio.Transport | None = None

    def connection_made(self, transport: asyncio.BaseTransport) -> None:
        self.transport = cast("asyncio.Transport", transport)

    def data_received(self, data: bytes) -> None:
        if self._ended:
            return
        self._buffer += data
        start = 0
        while True:
            end = self._buffer.find(b"\n", max(start, self._looked))
            if end < 0:
                break
            if end - start > _READ_BYTES:
                self._too_long()
                return
            line = bytes(self._buffer[start:end])
            start = end + 1
            self._heard(self, line)
        del self._buffer[:start]
        self._looked = len(self._buffer)
        if self._looked > _READ_BYTES:
            self._too_long()

    def _too_long(self) -> None:
        self._end(
            EngineError(
                f"the engine sent a line longer than {_READ_BYTES / 2**20:g} MiB: the project is "
                "too large to be read here",
                code=UNEXPECTED,
            )
        )
        self.close()

    def connection_lost(self, exc: Exception | None) -> None:
        why = "the engine closed the connection" + (f": {exc}" if exc else "")
        self._end(EngineError(why, code=UNREACHABLE))

    def _end(self, error: EngineError) -> None:
        if not self._ended:
            self._ended = True
            self._buffer.clear()
            self._lost(self, error)

    @staticmethod
    def encoded(message: Mapping[str, Any]) -> bytes:
        """Write a message as a line, without its newline.

        Raises:
            EngineError: It cannot be written in JSON, or is longer than the engine reads.
        """
        try:
            line = json.dumps(message, ensure_ascii=False, allow_nan=False, separators=(",", ":"))
        except (ValueError, TypeError) as error:
            raise EngineError(
                f"the request cannot be written in JSON: {error}", code=-32602
            ) from None
        written = line.encode("utf-8")
        if len(written) > _WRITE_BYTES:
            raise EngineError(
                f"the request is {len(written)} bytes long, and the engine reads none longer "
                "than 16 MiB",
                code=-32600,
                data={"bytes": len(written)},
            )
        return written

    def write(self, line: bytes) -> None:
        """Send a line."""
        cast("asyncio.Transport", self.transport).write(line + b"\n")

    def close(self) -> None:
        """Close the connection. Its loss is told as any other's."""
        cast("asyncio.Transport", self.transport).close()


async def _connected(
    address: str,
    heard: Callable[[_Wire, bytes], None],
    lost: Callable[[_Wire, EngineError], None],
) -> _Wire | None:
    """Connect to an address, or return ``None`` where nothing answers there.

    The connection that is returned has its transport, whether or not its ``connection_made``
    has run yet: a pipe of Windows is returned before it runs, a moment later. Nor is the
    connection made in a task of its own, whose transport would be left open if this were
    cancelled after it was made and before it was taken.
    """
    loop = asyncio.get_running_loop()
    wire = _Wire(heard, lost)
    try:
        async with asyncio.timeout(_CONNECT_SECONDS):
            if sys.platform == "win32":  # pragma: windows only
                proactor = cast("asyncio.ProactorEventLoop", loop)
                # Any protocol is taken, whatever the stubs of typeshed say.
                pipe, _ = await proactor.create_pipe_connection(
                    lambda: wire,  # pyright: ignore[reportArgumentType]
                    address,
                )
                transport = cast("asyncio.Transport", pipe)
            else:  # pragma: posix only
                transport, _ = await loop.create_unix_connection(lambda: wire, address)
    except (OSError, TimeoutError):
        return None
    wire.transport = transport
    return wire


def _log_of(directory: Path) -> IO[bytes]:
    """Make the file that an engine that is started logs into, and take old ones away.

    Where the cache of the project cannot hold it, a file of the system's that is gone once it
    is closed. This blocks.
    """
    cache = directory / "cache"
    try:
        cache.mkdir(parents=True, exist_ok=True)
        for old in sorted(cache.glob("engine-*.log"))[: 1 - _KEPT_LOGS]:
            # One that an engine still writes is not taken away on Windows.
            with contextlib.suppress(OSError):
                old.unlink()
        named = f"engine-{datetime.now(UTC):%Y%m%dT%H%M%S}-{secrets.token_hex(4)}.log"
        return (cache / named).open("x+b")
    except OSError:
        return tempfile.TemporaryFile()


_LIBRARIES = {"win32": ("bin", "PATH"), "darwin": ("lib", "DYLD_FALLBACK_LIBRARY_PATH")}
"""Where a build of FFmpeg keeps its shared libraries, and where a system looks for them, by
system; elsewhere ``lib`` and ``LD_LIBRARY_PATH``. dyld of macOS looks there last, for a library
that is not where the program names it."""


def _environment() -> dict[str, str] | None:
    """The environment that an engine is started with: this one's, with the libraries of FFmpeg.

    A build of the engine for development reads media with the libraries of the build of FFmpeg
    that ``FFMPEG_DIR`` names, which need not be on the search path of this program. On Windows
    the directory that holds them is put first on the search path of the engine, so that no
    other build of libav found earlier, of the GPL perhaps, is loaded in their place. On macOS
    the engine names them by the install names that the build gave them, the whole paths of its
    ``lib``, and dyld looks for them there first: the directory is put first where dyld looks
    last, for a build that is no longer where it was made. The environment of this program is
    left as it is. A packaged engine has its libraries beside it, where the system finds them,
    and needs nothing of this; ``None`` then, as also where ``FFMPEG_DIR`` is not set or holds
    no such directory.
    """
    built = os.environ.get("FFMPEG_DIR")
    where, variable = _LIBRARIES.get(sys.platform, ("lib", "LD_LIBRARY_PATH"))
    libraries = Path(built) / where if built else None
    if libraries is None or not libraries.is_dir():
        return None
    environment = dict(os.environ)
    before = environment.get(variable)
    environment[variable] = f"{libraries}{os.pathsep}{before}" if before else str(libraries)
    return environment


def _spawned(argv: list[str], cwd: Path, log: IO[bytes]) -> "subprocess.Popen[bytes]":
    """Start an engine apart from the console of this program, and from its job on Windows.

    Its Ctrl+C or closing does not end the engine then, nor does a job of the system that ends
    every process of this one: other clients may still use the engine. This blocks.
    """

    def started(
        creationflags: int = 0, start_new_session: bool = False
    ) -> "subprocess.Popen[bytes]":
        return subprocess.Popen(
            argv,
            stdin=subprocess.DEVNULL,
            stdout=subprocess.PIPE,
            stderr=log,
            cwd=cwd,
            env=_environment(),
            creationflags=creationflags,
            start_new_session=start_new_session,
        )

    if sys.platform == "win32":  # pragma: windows only
        flags = subprocess.CREATE_NEW_PROCESS_GROUP | subprocess.CREATE_NO_WINDOW
        try:
            return started(creationflags=flags | subprocess.CREATE_BREAKAWAY_FROM_JOB)
        except PermissionError:
            # A job that lets no process break away: the engine stays in it.
            return started(creationflags=flags)
    else:  # pragma: posix only
        return started(start_new_session=True)


def _first_line(process: "subprocess.Popen[bytes]") -> bytes:
    """Read what an engine says first on stdout, and close it: nothing else is ever written there.

    This blocks.
    """
    stdout = cast("IO[bytes]", process.stdout)
    try:
        return stdout.readline()
    finally:
        stdout.close()


def _recovery_progress(log: IO[bytes], offset: int) -> tuple[int, int]:
    """The end of the log, and the highest ``progress`` of reading the project logged after it.

    That is -1 where none was logged after ``offset``. The log is read through a handle of its
    own, never moving stderr's offset.
    """
    if not isinstance(log.name, (str, bytes)):
        return offset, -1
    try:
        with Path(os.fsdecode(log.name)).open("rb") as reading:
            end = reading.seek(0, os.SEEK_END)
            reading.seek(max(offset, end - 65536))
            lines = reading.read(65536).splitlines()
    except OSError:
        return offset, -1
    highest = -1
    for line in lines:
        try:
            item = json.loads(line)
        except (ValueError, UnicodeDecodeError):
            continue
        if not isinstance(item, dict):
            continue
        said = cast("dict[str, Any]", item)
        if said.get("event") != "project_recovery" or said.get("phase") != "reading":
            continue
        count = said.get("progress")
        if isinstance(count, int) and not isinstance(count, bool):
            highest = max(highest, count)
    return end, highest


async def _listening_after_recovery(process: "subprocess.Popen[bytes]", log: IO[bytes]) -> bytes:
    """Keep waiting while a live engine says that it goes on reading the project.

    It goes on where its count of what it has read grew since the last look. A read that hangs
    (a share that does not answer) says nothing new, and the wait ends
    ``_RECOVERY_MOST_SECONDS`` after the start in any case.
    """
    first = asyncio.create_task(asyncio.to_thread(_first_line, process))
    clock = asyncio.get_running_loop().time
    until = clock() + _RECOVERY_MOST_SECONDS
    offset = 0
    progressed = 0
    try:
        while True:
            left = until - clock()
            done, _ = await asyncio.wait({first}, timeout=max(0.0, min(_LISTENING_SECONDS, left)))
            if done:
                return first.result()
            offset, count = await asyncio.to_thread(_recovery_progress, log, offset)
            if process.poll() is not None or count <= progressed or left <= _LISTENING_SECONDS:
                raise TimeoutError
            progressed = count
    finally:
        if not first.done():
            first.cancel()


def _ended_with(process: "subprocess.Popen[bytes]", log: IO[bytes]) -> tuple[int, list[bytes]]:
    """Wait for an engine to end, and return its exit code and the last lines that it logged.

    An engine that ended before it listened leaves no log behind: what it said is told, and
    several clients that start one at once would leave one each. This blocks.
    """
    code = process.wait()
    log.seek(0)
    said = log.read().splitlines()[-_KEPT_LINES:]
    log.close()
    # A file of the system's has no name of a path on every system, and is gone already.
    with contextlib.suppress(OSError, TypeError):
        Path(log.name).unlink()
    return code, said


class Changes:
    """What the engine tells, from the moment :meth:`Engine.changes` was called, in its order.

    The connection lost is raised as an :class:`EngineError` once; the next call of the engine
    connects again, and what is told goes on, beginning with ``project.fetched``. A reader that
    leaves more than 1024 things unread loses the oldest, and is told ``changes.missed`` in their
    place. The changes end when the engine is closed, or when the reader closes them, with
    :meth:`aclose` or as a context.
    """

    def __init__(self, readers: "weakref.WeakSet[Changes]") -> None:
        self._readers = readers
        self._told: deque[Changed | EngineError] = deque()
        self._missed = 0
        self._ended = False
        self._ready = asyncio.Event()

    def tell(self, told: Changed | EngineError) -> None:
        """Pass on something that was told."""
        if len(self._told) >= _LISTENED:
            self._told.popleft()
            self._missed += 1
        self._told.append(told)
        self._ready.set()

    def end(self) -> None:
        """Tell nothing more once what was told is read."""
        self._ended = True
        self._ready.set()

    async def aclose(self) -> None:
        """Hear nothing more."""
        self._readers.discard(self)
        self._told.clear()
        self._missed = 0
        self.end()

    def __aiter__(self) -> Self:
        return self

    async def __anext__(self) -> Changed:
        while not self._told and not self._ended:
            self._ready.clear()
            await self._ready.wait()
        if self._missed:
            missed, self._missed = self._missed, 0
            return Changed("changes.missed", {"missed": missed})
        if not self._told:
            raise StopAsyncIteration
        told = self._told.popleft()
        if isinstance(told, EngineError):
            raise told
        return told

    async def __aenter__(self) -> Self:
        return self

    async def __aexit__(self, *exc: object) -> None:
        await self.aclose()


@dataclass
class _Asked:
    """A request that waits for its answer."""

    method: str
    answer: "asyncio.Future[Any]"
    fetching: bool = False


class Engine:
    """A connection to the engine that has a project open, as one client among others.

    Made by :meth:`attach`. Every call is answered by the engine, or raises
    :class:`EngineError`. A connection that was lost is made again by the next call, to the same
    engine or to one that is started anew, which counts the revisions of the project from 0
    again. A call that failed with :data:`UNREACHABLE` may or may not have been done: what was
    done is in the project, and is told as any change.

    Attributes:
        directory: The directory of the project, as a whole path.
        hello: What the engine answered to ``hello``: its version (``engine``), the ``protocol``,
            the ``project`` as it writes the directory, and its ``pid``.
    """

    def __init__(
        self, directory: Path, program: str, client: str, idle_seconds: int | None
    ) -> None:
        self.directory = directory
        self._program = program
        self._client = client
        self._idle_seconds = idle_seconds
        self.hello: dict[str, Any] = {}
        self._wire: _Wire | None = None
        self._asked: dict[int, _Asked] = {}
        self._ids = itertools.count(1)
        self._readers: weakref.WeakSet[Changes] = weakref.WeakSet()
        self._journal_errors: dict[str, Changed] = {}
        self._save_error: Changed | None = None
        self._revision = -1
        self._session = 0
        self._sound_cache: dict[str, tuple[int, dict[str, Any]]] = {}
        self._sound_received = 0
        self._photo_jobs: dict[str, PhotoJobProgress] = {}
        self._next_id = 0
        self._fetching = False
        self._closed = False
        self._yielded = False
        self._reaching = asyncio.Lock()

    @classmethod
    async def attach(
        cls,
        project: Path,
        *,
        program: str,
        client: str = "agent",
        idle_seconds: int | None = None,
    ) -> "Engine":
        """Connect to the engine that has a project open, starting one if none has.

        Args:
            project: The directory of the project. It is made if it is not there.
            program: The engine program, as :func:`program_of` found it.
            client: What this client is: ``agent`` or ``cli``.
            idle_seconds: How long an engine that is started here waits with no client before
                it ends, in whole seconds. The engine's own default, 30, unless it is given.

        Raises:
            EngineError: No engine could be reached or started, or the engine refused.
        """
        made = cls(await asyncio.to_thread(project.resolve), program, client, idle_seconds)
        await made._reach()
        return made

    @property
    def revision(self) -> int:
        """The latest revision of the project that this client was told of."""
        return self._revision

    @property
    def next_id(self) -> int:
        """The ``next_id`` of the project at that revision."""
        return self._next_id

    @property
    def session(self) -> int:
        """How many times this client has greeted an engine.

        An engine that was started anew counts the revisions from 0 again, so a revision alone
        does not say which project it is of: the revision and the session together do.
        """
        return self._session

    @property
    def headless(self) -> bool | None:
        """Whether the engine is one without a window, as ``hello`` says; ``None`` if it does not.

        A headless engine may end to let the desktop's take the project over. The next call then
        reaches the desktop's engine by ``engine.lock``, as it reaches any engine that took over.
        """
        said = self.hello.get("headless")
        return said if isinstance(said, bool) else None

    async def automation_playback(self, timeline: str, on: bool) -> dict[str, Any]:
        """Set session preview automation playback; leave project and exports unchanged."""
        return await self._call("automation.playback", {"timeline": timeline, "on": on})

    async def automation_parameters(self, timeline: str, of: Mapping[str, str]) -> dict[str, Any]:
        """Read the model-derived automation parameter catalogue at its revision."""
        return await self._call("automation.parameters", {"timeline": timeline, "of": dict(of)})

    async def project(self) -> tuple[int, dict[str, Any]]:
        """Return the project as it is now, and its revision."""
        said = await self._call("project.get")
        project = said.get("project")
        if not isinstance(project, dict):
            raise EngineError("the engine answered project.get with no project", code=UNEXPECTED)
        return _whole(said, "revision"), cast("dict[str, Any]", project)

    async def project_summary(self) -> dict[str, Any]:
        """Return the project in short, of a size that does not grow with its clips or media.

        Returns:
            The answer of ``project.summary`` (``PROTOCOL.md``): its ``revision``; ``counts`` of
            the whole project (``tracks`` by kind, in the order of the names of the kinds);
            every timeline in short (``frames``, ``start_timecode`` where it is not
            ``00:00:00:00``, how many ``markers`` it has of its own) with each of its tracks in
            short (how many ``clips``, or ``cues``, and the frames ``from`` and ``to`` that they
            lie within); every bin with how many ``media`` and ``bins`` are directly in it; and
            ``media_outside_bins``.

        Raises:
            EngineError: The engine is older than this agent and does not know the method
                (``-32601``), which the text says, or it answered what the protocol does not say.
        """
        method = "project.summary"
        try:
            said = await self._call(method)
        except EngineError as error:
            # Said of this method alone: a new engine answers others so too, where it is headless.
            if error.code != -32601:
                raise
            raise EngineError(
                "the engine that has this project open is older than this agent (it has no "
                f"{method}): build engine/ of the repository again, or update the desktop "
                "application that has the project open",
                code=error.code,
                data=error.data,
            ) from None
        _ = _whole(said, "revision")
        if not isinstance(said.get("counts"), dict):
            raise _unexpected(method)
        for part in ("timelines", "bins"):
            _ = _objects(said.get(part), method)
        return said

    async def timeline_clips(
        self,
        timeline: str,
        *,
        track: str | None = None,
        frames: tuple[int, int] | None = None,
        search: str | None = None,
        offset: int = 0,
        limit: int | None = None,
    ) -> Paged:
        """Return a page of the clips and the cues of one timeline, in the order of its tracks.

        Args:
            timeline: The timeline.
            track: Only the clips of this track.
            frames: Only those that touch the frames ``[from, to)`` of the timeline.
            search: Only those whose own name, whose media's name or whose text (a cue's) holds
                it, whatever its case (compared in lower case, trimmed).
            offset: How many are skipped.
            limit: How many a page holds at most; the engine's 200 where left out, and never
                more.

        Returns:
            The page: a clip and a cue each as the project writes it, with ``track``, and no
            word of which of the two it is: the kind of its track says.

        Raises:
            EngineError: There is no such timeline or track (``-32602``, ``missing``), the
                params are none that the engine takes, or it answered what the protocol does
                not say.
        """
        method = "timeline.clips"
        params: dict[str, Any] = {"timeline": timeline}
        if track is not None:
            params["track"] = track
        if frames is not None:
            params["range"] = {"from": frames[0], "to": frames[1]}
        if search is not None:
            params["search"] = search
        if offset:
            params["offset"] = offset
        if limit is not None:
            params["limit"] = limit
        said = await self._call(method, params)
        return Paged(
            _whole(said, "revision"), _whole(said, "total"), _objects(said.get("clips"), method)
        )

    async def media_list(
        self,
        *,
        bin: str | None = None,
        search: str | None = None,
        smart_bin: str | None = None,
        offset: int = 0,
        limit: int | None = None,
    ) -> Paged:
        """Return a page of the media of the project, in its order.

        Args:
            bin: Only the media directly in this bin; ``root``, those in no bin.
            search: Only those whose name or path holds it, whatever its case.
            smart_bin: Only members of this smart bin or automatic collection.
            offset: How many are skipped.
            limit: How many a page holds at most; the engine's 200 where left out, and never
                more.

        Raises:
            EngineError: There is no such bin (``-32602``, ``missing``), the params are none
                that the engine takes, or it answered what the protocol does not say.
        """
        method = "media.list"
        params: dict[str, Any] = {}
        if bin is not None:
            params["bin"] = bin
        if search is not None:
            params["search"] = search
        if smart_bin is not None:
            params["smart_bin"] = smart_bin
        if offset:
            params["offset"] = offset
        if limit is not None:
            params["limit"] = limit
        said = await self._call(method, params or None)
        return Paged(
            _whole(said, "revision"), _whole(said, "total"), _objects(said.get("media"), method)
        )

    async def apply(
        self,
        ops: Sequence[Mapping[str, Any]],
        *,
        revision: int | None = None,
        session: int | None = None,
        gesture: Mapping[str, Any] | None = None,
    ) -> Applied:
        """Apply operations and edits to the project, all or none, as one step of its history.

        An operation names itself in ``op``, an edit, such as an insert or a ripple delete, in
        ``edit`` (:mod:`clavilux.video.edits` writes both). The engine works each edit out into
        operations as it comes to it, and ``done`` holds those operations only. A thing that an
        operation adds may be given an id of the form ``$name``, which later operations of the
        same call may name; the ids that the engine gave are in ``names``.

        When ``revision`` is given, the engine applies only if that is still the project's
        revision. This prevents ranges computed from a snapshot cutting a concurrently edited
        timeline; a mismatch is refused with ``stale_revision``, without changing history.
        ``session`` is the :attr:`session` that the revision was read in: where this client has
        greeted another engine since, which counts its revisions from 0 again, the transaction
        is refused in the same way without being sent.

        ``gesture`` (``{"id", "end"?}``, PROTOCOL "Gestures") puts the transaction into one step
        of the history with the others of the same gesture, until one with ``end`` true.

        Raises:
            EngineError: The transaction was refused (``-32001``, with the ``index`` of the
                operation or the edit and the ``reason`` in ``data``, as ``locked`` or
                ``ripple_blocked``), or an operation or a name could not be read (``-32602``).
        """
        params: dict[str, Any] = {"ops": [dict(op) for op in ops]}
        if revision is not None:
            params["revision"] = revision
        if gesture is not None:
            params["gesture"] = dict(gesture)
        wire = await self._ensure()
        if session is not None and session != self._session:
            raise EngineError(
                "the engine was started again since the project was read; read it again",
                code=-32001,
                data={"reason": "stale_revision", "session": self._session},
            )
        said = await self._asked_on(wire, "transaction.apply", params)
        return _applied(said, said.get("names"))

    async def _same_engine(self, session: int | None) -> _Wire:
        wire = await self._ensure()
        if session is not None and session != self._session:
            raise EngineError(
                "the engine was started again since the project was read; read it again",
                code=-32001,
                data={"reason": "stale_revision", "session": self._session},
            )
        return wire

    async def _history(
        self, method: str, revision: int | None, session: int | None
    ) -> Applied | None:
        wire = await self._same_engine(session)
        params = None if revision is None else {"revision": revision}
        return _stepped(await self._asked_on(wire, method, params))

    async def undo(
        self, *, revision: int | None = None, session: int | None = None
    ) -> Applied | None:
        """Take back the latest step of the project, whoever made it; ``None`` if there is none."""
        return await self._history("history.undo", revision, session)

    async def redo(
        self, *, revision: int | None = None, session: int | None = None
    ) -> Applied | None:
        """Do again the step undone last; ``None`` if there is none."""
        return await self._history("history.redo", revision, session)

    async def imported(
        self,
        paths: Sequence[Path],
        *,
        bin: str | None = None,
        rate: Mapping[str, int] | None = None,
        gaps: list[Any] | None = None,
        warnings: list[Any] | None = None,
    ) -> tuple[int, list[str]]:
        """Take files in as media of the project, as one step, and return the revision and the ids.

        Every path is to be absolute: the engine refuses a relative one (``-32602``) and takes
        nothing in. Neither is anything taken in if one file cannot be read (``-32002``, with its
        ``path`` and ``reason``).
        """
        params: dict[str, Any] = {"paths": [str(path) for path in paths]}
        if bin is not None:
            params["bin"] = bin
        if rate is not None:
            params["rate"] = dict(rate)
        said = await self._call("media.import", params)
        if gaps is not None:
            gaps.extend(said.get("gaps") or [])
        if warnings is not None:
            warnings.extend(said.get("warnings") or [])
        added = said.get("added")
        if not isinstance(added, list) or not all(
            isinstance(one, str) for one in cast("list[object]", added)
        ):
            raise EngineError("the engine answered media.import with no ids", code=UNEXPECTED)
        return _whole(said, "revision"), cast("list[str]", added)

    async def duration(self, timeline: str) -> int:
        """Return how many frames a timeline lasts: to the end of the last thing on it.

        Raises:
            EngineError: There is no such timeline (``-32602``).
        """
        return _whole(await self._call("timeline.duration", {"timeline": timeline}), "frames")

    async def inspected(
        self, paths: Sequence[Path], *, stills: bool = False
    ) -> list[dict[str, Any]]:
        """Read source identities and facts without changing the project or history.

        The returned media have empty ids and can be added alongside a timeline in one
        transaction. This allows a whole legacy migration to be undone in one step. With
        ``stills``, the raw files of cameras, DNGs among them, are read as photographs, never
        as frames of CinemaDNG.
        """
        params: dict[str, Any] = {"paths": [str(path) for path in paths]}
        if stills:
            params["stills"] = True
        said = await self._call("media.inspect", params)
        items = said.get("media")
        if not isinstance(items, list) or not all(
            isinstance(item, dict) for item in cast("list[object]", items)
        ):
            raise EngineError("the engine answered media.inspect with no media", code=UNEXPECTED)
        return cast("list[dict[str, Any]]", items)

    async def statistics(
        self,
        view: View = "timeline",
        *,
        bins: int | None = None,
        timeline: str | None = None,
        frame: int | None = None,
        grade: Mapping[str, Any] | None = None,
        node: str | None = None,
        at: NodeSide | None = None,
        clip: str | None = None,
        fusion: Mapping[str, Any] | None = None,
    ) -> Statistics:
        """Return the figures of a frame, measured on the card.

        Of the frame that the monitor ``view`` shows now, which only an engine with monitors
        (the desktop's) has; or, where ``timeline`` is given, of its ``frame`` drawn off screen
        as an export draws it, in a headless engine too. With ``grade`` (a target of grades) and
        ``node``, of the picture going into the node or coming out of it (``at``, ``output``
        unless given; ``clip`` names the clip of a group's grade). With ``fusion`` (``clip`` and,
        unless it is what its ``MediaOut`` shows, ``node``), of the picture of that node of the
        composition of the clip alone, as the Fusion view shows it: without the grade and the
        transform of the clip and without the other layers; of a frame of a timeline only.
        ``bins`` is the number of levels of the histogram, 16 to 1024 (256 unless given).

        Raises:
            EngineError: The engine is headless and a monitor is named (``-32601``), the monitor
                shows nothing (``-32004``, ``not_loaded``), or a parameter is out of range or
                names nothing there (``-32602``, with its ``reason``).
        """
        params: dict[str, Any] = (
            {"view": view} if timeline is None else {"timeline": timeline, "frame": frame}
        )
        if grade is not None:
            params["grade"] = dict(grade)
            params["node"] = node
        if at is not None:
            params["at"] = at
        if clip is not None:
            params["clip"] = clip
        if fusion is not None:
            params["fusion"] = dict(fusion)
        if bins is not None:
            params["bins"] = bins
        return _statistics(await self._call("scopes.statistics", params))

    async def thumbnail(
        self,
        timeline: str,
        frame: int,
        *,
        clip: str | None = None,
        height: int | None = None,
        subtitles: bool = False,
    ) -> tuple[int, int, bytes]:
        """Return a PNG of a frame of a timeline drawn off screen: its width, height and bytes.

        The frame is drawn as an export draws it (graded, through the output transform, with its
        layers and titles, optional subtitles), or with ``clip`` that clip's layer alone, fitted
        to the
        frame, by its own grades; in a headless engine too. The picture is opaque, of 8 bits,
        ``height`` high (1 to 270, 90 unless given; no higher than the timeline) and as wide as
        the timeline's aspect makes it (``PROTOCOL.md``, Thumbnails of the Color page).

        Raises:
            EngineError: The timeline is not there, the clip is not seen at the frame, or the
                height is out of its range (``-32602``, with ``reason`` ``timeline``, ``clip`` or
                ``height``), or the card could not draw it (``-32004``, ``draw``).
        """
        method = "timeline.thumbnail"
        params: dict[str, Any] = {"timeline": timeline, "frame": frame}
        if subtitles:
            params["subtitles"] = True
        if clip is not None:
            params["clip"] = clip
        if height is not None:
            params["height"] = height
        said = await self._call(method, params)
        png = said.get("png")
        if not isinstance(png, str):
            raise _unexpected(method)
        try:
            data = base64.b64decode(png, validate=True)
        except ValueError as error:
            raise _unexpected(method) from error
        if not data.startswith(b"\x89PNG\r\n\x1a\n"):
            raise _unexpected(method)
        picture = Thumbnail((_whole(said, "width"), _whole(said, "height"), data))
        picture.provisional = said.get("provisional") is True
        transfer = said.get("transfer")
        picture.transfer = transfer if transfer in ("pq", "hlg") else None
        return picture

    async def hdr_preview(
        self,
        timeline: str,
        frame: int,
        *,
        hdr: RenderHdr | None = None,
        targets: Sequence[float] = (),
        scene: bool = False,
        height: int | None = None,
        points: int | None = None,
    ) -> dict[str, Any]:
        """Return what an export of PQ would say of the light of a frame and of its HDR Vivid.

        The frame is drawn off screen, small, through the output transform of the project, and
        measured: its greatest and mean light in nits (``light``), its four statistics of HDR
        Vivid (``statistics``), the scene that it is in (``scene``), the curve that a display of
        each of ``targets`` makes of the statistics itself (``references``, each with its
        ``base`` as the codes of a set and its ``points``), and of the sets of ``hdr`` given the
        base curve that they say (``sets``) and everything that ``render.start`` would refuse
        of them (``faults``, each ``{"field", "reason", "message"}``; ``valid`` where there is
        none). Nothing is written. It is not a frame of an export: see ``PROTOCOL.md``, The
        preview of HDR Vivid, for how it differs, and what a curve here is.

        Args:
            timeline: The timeline.
            frame: The frame of it that is measured.
            hdr: The ``hdr`` of an export, whose ``vivid`` is checked and drawn; nothing of it
                is where it is not given.
            targets: The most nits of up to four displays whose own curve is told; those of the
                curve ``base`` of ``hdr`` where none is given.
            scene: Whether the statistics of the scene of the frame are measured too, which
                draws its frames (no more than 240 of them).
            height: How many pixels high the frame is drawn, 16 to 2160; 270 by default.
            points: How many points each curve is told as, 2 to 257; 65 by default.

        Raises:
            EngineError: The output of the project is not of PQ (``-32602``, ``hdr``), the
                timeline is not there (``missing``) or has no such frame (``out_of_range``), the
                height, the points or the displays are beyond what is taken (``height``,
                ``points``, ``targets``), or the card could not draw the frame (``-32004``,
                ``draw``).
        """
        method = "render.hdr.preview"
        params: dict[str, Any] = {"timeline": timeline, "frame": frame}
        if hdr is not None and hdr.params():
            params["hdr"] = hdr.params()
        if targets:
            params["targets"] = list(targets)
        if scene:
            params["scene"] = True
        if height is not None:
            params["height"] = height
        if points is not None:
            params["points"] = points
        said = await self._call(method, params)
        told = (said.get("statistics"), said.get("light"), said.get("scene"))
        lists = (said.get("references"), said.get("sets"), said.get("faults"))
        if (
            not all(isinstance(one, dict) for one in told)
            or not all(isinstance(one, list) for one in lists)
            or not isinstance(said.get("valid"), bool)
        ):
            raise _unexpected(method)
        return said

    async def luts(self, folder: str | None = None) -> LutLibrary:
        """Return the folders that LUTs are looked for in, and the ``.cube`` files in them.

        ``folder`` lists only that folder of each root: a relative path of plain names.

        Raises:
            EngineError: The folder leads out of the roots (``-32602``, ``outside_roots``).
        """
        said = await self._call("luts.list", {} if folder is None else {"folder": folder})
        return _library(said)

    async def plugins(self, *, start: bool = False, rescan: bool = False) -> dict[str, Any]:
        """Return the plugins that read camera raw, each as it can be used or why not.

        Args:
            start: Start each plugin that can be used and does not run, so that what it says of
                itself (``said``, with the settings of its clips) is in the answer. This waits
                for each to greet.
            rescan: Read the folder of plugins again first, so that a plugin that was installed
                while the engine runs is found.

        Returns:
            The answer of ``plugins.list`` (``PROTOCOL.md``, Plugins): ``folder``, ``protocol``,
            ``plugins`` (each with its ``id``, ``name``, ``version``, ``formats``, ``state``,
            and ``problem`` where it failed or cannot be used), ``known`` (the formats that
            the engine knows a plugin to read, and whether one is installed for each) and
            ``builtin`` (the sources that the engine has itself, ProRes RAW, each with its
            ``settings`` and the ``problem`` that keeps it from being read, or none).

        Raises:
            EngineError: The engine answered what the protocol does not say.
        """
        method = "plugins.list"
        params: dict[str, Any] = {}
        if start:
            params["start"] = True
        if rescan:
            params["rescan"] = True
        said = await self._call(method, params)
        if not isinstance(said.get("protocol"), int):
            raise _unexpected(method)
        for part in ("plugins", "known"):
            _ = _objects(said.get(part), method)
        return said

    async def raw_status(self, *, probe: bool = False) -> list[dict[str, Any]]:
        """Return each media of the project that is camera raw, as its plugin is now.

        Args:
            probe: Ask the plugin of each file now, which may take as long as the engine lets a
                probe take: a plugin that fails is then ``plugin_failed`` and a file that cannot
                be read ``unreadable``, each with the ``reason`` and the ``message`` of the error.

        Returns:
            ``media`` of the answer of ``raw.status`` (``PROTOCOL.md``, Camera raw), in the order
            of the media of the project: each with its ``id``, its ``state`` (``available``,
            ``needs_plugin``, ``plugin_failed`` or ``unreadable``), its ``plugin`` (``id`` and
            ``name``) and, where it cannot be read, a ``message`` that says why. The state is
            not of the project: it is what the plugins are now.

        Raises:
            EngineError: The engine answered what the protocol does not say.
        """
        method = "raw.status"
        said = await self._call(method, {"probe": True} if probe else {})
        return _objects(said.get("media"), method)

    async def raw_get(self, *, clip: str | None = None, media: str | None = None) -> dict[str, Any]:
        """Return what is set of the developing of a clip, or of media, and what its source says.

        Args:
            clip: The clip, or
            media: the media itself: one of the two.

        Returns:
            The answer of ``raw.get`` (``PROTOCOL.md``, Camera raw): ``media``, ``clip``, ``raw``
            (whether the media is camera raw), ``source``, ``state``, ``settings`` (``clip``,
            ``media``, ``project``, ``in_force`` and ``levels``, which says where each setting in
            force was set) and ``said`` (what the plugin says of the file now, with the ``specs``
            of the settings that it takes; ``None`` where the plugin cannot be used).

        Raises:
            ValueError: Neither a clip nor media is given, or both are.
            EngineError: There is no such clip or media (``-32602``, ``missing``), or the engine
                answered what the protocol does not say.
        """
        if (clip is None) == (media is None):
            raise ValueError("raw_get takes a clip or media: one of the two")
        method = "raw.get"
        said = await self._call(method, {"media": media} if clip is None else {"clip": clip})
        if not isinstance(said.get("raw"), bool) or not isinstance(said.get("settings"), dict):
            raise _unexpected(method)
        return said

    async def export_lut(
        self,
        grade: Mapping[str, Any],
        path: str | Path,
        *,
        size: LutSize = 33,
        node: str | None = None,
        frame: int | None = None,
        replace: bool = False,
    ) -> dict[str, Any]:
        """Bake a grade, or one corrector of it, into a 3D LUT written as a ``.cube``.

        As Generate LUT of DaVinci Resolve: ``size`` points on an edge, what the grade does to
        each colour on its own (Primaries, curves, Soft Clip, the LUTs of nodes); a node that
        reads the pixels about each one (Midtone Detail) is left out and named in ``ignored``.
        ``path`` is a name in the project folder, or an absolute path. ``frame`` is where keys
        are read. The answer is ``{"path", "name", "size", "nodes", "ignored"}``; ``name`` is
        what a corrector's ``lut`` names it by (``PROTOCOL.md``, Generate LUT).

        Raises:
            EngineError: The size, path, grade or node is refused (``-32602``), or a LUT of a
                node cannot be read, the file is there without ``replace``, or it cannot be
                written (``-32001``).
        """
        method = "grade.export_lut"
        params: dict[str, Any] = {"grade": dict(grade), "size": size, "path": str(path)}
        if node is not None:
            params["node"] = node
        if frame is not None:
            params["frame"] = frame
        if replace:
            params["replace"] = True
        return _object(await self._call(method, params), method)

    async def export_timeline(
        self,
        timeline: str,
        format: ExchangeFormat,
        *,
        path: str | Path | None = None,
        track: str | None = None,
        cdl: Literal["comments", "reference"] | None = None,
        luts: str | Path | None = None,
        replace: bool = False,
        replace_luts: bool = False,
    ) -> dict[str, Any]:
        """Write a timeline as a file that other editors read; nothing of the project changes.

        ``format`` is what it is written as (:data:`ExchangeFormat`). An EDL and CDLs are of
        one track of picture, ``track`` (the first, where none is named); in an EDL ``cdl``
        writes the CDL of each clip with its event, as comments or by reference to the
        collection that ``ccc`` writes. ``luts`` is a folder, which is there, where the whole
        grade of each graded clip that is written is baked into a ``.cube`` of 33 points.
        ``path`` is absolute, as ``luts`` is; without it the text is answered. ``replace``
        writes over the file alone; a cube that is there is written over only with
        ``replace_luts``.

        The answer is ``{"path" | "text", "notes", "beyond", "luts"?}``: ``notes`` is what the
        file does not carry of the timeline and ``beyond`` what the project has that no format
        exchanges, each ``{"kind", "place", "reason"}`` (``PROTOCOL.md``, Exchanging a timeline
        with other editors).

        Raises:
            EngineError: The timeline, its track or a path is refused (``-32602``), the file is
                there without ``replace`` or is one that the project names as media or a proxy,
                or a cube is there without ``replace_luts`` (``-32001``, ``luts_exist`` with
                ``files``; nothing is written), or it cannot be written (``-32002``).
        """
        method = "timeline.export"
        params: dict[str, Any] = {"timeline": timeline, "format": format}
        if path is not None:
            params["path"] = str(path)
        if track is not None:
            params["track"] = track
        if cdl is not None:
            params["cdl"] = cdl
        if luts is not None:
            folder: dict[str, Any] = {"folder": str(luts)}
            if replace_luts:
                folder["replace"] = True
            params["luts"] = folder
        if replace:
            params["replace"] = True
        return _object(await self._call(method, params), method)

    async def import_timeline(
        self,
        path: str | Path,
        *,
        format: ExchangeSource | None = None,
        name: str | None = None,
        rate: Mapping[str, int] | None = None,
        start: int | None = None,
        cdl: bool = False,
        dry: bool = False,
        revision: int | None = None,
    ) -> dict[str, Any]:
        """Add the timeline of a file to the project, with the media that it is cut from.

        One step of the history. ``path`` is absolute; ``format`` says what the file is where
        its name does not (:data:`ExchangeSource`). ``name`` is the name that the timeline is
        given, in place of the one that the file says. An EDL says neither its rate nor where
        its timeline begins: ``rate`` (``{"num", "den"}``; that of the first timeline of the
        project, or 24, where it is left out) and ``start``, the number of its first frame (its
        first record, where it is left out). With ``cdl``, the CDL that an EDL says of each
        clip is put as the first node of the grade of the clip.

        With ``dry`` only the file is read and nothing changes: the answer is ``{"name",
        "media", "notes"}``, the name that the timeline would have, the files that the import
        would read as media, and what the file does not carry. Otherwise it is that of a
        transaction (``revision``, ``done``, ``next_id``, ``names``, ``clamped``) with
        ``timeline``, the id of the timeline that was added, ``notes``, ``beside`` (the media
        that is ``offline`` and the clips that were ``left_out``), ``cdls`` and
        ``cdl_references`` (``PROTOCOL.md``, Exchanging a timeline with other editors).

        Raises:
            EngineError: The path, the format or the name is refused (``-32602``), the file
                cannot be read or is no timeline (``-32002``), or the project does not take the
                timeline, or is not at ``revision`` any more (``-32001``).
        """
        method = "timeline.import"
        params: dict[str, Any] = {"path": str(path)}
        if format is not None:
            params["format"] = format
        if name is not None:
            params["name"] = name
        if rate is not None:
            params["rate"] = {"num": rate["num"], "den": rate["den"]}
        if start is not None:
            params["start"] = start
        if cdl:
            params["cdl"] = "apply"
        if dry:
            params["dry"] = True
        if revision is not None:
            params["revision"] = revision
        return _object(await self._call(method, params), method)

    async def grab_still(
        self,
        *,
        album: str | None = None,
        clip: str | None = None,
        level: StillLevel = "clip",
        format: StillFormat = "auto",
    ) -> dict[str, Any]:
        """Grab a still of the frame that the timeline monitor shows, with its grades.

        It goes into ``album`` (the project's first where none is named), of ``clip`` (the one on
        top at the playhead where none is named), keeping its grade at ``level``. The answer is
        the still as ``gallery.list`` gives it: ``id``, ``name`` (Track.Shot.Version), ``label``,
        ``image`` and ``source`` (``PROTOCOL.md``, The Gallery).

        Raises:
            EngineError: The engine is headless (``-32601``), no timeline is loaded (``-32004``),
                or the album or clip is not there (``-32602``).
        """
        params: dict[str, Any] = {"view": "timeline"}
        if album is not None:
            params["album"] = album
        if clip is not None:
            params["clip"] = clip
        if level != "clip":
            params["level"] = level
        if format != "auto":
            params["format"] = format
        return _object(await self._call("still.grab", params), "still.grab")

    async def gallery(self, album: str | None = None) -> list[dict[str, Any]]:
        """Return the albums of the Gallery, the project's then the PowerGrades', with stills.

        Each album is ``{"id", "name", "kind", "stills"}``; ``album`` gives that one alone.
        """
        method = "gallery.list"
        said = await self._call(method, {} if album is None else {"album": album})
        return _objects(said.get("albums"), method)

    async def still(self, still: str) -> dict[str, Any]:
        """Return all that a still holds (``PROTOCOL.md``, What a still holds).

        That is its grades with their keys and at the frame grabbed, and where it came from.
        """
        return _object(await self._call("still.get", {"still": still}), "still.get")

    async def still_thumbnail(self, still: str, height: int = 90) -> tuple[int, int, bytes]:
        """Return a PNG of a still ``height`` high (1 to 270): its width, height and bytes."""
        method = "gallery.thumbnail"
        said = await self._call(method, {"still": still, "height": height})
        png = said.get("png")
        if not isinstance(png, str):
            raise _unexpected(method)
        try:
            data = base64.b64decode(png, validate=True)
        except ValueError as error:
            raise _unexpected(method) from error
        return _whole(said, "width"), _whole(said, "height"), data

    async def apply_still(
        self,
        still: str,
        to: Sequence[Mapping[str, Any]],
        *,
        mode: StillMode = "apply",
        keyframes: StillKeyframes = "none",
        preserve_nodes: int = 0,
        revision: int | None = None,
    ) -> Applied:
        """Apply a still's grade to grades of the project, as one step of its history.

        ``to`` are targets of grades (``{"level": "clip", "timeline", "clip"}``, a group's, or a
        timeline's, which takes the still's timeline grade). ``mode`` ``apply`` puts the grade in
        place of each, keeping the first ``preserve_nodes`` nodes of each; ``append`` puts its
        nodes after theirs. ``keyframes`` is Apply Grades Using.

        Raises:
            EngineError: It was refused (``-32001``: ``no_grade``, ``missing``, ``wrong_node``,
                ``out_of_range``, ``stale_revision``), or the still is not there (``-32602``).
        """
        params: dict[str, Any] = {
            "still": still,
            "to": [dict(target) for target in to],
            "mode": mode,
            "keyframes": keyframes,
        }
        if preserve_nodes:
            params["preserve_nodes"] = preserve_nodes
        if revision is not None:
            params["revision"] = revision
        said = await self._call("still.apply", params)
        return _applied(said, said.get("names"))

    async def append_node(
        self,
        grade: Mapping[str, Any],
        node: str,
        to: Sequence[Mapping[str, Any]],
        *,
        keyframes: StillKeyframes = "source_timecode",
        at: int | None = None,
        revision: int | None = None,
    ) -> Applied:
        """Append the corrector ``node`` of ``grade`` to the end of each grade of ``to``.

        It is Append Node to Selected Clips, as one step of the history. With ``keyframes``
        ``none`` each keyed setting is the value of its key at the frame ``at`` of the timeline
        (the playhead) or the nearest before it.

        Raises:
            EngineError: It was refused (``-32001``).
        """
        params: dict[str, Any] = {
            "from": dict(grade),
            "node": node,
            "to": [dict(target) for target in to],
            "keyframes": keyframes,
        }
        if at is not None:
            params["at"] = at
        if revision is not None:
            params["revision"] = revision
        said = await self._call("grade.append_node", params)
        return _applied(said, said.get("names"))

    async def label_still(self, still: str, label: str) -> None:
        """Label a still (at most 100 characters; empty for none)."""
        await self._call("still.label", {"still": still, "label": label})

    async def delete_stills(self, stills: Sequence[str]) -> list[str]:
        """Delete stills from the Gallery, all or none; return their ids.

        ``restore_stills`` puts them back (the last 64 deleted of a gallery).
        """
        method = "still.delete"
        said = await self._call(method, {"stills": list(stills)})
        return _strings(said.get("deleted"), method)

    async def restore_stills(self, stills: Sequence[str]) -> dict[str, str]:
        """Put stills deleted back where they were, under their ids; return the album of each."""
        method = "still.restore"
        return _ids(await self._call(method, {"stills": list(stills)}), "restored", method)

    async def copy_stills(self, stills: Sequence[str], album: str) -> dict[str, str]:
        """Copy stills into an album under new ids; return the id of each copy."""
        method = "still.copy"
        params = {"stills": list(stills), "album": album}
        return _ids(await self._call(method, params), "copied", method)

    async def move_stills(self, stills: Sequence[str], album: str) -> dict[str, str]:
        """Move stills to another album; return the id of each where it is now.

        A still moved between the project's albums and the PowerGrades' is given a new id.
        """
        method = "still.move"
        params = {"stills": list(stills), "album": album}
        return _ids(await self._call(method, params), "moved", method)

    async def create_album(
        self, kind: AlbumKind = "stills", name: str | None = None
    ) -> dict[str, Any]:
        """Add an album of the project's stills or of the PowerGrades; return it.

        It is ``{"id", "name", "kind"}``; without a name, ``Stills N`` or ``PowerGrade N``. Of
        ``memories``, the project's album of the memories, made the first time.
        """
        params: dict[str, Any] = {"kind": kind}
        if name is not None:
            params["name"] = name
        return _object(await self._call("gallery.album.create", params), "gallery.album.create")

    async def rename_album(self, album: str, name: str) -> None:
        """Rename an album (1 to 100 characters)."""
        await self._call("gallery.album.rename", {"album": album, "name": name})

    async def delete_album(self, album: str) -> list[str]:
        """Remove an album and its stills; return the ids of its stills.

        The last album of a gallery stays (``-32001``, ``last_album``).
        """
        method = "gallery.album.delete"
        said = await self._call(method, {"album": album})
        return _strings(said.get("deleted"), method)

    async def export_stills(
        self,
        stills: Sequence[str],
        directory: Path,
        *,
        prefix: str | None = None,
        replace: bool = False,
    ) -> list[dict[str, Any]]:
        """Write each still's picture and its JSON into ``directory`` (absolute).

        They are named ``<prefix>_<number>``; the answer is ``{"image", "json"}`` of each.
        """
        method = "still.export"
        params: dict[str, Any] = {"stills": list(stills), "dir": str(directory)}
        if prefix is not None:
            params["prefix"] = prefix
        if replace:
            params["replace"] = True
        return _objects((await self._call(method, params)).get("written"), method)

    async def import_stills(
        self, paths: Sequence[Path], *, album: str | None = None
    ) -> list[dict[str, Any]]:
        """Take pictures (PNG, TIFF, OpenEXR; absolute paths) in as stills; return them.

        Each takes the grades of a still's JSON beside it, where there is one.
        """
        method = "still.import"
        params: dict[str, Any] = {"paths": [str(path) for path in paths]}
        if album is not None:
            params["album"] = album
        return _objects((await self._call(method, params)).get("added"), method)

    async def render(
        self,
        timeline: str,
        path: Path,
        *,
        codec: Literal["h264", "hevc", "prores", "av1", "dnxhr"] = "h264",
        quality: Literal["high", "medium", "small"] = "high",
        frames: tuple[int, int] | None = None,
        subtitle_tracks: Sequence[str] = (),
        replace: bool = False,
        revision: int | None = None,
        session: int | None = None,
        audio: RenderAudio | None = None,
        video: bool = True,
        picture: RenderPicture | None = None,
        subtitle_formats: Sequence[SubtitleFormat] | None = None,
        burn_in: BurnIn | None = None,
        clips: RenderClips | None = None,
        hdr: RenderHdr | None = None,
    ) -> Rendering:
        """Have the engine render a timeline into a file, in the background.

        The engine encodes with the hardware of this machine where it can, and writes ProRes into
        a ``.mov`` where it cannot. What it tells of the render is followed from before it is
        asked for, by the :class:`Rendering` that is returned.

        Args:
            timeline: The timeline.
            path: The file to write, an absolute path.
            codec: The codec of the picture.
            quality: How much is kept of the picture, against the size of the file.
            frames: The frames to render, the first and the one after the last; all of them if
                it is not given.
            subtitle_tracks: The subtitle tracks of the timeline whose subtitles are written
                beside the film, each as an SRT, whether it is shown or hidden; none if empty.
            replace: Whether a file that is there already is written over.
            session: The engine generation that authorized this render.
            revision: The revision of the project that the render was prepared at, such as the
                names of its SRT files; the engine refuses it where the project is not at that
                revision any more (``stale_revision``). Not held to any if it is not given.
            audio: The sound of the export: its bus, rate, codec, rate of bits and Audio
                Normalization; the engine's defaults where it is not given.
            video: Whether the picture is rendered; without it the sound is rendered alone,
                into a ``.wav``, an ``.m4a``, a ``.flac``, an ``.mp3`` or an ``.opus``, and
                ``codec`` and ``quality`` are not sent.
            subtitle_formats: How the subtitle tracks are written: ``srt`` and ``vtt`` beside
                the film, ``embedded`` as tracks of the film itself (``.mp4`` and ``.mov``),
                ``burned`` into its picture, each once; as SRT beside the film if it is not
                given.
            picture: What else the picture is encoded by: its profile, its alpha, its size and
                how it is scaled to it, its rate of bits, its key frames and B-frames, its
                encoder, the timecode of its first frame, and its rate of frames and how it is
                converted to it; nothing of it is sent where it is not given.
            burn_in: What is burned into the picture beside the subtitles: a watermark and a
                line of data.
            clips: Render each clip of the frames as a file of its own, in the folder of
                ``path``, which is then not written itself: which clips, their handles and
                the names of their files. :meth:`render_files` says the files beforehand, and
                what is told of the render says each as it is finished (``Progress.written``).
            hdr: Of a film whose output is of PQ: the light of its content known before its
                first frame, and HDR Vivid metadata; nothing of it is sent where it is not
                given.

        Raises:
            EngineError: The engine refused: no such timeline (``missing``), a relative path, a
                file that is there already, nothing to render, a subtitle track that is not one of
                the timeline's (``subtitle_track``), a way to write the subtitles that cannot
                be (``subtitle_format``), a revision that is not the project's, or a
                bus, rate, codec, rate of bits, standard or target of the sound that cannot be
                (``bus``, ``rate``, ``audio_codec``, ``bitrate``, ``standard``, ``target``,
                ``channels``, ``tracks``, ``normalize``), or
                a profile or an alpha that the codec cannot have (``profile``, ``alpha``), or
                a size, rate of bits, interval of key frames, B-frames, encoder or timecode that
                cannot be (``size``, ``video_bitrate``, ``keyframe_interval``, ``b_frames``,
                ``encoder``, ``start_timecode``), a rate of frames or a conversion to it that
                cannot be (``frame_rate``), something burned in that cannot be (``burn_in``),
                clips that cannot each be a file (``clips``), or an ``hdr`` of a film that is
                not of PQ, a light that cannot be, or HDR Vivid of a codec, a file or
                parameters that it is not written with (``hdr``, ``hdr_light``,
                ``hdr_vivid``).
        """
        params = _render_params(
            timeline,
            path,
            codec=codec,
            quality=quality,
            frames=frames,
            subtitle_tracks=subtitle_tracks,
            revision=revision,
            audio=audio,
            video=video,
            picture=picture,
            subtitle_formats=subtitle_formats,
            burn_in=burn_in,
            clips=clips,
            hdr=hdr,
        )
        params["replace"] = replace
        return await self._render_started(params, session)

    async def render_settings(
        self,
        settings: Mapping[str, Any],
        path: Path,
        *,
        replace: bool = False,
        session: int | None = None,
    ) -> Rendering:
        """Have the engine render with settings as they are, in the background.

        The settings are params of ``render.start`` as the engine itself gave them: those that a
        render preset makes of a timeline (:meth:`apply_render_preset`), with what was added of
        the one export (``range``, ``subtitle_tracks``). They are sent as they are, with the
        file and whether it is replaced; the engine checks them.

        Args:
            settings: The params of ``render.start``, without ``path`` and ``replace``.
            path: The file to write, an absolute path.
            replace: Whether a file that is there already is written over.
            session: The engine generation that authorized this render.

        Raises:
            EngineError: The engine refused, as it refuses :meth:`render`.
        """
        params = {**settings, "path": str(path), "replace": replace}
        return await self._render_started(params, session)

    async def settings_files(self, settings: Mapping[str, Any], path: Path) -> list[Path]:
        """The files that :meth:`render_settings` with the same settings would write.

        The film, or the film of each clip, and the SRT and WebVTT beside it, as the engine
        names them (``render.files``); nothing is written or looked for.

        Raises:
            EngineError: The engine refused the settings.
        """
        said = await self._call("render.files", {**settings, "path": str(path)})
        return [Path(file) for file in _strings(said.get("files"), "render.files")]

    async def _render_started(self, params: Mapping[str, Any], session: int | None) -> Rendering:
        """Ask for a render with ``params``, followed from before it is asked for."""
        heard = self.changes()
        try:
            wire = await self._same_engine(session)
            number, asked = self._sent(wire, "render.start", params)
            try:
                # The answer is shielded: once the engine was asked, a caller that gives up still
                # learns which render it began, and stops it instead of leaving it running.
                said: object = await asyncio.shield(asked.answer)
            except asyncio.CancelledError:
                await self._stopped(asked.answer)
                raise
            finally:
                self._asked.pop(number, None)
            job = cast("dict[str, Any]", said).get("job") if isinstance(said, dict) else None
            if not isinstance(job, str):
                raise EngineError("the engine answered render.start with no job", code=UNEXPECTED)
        except BaseException:
            await heard.aclose()
            raise
        return Rendering(self, job, heard)

    async def render_files(
        self,
        timeline: str,
        path: Path,
        *,
        codec: Literal["h264", "hevc", "prores", "av1", "dnxhr"] = "h264",
        quality: Literal["high", "medium", "small"] = "high",
        frames: tuple[int, int] | None = None,
        subtitle_tracks: Sequence[str] = (),
        revision: int | None = None,
        audio: RenderAudio | None = None,
        video: bool = True,
        picture: RenderPicture | None = None,
        subtitle_formats: Sequence[SubtitleFormat] | None = None,
        burn_in: BurnIn | None = None,
        clips: RenderClips | None = None,
    ) -> list[Path]:
        """Ask the engine which files :meth:`render` with the same settings would write.

        Nothing is written, started or replaced, and no file that is there is in the way: the
        film, or the film of each clip in the order that they are written, and then the SRT
        and WebVTT beside it. The settings are those of :meth:`render`.

        Raises:
            EngineError: The engine refused the settings, as :meth:`render` is refused.
        """
        params = _render_params(
            timeline,
            path,
            codec=codec,
            quality=quality,
            frames=frames,
            subtitle_tracks=subtitle_tracks,
            revision=revision,
            audio=audio,
            video=video,
            picture=picture,
            subtitle_formats=subtitle_formats,
            burn_in=burn_in,
            clips=clips,
        )
        method = "render.files"
        files = (await self._call(method, params)).get("files")
        if not isinstance(files, list) or not all(
            isinstance(one, str) for one in cast("list[object]", files)
        ):
            raise EngineError(f"the engine answered {method} with no files", code=UNEXPECTED)
        return [Path(one) for one in cast("list[str]", files)]

    # The render queue and the render presets (``PROTOCOL.md``, The render queue, Render presets)

    async def render_presets(self) -> tuple[list[RenderPreset], list[dict[str, Any]]]:
        """List the render presets: the studio's, then the user's by their names.

        Returns:
            The presets, and the files of the user's library that are no presets, each
            ``{"id", "file", "message"}``.
        """
        said = await self._call("render.presets.list")
        listed = _objects(said.get("presets"), "render.presets.list")
        presets = [_preset(one, "render.presets.list") for one in listed]
        return presets, _objects(said.get("unusable"), "render.presets.list")

    async def render_preset(self, preset: str) -> RenderPreset:
        """Read one render preset by its id (``builtin:youtube_1080p``).

        Raises:
            EngineError: There is none (``missing``), or its file is no preset
                (``render_presets``).
        """
        said = await self._call("render.presets.get", {"preset": preset})
        return _preset(said, "render.presets.get")

    async def save_render_preset(
        self,
        name: str,
        extension: str,
        settings: Mapping[str, Any],
        *,
        note: str = "",
        high_rate_bitrate: Mapping[str, int] | None = None,
        keyframe_seconds: float | None = None,
        quick_export: bool = False,
        replace: str | None = None,
    ) -> RenderPreset:
        """Keep the settings of an export as a preset of the user's, shared by every project.

        Args:
            name: Its name, which no other preset has.
            extension: The extension of the file that it writes (``mp4``, ``mov``, ``wav``).
            settings: Params of ``render.start``, without what is of one export (``timeline``,
                ``path``, ``range``, ``replace``, ``revision``, ``subtitle_tracks``,
                ``start_timecode``, the ``bus`` of the sound).
            note: What it is for.
            high_rate_bitrate: The ``bitrate`` of a timeline of more than 30 frames a second.
            keyframe_seconds: The seconds from a key frame to the next.
            quick_export: Whether Quick Export offers it.
            replace: The id of the user's preset that it is put in place of; a new one if it is
                not given.

        Raises:
            EngineError: It is not a preset (``settings``, ``extension``, ``size``,
                ``out_of_range``), its name is taken (``name_taken``), or ``replace`` is of the
                studio's (``builtin``) or is not there (``missing``).
        """
        params: dict[str, Any] = {
            "name": name,
            "extension": extension,
            "settings": dict(settings),
            "quick_export": quick_export,
        }
        if note:
            params["note"] = note
        if high_rate_bitrate is not None:
            params["high_rate_bitrate"] = dict(high_rate_bitrate)
        if keyframe_seconds is not None:
            params["keyframe_seconds"] = keyframe_seconds
        if replace is not None:
            params["preset"] = replace
        return _preset(await self._call("render.presets.save", params), "render.presets.save")

    async def rename_render_preset(self, preset: str, name: str) -> RenderPreset:
        """Rename a preset of the user's; its id stays."""
        said = await self._call("render.presets.rename", {"preset": preset, "name": name})
        return _preset(said, "render.presets.rename")

    async def remove_render_preset(self, preset: str) -> None:
        """Remove a preset of the user's, for good. Jobs made from it keep their settings."""
        await self._call("render.presets.remove", {"preset": preset})

    async def export_render_presets(
        self, presets: Sequence[str], path: Path, *, overwrite: bool = False
    ) -> int:
        """Write presets into a file of presets, and return how many were written.

        Raises:
            EngineError: The path is not an absolute file in a folder that is there, a file is
                there already (``exists``), or a preset is not there (``missing``).
        """
        said = await self._call(
            "render.presets.export",
            {"presets": list(presets), "path": str(path), "overwrite": overwrite},
        )
        return _whole(said, "presets")

    async def import_render_presets(self, path: Path) -> list[RenderPreset]:
        """Keep every preset of a file of presets as a new preset of the user's.

        Raises:
            EngineError: The file is not a file of presets (``render_presets``).
        """
        said = await self._call("render.presets.import", {"path": str(path)})
        listed = _objects(said.get("imported"), "render.presets.import")
        return [_preset(one, "render.presets.import") for one in listed]

    async def apply_render_preset(self, preset: str, timeline: str) -> PresetSettings:
        """Work out the settings that a preset gives an export of a timeline.

        What follows the timeline is filled: its frame rate chooses the preset's rate of bits
        and its interval of key frames. Nothing is rendered: the settings are those of a job
        (:meth:`PresetSettings.job`, :meth:`queue_renders`).

        Raises:
            EngineError: There is no such preset or timeline (``missing``), an output of HDR is
                not written as H.264 (``hdr_codec``), or the engine does not write what the
                preset asks for (``unsupported``).
        """
        method = "render.presets.apply"
        said = await self._call(method, {"preset": preset, "timeline": timeline})
        name, extension = said.get("preset"), said.get("extension")
        if not isinstance(name, str) or not isinstance(extension, str):
            raise _unexpected(method)
        return PresetSettings(
            preset=name,
            extension=extension,
            settings=_object(said.get("settings"), method),
            warnings=tuple(_objects(said.get("warnings"), method)),
        )

    async def render_queue(self) -> RenderQueue:
        """Read the render queue of the project: its jobs, and whether a run goes on."""
        return RenderQueue.of(await self._call("render.queue.list"))

    async def queue_renders(
        self, jobs: Sequence[Mapping[str, Any]], *, utc_offset: int | None = None
    ) -> list[RenderJob]:
        """Add jobs to the render queue, all of them or none; nothing is rendered yet.

        Several jobs of one timeline are several outputs of it. A job renders the project as
        it is when the job starts, not as it is now.

        Args:
            jobs: Each ``{"settings", "name"?, "preset"?, "kind"?}``: the settings are the
                params of ``render.start`` without ``revision`` (:meth:`PresetSettings.job`
                makes one of a preset), or with ``"kind": "photos"`` those of ``photo.export``.
            utc_offset: The minutes that the clock here is ahead of UTC, by which ``{date}``
                and ``{time}`` of the names of the files are filled; that of this computer if it
                is not given.

        Raises:
            EngineError: A job cannot be (``settings``, ``missing``, ``name``, ``variable``,
                ``exists``), or would write the file of another that waits (``duplicate``); the
                ``index`` of the job is in the data of the error.
        """
        if utc_offset is None:
            utc_offset = _utc_offset()
        params = {"jobs": [dict(job) for job in jobs], "utc_offset": utc_offset}
        said = await self._call("render.queue.add", params)
        return _jobs(said.get("jobs"), "render.queue.add")

    async def change_queued_render(
        self,
        job: str,
        *,
        name: str | None = None,
        settings: Mapping[str, Any] | None = None,
        preset: str | None = None,
    ) -> RenderJob:
        """Give a job that waits another name, other settings or another preset.

        Raises:
            EngineError: There is no such job (``missing``), it does not wait (``not_queued``),
                or what is given cannot be.
        """
        params: dict[str, Any] = {"job": job}
        if name is not None:
            params["name"] = name
        if settings is not None:
            params["settings"] = dict(settings)
        if preset is not None:
            params["preset"] = preset
        said = await self._call("render.queue.change", params)
        changed = RenderJob.of(said)
        if changed is None:
            raise _unexpected("render.queue.change")
        return changed

    async def remove_queued_renders(self, jobs: Sequence[str]) -> list[str]:
        """Take jobs out of the render queue, all of them or none; never the one that renders."""
        said = await self._call("render.queue.remove", {"jobs": list(jobs)})
        return _strings(said.get("removed"), "render.queue.remove")

    async def reorder_render_queue(self, jobs: Sequence[str]) -> None:
        """Put the jobs of the render queue in an order that names every one of them once."""
        await self._call("render.queue.reorder", {"jobs": list(jobs)})

    async def clear_render_queue(self, which: Literal["finished", "all"] = "finished") -> list[str]:
        """Take away the jobs that ended, or all but the one that renders."""
        said = await self._call("render.queue.clear", {"which": which})
        return _strings(said.get("removed"), "render.queue.clear")

    async def start_render_queue(
        self,
        jobs: Sequence[str] | None = None,
        *,
        revision: int | None = None,
        session: int | None = None,
    ) -> QueueRun:
        """Start a run of the render queue: every job that waits, or the jobs named alone.

        The jobs are rendered one at a time, in the order of the queue, each by the project as
        it is when the job starts. The run is followed by the :class:`QueueRun` returned.

        Raises:
            EngineError: No job waits (``empty``), or one named is not there (``missing``) or
                does not wait (``not_queued``).
        """
        params: dict[str, Any] = {} if jobs is None else {"jobs": list(jobs)}
        if revision is not None:
            params["revision"] = revision
        heard = self.changes()
        try:
            wire = await self._same_engine(session)
            said = await self._asked_on(wire, "render.queue.start", params)
            started = _strings(said.get("started"), "render.queue.start")
            serial = _whole(said, "serial")
        except BaseException:
            await heard.aclose()
            raise
        return QueueRun(self, started, serial, heard)

    async def render_job_name(
        self,
        settings: Mapping[str, Any],
        *,
        preset: str | None = None,
        utc_offset: int | None = None,
        job: str | None = None,
    ) -> dict[str, Any]:
        """Work out what a job of a timeline with these settings would write, were it added now.

        By the rules that add a job (``render.queue.name``): the variables of the name of its
        file filled, and of a job of clips the names of its films.

        Args:
            settings: The settings of the job: the params of ``render.start`` without
                ``revision``.
            preset: The name of the preset that the job would be made from (``{preset}``).
            utc_offset: The minutes that the clock here is ahead of UTC; that of this computer
                if it is not given.
            job: The job that would be changed to these settings, which is not in its own way.

        Returns:
            ``{"name", "path", "output", "files", "variables", "exists", "duplicate"}``, and
            ``clips_name`` of a job of clips. ``exists`` (files that are there) and
            ``duplicate`` (a job that writes one of the files) would refuse the job.

        Raises:
            EngineError: The settings or the name cannot be (``settings``, ``missing``,
                ``name``, ``variable``), as they refuse the job.
        """
        params: dict[str, Any] = {
            "settings": dict(settings),
            "utc_offset": _utc_offset() if utc_offset is None else utc_offset,
        }
        if preset is not None:
            params["preset"] = preset
        if job is not None:
            params["job"] = job
        return await self._call("render.queue.name", params)

    async def follow_render_queue(self) -> QueueRun:
        """Follow the run of the render queue that goes on, whoever started it.

        The :class:`QueueRun` returned is of every job of the queue; where no run goes on it is
        over already, with the queue as it is.
        """
        heard = self.changes()
        try:
            queue = await self.render_queue()
        except BaseException:
            await heard.aclose()
            raise
        run = QueueRun(self, [job.id for job in queue.jobs], queue.serial, heard)
        if not queue.running:
            run.ended(queue)
            await heard.aclose()
        return run

    async def stop_render_queue(self) -> str | None:
        """End the run of the render queue: the job that renders is cancelled, the others wait.

        Returns:
            The job that was rendering, if one was.
        """
        said = await self._call("render.queue.stop")
        stopped = said.get("stopped")
        return stopped if isinstance(stopped, str) else None

    async def retry_renders(self, jobs: Sequence[str]) -> list[RenderJob]:
        """Make jobs that ended wait again; they are rendered by the next run.

        Raises:
            EngineError: One is not there (``missing``), or has not ended (``not_ended``).
        """
        said = await self._call("render.queue.retry", {"jobs": list(jobs)})
        return _jobs(said.get("jobs"), "render.queue.retry")

    async def audio_standards(self) -> list[dict[str, Any]]:
        """Read the engine's loudness presets, including their sources and official status."""
        said = await self._call("audio.standards")
        return cast("list[dict[str, Any]]", said["standards"])

    async def eq_response(
        self, timeline: str, target: Mapping[str, str], frequencies: Sequence[float]
    ) -> dict[str, Any]:
        """Read the current model-static EQ response, with its revision and sample rate.

        Target names exactly one audio track, bus or clip. Frequencies contain 1-512 finite
        values from 20 Hz to min(20 kHz, 0.45 x sample rate). This does not read automation
        at the playhead and never changes project history.
        """
        return await self._call(
            "audio.eq_response",
            {"timeline": timeline, "target": dict(target), "frequencies": list(frequencies)},
        )

    async def dynamics_curve(
        self, timeline: str, target: Mapping[str, str], inputs_db: Sequence[float]
    ) -> dict[str, Any]:
        """Read the model-static Dynamics curve for a track or bus, with its revision.

        Inputs contain 1-512 finite levels from -60 to 0 dBFS. Outputs include dry mix and
        make-up; they are steady-state values, not instantaneous sidechain or meter readings.
        """
        return await self._call(
            "audio.dynamics_curve",
            {"timeline": timeline, "target": dict(target), "inputs_db": list(inputs_db)},
        )

    async def fx_meters(self, timeline: str) -> dict[str, Any]:
        """Read typed DSP meters of the current playing graph; stopped graphs return no readings."""
        return await self._call("audio.fx_meters", {"timeline": timeline})

    async def soft_clip_curve(
        self, timeline: str, target: Mapping[str, str], slot: int, inputs: Sequence[float]
    ) -> dict[str, Any]:
        """Read the actual Soft Clipper transfer function, with its model revision."""
        return await self._call(
            "audio.soft_clip_curve",
            {"timeline": timeline, "target": dict(target), "slot": slot, "inputs": list(inputs)},
        )

    async def noise_learn(
        self,
        timeline: str,
        target: Mapping[str, str],
        slot: int,
        frames: tuple[int, int],
        *,
        revision: int,
        session: int | None = None,
    ) -> dict[str, Any]:
        """Learn the NR insert's input over 2048 samples to 30 seconds and apply at this revision.

        Uses the cancellable analysis job channel. A stale project leaves the profile unapplied.
        """
        return await self.analyze_sound(
            "audio.noise_learn",
            {
                "timeline": timeline,
                "target": dict(target),
                "slot": slot,
                "range": {"from": frames[0], "to": frames[1]},
                "revision": revision,
            },
            session=session,
        )

    async def audio_presets(self) -> list[dict[str, Any]]:
        """List the independent user audio preset library."""
        return cast("list[dict[str, Any]]", (await self._call("audio_presets.list"))["presets"])

    async def save_audio_preset(self, name: str, payload: Mapping[str, Any]) -> dict[str, Any]:
        """Save validated audio parameters in the independent user library."""
        return await self._call("audio_presets.save", {"name": name, "payload": dict(payload)})

    async def update_audio_preset(self, preset: str, payload: Mapping[str, Any]) -> dict[str, Any]:
        """Replace the parameters of a preset, preserving its processor kind."""
        return await self._call(
            "audio_presets.update", {"preset": preset, "payload": dict(payload)}
        )

    async def delete_audio_preset(self, preset: str) -> dict[str, Any]:
        """Delete a user preset without changing project history."""
        return await self._call("audio_presets.delete", {"preset": preset})

    def latest_sound(self, timeline: str, *, revision: int) -> dict[str, Any] | None:
        """Last successful analysis requested by this client, never an external desktop job.

        Measurements describe the requested snapshot, before any normalize/level-match apply.
        Analyze, profile-based level-match, and gain jobs with apply=true check revision.
        An unchecked or absent revision cannot establish freshness. No I/O is done here.
        """
        entry = self._sound_cache.get(timeline)
        if entry is None or entry[1]["session"] != self._session:
            return None
        _, cached = entry
        return {
            **copy.deepcopy(cached),
            "stale": cached["measured_revision"] is None or cached["measured_revision"] != revision,
        }

    async def analyze_sound(
        self, method: SoundAnalysis, params: Mapping[str, Any], *, session: int | None = None
    ) -> dict[str, Any]:
        """Have the engine measure sound, and wait for what it found.

        The engine runs ``audio.analyze``, ``audio.normalize``, ``audio.level_match`` or
        ``audio.level_profile`` as a job
        off the threads of its sound, as fast as the clips can be read (PROTOCOL.md, "Meters,
        loudness and the analysis of sound"); what it tells of the job is followed from before it
        is asked for. A caller that gives up has the job cancelled.

        Args:
            method: Which analysis: the loudness and peaks of clips, tracks, buses or actual
                stereo PCM track sums (one or more tracks, e.g. ``targets: [{"sum": ["A1"]}]``)
                (``audio.analyze``), the gains of Normalize Audio Levels (``audio.normalize``), or
                of Level Matcher (``audio.level_match``), or capture its immutable level
                (``audio.level_profile``). Profile jobs do not replace latest_sound.
            params: Its params, as the protocol says (``timeline``, ``targets``, ``clips``,
                ``apply``, ...).
            session: The connection session in which the params' revision was read; as with
                ``apply``, a new engine refuses the request before it is sent.

        Returns:
            What ``audio.analysis`` told as the job was done: the ``results`` of
            ``audio.analyze``; the ``clips`` and their gains of the others, and ``applied`` (the
            transaction that applied them, where ``apply`` was asked for and a clip had a gain).

        Raises:
            EngineError: The engine refused the params (``missing``, ``standard``, ...) or is
                busy; the job failed or was cancelled (``data`` is what the engine told of it); or
                the connection was lost or closed.
        """
        heard = self.changes()
        try:
            wire = await self._ensure()
            if session is not None and session != self._session:
                raise EngineError(
                    "the engine was started again since the project was read; read it again",
                    code=-32001,
                    data={"reason": "stale_revision", "session": self._session},
                )
            incoming_session = self._session
            requested = copy.deepcopy(dict(params))
            number, asked = self._sent(wire, method, requested)
            try:
                # Shielded as render's: a caller that gives up before the job is named still has
                # it cancelled.
                answer: object = await asyncio.shield(asked.answer)
            except asyncio.CancelledError:
                await self._stopped(asked.answer, "audio.cancel")
                raise
            finally:
                self._asked.pop(number, None)
            job = cast("dict[str, Any]", answer).get("job") if isinstance(answer, dict) else None
            if not isinstance(job, str):
                raise EngineError(f"the engine answered {method} with no job", code=UNEXPECTED)
            try:
                async for told in heard:
                    if told.method != "audio.analysis" or told.params.get("job") != job:
                        continue
                    state = told.params.get("state")
                    if state == "running":
                        continue
                    if state == "done":
                        timeline = requested.get("timeline")
                        received = told._sound_order  # pyright: ignore[reportPrivateUsage]
                        previous = (
                            self._sound_cache.get(timeline) if isinstance(timeline, str) else None
                        )
                        if (
                            method not in {"audio.noise_learn", "audio.level_profile"}
                            and isinstance(timeline, str)
                            and requested.get("candidate") is None
                            and incoming_session == self._session
                            and wire is self._wire
                            and (previous is None or received > previous[0])
                        ):
                            self._sound_cache[timeline] = (
                                received,
                                {
                                    "session": incoming_session,
                                    "timeline": timeline,
                                    # Legacy reference/normalize dry-runs do not bind revision.
                                    "measured_revision": requested.get("revision")
                                    if method == "audio.analyze"
                                    or requested.get("apply") is True
                                    or (
                                        method == "audio.level_match"
                                        and requested.get("profile") is not None
                                    )
                                    else None,
                                    "method": method,
                                    "request": requested,
                                    "range": copy.deepcopy(requested.get("range")),
                                    "range_unit": "timeline_frames; null means whole targets",
                                    "completed_at": datetime.now(UTC).isoformat(),
                                    "measurement_phase": "snapshot"
                                    if method == "audio.analyze"
                                    else "before_apply",
                                    "result": copy.deepcopy(told.params),
                                },
                            )
                        return told.params
                    why = told.params.get("message")
                    raise EngineError(
                        f"the analysis {job} {state}"
                        + (f": {why}" if isinstance(why, str) else ""),
                        code=UNEXPECTED,
                        data=told.params,
                    )
            except asyncio.CancelledError:
                with contextlib.suppress(EngineError, TimeoutError):
                    async with asyncio.timeout(_STOP_SECONDS):
                        await self._call("audio.cancel", {"job": job})
                raise
            raise EngineError(
                f"the connection to the engine was closed before the analysis {job} ended",
                code=UNREACHABLE,
            )
        finally:
            await heard.aclose()

    async def sync(
        self,
        method: SyncMethod,
        params: Mapping[str, Any],
        *,
        told: Callable[[dict[str, Any]], object] | None = None,
    ) -> dict[str, Any]:
        """Have the engine sync media, and wait for what it made.

        By timecode, marks In or Out, the engine answers at once. By sound (``sync: "sound"`` of
        ``multicam.create``, ``by: "waveform"`` of the others) it answers a job and reads the
        sound of each file in the background (PROTOCOL.md, "Sync by sound as a job"); what it
        tells of the job is followed from before it is asked for. A caller that gives up has
        the job cancelled, and then nothing is made.

        Args:
            method: ``multicam.create``, ``timeline.auto_align`` or ``media.auto_sync_audio``.
            params: Its params, as the protocol says.
            told: What is called with each ``sync.analysis`` of the job that is ``running``
                (``read``, ``files``, ``matched``, ``pairs``, ``done``, ``total``).

        Returns:
            What the method answers: at once, or what ``sync.analysis`` told as the job was
            ``done`` (the transaction, and what was synced and what was not).

        Raises:
            EngineError: The engine refused the params, or none of the media could be synced
                (``unsynced``); the job failed or was cancelled (``data`` is what the engine
                told of it); or the connection was lost or closed.
        """
        heard = self.changes()
        try:
            wire = await self._ensure()
            number, asked = self._sent(wire, method, dict(params))
            try:
                # Shielded as render's: a caller that gives up before the job is named still has
                # it cancelled.
                answer: object = await asyncio.shield(asked.answer)
            except asyncio.CancelledError:
                await self._stopped(asked.answer, "sync.cancel")
                raise
            finally:
                self._asked.pop(number, None)
            said = cast("dict[str, Any]", answer) if isinstance(answer, dict) else {}
            job = said.get("job")
            if not isinstance(job, str):
                return said
            try:
                async for news in heard:
                    if news.method != "sync.analysis" or news.params.get("job") != job:
                        continue
                    state = news.params.get("state")
                    if state == "running":
                        if told is not None:
                            told(news.params)
                        continue
                    if state == "done":
                        return news.params
                    why = news.params.get("message")
                    raise EngineError(
                        f"the sync {job} {state}" + (f": {why}" if isinstance(why, str) else ""),
                        code=UNEXPECTED,
                        data=news.params,
                    )
            except asyncio.CancelledError:
                with contextlib.suppress(EngineError, TimeoutError):
                    async with asyncio.timeout(_STOP_SECONDS):
                        await self._call("sync.cancel", {"job": job})
                raise
            raise EngineError(
                f"the connection to the engine was closed before the sync {job} ended",
                code=UNREACHABLE,
            )
        finally:
            await heard.aclose()

    async def track(
        self,
        params: Mapping[str, Any],
        *,
        session: int | None = None,
        method: Literal["track.start", "track.stabilize"] = "track.start",
    ) -> Tracking:
        """Have the engine track in the background, and follow what it tells of the track.

        ``track.start`` (PROTOCOL.md, Window tracking): a window of a grade, with ``fusion``
        the patterns of a Tracker of a composition, or with ``planar`` the region of a Planar
        Tracker, followed through the frames of its clip and written into the project as it
        goes, one step of its history in all. Or
        ``track.stabilize`` (The stabilizer): the motion of the whole picture of a clip measured
        through its frames and written at the end as the analysis of its stabilizer, one step.
        The engine answers at once, and runs one track at a time, of either kind; what it tells
        of the track is followed from before it is asked for, by the :class:`Tracking` that is
        returned. A caller that gives up before the answer has the track stopped.

        Args:
            params: The params of ``method``, as the protocol says (``fusion`` or ``planar``,
                ``revision``, ``frame``, ``direction``, ...; or ``timeline``, ``clip``,
                ``revision`` and ``method``).
            session: The :attr:`session` that the revision of ``params`` was read in; as with
                :meth:`apply`, a new engine refuses the request before it is sent.
            method: What the engine is asked: ``track.start`` or ``track.stabilize``.

        Raises:
            EngineError: The engine refused: another track is going on (``busy``), the revision
                is not the project's (``stale_revision``), or what is asked cannot be tracked
                (``target``, ``wrong_node``, ``tracker``, ``no_trackers``, ``untrackable``,
                ``frame``, ``region``).
        """
        heard = self.changes()
        try:
            wire = await self._ensure()
            if session is not None and session != self._session:
                raise EngineError(
                    "the engine was started again since the project was read; read it again",
                    code=-32001,
                    data={"reason": "stale_revision", "session": self._session},
                )
            number, asked = self._sent(wire, method, dict(params))
            try:
                # Shielded as a render's answer is: a caller that gives up once the engine was
                # asked still learns which track it began, and stops it.
                said: object = await asyncio.shield(asked.answer)
            except asyncio.CancelledError:
                await self._stopped(asked.answer, "track.stop")
                raise
            finally:
                self._asked.pop(number, None)
            answer: dict[str, Any] = cast("dict[str, Any]", said) if isinstance(said, dict) else {}
            if not isinstance(answer.get("job"), str):
                raise EngineError(f"the engine answered {method} with no job", code=UNEXPECTED)
        except BaseException:
            await heard.aclose()
            raise
        return Tracking(self, answer, heard)

    # Photos (PROTOCOL.md, "The agent's look at photos", "Selections of photos", "The pixel store
    # of a project", "Jobs on photos", "Beauty of photos") and the models of "Inference"

    @property
    def photo_jobs(self) -> dict[str, PhotoJobProgress]:
        """The jobs on photos that this client asked and that have not ended, by their ids.

        Each is as ``photo.job.progress`` told it last. The engine tells a job to the connection
        that asked it alone, and cancels the jobs of a connection that ends: a connection that
        was lost or closed leaves none.
        """
        return dict(self._photo_jobs)

    async def photos_list(
        self, *, album: str | None = None, offset: int = 0, limit: int | None = None
    ) -> PhotosPage:
        """Return every album of the project, and a page of its photos.

        Args:
            album: Only the photos of this album, in its order; every photo of the project, in
                its order, where none is named.
            offset: How many photos are skipped.
            limit: How many a page holds at most: the engine's 100 where it is left out, and
                never more than 500.

        Raises:
            EngineError: The engine refused the params, as of an album that is not there
                (``-32602``), or answered what the protocol does not say.
        """
        method = "photos.list"
        params: dict[str, Any] = {}
        if album is not None:
            params["album"] = album
        if offset:
            params["offset"] = offset
        if limit is not None:
            params["limit"] = limit
        return _photos_page(await self._call(method, params or None))

    async def photo_look(
        self,
        photo: str,
        *,
        area: Mapping[str, int] | None = None,
        scale: float | None = None,
        bits: int | None = None,
        version: int | None = None,
    ) -> PhotoLook:
        """Return a part of a photo as the Photo page shows it, drawn for the agent to look at.

        The version is drawn as it is shown, with its layers, its grade, its effects and its
        frame, through the output transform of the project, at most 2048 by 2048 pixels, as a
        PNG of 16 bits a channel unless ``bits`` is 8, with its figures (``PROTOCOL.md``, The
        agent's look at photos). A picture that is too large for a model is asked for again with
        ``bits`` 8, then with ``scale`` halved: this client holds no decoder of PNG.

        Args:
            photo: The photo.
            area: What of it is drawn: ``{"x", "y", "width", "height"}`` in whole output pixels,
                the photo as its frame shows it (:class:`LookArea`); all of it where none is
                given.
            scale: How many pixels of the picture an output pixel is drawn as: 1 with an area,
                else the whole photo fitted to 1024, where none is given.
            bits: The bits of a channel of the PNG: 16 or 8 (the engine refuses others, as
                ``bits``); 16 where none is given.
            version: The place of the version drawn among the versions of the photo; the
                current one where none is given.

        Raises:
            EngineError: The photo, the version, the area, the scale or the bits are refused
                (``-32602``), the photo could not be drawn, or the engine answered what the
                protocol does not say.
        """
        method = "photo.look"
        params: dict[str, Any] = {"photo": photo}
        if area is not None:
            params["area"] = dict(area)
        if scale is not None:
            params["scale"] = scale
        if bits is not None:
            params["bits"] = bits
        if version is not None:
            params["version"] = version
        return _photo_look(await self._call(method, params))

    async def photo_select(
        self,
        photo: str,
        shape: Mapping[str, Any],
        *,
        mode: SelectMode | None = None,
        feather: float | None = None,
        antialias: bool | None = None,
        revision: int | None = None,
        session: int | None = None,
    ) -> PhotoSelected:
        """Select of the current version of a photo, as one step of the history of the project.

        ``shape`` is what is selected, by its ``kind``, in output pixels where it has
        coordinates (``PROTOCOL.md``, Selections of photos): ``rect`` and ``ellipse`` (``x``,
        ``y``, ``width``, ``height``), ``polygon`` (``points``), ``wand`` (``x``, ``y`` and its
        ``tolerance``, ``contiguous``, ``all_layers``, ``layer``), ``range`` (the ``qualifier``
        of a corrector), ``all``, ``none``, ``invert``, ``layer`` (the ``mask`` of a layer, or
        the ``alpha`` of a pixel layer) and ``modify`` (``by`` ``expand``, ``contract``,
        ``feather`` or ``smooth``, ``px``). It is put together with the selection that the
        version has by ``mode``. A selection of nothing is none; where the selection is as it
        was, no step is made.

        Args:
            photo: The photo.
            shape: What is selected.
            mode: How it is put together with the selection there is: in its place where none
                is given.
            feather: How many pixels its edge is feathered by; none where it is not given.
            antialias: Whether its edge is anti-aliased; it is where this is not given.
            revision: The revision of the project that it is asked at, which the engine holds
                it to.
            session: The :attr:`session` that ``revision`` was read in; as with :meth:`apply`,
                a new engine refuses the request before it is sent.

        Raises:
            EngineError: The photo or the shape is refused (``-32602``), the project is no
                longer at ``revision``, or the engine answered what the protocol does not say.
        """
        method = "photo.select"
        params: dict[str, Any] = {"photo": photo, "shape": dict(shape)}
        if mode is not None:
            params["mode"] = mode
        if feather is not None:
            params["feather"] = feather
        if antialias is not None:
            params["antialias"] = antialias
        if revision is not None:
            params["revision"] = revision
        return _photo_selected(await self._photo_call(method, params, session))

    async def photo_selection_copy(
        self,
        photo: str,
        *,
        layer: str | None = None,
        merged: bool = False,
        cut: bool = False,
        revision: int | None = None,
        session: int | None = None,
    ) -> SelectionCopied:
        """Copy the selected pixels of a photo into a new pixel layer, which is not added.

        The pixels are those of the pixel layer ``layer`` of its current version, or, where
        ``merged``, those of its picture and the layers below its grade layer put together, as
        far as its selection takes them; the tiles of the new layer are written. Layer via Copy
        adds it with :func:`clavilux.video.edits.add_layer`; a paste adds it to another photo.

        Args:
            photo: The photo.
            layer: The pixel layer whose pixels are copied.
            merged: Whether what the layers below the grade layer make together is copied.
            cut: Whether the pixels copied are cleared from ``layer`` too, as one step.
            revision: The revision of the project that it is asked at, which the engine holds
                it to.
            session: The :attr:`session` that ``revision`` was read in; as with :meth:`apply`,
                a new engine refuses the request before it is sent.

        Raises:
            EngineError: The photo, the layer or what is selected is refused (``-32602``), the
                project is no longer at ``revision``, or the engine answered what the protocol
                does not say.
        """
        method = "photo.selection.copy"
        params: dict[str, Any] = {"photo": photo}
        if layer is not None:
            params["layer"] = layer
        if merged:
            params["merged"] = True
        if cut:
            params["cut"] = True
        if revision is not None:
            params["revision"] = revision
        return _selection_copied(await self._photo_call(method, params, session))

    async def photo_empty(
        self,
        photo: str,
        format: PixelFormat,
        cell: Literal[1, 4] | None = None,
        fill: Literal[0, 255] | None = None,
    ) -> EmptySet:
        """Have the engine write the empty set that a new layer, or a mask, starts from.

        It is of the picture of the current version of ``photo``, of ``format``: of a pixel
        layer (``rgba16f``) and of a mask (``r8``), of the size of the picture, a sample a pixel
        (``cell`` 1); of the field of a liquify layer (``rg16f``) and of its freeze mask (``r8``
        of ``cell`` 4), a sample on each corner of cells of 4 pixels of the picture. Its hash
        is then given to :func:`clavilux.video.edits.pixel_layer`,
        :func:`~clavilux.video.edits.liquify_layer` or :func:`~clavilux.video.edits.layer_mask`
        in an ``add_layer`` or a ``set_layer``, which is the step.

        Args:
            photo: The photo.
            format: The format of its samples.
            cell: How many pixels of the picture a sample is, each way: 1 or 4; that of the
                format where it is not given.
            fill: The value of every sample of a set of ``r8``: 255 shows all of a layer
                (Reveal All), 0 hides it; 0 where it is not given.

        Raises:
            EngineError: The photo, the format, the cell or the fill is refused (``-32602``),
                or the engine answered what the protocol does not say.
        """
        method = "photo.empty"
        params: dict[str, Any] = {"photo": photo, "format": format}
        if cell is not None:
            params["cell"] = cell
        if fill is not None:
            params["fill"] = fill
        return _empty_set(await self._call(method, params))

    async def photo_job(
        self,
        photo: str,
        job: Mapping[str, Any],
        *,
        name: str | None = None,
        revision: int | None = None,
        session: int | None = None,
        told: Callable[[PhotoJobProgress], object] | None = None,
    ) -> PhotoJobFinished:
        """Have the engine run a job on a photo, and wait for it to end.

        ``job`` is the job, by its ``kind``, with its fields (``PROTOCOL.md``, Jobs on photos):
        ``merge`` and ``flatten`` of layers; ``fill`` (content-aware) and ``remove`` (by AI) of
        what is selected; the selections by AI ``subject``, ``people``, ``object`` and ``sky``;
        ``upscale`` (Super Resolution); ``analyze`` (the faces and the people); ``beauty``,
        ``skin`` and ``blemishes``; and ``upright``. The engine runs its jobs one at a time, in
        the order asked; what a job makes is applied as it ends, as one step, once it checked
        that what it read is as it was. What the engine tells of the job is followed from before
        it is asked for. A caller that gives up has the job cancelled, and then nothing of it is
        applied.

        Args:
            photo: The photo.
            job: The job.
            name: The name of a layer that it makes, in the language of the user.
            revision: The revision of the project that it is asked at, which the engine holds
                it to.
            session: The :attr:`session` that ``revision`` was read in; as with :meth:`apply`,
                a new engine refuses the request before it is sent.
            told: What is called with each ``photo.job.progress`` of the job, as it comes.

        Returns:
            How it ended, as ``photo.job.finished`` told it. A job that failed (``stale``, or
            ``model`` with the model that is not installed in ``result``) or was cancelled is
            returned too: its ``outcome`` says so.

        Raises:
            EngineError: The engine refused the job, or the connection was lost or closed
                before the job ended: the engine cancels the jobs of a connection that ends.
        """
        method = "photo.job"
        params: dict[str, Any] = {"photo": photo, "job": dict(job)}
        if revision is not None:
            params["revision"] = revision
        if name is not None:
            params["name"] = name
        heard = self.changes()
        try:
            wire = await self._ensure()
            self._fresh(session)
            number, asked = self._sent(wire, method, params)
            try:
                # Shielded as a render's answer is: a caller that gives up before the job is
                # named still has it cancelled.
                answer: object = await asyncio.shield(asked.answer)
            except asyncio.CancelledError:
                await self._stopped(asked.answer, "photo.job.cancel")
                raise
            finally:
                self._asked.pop(number, None)
            said = cast("dict[str, Any]", answer) if isinstance(answer, dict) else {}
            ran = said.get("job")
            if not isinstance(ran, str):
                raise EngineError(f"the engine answered {method} with no job", code=UNEXPECTED)
            return await self._photo_job_ended(heard, ran, told)
        finally:
            await heard.aclose()

    async def photo_job_cancel(self, job: str) -> None:
        """Ask the engine to cancel a job on a photo: it ends ``cancelled``, nothing applied.

        Raises:
            EngineError: The engine refused, as for a job that it does not know.
        """
        await self._call("photo.job.cancel", {"job": job})

    async def photo_analysis(self, photo: str) -> PhotoAnalysis:
        """Return the analysis of the faces and the people of the current version of a photo.

        It is the analysis kept of its picture, read in output pixels: none is made here
        (``analysed`` is false where there is none; the job ``analyze`` makes one).

        Raises:
            EngineError: The photo is not there (``-32602``), or the engine answered what the
                protocol does not say.
        """
        method = "photo.analysis"
        return _photo_analysis(await self._call(method, {"photo": photo}))

    async def ai_models(self) -> AiModels:
        """Return the runtime of inference and the models of its registry, as they stand here.

        Raises:
            EngineError: The engine answered what the protocol does not say.
        """
        method = "ai.models"
        return _ai_models(await self._call(method))

    # Video AI (PROTOCOL.md, "Video AI"): its jobs, the cache of AI, transcripts and subtitles,
    # the words of timelines, scene cuts, people, smart bins and beats, and the measures of noise,
    # of faces and of dialogue

    async def video_job(
        self,
        params: Mapping[str, Any],
        *,
        revision: int | None = None,
        wait: bool = True,
        progress: Callable[[VideoJobProgress], object] | None = None,
        session: int | None = None,
    ) -> dict[str, Any]:
        """Have the engine run a job of video AI, and wait for it to end.

        ``params`` is the job, by its ``kind``, with its fields (``PROTOCOL.md``, Video jobs): of
        speech ``transcribe``, ``speakers``, ``subtitles``, ``intelliscript``,
        ``remove_silence`` and ``checkerboard``; of editing ``scene_cuts``, ``detect_cuts``,
        ``people``, ``classify_sound``, ``beats``, ``reframe`` and ``smart_switch``; of pictures
        ``speed_warp``, ``smooth_cut``, ``super_scale`` and ``ultra_nr``; of regions
        ``magic_mask``, ``parts``, ``depth``, ``normals``, ``object_removal`` and
        ``face_track``; of sound ``stems``, ``leveler``, ``audio_assistant``, ``music_edit`` and
        ``audio_pan``. The jobs belong to the project, not to a connection: they wait and run in
        the engine's two lanes, the card's and the processor's, one at a time in each, and what
        is told of them is told to every client. The same kind asked again with the same fields
        while one waits or runs is that one. What a job changes is committed as it ends, as one
        step of the history where it changes the project, once it has checked that what it read
        is as it was. What the engine tells of the job is followed from before it is asked for;
        a caller that gives up has the job cancelled, whoever else waits for it.

        Args:
            params: The job: its ``kind`` and its fields.
            revision: The revision of the project that it is asked at, which the engine holds
                it to.
            wait: Whether its end is waited for. Where it is not, the answer of ``video.job`` is
                returned at once, and the job goes on in the engine.
            progress: What is called with each ``video.job.progress`` of the job, as it comes,
                while its end is waited for.
            session: The :attr:`session` that ``revision`` was read in; as with :meth:`apply`,
                a new engine refuses the request before it is sent.

        Returns:
            What ``video.job.finished`` told of the job, which was done: its ``job``, ``kind``,
            ``subject`` and ``outcome``, the ``revision`` of its step where it made one, and the
            ``result`` of its kind (``{"transcript", "language", "words", "engine"}`` of
            ``transcribe``, ``{"done"}`` of a kind that makes a series …). Where its end is not
            waited for, ``{"job"}``: what the engine knows it by.

        Raises:
            EngineError: The engine refused the job (``-32602`` with ``job_kind`` or
                ``job_fields``, or ``stale_revision``); it failed or was cancelled
                (:data:`FAILED`, with what ``video.job.finished`` told of it as ``data``: its
                ``reason``, such as ``model`` with the ``result`` ``{"model", "or"}`` that names
                the models of which one is to be installed, ``stale`` or ``cancelled``, and its
                ``message``); its end is not what the protocol says (:data:`UNEXPECTED`); or the
                connection was lost or closed before it ended, and the job goes on in the engine.
        """
        method = "video.job"
        asked: dict[str, Any] = {"job": dict(params)}
        if revision is not None:
            asked["revision"] = revision
        heard = self.changes()
        try:
            wire = await self._ensure()
            self._fresh(session)
            number, sent = self._sent(wire, method, asked)
            try:
                # Shielded as a render's answer is: a caller that gives up before the job is
                # named still has it cancelled.
                answer: object = await asyncio.shield(sent.answer)
            except asyncio.CancelledError:
                await self._stopped(sent.answer, "video.job.cancel")
                raise
            finally:
                self._asked.pop(number, None)
            said = cast("dict[str, Any]", answer) if isinstance(answer, dict) else {}
            job = said.get("job")
            if not isinstance(job, str):
                raise EngineError(f"the engine answered {method} with no job", code=UNEXPECTED)
            if not wait:
                return said
            return await self._video_job_ended(heard, job, progress)
        finally:
            await heard.aclose()

    async def video_job_cancel(self, job: str) -> None:
        """Ask the engine to cancel a video job: it ends ``cancelled``, and nothing is committed.

        What it made of a series is kept: the same job asked again goes on from there.

        Raises:
            EngineError: The engine refused, as for a job that it does not know.
        """
        await self._call("video.job.cancel", {"job": job})

    async def video_jobs(self) -> list[ListedVideoJob]:
        """Return the video jobs of the project that wait or run, whoever asked them.

        Raises:
            EngineError: The engine answered what the protocol does not say.
        """
        method = "video.jobs"
        return _listed_video_jobs(await self._call(method))

    async def video_cache(self) -> VideoCache:
        """Return what the cache of AI of the project holds, by the kind of its series.

        Raises:
            EngineError: The engine answered what the protocol does not say.
        """
        method = "video.cache"
        return _video_cache(await self._call(method))

    async def video_cache_clear(self, *, kind: str | None = None, media: str | None = None) -> int:
        """Delete series of the cache of AI, and return how many bytes were deleted.

        They are made again where they are wanted: nothing of the project changes.

        Args:
            kind: Only the series of this kind (``scene``, ``mask``, ``depth`` …); of every kind
                where none is given.
            media: Only those of this media; of all where none is given.

        Raises:
            EngineError: The engine refused the params, or answered what the protocol does not
                say.
        """
        method = "video.cache.clear"
        params: dict[str, Any] = {}
        if kind is not None:
            params["kind"] = kind
        if media is not None:
            params["media"] = media
        return _whole(await self._call(method, params), "bytes")

    async def video_series(self, job: Mapping[str, Any]) -> list[VideoSeries]:
        """Return what is held of each series that a job would make, without running it.

        Args:
            job: The job, as :meth:`video_job` is given it: its ``kind`` and its fields.

        Returns:
            Of each series that it would make, its media and the runs held: what a page draws as
            analysed. Of a kind that makes no series, none.

        Raises:
            EngineError: The engine refused the job, as ``video.job`` refuses one, or answered
                what the protocol does not say.
        """
        method = "video.series"
        return _video_series(await self._call(method, {"job": dict(job)}))

    async def media_transcript(self, media: str) -> MediaTranscript:
        """Return the transcript of media, as the engine keeps it; none is made here.

        Raises:
            EngineError: The media is not there (``-32602``), or the engine answered what the
                protocol does not say.
        """
        method = "media.transcript"
        return _media_transcript(await self._call(method, {"media": media}))

    async def transcript_edit(
        self,
        media: str,
        changes: Sequence[Mapping[str, Any]],
        *,
        revision: int | None = None,
        session: int | None = None,
    ) -> TranscriptStep:
        """Change the transcript of media, as one step of the history of the project.

        Each change names itself by its ``kind`` (``PROTOCOL.md``, Speakers): ``text`` (the
        ``text`` of one ``word``), ``delete`` and ``undelete`` (the words ``from`` to ``to``
        struck out or back, silences too), ``speaker`` (the words ``from`` to ``to`` given a
        ``speaker`` of the project, or none) and ``replace`` (each ``find`` in the words that
        are not struck out made ``with``, as ``whole`` words only where asked). A speaker is
        renamed by the operation ``set_speaker``: no transcript changes then.

        Args:
            media: The media.
            changes: The changes, in the order that they are made.
            revision: The revision of the project that they are asked at, which the engine
                holds them to.
            session: The :attr:`session` that ``revision`` was read in; as with :meth:`apply`,
                a new engine refuses the request before it is sent.

        Raises:
            EngineError: The media has no transcript, or another than the one read (``stale``),
                a change is out of its words (``out_of_range``), or the project is no longer at
                ``revision``; or the engine answered what the protocol does not say.
        """
        method = "transcript.edit"
        params: dict[str, Any] = {"media": media, "changes": [dict(one) for one in changes]}
        if revision is not None:
            params["revision"] = revision
        return _transcript_step(await self._video_call(method, params, session), method)

    async def transcript_export(
        self,
        *,
        media: str | None = None,
        timeline: str | None = None,
        tracks: Sequence[str] | None = None,
        format: TranscriptFormat | None = None,
        speakers: bool | None = None,
        timecodes: bool | None = None,
        deleted: bool | None = None,
        max_line: int | None = None,
        lines: int | None = None,
        gap_frames: int | None = None,
    ) -> str:
        """Return the transcript of media, or the words that a timeline plays, as a file's text.

        As ``text``, a line a sentence: ``[timecode] Speaker: text``, the timecodes of the
        media, or of the timeline, and the speakers by their names, or "Speaker 1" … by their
        places. As ``srt`` or ``vtt`` (Export Subtitles of the Transcription window), the words
        broken into subtitles as Create Subtitles from Audio breaks them, in media time or in
        the time of the timeline; the words struck out are left out of them. Nothing is written
        here: the caller writes the text where it is wanted.

        Args:
            media: The media whose transcript it is, or
            timeline: the timeline whose words it is: one of the two.
            tracks: Of a timeline, the tracks of sound whose words it holds; those that are on
                where none are given.
            format: ``text``, ``srt`` or ``vtt``; ``text`` where none is given.
            speakers: Of text, whether the speakers are written; they are where it is not given.
            timecodes: Of text, whether the timecodes are written; they are where it is not
                given.
            deleted: Of text, whether the words struck out are written; they are not where it is
                not given.
            max_line: Of subtitles, the most characters of a line; where it is not given, that of
                the project's Subtitles and Transcription settings, as of the next two.
            lines: Of subtitles, the most lines of one: 1 or 2.
            gap_frames: Of subtitles, the frames left between two.

        Raises:
            ValueError: Neither media nor a timeline is given, or both are, or tracks are given
                of media.
            EngineError: The media or the timeline is not there, the media has no transcript,
                or the engine refused the params (``-32602``) or answered what the protocol
                does not say.
        """
        if (media is None) == (timeline is None):
            raise ValueError("transcript_export takes media or a timeline: one of the two")
        if tracks is not None and timeline is None:
            raise ValueError("transcript_export takes tracks of a timeline, not of media")
        method = "transcript.export"
        params: dict[str, Any] = {"media": media} if timeline is None else {"timeline": timeline}
        if tracks is not None:
            params["tracks"] = list(tracks)
        given: dict[str, object] = {
            "format": format,
            "speakers": speakers,
            "timecodes": timecodes,
            "deleted": deleted,
            "max_line": max_line,
            "lines": lines,
            "gap_frames": gap_frames,
        }
        params.update({key: value for key, value in given.items() if value is not None})
        return TranscriptText(await self._call(method, params))

    async def transcript_import(
        self,
        media: str,
        text: str,
        *,
        name: str | None = None,
        revision: int | None = None,
        session: int | None = None,
    ) -> TranscriptStep:
        """Make the subtitles of an SRT or a WebVTT text the transcript of media, as one step.

        Import Subtitles of the Transcription window: the text of each subtitle is split into
        its words (Chinese and Japanese by the character), its time spread over them by their
        characters; a pause of half a second or more between two subtitles is a silence, and
        each subtitle ends a sentence. The times are the file's, taken as media time from the
        start of the media. The caller reads the file: the engine is given its text alone.

        Args:
            media: The media.
            text: The text of the file, told apart as SRT or WebVTT by what it holds.
            name: The name of the file, which may say the language (``talk.zh.srt``).
            revision: The revision of the project that it is asked at, which the engine holds
                it to.
            session: The :attr:`session` that ``revision`` was read in; as with :meth:`apply`,
                a new engine refuses the request before it is sent.

        Raises:
            EngineError: The text holds no subtitle, or times that run past the media
                (``out_of_range``, ``srt``), the media is not there, or the project is no longer
                at ``revision``; or the engine answered what the protocol does not say.
        """
        method = "transcript.import"
        params: dict[str, Any] = {"media": media, "text": text}
        if name is not None:
            params["name"] = name
        if revision is not None:
            params["revision"] = revision
        return _transcript_step(await self._video_call(method, params, session), method)

    async def timeline_transcript(
        self,
        timeline: str,
        *,
        tracks: Sequence[str] | None = None,
        frames: tuple[int, int] | None = None,
    ) -> TimelineTranscript:
        """Return the words that a timeline plays, in frames of the timeline.

        Of each clip of its tracks of sound, the words of its media's transcript whose middle
        the clip shows, at the frames that the clip plays them at (``PROTOCOL.md``, Text-based
        editing); the clips whose media has no transcript are pending.

        Args:
            timeline: The timeline.
            tracks: The tracks of sound whose words are given; those that are on where none are.
            frames: Only the words within the frames ``[from, to)`` of the timeline.

        Raises:
            EngineError: The timeline or a track is not there (``-32602``), or the engine
                answered what the protocol does not say.
        """
        method = "timeline.transcript"
        params: dict[str, Any] = {"timeline": timeline}
        if tracks is not None:
            params["tracks"] = list(tracks)
        if frames is not None:
            params["from"], params["to"] = frames
        return _timeline_transcript(await self._call(method, params))

    async def timeline_text_edit(
        self,
        timeline: str,
        words: Sequence[tuple[str, int, int]],
        *,
        tracks: Sequence[str] | None = None,
        revision: int | None = None,
        session: int | None = None,
    ) -> TextCut:
        """Cut words out of a timeline as one step: the timeline closes over where they were.

        Delete of the Transcription window in timeline mode: the frames of the words, kept a
        little beside the words that stay and joined over short pauses, are rippled out of the
        tracks, the clips linked to theirs along.

        Args:
            timeline: The timeline.
            words: Each run of words that is cut: ``(clip, first, last)``, the places of its
                first and its last word among the words of the transcript of the clip's media,
                as :meth:`timeline_transcript` tells them.
            tracks: The tracks that the frames are taken out of; those that are not locked
                where none are given.
            revision: The revision of the project that it is asked at, which the engine holds
                it to.
            session: The :attr:`session` that ``revision`` was read in; as with :meth:`apply`,
                a new engine refuses the request before it is sent.

        Raises:
            EngineError: A clip or a word is not there, a track is locked, or the project is no
                longer at ``revision``; or the engine answered what the protocol does not say.
        """
        method = "timeline.text_edit"
        params: dict[str, Any] = {
            "timeline": timeline,
            "words": [{"clip": clip, "first": first, "last": last} for clip, first, last in words],
            "action": "delete",
        }
        if tracks is not None:
            params["tracks"] = list(tracks)
        if revision is not None:
            params["revision"] = revision
        return _text_cut(await self._video_call(method, params, session))

    async def subtitles_import(
        self,
        timeline: str,
        text: str,
        *,
        name: str | None = None,
        track: str | None = None,
        revision: int | None = None,
        session: int | None = None,
    ) -> SubtitlesImported:
        """Read the subtitles of an SRT or a WebVTT text into a subtitle track, as one step.

        Their tags are taken away, their times made frames of the timeline, and a subtitle that
        overlaps the next is cut where the next begins. The caller reads the file: the engine is
        given its text alone, of 16 MiB at most.

        Args:
            timeline: The timeline.
            text: The text of the file, told apart as SRT or WebVTT by what it holds.
            name: The name of the file, whose language a new track takes: ``zh`` of
                ``talk.zh.srt``.
            track: The subtitle track whose subtitles are replaced; a new one where none is
                given.
            revision: The revision of the project that it is asked at, which the engine holds
                it to.
            session: The :attr:`session` that ``revision`` was read in; as with :meth:`apply`,
                a new engine refuses the request before it is sent.

        Raises:
            EngineError: The text holds no subtitle, the timeline or the track is not there, or
                the project is no longer at ``revision``; or the engine answered what the
                protocol does not say.
        """
        method = "subtitles.import"
        params: dict[str, Any] = {"timeline": timeline, "text": text}
        if name is not None:
            params["name"] = name
        if track is not None:
            params["track"] = track
        if revision is not None:
            params["revision"] = revision
        return _subtitles_imported(await self._video_call(method, params, session))

    async def subtitles_export(
        self, timeline: str, track: str, format: SubtitleFile = "srt"
    ) -> str:
        """Return the subtitles of a track as the text of an SRT or a WebVTT file.

        Nothing is written here: the caller writes the text where it is wanted.

        Raises:
            EngineError: The timeline or the track is not there, or is no subtitle track
                (``-32602``), or the engine answered what the protocol does not say.
        """
        method = "subtitles.export"
        params = {"timeline": timeline, "track": track, "format": format}
        return _text_of(await self._call(method, params), method)

    async def scene_probabilities(
        self, media: str, *, frames: tuple[int, int] | None = None, method: str | None = None
    ) -> SceneProbabilities:
        """Return the probabilities of a cut that the scene series of media holds.

        The job ``scene_cuts`` makes them; none is made here. :func:`probabilities_of` reads
        them out of their base64.

        Args:
            media: The media.
            frames: Only those of the source frames ``[from, to)``.
            method: Select the classic detector or the model.

        Raises:
            EngineError: The media is not there (``-32602``), or the engine answered what the
                protocol does not say.
        """
        params: dict[str, Any] = {"media": media}
        if method is not None:
            params["method"] = method
        if frames is not None:
            params["from"], params["to"] = frames
        return _scene_probabilities(await self._call("scene.probabilities", params))

    async def scene_add_to_pool(
        self,
        media: str,
        cuts: Sequence[int],
        *,
        bin: str | None = None,
        revision: int | None = None,
        session: int | None = None,
    ) -> PoolAdded:
        """Add a media of each shot of media to the media pool, as one step.

        Add Cuts to Media Pool of the Scene Detect window: of each shot between the cuts, a
        media of the same file, named "<name> 1", "<name> 2" …, whose marks In and Out are the
        shot's.

        Args:
            media: The media.
            cuts: The source frames that its shots begin at.
            bin: The bin that the shots go into.
            revision: The revision of the project that it is asked at, which the engine holds
                it to.
            session: The :attr:`session` that ``revision`` was read in; as with :meth:`apply`,
                a new engine refuses the request before it is sent.

        Raises:
            EngineError: The media or the bin is not there, a cut is outside the media, or the
                project is no longer at ``revision``; or the engine answered what the protocol
                does not say.
        """
        method = "scene.add_to_pool"
        params: dict[str, Any] = {"media": media, "cuts": list(cuts)}
        if bin is not None:
            params["bin"] = bin
        if revision is not None:
            params["revision"] = revision
        return _pool_added(await self._video_call(method, params, session))

    async def people_list(self) -> PeopleList:
        """Return the people of the project, named or not, and how many faces are of no one.

        Their names and counts only: no face, and no embedding of one, leaves the project.

        Raises:
            EngineError: The engine answered what the protocol does not say.
        """
        method = "people.list"
        return _people_list(await self._call(method))

    async def people_assign(
        self,
        media: str,
        tracks: Sequence[int],
        person: str | None = None,
        *,
        new: str | None = None,
        revision: int | None = None,
        session: int | None = None,
    ) -> PersonAssigned:
        """Give tracks of faces of media to a person, as one step; clustering moves them no more.

        Args:
            media: The media that the faces were seen in.
            tracks: Its tracks of faces, by their numbers within the media.
            person: The person that they are given to; ``None``, with no ``new``, untags them.
            new: The name of a new person that they are given to (New Person), in place of
                ``person``.
            revision: The revision of the project that it is asked at, which the engine holds
                it to.
            session: The :attr:`session` that ``revision`` was read in; as with :meth:`apply`,
                a new engine refuses the request before it is sent.

        Raises:
            ValueError: Both a person and a new one are given.
            EngineError: The media, a track or the person is not there, or the project is no
                longer at ``revision``; or the engine answered what the protocol does not say.
        """
        if person is not None and new is not None:
            raise ValueError("people_assign gives faces to a person or to a new one, not both")
        method = "people.assign"
        chosen: object = person if new is None else {"new": {"name": new}}
        params: dict[str, Any] = {"media": media, "tracks": list(tracks), "person": chosen}
        if revision is not None:
            params["revision"] = revision
        return _person_assigned(await self._video_call(method, params, session))

    async def people_reset(self, *, revision: int | None = None, session: int | None = None) -> int:
        """Forget every face and every person of the project (Reset Face Database), as one step.

        Args:
            revision: The revision of the project that it is asked at, which the engine holds
                it to.
            session: The :attr:`session` that ``revision`` was read in; as with :meth:`apply`,
                a new engine refuses the request before it is sent.

        Returns:
            The revision of the step.

        Raises:
            EngineError: The project is no longer at ``revision``, or the engine answered what
                the protocol does not say.
        """
        method = "people.reset"
        params: dict[str, Any] = {} if revision is None else {"revision": revision}
        return _whole(await self._video_call(method, params, session), "revision")

    async def smart_bins_members(self) -> SmartBinMembers:
        """Return the media that each smart bin and each automatic collection of the project holds.

        Raises:
            EngineError: The engine answered what the protocol does not say.
        """
        method = "smart_bins.members"
        return _smart_bin_members(await self._call(method))

    async def media_beats(self, media: str) -> MediaBeats:
        """Return the beats of media, as the job ``beats`` found them; none are found here.

        Raises:
            EngineError: The media is not there, or has no beats (``-32602``), or the engine
                answered what the protocol does not say.
        """
        method = "media.beats"
        return _media_beats(await self._call(method, {"media": media}))

    async def nr_analyze(
        self, timeline: str, clip: str, frame: int, *, patch: Sequence[float] | None = None
    ) -> NoiseAnalysis:
        """Measure the noise of a frame of a clip, for the thresholds of its UltraNR (Analyze).

        Of the picture of the original at the clip's frame, in the patch given, or in the
        flattest that is found; nothing of the project changes: the thresholds are set by
        ``set_node``.

        Args:
            timeline: The timeline.
            clip: The clip.
            frame: The frame of the timeline.
            patch: Where the noise is measured, ``[x, y, width, height]`` in shares of the
                upright picture; the flattest patch that is found where none is given.

        Raises:
            EngineError: The timeline, the clip or the frame is not there (``-32602``), or the
                engine answered what the protocol does not say.
        """
        method = "video.nr_analyze"
        params: dict[str, Any] = {"timeline": timeline, "clip": clip, "frame": frame}
        if patch is not None:
            params["patch"] = list(patch)
        return _noise_analysis(await self._call(method, params))

    async def dialogue_profile(self, timeline: str, clip: str) -> DialogueProfile:
        """Capture what the dialogue of a clip sounds like (Dialogue Matcher's Capture).

        Raises:
            EngineError: The timeline or the clip is not there (``-32602``), or the engine
                answered what the protocol does not say.
        """
        method = "sound.dialogue_profile"
        return _dialogue_profile(await self._call(method, {"timeline": timeline, "clip": clip}))

    async def match_dialogue(
        self,
        timeline: str,
        clips: Sequence[str],
        profile: Mapping[str, Any],
        *,
        revision: int | None = None,
        session: int | None = None,
    ) -> Applied:
        """Match the dialogue of clips to a profile, as one step (Dialogue Matcher's Apply).

        Each clip's gain is set by the difference of loudness, its equaliser fitted to the
        difference of spectrum, and the ambience of its Dialogue Separator lowered where the
        profile is drier.

        Args:
            timeline: The timeline.
            clips: The clips.
            profile: The profile, as :meth:`dialogue_profile` captured it.
            revision: The revision of the project that it is asked at, which the engine holds
                it to.
            session: The :attr:`session` that ``revision`` was read in; as with :meth:`apply`,
                a new engine refuses the request before it is sent.

        Raises:
            EngineError: The timeline or a clip is not there, the project refused the change,
                or is no longer at ``revision``; or the engine answered what the protocol does
                not say.
        """
        method = "sound.match_dialogue"
        params: dict[str, Any] = {
            "timeline": timeline,
            "clips": list(clips),
            "profile": dict(profile),
        }
        if revision is not None:
            params["revision"] = revision
        said = await self._video_call(method, params, session)
        return _applied(said, said.get("names", {}))

    async def face_detect(self, timeline: str, clip: str, frame: int) -> list[DetectedFace]:
        """Find the faces at a frame of a clip (Face Refinement's Detect Faces in Frame).

        Raises:
            EngineError: The timeline, the clip or the frame is not there (``-32602``), or the
                engine answered what the protocol does not say.
        """
        method = "face.detect"
        params = {"timeline": timeline, "clip": clip, "frame": frame}
        return _detected_faces(await self._call(method, params))

    async def _video_job_ended(
        self, heard: Changes, job: str, progress: Callable[[VideoJobProgress], object] | None
    ) -> dict[str, Any]:
        """Follow a video job until it ends, and cancel it where the wait is given up on.

        Raises:
            EngineError: It failed or was cancelled, its end is not what the protocol says, or
                the connection was lost or closed first: the job goes on in the engine then.
        """
        try:
            async for told in heard:
                if told.params.get("job") != job:
                    continue
                if told.method == "video.job.progress":
                    news = _video_job_progress(told.params)
                    if news is not None and progress is not None:
                        progress(news)
                elif told.method == "video.job.finished":
                    return _video_job_finished(told.params)
        except asyncio.CancelledError:
            with contextlib.suppress(EngineError, TimeoutError):
                async with asyncio.timeout(_STOP_SECONDS):
                    await self.video_job_cancel(job)
            raise
        raise EngineError(
            f"the connection to the engine was closed before the job {job} ended",
            code=UNREACHABLE,
        )

    async def _video_call(
        self, method: str, params: Mapping[str, Any], session: int | None
    ) -> dict[str, Any]:
        """Ask ``method``, refused here as :meth:`apply` refuses a revision of another session."""
        wire = await self._ensure()
        self._fresh(session)
        return await self._asked_on(wire, method, params)

    async def _photo_job_ended(
        self, heard: Changes, job: str, told: Callable[[PhotoJobProgress], object] | None
    ) -> PhotoJobFinished:
        """Follow a job on a photo until it ends, and cancel it where the wait is given up on.

        Raises:
            EngineError: The connection was lost or closed first, or the end of the job is not
                what the protocol says.
        """
        try:
            async for news in heard:
                if news.params.get("job") != job:
                    continue
                if news.method == "photo.job.progress":
                    progress = _job_progress(news.params)
                    if progress is not None and told is not None:
                        told(progress)
                elif news.method == "photo.job.finished":
                    finished = _job_finished(news.params)
                    if finished is None:
                        raise _unexpected("photo.job.finished")
                    return finished
        except asyncio.CancelledError:
            with contextlib.suppress(EngineError, TimeoutError):
                async with asyncio.timeout(_STOP_SECONDS):
                    await self.photo_job_cancel(job)
            raise
        raise EngineError(
            f"the connection to the engine was closed before the job {job} ended",
            code=UNREACHABLE,
        )

    async def _photo_call(
        self, method: str, params: Mapping[str, Any], session: int | None
    ) -> dict[str, Any]:
        """Ask ``method``, refused here as :meth:`apply` refuses a revision of another session."""
        wire = await self._ensure()
        self._fresh(session)
        return await self._asked_on(wire, method, params)

    def _fresh(self, session: int | None) -> None:
        """Refuse, as the engine refuses a stale revision, what was read in another session.

        Raises:
            EngineError: ``session`` is given, and the engine was greeted again since.
        """
        if session not in (None, self._session):
            raise EngineError(
                "the engine was started again since the project was read; read it again",
                code=-32001,
                data={"reason": "stale_revision", "session": self._session},
            )

    async def _stopped(
        self, answer: "asyncio.Future[object]", cancel: str = "render.cancel"
    ) -> None:
        """Cancel the job that a request given up on began, if the engine began one.

        ``cancel`` is the method that cancels it: ``render.cancel`` for a render,
        ``audio.cancel`` for an analysis of sound, ``track.stop`` for a track, ``sync.cancel``
        for a sync by sound, ``photo.job.cancel`` for a job on a photo.

        This waits for the answer a while, and fails silently: the caller is cancelled already.
        """
        with contextlib.suppress(EngineError, TimeoutError):
            async with asyncio.timeout(_STOP_SECONDS):
                said = await answer
                job = cast("dict[str, Any]", said).get("job") if isinstance(said, dict) else None
                if isinstance(job, str):
                    await self._call(cancel, {"job": job})

    def project_warnings(self) -> list[dict[str, Any]]:
        """Show unresolved save and journal issues even when no changes reader is active."""
        warnings = [warning.params for warning in self._journal_errors.values()]
        if self._save_error is not None:
            warnings.append(self._save_error.params)
        return warnings

    def changes(self) -> Changes:
        """Recovery warnings, then every new change of the project and its other news.

        ``engine.error`` of kind ``journal`` includes a displayable ``message``, the backup
        ``path`` and ``reason`` (``refused`` or ``schema``). A reader created after hello still
        receives these warnings, so opening the connection cannot hide unrecovered edits.
        """
        reader = Changes(self._readers)
        if self._closed:
            reader.end()
        else:
            for warning in self._journal_errors.values():
                reader.tell(warning)
            self._readers.add(reader)
        return reader

    async def aclose(self) -> None:
        """Close the connection. An engine that was started here ends once it has no clients."""
        self._closed = True
        self._drop()
        self._failed(EngineError("the connection to the engine was closed", code=UNREACHABLE))
        for reader in list(self._readers):
            reader.end()

    async def __aenter__(self) -> Self:
        return self

    async def __aexit__(self, *exc: object) -> None:
        await self.aclose()

    # Reaching the engine

    async def _reach(self) -> None:
        """Connect to the engine of the project, or start one, and say hello to it.

        A connection that is made and not greeted, as when this is cancelled, is closed again.
        """
        if sys.platform == "win32" and not isinstance(  # pragma: windows only
            asyncio.get_running_loop(), asyncio.ProactorEventLoop
        ):
            raise EngineError(
                "the engine is reached by a named pipe, which only the proactor event loop of "
                "asyncio opens, and this one is another",
                code=UNREACHABLE,
            )
        try:
            await self._greeted_somewhere()
        except BaseException:
            self._drop()
            raise

    async def _greeted_somewhere(self) -> None:
        why = "no engine answered"
        waited_for_startup = False
        for _ in range(_TRIES):
            self._open()
            wire = await self._locked_wire()
            if wire is None and self._yielded:
                wire = await self._handed_over()
            if wire is None:
                kind, address = await self._started()
                wire = None if address is None else await self._wire_at(address)
                if wire is None and kind in {"held", "contended"}:
                    deadline = asyncio.get_running_loop().time() + _LISTENING_SECONDS
                    while wire is None and asyncio.get_running_loop().time() < deadline:
                        self._open()
                        await _moment()
                        wire = await self._locked_wire(again=False)
                    if wire is None:
                        if kind == "held":
                            at = f" at {address}" if address else ""
                            why = f"the engine that has it open did not answer{at}"
                            break
                        # The winning starter may have crashed. Give it the full startup
                        # window first, then compete for the lock at most one more time.
                        why = "another engine is starting for it"
                        if waited_for_startup:
                            break
                        waited_for_startup = True
                        continue
                if wire is None:
                    at = f" at {address}" if address else ""
                    why = {
                        "listening": f"the engine that was started did not answer{at}",
                        "held": f"the engine that has it open did not answer{at}",
                        "contended": "another engine is starting for it",
                    }[kind]
                    await _moment()
                    continue
            try:
                await self._greeted(wire)
            except EngineError as error:
                if error.code != UNREACHABLE or self._closed:
                    raise
                why = str(error)
                # Lost, or refused in the words of no engine and still open.
                self._drop()
                continue
            # It may have been closed while it was greeted.
            self._open()
            return
        raise EngineError(
            f"no engine for the project {self.directory} could be reached: {why}",
            code=UNREACHABLE,
        )

    def _open(self) -> None:
        """Raise if the engine was closed."""
        if self._closed:
            raise EngineError("the connection to the engine was closed", code=UNREACHABLE)

    async def _locked_wire(self, *, again: bool = True) -> _Wire | None:
        """Connect to the address that ``engine.lock`` names, or to what it names a moment later."""
        address = await asyncio.to_thread(_locked, self.directory)
        wire = None if address is None else await self._wire_at(address)
        if wire is None and again:
            await _moment()
            address = await asyncio.to_thread(_locked, self.directory)
            wire = None if address is None else await self._wire_at(address)
        return wire

    async def _handed_over(self) -> _Wire | None:
        """Connect to the engine that the last one yielded the project to, once it says where.

        An engine that yields, so that the desktop's may take the project over, ends before the
        other has taken its lock: ``engine.lock`` is read again for a while, and no engine is
        started here meanwhile, which would take the lock first.
        """
        self._yielded = False
        loop = asyncio.get_running_loop()
        until = loop.time() + _YIELD_SECONDS
        while loop.time() < until:
            await asyncio.sleep(_YIELD_LOOK_SECONDS)
            address = await asyncio.to_thread(_locked, self.directory)
            wire = None if address is None else await self._wire_at(address)
            if wire is not None:
                return wire
        return None

    async def _wire_at(self, address: str) -> _Wire | None:
        wire = await _connected(address, self._heard, self._lost)
        if wire is not None:
            self._wire = wire
        return wire

    async def _started(self) -> tuple[Literal["listening", "held", "contended"], str | None]:
        """Start an engine for the project, and return where it, or the one that holds it, listens.

        Raises:
            EngineError: It could not be started, or ended for another reason than another
                engine that has the project open.
        """
        argv = _argv(self._program, self.directory, self._idle_seconds)
        log = await asyncio.to_thread(_log_of, self.directory)
        try:
            try:
                process = await asyncio.to_thread(_spawned, argv, Path(self._program).parent, log)
            except OSError as error:
                raise EngineError(
                    f"the engine program {self._program} could not be started: {error}",
                    code=UNSTARTED,
                ) from None
            # Its end is waited for, so that it is not left unwaited for, whoever ends first.
            threading.Thread(target=process.wait, daemon=True, name="engine-wait").start()
            try:
                first = await _listening_after_recovery(process, log)
            except TimeoutError:
                process.kill()
                raise EngineError(
                    f"the engine program {self._program} did not say where it listens within "
                    f"{_LISTENING_SECONDS:g} seconds without progress or "
                    f"{_RECOVERY_MOST_SECONDS:g} seconds overall",
                    code=UNSTARTED,
                ) from None
            if not first:
                code, said = await asyncio.to_thread(_ended_with, process, log)
                return await asyncio.to_thread(_ended, self._program, code, said)
            try:
                return "listening", await asyncio.to_thread(_listening, first)
            except EngineError:
                process.kill()
                raise
        finally:
            log.close()

    async def _greeted(self, wire: _Wire) -> None:
        """Say hello, check that the engine has this project open, and ask for the project.

        What the engine tells before it answers with the project is in that answer, and is not
        told again.

        Raises:
            EngineError: The engine refused, has another project open, or the connection was lost.
        """
        self._fetching = True
        hello = await self._asked_on(wire, "hello", {"client": self._client, "protocol": PROTOCOL})
        _check_features(hello)
        project = hello.get("project")
        if not isinstance(project, str) or not await asyncio.to_thread(
            _same, Path(project), self.directory
        ):
            raise EngineError(
                f"the engine at that address has another project open: {project}",
                code=UNEXPECTED,
                data=hello,
            )
        # An engine that was started anew counts from 0 again.
        self._revision = _whole(hello, "revision")
        self._session += 1
        self.hello = hello
        await self._asked_on(wire, "project.get", None, fetching=True)
        self._yielded = False

    async def _ensure(self) -> _Wire:
        """The connection, made again if it was lost.

        Raises:
            EngineError: The engine was closed, or cannot be reached again.
        """
        async with self._reaching:
            self._open()
            if self._wire is None:
                await self._reach()
            return cast("_Wire", self._wire)

    def _drop(self) -> None:
        """Close the connection, if there is one."""
        wire, self._wire = self._wire, None
        self._sound_cache.clear()
        self._sound_received = 0
        self._photo_jobs.clear()
        if wire is not None:
            wire.close()

    # Requests and what is heard

    async def _call(self, method: str, params: Mapping[str, Any] | None = None) -> dict[str, Any]:
        wire = await self._ensure()
        return await self._asked_on(wire, method, params)

    async def _asked_on(
        self,
        wire: _Wire,
        method: str,
        params: Mapping[str, Any] | None,
        *,
        fetching: bool = False,
    ) -> dict[str, Any]:
        number, asked = self._sent(wire, method, params, fetching=fetching)
        try:
            said = await asked.answer
        finally:
            self._asked.pop(number, None)
        if not isinstance(said, dict):
            raise EngineError(f"the engine answered {method} with no object", code=UNEXPECTED)
        return cast("dict[str, Any]", said)

    def _sent(
        self, wire: _Wire, method: str, params: Mapping[str, Any] | None, *, fetching: bool = False
    ) -> tuple[int, _Asked]:
        """Send a request, once it can be written, and wait for its answer from then on.

        Raises:
            EngineError: It cannot be written, or is too long.
        """
        if wire is not self._wire or wire.transport is None or wire.transport.is_closing():
            raise EngineError("The engine connection is closed.", code=UNREACHABLE)
        number = next(self._ids)
        message: dict[str, Any] = {"jsonrpc": "2.0", "id": number, "method": method}
        if params is not None:
            message["params"] = params
        line = _Wire.encoded(message)
        asked = _Asked(method, asyncio.get_running_loop().create_future(), fetching)
        self._asked[number] = asked
        wire.write(line)
        return number, asked

    def _heard(self, wire: _Wire, line: bytes) -> None:
        try:
            message: object = json.loads(line)
        except ValueError:
            return
        if not isinstance(message, dict):
            return
        said = cast("dict[str, Any]", message)
        if "id" in said:
            number = said["id"]
            if number is None and "error" in said:
                # An error that the engine could not tie to its request, as a line that it could
                # not read. It answers in order, so it is the oldest request's.
                number = next(iter(self._asked), None)
            asked = self._asked.pop(number, None) if type(number) is int else None
            # A request whose caller gave up on it is no longer waited for.
            if asked is not None and not asked.answer.done():
                self._answered(asked, said)
            return
        method, params = said.get("method"), said.get("params")
        if isinstance(method, str):
            self._told(method, cast("dict[str, Any]", params) if isinstance(params, dict) else {})

    def _answered(self, asked: _Asked, said: dict[str, Any]) -> None:
        if asked.fetching:
            self._fetching = False
        error = said.get("error")
        if isinstance(error, dict):
            failed = cast("dict[str, Any]", error)
            code, data = failed.get("code"), failed.get("data")
            refused = EngineError(
                str(failed.get("message", "the engine refused")),
                code=code if isinstance(code, int) else UNEXPECTED,
                data=cast("dict[str, Any]", data) if isinstance(data, dict) else None,
            )
            asked.answer.set_exception(refused)
            return
        result = said.get("result")
        if isinstance(result, dict):
            told = cast("dict[str, Any]", result)
            revision, next_id = told.get("revision"), told.get("next_id")
            if asked.method == "project.get" and isinstance(revision, int):
                # Changes told before it are in it; an answer is never behind them.
                self._revision = max(self._revision, revision)
            if isinstance(next_id, int) and (revision == self._revision or asked.fetching):
                self._next_id = next_id
            if asked.fetching:
                # Told here, before what is heard after it.
                self._tell(Changed("project.fetched", told))
        asked.answer.set_result(result)

    def _told(self, method: str, params: dict[str, Any]) -> None:
        if method == "engine.error" and params.get("kind") == "journal":
            path = params.get("path")
            if isinstance(path, str):
                self._journal_errors[path] = Changed(method, params)
        if method == "engine.error" and params.get("kind") == "save":
            self._save_error = Changed(method, params)
        elif method == "engine.saved":
            self._save_error = None
        if method == "engine.yielding":
            # It ends next, for another engine to take the project over.
            self._yielded = True
        elif method == "project.changed":
            revision, next_id = params.get("revision"), params.get("next_id")
            if not isinstance(revision, int) or self._fetching or revision <= self._revision:
                # What it tells is in the project that is being asked for, or was told before.
                return
            base = params.get("base", revision - 1)
            if type(base) is not int or base != self._revision:
                self._fetch()
                return
            self._revision = revision
            if isinstance(next_id, int):
                self._next_id = next_id
        elif method == "photo.job.progress":
            # A job on a photo that this client asked: the engine tells one to its asker alone.
            progress = _job_progress(params)
            if progress is not None:
                self._photo_jobs[progress["job"]] = progress
        elif method == "photo.job.finished":
            self._photo_jobs.pop(str(params.get("job")), None)
        sound_order = 0
        if method == "audio.analysis" and params.get("state") == "done":
            self._sound_received += 1
            sound_order = self._sound_received
        self._tell(Changed(method, params, _sound_order=sound_order))

    def _fetch(self) -> None:
        """Ask for the whole project anew, as a change was missed."""
        self._fetching = True
        _, asked = self._sent(cast("_Wire", self._wire), "project.get", None, fetching=True)
        # Nobody waits for it: what it answers is told to the readers.
        asked.answer.add_done_callback(lambda done: done.exception())

    def _lost(self, wire: _Wire, error: EngineError) -> None:
        if wire is not self._wire:
            # One that was closed here: what waited on it was failed then.
            return
        self._wire = None
        self._fetching = False
        self._sound_cache.clear()
        self._sound_received = 0
        # The engine cancels the jobs of a connection that ends.
        self._photo_jobs.clear()
        if self._yielded:
            error = EngineError(
                "Studio took over this project. Pending jobs or renders were interrupted. "
                "Check video_info and the job queue before restarting them.",
                code=UNREACHABLE,
                data={"reason": "yielded"},
            )
        elif self._asked:
            error = EngineError(
                f"{error}. A change may have been applied. Check video_info before retrying.",
                code=error.code,
                data={"reason": "lost"},
            )
        self._failed(error)
        self._tell(error)

    def _failed(self, error: EngineError) -> None:
        asked, self._asked = self._asked, {}
        for one in asked.values():
            if not one.answer.done():
                one.answer.set_exception(
                    EngineError(
                        f"{error}. The engine may already have applied {one.method}. "
                        "Check the project or job status before retrying.",
                        code=error.code,
                        data={**(error.data or {}), "outcome": "unknown"},
                    )
                )

    def _tell(self, told: Changed | EngineError) -> None:
        for reader in list(self._readers):
            reader.tell(told)


def _utc_offset() -> int:
    """The minutes that the clock of this computer is ahead of UTC."""
    ahead = datetime.now(UTC).astimezone().utcoffset()
    return round(ahead.total_seconds() / 60) if ahead is not None else 0


def _check_features(hello: dict[str, Any]) -> None:
    """Raise if the engine that answered ``hello`` is older than this agent needs.

    Raises:
        EngineError: It tells fewer ``features`` than :data:`FEATURES` (none is 0), or what it
            tells is no whole number.
    """
    features = _whole(hello, "features") if "features" in hello else 0
    if features >= FEATURES:
        return
    engine = hello.get("engine")
    version = engine if isinstance(engine, str) and engine else "of an unknown version"
    raise EngineError(
        f"the engine {version} is older than this agent {clavilux.__version__} (it tells "
        f"features {features}, and the agent needs {FEATURES}): build engine/ of the repository "
        "again, or update the desktop application whose engine it is",
        code=UNEXPECTED,
        data=hello,
    )


def _whole(said: dict[str, Any], key: str) -> int:
    """Read a whole number of an answer.

    Raises:
        EngineError: It is not there, or no whole number.
    """
    number = said.get(key)
    if type(number) is not int:
        raise EngineError(f"the engine answered with no {key}", code=UNEXPECTED)
    return number


def _unexpected(method: str) -> EngineError:
    return EngineError(
        f"the engine answered {method} with what the protocol does not say", code=UNEXPECTED
    )


def _real(value: object, method: str) -> float:
    """Read a number of an answer.

    ``null`` is read as NaN: the engine writes it for a figure that is not a number.
    """
    if value is None:
        return float("nan")
    if not isinstance(value, (int, float)) or isinstance(value, bool):
        raise _unexpected(method)
    return float(value)


def _object(value: object, method: str) -> dict[str, Any]:
    if not isinstance(value, dict):
        raise _unexpected(method)
    return cast("dict[str, Any]", value)


def _objects(value: object, method: str) -> list[dict[str, Any]]:
    """Read a list of objects of an answer."""
    if not isinstance(value, list) or not all(
        isinstance(one, dict) for one in cast("list[object]", value)
    ):
        raise _unexpected(method)
    return cast("list[dict[str, Any]]", value)


def _strings(value: object, method: str) -> list[str]:
    """Read a list of strings of an answer."""
    if not isinstance(value, list) or not all(
        isinstance(one, str) for one in cast("list[object]", value)
    ):
        raise _unexpected(method)
    return cast("list[str]", value)


def _ids(said: object, field: str, method: str) -> dict[str, str]:
    """Read an object of ids by id, ``field`` of an answer (``moved``, ``copied``, ``restored``)."""
    ids = _object(_object(said, method).get(field), method)
    if not all(isinstance(id, str) for id in ids.values()):
        raise _unexpected(method)
    return cast("dict[str, str]", ids)


def _pair(value: object, method: str) -> tuple[float, float]:
    if not isinstance(value, list) or len(cast("list[object]", value)) != 2:
        raise _unexpected(method)
    first, second = cast("list[object]", value)
    return _real(first, method), _real(second, method)


def _statistics(said: dict[str, Any]) -> Statistics:
    """Read the answer of ``scopes.statistics``.

    Raises:
        EngineError: It is not what the protocol says.
    """
    method = "scopes.statistics"
    view = said.get("view")
    timeline = said.get("timeline")
    node = said.get("node")
    if view not in ("timeline", "source") and not (view is None and isinstance(timeline, str)):
        raise _unexpected(method)
    if timeline is not None and not isinstance(timeline, str):
        raise _unexpected(method)

    def channel(name: str) -> Channel:
        figures = _object(said.get(name), method)
        return Channel(*(_real(figures.get(key), method) for key in ("min", "max", "mean")))

    chroma = _object(said.get("chroma"), method)
    percentiles = _object(said.get("percentiles"), method)
    histogram = _object(said.get("histogram"), method)
    counts: dict[str, list[int]] = {}
    shares: dict[str, dict[str, float]] = {}
    for name in _CHANNELS:
        each = histogram.get(name)
        if not isinstance(each, list) or not all(
            type(count) is int for count in cast("list[object]", each)
        ):
            raise _unexpected(method)
        counts[name] = cast("list[int]", each)
        shares[name] = {
            share: _real(value, method)
            for share, value in _object(percentiles.get(name), method).items()
        }
    return Statistics(
        view=view,
        frame=_whole(said, "frame"),
        width=_whole(said, "width"),
        height=_whole(said, "height"),
        samples=_whole(said, "samples"),
        red=channel("red"),
        green=channel("green"),
        blue=channel("blue"),
        luma=channel("luma"),
        chroma=Chroma(
            centroid=_pair(chroma.get("centroid"), method),
            spread=_pair(chroma.get("spread"), method),
            radius=_real(chroma.get("radius"), method),
            saturation=_real(chroma.get("saturation"), method),
            hue=_real(chroma.get("hue"), method),
        ),
        percentiles=shares,
        histogram=counts,
        bins=_whole(histogram, "bins"),
        timeline=timeline,
        node=None if node is None else _object(node, method),
    )


def _library(said: dict[str, Any]) -> LutLibrary:
    """Read the answer of ``luts.list``.

    Raises:
        EngineError: It is not what the protocol says.
    """
    method = "luts.list"
    roots, luts, truncated = said.get("roots"), said.get("luts"), said.get("truncated")
    if not isinstance(roots, list) or not isinstance(luts, list) or not isinstance(truncated, bool):
        raise _unexpected(method)
    read_roots: list[LutRoot] = []
    for root in cast("list[object]", roots):
        each = _object(root, method)
        place, path, exists = each.get("place"), each.get("path"), each.get("exists")
        if place not in ("project", "library") or not isinstance(path, str):
            raise _unexpected(method)
        if not isinstance(exists, bool):
            raise _unexpected(method)
        read_roots.append(LutRoot(place=place, path=path, exists=exists))
    read_luts: list[Lut] = []
    for lut in cast("list[object]", luts):
        each = _object(lut, method)
        name, shadowed, modified = each.get("name"), each.get("shadowed"), each.get("modified_us")
        root = _whole(each, "root")
        if (
            not isinstance(name, str)
            or not isinstance(shadowed, bool)
            or not (modified is None or type(modified) is int)
            or not 0 <= root < len(read_roots)
        ):
            raise _unexpected(method)
        # An engine from before the kind and the status of each file leaves them out.
        kind, status = each.get("kind"), each.get("status", "unchecked")
        message = each.get("message") if status == "error" else None
        if (
            kind not in (None, "1d", "3d", "shaper+3d")
            or status not in ("ok", "error", "unchecked")
            or (status == "error" and not isinstance(message, str))
        ):
            raise _unexpected(method)
        read_luts.append(
            Lut(
                name=name,
                root=root,
                size=_whole(each, "size"),
                modified_us=modified,
                shadowed=shadowed,
                kind=kind,
                status=status,
                message=message,
            )
        )
    return LutLibrary(roots=read_roots, luts=read_luts, truncated=truncated)


def _same(written: Path, directory: Path) -> bool:
    """Whether the directory that the engine names is the one of the project. This blocks."""
    try:
        return written.samefile(directory)
    except OSError:
        return False


def _applied(said: dict[str, Any], names: object) -> Applied:
    """Read the answer of a transaction, an undo or a redo.

    Raises:
        EngineError: It is not what the protocol says.
    """
    done, clamped = said.get("done"), said.get("clamped", [])
    sidecars = said.get("sidecars_kept", [])
    skipped = said.get("skipped", [])
    if (
        not isinstance(done, list)
        or not isinstance(names, dict)
        or not isinstance(clamped, list)
        or not isinstance(skipped, list)
        or not all(isinstance(one, str) for one in cast("list[object]", skipped))
        or not isinstance(sidecars, list)
        or not all(isinstance(one, str) for one in cast("list[object]", sidecars))
        or not all(type(one) is int for one in cast("list[object]", clamped))
    ):
        raise EngineError("the engine answered with no change of the project", code=UNEXPECTED)
    return Applied(
        revision=_whole(said, "revision"),
        done=cast("list[dict[str, Any]]", done),
        next_id=_whole(said, "next_id"),
        names=cast("dict[str, str]", names),
        clamped=cast("list[int]", clamped),
        sidecars_kept=cast("list[str]", sidecars),
        skipped=cast("list[str]", skipped),
        made_by=said.get("made_by"),
    )


def _stepped(said: dict[str, Any]) -> Applied | None:
    """Read the answer of an undo or a redo: ``None`` where there was nothing to do."""
    if "done" in said and said["done"] is None:
        _whole(said, "revision")
        return None
    return _applied(said, {})


def _listening(first: bytes) -> str:
    """Read the address from the first line of an engine. This blocks.

    Raises:
        EngineError: It is not such a line, of this protocol, at an address where an engine
            listens.
    """
    try:
        said: object = json.loads(first)
    except ValueError:
        said = None
    told = cast("dict[str, Any]", said) if isinstance(said, dict) else {}
    address = _address(told.get("listening"))
    if address is None or told.get("protocol") != PROTOCOL:
        raise EngineError(
            f"the engine did not say where it listens in protocol {PROTOCOL}, at an address "
            f"where an engine listens: {first[:200]!r}",
            code=UNSTARTED,
        )
    return address


def _ended(
    program: str, code: int, logged: list[bytes]
) -> tuple[Literal["held", "contended"], str | None]:
    """Tell what an engine that ended before it listened said. This blocks.

    Raises:
        EngineError: It could not start, for another reason than another engine.
    """
    for line in reversed(logged):
        try:
            said: object = json.loads(line)
        except ValueError:
            continue
        if not isinstance(said, dict):
            continue
        told = cast("dict[str, Any]", said)
        held = told.get("held")
        if code == 3 and isinstance(held, dict):
            return "held", _address(cast("dict[str, Any]", held).get("address"))
        if code == 3 and told.get("contended") is True:
            return "contended", None
        if code == 2 and isinstance(told.get("error"), str):
            raise EngineError(str(told["error"]), code=UNSTARTED, data={"exit_code": code})
    shown = f"0x{code:08X}" if code > 0xFFFF else str(code)
    why = f"the engine program {program} ended with exit code {shown} before it listened"
    if sys.platform == "win32" and code == _LIBRARIES_MISSING:  # pragma: windows only
        why += (
            ": the libraries of FFmpeg that it reads media with (avcodec, avformat, avutil, "
            "swscale) are neither beside it, nor on the search path, nor in the bin of "
            "FFMPEG_DIR"
        )
    elif code == -signal.SIGABRT:
        # Report a missing library once, without copying a crash log into the message.
        if unloaded := _not_loaded(logged):
            why += (
                f": dyld could not load {unloaded}; the libraries of FFmpeg that it reads media "
                "with (avcodec, avformat, avutil, swscale) are looked for beside it, where the "
                "build of FFmpeg that it was linked with put them, and in the lib of FFMPEG_DIR"
            )
    elif logged:
        detail = b"\n".join(logged)[-2000:].decode(errors="replace").strip()
        if detail:
            why += f": {detail}"
    raise EngineError(why, code=UNSTARTED, data={"exit_code": code})


def _not_loaded(logged: list[bytes]) -> str | None:  # pragma: posix only
    """Say which library dyld could not load for an engine, and why, as the log of it has it.

    Any other abort, as a panic, logs no such thing.
    """
    for at, line in enumerate(logged):
        library = _NOT_LOADED.match(line)
        if library is None:
            continue
        said = library[1].strip()
        # Between the two, what it is a library of: "  Referenced from: <uuid> <path>".
        for after in logged[at + 1 : at + 3]:
            reason = _REASON.match(after)
            if reason is not None:
                said += b" (" + reason[1].strip() + b")"
                break
        return said.decode(errors="replace")[:500]
    return None
