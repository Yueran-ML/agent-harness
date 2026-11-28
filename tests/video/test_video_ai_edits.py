"""The operations of the AI features of video are written as the engine reads them (PROTOCOL.md,
"Operations of video AI"): each is one of the protocol with the fields that its row names, a
setting left out is not written and one taken away is ``null``, the edits that changed write their
new fields only where they are given, the agent fills the timeline of those that name one, and
each is written as the engine writes it in its examples."""

import json
import re
from collections.abc import Mapping
from pathlib import Path
from typing import Any, cast

from columbina.video import editing, edits

ROOT = Path(__file__).resolve().parents[2]
PROTOCOL = (ROOT / "engine" / "PROTOCOL.md").read_text(encoding="utf-8")
EXAMPLES = ROOT / "engine" / "crates" / "model" / "tests" / "data" / "ops-examples.json"

HASH = "a" * 64

NEW_OPERATIONS = {
    "set_media_ai", "set_clip_ai", "set_project_ai", "set_speaker", "set_person", "add_smart_bin",
    "remove_smart_bin", "set_smart_bin", "set_track_ai",
}  # fmt: skip
"""The nine operations of the AI features of video."""

OF_A_TIMELINE = {"set_clip_ai", "set_track_ai"}
"""Those of them that name a timeline, which the agent's ``video_edit`` fills."""


def _rows(header: str) -> dict[str, str]:
    """The rows of the tables of the protocol whose header matches ``header``: each name in the
    first column, and its second cell."""
    rows: dict[str, str] = {}
    lines = PROTOCOL.splitlines()
    for at, line in enumerate(lines):
        if not re.match(header, line.strip()):
            continue
        for row in lines[at + 2 :]:
            if not row.startswith("|"):
                break
            cells = [cell.strip() for cell in re.split(r"(?<!\\)\|", row.strip()[1:-1])]
            for name in re.findall(r"`([^`]+)`", cells[0]):
                rows[name] = cells[1]
    return rows


OPERATIONS = _rows(r"^\| op \| fields( \| inverse)? \|$")
EDITS = _rows(r"^\| edit \| fields( besides timeline)? \| behavior \|$")


def _fields_of(row: str) -> set[str]:
    """The fields that a row names: `` `index?` ``, `` `speakers` (whole) ``."""
    return {re.split(r"[?: ]", quote, maxsplit=1)[0] for quote in re.findall(r"`([^`]+)`", row)}


def _written() -> list[dict[str, Any]]:
    """Each operation of the AI features of video, as the builders write them."""
    rules = [{"field": "transcript", "test": "contains", "value": "budget"}]
    style = {
        "size": 0.06, "color": "#ffffffff", "highlight": "#ffd400ff", "x": 0.5, "y": 0.88,
        "align": "center", "animation": "word_highlight",
    }  # fmt: skip
    return [
        edits.set_media_ai(
            "m1",
            transcript={"digest": HASH, "language": "en", "engine": "whisper", "of": HASH},
            people=["pe-0a1b2c3d"],
            sound={"category": "dialogue", "model": "yamnet/1"},
            beats={"digest": HASH, "bpm": 120.0, "meter": 4, "model": "beat_this/1"},
            super_scale={"factor": 2, "sharpness": 0.5, "noise": 0.5},
            scaled=None,
        ),
        edits.set_clip_ai("t1", "c1", motion={"estimation": "speed_warp_better"}, sound=None),
        edits.set_project_ai(
            speakers=[{"id": "sp-1a2b3c4d", "name": "Host"}],
            voices=HASH,
            people=[{"id": "pe-0a1b2c3d", "name": "Ada", "role": "Host"}],
            faces=None,
            subtitles={
                "max_line": 42,
                "min_duration_ms": 1000,
                "max_per_second": 20,
                "lines": 2,
                "gap_frames": 2,
                "language": "en",
            },
            speaker_detection=True,
            auto_bins={"people": True, "sound": False},
            frame_interpolation={"motion": "enhanced_better", "range": "large"},
            output_super_scale={"mode": "auto", "sharpness": 0.5, "noise": 0.0},
        ),
        edits.set_speaker("sp-1a2b3c4d", "Host"),
        edits.set_person("pe-0a1b2c3d", name="Ada", role="Host"),
        edits.add_smart_bin("Interviews", rules, id="$talk", match_all=False, index=0),
        edits.remove_smart_bin("f9"),
        edits.set_smart_bin("f9", name="Talks", match_all=True, rules=rules),
        edits.set_track_ai("t1", "S1", caption_style=style),
        edits.set_track_ai("t1", "A1", category="dialogue"),
    ]


