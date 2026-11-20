"""What a project is exchanged with other editors by is written as the engine reads it: the
operations on the markers of a timeline and of a clip, the timecode that a timeline starts at,
and a name of a clip's own. Each is one of the protocol, with the fields of its row, and is as
the engine writes it in its examples."""

import json
import re
from pathlib import Path
from typing import Any, get_args

import pytest
from pydantic import ValidationError

from columbina.video import editing, edits
from columbina.video.edits import Rate, Timecode
from columbina.video.engine import Engine, EngineError
from support import fake_engine
from support.fake_engine import served

ROOT = Path(__file__).resolve().parents[2]
PROTOCOL = (ROOT / "engine" / "PROTOCOL.md").read_text(encoding="utf-8")
MODEL = ROOT / "engine" / "crates" / "model"
EXAMPLES: list[dict[str, Any]] = json.loads(
    (MODEL / "tests" / "data" / "ops-examples.json").read_text(encoding="utf-8")
)


def _example(name: str) -> dict[str, Any]:
    """The example of the engine of that name: its ``op`` as given, ``done``, and the projects."""
    found = [one for one in EXAMPLES if one["name"] == name]
    assert len(found) == 1, name
    return found[0]


def _rows_of_operations() -> dict[str, str]:
    """The rows of the tables of operations of the protocol: each name, and its cell of fields."""
    rows: dict[str, str] = {}
    lines = PROTOCOL.splitlines()
    for at, line in enumerate(lines):
        if not re.match(r"^\| op \| fields( \| inverse)? \|$", line.strip()):
            continue
        for row in lines[at + 2 :]:
            if not row.startswith("|"):
                break
            cells = [cell.strip() for cell in re.split(r"(?<!\\)\|", row.strip()[1:-1])]
            for name in re.findall(r"`([^`]+)`", cells[0]):
                rows[name] = cells[1]
    return rows


def _fields_of(row: str) -> set[str]:
    """The fields that a row names: `` `clip?` ``, `` `markers: [marker, ...]` ``."""
    return {re.split(r"[?: ]", quote, maxsplit=1)[0] for quote in re.findall(r"`([^`]+)`", row)}


def test_every_operation_on_markers_is_of_the_protocol_with_the_fields_of_its_row() -> None:
    rows = _rows_of_operations()
    written = [
        edits.add_marker("t1", 50, clip="c1", id="$m", length=25, color="red", name="a", note="b"),
        edits.remove_marker("t1", "r1", clip="c1"),
        edits.set_marker(
            "t1", "r1", clip="c1", at=75, length=0, color="sky", name="Chapter", note="Opening"
        ),
        edits.set_markers("t1", [edits.marker(5), edits.marker(9, id="r1")], clip="c1"),
        edits.set_timeline("t1", start_timecode=Timecode(frame=90000)),
        edits.set_clip("t1", "c1", name="Wide"),
    ]
    assert [one["op"] for one in written] == [
        "add_marker", "remove_marker", "set_marker", "set_markers", "set_timeline", "set_clip",
    ]  # fmt: skip
    wrong: list[str] = []
    for one in written:
        name = one["op"]
        assert name in rows, name
        taken = _fields_of(rows[name]) | {"op"}
        wrong += [f"{name}: {key}" for key in one if key not in taken]
    assert wrong == []
    # The fields of a marker are those that the protocol gives one.
    marker = edits.marker(5, id="r1", length=2, color="mint", name="n", note="t")
    assert "{id, at, length?, color?, name?, note?}" in PROTOCOL
    assert set(marker) == {"id", "at", "length", "color", "name", "note"}
    # The operation that the engine sets the timecode of media by is a row too, for its copies.
    assert _fields_of(rows["set_media_timecode"]) >= {"id", "timecode", "reel"}


