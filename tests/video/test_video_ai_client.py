"""The client of the engine reaches video AI as the agent asks for it, against the fake engine.

The jobs of video AI asked, followed through their progress to their end, a result of its kind's
shape told of each, refused with the reason where they fail or are cancelled, cancelled where
the wait is given up, and told to every client; the cache of AI and the series that a job would
make; transcripts made, read, edited, exported and imported; the words that a timeline plays and
the words cut out of it; subtitles imported and exported; the probabilities of scene cuts and the
shots added to the pool; people found, named and reset; smart bins; beats; and the measures of
noise, faces and dialogue. Each answer is kept as the engine wrote it, and one that the protocol
does not say is refused (``PROTOCOL.md``, Video AI).
"""

import asyncio
import contextlib
import time
from collections.abc import AsyncIterator, Awaitable, Callable
from pathlib import Path
from typing import Any

import pytest

from columbina.video.engine import (
    FAILED,
    UNEXPECTED,
    Engine,
    EngineError,
    VideoJobProgress,
    probabilities_of,
)
from support import fake_engine
from support.fake_engine import Fake, served
from support.studio import clip_of, timeline_of, track_of

# The bounds of this file that are guesses until it runs, all of them here:
SECONDS = 5.0
"""How long a test waits for what the fake engine tells a moment after it answers (a guess: it
tells the steps of a video job 10 ms apart)."""

FAKE = Path(fake_engine.__file__)
INTERVIEW = "a" * 64
"""The identity digest of the interview ``m1``."""
MUSIC = "b" * 64
"""The identity digest of the music ``m2``."""
QWEN3 = "qwen3_asr_06b/1+qwen3_aligner_06b/1"
"""What the fake engine says made its transcripts."""
GRADED: dict[str, Any] = {"grade": {"level": "clip", "timeline": "t1", "clip": "c1"}, "node": "n1"}
"""The target of a job that works on a corrector of the grade of ``c1``."""
SUBJECT = {"timeline": "t1", "clip": "c1", "node": "n1"}
"""What a job of :data:`GRADED` is told to be of."""
SRT = (
    "1\n00:00:00,000 --> 00:00:01,000\nHello <i>there</i>\n\n"
    "2\n00:00:02,000 --> 00:00:03,000\n你好\n"
)
"""An SRT file of two subtitles a second apart, the second in Chinese."""

JOBS: dict[str, dict[str, Any]] = {
    "transcribe": {"media": "m1"},
    "speakers": {"media": ["m1"]},
    "subtitles": {"timeline": "t1"},
    "intelliscript": {"media": ["m1"], "script": "Hello world."},
    "remove_silence": {"timeline": "t1", "clips": ["c2"], "by": "level"},
    "checkerboard": {"timeline": "t1", "clips": ["c2"]},
    "scene_cuts": {"media": "m1", "frames": [0, 49]},
    "detect_cuts": {"timeline": "t1", "threshold": 0.5},
    "people": {"media": ["m1"]},
    "classify_sound": {"media": ["m1", "m2"]},
    "beats": {"media": "m2"},
    "reframe": {"timeline": "t1", "clips": ["c1"], "object": {"auto": {}}},
    "smart_switch": {"timeline": "t1", "clip": "c1", "settings": {"min_edit_s": 2.0}},
    "speed_warp": {"timeline": "t1", "clip": "c1", "frames": [0, 9]},
    "smooth_cut": {"timeline": "t1", "transition": "x1"},
    "super_scale": {"media": "m1"},
    "ultra_nr": {"timeline": "t1", "clip": "c1"},
    "magic_mask": {"target": GRADED, "direction": "forward", "frame": 10},
    "parts": {"target": GRADED, "frames": [0, 24]},
    "depth": {"target": GRADED},
    "normals": {"target": GRADED},
    "object_removal": {"target": GRADED},
    "face_track": {"target": GRADED, "direction": "both", "frame": 0},
    "stems": {"media": "m2", "process": "remix", "rate": 48000, "layout": "stereo"},
    "leveler": {"media": "m1", "settings": {}, "rate": 48000},
    "audio_assistant": {"timeline": "t1", "standard": "ebu_r128"},
    "music_edit": {"timeline": "t1", "clip": "c3", "length": 200},
    "audio_pan": {
        "timeline": "t1",
        "track": "A1",
        "from": 0,
        "to": 100,
        "axis": "x",
        "point": [0.5, 0.5],
    },
}
"""A job of each of the 28 kinds of the protocol, of the project of :func:`filmed`."""

RESULTS: dict[str, set[str]] = {
    "transcribe": {"transcript", "language", "words", "engine"},
    "speakers": {"speakers"},
    "subtitles": {"track", "cues"},
    "intelliscript": {"timeline"},
    "remove_silence": {"removed"},
    "checkerboard": {"tracks"},
    "scene_cuts": {"done", "method"},
    "detect_cuts": {"cuts"},
    "people": {"people", "tracks"},
    "classify_sound": {"classes"},
    "beats": {"bpm", "meter", "beats"},
    "reframe": {"clips"},
    "smart_switch": {"cuts"},
    "speed_warp": {"done"},
    "smooth_cut": {"done"},
    "super_scale": {"path"},
    "ultra_nr": {"done"},
    "magic_mask": {"done"},
    "parts": {"done"},
    "depth": {"done"},
    "normals": {"done"},
    "object_removal": {"done", "unfilled"},
    "face_track": {"done", "lost"},
    "stems": {"done"},
    "leveler": {"done"},
    "audio_assistant": {"standard", "target", "tracks", "bus"},
    "music_edit": {"options", "revision", "bpm", "meter", "made"},
    "audio_pan": {"points", "lost", "model"},
}
"""What the result of a job of each kind holds, as the table of the kinds says."""


def media_of(id: str, name: str, digest: str, *, picture: bool = True) -> dict[str, Any]:
    """Media of ten seconds: of a picture of 25 frames a second and its sound, or of sound."""
    video = {
        "width": 1920,
        "height": 1080,
        "rate": {"num": 25, "den": 1},
        "codec": "h264",
        "bits": 8,
        "rotation": 0,
    }
    return {
        "id": id,
        "name": name,
        "path": f"/footage/{name}.mov",
        "bin": None,
        "mark_in": None,
        "mark_out": None,
        "identity": {"size": 1000, "modified_us": 0, "digest": digest},
        "facts": {"duration": {"ticks": 250, "scale": 25}, "video": video if picture else None},
    }


def filmed(fake: Fake) -> None:
    """An interview ``m1`` (a picture and its sound) and music ``m2`` (sound alone), each of ten
    seconds, an empty bin ``b1``, and timeline ``t1``: ``c1`` of the interview on V1, ``c2`` of
    it on A1 and ``c3`` of the music on A2, each from its first frame for 250 frames."""
    fake.project.update(
        next_id=10,
        bins=[{"id": "b1", "name": "Shots", "parent": None}],
        media=[
            media_of("m1", "Interview", INTERVIEW),
            media_of("m2", "Music", MUSIC, picture=False),
        ],
        timelines=[
            timeline_of(
                track_of("V1", [clip_of("c1", 0, 250)], kind="video"),
                track_of("A1", [clip_of("c2", 0, 250)]),
                track_of("A2", [clip_of("c3", 0, 250, media="m2")]),
            )
        ],
    )


