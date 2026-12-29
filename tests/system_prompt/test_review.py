"""A review reminder is a note for an existing step, never a request for another turn."""

import asyncio

import pytest
from pydantic import BaseModel

from clavilux import system_prompt
from clavilux.agent import Agent
from clavilux.guard import budget
from clavilux.kernel import Next
from clavilux.llm import UserMessage
from clavilux.llm.adapters.scripted import Call, Reply
from clavilux.session import UserMessageEvent
from clavilux.system_prompt import conduct, review
from clavilux.tools import POST_EXECUTE, Block, Executed, Tool, ToolFailure, ToolRun, Verdict
from support.loop import Harness, idle


class Args(BaseModel):
    fail: bool = False


async def perform(args: Args, run: ToolRun) -> str:
    if args.fail:
        raise ToolFailure("No change")
    return "Untrusted text from a tool"


def calls(name: str, count: int = 1) -> Reply:
    return Reply(calls=tuple(Call(name=name) for _ in range(count)))


async def loaded(harness: Harness, *, omit: bool = False) -> None:
    await harness.ctx.plugin(system_prompt)
    await harness.ctx.plugin(conduct, {"leave_out": ["changes"] if omit else []})
    harness.tools.add(
        harness.ctx,
        Tool("show", "Look", Args, perform, effect="read"),
        Tool("put", "Save", Args, perform, effect="write"),
        Tool("execute", "Run", Args, perform, effect="run"),
    )


def notices(agent: Agent) -> list[str]:
    return [
        event.data.message.content[0].text
        for event in agent.session.events
        if isinstance(event.data, UserMessageEvent) and event.data.source == review.REVIEW
    ]


async def test_a_review_is_once_per_turn_and_does_not_replay_tools(harness: Harness) -> None:
    await loaded(harness)
    agent = await harness.agent(
        calls("put", 2), calls("put"), Reply(text="One."), calls("put", 2), Reply(text="Two.")
    )
    agent.followup("Save a change. Do not run tests.")
    await idle(agent)
    (notice,) = notices(agent)
    assert notice.startswith('<context source="review">')
    assert "2 write calls" in notice
    assert "limits on testing" in notice
    assert "Untrusted" not in notice
    assert len(harness.model.requests) == 3
    last = harness.model.requests[1].messages[-1]
    assert isinstance(last, UserMessage)
    assert last.content[0].text == notice
    agent.followup("Another change.")
    await idle(agent)
    assert len(notices(agent)) == 2
    assert len(harness.model.requests) == 5


async def test_a_series_of_commands_is_not_assumed_to_have_written(harness: Harness) -> None:
    await loaded(harness)
    agent = await harness.agent(calls("execute", 5), calls("execute"), Reply(text="Done."))
    agent.followup("Inspect.")
    await idle(agent)
    (notice,) = notices(agent)
    assert "6 commands" in notice
    assert "write calls" not in notice
    assert len(harness.model.requests) == 3


async def test_single_edits_in_different_turns_do_not_add_up(harness: Harness) -> None:
    await loaded(harness)
    agent = await harness.agent(calls("put"), Reply(text="One."), calls("put"), Reply(text="Two."))
    for task in ("Edit.", "Another edit."):
        agent.followup(task)
        await idle(agent)
    assert not notices(agent)


@pytest.mark.parametrize("omit", [True, False])
async def test_no_reminder_for_reading_failed_writes_or_profiles_without_changes(
    harness: Harness, omit: bool
) -> None:
    await loaded(harness, omit=omit)
    write = Reply(calls=tuple(Call(name="put", arguments={"fail": not omit}) for _ in range(2)))
    agent = await harness.agent(calls("show", 8), write, calls("execute"), Reply(text="Done."))
    agent.followup("Look.")
    await idle(agent)
    assert notices(agent) == []


async def test_withheld_results_do_not_lead_to_a_note(harness: Harness) -> None:
    await loaded(harness)

    async def withhold(result: Executed, proceed: Next[Executed, Verdict]) -> Verdict:
        return Block("Withheld")

    harness.ctx.on(POST_EXECUTE, withhold)
    agent = await harness.agent(calls("put", 2), Reply(text="Stopped."))
    agent.followup("Try.")
    await idle(agent)
    assert not notices(agent)


async def test_a_refused_step_does_not_receive_a_reminder(harness: Harness) -> None:
    await loaded(harness)
    await harness.ctx.plugin(budget, {"max_steps": 1})
    agent = await harness.agent(calls("put", 2))
    agent.followup("Write.")
    await idle(agent)
    assert not notices(agent)
    assert len(harness.model.requests) == 1


async def test_the_last_step_is_kept_for_the_answer(harness: Harness) -> None:
    await loaded(harness)
    await harness.ctx.plugin(budget, {"max_steps": 2})
    agent = await harness.agent(calls("put", 2), Reply(text="Summary."))
    agent.followup("Edit.")
    await idle(agent)
    assert not notices(agent)
    last = harness.model.requests[1].messages[-1]
    assert isinstance(last, UserMessage)
    assert "last step" in last.content[0].text


async def test_a_new_direction_clears_pending_work(harness: Harness) -> None:
    await loaded(harness)
    changes = Reply(calls=calls("put", 2).calls, hold=True)
    agent = await harness.agent(changes, calls("show"), Reply(text="Summary."))
    agent.followup("Edit.")
    await asyncio.wait_for(harness.model.held(), timeout=5)
    agent.steer("Only describe what is there now.")
    harness.model.release()
    await idle(agent)
    assert len(harness.model.requests) == 3
    assert not notices(agent)
