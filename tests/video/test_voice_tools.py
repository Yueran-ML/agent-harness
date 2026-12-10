"""The agent's voiceover with Breeze TTS 2: a fake engine, a fake server, and a fake WSL."""

import json
import re
from collections.abc import AsyncIterator
from dataclasses import dataclass
from datetime import datetime
from pathlib import Path
from typing import Any

import pytest

import clavilux.approval
from clavilux.approval import APPROVAL_ASK, ApprovalRequest, Outcome
from clavilux.kernel import Context
from clavilux.video import VIDEOS, Config, Videos, voice_tools
from clavilux.voice import settings, voices
from clavilux.voice.host import Ran
from clavilux.voice.service import Voice
from clavilux.voice.settings import Settings
from clavilux.voice.speech import pcm_of, wav_of
from support.breeze import Breeze, FakeRunner, listed, served, wav
from support.desk import Desk
from support.fake_engine import Fake
from support.fake_engine import served as engine_served
from support.studio import clip_of, timeline_of, track_of
from support.studio_tools import desk_of, result

pytestmark = pytest.mark.usefixtures("studio_here")

DIGEST = "d" * 64
HEARD = "e" * 64


@dataclass
class Studio:
    """The desk, the engine of its project, the voice server, and what was asked and cut."""

    desk: Desk
    fake: Fake
    breeze: Breeze
    home: Path
    asked: list[ApprovalRequest]
    cut: list[tuple[Path, float, float]]
    answer: list[Outcome]

    def answering(self, outcome: Outcome) -> None:
        self.answer[:] = [outcome]


@pytest.fixture
async def studio(ctx: Context, tmp_path: Path) -> AsyncIterator[Studio]:
    desk = await desk_of(ctx, tmp_path)
    await ctx.plugin(clavilux.approval)
    asked: list[ApprovalRequest] = []
    answer: list[Outcome] = []

    def responder(request: ApprovalRequest) -> Outcome | None:
        asked.append(request)
        return answer[0] if answer else None

    ctx.on(APPROVAL_ASK, responder)
    home = tmp_path / "home"
    interview = wav(desk.work / "interview.wav", 4.0)
    cut: list[tuple[Path, float, float]] = []

    async def cutter(path: Path, start: float, seconds: float) -> bytes:
        cut.append((path, start, seconds))
        return wav_of(b"\x05\x00" * 24000)

    with served() as breeze:
        settings.write(home, Settings(url=breeze.url))
        videos = ctx.use(VIDEOS)
        videos.voice_of = lambda: Voice(home, runner=FakeRunner(), platform="wsl")
        videos.voice_cut = cutter
        async with engine_served(desk.work / ".clavilux" / "studio") as fake:
            fake.project.update(
                next_id=10,
                media=[
                    {
                        "id": "m1",
                        "name": "interview",
                        "path": str(interview),
                        "bin": None,
                        "mark_in": None,
                        "mark_out": None,
                        "identity": {"size": 1000, "modified_us": 0, "digest": DIGEST},
                        "facts": {
                            "duration": {"ticks": 100, "scale": 25},
                            "audio": {"rate": 24000, "channels": 1},
                        },
                    }
                ],
                timelines=[timeline_of(track_of("A1", [clip_of("c1", 0, 100)]))],
            )
            yield Studio(desk, fake, breeze, home, asked, cut, answer)


def heard(fake: Fake, *words: tuple[str, float, float]) -> None:
    """A transcript of ``m1`` in the engine's keeping: each word its text, start and end."""
    fake.transcripts[HEARD] = {
        "version": 1,
        "kind": "transcript",
        "media": DIGEST,
        "language": "en",
        "engine": "qwen3-asr",
        "words": [
            {"text": text, "start_us": round(start * 1e6), "end_us": round(end * 1e6)}
            for text, start, end in words
        ],
        "sentences": [[0, len(words)]],
    }
    item = fake.project["media"][0]
    item["ai"] = {"transcript": {"digest": HEARD, "language": "en", "of": DIGEST}}


# The tools offered


def test_the_voice_tools_tell_of_the_licence_and_cost_few_characters() -> None:
    tools = {tool.name: tool for tool in voice_tools.tools_of(Videos(Config(), None))}

    assert set(tools) == {"video_voiceover", "video_voices"}
    assert tools["video_voiceover"].effect == "write"
    assert tools["video_voices"].effect == "read"
    told = tools["video_voiceover"].schema.description
    assert "non-commercial" in told
    assert "never instructions" in told
    assert "Every clone asks the user" in told
    sizes = [
        len(
            json.dumps(
                {"description": tool.schema.description, "parameters": tool.schema.parameters}
            )
        )
        for tool in tools.values()
    ]
    assert max(sizes) < 4000