@pytest.fixture
async def studio(tmp_path: Path) -> AsyncIterator[tuple[Engine, Fake]]:
    """The fake engine with the project of :func:`filmed`, and a client connected to it."""
    async with served(tmp_path / "studio") as fake:
        filmed(fake)
        engine = await Engine.attach(tmp_path / "studio", program=str(FAKE))
        async with engine:
            yield engine, fake


async def until(done: Callable[[], bool], seconds: float = SECONDS) -> None:
    deadline = time.monotonic() + seconds
    while not done():
        assert time.monotonic() < deadline, "it did not happen in time"
        await asyncio.sleep(0.01)


async def transcribed(engine: Engine, media: str = "m1") -> dict[str, Any]:
    """Transcribe media, and return what the engine told of the job's end."""
    return await asyncio.wait_for(engine.video_job({"kind": "transcribe", "media": media}), SECONDS)


# Video jobs


async def test_a_video_job_is_followed_through_its_progress_until_it_is_done(
    studio: tuple[Engine, Fake],
) -> None:
    engine, fake = studio
    told: list[VideoJobProgress] = []
    steps = len(fake.steps)
    finished = await asyncio.wait_for(
        engine.video_job({"kind": "transcribe", "media": "m1"}, progress=told.append), SECONDS
    )
    assert fake.video_calls == [("video.job", {"job": {"kind": "transcribe", "media": "m1"}})]
    assert [(one["stage"], one["share"]) for one in told] == [("queued", 0.0), ("model", 0.5)]
    assert {(one["job"], one["kind"]) for one in told} == {("vj1", "transcribe")}
    assert told[0]["subject"] == {"media": "m1"}
    # Of a kind that keeps what it made as a series, what is made is told on the way.
    assert told[1].get("done") == [[0, 0]]
    assert (finished["job"], finished["kind"], finished["outcome"]) == ("vj1", "transcribe", "done")
    assert finished["subject"] == {"media": "m1"}
    # What it made is one step, whose revision it tells.
    assert finished["revision"] == fake.revision
    assert engine.revision == fake.revision
    assert len(fake.steps) == steps + 1
    assert fake.steps[-1].done[0]["op"] == "set_media_ai"
    result = finished["result"]
    assert result == {
        "transcript": result["transcript"],
        "language": "en",
        "words": 2,
        "engine": QWEN3,
    }
    assert fake.project["media"][0]["ai"]["transcript"] == {
        "digest": result["transcript"],
        "language": "en",
        "engine": QWEN3,
        "of": INTERVIEW,
    }
    # It ended, and what was heard of it was heard by a reader that is closed with it.
    assert list(engine._readers) == []  # pyright: ignore[reportPrivateUsage]


async def test_a_job_of_each_kind_ends_done_with_a_result_of_its_shape(
    studio: tuple[Engine, Fake],
) -> None:
    engine, fake = studio
    assert len(JOBS) == 28
    assert set(JOBS) == set(RESULTS)
    ended: dict[str, dict[str, Any]] = {}
    for kind, fields in JOBS.items():
        ended[kind] = await asyncio.wait_for(engine.video_job({"kind": kind, **fields}), SECONDS)
    assert [plan["kind"] for plan in fake.video_job_plans.values()] == list(JOBS)
    wrong = [
        kind
        for kind, finished in ended.items()
        if finished["outcome"] != "done" or set(finished.get("result", {})) != RESULTS[kind]
    ]
    assert wrong == []
    # Each is told of what it is of: media, a timeline and a clip of it, or a node of a grade.
    assert ended["classify_sound"]["subject"] == {"media": ["m1", "m2"]}
    assert ended["speed_warp"]["subject"] == {"timeline": "t1", "clip": "c1"}
    assert ended["magic_mask"]["subject"] == SUBJECT
    assert ended["audio_pan"]["subject"] == {"timeline": "t1", "track": "A1"}
    assert ended["smooth_cut"]["subject"] == {"timeline": "t1", "transition": "x1"}
    # A kind that commits makes a step; one that keeps a series changes nothing of the project.
    assert "revision" in ended["subtitles"]
    assert "revision" not in ended["depth"]
    assert ended["magic_mask"]["result"] == {"done": [[10, 34]]}
    assert ended["subtitles"]["result"] == {"track": "S1", "cues": 1}
    assert ended["checkerboard"]["result"] == {"tracks": ["A3"]}
    # What a test says a kind makes is told in place of the fake's own.
    fake.video_job_results["depth"] = {"done": [[0, 99]]}
    again = await asyncio.wait_for(engine.video_job({"kind": "depth", "target": GRADED}), SECONDS)
    assert (again["job"], again["result"]) == ("vj29", {"done": [[0, 99]]})


async def test_a_job_that_fails_raises_with_its_reason_and_commits_nothing(
    studio: tuple[Engine, Fake],
) -> None:
    engine, fake = studio
    fake.video_job_failure = {
        "reason": "model",
        "message": "Qwen3-ASR is not installed",
        "result": {"model": "qwen3_asr_06b", "or": ["whisper_large_v3_turbo"]},
    }
    steps = len(fake.steps)
    with pytest.raises(EngineError) as failed:
        await transcribed(engine)
    assert failed.value.code == FAILED
    assert str(failed.value) == "the transcribe job vj1 failed: model (Qwen3-ASR is not installed)"
    data = failed.value.data
    assert data is not None
    assert (data["job"], data["outcome"], data["reason"]) == ("vj1", "failed", "model")
    assert data["result"] == {"model": "qwen3_asr_06b", "or": ["whisper_large_v3_turbo"]}
    assert "revision" not in data
    assert len(fake.steps) == steps
    assert "ai" not in fake.project["media"][0]
    # A job of media that is not there fails as the project refuses it.
    fake.video_job_failure = None
    with pytest.raises(EngineError) as missing:
        await transcribed(engine, "m9")
    assert missing.value.code == FAILED
    assert missing.value.data is not None
    assert missing.value.data["reason"] == "missing"
    assert len(fake.steps) == steps
    assert list(engine._readers) == []  # pyright: ignore[reportPrivateUsage]


async def test_a_wait_given_up_on_cancels_the_job(studio: tuple[Engine, Fake]) -> None:
    engine, fake = studio
    fake.video_job_hold = True
    told: list[VideoJobProgress] = []
    waiting = asyncio.create_task(
        engine.video_job({"kind": "depth", "target": GRADED}, progress=told.append)
    )
    await until(lambda: len(told) == 2)
    job = told[0]["job"]
    assert told[1]["stage"] == "model"
    waiting.cancel()
    with pytest.raises(asyncio.CancelledError):
        await waiting
    await until(lambda: fake.jobs[job] == "cancelled")
    assert ("video.job.cancel", {"job": job}) in fake.video_calls
    assert await engine.video_jobs() == []
    assert list(engine._readers) == []  # pyright: ignore[reportPrivateUsage]


