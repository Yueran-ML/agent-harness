"""Speech said into a WAV, saved voices, and the references of cloned voices, with a fake server."""

import asyncio
import json
from pathlib import Path
from typing import Any

import pytest

from clavilux.session.lock import acquire
from clavilux.voice import settings, voices
from clavilux.voice.reference import ffmpeg_cutter, prepared
from clavilux.voice.service import DEFAULT_INSTRUCTION, LOCK, Voice, wanted
from clavilux.voice.settings import Settings, VoiceError
from clavilux.voice.speech import pcm_of, wav_of
from support.breeze import Breeze, FakeRunner, wav
from support.media import made


class Cuts:
    """A fake ffmpeg: what it was asked to cut, and a second of sound for each."""

    def __init__(self, seconds: float = 1.0) -> None:
        self.asked: list[tuple[Path, float, float]] = []
        self.seconds = seconds

    async def __call__(self, path: Path, start: float, seconds: float) -> bytes:
        self.asked.append((path, start, seconds))
        return wav_of(b"\x07\x00" * round(24000 * self.seconds))


def voice_at(home: Path, breeze: Breeze) -> Voice:
    """A voice whose server is the fake one, as the user's own: nothing is started."""
    settings.write(home, Settings(url=breeze.url))
    return Voice(home, runner=FakeRunner(), platform="wsl")


def asked(out: Path, **given: Any) -> dict[str, Any]:
    return {"text": "Hello there. How are you?", "out": str(out), **given}


async def test_text_is_said_into_a_wav_with_the_default_voice(
    tmp_path: Path, breeze: Breeze
) -> None:
    out = tmp_path / "takes" / "one.wav"
    told: list[dict[str, Any]] = []

    result = await voice_at(tmp_path, breeze).say(wanted(asked(out)), told.append, Cuts())

    assert result == {"path": str(out), "seconds": 1.25, "sample_rate": 24000}
    pcm, rate = pcm_of(out.read_bytes())
    assert (rate, len(pcm)) == (24000, 60000)
    first, second = breeze.asked
    assert first.text("instruction") == DEFAULT_INSTRUCTION
    assert second.text("ref_text") == "Hello there."
    assert told[-1] == {"step": "say", "sentence": 2, "sentences": 2, "seconds": 1.25}
    assert all(one["step"] == "say" for one in told)


async def test_a_designed_voice_keeps_its_first_take_and_sounds_the_same_next_time(
    tmp_path: Path, breeze: Breeze
) -> None:
    voice = voice_at(tmp_path, breeze)
    voices.saved(tmp_path, "Narrator", instruction="An old sailor, gravelly.", seed=3)

    await voice.say(wanted(asked(tmp_path / "a.wav", voice="Narrator")), lambda told: None, Cuts())
    kept = voices.voice_of(tmp_path, "Narrator")
    assert kept.transcript == "Hello there."
    assert kept.wav is not None
    assert breeze.asked[0].text("seed") == "3"
    assert "ref_audio" not in breeze.asked[0].fields

    breeze.asked.clear()
    await voice.say(wanted(asked(tmp_path / "b.wav", voice="Narrator")), lambda told: None, Cuts())

    for one in breeze.asked:
        assert one.fields["ref_audio"] == kept.wav.read_bytes()
        assert one.text("ref_text") == "Hello there."
        assert one.text("instruction") == "An old sailor, gravelly."


async def test_a_clone_from_a_recording_is_refused_unless_confirmed(
    tmp_path: Path, breeze: Breeze
) -> None:
    recording = wav(tmp_path / "me.wav", 3.0)
    reference = {"path": str(recording), "transcript": "These are my words."}
    voice = voice_at(tmp_path, breeze)

    with pytest.raises(VoiceError, match="permission") as raised:
        await voice.say(wanted(asked(tmp_path / "x.wav", reference=reference)), print, Cuts())

    assert raised.value.code == "clone_unconfirmed"
    assert breeze.asked == []
    assert not (tmp_path / "x.wav").exists()