def test_every_operation_of_video_ai_is_of_the_protocol_with_the_fields_of_its_row() -> None:
    written = _written()
    assert {one["op"] for one in written} == NEW_OPERATIONS
    assert len({one["op"] for one in written}) == 9
    wrong: list[str] = []
    for one in written:
        name = one["op"]
        assert name in OPERATIONS, name
        taken = _fields_of(OPERATIONS[name]) | {"op"}
        wrong += [f"{name}: {key}" for key in one if key not in taken]
    assert wrong == []
    # And every builder is one that the module gives.
    assert set(edits.__all__) >= NEW_OPERATIONS | {"CueWord", "TrackCategory"}


def test_a_setting_left_out_is_not_written_and_one_taken_away_is_null() -> None:
    assert edits.set_media_ai("m1", transcript=None, people=[]) == {
        "op": "set_media_ai",
        "id": "m1",
        "transcript": None,
        "people": [],
    }
    sound = {"category": "music", "labels": ["Music"], "model": "manual"}
    assert edits.set_media_ai("m1", sound=sound) == {
        "op": "set_media_ai",
        "id": "m1",
        "sound": sound,
    }
    # Nothing given is written as nothing, which the engine refuses as `empty`.
    assert edits.set_media_ai("m1") == {"op": "set_media_ai", "id": "m1"}
    assert edits.set_clip_ai("t1", "c2", sound=None) == {
        "op": "set_clip_ai",
        "timeline": "t1",
        "clip": "c2",
        "sound": None,
    }
    assert edits.set_project_ai(voices=None, faces=None, output_super_scale=None, speakers=[]) == {
        "op": "set_project_ai",
        "voices": None,
        "faces": None,
        "output_super_scale": None,
        "speakers": [],
    }
    assert edits.set_project_ai(speaker_detection=False) == {
        "op": "set_project_ai",
        "speaker_detection": False,
    }
    assert edits.set_track_ai("t1", "A1", category=None) == {
        "op": "set_track_ai",
        "timeline": "t1",
        "track": "A1",
        "category": None,
    }
    assert edits.set_track_ai("t1", "S1", caption_style=None) == {
        "op": "set_track_ai",
        "timeline": "t1",
        "track": "S1",
        "caption_style": None,
    }


def test_a_setting_given_whole_is_written_as_a_copy_of_its_own() -> None:
    motion = {"estimation": "standard_better", "range": "small"}
    written = edits.set_clip_ai("t1", "c1", motion=motion)
    motion["range"] = "large"
    assert written["motion"] == {"estimation": "standard_better", "range": "small"}
    speakers = [{"id": "sp-1a2b3c4d"}]
    told = edits.set_project_ai(speakers=speakers)
    speakers[0]["name"] = "Host"
    assert told["speakers"] == [{"id": "sp-1a2b3c4d"}]


def test_a_smart_bin_is_added_with_its_rules_and_matches_any_rule_only_where_it_is_asked() -> None:
    rules = [{"field": "people", "test": "is", "value": "Ada"}]
    assert edits.add_smart_bin("Ada", rules) == {
        "op": "add_smart_bin",
        "bin": {"id": "", "name": "Ada", "rules": rules},
    }
    assert edits.add_smart_bin("Ada", rules, id="$ada", match_all=False, index=2) == {
        "op": "add_smart_bin",
        "bin": {"id": "$ada", "name": "Ada", "all": False, "rules": rules},
        "index": 2,
    }
    assert edits.set_smart_bin("f9", match_all=True, rules=[]) == {
        "op": "set_smart_bin",
        "id": "f9",
        "all": True,
        "rules": [],
    }
    assert edits.set_smart_bin("f9", name="Talks") == {
        "op": "set_smart_bin",
        "id": "f9",
        "name": "Talks",
    }
    assert edits.remove_smart_bin("f9") == {"op": "remove_smart_bin", "id": "f9"}


