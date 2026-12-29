"""Camera raw as the agent reads and sets it: the state of each file's plugin, the settings of a
clip, of its media and of the project's default of a plugin, and what is in force."""

from collections.abc import AsyncIterator
from pathlib import Path
from typing import Any, cast

import pytest

from clavilux.kernel import Context
from support.desk import Desk
from support.fake_engine import Fake, served
from support.studio import clip_of, timeline_of, track_of
from support.studio_tools import desk_of, result

pytestmark = pytest.mark.usefixtures("studio_here")

PLUGIN = {"id": "blackmagic-raw", "name": "Blackmagic RAW"}


@pytest.fixture
async def studio(ctx: Context, tmp_path: Path) -> AsyncIterator[tuple[Desk, Fake]]:
    """A project of two raw media (``m1`` read, ``m2`` whose plugin is not installed) and a
    media that is not raw (``m3``), with a clip of each on ``t2``."""
    desk = await desk_of(ctx, tmp_path)
    async with served(desk.work / ".clavilux" / "studio") as fake:
        fake.project["media"] = [
            {"id": "m1", "name": "A001_C001.braw", "path": "/raw/A001_C001.braw", "facts": {}},
            {"id": "m2", "name": "A001_C002.braw", "path": "/raw/A001_C002.braw", "facts": {}},
            {"id": "m3", "name": "interview.mov", "path": "/raw/interview.mov", "facts": {}},
        ]
        clips = [
            clip_of("c1", 0, 50, media="m1"),
            clip_of("c2", 50, 50, media="m2"),
            clip_of("c3", 100, 50, media="m3"),
        ]
        fake.project["timelines"] = [
            timeline_of(),
            {**timeline_of(track_of("V1", clips, kind="video")), "id": "t2"},
        ]
        fake.raw_media = [
            {"id": "m1", "state": "available", "plugin": PLUGIN},
            {
                "id": "m2",
                "state": "needs_plugin",
                "plugin": PLUGIN,
                "format": "Blackmagic RAW",
                "message": "the plugin Blackmagic RAW (blackmagic-raw) is not installed",
            },
        ]
        yield desk, fake


def _clip(fake: Fake, id: str) -> dict[str, Any]:
    clips: list[dict[str, Any]] = fake.project["timelines"][1]["tracks"][0]["clips"]
    return next(one for one in clips if one["id"] == id)