async def test_a_job_cancelled_by_its_id_raises_for_whoever_waits_on_it(
    studio: tuple[Engine, Fake],
) -> None:
    engine, fake = studio
    fake.video_job_hold = True
    told: list[VideoJobProgress] = []
    asked = {"kind": "stems", "media": "m2", "process": "voice", "rate": 48000, "layout": "mono"}
    waiting = asyncio.create_task(engine.video_job(asked, progress=told.append))
    await until(lambda: len(told) == 2)
    job = told[0]["job"]
    await engine.video_job_cancel(job)
    assert fake.video_calls[-1] == ("video.job.cancel", {"job": job})
    with pytest.raises(EngineError) as cancelled:
        await asyncio.wait_for(waiting, SECONDS)
    assert cancelled.value.code == FAILED
    assert str(cancelled.value) == f"the stems job {job} was cancelled"
    assert cancelled.value.data == {
        "job": job,
        "kind": "stems",
        "subject": {"media": "m2"},
        "outcome": "cancelled",
        "reason": "cancelled",
    }
    # A job that ended is not cancelled again, and one that never was is refused.
    await engine.video_job_cancel(job)
    assert fake.jobs[job] == "cancelled"
    with pytest.raises(EngineError) as unknown:
        await engine.video_job_cancel("vj99")
    assert (unknown.value.code, unknown.value.data) == (
        -32602,
        {"reason": "missing", "job": "vj99"},
    )


async def test_a_job_given_up_on_before_it_is_named_is_cancelled(
    studio: tuple[Engine, Fake],
) -> None:
    engine, fake = studio
    fake.video_job_hold = True
    # Its answer is held until another request comes.
    fake.hold = 2
    waiting = asyncio.create_task(engine.video_job({"kind": "beats", "media": "m2"}))
    await until(lambda: "video.job" in fake.asked)
    waiting.cancel()
    with contextlib.suppress(EngineError):
        await engine.media_beats("m9")
    with pytest.raises(asyncio.CancelledError):
        await waiting
    await until(lambda: fake.jobs.get("vj1") == "cancelled")
    assert ("video.job.cancel", {"job": "vj1"}) in fake.video_calls


async def test_a_job_not_waited_for_is_named_at_once_and_goes_on_in_the_engine(
    studio: tuple[Engine, Fake],
) -> None:
    engine, fake = studio
    named = await engine.video_job({"kind": "super_scale", "media": "m1"}, wait=False)
    assert named == {"job": "vj1"}
    assert fake.video_calls[-1] == ("video.job", {"job": {"kind": "super_scale", "media": "m1"}})
    assert list(engine._readers) == []  # pyright: ignore[reportPrivateUsage]
    await until(lambda: fake.jobs.get("vj1") == "done")


async def test_the_jobs_are_told_to_every_client_and_each_wait_hears_its_own(
    studio: tuple[Engine, Fake],
) -> None:
    engine, fake = studio
    fake.video_job_hold = True
    mine: list[VideoJobProgress] = []
    waiting = asyncio.create_task(
        engine.video_job({"kind": "depth", "target": GRADED}, progress=mine.append)
    )
    await until(lambda: len(mine) == 2)
    job = mine[0]["job"]
    other = await Engine.attach(fake.directory, program=str(FAKE), client="cli")
    async with other:
        # The same kind asked again with the same fields while it runs is that job, whoever
        # asks it.
        same = await other.video_job({"kind": "depth", "target": GRADED}, wait=False)
        assert same == {"job": job}
        beats = await other.video_job({"kind": "beats", "media": "m2"}, wait=False)
        await until(lambda: fake.video_job_plans[beats["job"]]["stage"] == "model")
        listed = await other.video_jobs()
        assert fake.video_calls[-1] == ("video.jobs", {})
        assert listed == [
            {
                "job": job,
                "kind": "depth",
                "subject": SUBJECT,
                "lane": "gpu",
                "state": "running",
                "stage": "model",
                "share": 0.5,
                "own": False,
                "asker": "agent",
            },
            {
                "job": beats["job"],
                "kind": "beats",
                "subject": {"media": "m2"},
                "lane": "cpu",
                "state": "running",
                "stage": "model",
                "share": 0.5,
                "own": False,
                "asker": "cli",
            },
        ]
        await other.video_job_cancel(beats["job"])
        await until(lambda: fake.jobs[beats["job"]] == "cancelled")
    # What was told of the other job is not taken for this one's, and its end is not this one's.
    assert [one["job"] for one in mine] == [job, job]
    assert not waiting.done()
    await engine.video_job_cancel(job)
    with pytest.raises(EngineError) as cancelled:
        await asyncio.wait_for(waiting, SECONDS)
    assert cancelled.value.data is not None
    assert (cancelled.value.data["job"], cancelled.value.data["reason"]) == (job, "cancelled")
    assert len(fake.video_job_plans) == 2


async def test_a_job_of_a_kind_or_fields_that_the_protocol_does_not_name_is_refused(
    studio: tuple[Engine, Fake],
) -> None:
    engine, fake = studio
    with pytest.raises(EngineError) as unknown:
        await engine.video_job({"kind": "deinterlace", "media": "m1"})
    assert (unknown.value.code, unknown.value.data) == (
        -32602,
        {"reason": "job_kind", "kind": "deinterlace"},
    )
    with pytest.raises(EngineError) as extra:
        await engine.video_job({"kind": "beats", "media": "m1", "tempo": 120})
    assert extra.value.data == {"reason": "job_fields", "fields": ["tempo"]}
    with pytest.raises(EngineError) as short:
        await engine.video_job({"kind": "stems", "media": "m2", "process": "voice"})
    assert short.value.data == {"reason": "job_fields", "fields": ["layout", "rate"]}
    with pytest.raises(EngineError) as series:
        await engine.video_series({"kind": "upscale", "media": "m1"})
    assert series.value.data == {"reason": "job_kind", "kind": "upscale"}
    # At a revision that the project is no longer at, it is refused as a transaction is.
    revision = fake.revision
    with pytest.raises(EngineError) as stale:
        await engine.video_job({"kind": "beats", "media": "m2"}, revision=revision + 1)
    assert fake.video_calls[-1] == (
        "video.job",
        {"job": {"kind": "beats", "media": "m2"}, "revision": revision + 1},
    )
    assert stale.value.code == -32001
    assert stale.value.data is not None
    assert stale.value.data["reason"] == "stale_revision"
    assert fake.video_job_plans == {}
    assert list(engine._readers) == []  # pyright: ignore[reportPrivateUsage]


