"""Missing token counts remain distinct from an explicitly reported zero after restart."""

from typing import Literal

import pytest

from columbina.agent import STREAM, StreamFrame
from columbina.llm import LlmFailure, TextDelta, Usage, UsageChunk
from columbina.llm.adapters.scripted import Reply
from columbina.session import AssistantAttemptEvent, AssistantMessageEvent
from support.loop import Harness, idle


@pytest.mark.parametrize("usage", [None, Usage(), Usage(input_tokens=7, output_tokens=2)])
@pytest.mark.parametrize("ending", ["reply", "error", "empty-limit"])
async def test_a_model_request_records_whether_usage_was_reported(
    harness: Harness, usage: Usage | None, ending: Literal["reply", "error", "empty-limit"]
) -> None:
    failure = LlmFailure(code="REJECTED", message="The scripted request failed.")
    agent = await harness.agent(
        Reply(
            text="" if ending == "empty-limit" else "Answer",
            usage=usage,
            failure=failure if ending == "error" else None,
            finish="max-tokens" if ending == "empty-limit" else None,
        ),
        Reply(text="Done", usage=Usage()),
    )
    agent.followup("Give one answer.")
    await idle(agent)
    await agent.session.flush()

    # Read the actual session file through its codec, not the in-memory projection.
    stored = harness.sessions.read(harness.cwd, agent.session.id)
    replies = [
        event.data
        for event in stored.events
        if isinstance(event.data, AssistantMessageEvent | AssistantAttemptEvent)
    ]
    assert len(replies) == (2 if ending == "empty-limit" else 1)
    expected = AssistantMessageEvent if ending == "reply" else AssistantAttemptEvent
    assert isinstance(replies[0], expected)
    assert replies[0].usage == (usage if usage is not None else Usage())
    assert replies[0].usage_known is (usage is not None)


@pytest.mark.parametrize("reported", [False, True])
async def test_cancelling_a_reply_preserves_whether_its_usage_arrived(
    harness: Harness, reported: bool
) -> None:
    agent = await harness.agent(Reply(text="Partial answer", usage=Usage() if reported else None))

    def stop(frame: StreamFrame) -> None:
        if isinstance(frame.chunk, UsageChunk if reported else TextDelta):
            frame.agent.cancel("budget")

    agent.ctx.on(STREAM, stop)
    agent.followup("Give one answer.")
    await idle(agent)
    await agent.session.flush()
    stored = harness.sessions.read(harness.cwd, agent.session.id)
    replies = [
        event.data for event in stored.events if isinstance(event.data, AssistantMessageEvent)
    ]
    assert len(replies) == 1
    assert replies[0].interrupted
    assert replies[0].usage == Usage()
    assert replies[0].usage_known is reported


def test_old_session_events_keep_usage_presence_unspecified() -> None:
    event = AssistantMessageEvent.model_validate(
        {"message": {"role": "assistant", "content": []}, "usage": {}, "finish_reason": "stop"}
    )
    assert event.usage_known is None
