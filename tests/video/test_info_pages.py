"""``video_info`` of a large project: an overview whose size does not grow with the project,
and its timelines, clips, media and bins a page at a time, with filters.

A small project is still told whole, as it was.
"""

import json
from collections.abc import AsyncIterator
from pathlib import Path
from typing import Any, cast

import pytest

from clavilux.kernel import Context
from clavilux.video import edits, overview
from support.desk import Desk
from support.fake_engine import Fake, served
from support.studio import clip_of, timeline_of, track_of
from support.studio_tools import desk_of, result

pytestmark = pytest.mark.usefixtures("studio_here")

# The bounds of the sizes of an overview. They are guesses until the tests are run: the
# overview of the projects below was not measured when they were written.
OVERVIEW_MOST = 9000
"""The characters of the overview of a project of 24 tracks and 6 bins, at most."""
GROWTH_MOST = 200
"""How many characters more the overview of ten times the clips and five times the media may
have: the digits of its counts, and of the clips and the last frame of each track."""


@pytest.fixture
async def studio(ctx: Context, tmp_path: Path) -> AsyncIterator[tuple[Desk, Fake]]:
    desk = await desk_of(ctx, tmp_path)
    async with served(desk.work / ".clavilux" / "studio") as fake:
        yield desk, fake


def _media(count: int, bins: int = 0) -> list[dict[str, Any]]:
    """Media ``m1``…, every third in no bin and the others dealt among ``bins`` bins."""
    return [
        {
            "id": f"m{n}",
            "name": f"A{n:04}_take",
            "bin": f"b{n % bins + 1}" if bins and n % 3 else None,
            "path": f"/footage/day{n % 4 + 1}/A{n:04}.mov",
            "facts": {},
        }
        for n in range(1, count + 1)
    ]


def _bins(count: int) -> list[dict[str, Any]]:
    return [{"id": f"b{n}", "name": f"Day {n}", "parent": None} for n in range(1, count + 1)]


def _tracks(tracks: int, each: int, media: int) -> list[dict[str, Any]]:
    """Tracks of picture and of sound in turn (``V1``, ``A1``, ``V2``…), ``each`` clips of 10
    frames on each, one after another; the clips are ``c1``… in the order of the tracks."""
    listed: list[dict[str, Any]] = []
    for index in range(tracks):
        first = index * each
        clips = [
            clip_of(f"c{at + 1}", (at - first) * 10, 10, media=f"m{at % media + 1}")
            for at in range(first, first + each)
        ]
        letter, kind = ("V", "video") if index % 2 == 0 else ("A", "audio")
        listed.append(track_of(f"{letter}{index // 2 + 1}", clips, kind=kind))
    return listed


def _large(fake: Fake, *, tracks: int, each: int, media: int, bins: int = 6) -> None:
    """Give the engine a project of one timeline of ``tracks`` tracks of ``each`` clips."""
    fake.project["bins"] = _bins(bins)
    fake.project["media"] = _media(media, bins)
    fake.project["timelines"] = [timeline_of(*_tracks(tracks, each, media))]


async def _every(desk: Desk, limit: int, **asked: Any) -> list[dict[str, Any]]:
    """Every item of a list, read a page after another as each page says to."""
    items: list[dict[str, Any]] = []
    offset = 0
    while True:
        page = result(await desk.call("video_info", offset=offset, limit=limit, **asked))
        assert len(page["items"]) <= limit
        assert page["total"] == len(items) + len(page["items"]) + page["remaining"]
        items += page["items"]
        if page["next"] is None:
            assert page["remaining"] == 0
            return items
        offset = page["next"]["offset"]