async def test_a_confirmed_clone_takes_the_recording_as_it_is_for_every_sentence(
    tmp_path: Path, breeze: Breeze
) -> None:
    recording = wav(tmp_path / "me.wav", 3.0)
    reference = {"path": str(recording), "transcript": "These are my words."}
    cuts = Cuts()

    await voice_at(tmp_path, breeze).say(
        wanted(asked(tmp_path / "x.wav", reference=reference, confirmed_clone=True)),
        lambda told: None,
        cuts,
    )

    assert cuts.asked == []
    for one in breeze.asked:
        assert one.fields["ref_audio"] == recording.read_bytes()
        assert one.text("ref_text") == "These are my words."


async def test_a_range_of_a_recording_is_cut_for_the_reference(
    tmp_path: Path, breeze: Breeze
) -> None:
    film = tmp_path / "interview.mov"
    film.write_bytes(b"film")
    reference = {"path": str(film), "start": 12.0, "end": 20.5, "transcript": "Words."}
    cuts = Cuts()

    await voice_at(tmp_path, breeze).say(
        wanted(asked(tmp_path / "x.wav", reference=reference, confirmed_clone=True)),
        lambda told: None,
        cuts,
    )

    assert cuts.asked == [(film, 12.0, 8.5)]
    assert breeze.asked[0].fields["ref_audio"] == wav_of(b"\x07\x00" * 24000)


async def test_a_saved_recording_is_a_clone_and_confirmed_every_time(
    tmp_path: Path, breeze: Breeze
) -> None:
    voice = voice_at(tmp_path, breeze)
    saved = {
        "name": "Me",
        "reference": {"path": str(wav(tmp_path / "me.wav", 2.0)), "transcript": "Mine."},
    }
    with pytest.raises(VoiceError) as unconfirmed:
        await voice.saved(saved, Cuts())
    assert unconfirmed.value.code == "clone_unconfirmed"

    listed = await voice.saved({**saved, "confirmed_clone": True}, Cuts())
    assert listed == {
        "voices": [{"name": "Me", "kind": "recording", "transcript": "Mine.", "seconds": 2.0}]
    }

    with pytest.raises(VoiceError) as again:
        await voice.say(wanted(asked(tmp_path / "x.wav", voice="Me")), print, Cuts())
    assert again.value.code == "clone_unconfirmed"

    await voice.say(
        wanted(
            asked(tmp_path / "x.wav", voice="Me", instruction="whispering", confirmed_clone=True)
        ),
        lambda told: None,
        Cuts(),
    )
    assert breeze.asked[0].text("ref_text") == "Mine."
    assert breeze.asked[0].text("instruction") == "whispering"
    assert breeze.asked[0].text("cfg_scale") == "4"


async def test_a_generation_waits_its_turn_behind_another(tmp_path: Path, breeze: Breeze) -> None:
    voice = voice_at(tmp_path, breeze)
    held = acquire(tmp_path / LOCK)
    assert held is not None
    told: list[dict[str, Any]] = []

    saying = asyncio.create_task(voice.say(wanted(asked(tmp_path / "x.wav")), told.append, Cuts()))
    await asyncio.sleep(0.3)
    assert breeze.asked == []
    held.release()
    await saying

    assert told[0] == {"step": "start", "message": "Waiting for another voiceover to finish"}
    assert len(breeze.asked) == 2


@pytest.mark.parametrize(
    ("given", "message"),
    [
        ({"out": "x.wav"}, "text is"),
        ({"text": "Hi.", "out": "x.mp3"}, "wav"),
        ({"text": "Hi.", "out": "x.wav", "seed": 1.5}, "seed"),
        ({"text": "Hi.", "out": "x.wav", "confirmed_clone": "yes"}, "confirmed_clone"),
        ({"text": "Hi.", "out": "x.wav", "reference": "me.wav"}, "reference is an object"),
        ({"text": "Hi.", "out": "x.wav", "reference": {"transcript": "a"}}, "path"),
        ({"text": "Hi.", "out": "x.wav", "cfg_scale": "4"}, "number"),
        ({"text": 3, "out": "x.wav"}, "text is text"),
    ],
)
def test_what_say_cannot_read_is_refused(given: dict[str, Any], message: str) -> None:
    with pytest.raises(VoiceError, match=message) as raised:
        wanted(given)

    assert raised.value.code == "request"