def test_the_operations_on_markers_are_written_as_the_engine_reads_them_in_its_examples() -> None:
    assert (
        edits.add_marker("t1", 50, color="red", name="Scene 2", note="Tighten the cut")
        == _example("add_marker to a timeline")["op"]
    )
    assert (
        edits.add_marker("t1", 15360, clip="c1", length=7680, color="green")
        == _example("add_marker to a clip, at a second of its media, lasting half a second")["op"]
    )
    assert edits.remove_marker("t1", "r1") == _example("remove_marker")["op"]
    assert edits.remove_marker("t1", "r1", clip="c5") == _example("remove_marker of a clip")["op"]
    assert (
        edits.set_marker("t1", "r1", length=25, color="fuchsia", name="Chapter 1", note="Opening")
        == _example("set_marker")["op"]
    )
    assert (
        edits.set_marker("t1", "r1", clip="c2", at=46080)
        == _example("set_marker that moves a marker of a clip past another")["op"]
    )
    whole = edits.set_markers(
        "t1",
        [
            edits.marker(120, color="cream", name="End"),
            edits.marker(30, id="r1", length=10),
            edits.marker(0),
        ],
    )
    assert (
        whole
        == _example("set_markers, which gives its markers their ids and puts them in order")["op"]
    )
    assert (
        edits.set_markers("t1", [], clip="c1")
        == _example("set_markers of a clip, of none, which takes them all away")["op"]
    )
    # What is left out of an operation of a timeline is its clip: no `clip` is written.
    assert "clip" not in edits.add_marker("t1", 5)
    assert "clip" not in edits.set_markers("t1", [])


def test_the_colours_of_a_marker_are_those_of_the_engine_in_its_order() -> None:
    done = _example("set_markers of a marker of each colour")["done"]
    colours = [marker["color"] for marker in done["markers"]]
    assert tuple(colours) == edits.MARKER_COLORS == get_args(edits.MarkerColor)
    assert len(set(colours)) == 16
    assert edits.marker(0)["color"] == "blue" == colours[0]


def test_a_timeline_is_set_to_start_at_a_timecode_and_a_clip_is_given_a_name_of_its_own() -> None:
    hour = Timecode(frame=90000)
    assert (
        edits.set_timeline("t1", start_timecode=hour)
        == _example("set_timeline of the timecode that it starts at")["op"]
    )
    assert (
        edits.set_timeline(
            "t1",
            rate=Rate(num=30000, den=1001),
            start_timecode=Timecode(frame=107_892, drop_frame=True),
        )
        == _example("set_timeline of a rate with a timecode that drops frames")["op"]
    )
    assert (
        edits.set_timeline("t1", start_timecode=Timecode(frame=0))
        == _example("set_timeline back to 00:00:00:00, which a timeline is written without")["op"]
    )
    assert "start_timecode" not in edits.set_timeline("t1", name="Cut")
    with pytest.raises(ValidationError):
        Timecode(frame=-1)
    assert (
        edits.set_clip("t1", "c1", name="Interview, take 2")
        == _example("set_clip of a name of its own")["op"]
    )
    # `None` takes the name away, and is written as null; left out, the name stays.
    assert (
        edits.set_clip("t1", "c1", name=None)
        == _example("set_clip of no name, for the name of its media")["op"]
    )
    assert "name" not in edits.set_clip("t1", "c1", enabled=True)


def test_a_new_timeline_starts_at_one_hour_of_its_rate_as_the_engine_counts_it() -> None:
    # The numbers of `Timecode::hour` (engine/crates/model/src/timecode.rs).
    hours = {(24, 1): 86400, (25, 1): 90000, (30000, 1001): 108000, (24000, 1001): 86400,
             (60000, 1001): 216000, (50, 1): 180000}  # fmt: skip
    for (num, den), frame in hours.items():
        assert edits.hour_timecode(Rate(num=num, den=den)) == Timecode(frame=frame)
    source = (MODEL / "src" / "timecode.rs").read_text(encoding="utf-8")
    for frame in (86400, 90000, 108_000):
        assert f"plain({frame:_})" in source or f"plain({frame})" in source
    # A timeline is made to start there, unless it is told where, or told nothing at all.
    made = edits.add_timeline("Cut", Rate(num=24000, den=1001))["timeline"]
    assert made["start_timecode"] == {"frame": 86400, "drop_frame": False}
    example = _example("add_timeline that starts at one hour, with markers")["op"]["timeline"]
    assert made["start_timecode"] == example["start_timecode"]
    given = edits.add_timeline(
        "Cut",
        Rate(num=24000, den=1001),
        markers=[edits.marker(240, name="Chapter 2"), edits.marker(0, name="Chapter 1")],
    )["timeline"]
    # What the builder writes of it is what the engine reads: the rest it reads as a new one.
    assert {key: example[key] for key in given} == given
    assert given["markers"] == example["markers"]
    assert "markers" not in made
    late = Timecode(frame=107_892, drop_frame=True)
    dropped = edits.add_timeline("Cut", Rate(num=30000, den=1001), start_timecode=late)
    assert dropped["timeline"]["start_timecode"] == {"frame": 107_892, "drop_frame": True}
    # One that is told nothing is written as a timeline was before it could start elsewhere,
    # and the engine starts it at 00:00:00:00: a film that is migrated is added so.
    old = edits.add_timeline("Cut", Rate(num=25, den=1), start_timecode=None)["timeline"]
    assert set(old) == {"id", "name", "rate", "width", "height", "sample_rate", "tracks"}


