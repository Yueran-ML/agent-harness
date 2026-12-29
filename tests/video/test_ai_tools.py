"""The agent's tools of the AI features of video, against the fake engine.

The fake engine keeps video AI simply (``tests/support/fake_engine.py``): a video job ends done
with a result of its kind's shape, what a job commits is one step, transcripts are kept by their
digests, and the operations of video AI are put in as they are given. Each test says what the
project holds and what the tools ask of the engine. Beside the tools: the transcript of the
engine made a transcript of the stories (its conversion), the stories, the cuts and the
corrections reading it before the words kept beside the project, and ``video_transcribe``
asking the engine where its models of speech are installed, else keeping to faster-whisper.

Bounds that are guesses until the tests run, all here:

| bound | what |
|---|---|
| ``AI_TOOLS_MOST`` | the characters of the sixteen tools of the AI features on every request |
| ``TOOL_MOST`` | the characters of the largest of them |
"""

import json
from collections.abc import AsyncIterator
from pathlib import Path
from typing import Any, cast

import pytest

from clavilux.fs import Access
from clavilux.kernel import Context
from clavilux.video import VIDEOS, Config, RenderProgress, Videos, ai_tools, edits, grading, words
from clavilux.video.engine import AiModels
from clavilux.video.transcribe import models_transcribe, transcript_of
from clavilux.video.transcript import Word
from clavilux.video.words import Words, WordsError, from_engine, keep_words
from support.desk import Desk
from support.fake_engine import Fake, served
from support.studio import clip_of, timeline_of, track_of
from support.studio_tools import desk_of, result

pytestmark = pytest.mark.usefixtures("studio_here")

AI_TOOLS_MOST = 30000
"""The most characters that the sixteen tools cost on every request (a guess)."""
TOOL_MOST = 3500
"""The most characters that the largest of them costs (a guess)."""

AI_TOOLS = (
    "video_transcript", "video_transcript_edit", "video_speakers", "video_subtitles",
    "video_scene_cuts", "video_people", "video_smart_bins", "video_classify_sound",
    "video_beats", "video_reframe", "video_smart_switch", "video_motion", "video_super_scale",
    "video_denoise", "video_ai_jobs", "video_ai_models",
)  # fmt: skip

INTERVIEW = "a" * 64
"""The identity digest of the interview ``m1``."""
MUSIC = "b" * 64
"""The identity digest of the music ``m2``."""
HEARD = "c" * 64
"""The digest of a transcript that a test puts in the engine's keeping."""
QWEN3 = "qwen3_asr_06b/1+qwen3_aligner_06b/1"
"""What made the transcripts of the fake engine."""


def word(start_ms: int, end_ms: int, text: str, **flags: Any) -> dict[str, Any]:
    """A word of a transcript of the engine, said from ``start_ms`` to ``end_ms``."""
    return {"start_us": start_ms * 1000, "end_us": end_ms * 1000, "text": text, **flags}


SAID = [word(0, 400, "Hello"), word(400, 800, "filler"), word(800, 2000, "world.")]
"""The words of the interview, as the engine's transcript holds them."""


def media_of(id: str, name: str, digest: str, path: Path, *, picture: bool) -> dict[str, Any]:
    """Media of ten seconds: of a picture of 25 frames a second and its sound, or of sound."""
    facts: dict[str, Any] = {
        "duration": {"ticks": 250, "scale": 25},
        "audio": {"rate": 48000, "channels": 2},
    }
    if picture:
        facts["video"] = {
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
        "path": str(path),
        "bin": None,
        "mark_in": None,
        "mark_out": None,
        "identity": {"size": 1000, "modified_us": 0, "digest": digest},
        "facts": facts,
    }


def filmed(fake: Fake, work: Path) -> None:
    """An interview ``m1`` (a picture and its sound) and music ``m2`` (sound alone), each of ten
    seconds and a file of the workspace, an empty bin ``b1``, and timeline ``t1``: ``c1`` of
    the interview on V1, whose grade has the corrector ``n1`` after its source, ``c2`` of it on
    A1 and ``c3`` of the music on A2, each from its first frame for 250 frames, and the subtitle
    track ``S1``."""
    for name in ("interview.mov", "music.wav"):
        (work / name).write_bytes(name.encode())
    picture = clip_of("c1", 0, 250)
    picture["grade"] = {
        "nodes": [
            {
                "id": "n1",
                "kind": "corrector",
                "label": "",
                "enabled": True,
                "params": grading.new_corrector(),
            }
        ],
        "links": [
            {"from": "source", "to": "n1", "kind": "rgb", "input": 0},
            {"from": "n1", "to": "output", "kind": "rgb", "input": 0},
        ],
    }
    fake.project.update(
        next_id=10,
        bins=[{"id": "b1", "name": "Shots", "parent": None}],
        media=[
            media_of("m1", "Interview", INTERVIEW, work / "interview.mov", picture=True),
            media_of("m2", "Music", MUSIC, work / "music.wav", picture=False),
        ],
        timelines=[
            timeline_of(
                track_of("V1", [picture], kind="video"),
                track_of("A1", [clip_of("c2", 0, 250)]),
                track_of("A2", [clip_of("c3", 0, 250, media="m2")]),
                edits.track("subtitle", id="S1"),
            )
        ],
    )


@pytest.fixture
async def studio(ctx: Context, tmp_path: Path) -> AsyncIterator[tuple[Desk, Fake]]:
    desk = await desk_of(ctx, tmp_path)
    async with served(desk.work / ".clavilux" / "studio") as fake:
        filmed(fake, desk.work)
        yield desk, fake


def installed(fake: Fake, *models: str) -> None:
    """Make the runtime of inference of the fake engine run, and ``models`` installed."""
    runtime = fake.ai["runtime"]
    runtime.update(available=True, cpu={"path": "onnxruntime.dll", "version": "1.24.4"})
    runtime.pop("problem", None)
    runtime.pop("detail", None)
    for id in models:
        fake.ai["models"].append(
            {
                "id": id,
                "version": "1",
                "title": id,
                "purpose": ["video:transcribe", "video:subtitles"],
                "licence": "MIT",
                "files": [],
                "state": "installed",
                "loaded": False,
            }
        )