def test_a_speaker_and_a_person_are_named_and_a_name_or_a_role_is_empty_for_none() -> None:
    assert edits.set_speaker("sp-1a2b3c4d", "") == {
        "op": "set_speaker",
        "id": "sp-1a2b3c4d",
        "name": "",
    }
    assert edits.set_person("pe-0a1b2c3d", role="Host") == {
        "op": "set_person",
        "id": "pe-0a1b2c3d",
        "role": "Host",
    }
    assert edits.set_person("pe-0a1b2c3d", name="") == {
        "op": "set_person",
        "id": "pe-0a1b2c3d",
        "name": "",
    }


def test_a_smooth_cut_and_the_words_of_a_subtitle_are_written_only_where_they_are_given() -> None:
    smooth = {"mode": "faster", "speed_warp": False}
    assert edits.set_transition("t1", "x1", kind="smooth_cut", smooth=smooth) == {
        "edit": "set_transition",
        "timeline": "t1",
        "id": "x1",
        "kind": "smooth_cut",
        "smooth": smooth,
    }
    assert edits.set_transition("t1", "x1", smooth=None)["smooth"] is None
    assert "smooth" not in edits.set_transition("t1", "x1", length=25)
    words = [edits.CueWord.of(0, 5, 0, 6), edits.CueWord.of(6, 11, 6, 4)]
    assert edits.set_cue("t1", "q1", words=words) == {
        "edit": "set_cue",
        "timeline": "t1",
        "id": "q1",
        "words": [
            {"from": 0, "to": 5, "at": 0, "length": 6},
            {"from": 6, "to": 11, "at": 6, "length": 4},
        ],
    }
    # A text given alone takes the words away in the engine, and writes none here.
    assert edits.set_cue("t1", "q1", text="Hello there") == {
        "edit": "set_cue",
        "timeline": "t1",
        "id": "q1",
        "text": "Hello there",
    }
    assert edits.set_cue("t1", "q1", words=[])["words"] == []
    items = [
        edits.CueItem(start=0, length=10, text="Hello world", words=words),
        edits.CueItem(start=10, length=5, text="Again"),
    ]
    written = edits.cues_from("t1", "S1", items)["items"]
    assert written == [
        {
            "start": 0,
            "length": 10,
            "text": "Hello world",
            "words": [
                {"from": 0, "to": 5, "at": 0, "length": 6},
                {"from": 6, "to": 11, "at": 6, "length": 4},
            ],
        },
        {"start": 10, "length": 5, "text": "Again"},
    ]


def test_the_rows_of_the_operations_and_edits_that_changed_name_their_new_fields() -> None:
    assert "smooth" in _fields_of(OPERATIONS["set_transition"])
    assert "words" in _fields_of(OPERATIONS["set_cue"])
    assert "`words`" in OPERATIONS["add_cue"]
    assert "smooth" in _fields_of(EDITS["set_transition"])
    assert "words" in _fields_of(EDITS["set_cue"])
    assert "words?" in EDITS["cues_from"]
    # Each changed operation and edit has one row: a second of one name would take its place.
    for name in ("set_transition", "add_cue", "set_cue"):
        assert len(re.findall(rf"^\| `{name}` \|", PROTOCOL, flags=re.MULTILINE)) == 2, name
    assert len(re.findall(r"^\| `cues_from` \|", PROTOCOL, flags=re.MULTILINE)) == 1
    written = [
        edits.set_transition("t1", "x1", kind="smooth_cut", smooth={"mode": "better"}),
        edits.set_cue("t1", "q1", start=1, words=[edits.CueWord.of(0, 1, 0, 1)]),
        edits.cues_from("t1", "S1", [edits.CueItem(start=0, length=1, text="a")]),
    ]
    wrong: list[str] = []
    for one in written:
        name = one["edit"]
        taken = _fields_of(EDITS[name]) | {"edit", "timeline"}
        wrong += [f"{name}: {key}" for key in one if key not in taken]
    assert wrong == []