async def test_a_voice_and_a_reference_together_are_refused(tmp_path: Path, breeze: Breeze) -> None:
    reference = {"path": str(tmp_path / "me.wav"), "transcript": "a"}

    with pytest.raises(VoiceError, match="not both"):
        await voice_at(tmp_path, breeze).say(
            wanted(asked(tmp_path / "x.wav", voice="A", reference=reference)), print, Cuts()
        )


async def test_a_reference_without_its_words_is_refused(tmp_path: Path, breeze: Breeze) -> None:
    reference = {"path": str(wav(tmp_path / "me.wav", 1.0))}

    with pytest.raises(VoiceError, match="exact words"):
        await voice_at(tmp_path, breeze).say(
            wanted(asked(tmp_path / "x.wav", reference=reference, confirmed_clone=True)),
            print,
            Cuts(),
        )


async def test_a_voice_that_is_not_saved_is_said_to_be_none(tmp_path: Path, breeze: Breeze) -> None:
    with pytest.raises(VoiceError, match="no saved voice"):
        await voice_at(tmp_path, breeze).say(
            wanted(asked(tmp_path / "x.wav", voice="Nobody")), print, Cuts()
        )


# The references


async def test_a_reference_is_fifteen_seconds_at_most(tmp_path: Path) -> None:
    long_wav = wav(tmp_path / "long.wav", 16.0)
    with pytest.raises(VoiceError, match="15 seconds"):
        await prepared(long_wav, None, None, Cuts())
    with pytest.raises(VoiceError, match="15 seconds"):
        await prepared(tmp_path / "film.mov", 0.0, 20.0, Cuts())
    with pytest.raises(VoiceError, match="15 seconds"):
        await prepared(tmp_path / "film.mov", None, None, Cuts(seconds=16.0))


async def test_a_reference_of_a_whole_file_is_cut_from_its_start(tmp_path: Path) -> None:
    cuts = Cuts()

    await prepared(tmp_path / "me.m4a", None, None, cuts)

    assert cuts.asked == [(tmp_path / "me.m4a", 0.0, 16.0)]


@pytest.mark.parametrize(
    ("start", "end", "message"), [(-1.0, 2.0, "before 0"), (3.0, 2.0, "after its start")]
)
async def test_a_range_that_is_none_is_refused(
    tmp_path: Path, start: float, end: float, message: str
) -> None:
    with pytest.raises(VoiceError, match=message):
        await prepared(tmp_path / "me.wav", start, end, Cuts())


async def test_a_reference_without_sound_is_refused(tmp_path: Path) -> None:
    with pytest.raises(VoiceError, match="no sound"):
        await prepared(tmp_path / "film.mov", 1.0, 2.0, Cuts(seconds=0.0))


async def test_a_wav_that_cannot_be_read_is_said_so(tmp_path: Path) -> None:
    with pytest.raises(VoiceError, match="cannot be read"):
        await prepared(tmp_path / "gone.wav", None, None, Cuts())


async def test_a_wav_of_two_channels_is_cut_into_one(tmp_path: Path) -> None:
    import wave

    with wave.open(str(tmp_path / "stereo.wav"), "wb") as file:
        file.setnchannels(2)
        file.setsampwidth(2)
        file.setframerate(48000)
        file.writeframes(bytes(4 * 4800))
    cuts = Cuts()

    await prepared(tmp_path / "stereo.wav", None, None, cuts)

    assert len(cuts.asked) == 1


async def test_ffmpeg_cuts_a_range_into_one_channel_of_24_khz(tmp_path: Path) -> None:
    tone = made(
        tmp_path, "tone.m4a", "-f", "lavfi", "-i", "sine=frequency=440:duration=4", "-ac", "2"
    )

    cut = ffmpeg_cutter(tmp_path, tmp_path / "scratch")
    reference = await prepared(tone, 1.0, 2.5, cut)

    pcm, rate = pcm_of(reference)
    assert rate == 24000
    assert abs(len(pcm) / 48000 - 1.5) < 0.05
    assert list((tmp_path / "scratch").iterdir()) == []


async def test_ffmpeg_that_cannot_read_a_file_is_told(tmp_path: Path) -> None:
    made(tmp_path, "unused.wav", "-f", "lavfi", "-i", "anullsrc", "-t", "0.1")
    (tmp_path / "broken.mov").write_bytes(b"no film")

    with pytest.raises(VoiceError, match="could not be cut"):
        await prepared(tmp_path / "broken.mov", 0.0, 1.0, ffmpeg_cutter(tmp_path, tmp_path / "s"))