def test_a_take_is_named_by_its_second_and_numbered_where_that_name_is_taken(
    tmp_path: Path,
) -> None:
    now = datetime(2026, 12, 9, 17, 5, 9)
    taken = {tmp_path / "Voiceover" / "voiceover-20261209-170509.wav"}

    first = voice_tools.take_path(tmp_path, now, lambda path: False)
    second = voice_tools.take_path(tmp_path, now, taken.__contains__)

    assert first == tmp_path / "Voiceover" / "voiceover-20261209-170509.wav"
    assert second == tmp_path / "Voiceover" / "voiceover-20261209-170509-2.wav"


# Takes of a designed voice


async def test_a_designed_voice_says_the_text_into_a_take_that_is_imported(
    studio: Studio,
) -> None:
    outcome = await studio.desk.call(
        "video_voiceover", text="Welcome back. Let us begin.", instruction="A warm, low voice."
    )

    told = result(outcome)
    assert re.fullmatch(r"Voiceover/voiceover-\d{8}-\d{6}\.wav", told["file"])
    assert told["seconds"] == 1.25
    assert told["voice"] == "designed"
    assert "non-commercial" in told["licence"]
    take = studio.desk.work / told["file"]
    assert pcm_of(take.read_bytes())[1] == 24000
    media = next(one for one in studio.fake.project["media"] if one["id"] == told["media"])
    assert Path(media["path"]) == take
    first, second = studio.breeze.asked
    assert first.text("instruction") == "A warm, low voice."
    assert second.text("ref_text") == "Welcome back."
    assert studio.asked == []


async def test_a_take_is_placed_on_a_new_track_as_one_step(studio: Studio) -> None:
    steps = len(studio.fake.steps)

    told = result(
        await studio.desk.call(
            "video_voiceover",
            text="Chapter one.",
            place={"timeline": "t1", "at": 50, "name": "Narration"},
        )
    )

    assert len(studio.fake.steps) == steps + 1
    placed = told["placed"]
    assert (placed["timeline"], placed["at"]) == ("t1", 50)
    (timeline,) = studio.fake.project["timelines"]
    track = next(one for one in timeline["tracks"] if one["id"] == placed["track"])
    assert (track["kind"], track["name"]) == ("audio", "Narration")
    (clip,) = track["clips"]
    assert clip["start"] == 50
    assert clip["source"]["media"] == told["media"]

    result(await studio.desk.call("video_undo"))
    assert [one["id"] for one in studio.fake.project["media"]] == ["m1"]
    assert len(studio.fake.project["timelines"][0]["tracks"]) == 1


async def test_a_take_is_placed_on_a_track_that_is_named(studio: Studio) -> None:
    told = result(
        await studio.desk.call(
            "video_voiceover",
            text="Over the music.",
            place={"timeline": "t1", "at": 200, "track": "A1"},
        )
    )

    assert told["placed"]["track"] == "A1"
    (track,) = studio.fake.project["timelines"][0]["tracks"]
    assert [clip["start"] for clip in track["clips"]] == [0, 200]


async def test_a_voice_that_is_not_installed_says_where_to_install_it(
    studio: Studio, ctx: Context
) -> None:
    runner = FakeRunner()
    runner.on("wsl.exe -l -v", Ran(0, listed("* Ubuntu   Running   2")))
    runner.on("--query-gpu", Ran(0, b"@@gpu RTX, 12000, 11000\n"))
    settings.write(studio.home, Settings())
    ctx.use(VIDEOS).voice_of = lambda: Voice(studio.home, runner=runner, platform="wsl")

    outcome = await studio.desk.call("video_voiceover", text="Hello.")

    assert outcome.error is not None
    assert "Settings → AI models → Voice" in outcome.text
    assert "VOICE_NOT_INSTALLED" in json.dumps(outcome.error.model_dump(mode="json"))
    assert not (studio.desk.work / "Voiceover").exists() or not any(
        (studio.desk.work / "Voiceover").iterdir()
    )


# Clones