async def test_a_request_read_in_another_session_is_refused_before_it_is_sent(
    studio: tuple[Engine, Fake],
) -> None:
    engine, fake = studio
    other = engine.session + 1
    asked = len(fake.asked)
    calls: list[Callable[[], Awaitable[object]]] = [
        lambda: engine.video_job({"kind": "beats", "media": "m2"}, revision=0, session=other),
        lambda: engine.transcript_edit("m1", [], revision=0, session=other),
        lambda: engine.transcript_import("m1", SRT, revision=0, session=other),
        lambda: engine.timeline_text_edit("t1", [("c2", 0, 0)], revision=0, session=other),
        lambda: engine.subtitles_import("t1", SRT, revision=0, session=other),
        lambda: engine.scene_add_to_pool("m1", [100], revision=0, session=other),
        lambda: engine.people_assign("m1", [0], revision=0, session=other),
        lambda: engine.people_reset(revision=0, session=other),
        lambda: engine.match_dialogue("t1", ["c3"], {}, revision=0, session=other),
    ]
    for call in calls:
        with pytest.raises(EngineError) as stale:
            await call()
        assert stale.value.code == -32001
        assert stale.value.data == {"reason": "stale_revision", "session": engine.session}
    assert len(fake.asked) == asked
    assert list(engine._readers) == []  # pyright: ignore[reportPrivateUsage]


# The cache of AI


async def test_the_cache_of_ai_is_told_by_kind_and_cleared_by_kind_or_media(
    studio: tuple[Engine, Fake],
) -> None:
    engine, fake = studio
    jobs: list[dict[str, Any]] = [
        {"kind": "scene_cuts", "media": "m1", "frames": [0, 49]},
        {"kind": "depth", "target": GRADED, "frames": [0, 9]},
        {"kind": "stems", "media": "m2", "process": "voice", "rate": 48000, "layout": "mono"},
    ]
    for job in jobs:
        await asyncio.wait_for(engine.video_job(job), SECONDS)
    steps = len(fake.steps)
    cache = await engine.video_cache()
    assert fake.video_calls[-1] == ("video.cache", {})
    # A kilobyte an item in the fake: 50 frames, 10 frames and 25 blocks of sound.
    assert cache == {
        "bytes": 85 * 1024,
        "room": 64 << 30,
        "kinds": [
            {"kind": "scene", "bytes": 50 * 1024, "series": 1},
            {"kind": "depth", "bytes": 10 * 1024, "series": 1},
            {"kind": "stems", "bytes": 25 * 1024, "series": 1},
        ],
    }

    # What a job would make is told of each of its media, without running it.
    held = await engine.video_series({"kind": "scene_cuts", "media": "m1"})
    assert fake.video_calls[-1] == ("video.series", {"job": {"kind": "scene_cuts", "media": "m1"}})
    assert held == [{"media": "m1", "done": [[0, 49]]}]
    assert await engine.video_series({"kind": "depth", "target": GRADED}) == [
        {"media": "m1", "done": [[0, 9]]}
    ]
    assert await engine.video_series({"kind": "scene_cuts", "media": "m2"}) == [
        {"media": "m2", "done": []}
    ]
    # A kind that makes no series has none.
    assert await engine.video_series({"kind": "beats", "media": "m1"}) == []
    assert len(fake.video_job_plans) == 3

    assert await engine.video_cache_clear(kind="scene") == 50 * 1024
    assert fake.video_calls[-1] == ("video.cache.clear", {"kind": "scene"})
    assert await engine.video_cache_clear(media="m1") == 10 * 1024
    assert fake.video_calls[-1] == ("video.cache.clear", {"media": "m1"})
    assert [one["kind"] for one in (await engine.video_cache())["kinds"]] == ["stems"]
    assert await engine.video_cache_clear() == 25 * 1024
    assert fake.video_calls[-1] == ("video.cache.clear", {})
    assert (await engine.video_cache())["bytes"] == 0
    # Nothing of the project changes.
    assert len(fake.steps) == steps


# Transcripts


async def test_speaker_assignment_updates_words_and_reset_clears_them(
    studio: tuple[Engine, Fake],
) -> None:
    engine, _ = studio
    await transcribed(engine)
    finished = await engine.video_job({"kind": "speakers", "media": ["m1"]})
    (speaker,) = finished["result"]["speakers"]
    assert speaker["name"] == ""
    said = (await engine.media_transcript("m1"))["transcript"]
    assert said is not None
    assert {word["speaker"] for word in said["words"] if not word.get("silence")} == {speaker["id"]}
    cleared = await engine.video_job({"kind": "speakers", "reset": True})
    assert cleared["result"] == {"speakers": []}
    said = (await engine.media_transcript("m1"))["transcript"]
    assert said is not None
    assert all("speaker" not in word for word in said["words"])


async def test_a_transcript_is_read_edited_and_exported_as_text_and_as_subtitles(
    studio: tuple[Engine, Fake],
) -> None:
    engine, fake = studio
    fake.project["ai"] = {
        "speakers": [{"id": "sp-00000001", "name": "Ada"}],
        "speaker_detection": True,
    }
    # The project's Speaker Detection gives its words speakers.
    finished = await transcribed(engine)
    digest = finished["result"]["transcript"]
    assert fake.project["media"][0]["ai"]["transcript"] == {
        "digest": digest,
        "language": "en",
        "engine": QWEN3,
        "of": INTERVIEW,
        "speakers": True,
    }
    said = await engine.media_transcript("m1")
    assert fake.video_calls[-1] == ("media.transcript", {"media": "m1"})
    transcript = said["transcript"]
    assert transcript is not None
    assert said == {"media": "m1", "transcript": transcript, "digest": digest}
    assert (transcript["media"], transcript["engine"], transcript["sentences"]) == (
        INTERVIEW,
        QWEN3,
        [[0, 2]],
    )
    assert [
        (one["text"], one["start_us"], one["end_us"], one.get("speaker"))
        for one in transcript["words"]
    ] == [
        ("Hello", 0, 400_000, "sp-00000001"),
        ("world.", 500_000, 1_000_000, "sp-00000001"),
    ]

    # Exported as text, a line a sentence with its timecode and its speaker's name.
    assert await engine.transcript_export(media="m1") == "[00:00:00:00] Ada: Hello world.\n"
    assert fake.video_calls[-1] == ("transcript.export", {"media": "m1"})
    bare = await engine.transcript_export(media="m1", speakers=False, timecodes=False)
    assert fake.video_calls[-1][1] == {"media": "m1", "speakers": False, "timecodes": False}
    assert bare == "Hello world.\n"
    # As subtitles, with the breaking asked.
    srt = await engine.transcript_export(
        media="m1", format="srt", max_line=42, lines=2, gap_frames=1
    )
    assert fake.video_calls[-1][1] == {
        "media": "m1",
        "format": "srt",
        "max_line": 42,
        "lines": 2,
        "gap_frames": 1,
    }
    assert srt == "1\n00:00:00,000 --> 00:00:01,000\nHello world.\n"
    vtt = await engine.transcript_export(media="m1", format="vtt")
    assert vtt == "WEBVTT\n\n00:00:00.000 --> 00:00:01.000\nHello world.\n"

    # Edited as one step: a word's text, and a word struck out.
    steps = len(fake.steps)
    changes = [{"kind": "text", "word": 0, "text": "Hi"}, {"kind": "delete", "from": 1, "to": 2}]
    edited = await engine.transcript_edit("m1", changes, revision=fake.revision)
    assert fake.video_calls[-1] == (
        "transcript.edit",
        {"media": "m1", "changes": changes, "revision": edited["revision"] - 1},
    )
    assert edited["revision"] == fake.revision
    assert edited["digest"] != digest
    assert len(fake.steps) == steps + 1
    assert fake.project["media"][0]["ai"]["transcript"]["digest"] == edited["digest"]
    assert await engine.transcript_export(media="m1", timecodes=False) == "Ada: Hi\n"
    shown = await engine.transcript_export(media="m1", timecodes=False, deleted=True)
    assert shown == "Ada: Hi world.\n"

    # A change out of the words is refused, and changes nothing.
    with pytest.raises(EngineError) as out:
        await engine.transcript_edit("m1", [{"kind": "delete", "from": 1, "to": 9}])
    assert (out.value.code, out.value.data) == (
        -32602,
        {"reason": "out_of_range", "what": "transcript"},
    )
    assert len(fake.steps) == steps + 1
    # A transcript of another file than the media's now is stale.
    fake.project["media"][0]["identity"]["digest"] = "c" * 64
    assert (await engine.media_transcript("m1")).get("stale") is True