# Saved voices


def test_replacing_a_voice_requires_consent(tmp_path: Path) -> None:
    original = voices.saved(tmp_path, "Calm", instruction="First")
    with pytest.raises(VoiceError, match="already exists"):
        voices.saved(tmp_path, "Calm", instruction="Second")
    assert voices.voice_of(tmp_path, "Calm") == original
    voices.saved(tmp_path, "Calm", instruction="Second", replace=True)
    assert voices.voice_of(tmp_path, "Calm").instruction == "Second"


def test_voices_are_saved_listed_and_deleted(tmp_path: Path) -> None:
    voice = Voice(tmp_path, runner=FakeRunner(), platform="wsl")
    assert voice.voices() == {"voices": []}

    voices.saved(tmp_path, "Calm", instruction="A calm voice.", seed=5)

    assert voice.voices() == {
        "voices": [{"name": "Calm", "kind": "design", "instruction": "A calm voice."}]
    }
    assert json.loads((tmp_path / "voices" / "Calm.json").read_text("utf-8")) == {
        "kind": "design",
        "instruction": "A calm voice.",
        "seed": 5,
    }
    assert voice.deleted("Calm") == {"voices": []}
    with pytest.raises(VoiceError, match="no saved voice"):
        voice.deleted("Calm")


async def test_a_designed_voice_is_saved_from_what_the_command_line_reads(tmp_path: Path) -> None:
    voice = Voice(tmp_path, runner=FakeRunner(), platform="wsl")

    listed = await voice.saved({"name": "Warm", "instruction": "Warm.", "seed": 2}, Cuts())

    assert listed["voices"][0]["name"] == "Warm"
    for given, message in (
        ({"instruction": "x"}, "name is"),
        ({"name": "x", "seed": True}, "seed"),
        ({"name": "x"}, "description"),
        ({"name": "x", "reference": {"path": "a.wav"}, "confirmed_clone": True}, "exact words"),
    ):
        with pytest.raises(VoiceError, match=message):
            await voice.saved(given, Cuts())


async def test_a_voice_of_a_range_of_a_recording_names_where_it_was_cut(tmp_path: Path) -> None:
    voice = Voice(tmp_path, runner=FakeRunner(), platform="wsl")
    reference = {"path": str(tmp_path / "talk.mov"), "start": 2, "end": 6, "transcript": "Hi."}

    await voice.saved({"name": "Talk", "reference": reference, "confirmed_clone": True}, Cuts())

    kept = voices.voice_of(tmp_path, "Talk")
    assert kept.origin == f"{tmp_path / 'talk.mov'} [2, 6]"


@pytest.mark.parametrize("name", ["", "a/b", "..", ".hidden", "x" * 65, "end."])
def test_a_name_that_cannot_be_a_file_is_no_voice(name: str) -> None:
    with pytest.raises(VoiceError, match="cannot be the name"):
        voices.named(name)


def test_a_voice_whose_file_is_broken_is_left_out(tmp_path: Path) -> None:
    folder = tmp_path / "voices"
    folder.mkdir()
    (folder / "Broken.json").write_text("{", "utf-8")
    (folder / "List.json").write_text("[]", "utf-8")
    (folder / "Odd.json").write_text('{"kind": "puppet"}', "utf-8")
    (folder / "Bad.json").write_text('{"kind": "design", "instruction": "x"}', "utf-8")
    (folder / "Bad.wav").write_bytes(b"not a wav")

    assert [one.told() for one in voices.listed(tmp_path)] == [
        {"name": "Bad", "kind": "design", "instruction": "x"}
    ]


def test_a_recording_voice_without_its_recording_cannot_be_used(tmp_path: Path) -> None:
    folder = tmp_path / "voices"
    folder.mkdir()
    (folder / "Gone.json").write_text('{"kind": "recording", "transcript": "x"}', "utf-8")
    voice = Voice(tmp_path, runner=FakeRunner(), platform="wsl")

    with pytest.raises(VoiceError, match="is gone"):
        asyncio.run(
            voice.say(
                wanted({"text": "Hi.", "out": "x.wav", "voice": "Gone", "confirmed_clone": True}),
                print,
                Cuts(),
            )
        )
