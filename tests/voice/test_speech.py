"""Speech from a Breeze server: sentences, requests that keep one voice, and the WAV."""

import io
import wave

import httpx
import pytest

from clavilux.voice.settings import VoiceError
from clavilux.voice.speech import (
    BYTES_A_SECOND,
    Asked,
    Voicing,
    generated,
    joined,
    pcm_of,
    sentences,
    spoken,
    wav_of,
)
from support.breeze import Breeze, silent_port


def test_text_is_split_at_the_stops_of_chinese_and_english() -> None:
    text = "你好。今天天气很好！Are you there? Yes. It costs 3.5 dollars… [笑]真的吗"

    assert sentences(text) == [
        "你好。",
        "今天天气很好！",
        "Are you there?",
        "Yes.",
        "It costs 3.5 dollars…",
        "[笑]真的吗",
    ]


def test_lines_end_sentences_and_empty_ones_are_left_out() -> None:
    assert sentences("One line\n\n  \nanother (laugh)") == ["One line", "another (laugh)"]
    assert sentences("  ") == []


def test_a_long_sentence_is_broken_after_its_commas_and_then_by_length() -> None:
    clause = "a" * 90
    text = f"{clause}, {clause}, {clause}."

    assert sentences(text) == [f"{clause}, {clause},", f"{clause}."]
    assert sentences("b" * 450) == ["b" * 200, "b" * 200, "b" * 50]


def test_a_wav_is_mono_16_bits_at_24_khz() -> None:
    pcm = b"\x01\x00\x02\x00" * 10

    with wave.open(io.BytesIO(wav_of(pcm)), "rb") as file:
        assert file.getnchannels() == 1
        assert file.getsampwidth() == 2
        assert file.getframerate() == 24000
        assert file.readframes(file.getnframes()) == pcm
    assert pcm_of(wav_of(pcm)) == (pcm, 24000)


def test_sentences_are_joined_with_a_quarter_second_of_silence() -> None:
    first, second = b"\x01\x00" * 3, b"\x02\x00" * 2

    together = joined([first, second])

    assert together == first + bytes(12000) + second
    assert joined([first]) == first


def test_what_is_no_wav_of_one_channel_is_no_reference() -> None:
    stereo = io.BytesIO()
    with wave.open(stereo, "wb") as file:
        file.setnchannels(2)
        file.setsampwidth(2)
        file.setframerate(24000)
        file.writeframes(bytes(8))

    with pytest.raises(VoiceError, match="one channel"):
        pcm_of(stereo.getvalue())
    with pytest.raises(VoiceError, match="not a WAV"):
        pcm_of(b"RIFF nonsense")


def test_a_request_is_a_multipart_form_of_what_is_given() -> None:
    assert Asked("Hi.").form() == {"text": (None, "Hi.")}
    form = Asked("Hi.", "calm", b"RIFF", "Hello.", 4.0, 7).form()
    assert form == {
        "text": (None, "Hi."),
        "instruction": (None, "calm"),
        "ref_audio": ("reference.wav", b"RIFF", "audio/wav"),
        "ref_text": (None, "Hello."),
        "cfg_scale": (None, "4"),
        "seed": (None, "7"),
    }


async def test_a_designed_voice_holds_by_taking_its_first_sentence_as_reference(
    breeze: Breeze,
) -> None:
    told: list[tuple[int, int, float]] = []
    voicing = Voicing(instruction="A warm, low voice.", seed=11)

    async with httpx.AsyncClient() as client:
        made = await generated(
            client,
            breeze.url,
            "First one. Second one. Third.",
            voicing,
            lambda one, of, seconds: told.append((one, of, seconds)),
        )

    first, second, third = breeze.asked
    assert first.text("text") == "First one."
    assert first.text("instruction") == "A warm, low voice."
    assert first.text("cfg_scale") == "4"
    assert first.text("seed") == "11"
    assert "ref_audio" not in first.fields
    for later in (second, third):
        assert later.text("instruction") == "A warm, low voice."
        assert later.text("ref_text") == "First one."
        assert later.fields["ref_audio"] == made.first[0]
    assert pcm_of(made.first[0])[0] == b"\x01\x00" * 12000
    assert made.first[1] == "First one."
    silence = bytes(12000)
    assert made.pcm == silence.join(n.to_bytes(2, "little") * 12000 for n in (1, 2, 3))
    assert made.seconds == pytest.approx(2.0)
    assert told[-1] == (3, 3, 1.5)
    assert {sentence for sentence, _, _ in told} == {1, 2, 3}


async def test_a_cloned_voice_takes_its_recording_as_reference_for_every_sentence(
    breeze: Breeze,
) -> None:
    recording = wav_of(b"\x05\x00" * 100)
    voicing = Voicing(reference=recording, reference_text="My own words.")

    async with httpx.AsyncClient() as client:
        await generated(client, breeze.url, "One. Two.", voicing, quiet)

    for asked in breeze.asked:
        assert asked.fields["ref_audio"] == recording
        assert asked.text("ref_text") == "My own words."
        assert "instruction" not in asked.fields
        assert "cfg_scale" not in asked.fields


async def test_a_refusal_of_the_server_is_told_with_what_it_said(breeze: Breeze) -> None:
    breeze.status = 422

    async with httpx.AsyncClient() as client:
        with pytest.raises(VoiceError, match="422") as raised:
            await spoken(client, breeze.url, Asked("Hi."), lambda made: None)

    assert raised.value.code == "server"
    assert "no" in str(raised.value)


async def test_half_a_sample_at_the_end_of_a_stream_is_dropped(breeze: Breeze) -> None:
    breeze.odd = True

    async with httpx.AsyncClient() as client:
        pcm = await spoken(client, breeze.url, Asked("Hi."), lambda made: None)

    assert len(pcm) == BYTES_A_SECOND // 2


async def test_a_server_that_is_not_there_is_said_to_be_unreachable() -> None:
    async with httpx.AsyncClient() as client:
        with pytest.raises(VoiceError) as raised:
            await spoken(client, f"http://127.0.0.1:{silent_port()}", Asked("Hi."), lambda m: None)

    assert raised.value.code == "unreachable"


async def test_nothing_to_say_is_refused(breeze: Breeze) -> None:
    async with httpx.AsyncClient() as client:
        with pytest.raises(VoiceError, match="no text"):
            await generated(client, breeze.url, " \n ", Voicing(), quiet)


def quiet(sentence: int, sentences: int, seconds: float) -> None:
    """Tells nothing of how far a generation has come."""