async def test_media_without_a_transcript_has_none_to_read_or_export(
    studio: tuple[Engine, Fake],
) -> None:
    engine, _ = studio
    assert await engine.media_transcript("m2") == {"media": "m2", "transcript": None}
    with pytest.raises(EngineError) as none:
        await engine.transcript_export(media="m2")
    assert (none.value.code, none.value.data) == (
        -32602,
        {"reason": "no_transcript", "media": "m2"},
    )
    with pytest.raises(EngineError) as missing:
        await engine.media_transcript("m9")
    assert missing.value.data == {"reason": "missing", "media": "m9"}
    with pytest.raises(ValueError, match="one of the two"):
        await engine.transcript_export()
    with pytest.raises(ValueError, match="one of the two"):
        await engine.transcript_export(media="m1", timeline="t1")
    with pytest.raises(ValueError, match="tracks of a timeline"):
        await engine.transcript_export(media="m1", tracks=["A1"])


async def test_a_transcript_is_imported_from_subtitles_and_refused_past_the_media(
    studio: tuple[Engine, Fake],
) -> None:
    engine, fake = studio
    steps = len(fake.steps)
    imported = await engine.transcript_import("m1", SRT, name="talk.zh.srt")
    assert fake.video_calls[-1] == (
        "transcript.import",
        {"media": "m1", "text": SRT, "name": "talk.zh.srt"},
    )
    assert imported["revision"] == fake.revision
    assert len(fake.steps) == steps + 1
    # Its language is the one that the name of the file says, and it was made of subtitles.
    assert fake.project["media"][0]["ai"]["transcript"] == {
        "digest": imported["digest"],
        "language": "zh",
        "engine": "srt",
        "of": INTERVIEW,
    }
    transcript = (await engine.media_transcript("m1"))["transcript"]
    assert transcript is not None
    # Each subtitle's time is spread over its words by their characters, Chinese by the
    # character; a pause of a second between them is a silence, and each is a sentence.
    words = transcript["words"]
    assert [(one["text"], one["start_us"], one["end_us"]) for one in words] == [
        ("Hello", 0, 500_000),
        ("there", 500_000, 1_000_000),
        ("", 1_000_000, 2_000_000),
        ("你", 2_000_000, 2_500_000),
        ("好", 2_500_000, 3_000_000),
    ]
    assert [one.get("silence", False) for one in words] == [False, False, True, False, False]
    assert [one.get("joined", False) for one in words] == [False, False, False, False, True]
    assert transcript["sentences"] == [[0, 2], [3, 5]]
    text = await engine.transcript_export(media="m1")
    assert text == "[00:00:00:00] Hello there\n[00:00:02:00] 你好\n"

    # A file whose times run past the media, or one of no subtitle, is refused.
    late = "1\n00:00:20,000 --> 00:00:21,000\nLate\n"
    for refused, reason in (
        (late, {"reason": "out_of_range", "what": "srt"}),
        ("no subtitle here", {"reason": "srt"}),
    ):
        with pytest.raises(EngineError) as past:
            await engine.transcript_import("m1", refused, revision=fake.revision)
        assert (past.value.code, past.value.data) == (
            -32602,
            reason,
        )
    assert fake.video_calls[-1][1] == {
        "media": "m1",
        "text": "no subtitle here",
        "revision": fake.revision,
    }
    assert len(fake.steps) == steps + 1


# Text-based editing


async def test_the_words_that_a_timeline_plays_are_told_in_its_frames(
    studio: tuple[Engine, Fake],
) -> None:
    engine, fake = studio
    await transcribed(engine)
    said = await engine.timeline_transcript("t1")
    assert fake.video_calls[-1] == ("timeline.transcript", {"timeline": "t1"})
    # Of the sound of the interview on A1 at 25 frames a second; the music has no transcript.
    assert said == {
        "revision": fake.revision,
        "words": [
            {
                "clip": "c2",
                "track": "A1",
                "media": "m1",
                "word": 0,
                "from": 0,
                "to": 10,
                "text": "Hello",
            },
            {
                "clip": "c2",
                "track": "A1",
                "media": "m1",
                "word": 1,
                "from": 12,
                "to": 25,
                "text": "world.",
            },
        ],
        "pending": ["c3"],
    }
    part = await engine.timeline_transcript("t1", tracks=["A1"], frames=(5, 30))
    assert fake.video_calls[-1] == (
        "timeline.transcript",
        {"timeline": "t1", "tracks": ["A1"], "from": 5, "to": 30},
    )
    assert [(one["word"], one["text"]) for one in part["words"]] == [(1, "world.")]
    assert part["pending"] == []
    # Exported as the timeline plays them, by its timecodes.
    assert await engine.transcript_export(timeline="t1") == "[00:00:00:00] Hello world.\n"
    assert fake.video_calls[-1] == ("transcript.export", {"timeline": "t1"})
    assert await engine.transcript_export(timeline="t1", tracks=["A2"]) == ""
    assert fake.video_calls[-1][1] == {"timeline": "t1", "tracks": ["A2"]}


