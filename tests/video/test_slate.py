"""The camera, angle, scene, shot and take of media, as the agent writes and reads them."""

from collections.abc import AsyncIterator
from pathlib import Path
from typing import Any

import pytest

from columbina.kernel import Context
from columbina.video import edits
from columbina.video.edits import LEFT_OUT
from support.desk import Desk
from support.fake_engine import Fake, served
from support.studio_tools import desk_of, result

pytestmark = pytest.mark.usefixtures("studio_here")


def media_of(id: str, name: str, **more: Any) -> dict[str, Any]:
    return {"id": id, "name": name, "path": name, "facts": {"video": None}, **more}


@pytest.fixture
async def studio(ctx: Context, tmp_path: Path) -> AsyncIterator[tuple[Desk, Fake]]:
    desk = await desk_of(ctx, tmp_path)
    async with served(desk.work / ".columbina" / "studio") as fake:
        fake.project.update(
            media=[
                media_of("m1", "a.wav"),
                media_of("m2", "b.wav", slate={"camera": "B", "take": "2"}),
                media_of("m3", "c.wav"),
            ]
        )
        yield desk, fake


def test_the_operation_writes_the_fields_that_are_given_and_null_for_one_taken_away() -> None:
    assert edits.set_media_slate("m1", camera="A", take=None) == {
        "op": "set_media_slate",
        "id": "m1",
        "camera": "A",
        "take": None,
    }
    assert edits.set_media_slate("m1", scene="12", angle=LEFT_OUT) == {
        "op": "set_media_slate",
        "id": "m1",
        "scene": "12",
    }
    assert edits.set_media_slate("m1") == {"op": "set_media_slate", "id": "m1"}


async def test_many_media_are_set_in_one_step_that_one_undo_takes_back(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    before = [dict(one) for one in fake.project["media"]]
    steps = len(fake.steps)
    batch = [
        edits.set_media_slate("m1", camera="A", scene="12", take="1"),
        edits.set_media_slate("m2", camera=None, scene="12"),
    ]
    result(await desk.call("video_edit", edits=batch))
    assert fake.transactions[-1] == batch
    assert len(fake.steps) == steps + 1
    assert fake.project["media"][0]["slate"] == {"camera": "A", "scene": "12", "take": "1"}
    assert fake.project["media"][1]["slate"] == {"take": "2", "scene": "12"}
    assert "slate" not in fake.project["media"][2]
    result(await desk.call("video_undo"))
    assert fake.project["media"] == before


async def test_media_whose_every_field_is_taken_away_has_no_slate_and_unknown_media_is_refused(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    cleared = [edits.set_media_slate("m2", camera=None, take=None)]
    result(await desk.call("video_edit", edits=cleared))
    assert "slate" not in fake.project["media"][1]
    refused = await desk.call("video_edit", edits=[edits.set_media_slate("m9", camera="A")])
    assert refused.error is not None


async def test_the_information_of_the_project_tells_the_fields_of_media_that_has_them(
    studio: tuple[Desk, Fake],
) -> None:
    desk, _fake = studio
    told = result(await desk.call("video_info"))
    by_id = {one["id"]: one for one in told["media"]}
    assert by_id["m2"]["slate"] == {"camera": "B", "take": "2"}
    assert "slate" not in by_id["m1"]