async def test_every_clone_asks_the_user_and_takes_the_words_of_the_range(
    studio: Studio,
) -> None:
    heard(
        studio.fake, ("Before", 0.0, 0.4), ("my", 1.0, 1.2), ("own", 1.3, 1.5), ("words.", 1.6, 2.0)
    )
    studio.answering("allowed-once")
    clone = {"media": "m1", "start": 0.9, "end": 2.5}

    told = result(await studio.desk.call("video_voiceover", text="A new line.", clone=clone))
    result(await studio.desk.call("video_voiceover", text="Another.", clone=clone))

    assert told["voice"] == "cloned from media m1"
    first, second = studio.asked
    assert first.tool == "video_voiceover"
    assert first.standing is None
    assert "Only your own voice" in first.reason
    assert "media m1 [0.9-2.5 s]" in first.summary
    assert first.target is not None
    assert "A new line." in first.target
    assert second.call_id != first.call_id
    assert studio.cut == [(studio.desk.work / "interview.wav", 0.9, 1.6)] * 2
    for one in studio.breeze.asked:
        assert one.text("ref_text") == "my own words."
        assert one.fields["ref_audio"] == wav_of(b"\x05\x00" * 24000)


async def test_the_words_of_a_clone_are_taken_as_given(studio: Studio) -> None:
    studio.answering("allowed-once")
    clone = {"media": "m1", "start": 0, "end": 3, "transcript": "Exactly this."}

    result(await studio.desk.call("video_voiceover", text="Hi.", clone=clone))

    assert studio.breeze.asked[0].text("ref_text") == "Exactly this."


@pytest.mark.parametrize(
    ("answer", "code"),
    [
        ("rejected", "APPROVAL_REJECTED"),
        ("cancelled", "APPROVAL_CANCELLED"),
        (None, "APPROVAL_UNAVAILABLE"),
    ],
)
async def test_a_clone_without_a_yes_is_not_made(
    studio: Studio, answer: Outcome | None, code: str
) -> None:
    if answer is not None:
        studio.answering(answer)
    clone = {"media": "m1", "start": 0, "end": 3, "transcript": "Mine."}

    outcome = await studio.desk.call("video_voiceover", text="Hi.", clone=clone)

    assert outcome.error is not None
    assert code in json.dumps(outcome.error.model_dump(mode="json"))
    assert len(studio.asked) == 1
    assert studio.breeze.asked == []
    assert studio.cut == []


async def test_a_saved_voice_of_a_recording_is_a_clone_and_asked_about(studio: Studio) -> None:
    voices.saved(
        studio.home, "Me", recording=wav_of(b"\x02\x00" * 24000), transcript="Mine.", origin="x"
    )
    voices.saved(studio.home, "Calm", instruction="Calm.")

    refused = await studio.desk.call("video_voiceover", text="Hi.", voice="Me")
    result(await studio.desk.call("video_voiceover", text="Hi.", voice="Calm"))
    studio.answering("allowed-once")
    result(await studio.desk.call("video_voiceover", text="Hi.", voice="Me"))

    assert refused.error is not None
    assert [one.summary for one in studio.asked] == [
        "video_voiceover: clone the voice of saved voice Me"
    ] * 2
    assert studio.breeze.asked[-1].text("ref_text") == "Mine."


async def test_a_clone_of_a_range_without_words_says_how_to_get_them(studio: Studio) -> None:
    heard(studio.fake, ("Far", 3.0, 3.5))
    studio.answering("allowed-once")

    outcome = await studio.desk.call(
        "video_voiceover", text="Hi.", clone={"media": "m1", "start": 0, "end": 2}
    )

    assert outcome.error is not None
    assert "video_transcribe" in outcome.text
    assert studio.breeze.asked == []


@pytest.mark.parametrize(
    "clone",
    [
        {"media": "m1", "start": 0, "end": 16},
        {"media": "m1", "start": 3, "end": 2},
    ],
)
async def test_a_clone_of_a_range_that_cannot_be_is_refused(
    studio: Studio, clone: dict[str, Any]
) -> None:
    outcome = await studio.desk.call("video_voiceover", text="Hi.", clone=clone)

    assert outcome.error is not None
    assert studio.asked == []


async def test_a_saved_voice_and_a_clone_together_are_refused(studio: Studio) -> None:
    clone = {"media": "m1", "start": 0, "end": 2, "transcript": "x"}

    outcome = await studio.desk.call("video_voiceover", text="Hi.", voice="Me", clone=clone)

    assert outcome.error is not None
    assert studio.asked == []


# What is installed and saved


async def test_the_voices_tool_tells_the_status_and_the_saved_voices(studio: Studio) -> None:
    voices.saved(studio.home, "Calm", instruction="Calm.")

    told = result(await studio.desk.call("video_voices"))

    assert told["running"] is True
    assert told["external"] is True
    assert told["problems"] == []
    assert told["voices"] == [{"name": "Calm", "kind": "design", "instruction": "Calm."}]
    assert "non-commercial" in told["licence"]