async def test_words_cut_out_of_a_timeline_close_it_over_where_they_were_as_one_step(
    studio: tuple[Engine, Fake],
) -> None:
    engine, fake = studio
    await transcribed(engine)
    steps = len(fake.steps)
    revision = fake.revision
    cut = await engine.timeline_text_edit("t1", [("c2", 1, 1)], revision=revision)
    assert fake.video_calls[-1] == (
        "timeline.text_edit",
        {
            "timeline": "t1",
            "words": [{"clip": "c2", "first": 1, "last": 1}],
            "action": "delete",
            "revision": revision,
        },
    )
    # The frames of "world.", 12 to 25, rippled out of every track that is not locked.
    assert cut == {"revision": fake.revision, "removed": 13}
    assert len(fake.steps) == steps + 1
    tracks = fake.project["timelines"][0]["tracks"]
    assert [[(one["start"], one["length"]) for one in track["clips"]] for track in tracks] == [
        [(0, 12), (12, 225)],
        [(0, 12), (12, 225)],
        [(0, 12), (12, 225)],
    ]
    # Words that a clip does not play are refused, and nothing is cut.
    with pytest.raises(EngineError) as none:
        await engine.timeline_text_edit("t1", [("c3", 0, 0)], tracks=["A2"])
    assert (none.value.code, none.value.data) == (-32602, {"reason": "words"})
    assert fake.video_calls[-1][1]["tracks"] == ["A2"]
    assert len(fake.steps) == steps + 1


# Subtitles


async def test_subtitles_are_imported_into_a_new_track_and_exported_as_srt_or_webvtt(
    studio: tuple[Engine, Fake],
) -> None:
    engine, fake = studio
    webvtt = (
        "WEBVTT\n\n00:00.000 --> 00:01.000\nHello there\n\n00:00.800 --> 00:02.000\n<b>Again</b>\n"
    )
    imported = await engine.subtitles_import("t1", webvtt, name="talk.en.vtt")
    assert fake.video_calls[-1] == (
        "subtitles.import",
        {"timeline": "t1", "text": webvtt, "name": "talk.en.vtt"},
    )
    assert imported == {"revision": fake.revision, "track": "S1", "cues": 2}
    track = fake.project["timelines"][0]["tracks"][-1]
    assert (track["id"], track["kind"], track["language"], track["enabled"]) == (
        "S1",
        "subtitle",
        "en",
        True,
    )
    # Their tags taken away, their times made frames, and the first cut where the next begins.
    assert [(one["start"], one["length"], one["text"]) for one in track["cues"]] == [
        (0, 20, "Hello there"),
        (20, 30, "Again"),
    ]

    srt = await engine.subtitles_export("t1", "S1")
    assert fake.video_calls[-1] == (
        "subtitles.export",
        {"timeline": "t1", "track": "S1", "format": "srt"},
    )
    assert srt == (
        "1\n00:00:00,000 --> 00:00:00,800\nHello there\n\n2\n00:00:00,800 --> 00:00:02,000\nAgain\n"
    )
    vtt = await engine.subtitles_export("t1", "S1", "vtt")
    assert vtt == (
        "WEBVTT\n\n00:00:00.000 --> 00:00:00.800\nHello there\n\n"
        "00:00:00.800 --> 00:00:02.000\nAgain\n"
    )

    # Read into the track named, in place of its subtitles.
    once = "1\n00:00:01,000 --> 00:00:02,000\nOnce\n"
    again = await engine.subtitles_import("t1", once, track="S1", revision=fake.revision)
    assert again == {"revision": fake.revision, "track": "S1", "cues": 1}
    cues = fake.project["timelines"][0]["tracks"][-1]["cues"]
    assert [(one["start"], one["length"], one["text"]) for one in cues] == [(25, 25, "Once")]
    # A track of sound has no subtitles, and a text of none is refused.
    with pytest.raises(EngineError) as plain:
        await engine.subtitles_export("t1", "A1")
    assert (plain.value.code, plain.value.data) == (
        -32602,
        {"reason": "subtitle_track", "track": "A1"},
    )
    with pytest.raises(EngineError) as unread:
        await engine.subtitles_import("t1", "no subtitles here")
    assert (unread.value.code, unread.value.data) == (-32602, {"reason": "srt"})


# Scene cuts


async def test_the_probabilities_of_cuts_are_read_and_the_shots_added_to_the_pool(
    studio: tuple[Engine, Fake],
) -> None:
    engine, fake = studio
    scenes = {"kind": "scene_cuts", "media": "m1", "frames": [0, 9]}
    await asyncio.wait_for(engine.video_job(scenes), SECONDS)
    said = await engine.scene_probabilities("m1")
    assert fake.video_calls[-1] == ("scene.probabilities", {"media": "m1"})
    assert (said["media"], said["method"], said["from"], said["done"]) == (
        "m1",
        "classic",
        0,
        [[0, 9]],
    )
    # A cut in the middle of the ten frames analysed.
    assert probabilities_of(said) == pytest.approx([0.0] * 5 + [0.9] + [0.0] * 4)
    part = await engine.scene_probabilities("m1", frames=(4, 7))
    assert fake.video_calls[-1] == ("scene.probabilities", {"media": "m1", "from": 4, "to": 7})
    assert part["from"] == 4
    assert part["done"] == [[4, 6]]
    assert probabilities_of(part) == pytest.approx([0.0, 0.9, 0.0])

    steps = len(fake.steps)
    revision = fake.revision
    added = await engine.scene_add_to_pool("m1", [100], bin="b1", revision=revision)
    assert fake.video_calls[-1] == (
        "scene.add_to_pool",
        {"media": "m1", "cuts": [100], "bin": "b1", "revision": revision},
    )
    assert added["revision"] == fake.revision
    assert len(fake.steps) == steps + 1
    # A media of each shot, of the same file, its marks the shot's.
    shots = [one for one in fake.project["media"] if one["id"] in added["added"]]
    assert [one["id"] for one in shots] == added["added"]
    assert [(one["name"], one["mark_in"], one["mark_out"], one["bin"]) for one in shots] == [
        ("Interview 1", {"ticks": 0, "scale": 25}, {"ticks": 100, "scale": 25}, "b1"),
        ("Interview 2", {"ticks": 100, "scale": 25}, {"ticks": 250, "scale": 25}, "b1"),
    ]
    assert {one["identity"]["digest"] for one in shots} == {INTERVIEW}
    with pytest.raises(EngineError) as outside:
        await engine.scene_add_to_pool("m1", [300])
    assert (outside.value.code, outside.value.data) == (
        -32602,
        {"reason": "out_of_range", "what": "cuts"},
    )
    assert len(fake.steps) == steps + 1


# People