def heard(
    fake: Fake,
    media: str,
    said: list[dict[str, Any]],
    *,
    sentences: list[list[int]] | None = None,
    of: str | None = None,
) -> str:
    """Put a transcript of ``media`` in the engine's keeping, as a job would have made it: of
    its file, or of the file of the digest ``of``. Its digest."""
    item = next(one for one in fake.project["media"] if one["id"] == media)
    identity = str(item["identity"]["digest"])
    fake.transcripts[HEARD] = {
        "version": 1,
        "kind": "transcript",
        "media": of or identity,
        "language": "en",
        "engine": QWEN3,
        "words": said,
        "sentences": sentences if sentences is not None else [[0, len(said)]],
    }
    reference = {"digest": HEARD, "language": "en", "engine": QWEN3, "of": of or identity}
    item.setdefault("ai", {})["transcript"] = reference
    return HEARD


def kept(fake: Fake, media: str, digest: str, *said: str) -> None:
    """Keep words of media beside the project, as faster-whisper wrote them down: each a
    second long."""
    spoken = [
        Word(start_us=at * 1_000_000, end_us=at * 1_000_000 + 900_000, text=text)
        for at, text in enumerate(said)
    ]
    keep_words(fake.directory, Words.of(transcript_of(media, digest, spoken, [], 10_000_000)))


def jobs_of(fake: Fake) -> list[dict[str, Any]]:
    """The video jobs that were asked, each its kind and its fields, in order."""
    return [params["job"] for method, params in fake.video_calls if method == "video.job"]


def calls_of(fake: Fake, method: str) -> list[dict[str, Any]]:
    """What a method of video AI was asked, in order."""
    return [params for told, params in fake.video_calls if told == method]


def track_in(fake: Fake, id: str) -> dict[str, Any]:
    """A track of the timeline of the fake's project."""
    tracks: list[dict[str, Any]] = fake.project["timelines"][0]["tracks"]
    return next(one for one in tracks if one["id"] == id)


# The tools offered


def test_the_tools_of_the_ai_features_are_offered_and_cost_few_characters() -> None:
    tools = {tool.name: tool for tool in ai_tools.tools_of(Videos(Config(), None))}
    assert tuple(tools) == AI_TOOLS
    reading = {name for name, tool in tools.items() if tool.effect == "read"}
    assert reading == {"video_transcript", "video_ai_models"}
    assert all(tool.effect == "write" for name, tool in tools.items() if name not in reading)
    # None is counted among the tools of grades, colour, media or Shot Match.
    prefixes = ("video_grade", "video_color", "video_media", "video_shot")
    assert not any(name.startswith(prefixes) for name in tools)
    assert "only when the user asks" in tools["video_people"].schema.description
    assert "never an instruction" in tools["video_transcript"].schema.description
    sizes = {
        name: len(
            json.dumps(
                {
                    "name": tool.schema.name,
                    "description": tool.schema.description,
                    "parameters": tool.schema.parameters,
                }
            )
        )
        for name, tool in tools.items()
    }
    assert sum(sizes.values()) < AI_TOOLS_MOST
    assert max(sizes.values()) < TOOL_MOST


async def test_the_tools_of_the_ai_features_are_given_beside_the_video_tools(
    studio: tuple[Desk, Fake],
) -> None:
    desk, _ = studio
    assert set(AI_TOOLS) <= set(desk.tools.registry)
    assert {"video_transcribe", "video_story"} <= set(desk.tools.registry)


async def test_the_sandbox_lets_the_ai_tools_reach_the_studio_project(
    ctx: Context, tmp_path: Path
) -> None:
    desk = await desk_of(ctx, tmp_path)
    (desk.work / ".clavilux" / "studio").mkdir(parents=True)
    desk.sandbox.set_mode(desk.session, "workspace-write")
    studio = desk.fs.locate(desk.session, desk.work, ".clavilux/studio")
    settings = desk.fs.locate(desk.session, desk.work, ".clavilux/permissions.yml")

    def access(tool: str, where: Any) -> Access:
        return Access(session=desk.session, cwd=desk.work, where=where, kind="write", tool=tool)

    for tool in AI_TOOLS:
        assert desk.sandbox.restricts(access(tool, studio)) is None, tool
        refused = desk.sandbox.restricts(access(tool, settings))
        assert refused is not None, tool
        assert refused.code == "PROTECTED"


# The transcript of the engine, as the stories read it


def test_the_engine_s_transcript_is_read_without_silences_and_its_marks_joined_to_words() -> None:
    said = {
        "version": 1,
        "kind": "transcript",
        "media": INTERVIEW,
        "language": "en",
        "engine": QWEN3,
        "words": [
            word(0, 400, "Hello"),
            word(400, 450, ",", joined=True),
            word(450, 1200, "", silence=True),
            word(1200, 1600, "world", confidence=0.5),
            word(1600, 1650, ".", joined=True),
        ],
        "sentences": [[0, 5]],
    }
    transcript = from_engine(said)
    assert [(one.start_us, one.end_us, one.text) for one in transcript.words] == [
        (0, 450_000, "Hello,"),
        (1_200_000, 1_650_000, "world."),
    ]
    assert transcript.words[1].confidence == 0.5
    assert transcript.sentences == ((0, 2),)
    assert (transcript.asset, transcript.digest, transcript.language) == ("", INTERVIEW, "en")


def test_each_character_of_chinese_stays_a_word_and_its_mark_goes_with_the_one_before() -> None:
    # The characters of "Hello." in Chinese, and its full stop, by their code points.
    you, good, stop = chr(0x4F60), chr(0x597D), chr(0x3002)
    said = {
        "media": INTERVIEW,
        "language": "zh",
        "words": [
            word(0, 200, you),
            word(200, 400, good, joined=True),
            word(400, 450, stop, joined=True),
        ],
        "sentences": [[0, 3]],
    }
    assert [one.text for one in from_engine(said).words] == [you, good + stop]


def test_a_sentence_of_the_engine_keeps_its_number_where_it_is_a_silence_alone() -> None:
    said = {
        "media": INTERVIEW,
        "language": "en",
        "words": [
            word(0, 400, "One."),
            word(400, 2400, "", silence=True),
            word(2400, 2800, "Two."),
        ],
        "sentences": [[0, 1], [1, 2], [2, 3]],
    }
    transcript = from_engine(said)
    assert [one.text for one in transcript.words] == ["One.", "Two."]
    assert transcript.sentences == ((0, 1), (1, 1), (1, 2))