def test_a_subtitle_cut_short_by_untangling_loses_its_words_and_a_whole_one_keeps_them() -> None:
    first = [edits.CueWord.of(0, 1, 0, 8)]
    second = [edits.CueWord.of(0, 1, 2, 3)]
    kept = edits.untangled(
        [
            edits.CueItem(start=10, length=5, text="b", words=second),
            edits.CueItem(start=0, length=12, text="a", words=first),
        ]
    )
    assert [(one.start, one.length, one.text, one.words) for one in kept] == [
        (0, 10, "a", None),
        (10, 5, "b", second),
    ]


def test_the_agent_fills_the_timeline_of_the_operations_of_a_clip_and_a_track() -> None:
    filled = editing._TIMELINE_OPERATIONS  # pyright: ignore[reportPrivateUsage]
    assert filled >= OF_A_TIMELINE
    assert (NEW_OPERATIONS - OF_A_TIMELINE).isdisjoint(filled)
    for name in NEW_OPERATIONS:
        assert ("`timeline`" in OPERATIONS[name]) == (name in OF_A_TIMELINE), name
    batch = [
        {"op": "set_clip_ai", "clip": "c1", "motion": None},
        {"op": "set_track_ai", "track": "A1", "category": "music"},
        {"op": "set_speaker", "id": "sp-1a2b3c4d", "name": "Host"},
    ]
    editing._filled(batch, "t2")  # pyright: ignore[reportPrivateUsage]
    assert [one.get("timeline") for one in batch] == ["t2", "t2", None]


def _rebuilt(op: Mapping[str, Any]) -> dict[str, Any]:
    """An operation of the examples of the engine, written again by its builder."""
    rest = {key: value for key, value in op.items() if key not in {"op", "id", "timeline"}}
    match op["op"]:
        case "set_media_ai":
            return edits.set_media_ai(op["id"], **rest)
        case "set_clip_ai":
            del rest["clip"]
            return edits.set_clip_ai(op["timeline"], op["clip"], **rest)
        case "set_project_ai":
            return edits.set_project_ai(**rest)
        case "set_speaker":
            return edits.set_speaker(op["id"], op["name"])
        case "set_person":
            return edits.set_person(op["id"], name=op.get("name"), role=op.get("role"))
        case "add_smart_bin":
            bin_ = cast("Mapping[str, Any]", op["bin"])
            return edits.add_smart_bin(
                bin_["name"],
                bin_["rules"],
                id=bin_["id"],
                match_all=bin_.get("all", True),
                index=op.get("index"),
            )
        case "remove_smart_bin":
            return edits.remove_smart_bin(op["id"])
        case "set_smart_bin":
            return edits.set_smart_bin(
                op["id"], name=op.get("name"), match_all=op.get("all"), rules=op.get("rules")
            )
        case "set_track_ai":
            del rest["track"]
            return edits.set_track_ai(op["timeline"], op["track"], **rest)
        case other:
            raise AssertionError(f"{other} is no operation of the AI features of video")


def test_each_operation_of_video_ai_is_written_as_the_engine_writes_it_in_its_examples() -> None:
    examples = cast("list[dict[str, Any]]", json.loads(EXAMPLES.read_text(encoding="utf-8")))
    seen: set[str] = set()
    for example in examples:
        op = cast("dict[str, Any]", example["op"])
        if op["op"] not in NEW_OPERATIONS:
            continue
        seen.add(op["op"])
        # The engine writes the place that `add_smart_bin` was not given as null.
        given = {key: value for key, value in op.items() if key != "index" or value is not None}
        assert _rebuilt(op) == given, example["name"]
        # Its inverse is one of the protocol too, as the engine writes it.
        inverse = cast("dict[str, Any]", example["inverse"])
        assert inverse["op"] in OPERATIONS, example["name"]
    assert seen == NEW_OPERATIONS