async def test_the_status_tells_each_raw_media_as_its_plugin_is_now(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    told = result(await desk.call("video_camera_raw", action="status"))
    assert told == {"media": fake.raw_media}
    assert fake.looked[-1] == ("raw.status", {})
    result(await desk.call("video_camera_raw", action="status", probe=True))
    assert fake.looked[-1] == ("raw.status", {"probe": True})


async def test_the_settings_of_a_clip_say_where_each_in_force_was_set(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    _clip(fake, "c1")["raw"] = {"exposure": 0.5}
    fake.project["media"][0]["raw"] = {"exposure": 1.0, "tint": 2.0}
    fake.project["raw"] = {"blackmagic-raw": {"iso": 400.0}}
    told = result(await desk.call("video_camera_raw", action="get", clip="c1"))
    assert (told["media"], told["clip"], told["raw"], told["source"]) == (
        "m1",
        "c1",
        True,
        "blackmagic-raw",
    )
    assert told["settings"]["in_force"] == {"exposure": 0.5, "tint": 2.0, "iso": 400.0}
    assert told["settings"]["levels"] == {"exposure": "clip", "tint": "media", "iso": "project"}
    # Media that no plugin reads is not camera raw.
    plain = result(await desk.call("video_camera_raw", action="get", media="m3"))
    assert (plain["raw"], plain["source"], plain["said"]) == (False, None, None)


async def test_a_setting_of_a_clip_is_merged_into_what_the_clip_sets_in_one_step(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    _clip(fake, "c1")["raw"] = {"exposure": 0.5, "tint": 3.0}
    steps = len(fake.steps)
    told = result(
        await desk.call("video_camera_raw", action="set", clip="c1", raw={"iso": 800, "tint": None})
    )
    # The operation names the clip's timeline, which the call did not have to give.
    assert fake.transactions[-1] == [
        {
            "op": "set_clip_raw",
            "timeline": "t2",
            "clip": "c1",
            "raw": {"exposure": 0.5, "iso": 800.0},
        }
    ]
    assert len(fake.steps) == steps + 1
    assert _clip(fake, "c1")["raw"] == {"exposure": 0.5, "iso": 800.0}
    assert told["level"] == "clip"
    assert told["settings"]["in_force"] == {"exposure": 0.5, "iso": 800.0}
    assert "said" not in told
    # Set whole, the clip keeps what is given alone; nothing, and it keeps none of its own.
    result(
        await desk.call("video_camera_raw", action="set", clip="c1", raw={"iso": 1600}, whole=True)
    )
    assert _clip(fake, "c1")["raw"] == {"iso": 1600.0}
    result(await desk.call("video_camera_raw", action="set", clip="c1", raw={}, whole=True))
    assert "raw" not in _clip(fake, "c1")
    result(await desk.call("video_undo"))
    assert _clip(fake, "c1")["raw"] == {"iso": 1600.0}


async def test_a_clip_at_the_level_of_media_sets_its_media_for_every_clip_of_it(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    told = result(
        await desk.call(
            "video_camera_raw", action="set", clip="c1", level="media", raw={"exposure": 1.5}
        )
    )
    assert fake.transactions[-1] == [{"op": "set_media_raw", "id": "m1", "raw": {"exposure": 1.5}}]
    assert fake.project["media"][0]["raw"] == {"exposure": 1.5}
    assert "raw" not in _clip(fake, "c1")
    assert (told["level"], told["media"], told["clip"]) == ("media", "m1", None)
    assert told["settings"]["levels"] == {"exposure": "media"}


async def test_media_that_is_not_camera_raw_is_given_no_setting_and_only_rid_of_those_it_has(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    # It has settings, which another client may have set.
    fake.project["media"][2]["raw"] = {"exposure": 0.5, "tint": 2.0}
    sent = len(fake.transactions)
    cases: list[dict[str, Any]] = [
        {"media": "m3", "raw": {"iso": 400}},
        {"media": "m3", "raw": {"iso": 400}, "whole": True},
        {"media": "m3", "raw": {"highlight_recovery": False, "tint": None}},
        {"clip": "c3", "level": "media", "raw": {"iso": 400}},
    ]
    for asked in cases:
        refused = await desk.call("video_camera_raw", action="set", **asked)
        assert refused.error is not None, asked
        assert refused.error.code == "VIDEO_RAW", (asked, refused.text)
        assert "media m3 is not camera raw" in refused.text, (asked, refused.text)
    assert len(fake.transactions) == sent
    # One setting is taken away from it, and all of them, by the media or by a clip of it.
    result(await desk.call("video_camera_raw", action="set", media="m3", raw={"tint": None}))
    assert fake.transactions[-1] == [{"op": "set_media_raw", "id": "m3", "raw": {"exposure": 0.5}}]
    result(
        await desk.call(
            "video_camera_raw", action="set", clip="c3", level="media", raw={}, whole=True
        )
    )
    assert fake.transactions[-1] == [{"op": "set_media_raw", "id": "m3", "raw": None}]
    assert "raw" not in fake.project["media"][2]
    # Media whose plugin is not installed is camera raw all the same.
    told = result(await desk.call("video_camera_raw", action="set", media="m2", raw={"iso": 400}))
    assert fake.transactions[-1] == [{"op": "set_media_raw", "id": "m2", "raw": {"iso": 400.0}}]
    assert (told["level"], told["media"], told["raw"]) == ("media", "m2", True)


async def test_the_default_of_a_plugin_is_set_by_its_id_or_by_media_that_it_reads(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    by_id = result(
        await desk.call("video_camera_raw", action="set", source="blackmagic-raw", raw={"iso": 400})
    )
    assert fake.transactions[-1] == [
        {"op": "set_raw_default", "source": "blackmagic-raw", "raw": {"iso": 400.0}}
    ]
    assert by_id == {
        "note": "No plugin specs available. Saved settings may not apply.",
        "revision": fake.revision,
        "level": "project",
        "source": "blackmagic-raw",
        "default": {"iso": 400.0},
    }
    # By media of the plugin, merged into its default, and told with what is in force of it.
    by_media = result(
        await desk.call(
            "video_camera_raw",
            action="set",
            media="m2",
            level="project",
            raw={"white_balance": "daylight"},
        )
    )
    assert fake.project["raw"] == {"blackmagic-raw": {"iso": 400.0, "white_balance": "daylight"}}
    assert by_media["default"] == {"iso": 400.0, "white_balance": "daylight"}
    assert by_media["settings"]["in_force"] == {"iso": 400.0, "white_balance": "daylight"}
    # Media that is not camera raw has no plugin whose default could be set.
    refused = await desk.call(
        "video_camera_raw", action="set", media="m3", level="project", raw={"iso": 400}
    )
    assert refused.error is not None
    assert refused.error.code == "VIDEO_RAW"
    assert "not camera raw" in refused.text


async def test_what_does_not_go_together_is_refused_before_anything_is_sent(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    sent = len(fake.transactions)
    cases: list[tuple[dict[str, Any], str]] = [
        ({"action": "get"}, "one of the two"),
        ({"action": "get", "clip": "c1", "media": "m1"}, "one of the two"),
        ({"action": "status", "clip": "c1"}, "leave clip, media and raw out"),
        ({"action": "set", "clip": "c1"}, "set takes raw"),
        ({"action": "set", "level": "clip", "media": "m1", "raw": {"iso": 1}}, "takes a clip"),
        ({"action": "set", "level": "project", "raw": {"iso": 1}}, "takes source"),
        ({"action": "set", "clip": "c9", "raw": {"iso": 1}}, "there is no clip c9"),
        ({"action": "set", "media": "m9", "raw": {"iso": 1}}, "no media m9; video_info lists"),
        ({"action": "set", "media": "m9", "raw": {"iso": None}}, "no media m9; video_info lists"),
    ]
    for asked, why in cases:
        refused = await desk.call("video_camera_raw", **asked)
        assert refused.error is not None, asked
        assert refused.error.code == "VIDEO_RAW", (asked, refused.text)
        assert why in refused.text, (asked, refused.text)
    assert len(fake.transactions) == sent


async def test_the_description_of_the_tool_says_the_levels_and_what_the_plugin_takes(
    studio: tuple[Desk, Fake],
) -> None:
    desk, _fake = studio
    schema = desk.tools.registry["video_camera_raw"].schema
    for word in ("status", "needs_plugin", "said.specs", "in force", "out_of_range", "project"):
        assert word in schema.description, word
    properties = cast("dict[str, Any]", schema.parameters["properties"])
    assert {"action", "clip", "media", "level", "source", "raw", "whole", "probe"} <= set(
        properties
    )