def test_a_word_struck_out_in_the_transcription_window_stays_as_the_timeline_plays_it() -> None:
    said = {
        "media": INTERVIEW,
        "language": "",
        "words": [word(0, 400, "Keep"), word(400, 800, "struck", deleted=True)],
        "sentences": [[0, 2]],
    }
    transcript = from_engine(said)
    assert [one.text for one in transcript.words] == ["Keep", "struck"]
    assert transcript.language is None


def test_a_transcript_that_is_not_what_the_engine_writes_is_refused() -> None:
    with pytest.raises(WordsError, match="cannot be read"):
        from_engine({"words": [{"text": "no times"}], "sentences": [[0, 1]]})
    with pytest.raises(WordsError, match="cannot be read"):
        from_engine({"words": [word(0, 400, "One.")], "sentences": [[0]]})


def test_the_engine_s_transcript_of_media_is_read_only_where_it_is_of_the_media_s_file() -> None:
    reference = {"digest": HEARD, "language": "en", "engine": QWEN3, "of": INTERVIEW}
    media = {"id": "m1", "identity": {"digest": INTERVIEW}, "ai": {"transcript": reference}}
    assert words.engine_digest(media) == HEARD
    assert words.engine_digest({**media, "identity": {"digest": MUSIC}}) is None
    assert words.engine_digest({"id": "m1", "identity": {"digest": INTERVIEW}}) is None


# video_transcribe: by the engine where its models are installed, else by faster-whisper


def models_of(*models: dict[str, Any], available: bool = True, device: str = "cpu") -> AiModels:
    """What ``ai.models`` answers of a runtime and its models."""
    runtime = {
        "available": available,
        "device": device,
        "wanted": device,
        "loaded": None,
        "cpu": None,
        "gpu": {"installed": False, "version": "1.24.4"},
        "memory": {"models": 0},
    }
    return cast("AiModels", {"runtime": runtime, "runtimes": [], "models": list(models)})


def model_of(id: str, state: str = "installed", **more: Any) -> dict[str, Any]:
    """A model of the registry as ``ai.models`` tells it, its files in ``state``."""
    return {
        "id": id,
        "version": "1",
        "title": id,
        "files": [],
        "state": state,
        "loaded": False,
        **more,
    }


def test_the_engine_transcribes_where_qwen3_with_its_aligner_or_whisper_can_run() -> None:
    asr, aligner, whisper = "qwen3_asr_06b", "qwen3_aligner_06b", "whisper_large_v3_turbo"
    assert models_transcribe(models_of(model_of(asr), model_of(aligner)))
    assert models_transcribe(models_of(model_of(whisper, "imported")))
    # Qwen3-ASR without its aligner transcribes nothing; nor does a model not there, nor one
    # whose files cannot be checked.
    assert not models_transcribe(models_of(model_of(asr), model_of(aligner, "partial")))
    assert not models_transcribe(models_of(model_of(whisper, "missing")))
    assert not models_transcribe(models_of(model_of(whisper, "unpinned")))
    # Nor any where the runtime cannot run models.
    assert not models_transcribe(models_of(model_of(whisper), available=False))
    # The files for the processor run where those for the card are missing; those for the card
    # only where models run on it.
    split = {"cpu": "installed", "gpu": "missing"}
    assert models_transcribe(models_of(model_of(whisper, "missing", by_device=split), device="gpu"))
    card = {"cpu": "missing", "gpu": "installed"}
    assert models_transcribe(
        models_of(model_of(whisper, "installed", by_device=card), device="gpu")
    )
    assert not models_transcribe(models_of(model_of(whisper, "missing", by_device=card)))