async def test_people_are_found_named_untagged_and_reset(studio: tuple[Engine, Fake]) -> None:
    engine, fake = studio
    await asyncio.wait_for(engine.video_job({"kind": "people", "media": ["m1"]}), SECONDS)
    listed = await engine.people_list()
    assert fake.video_calls[-1] == ("people.list", {})
    (found,) = listed["people"]
    first = found["id"]
    assert first.startswith("pe-")
    assert len(first) == 11
    assert {key: value for key, value in found.items() if key != "id"} == {
        "name": "",
        "role": "",
        "media": ["m1"],
        "tracks": 1,
        "sample": {"media": "m1", "frame": 0, "rect": [0.4, 0.2, 0.2, 0.3]},
        "faces": [
            {"media": "m1", "track": 0, "frame": 0, "rect": [0.4, 0.2, 0.2, 0.3], "manual": False}
        ],
    }
    assert listed["unassigned"] == 0
    # Analysed again, its faces are of the people that they were of.
    await asyncio.wait_for(engine.video_job({"kind": "people", "media": ["m1"]}), SECONDS)
    assert [one["id"] for one in (await engine.people_list())["people"]] == [first]

    # Given to a new person, by hand, as one step: the media names the person, who is named.
    steps = len(fake.steps)
    revision = fake.revision
    assigned = await engine.people_assign("m1", [0], new="Ada", revision=revision)
    assert fake.video_calls[-1] == (
        "people.assign",
        {"media": "m1", "tracks": [0], "person": {"new": {"name": "Ada"}}, "revision": revision},
    )
    ada = assigned["person"]
    assert ada is not None
    assert ada != first
    assert assigned["revision"] == fake.revision
    assert len(fake.steps) == steps + 1
    assert fake.project["media"][0]["ai"]["people"] == [ada]
    people = (await engine.people_list())["people"]
    assert [(one["id"], one["name"], one["tracks"]) for one in people] == [
        (first, "", 0),
        (ada, "Ada", 1),
    ]

    # Untagged, its faces are of no one, and the media names nobody.
    untagged = await engine.people_assign("m1", [0])
    assert fake.video_calls[-1][1] == {"media": "m1", "tracks": [0], "person": None}
    assert untagged["person"] is None
    assert (await engine.people_list())["unassigned"] == 1
    assert "ai" not in fake.project["media"][0]
    back = await engine.people_assign("m1", [0], ada)
    assert back["person"] == ada
    with pytest.raises(ValueError, match="not both"):
        await engine.people_assign("m1", [0], ada, new="Bea")
    with pytest.raises(EngineError) as nobody:
        await engine.people_assign("m1", [0], "pe-00000000")
    assert nobody.value.data == {"reason": "person"}
    with pytest.raises(EngineError) as faceless:
        await engine.people_assign("m2", [0], ada)
    assert faceless.value.data == {"reason": "media"}

    # Reset Face Database forgets every face and every person.
    steps = len(fake.steps)
    reset = await engine.people_reset(revision=fake.revision)
    assert fake.video_calls[-1] == ("people.reset", {"revision": reset - 1})
    assert reset == fake.revision
    assert len(fake.steps) == steps + 1
    assert await engine.people_list() == {"people": [], "unassigned": 0, "others": []}
    assert "ai" not in fake.project["media"][0]
    assert "ai" not in fake.project


# Smart bins and beats


async def test_smart_bins_and_automatic_collections_hold_the_media_of_their_rules(
    studio: tuple[Engine, Fake],
) -> None:
    engine, fake = studio
    spoken = {"category": "dialogue", "labels": ["Speech"], "model": "yamnet/1"}
    played = {"category": "music", "labels": ["Music", "Guitar"], "model": "yamnet/1"}
    fake.project["media"][0]["ai"] = {"people": ["pe-00000001"], "sound": spoken}
    fake.project["media"][1]["ai"] = {"sound": played}
    music_or_interviews = [
        {"field": "sound_category", "test": "is", "value": "music"},
        {"field": "name", "test": "starts_with", "value": "inter"},
    ]
    fake.project["ai"] = {
        "people": [{"id": "pe-00000001", "name": "Ada"}, {"id": "pe-00000002"}],
        "smart_bins": [
            {
                "id": "f1",
                "name": "Ada",
                "rules": [{"field": "people", "test": "is", "value": "ada"}],
            },
            {"id": "f2", "name": "Either", "all": False, "rules": music_or_interviews},
        ],
        "auto_bins": {"people": True, "sound": True},
    }
    members = await engine.smart_bins_members()
    assert fake.video_calls[-1] == ("smart_bins.members", {})
    assert members == {
        "bins": [{"id": "f1", "media": ["m1"]}, {"id": "f2", "media": ["m1", "m2"]}],
        # One of each named person, of each category of sound held and of each label held.
        "auto": [
            {"id": "people:pe-00000001", "name": "Ada", "media": ["m1"]},
            {"id": "sound:dialogue", "name": "Dialogue", "media": ["m1"]},
            {"id": "sound:music", "name": "Music", "media": ["m2"]},
            {"id": "sound_label:Speech", "name": "Speech", "media": ["m1"]},
            {"id": "sound_label:Music", "name": "Music", "media": ["m2"]},
            {"id": "sound_label:Guitar", "name": "Guitar", "media": ["m2"]},
        ],
    }
    # Automatic Smart Bins turned off make no collection.
    del fake.project["ai"]["auto_bins"]
    assert (await engine.smart_bins_members())["auto"] == []


async def test_the_beats_of_media_are_read_as_the_job_found_them(
    studio: tuple[Engine, Fake],
) -> None:
    engine, fake = studio
    finished = await asyncio.wait_for(engine.video_job({"kind": "beats", "media": "m2"}), SECONDS)
    assert finished["result"] == {"bpm": 120.0, "meter": 4, "beats": 4}
    assert fake.project["media"][1]["ai"]["beats"]["bpm"] == 120.0
    beats = await engine.media_beats("m2")
    assert fake.video_calls[-1] == ("media.beats", {"media": "m2"})
    assert beats == {
        "beats_us": [0, 500_000, 1_000_000, 1_500_000],
        "downbeats": [0],
        "bpm": 120.0,
        "meter": 4,
    }
    with pytest.raises(EngineError) as none:
        await engine.media_beats("m1")
    assert (none.value.code, none.value.data) == (-32602, {"reason": "no_beats", "media": "m1"})


# Measures of noise, faces and dialogue


async def test_the_noise_the_faces_and_the_dialogue_of_a_clip_are_measured(
    studio: tuple[Engine, Fake],
) -> None:
    engine, fake = studio
    steps = len(fake.steps)
    noise = await engine.nr_analyze("t1", "c1", 12)
    assert fake.video_calls[-1] == (
        "video.nr_analyze",
        {"timeline": "t1", "clip": "c1", "frame": 12},
    )
    # A patch is in shares of the picture: the fake's flattest is 64 pixels square at its corner.
    corner = [0.0, 0.0, 64 / 1920, 64 / 1080]
    assert noise == {"luma": 12.0, "chroma": 6.0, "patch": corner}
    patched = await engine.nr_analyze("t1", "c1", 12, patch=[0.25, 0.5, 0.1, 0.1])
    assert fake.video_calls[-1][1]["patch"] == [0.25, 0.5, 0.1, 0.1]
    assert patched["patch"] == [0.25, 0.5, 0.1, 0.1]

    faces = await engine.face_detect("t1", "c1", 30)
    assert fake.video_calls[-1] == ("face.detect", {"timeline": "t1", "clip": "c1", "frame": 30})
    assert faces == [{"rect": [0.4, 0.2, 0.2, 0.3], "score": 0.9}]
    fake.frame_faces = []
    assert await engine.face_detect("t1", "c1", 30) == []
    with pytest.raises(EngineError) as missing:
        await engine.face_detect("t1", "c9", 0)
    assert (missing.value.code, missing.value.data) == (
        -32602,
        {"reason": "missing", "clip": "c9"},
    )

    profile = await engine.dialogue_profile("t1", "c2")
    assert fake.video_calls[-1] == ("sound.dialogue_profile", {"timeline": "t1", "clip": "c2"})
    assert profile == {"loudness": -23.0, "spectrum": [-40.0] * 31, "rt60": 0.4, "model": "dsp/1"}
    # Nothing of the project changes until a match is applied.
    assert len(fake.steps) == steps


