"""Syncing media as the agent asks it (``video_sync``): a multicam clip by timecode at once and by
sound as a job that it waits on with progress, clips of a timeline aligned, recordings synced
with their pictures, what could not be synced told with why, and a wait given up on cancels the
job so that nothing is made."""

import asyncio
from collections.abc import AsyncIterator
from pathlib import Path
from typing import Any

import pytest

from columbina.kernel import Context
from columbina.tools import ToolRun
from columbina.video import VIDEO_PROGRESS, VIDEOS, RenderProgress, syncing
from support.desk import Desk
from support.fake_engine import Fake, served
from support.studio import clip_of, timeline_of, track_of
from support.studio_tools import desk_of, result

pytestmark = pytest.mark.usefixtures("studio_here")


@pytest.fixture
async def studio(ctx: Context, tmp_path: Path) -> AsyncIterator[tuple[Desk, Fake]]:
    """A project of two cameras (``m1``, ``m2``) and a recorder (``m3``), with a clip of each
    camera on a track of its own of ``t2``."""
    desk = await desk_of(ctx, tmp_path)
    async with served(desk.work / ".columbina" / "studio") as fake:
        fake.project["media"] = [
            {"id": "m1", "name": "A001.mov", "path": "/shoot/A001.mov", "facts": {}},
            {"id": "m2", "name": "B001.mov", "path": "/shoot/B001.mov", "facts": {}},
            {"id": "m3", "name": "ZOOM0001.wav", "path": "/shoot/ZOOM0001.wav", "facts": {}},
        ]
        fake.project["timelines"] = [
            timeline_of(),
            {
                **timeline_of(
                    track_of("V1", [clip_of("c1", 0, 50, media="m1")], kind="video"),
                    track_of("V2", [clip_of("c2", 10, 50, media="m2")], kind="video"),
                ),
                "id": "t2",
            },
        ]
        yield desk, fake


async def test_a_multicam_clip_by_timecode_is_made_at_once_and_what_was_not_synced_is_told(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    fake.sync_unsynced = [{"media": "m3", "reason": "no_timecode"}]
    told = result(
        await desk.call(
            "video_sync",
            action="multicam",
            media=["m1", "m2", "m3"],
            name="Interview",
            angle_names="name",
            same_camera=["reel"],
        )
    )
    assert fake.syncs[-1] == (
        "multicam.create",
        {
            "media": ["m1", "m2", "m3"],
            "sync": "timecode",
            "name": "Interview",
            "angle_names": "name",
            "same_camera": {"reel": True, "camera": False, "folder": False},
        },
    )
    made = fake.project["timelines"][-1]
    assert told["timeline"] == made["id"]
    assert made["multicam"]["sync"] == "timecode"
    assert told["unsynced"] == [
        {"media": "m3", "reason": "no_timecode", "why": "it has no timecode"}
    ]
    assert "sync-1" not in fake.jobs


async def test_a_multicam_clip_by_sound_is_waited_on_with_progress(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    progress: list[RenderProgress] = []
    desk.ctx.on(VIDEO_PROGRESS, progress.append)
    told = result(await desk.call("video_sync", action="multicam", media=["m1", "m2"], by="sound"))
    assert fake.syncs[-1][1]["sync"] == "sound"
    job = f"sync-{len(fake.syncs)}"
    assert fake.jobs[job] == "done"
    assert told["timeline"] == fake.project["timelines"][-1]["id"]
    assert [one["media"] for one in told["alignments"]] == ["m1", "m2"]
    # One file of two read, and no pair of one matched: one part of three.
    assert [(one.progress.frame, one.progress.frames) for one in progress] == [(1, 3)]
    assert progress[0].progress.job == job


async def test_clips_of_a_timeline_are_aligned_by_waveform_onto_the_first(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    told = result(
        await desk.call(
            "video_sync", action="align", timeline="t2", clips=["c1", "c2"], by="waveform"
        )
    )
    assert fake.syncs[-1] == (
        "timeline.auto_align",
        {"timeline": "t2", "clips": ["c1", "c2"], "by": "waveform"},
    )
    assert told["reference"] == "c1"
    assert told["aligned"] == [{"clip": "c2", "delta": 0, "confidence": 1.0}]
    assert told["unsynced"] == []


async def test_recordings_are_synced_with_their_pictures_and_what_was_not_is_told(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    fake.sync_unsynced = [{"media": "m2", "reason": "no_match"}]
    told = result(
        await desk.call("video_sync", action="audio", media=["m1", "m2", "m3"], audio="replace")
    )
    assert fake.syncs[-1] == (
        "media.auto_sync_audio",
        {"media": ["m1", "m2", "m3"], "by": "timecode", "audio": "replace"},
    )
    synced: list[dict[str, Any]] = told["synced"]
    assert [(one["media"], one["audio"]) for one in synced] == [("m1", "m3")]
    assert synced[0]["timeline"] == fake.project["timelines"][-1]["id"]
    assert told["unsynced"] == [
        {"media": "m2", "reason": "no_match", "why": "no recording overlaps it"}
    ]


async def test_a_wait_given_up_on_cancels_the_sync_and_nothing_is_made(
    studio: tuple[Desk, Fake], ctx: Context
) -> None:
    desk, fake = studio
    fake.sync_hold = True
    timelines = len(fake.project["timelines"])
    editor = await ctx.use(VIDEOS).editor(ToolRun("inspect", desk.work, desk.session), "video_sync")
    heard: list[dict[str, Any]] = []
    task = asyncio.create_task(
        syncing.run(editor.engine, "multicam", media=["m1", "m2"], by="sound", told=heard.append)
    )
    for _ in range(500):
        if heard:
            break
        await asyncio.sleep(0.01)
    assert heard[0]["state"] == "running"
    job = str(heard[0]["job"])
    task.cancel()
    with pytest.raises(asyncio.CancelledError):
        await task
    assert fake.jobs[job] == "cancelled"
    assert len(fake.project["timelines"]) == timelines


async def test_what_does_not_go_together_is_refused_before_anything_is_sent(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    cases: list[tuple[dict[str, Any], str]] = [
        ({"action": "multicam"}, "multicam takes media"),
        ({"action": "multicam", "media": ["m1"], "clips": ["c1"]}, "takes media alone"),
        ({"action": "align", "timeline": "t2", "clips": ["c1"]}, "two clips or more"),
        ({"action": "align", "timeline": "t2", "clips": ["c1", "c2"], "by": "in"}, "not by marks"),
        ({"action": "audio", "media": ["m1"]}, "two media or more"),
        ({"action": "audio", "media": ["m1", "m3"], "name": "x"}, "takes no name"),
    ]
    for asked, why in cases:
        refused = await desk.call("video_sync", **asked)
        assert refused.error is not None, asked
        assert refused.error.code == "VIDEO_SYNC", (asked, refused.text)
        assert why in refused.text, (asked, refused.text)
    assert fake.syncs == []