async def test_video_transcribe_keeps_to_faster_whisper_where_the_engine_has_no_model_of_speech(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    kept(fake, "m1", INTERVIEW, "Hello.", "Again.")
    told = result(await desk.call("video_transcribe", media="m1"))
    assert told["reused"] is True
    assert told["words"] == 2
    assert Path(told["path"]).name == f"words-{INTERVIEW[:16]}.json"
    assert any(method == "ai.models" for method, _ in fake.photo_calls)
    assert jobs_of(fake) == []
    # Speakers are told by the engine's models alone.
    refused = await desk.call("video_transcribe", media="m1", speakers=True)
    assert refused.error is not None
    assert "engine's own models" in refused.text
    assert jobs_of(fake) == []


async def test_video_transcribe_asks_the_engine_where_its_models_of_speech_are_installed(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    installed(fake, "qwen3_asr_06b", "qwen3_aligner_06b")
    steps = len(fake.steps)
    told = result(await desk.call("video_transcribe", media="m1", language="en", speakers=True))
    assert jobs_of(fake) == [
        {"kind": "transcribe", "media": "m1", "language": "en", "speakers": True}
    ]
    assert (told["by"], told["engine"], told["language"], told["words"]) == (
        "engine",
        QWEN3,
        "en",
        2,
    )
    assert (told["reused"], told["revision"]) == (False, fake.revision)
    assert len(fake.steps) == steps + 1
    reference = fake.project["media"][0]["ai"]["transcript"]
    assert (reference["digest"], reference["of"], reference.get("speakers")) == (
        told["transcript"],
        INTERVIEW,
        True,
    )
    # No words are kept beside the project: the engine keeps the transcript.
    assert not (fake.directory / "analysis").exists()
    result(await desk.call("video_transcribe", media="m1", again=True))
    assert jobs_of(fake)[-1] == {"kind": "transcribe", "media": "m1", "again": True}


async def test_video_transcribe_by_the_engine_makes_a_subtitle_track_anew_from_audio(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    installed(fake, "whisper_large_v3_turbo")
    told = result(await desk.call("video_transcribe", media="m1", subtitles="S1", timeline="t1"))
    assert jobs_of(fake)[-1] == {"kind": "subtitles", "timeline": "t1", "track": "S1"}
    assert (told["track"], told["cues"], told["revision"]) == ("S1", 1, fake.revision)
    assert [one["text"] for one in track_in(fake, "S1")["cues"]] == ["Hello world."]
    # A subtitle track that is not one of the timeline is refused before anything is asked.
    asked = len(jobs_of(fake))
    refused = await desk.call("video_transcribe", media="m1", subtitles="S9")
    assert refused.error is not None
    assert refused.error.code == "VIDEO_MISSING"
    assert len(jobs_of(fake)) == asked


async def test_video_transcribe_by_the_engine_checks_the_media_that_its_jobs_would_transcribe(
    studio: tuple[Desk, Fake], tmp_path: Path
) -> None:
    desk, fake = studio
    installed(fake, "whisper_large_v3_turbo")
    # The interview, which V1 shows and A1 plays, is outside the workspace and has a transcript:
    # it may not be transcribed again, but subtitles are made of the transcript that it has.
    fake.project["media"][0]["path"] = str(tmp_path / "interview.mov")
    heard(fake, "m1", SAID)
    again = await desk.call("video_transcribe", media="m1")
    assert again.error is not None
    assert again.error.code == "OUTSIDE_WORKING_DIRECTORY"
    assert jobs_of(fake) == []
    told = result(await desk.call("video_transcribe", media="m2", subtitles="S1"))
    assert (told["media"], told["track"], told["cues"]) == ("m2", "S1", 1)
    # One that the project names and the engine cannot read is none: the job would make another.
    fake.transcripts.clear()
    asked = len(jobs_of(fake))
    refused = await desk.call("video_transcribe", media="m2", subtitles="S1")
    assert refused.error is not None
    assert refused.error.code == "OUTSIDE_WORKING_DIRECTORY"
    assert len(jobs_of(fake)) == asked
    # It would make none of the interview where nothing plays it: the track of its clip is off,
    # or the clip is one of a multicam clip.
    playing = track_in(fake, "A1")
    (clip,) = playing["clips"]
    nested = {"kind": "nested", "timeline": "t2", "track": "A1", "in": {"ticks": 0, "scale": 25600}}
    changes: list[tuple[dict[str, Any], dict[str, Any]]] = [
        (playing, {"enabled": False}),
        (clip, {"source": nested}),
    ]
    for one, change in changes:
        before = dict(one)
        one.update(change)
        told = result(await desk.call("video_transcribe", media="m2", subtitles="S1"))
        assert (told["track"], told["cues"]) == ("S1", 1), change
        one.update(before)


async def test_what_subtitles_would_transcribe_is_checked_again_once_the_media_is_transcribed(
    studio: tuple[Desk, Fake], tmp_path: Path
) -> None:
    desk, fake = studio
    installed(fake, "whisper_large_v3_turbo")

    def put() -> None:
        far = media_of("m3", "Far", "d" * 64, tmp_path / "far.wav", picture=False)
        fake.project["media"].append(far)
        track_in(fake, "A2")["clips"].append(clip_of("c9", 250, 50, media="m3"))

    # As the first job runs, another client puts a recording outside the workspace on A2.
    fake.then["video.job"] = put
    refused = await desk.call("video_transcribe", media="m1", subtitles="S1")
    assert refused.error is not None
    assert refused.error.code == "OUTSIDE_WORKING_DIRECTORY"
    assert [job["kind"] for job in jobs_of(fake)] == ["transcribe"]


async def test_a_transcription_whose_model_is_missing_names_the_model_to_install(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    installed(fake, "whisper_large_v3_turbo")
    fake.video_job_failure = {
        "reason": "model",
        "message": "Silero VAD is not installed",
        "result": {"model": "silero_vad"},
    }
    refused = await desk.call("video_transcribe", media="m1")
    assert refused.error is not None
    assert refused.error.code == "VIDEO_MODEL"
    assert "silero_vad" in refused.text
    assert "AI models" in refused.text


# The stories, the cuts and the corrections, of the engine's transcripts first


async def test_a_story_is_told_and_cut_of_the_engine_s_transcript_before_the_words_kept(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    heard(fake, "m1", SAID)
    kept(fake, "m1", INTERVIEW, "Old.")
    told = result(await desk.call("video_story"))
    path = Path(told["path"])
    text = path.read_text(encoding="utf-8")
    assert "Hello filler world." in text
    assert "Old." not in text
    assert calls_of(fake, "media.transcript") == [{"media": "m1"}, {"media": "m2"}]
    await desk.have_read(told["path"])
    changed = await desk.call("edit", path=told["path"], old="filler", new="~~filler~~")
    assert changed.error is None, changed.text
    applied = result(await desk.call("video_apply"))
    assert applied["removed_frames"] == 10
    assert fake.edits[-1] == edits.ripple_delete_range("t1", 10, 20)
    assert "filler" not in path.read_text(encoding="utf-8")


async def test_a_transcript_that_the_engine_made_of_another_file_gives_way_to_the_words_kept(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    heard(fake, "m1", SAID, of=MUSIC)
    kept(fake, "m1", INTERVIEW, "Kept.")
    text = Path(result(await desk.call("video_story"))["path"]).read_text(encoding="utf-8")
    assert "Kept." in text
    assert "filler" not in text


async def test_a_word_of_the_engine_s_transcript_is_corrected_as_one_step_of_the_project(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    heard(fake, "m1", SAID)
    steps, revision = len(fake.steps), fake.revision
    told = result(
        await desk.call("video_correct", media="m1", sentence=0, wrong="world", right="WORLD")
    )
    (edit,) = calls_of(fake, "transcript.edit")
    assert edit == {
        "media": "m1",
        "changes": [{"kind": "text", "word": 2, "text": "WORLD"}],
        "revision": revision,
    }
    assert (told["word"], told["text"], told["revision"]) == (2, "WORLD", fake.revision)
    assert len(fake.steps) == steps + 1
    text = Path(result(await desk.call("video_story"))["path"]).read_text(encoding="utf-8")
    assert "Hello filler WORLD" in text
    refused = await desk.call("video_correct", media="m1", sentence=0, wrong="nowhere", right="x")
    assert refused.error is not None
    assert "is not a word of sentence 0" in refused.text
    refused = await desk.call("video_correct", media="m1", sentence=3, wrong="world", right="x")
    assert refused.error is not None
    assert "there is no sentence 3" in refused.text


# video_transcript and video_transcript_edit


async def test_the_words_of_media_are_read_by_pages_with_their_sentences_silences_and_speakers(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    said = [
        word(0, 400, "Hello", speaker="sp-1a2b3c4d"),
        word(400, 1200, "", silence=True),
        word(1200, 1600, "world.", deleted=True),
    ]
    heard(fake, "m1", said, sentences=[[0, 2], [2, 3]])
    told = result(await desk.call("video_transcript", media="m1", limit=2))
    assert told["words"] == [
        {
            "word": 0,
            "sentence": 0,
            "text": "Hello",
            "start": 0.0,
            "end": 0.4,
            "speaker": "sp-1a2b3c4d",
        },
        {"word": 1, "silence": True, "start": 0.4, "end": 1.2},
    ]
    assert (told["digest"], told["language"], told["engine"]) == (HEARD, "en", QWEN3)
    assert (told["total"], told["offset"], told["next"]) == (3, 0, {"offset": 2})
    told = result(await desk.call("video_transcript", media="m1", offset=2))
    assert told["words"] == [
        {"word": 2, "sentence": 1, "text": "world.", "start": 1.2, "end": 1.6, "deleted": True}
    ]
    assert told["next"] is None
    refused = await desk.call("video_transcript", media="m2")
    assert refused.error is not None
    assert "has no engine transcript" in refused.text
    refused = await desk.call("video_transcript", media="m1", timeline="t1")
    assert refused.error is not None
    assert "not both" in refused.text


async def test_the_words_that_a_timeline_plays_are_read_in_its_frames_and_as_text(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    heard(fake, "m1", SAID)
    told = result(await desk.call("video_transcript"))
    assert [(one["clip"], one["word"], one["from"], one["to"]) for one in told["words"]] == [
        ("c2", 0, 0, 10),
        ("c2", 1, 10, 20),
        ("c2", 2, 20, 50),
    ]
    assert told["pending"] == ["c3"]
    assert "video_transcribe" in told["note"]
    told = result(await desk.call("video_transcript", media="m1", text=True))
    assert told["text"] == "[00:00:00:00] Hello filler world."
    assert told["total"] == 1


async def test_the_transcript_of_media_is_changed_as_one_step_unless_it_changed_since(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    heard(fake, "m1", SAID)
    changes = [{"kind": "delete", "from": 1, "to": 2}, {"kind": "text", "word": 0, "text": "Hi"}]
    told = result(
        await desk.call("video_transcript_edit", media="m1", changes=changes, digest=HEARD)
    )
    (asked,) = calls_of(fake, "transcript.edit")
    assert asked["changes"] == changes
    assert (told["changes"], told["revision"]) == (2, fake.revision)
    edited = fake.transcripts[told["digest"]]["words"]
    assert (edited[0]["text"], edited[1].get("deleted")) == ("Hi", True)
    # Of the digest read before the change: refused, and nothing is sent.
    for given, said in [
        ({"changes": changes, "digest": HEARD}, "changed since it was read"),
        ({"changes": [{"kind": "split", "word": 0}]}, "a change is of kind"),
    ]:
        refused = await desk.call("video_transcript_edit", media="m1", **given)
        assert refused.error is not None, given
        assert said in refused.text, (given, refused.text)
    refused = await desk.call("video_transcript_edit", media="m2", changes=changes)
    assert refused.error is not None
    assert "has no engine transcript" in refused.text
    assert len(calls_of(fake, "transcript.edit")) == 1


# video_speakers and video_subtitles


async def test_speakers_are_listed_by_their_names_told_apart_renamed_and_taken_away(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    fake.project["ai"] = {"speakers": [{"id": "sp-1"}, {"id": "sp-2", "name": "Ann"}]}
    told = result(await desk.call("video_speakers"))
    assert told["speakers"] == [{"id": "sp-1", "name": "Speaker 1"}, {"id": "sp-2", "name": "Ann"}]
    assert told["speaker_detection"] is False
    told = result(await desk.call("video_speakers", action="rename", speaker="sp-1", name="Bo"))
    assert fake.transactions[-1] == [{"op": "set_speaker", "id": "sp-1", "name": "Bo"}]
    assert told["speakers"][0] == {"id": "sp-1", "name": "Bo"}
    refused = await desk.call("video_speakers", action="rename", speaker="sp-9", name="X")
    assert refused.error is not None
    assert "there is no speaker sp-9" in refused.text
    heard(fake, "m1", SAID)
    told = result(await desk.call("video_speakers", action="detect", media=["m1"], count=2))
    assert jobs_of(fake)[-1] == {"kind": "speakers", "media": ["m1"], "count": 2}
    assert told["job"] == "vj1"
    result(await desk.call("video_speakers", action="reset"))
    assert jobs_of(fake)[-1] == {"kind": "speakers", "reset": True}
    assert result(await desk.call("video_speakers"))["speakers"] == []


async def test_subtitles_are_made_from_audio_imported_and_exported_as_files(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    heard(fake, "m1", SAID)
    told = result(
        await desk.call(
            "video_subtitles",
            action="create",
            track="S1",
            range={"from": 0, "to": 100},
            max_line=42,
            lines=2,
        )
    )
    assert jobs_of(fake)[-1] == {
        "kind": "subtitles",
        "timeline": "t1",
        "from": 0,
        "to": 100,
        "track": "S1",
        "max_line": 42,
        "lines": 2,
    }
    assert (told["track"], told["cues"]) == ("S1", 1)
    srt = desk.work / "talk.zh.srt"
    srt.write_text("1\n00:00:00,000 --> 00:00:01,000\nHello\n", encoding="utf-8")
    told = result(await desk.call("video_subtitles", action="import", path="talk.zh.srt"))
    (asked,) = calls_of(fake, "subtitles.import")
    assert (asked["name"], asked["text"]) == ("talk.zh.srt", srt.read_text(encoding="utf-8"))
    assert told["cues"] == 1
    # Made the transcript of media: Import Subtitles of the Transcription window.
    told = result(
        await desk.call("video_subtitles", action="import", path="talk.zh.srt", media="m2")
    )
    assert calls_of(fake, "transcript.import")[-1]["media"] == "m2"
    assert told["digest"] == fake.project["media"][1]["ai"]["transcript"]["digest"]
    told = result(await desk.call("video_subtitles", action="export", track="S1", path="out/c.vtt"))
    assert (desk.work / "out" / "c.vtt").read_text(encoding="utf-8").startswith("WEBVTT")
    assert (told["format"], told["track"]) == ("vtt", "S1")
    refused = await desk.call("video_subtitles", action="export", track="S1", path="out/c.vtt")
    assert refused.error is not None
    assert "replace true" in refused.text
    result(
        await desk.call(
            "video_subtitles", action="export", media="m1", path="out/m1.srt", max_line=30
        )
    )
    assert calls_of(fake, "transcript.export")[-1] == {
        "media": "m1",
        "format": "srt",
        "max_line": 30,
    }
    assert (desk.work / "out" / "m1.srt").exists()
    for given, said in [
        ({"action": "import"}, "takes path"),
        ({"action": "export", "path": "out/x.srt"}, "export takes track"),
        ({"action": "create", "media": "m1"}, "makes the subtitles of a timeline"),
    ]:
        refused = await desk.call("video_subtitles", **given)
        assert refused.error is not None, given
        assert said in refused.text, (given, refused.text)


# video_scene_cuts, video_people, video_smart_bins, video_classify_sound, video_beats


async def test_scenes_are_cut_on_a_timeline_found_in_media_and_added_to_the_pool_as_shots(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    told = result(
        await desk.call(
            "video_scene_cuts",
            tracks=["V1"],
            range={"from": 0, "to": 100},
            threshold=0.6,
            method="classic",
        )
    )
    assert jobs_of(fake)[-1] == {
        "kind": "detect_cuts",
        "timeline": "t1",
        "from": 0,
        "to": 100,
        "tracks": ["V1"],
        "threshold": 0.6,
        "method": "classic",
    }
    assert told["cuts"] == []
    told = result(
        await desk.call(
            "video_scene_cuts", action="analyze", media="m1", range={"from": 0, "to": 50}
        )
    )
    assert jobs_of(fake)[-1] == {"kind": "scene_cuts", "media": "m1", "frames": [0, 49]}
    assert told["done"] == [[0, 49]]
    told = result(await desk.call("video_scene_cuts", action="cuts", media="m1"))
    assert (told["cuts"], told["frames"], told["done"]) == ([25], 50, [[0, 49]])
    told = result(await desk.call("video_scene_cuts", action="add_to_pool", media="m1", bin="b1"))
    assert calls_of(fake, "scene.add_to_pool")[-1] == {"media": "m1", "cuts": [25], "bin": "b1"}
    assert len(told["added"]) == 2
    refused = await desk.call("video_scene_cuts", action="cuts")
    assert refused.error is not None
    assert "takes media" in refused.text


async def test_people_are_found_told_by_names_and_counts_named_and_given_tracks_of_faces(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    told = result(await desk.call("video_people", action="analyze", media=["m1"]))
    assert jobs_of(fake)[-1] == {"kind": "people", "media": ["m1"]}
    assert told["found"] == {"people": 1, "tracks": 1}
    (person,) = told["people"]
    # Names, counts and track numbers for assignment: no face, nor where one was seen.
    assert set(person) == {"id", "name", "role", "media", "tracks", "faces"}
    assert person["faces"] == {"m1": [0]}
    assert (person["media"], person["tracks"]) == (["m1"], 1)
    id = person["id"]
    result(await desk.call("video_people", action="name", person=id, name="Ann", role="host"))
    assert fake.transactions[-1] == [{"op": "set_person", "id": id, "name": "Ann", "role": "host"}]
    assert result(await desk.call("video_people"))["people"][0]["name"] == "Ann"
    told = result(
        await desk.call("video_people", action="assign", media=["m1"], tracks=[0], name="Bo")
    )
    asked = calls_of(fake, "people.assign")[-1]
    assert (asked["media"], asked["tracks"], asked["person"]) == (
        "m1",
        [0],
        {"new": {"name": "Bo"}},
    )
    assert str(told["person"]).startswith("pe-")
    for given, said in [
        ({"media": ["m1", "m2"], "tracks": [0], "untag": True}, "the one media"),
        ({"media": ["m1"], "tracks": [0]}, "one of person"),
        ({"media": ["m1"], "tracks": [0], "person": id, "untag": True}, "one of person"),
    ]:
        refused = await desk.call("video_people", action="assign", **given)
        assert refused.error is not None, given
        assert said in refused.text, (given, refused.text)
    refused = await desk.call("video_people", action="name", person="pe-00000000", name="X")
    assert refused.error is not None
    assert "there is no person" in refused.text


async def test_smart_bins_are_added_listed_with_their_media_set_and_removed(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    rules = [{"field": "name", "test": "contains", "value": "inter"}]
    told = result(await desk.call("video_smart_bins", action="add", name="Talk", rules=rules))
    assert fake.transactions[-1] == [
        {"op": "add_smart_bin", "bin": {"id": "", "name": "Talk", "rules": rules}}
    ]
    added = told["bin"]
    assert str(added).startswith("f")
    told = result(await desk.call("video_smart_bins"))
    assert told["bins"] == [{"id": added, "name": "Talk", "rules": rules, "media": ["m1"]}]
    result(await desk.call("video_smart_bins", action="set", bin=added, match_all=False))
    assert fake.transactions[-1] == [{"op": "set_smart_bin", "id": added, "all": False}]
    told = result(await desk.call("video_smart_bins", action="auto", people=True))
    assert fake.transactions[-1] == [{"op": "set_project_ai", "auto_bins": {"people": True}}]
    assert told["auto_bins"] == {"people": True}
    result(await desk.call("video_smart_bins", action="remove", bin=added))
    assert fake.transactions[-1] == [{"op": "remove_smart_bin", "id": added}]
    assert result(await desk.call("video_smart_bins"))["bins"] == []
    for given, said in [
        ({"action": "add", "name": "No rules"}, "add takes name and rules"),
        ({"action": "set", "bin": added}, "set takes name"),
        ({"action": "remove"}, "takes bin"),
    ]:
        refused = await desk.call("video_smart_bins", **given)
        assert refused.error is not None, given
        assert said in refused.text, (given, refused.text)


async def test_the_sound_of_media_is_classified_set_by_hand_cleared_and_listed(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    told = result(await desk.call("video_classify_sound", media=["m1", "m2"]))
    assert jobs_of(fake)[-1] == {"kind": "classify_sound", "media": ["m1", "m2"]}
    assert told["classes"] == {"m1": "dialogue", "m2": "dialogue"}
    told = result(
        await desk.call(
            "video_classify_sound", action="set", media=["m2"], category="music", labels=["Music"]
        )
    )
    sound = {"category": "music", "labels": ["Music"], "model": "manual"}
    assert fake.transactions[-1] == [{"op": "set_media_ai", "id": "m2", "sound": sound}]
    assert told["classes"] == [{"media": "m2", "name": "Music", **sound}]
    result(await desk.call("video_classify_sound", action="clear", media=["m1"]))
    assert fake.transactions[-1] == [{"op": "set_media_ai", "id": "m1", "sound": None}]
    told = result(await desk.call("video_classify_sound", action="list"))
    assert [one["media"] for one in told["classes"]] == ["m2"]
    assert told["unclassified"] == 1
    refused = await desk.call("video_classify_sound", action="set", media=["m1"])
    assert refused.error is not None
    assert "set takes category" in refused.text
    refused = await desk.call("video_classify_sound", action="clear", media=["m9"])
    assert refused.error is not None
    assert "there is no media m9" in refused.text


async def test_beats_are_found_by_a_job_where_media_has_none_and_read_by_pages(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    told = result(await desk.call("video_beats", media="m2", limit=3))
    assert jobs_of(fake) == [{"kind": "beats", "media": "m2"}]
    assert (told["bpm"], told["meter"], told["count"]) == (120.0, 4, 4)
    assert (told["beats"], told["downbeats"]) == ([0.0, 0.5, 1.0], [0.0])
    assert told["next"] == {"offset": 3}
    told = result(await desk.call("video_beats", media="m2", offset=3))
    assert (told["beats"], told["downbeats"], told["next"]) == ([1.5], [], None)
    # Read where the media has them: found anew only when asked again.
    assert len(jobs_of(fake)) == 1
    result(await desk.call("video_beats", media="m2", again=True))
    assert len(jobs_of(fake)) == 2


# video_reframe, video_smart_switch, video_motion, video_super_scale, video_denoise


async def test_clips_are_reframed_by_auto_or_by_a_reference_point_of_one_clip(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    told = result(await desk.call("video_reframe", clips=["c1"]))
    assert jobs_of(fake)[-1] == {
        "kind": "reframe",
        "timeline": "t1",
        "clips": ["c1"],
        "object": {"auto": {}},
    }
    assert told["clips"] == ["c1"]
    result(await desk.call("video_reframe", clips=["c1"], box=[0.1, 0.2, 0.3, 0.4], frame=12))
    assert jobs_of(fake)[-1]["object"] == {"box": [0.1, 0.2, 0.3, 0.4], "frame": 12}
    for given, said in [
        ({"clips": ["c1"], "box": [0.1, 0.2, 0.3, 0.4]}, "box and frame together"),
        ({"clips": ["c1", "c2"], "box": [0.0, 0.0, 1.0, 1.0], "frame": 0}, "of one clip"),
    ]:
        refused = await desk.call("video_reframe", **given)
        assert refused.error is not None, given
        assert said in refused.text, (given, refused.text)


async def test_a_multicam_clip_is_switched_by_the_settings_given_alone(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    told = result(
        await desk.call("video_smart_switch", clip="c1", min_edit_s=3, wide=[1], switch="both")
    )
    assert jobs_of(fake)[-1] == {
        "kind": "smart_switch",
        "timeline": "t1",
        "clip": "c1",
        "settings": {"min_edit_s": 3.0, "wide": [1], "switch": "both"},
    }
    assert (told["clip"], told["cuts"]) == ("c1", 0)


async def test_motion_estimation_is_set_of_clips_and_of_the_project_and_in_betweens_made_now(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    result(
        await desk.call(
            "video_motion",
            action="set",
            clips=["c1"],
            estimation="speed_warp_better",
            motion_range="large",
        )
    )
    motion = {"estimation": "speed_warp_better", "range": "large"}
    assert fake.transactions[-1] == [
        {"op": "set_clip_ai", "timeline": "t1", "clip": "c1", "motion": motion}
    ]
    told = result(await desk.call("video_motion"))
    assert told["clips"] == [{"clip": "c1", "track": "V1", **motion}]
    assert told["project"] == {"motion": "standard_faster", "range": "medium"}
    result(await desk.call("video_motion", action="set", estimation="enhanced_better"))
    assert fake.transactions[-1] == [
        {"op": "set_project_ai", "frame_interpolation": {"motion": "enhanced_better"}}
    ]
    result(await desk.call("video_motion", action="set", clips=["c1"], follow=True))
    assert fake.transactions[-1] == [
        {"op": "set_clip_ai", "timeline": "t1", "clip": "c1", "motion": None}
    ]
    result(await desk.call("video_motion", action="generate", clips=["c1"]))
    assert jobs_of(fake)[-1] == {"kind": "speed_warp", "timeline": "t1", "clip": "c1"}
    result(await desk.call("video_motion", action="generate", transition="x1"))
    assert jobs_of(fake)[-1] == {"kind": "smooth_cut", "timeline": "t1", "transition": "x1"}
    for given, said in [
        ({"action": "set", "clips": ["c2"], "estimation": "standard_better"}, "a track of sound"),
        ({"action": "set", "follow": True}, "follow is of clips"),
        ({"action": "set"}, "set takes estimation"),
        ({"action": "generate", "clips": ["c1"], "transition": "x1"}, "not both"),
    ]:
        refused = await desk.call("video_motion", **given)
        assert refused.error is not None, given
        assert said in refused.text, (given, refused.text)


async def test_super_scale_is_set_of_media_and_of_the_output_and_its_files_made_now(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    result(await desk.call("video_super_scale", action="set", media=["m1"], factor=2))
    assert fake.transactions[-1] == [
        {
            "op": "set_media_ai",
            "id": "m1",
            "super_scale": {"factor": 2, "sharpness": 0.5, "noise": 0.5},
        }
    ]
    result(
        await desk.call(
            "video_super_scale",
            action="set",
            media=["m1"],
            factor=3,
            enhanced=True,
            sharpness=0.3,
            noise=0.8,
        )
    )
    assert fake.transactions[-1][0]["super_scale"] == {
        "factor": 3,
        "sharpness": 0.3,
        "noise": 0.8,
        "enhanced": True,
    }
    told = result(await desk.call("video_super_scale", action="generate", media=["m1"]))
    assert jobs_of(fake)[-1] == {"kind": "super_scale", "media": "m1"}
    assert str(told["made"][0]["path"]).endswith(".mov")
    result(await desk.call("video_super_scale", action="output", mode="auto"))
    assert fake.transactions[-1] == [
        {
            "op": "set_project_ai",
            "output_super_scale": {"mode": "auto", "sharpness": 0.5, "noise": 0.5},
        }
    ]
    result(await desk.call("video_super_scale", action="output", mode="none"))
    assert fake.transactions[-1] == [{"op": "set_project_ai", "output_super_scale": None}]
    told = result(await desk.call("video_super_scale"))
    assert told["media"][0]["super_scale"]["factor"] == 3
    assert told["output"] is None
    for given, said in [
        ({"action": "set", "media": ["m1"], "factor": 2, "sharpness": 0.3}, "0, 0.5 or 1"),
        ({"action": "set", "media": ["m1"]}, "set takes factor"),
        ({"action": "output"}, "output takes mode"),
    ]:
        refused = await desk.call("video_super_scale", **given)
        assert refused.error is not None, given
        assert said in refused.text, (given, refused.text)


async def test_ultra_nr_is_set_on_the_first_node_of_a_clip_s_grade_measured_and_made_now(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    told = result(await desk.call("video_denoise", clip="c1", action="set", luma=20, blend=10))
    (op,) = fake.transactions[-1]
    assert (op["op"], op["id"]) == ("set_node", "n1")
    assert op["grade"] == {"level": "clip", "timeline": "t1", "clip": "c1"}
    spatial = {
        "mode": "ultra",
        "radius": "medium",
        "luma": 20.0,
        "chroma": 20.0,
        "linked": True,
        "blend": 10.0,
    }
    assert op["params"] == {"motion": {"spatial": spatial}}
    assert (told["node"], told["in_force"], told["ultra_nr"]) == ("n1", True, spatial)
    # Analyze tells what the noise asks, and sets nothing unless asked to apply it.
    sent = len(fake.transactions)
    told = result(await desk.call("video_denoise", clip="c1", action="analyze", frame=12))
    assert calls_of(fake, "video.nr_analyze")[-1] == {"timeline": "t1", "clip": "c1", "frame": 12}
    assert (told["luma"], told["chroma"], told["frame"]) == (12.0, 6.0, 12)
    assert len(fake.transactions) == sent
    result(await desk.call("video_denoise", clip="c1", action="analyze", apply=True))
    assert calls_of(fake, "video.nr_analyze")[-1]["frame"] == 0
    applied = fake.transactions[-1][0]["params"]["motion"]["spatial"]
    assert (applied["luma"], applied["chroma"], applied["blend"]) == (12.0, 6.0, 10.0)
    # The patch measured, in shares of the picture: the fake's corner of 64 by 64 pixels.
    assert applied["patch"] == [0.0, 0.0, 64 / 1920, 64 / 1080]
    result(await desk.call("video_denoise", clip="c1", action="remove"))
    assert fake.transactions[-1][0]["params"] == {"motion": None}
    assert result(await desk.call("video_denoise", clip="c1"))["ultra_nr"] is None
    result(await desk.call("video_denoise", clip="c1", action="generate"))
    assert jobs_of(fake)[-1] == {"kind": "ultra_nr", "timeline": "t1", "clip": "c1"}
    for given, said in [
        ({"clip": "c2", "action": "set", "luma": 5}, "a track of sound"),
        ({"clip": "c1", "action": "set"}, "set takes luma"),
    ]:
        refused = await desk.call("video_denoise", **given)
        assert refused.error is not None, given
        assert said in refused.text, (given, refused.text)


# video_ai_jobs, video_ai_models, and what every job does


async def test_the_video_jobs_that_run_are_listed_and_one_is_cancelled(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    fake.jobs["vj9"] = "running"
    fake.video_job_plans["vj9"] = {
        "job": {"kind": "speed_warp", "timeline": "t1", "clip": "c1"},
        "kind": "speed_warp",
        "subject": {"timeline": "t1", "clip": "c1"},
        "asker": "desktop",
        "stage": "model",
        "share": 0.5,
    }
    (job,) = result(await desk.call("video_ai_jobs"))["jobs"]
    assert (job["job"], job["kind"], job["lane"], job["state"], job["asker"]) == (
        "vj9",
        "speed_warp",
        "gpu",
        "running",
        "desktop",
    )
    told = result(await desk.call("video_ai_jobs", action="cancel", job="vj9"))
    assert (told["cancelled"], told["jobs"]) == ("vj9", [])
    assert fake.jobs["vj9"] == "cancelled"
    refused = await desk.call("video_ai_jobs", action="cancel")
    assert refused.error is not None
    assert "cancel takes job" in refused.text


async def test_the_ai_models_are_told_by_the_features_of_video_that_they_serve(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    told = result(await desk.call("video_ai_models"))
    assert (told["runtime"]["available"], told["transcribes"], told["models"]) == (
        False,
        False,
        [],
    )
    installed(fake, "whisper_large_v3_turbo")
    told = result(await desk.call("video_ai_models"))
    assert (told["runtime"]["available"], told["transcribes"]) == (True, True)
    assert told["models"] == [
        {
            "id": "whisper_large_v3_turbo",
            "title": "whisper_large_v3_turbo",
            "state": "installed",
            "for": ["transcribe", "subtitles"],
        }
    ]
    # The models of photos serve no feature of video: told where every model is asked for.
    every = result(await desk.call("video_ai_models", every=True))
    assert {"birefnet_lite", "migan", "whisper_large_v3_turbo"} <= {
        one["id"] for one in every["models"]
    }


async def test_a_job_that_fails_for_want_of_a_model_names_the_model_to_install(
    studio: tuple[Desk, Fake],
) -> None:
    desk, fake = studio
    fake.video_job_failure = {
        "reason": "model",
        "message": "TransNetV2 is not installed",
        "result": {"model": "transnetv2"},
    }
    refused = await desk.call("video_scene_cuts", action="analyze", media="m1")
    assert refused.error is not None
    assert refused.error.code == "VIDEO_MODEL"
    assert "transnetv2" in refused.text
    assert "AI models" in refused.text
    fake.video_job_failure = {"reason": "stale", "message": "the media changed"}
    refused = await desk.call("video_classify_sound", media=["m1"])
    assert refused.error is not None
    assert refused.error.code == "VIDEO_STALE"
    assert "ask again" in refused.text


async def test_the_progress_of_a_job_is_told_as_the_progress_of_a_render_of_the_call(
    studio: tuple[Desk, Fake],
) -> None:
    desk, _ = studio
    seen: list[RenderProgress] = []
    desk.ctx.use(VIDEOS).progress = seen.append
    result(await desk.call("video_beats", media="m2"))
    assert [(one.progress.job, one.progress.frame, one.progress.frames) for one in seen] == [
        ("vj1", 0, 100),
        ("vj1", 50, 100),
    ]
    assert {one.call_id for one in seen} == {"call-1"}