def test_a_timeline_that_the_agent_adds_without_saying_where_it_starts_starts_at_one_hour() -> None:
    plain = {"id": "$t", "name": "Cut", "rate": {"num": 30000, "den": 1001}, "width": 1920,
             "height": 1080, "sample_rate": 48000, "tracks": []}  # fmt: skip
    told = {**plain, "start_timecode": {"frame": 0, "drop_frame": False}}
    wrong = {**plain, "rate": {"num": 0, "den": 1}}
    batch: list[dict[str, Any]] = [
        {"op": "add_timeline", "timeline": dict(plain)},
        {"op": "add_timeline", "timeline": dict(told)},
        {"op": "add_timeline", "timeline": dict(wrong)},
        {"op": "set_timeline", "id": "t1", "name": "Cut"},
        {"edit": "blade", "timeline": "t1", "at": 5},
    ]
    before = json.loads(json.dumps(batch))
    editing._started(batch)  # pyright: ignore[reportPrivateUsage]
    assert batch[0]["timeline"] == {
        **plain,
        "start_timecode": {"frame": 108000, "drop_frame": False},
    }
    # One that says where it starts, one whose rate is none, and what adds no timeline are as
    # they were given.
    assert batch[1:] == before[1:]


async def test_the_fake_engine_keeps_markers_as_the_engine_does(tmp_path: Path) -> None:
    async with (
        served(tmp_path / "film") as fake,
        await Engine.attach(tmp_path / "film", program=fake_engine.__file__) as one,
    ):
        added = await one.apply(
            [
                edits.add_timeline(
                    "Cut", Rate(num=25, den=1), id="$t", tracks=[edits.track("video")]
                ),
                edits.add_marker("$t", 50, id="$m", color="red", name="Scene 2"),
                edits.add_marker("$t", 20),
                edits.set_marker("$t", "$m", at=10, note="Moved"),
            ]
        )
        timeline = fake.project["timelines"][0]
        assert timeline["start_timecode"] == {"frame": 90000, "drop_frame": False}
        first = added.names["$m"]
        assert re.fullmatch(r"r\d+", first)
        # Whole, and in the order of their places.
        assert (timeline["markers"][0]["id"], timeline["markers"][0]["at"]) == (first, 10)
        assert timeline["markers"][0] == edits.marker(
            10, id=first, color="red", name="Scene 2", note="Moved"
        )
        assert [one["at"] for one in timeline["markers"]] == [10, 20]
        # One place has one marker; a marker that is not there is missing.
        with pytest.raises(EngineError) as refused:
            await one.apply([edits.add_marker(timeline["id"], 20)])
        assert (refused.value.data or {}).get("reason") == "out_of_range"
        with pytest.raises(EngineError) as refused:
            await one.apply([edits.remove_marker(timeline["id"], "r99")])
        assert (refused.value.data or {}).get("reason") == "missing"
        assert [one["at"] for one in fake.project["timelines"][0]["markers"]] == [10, 20]
        # Set whole, and taken away with none: the timeline is then written without them.
        await one.apply(
            [edits.set_markers(timeline["id"], [edits.marker(9), edits.marker(3, id="mine")])]
        )
        kept = fake.project["timelines"][0]["markers"]
        assert kept[0]["id"] == "mine"
        assert [one["at"] for one in kept] == [3, 9]
        await one.apply([edits.set_markers(timeline["id"], [])])
        assert "markers" not in fake.project["timelines"][0]
        # Back at 00:00:00:00, it is written without where it starts.
        await one.apply([edits.set_timeline(timeline["id"], start_timecode=Timecode(frame=0))])
        assert "start_timecode" not in fake.project["timelines"][0]