async def test_the_overview_of_a_large_project_does_not_grow_with_its_clips(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    _large(fake, tracks=24, each=25, media=400)
    less = await desk.call("video_info")
    _large(fake, tracks=24, each=250, media=2000)
    before = len(fake.asked)
    more = await desk.call("video_info")

    told = result(more)
    assert told["view"] == "overview"
    assert told["counts"] == {
        "timelines": 1,
        "tracks": {"video": 12, "audio": 12},
        "clips": 6000,
        "cues": 0,
        "media": 2000,
        "bins": 6,
        "markers": 0,
    }
    # Ten times the clips and five times the media are told in as many characters, but for
    # the digits of their counts.
    assert result(less)["counts"]["clips"] == 600
    assert len(more.text) < OVERVIEW_MOST
    assert len(more.text) <= len(less.text) + GROWTH_MOST
    # It was told from the engine's summary, and the project was not read whole for it.
    assert fake.asked[before:].count("project.summary") == 1
    assert "project.get" not in fake.asked[before:]
    # It says how the rest is asked for.
    for word in ("items=clips", "items=media", "next.offset", "range", "search"):
        assert word in told["more"], word


async def test_the_overview_tells_each_timeline_with_its_tracks_and_the_bins_with_their_media(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    _large(fake, tracks=4, each=50, media=90, bins=2)
    fake.project["timelines"][0]["start_timecode"] = {"frame": 90000, "drop_frame": False}
    fake.project["timelines"][0]["tracks"].append(
        {
            "id": "S1",
            "kind": "subtitle",
            "name": "S1",
            "enabled": True,
            "locked": True,
            "cues": [{"id": "s1", "start": 20, "length": 30, "text": "Hello there"}],
        }
    )
    told = result(await desk.call("video_info"))
    (timeline,) = told["timelines"]
    assert {key: value for key, value in timeline.items() if key != "tracks"} == {
        "id": "t1",
        "name": "Cut",
        "rate": {"num": 25, "den": 1},
        "width": 1920,
        "height": 1080,
        "frames": 500,
        "duration": "00:00:20:00",
        "start_timecode": {"frame": 90000, "drop_frame": False},
        "starts_at": "01:00:00:00",
        "clips": 200,
        "cues": 1,
        "markers": 0,
        "tracks_by_kind": {"video": 2, "audio": 2, "subtitle": 1},
    }
    assert timeline["tracks"] == [
        {"id": "V1", "kind": "video", "name": "V1", "clips": 50, "from": 0, "to": 500},
        {"id": "A1", "kind": "audio", "name": "A1", "clips": 50, "from": 0, "to": 500},
        {"id": "V2", "kind": "video", "name": "V2", "clips": 50, "from": 0, "to": 500},
        {"id": "A2", "kind": "audio", "name": "A2", "clips": 50, "from": 0, "to": 500},
        {
            "id": "S1",
            "kind": "subtitle",
            "name": "S1",
            "cues": 1,
            "from": 20,
            "to": 50,
            "locked": True,
        },
    ]
    # Of 90 media every third is in no bin, and the others are dealt between two bins.
    assert told["media_pool"] == {
        "media": 90,
        "in_no_bin": 30,
        "bins": [
            {"id": "b1", "name": "Day 1", "parent": None, "media": 30, "bins": 0},
            {"id": "b2", "name": "Day 2", "parent": None, "media": 30, "bins": 0},
        ],
    }


async def test_an_overview_tells_only_so_many_timelines_tracks_and_bins_and_how_many_more(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    fake.project["bins"] = _bins(overview.BINS_TOLD + 5)
    fake.project["media"] = _media(overview.SMALL_MEDIA + 1)
    many = [track_of(f"A{n}", []) for n in range(1, overview.TRACKS_TOLD + 4)]
    fake.project["timelines"] = [
        {**timeline_of(*(many if n == 1 else [])), "id": f"t{n}", "name": f"Reel {n}"}
        for n in range(1, overview.TIMELINES_TOLD + 5)
    ]
    told = result(await desk.call("video_info"))
    assert [one["id"] for one in told["timelines"]] == [
        f"t{n}" for n in range(1, overview.TIMELINES_TOLD + 1)
    ]
    assert told["timelines_more"] == 4
    assert len(told["timelines"][0]["tracks"]) == overview.TRACKS_TOLD
    assert told["timelines"][0]["tracks_more"] == 3
    assert "tracks_more" not in told["timelines"][1]
    assert len(told["media_pool"]["bins"]) == overview.BINS_TOLD
    assert told["media_pool"]["bins_more"] == 5
    # A timeline that is named is told alone, the counts still of the whole project.
    one = result(await desk.call("video_info", timeline="t3"))
    assert [each["id"] for each in one["timelines"]] == ["t3"]
    assert "timelines_more" not in one
    assert one["counts"]["timelines"] == overview.TIMELINES_TOLD + 4
    # The others come by pages, each in short and without its tracks; and by their names.
    rows = await _every(desk, 5, items="timelines")
    assert [row["id"] for row in rows] == [f"t{n}" for n in range(1, overview.TIMELINES_TOLD + 5)]
    assert all("tracks" not in row for row in rows)
    assert rows[0]["tracks_by_kind"] == {"audio": overview.TRACKS_TOLD + 3}
    found = result(await desk.call("video_info", items="timelines", search="reel 1"))
    assert [row["name"] for row in found["items"]] == ["Reel 1", "Reel 10", "Reel 11", "Reel 12"]
    bins = await _every(desk, 9, items="bins")
    assert [row["id"] for row in bins] == [f"b{n}" for n in range(1, overview.BINS_TOLD + 6)]
    named = result(
        await desk.call("video_info", limit=overview.PAGE_MOST, items="bins", search="DAY 4")
    )
    assert [row["name"] for row in named["items"]] == [
        "Day 4",
        *(f"Day {n}" for n in range(40, overview.BINS_TOLD + 6)),
    ]


async def test_the_pages_of_the_clips_of_a_timeline_give_each_clip_exactly_once(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    _large(fake, tracks=6, each=50, media=40)
    first = result(await desk.call("video_info", items="clips"))
    assert first["view"] == "clips"
    assert first["timeline"] == "t1"
    assert (first["total"], first["offset"], first["limit"]) == (300, 0, overview.PAGE)
    assert len(first["items"]) == overview.PAGE
    assert first["remaining"] == 300 - overview.PAGE
    assert first["next"] == {"offset": overview.PAGE}

    items = await _every(desk, 8, items="clips")
    # In the order of the tracks, and on a track as the project holds them.
    assert [one["id"] for one in items] == [f"c{n}" for n in range(1, 301)]
    assert [one["track"] for one in items[::50]] == ["V1", "A1", "V2", "A2", "V3", "A3"]
    # A page beyond the last holds nothing, and says so.
    beyond = result(await desk.call("video_info", items="clips", offset=300))
    assert (beyond["items"], beyond["remaining"], beyond["next"]) == ([], 0, None)
    # The most that a page holds is given whole.
    most = result(await desk.call("video_info", items="clips", limit=overview.PAGE_MOST))
    assert len(most["items"]) == overview.PAGE_MOST


async def test_clips_are_found_by_their_track_by_frames_and_by_names(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    _large(fake, tracks=4, each=50, media=40)
    tracks = fake.project["timelines"][0]["tracks"]
    tracks[2]["clips"][7]["name"] = "Interview, wide"
    fake.project["media"][8]["name"] = "Drone_0007"
    tracks.append(
        {
            "id": "S1",
            "kind": "subtitle",
            "name": "S1",
            "enabled": True,
            "locked": False,
            "cues": [
                {"id": "s1", "start": 100, "length": 15, "text": "An interview begins"},
                {"id": "s2", "start": 300, "length": 15, "text": "It ends"},
            ],
        }
    )

    on_track = await _every(desk, 7, items="clips", track="A2")
    assert [one["id"] for one in on_track] == [f"c{n}" for n in range(151, 201)]
    assert {one["track"] for one in on_track} == {"A2"}

    # Frames 100 to 120 are touched by the clips at 100 and at 110 of each track, and by the
    # cue at 100: not by the clip that ends at 100, nor by the one that starts at 120.
    touched = result(
        await desk.call(
            "video_info", limit=overview.PAGE_MOST, items="clips", range={"from": 100, "to": 120}
        )
    )
    assert [(one["track"], one["start"]) for one in touched["items"]] == [
        *((track, start) for track in ("V1", "A1", "V2", "A2") for start in (100, 110)),
        ("S1", 100),
    ]
    assert touched["total"] == 9
    both = result(
        await desk.call("video_info", items="clips", track="V2", range={"from": 105, "to": 106})
    )
    assert [one["id"] for one in both["items"]] == ["c111"]

    # A clip is found by its own name, by the name of its media, and a cue by its text, in
    # any case of the letters.
    named = result(await desk.call("video_info", items="clips", search="INTERVIEW"))
    assert [(one["track"], one["id"]) for one in named["items"]] == [("V2", "c108"), ("S1", "s1")]
    assert named["items"][1]["text"] == "An interview begins"
    by_media = result(await desk.call("video_info", items="clips", search="drone_0007"))
    # Media m9 is shown by every fortieth clip from c9.
    assert [one["id"] for one in by_media["items"]] == ["c9", "c49", "c89", "c129", "c169"]
    assert {one["source"]["media"] for one in by_media["items"]} == {"m9"}
    nothing = result(await desk.call("video_info", items="clips", search="no such name"))
    assert (nothing["total"], nothing["items"], nothing["next"]) == (0, [], None)


async def test_a_clip_of_a_page_is_told_as_the_whole_listing_tells_it(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    fake.project["media"] = _media(2)
    marked = {
        **clip_of("c1", 20, 40, ticks=10 * 512),
        "name": "Wide",
        "markers": [edits.marker(15 * 512, id="r5", name="Laugh")],
    }
    fake.project["timelines"] = [
        timeline_of(track_of("V1", [marked, clip_of("c2", 60, 10)], kind="video"))
    ]
    whole = result(await desk.call("video_info"))
    page = result(await desk.call("video_info", items="clips"))
    assert page["revision"] == whole["revision"]
    assert page["items"] == [
        {"track": "V1", **clip} for clip in whole["timelines"][0]["tracks"][0]["clips"]
    ]
    assert "source_out" in page["items"][0]
    assert page["items"][0]["markers"][0]["frame"] is not None


async def test_media_are_paged_and_found_by_their_bin_and_by_names(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    fake.project["bins"] = _bins(2)
    fake.project["media"] = _media(250, 2)
    fake.project["media"][4]["name"] = "Drone over the bay"

    items = await _every(desk, 6, items="media")
    assert [one["id"] for one in items] == [f"m{n}" for n in range(1, 251)]
    # Each is as the whole listing tells it.
    assert items[0] == {**fake.project["media"][0], "transcribed": False}

    in_bin = await _every(desk, overview.PAGE_MOST, items="media", bin="b2")
    assert {one["bin"] for one in in_bin} == {"b2"}
    assert [one["id"] for one in in_bin] == [f"m{n}" for n in range(1, 251) if n % 3 and n % 2]
    in_none = await _every(desk, overview.PAGE_MOST, items="media", bin="root")
    assert [one["id"] for one in in_none] == [f"m{n}" for n in range(3, 251, 3)]

    named = result(await desk.call("video_info", items="media", search="drone"))
    assert [one["id"] for one in named["items"]] == ["m5"]
    # By its path too: the files of the folder day2 are those whose number is 1 more than a
    # multiple of 4, which are in the bin b2 or in none.
    by_path = result(await desk.call("video_info", items="media", search="/DAY2/", bin="b2"))
    assert by_path["total"] == len([n for n in range(1, 251) if n % 4 == 1 and n % 3])
    assert len(by_path["items"]) == overview.PAGE
    assert all("/day2/" in one["path"] and one["bin"] == "b2" for one in by_path["items"])


async def test_a_large_project_is_paged_with_no_project_get_after_the_summary(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    _large(fake, tracks=4, each=50, media=90, bins=2)
    told = result(await desk.call("video_info"))
    assert told["view"] == "overview"
    # Whatever the first call of a session reads before it (a migration), from the summary on
    # the project is never read whole.
    since = fake.asked.index("project.summary")
    clips = await _every(desk, overview.PAGE_MOST, items="clips", track="V2")
    assert [one["id"] for one in clips] == [f"c{n}" for n in range(101, 151)]
    media = await _every(desk, 5, items="media", bin="b1")
    assert {one["bin"] for one in media} == {"b1"}
    result(await desk.call("video_info", items="timelines"))
    result(await desk.call("video_info", items="bins", search="day"))
    assert "project.get" not in fake.asked[since:]
    # Each page only requests the clips that it can hold.
    pages = [params for method, params in fake.paged if method == "timeline.clips"]
    assert pages == [
        {
            "timeline": "t1",
            "track": "V2",
            "limit": overview.PAGE_MOST,
            **({"offset": i} if i else {}),
        }
        for i in range(0, 50, overview.PAGE_MOST)
    ]
    first = next(params for method, params in fake.paged if method == "media.list")
    assert first == {"bin": "b1", "limit": 5}
    result(await desk.call("video_info", items="clips", offset=3))
    assert fake.paged[-1] == (
        "timeline.clips",
        {"timeline": "t1", "offset": 3, "limit": overview.PAGE},
    )


async def test_the_tracks_are_counted_in_the_order_of_the_project_whatever_the_engine_sorts(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    _large(fake, tracks=4, each=50, media=40)
    tracks = fake.project["timelines"][0]["tracks"]
    tracks.append({"id": "S1", "kind": "subtitle", "name": "S1", "enabled": True, "cues": []})
    told = result(await desk.call("video_info"))
    # The engine counts the kinds in the order of their names: audio, subtitle, video.
    summary = result(await desk.call("video_info", items="timelines"))
    assert list(told["counts"]["tracks"]) == ["video", "audio", "subtitle"]
    assert list(summary["items"][0]["tracks_by_kind"]) == ["video", "audio", "subtitle"]
    # A track of nothing has no frames that its clips lie within.
    assert told["timelines"][0]["tracks"][-1] == {
        "id": "S1",
        "kind": "subtitle",
        "name": "S1",
        "cues": 0,
    }


async def test_a_cue_and_a_clip_of_one_page_are_told_apart_by_their_tracks(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    _large(fake, tracks=2, each=40, media=40)
    cue = {"id": "s1", "start": 0, "length": 15, "text": "Wide, then close"}
    fake.project["timelines"][0]["tracks"].append(
        {"id": "S1", "kind": "subtitle", "name": "S1", "enabled": True, "cues": [cue]}
    )
    page = result(await desk.call("video_info", items="clips", range={"from": 0, "to": 5}))
    # A cue is told as the project holds it; a clip with where its media ends.
    assert page["items"][-1] == {"track": "S1", **cue}
    assert all("source_out" in one for one in page["items"][:-1])
    assert [one["track"] for one in page["items"]] == ["V1", "A1", "S1"]


async def test_a_clip_cut_from_another_timeline_tells_its_name_and_the_angle(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    fake.project["media"] = _media(2)
    angles: dict[str, Any] = {
        **timeline_of(
            track_of("V1", [clip_of("k1", 0, 500, media="m1")], kind="video"),
            track_of("V2", [clip_of("k2", 0, 500, media="m2")], kind="video"),
            track_of("A1", [clip_of("k3", 0, 500, media="m1")]),
        ),
        "id": "t2",
        "name": "Interview multicam",
        "multicam": {},
    }
    tracks = cast(list[dict[str, Any]], angles["tracks"])
    tracks[0]["name"] = "Cam A"
    tracks[1]["name"] = "Cam B"
    nested = {
        **clip_of("c1", 0, 100),
        "source": {
            "kind": "nested",
            "timeline": "t2",
            "track": "V2",
            "in": {"ticks": 50, "scale": 25},
        },
    }
    fake.project["timelines"] = [timeline_of(track_of("V1", [nested], kind="video")), angles]
    told = result(await desk.call("video_info"))
    (clip,) = told["timelines"][0]["tracks"][0]["clips"]
    assert clip["cut_from"] == {"name": "Interview multicam", "angle": "Cam B"}
    assert clip["source"] == nested["source"]
    # Cut from no media, it has no place in media where it ends.
    assert "source_out" not in clip
    # A multicam container tells its angles, its tracks of picture; another timeline none.
    assert told["timelines"][1]["angles"] == [
        {"track": "V1", "name": "Cam A"},
        {"track": "V2", "name": "Cam B"},
    ]
    assert "angles" not in told["timelines"][0]
    # On a page too, named from the summary of the project.
    page = result(await desk.call("video_info", items="clips", timeline="t1"))
    assert page["items"][0]["cut_from"] == {"name": "Interview multicam", "angle": "Cam B"}
    # A clip of media tells nothing of it.
    other = result(await desk.call("video_info", items="clips", timeline="t2"))
    assert all("cut_from" not in one for one in other["items"])


def test_the_angles_of_a_container_are_those_its_mark_lists_or_else_its_tracks_of_picture() -> None:
    tracks = [
        {"id": "V1", "kind": "video", "name": "Cam A"},
        {"id": "A1", "kind": "audio", "name": "Cam A"},
        {"id": "V2", "kind": "video", "name": "Cam B"},
    ]
    assert overview.angles_of({"tracks": tracks}) is None
    assert overview.angles_of({"tracks": tracks, "multicam": None}) is None
    assert overview.angles_of({"tracks": tracks, "multicam": True}) == [
        {"track": "V1", "name": "Cam A"},
        {"track": "V2", "name": "Cam B"},
    ]
    listed = [{"id": "g1", "name": "Wide", "video": "V1", "audio": "A1"}]
    assert overview.angles_of({"tracks": tracks, "multicam": {"angles": listed}}) == listed
    # A row of the summary that carries the mark tells them as well.
    row = {
        "id": "t2",
        "name": "Multicam",
        "rate": {"num": 25, "den": 1},
        "width": 1920,
        "height": 1080,
        "frames": 0,
        "markers": 0,
        "tracks": [{**one, "clips": 0} for one in tracks],
        "multicam": {},
    }
    assert overview.timeline_row(row, tracks=False)["angles"] == [
        {"track": "V1", "name": "Cam A"},
        {"track": "V2", "name": "Cam B"},
    ]


async def test_media_of_a_page_carry_their_slate(studio: tuple[Desk, Fake]) -> None:
    desk, fake = studio
    fake.project["media"] = _media(overview.SMALL_MEDIA + 5)
    fake.project["media"][2]["slate"] = {"camera": "B", "scene": "12", "take": "3"}
    page = result(await desk.call("video_info", items="media", limit=5))
    assert page["items"][2]["slate"] == {"camera": "B", "scene": "12", "take": "3"}
    assert "slate" not in page["items"][0]


async def test_a_small_project_is_still_told_whole(studio: tuple[Desk, Fake]) -> None:
    desk, fake = studio
    fake.project["media"] = _media(overview.SMALL_MEDIA)
    fake.project["timelines"] = [
        timeline_of(*_tracks(2, overview.SMALL_CLIPS // 2, overview.SMALL_MEDIA))
    ]
    outcome = await desk.call("video_info")
    told = result(outcome)
    assert "view" not in told
    assert "more" not in told
    assert [one["id"] for one in told["media"]] == [
        f"m{n}" for n in range(1, overview.SMALL_MEDIA + 1)
    ]
    assert told["bins"] == []
    clips = told["timelines"][0]["tracks"][0]["clips"]
    assert len(clips) == overview.SMALL_CLIPS // 2
    assert clips[0]["source_out"] == {"ticks": 10 * 512, "scale": 12800}
    assert told["timelines"][0]["frames"] == overview.SMALL_CLIPS // 2 * 10
    # As it was written before: a receipt, on lines.
    assert outcome.text.startswith('{\n  "project"')

    # One clip more, or one media more, and it is told in short.
    fake.project["timelines"][0]["tracks"][0]["clips"].append(clip_of("c999", 5000, 10))
    assert result(await desk.call("video_info"))["view"] == "overview"
    fake.project["timelines"][0]["tracks"][0]["clips"].pop()
    assert "view" not in result(await desk.call("video_info"))
    fake.project["media"] += [{**_media(1)[0], "id": "m999"}]
    assert result(await desk.call("video_info"))["view"] == "overview"


async def test_a_small_timeline_that_is_named_is_told_whole_beside_a_large_one(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    fake.project["media"] = _media(3)
    small = {**timeline_of(track_of("V1", [clip_of("k1", 0, 10)], kind="video")), "id": "t2"}
    fake.project["timelines"] = [timeline_of(*_tracks(2, 100, 3)), small]
    assert result(await desk.call("video_info"))["view"] == "overview"
    told = result(await desk.call("video_info", timeline="t2"))
    assert "view" not in told
    assert [one["id"] for one in told["timelines"][0]["tracks"][0]["clips"]] == ["k1"]
    assert result(await desk.call("video_info", timeline="t1"))["view"] == "overview"


async def test_what_does_not_go_with_a_page_is_refused_with_what_is_allowed(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    _large(fake, tracks=2, each=50, media=40, bins=2)
    cases: list[tuple[dict[str, Any], str, str]] = [
        # A filter, an offset or a limit without a list.
        ({"track": "V1"}, "VIDEO_INFO", "track page through one list: give items with them"),
        ({"search": "a"}, "VIDEO_INFO", "one of timelines, clips, media, bins"),
        ({"offset": 40}, "VIDEO_INFO", "offset page through one list"),
        ({"limit": 10}, "VIDEO_INFO", "limit page through one list"),
        # A filter of another list.
        ({"items": "media", "track": "V1"}, "VIDEO_INFO", "which takes bin, search"),
        ({"items": "media", "track": "V1"}, "VIDEO_INFO", "track goes with items=clips"),
        ({"items": "clips", "bin": "b1"}, "VIDEO_INFO", "bin goes with items=media"),
        ({"items": "bins", "timeline": "t1"}, "VIDEO_INFO", "timeline goes with items=clips"),
        (
            {"items": "timelines", "range": {"from": 0, "to": 10}},
            "VIDEO_INFO",
            "range goes with items=clips",
        ),
        ({"items": "clips", "scope": "audio"}, "VIDEO_INFO", "give one of them in a call"),
        # What is not there, with what is.
        ({"items": "clips", "track": "V9"}, "VIDEO_INFO", "its tracks are V1, A1"),
        ({"items": "media", "bin": "b9"}, "VIDEO_INFO", "for media in no bin, or one of b1, b2"),
        ({"items": "clips", "timeline": "t9"}, "VIDEO_MISSING", "there is no timeline t9"),
        # Frames that are none, and a text of nothing.
        (
            {"items": "clips", "range": {"from": 20, "to": 10}},
            "VIDEO_INFO",
            "to greater than from",
        ),
        ({"items": "clips", "search": "  "}, "VIDEO_INFO", "leave it out to list every item"),
        # What the arguments themselves do not take.
        ({"items": "clips", "limit": overview.PAGE_MOST + 1}, "INVALID_ARGS", "- limit:"),
        ({"items": "clips", "limit": 0}, "INVALID_ARGS", "- limit:"),
        ({"items": "clips", "offset": -1}, "INVALID_ARGS", "- offset:"),
        ({"items": "grades"}, "INVALID_ARGS", "- items:"),
        ({"items": "clips", "range": {"from": 0}}, "INVALID_ARGS", "- range.to:"),
    ]
    for asked, code, why in cases:
        refused = await desk.call("video_info", **asked)
        assert refused.error is not None, (asked, refused.text)
        assert refused.error.code == code, (asked, refused.text)
        assert why in refused.text, (asked, refused.text)
    # The clips of a project of several timelines are those of the one that is named.
    fake.project["timelines"].append({**timeline_of(), "id": "t2"})
    unnamed = await desk.call("video_info", items="clips")
    assert unnamed.error is not None
    assert unnamed.error.code == "VIDEO_AMBIGUOUS"
    assert "name a timeline" in unnamed.text
    assert result(await desk.call("video_info", items="clips", timeline="t2"))["total"] == 0


async def test_the_model_is_told_that_the_engine_is_too_old_and_what_to_do(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    fake.refusals["project.summary"] = {
        "code": -32601,
        "message": "there is no method project.summary",
    }
    for refused in (await desk.call("video_info"), await desk.call("video_info", items="clips")):
        assert refused.error is not None, refused.text
        assert refused.error.code == "VIDEO_ENGINE"
        for said in ("older than this agent", "build engine/", "update the desktop application"):
            assert said in refused.text, refused.text


def test_a_page_is_cut_where_it_is_asked_and_says_what_remains() -> None:
    assert overview.PAGE <= overview.PAGE_MOST
    asked = overview.Asked(items="clips", limit=overview.PAGE_MOST, offset=3)
    overview.checked(asked, scope=None, timeline="t1")
    shown, page = overview.sliced(list(range(10)), overview.Asked(items="bins", offset=8, limit=5))
    assert shown == [8, 9]
    assert page == {"total": 10, "offset": 8, "limit": 5, "remaining": 0, "next": None}
    shown, page = overview.sliced(list(range(10)), overview.Asked(items="bins", offset=2, limit=5))
    assert shown == [2, 3, 4, 5, 6]
    assert page == {"total": 10, "offset": 2, "limit": 5, "remaining": 3, "next": {"offset": 7}}
    with pytest.raises(overview.InfoError, match=f"limit is from 1 to {overview.PAGE_MOST}"):
        overview.checked(
            overview.Asked(items="media", limit=overview.PAGE_MOST + 1), scope=None, timeline=None
        )
    with pytest.raises(overview.InfoError, match="offset is 0 or more"):
        overview.checked(overview.Asked(items="media", offset=-1), scope=None, timeline=None)


async def test_the_description_of_the_tool_says_the_rule_and_the_arguments_of_a_page(
    studio: tuple[Desk, Fake],
) -> None:
    desk, _fake = studio
    schema = desk.tools.registry["video_info"].schema
    for word in (
        f"at most {overview.SMALL_CLIPS} clips and cues",
        f"{overview.SMALL_MEDIA} media",
        "view=overview",
        "items=clips",
        "items=media",
        "next.offset",
        "starts_at",
    ):
        assert word in schema.description, word
    properties = cast("dict[str, Any]", schema.parameters["properties"])
    assert {"items", "track", "range", "search", "bin", "offset", "limit"} <= set(properties)
    assert str(overview.PAGE_MOST) in json.dumps(properties["limit"])