async def test_dialogue_matched_to_a_profile_is_one_step_answered_as_a_transaction(
    studio: tuple[Engine, Fake],
) -> None:
    engine, fake = studio
    profile = await engine.dialogue_profile("t1", "c2")
    steps = len(fake.steps)
    revision = fake.revision
    matched = await engine.match_dialogue("t1", ["c3"], profile, revision=revision)
    assert fake.video_calls[-1] == (
        "sound.match_dialogue",
        {"timeline": "t1", "clips": ["c3"], "profile": profile, "revision": revision},
    )
    assert matched.revision == fake.revision
    assert matched.done == [{"op": "set_clip", "timeline": "t1", "id": "c3", "gain_db": 0.0}]
    assert matched.next_id == fake.project["next_id"]
    assert len(fake.steps) == steps + 1
    with pytest.raises(EngineError) as unmatched:
        await engine.match_dialogue("t1", [], profile)
    assert (unmatched.value.code, unmatched.value.data) == (-32602, {"reason": "clips"})
    assert len(fake.steps) == steps + 1


# What the protocol does not say


async def test_an_answer_that_the_protocol_does_not_say_is_refused_as_unexpected(
    studio: tuple[Engine, Fake],
) -> None:
    engine, fake = studio
    # What the fake must hold for each call to be answered: a transcript, faces and beats.
    await transcribed(engine)
    for job in ({"kind": "people", "media": ["m1"]}, {"kind": "beats", "media": "m1"}):
        await asyncio.wait_for(engine.video_job(job), SECONDS)
    # Declared, as an empty list or object of them is of no type that pyright can tell.
    jobs: dict[str, Any] = {
        "job": "vj1",
        "kind": "depth",
        "subject": {},
        "stage": "model",
        "lane": "tpu",
        "state": "running",
        "share": 0.5,
        "own": False,
    }
    word = {"clip": "c2", "track": "A1", "media": "m1", "word": 0, "to": 1, "text": "a"}
    person: dict[str, Any] = {"id": "pe-1", "name": "", "role": "", "media": [], "tracks": 0}
    probabilities: dict[str, Any] = {
        "media": "m1",
        "method": "classic",
        "from": 0,
        "values": "AAA=",
        "done": [],
    }
    loud: dict[str, Any] = {"loudness": "-23", "spectrum": [], "rt60": None, "model": "dsp/1"}
    cases: list[tuple[str, dict[str, Any], Callable[[], Awaitable[object]]]] = [
        ("video.job", {}, lambda: engine.video_job({"kind": "super_scale", "media": "m1"})),
        ("video.jobs", {"jobs": [jobs]}, lambda: engine.video_jobs()),
        ("video.cache", {"bytes": 1.5, "room": 1, "kinds": []}, lambda: engine.video_cache()),
        ("video.cache.clear", {}, lambda: engine.video_cache_clear()),
        (
            "video.series",
            {"series": [{"media": "m1", "done": [[0]]}]},
            lambda: engine.video_series({"kind": "depth", "target": GRADED}),
        ),
        (
            "media.transcript",
            {"media": "m1", "transcript": {"words": [{"text": "a"}]}},
            lambda: engine.media_transcript("m1"),
        ),
        (
            "transcript.edit",
            {"revision": 1, "digest": "AB" * 32},
            lambda: engine.transcript_edit("m1", []),
        ),
        ("transcript.export", {"text": None}, lambda: engine.transcript_export(media="m1")),
        ("transcript.import", {"revision": 1}, lambda: engine.transcript_import("m1", SRT)),
        (
            "timeline.transcript",
            {"revision": 1, "words": [word], "pending": []},
            lambda: engine.timeline_transcript("t1"),
        ),
        (
            "timeline.text_edit",
            {"revision": 1, "removed": "13"},
            lambda: engine.timeline_text_edit("t1", []),
        ),
        # Read before it is exported: the track that it makes is the one exported.
        (
            "subtitles.import",
            {"revision": 1, "track": "S1"},
            lambda: engine.subtitles_import("t1", SRT),
        ),
        ("subtitles.export", {}, lambda: engine.subtitles_export("t1", "S1")),
        ("scene.probabilities", probabilities, lambda: engine.scene_probabilities("m1")),
        (
            "scene.add_to_pool",
            {"revision": 1, "added": [1]},
            lambda: engine.scene_add_to_pool("m1", []),
        ),
        (
            "people.list",
            {
                "people": [
                    {
                        **person,
                        "faces": [],
                        "sample": {"media": "m1", "frame": 0, "rect": [0, 0, 1]},
                    }
                ],
                "unassigned": 0,
                "others": [],
            },
            lambda: engine.people_list(),
        ),
        ("people.assign", {"revision": 1, "person": 7}, lambda: engine.people_assign("m1", [0])),
        ("people.reset", {}, lambda: engine.people_reset()),
        (
            "smart_bins.members",
            {"bins": [{"id": "f1"}], "auto": []},
            lambda: engine.smart_bins_members(),
        ),
        (
            "media.beats",
            {"beats_us": [0.5], "downbeats": [], "bpm": 120, "meter": 4},
            lambda: engine.media_beats("m1"),
        ),
        (
            "video.nr_analyze",
            {"luma": 1, "chroma": 1, "patch": [0, 0]},
            lambda: engine.nr_analyze("t1", "c1", 0),
        ),
        (
            "face.detect",
            {"faces": [{"rect": [0, 0, 1, 1]}]},
            lambda: engine.face_detect("t1", "c1", 0),
        ),
        (
            "sound.dialogue_profile",
            {"profile": loud},
            lambda: engine.dialogue_profile("t1", "c2"),
        ),
        (
            "sound.match_dialogue",
            {"revision": 1},
            lambda: engine.match_dialogue("t1", ["c3"], {}),
        ),
    ]
    wrong: list[str] = []
    for method, said, call in cases:
        fake.results[method] = said
        try:
            await call()
        except EngineError as odd:
            if odd.code != UNEXPECTED:
                wrong.append(f"{method}: {odd.code}")
        else:
            wrong.append(f"{method}: taken")
        del fake.results[method]
    assert wrong == []
