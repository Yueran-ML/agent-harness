"""The marks of a clip for the render cache and the settings of the cache of a project, as the
agent writes them through ``video_edit``."""

from collections.abc import AsyncIterator
from pathlib import Path
from typing import Any

import pytest

from columbina.kernel import Context
from support.desk import Desk
from support.fake_engine import Fake, served
from support.studio_tools import desk_of, result

pytestmark = pytest.mark.usefixtures("studio_here")


def timeline() -> dict[str, Any]:
    clip = {"id": "c1", "start": 0, "length": 50, "source": {"kind": "title", "text": "Hi"}}
    track = {"id": "V1", "kind": "video", "name": "", "enabled": True, "locked": False}
    return {
        "id": "t1",
        "name": "Cut",
        "rate": {"num": 25, "den": 1},
        "width": 1920,
        "height": 1080,
        "sample_rate": 48000,
        "tracks": [{**track, "clips": [clip], "transitions": []}],
    }


@pytest.fixture
async def studio(ctx: Context, tmp_path: Path) -> AsyncIterator[tuple[Desk, Fake]]:
    desk = await desk_of(ctx, tmp_path)
    async with served(desk.work / ".columbina" / "studio") as fake:
        fake.project.update(timelines=[timeline()])
        yield desk, fake


def clip_of(fake: Fake) -> dict[str, Any]:
    clip: dict[str, Any] = fake.project["timelines"][0]["tracks"][0]["clips"][0]
    return clip


async def test_a_clip_is_marked_and_a_mark_set_back_to_its_default_is_not_written(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    marked = {"op": "set_clip_cache", "timeline": "t1", "clip": "c1"}
    result(
        await desk.call(
            "video_edit",
            edits=[{**marked, "cache": {"fusion_output": "on", "color_output": False}}],
        )
    )
    assert clip_of(fake)["cache"] == {"fusion_output": "on"}
    result(await desk.call("video_edit", edits=[{**marked, "cache": {"fusion_output": "auto"}}]))
    assert "cache" not in clip_of(fake)


async def test_the_settings_of_the_cache_are_written_only_where_they_are_not_the_defaults(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    settings = {"mode": "user", "format": "lossless", "user_fusion_effects": False}
    result(
        await desk.call("video_edit", edits=[{"op": "set_cache_settings", "settings": settings}])
    )
    assert fake.project["cache"] == {"mode": "user", "user_fusion_effects": False}
    result(await desk.call("video_undo"))
    assert "cache" not in fake.project
