"""``columbina acp``: conversations that an editor holds over the Agent Client Protocol."""

import asyncio
import contextlib
import itertools
import json
import logging
from collections.abc import AsyncGenerator, AsyncIterator
from dataclasses import dataclass
from pathlib import Path
from typing import Any, cast

import pytest
import yaml
from pydantic import BaseModel

import columbina.approval
import columbina.apps.acp
import columbina.fs
import columbina.permissions
import columbina.sandbox
from columbina.agent import PRE_STEP, STREAM, Agent, Reject, StepDecision, StepInfo, StreamFrame
from columbina.approval import APPROVAL, ApprovalRequest, Outcome
from columbina.apps import FRONTEND
from columbina.apps.acp import plan_of, said_in, stop_of, title_of
from columbina.apps.launcher import main
from columbina.apps.serve import wire as wire_module
from columbina.apps.serve.rpc import INTERNAL_ERROR, INVALID_PARAMS, INVALID_REQUEST, RpcError
from columbina.apps.serve.wire import WIRE
from columbina.kernel import Next
from columbina.llm import LlmFailure, TextBlock, TextDelta, Usage
from columbina.llm.adapters.scripted import Call, Reply
from columbina.permissions import PERMISSIONS
from columbina.session import SESSION_EVENT, Committed, TurnEndEvent
from columbina.tools import Tool, ToolRun
from columbina.workflows.config import Config as WorkflowsConfig
from columbina.workflows.events import WORKFLOW_EVENTS, WORKFLOW_UPDATE, RunUpdate
from columbina.workflows.mode import Mode
from columbina.workflows.records import RunRecord, RunStore
from columbina.workflows.service import WORKFLOWS, Workflows
from columbina.workflows.tool import WorkflowTool
from columbina.workflows.types import AgentOrder, AgentState, RunStatus
from columbina.workflows.views import (
    AgentRow,
    BudgetView,
    Counts,
    FallbackView,
    PhaseView,
    RunSummary,
)
from support.launch import profile
from support.links import link_directory
from support.loop import MODEL, Harness
from support.spellings import needs_case_ignored
from support.wires import Far
from workflows.test_service import Runner

LOGGER = "columbina.apps.acp"

# Guessed bounds, never run yet: a guard against a test that hangs, not a limit of the product.
GUARD_SECONDS = 10


class Looked(BaseModel):
    path: str


async def peeked(args: Looked, run: ToolRun) -> str:
    if args.path == "missing":
        raise FileNotFoundError("there is no such file")
    return f"what {args.path} holds"


class Editor:
    """The program, loaded on the loop of a test, and the editor that the test plays."""

    def __init__(self, harness: Harness, far: Far, running: "asyncio.Future[int]") -> None:
        self.harness = harness
        self.far = far
        self.running = running

    async def session(self, capabilities: object = None) -> str:
        """Greet, begin a session in the working directory, and return its id.

        The greeting says what the editor can do where that is given.
        """
        greeting: dict[str, Any] = {"protocolVersion": 1}
        if capabilities is not None:
            greeting["clientCapabilities"] = capabilities
        await self.far.result("initialize", greeting)
        made = await self.far.result(
            "session/new", {"cwd": str(self.harness.cwd), "mcpServers": []}
        )
        return made["sessionId"]

    def agent(self) -> Agent:
        (agent,) = self.harness.agents.live.values()
        return agent

    def updates(self, kind: str) -> list[dict[str, Any]]:
        return [
            told["update"]
            for told in self.far.told("session/update")
            if told["update"]["sessionUpdate"] == kind
        ]


@contextlib.asynccontextmanager
async def editing(harness: Harness, far: Far | None = None) -> AsyncGenerator[Editor]:
    far = Far() if far is None else far
    harness.ctx.provide(WIRE, far)
    await harness.ctx.plugin(columbina.apps.acp, {"model": MODEL.model_dump(), "cwd": harness.cwd})
    running = asyncio.ensure_future(harness.ctx.use(FRONTEND).run())
    yield Editor(harness, far, running)
    if not running.done():
        far.hang_up()
    assert await asyncio.wait_for(running, 10) == 0
    assert far.closed
    assert far.answered_too_often() == []


@pytest.fixture
async def editor(harness: Harness) -> AsyncIterator[Editor]:
    async with editing(harness) as held:
        yield held


def peek_tool(harness: Harness) -> None:
    harness.tools.add(
        harness.ctx,
        Tool(name="peek", description="Look.", parameters=Looked, execute=peeked, effect="read"),
    )


# Greeting and sessions


async def test_the_editor_is_told_what_this_side_can_do(editor: Editor) -> None:
    greeted = await editor.far.result(
        "initialize", {"protocolVersion": 3, "clientCapabilities": {}}
    )

    assert greeted["protocolVersion"] == 1
    assert greeted["agentCapabilities"]["loadSession"] is False
    assert greeted["agentCapabilities"]["promptCapabilities"] == {
        "image": False,
        "audio": False,
        "embeddedContext": True,
    }
    assert greeted["authMethods"] == []
    assert greeted["agentInfo"]["name"] == "columbina"


async def test_a_session_is_begun_in_the_directory_that_the_editor_names(
    editor: Editor, caplog: pytest.LogCaptureFixture
) -> None:
    with caplog.at_level(logging.INFO, LOGGER):
        made = await editor.far.result(
            "session/new", {"cwd": str(editor.harness.cwd), "mcpServers": [{"name": "x"}]}
        )

    assert editor.agent().id == made["sessionId"]
    assert editor.agent().spec.cwd == editor.harness.cwd
    assert "those of the profile are used instead" in caplog.text


@needs_case_ignored
async def test_a_session_in_a_directory_written_in_another_case_is_kept_where_its_sessions_are(
    editor: Editor,
) -> None:
    peek_tool(editor.harness)
    editor.harness.model.add(
        Reply(calls=(Call(name="peek", arguments={"path": "a.txt"}, call_id="c1"),)),
        Reply(text="Done."),
    )
    cwd = editor.harness.cwd
    named = cwd.with_name(cwd.name.upper())
    await editor.far.result("initialize", {"protocolVersion": 1})
    made = await editor.far.result("session/new", {"cwd": str(named), "mcpServers": []})

    await editor.far.result(
        "session/prompt",
        {"sessionId": made["sessionId"], "prompt": [{"type": "text", "text": "Peek."}]},
    )

    assert editor.agent().spec.cwd == cwd
    assert [one.id for one in editor.harness.sessions.stored(cwd)] == [made["sessionId"]]
    (call,) = editor.updates("tool_call")
    assert call["locations"] == [{"path": str(named / "a.txt")}]


async def test_a_place_in_the_directory_is_told_as_the_editor_knows_it_and_another_as_it_is(
    editor: Editor,
) -> None:
    cwd = editor.harness.cwd
    named = cwd.with_name("linked")
    link_directory(named, cwd)
    elsewhere = cwd.parent / "elsewhere.txt"
    peek_tool(editor.harness)
    editor.harness.model.add(
        Reply(calls=(Call(name="peek", arguments={"path": str(cwd / "a.txt")}, call_id="c1"),)),
        Reply(calls=(Call(name="peek", arguments={"path": str(elsewhere)}, call_id="c2"),)),
        Reply(text="Done."),
    )
    await editor.far.result("initialize", {"protocolVersion": 1})
    made = await editor.far.result("session/new", {"cwd": str(named), "mcpServers": []})

    await editor.far.result(
        "session/prompt",
        {"sessionId": made["sessionId"], "prompt": [{"type": "text", "text": "Peek."}]},
    )

    assert editor.agent().spec.cwd == cwd
    inside, outside = editor.updates("tool_call")
    # The agent names the place as it works there, and the editor knows it by its own name.
    assert inside["locations"] == [{"path": str(named / "a.txt")}]
    assert outside["locations"] == [{"path": str(elsewhere)}]


@pytest.mark.parametrize("cwd", ["relative", "missing"])
async def test_a_session_is_not_begun_where_there_is_no_directory(editor: Editor, cwd: str) -> None:
    named = cwd if cwd == "relative" else str(editor.harness.cwd / cwd)

    code, said = await editor.far.refusal("session/new", {"cwd": named, "mcpServers": []})

    assert code == INVALID_PARAMS
    assert "is not an absolute path of a directory" in said


async def test_a_session_that_cannot_be_begun_is_said(
    editor: Editor, monkeypatch: pytest.MonkeyPatch
) -> None:
    from columbina.agent import AgentError, Agents

    async def refused(*args: object, **more: object) -> object:
        raise AgentError("no room")

    monkeypatch.setattr(Agents, "create", refused)

    code, said = await editor.far.refusal(
        "session/new", {"cwd": str(editor.harness.cwd), "mcpServers": []}
    )

    assert (code, said) == (INTERNAL_ERROR, "The session cannot be begun: no room.")


# A prompt


async def test_a_prompt_is_answered_with_the_reply_as_it_is_written(editor: Editor) -> None:
    editor.harness.model.add(Reply(reasoning="Think.", text="Hello there."))
    session = await editor.session()

    answer = await editor.far.result(
        "session/prompt",
        {
            "sessionId": session,
            "prompt": [
                {"type": "text", "text": "Look at"},
                {"type": "resource_link", "uri": "file:///a.txt", "name": "a.txt"},
                {"type": "resource", "resource": {"uri": "file:///b.txt", "text": "bee"}},
            ],
        },
    )

    assert answer == {"stopReason": "end_turn"}
    (request,) = editor.harness.model.requests
    said = cast("TextBlock", request.messages[-1].content[-1]).text
    assert said == (
        'Look at\n\n[a.txt](file:///a.txt)\n\n<resource uri="file:///b.txt">\nbee\n</resource>'
    )
    thought = "".join(one["content"]["text"] for one in editor.updates("agent_thought_chunk"))
    written = "".join(one["content"]["text"] for one in editor.updates("agent_message_chunk"))
    assert (thought, written) == ("Think.", "Hello there.")
    assert {told["sessionId"] for told in editor.far.told("session/update")} == {session}


async def test_a_call_of_a_tool_is_told_as_it_begins_and_ends(editor: Editor) -> None:
    peek_tool(editor.harness)
    editor.harness.model.add(
        Reply(calls=(Call(name="peek", arguments={"path": "a.txt"}, call_id="c1"),)),
        Reply(calls=(Call(name="peek", arguments={"path": "missing"}, call_id="c2"),)),
        Reply(text="Done."),
    )
    session = await editor.session()

    answer = await editor.far.result(
        "session/prompt", {"sessionId": session, "prompt": [{"type": "text", "text": "Peek."}]}
    )

    assert answer == {"stopReason": "end_turn"}
    first, second = editor.updates("tool_call")
    assert first == {
        "sessionUpdate": "tool_call",
        "toolCallId": "c1",
        "title": "peek: a.txt",
        "kind": "read",
        "status": "pending",
        "rawInput": {"path": "a.txt"},
        "locations": [{"path": str(editor.harness.cwd / "a.txt")}],
    }
    assert second["toolCallId"] == "c2"
    done, failed = editor.updates("tool_call_update")
    assert (done["toolCallId"], done["status"]) == ("c1", "completed")
    assert done["content"] == [
        {"type": "content", "content": {"type": "text", "text": "what a.txt holds"}}
    ]
    assert (failed["toolCallId"], failed["status"]) == ("c2", "failed")


async def test_a_call_that_tells_little_of_itself_is_told_as_it_is(editor: Editor) -> None:
    editor.harness.model.add(
        Reply(calls=(Call(name="web_search", arguments={"q": 1}, call_id="c1"),)),
        Reply(calls=(Call(name="nowhere", arguments="{", call_id="c2"),)),
        Reply(text="Done."),
    )
    session = await editor.session()

    await editor.far.result(
        "session/prompt", {"sessionId": session, "prompt": [{"type": "text", "text": "Go."}]}
    )

    first, second = editor.updates("tool_call")
    assert (first["kind"], first["rawInput"], "locations" in first) == ("search", {"q": 1}, False)
    assert (second["title"], second["kind"], second["rawInput"]) == ("nowhere", "other", "{")


async def test_what_happens_elsewhere_is_not_told_of_a_session(
    editor: Editor, harness: Harness
) -> None:
    harness.model.add(Reply(text="Hi."))
    session = await editor.session()
    mine = editor.agent()
    await editor.far.result(
        "session/prompt", {"sessionId": session, "prompt": [{"type": "text", "text": "Go."}]}
    )
    other = await harness.agents.create(harness.ctx, harness.spec(), session_id="other")
    before = len(editor.far.heard)

    mine.ctx.emit(SESSION_EVENT, Committed(other.session, mine.session.events[-1]))
    mine.ctx.emit(STREAM, StreamFrame(other, 1, 1, TextDelta(index=0, text="elsewhere")))

    assert len(editor.far.heard) == before


async def test_a_prompt_that_does_not_end_when_the_editor_leaves_is_broken_off(
    harness: Harness, monkeypatch: pytest.MonkeyPatch
) -> None:
    monkeypatch.setattr(columbina.apps.acp, "_LAST_WORK_SECONDS", 0.01)
    async with editing(harness) as editor:
        session = await editor.session()

        agent = editor.agent()
        rested = agent.when_idle
        waited: list[None] = []

        async def never_for_the_prompt() -> None:
            # The prompt waits for good. When the program ends the agent, it is at rest.
            waited.append(None)
            if len(waited) == 1:
                await asyncio.Event().wait()
            await rested()

        monkeypatch.setattr(agent, "when_idle", never_for_the_prompt)
        asked = editor.far.ask(
            "session/prompt", {"sessionId": session, "prompt": [{"type": "text", "text": "Go."}]}
        )
        await asyncio.sleep(0.05)

    (answer,) = editor.far.answers(asked)
    assert answer["error"] == {"code": INTERNAL_ERROR, "message": "The program is leaving."}


async def test_a_prompt_that_is_cancelled_is_answered_so(editor: Editor) -> None:
    editor.harness.model.add(Reply(text="slow", hold=True))
    session = await editor.session()
    asked = editor.far.ask(
        "session/prompt", {"sessionId": session, "prompt": [{"type": "text", "text": "Go."}]}
    )
    await asyncio.wait_for(editor.harness.model.held(), 5)

    second = await editor.far.refusal(
        "session/prompt", {"sessionId": session, "prompt": [{"type": "text", "text": "Again."}]}
    )
    editor.far.say({"jsonrpc": "2.0", "method": "session/cancel", "params": {"sessionId": session}})

    answer = await editor.far.answer(asked)
    assert answer["result"] == {"stopReason": "cancelled"}
    assert second == (INVALID_REQUEST, "The session answers a prompt already.")


async def test_a_prompt_that_is_cancelled_as_its_turn_ends_is_answered_so(
    editor: Editor, monkeypatch: pytest.MonkeyPatch
) -> None:
    editor.harness.model.add(Reply(text="done", hold=True))
    session = await editor.session()
    asked = editor.far.ask(
        "session/prompt", {"sessionId": session, "prompt": [{"type": "text", "text": "Go."}]}
    )
    await asyncio.wait_for(editor.harness.model.held(), 5)

    # The cancel comes too late to stop anything: the turn ends as it would have.
    def too_late(why: str) -> None:
        editor.harness.model.release()

    monkeypatch.setattr(editor.agent(), "cancel", too_late)

    editor.far.say({"jsonrpc": "2.0", "method": "session/cancel", "params": {"sessionId": session}})

    answer = await editor.far.answer(asked)
    assert answer["result"] == {"stopReason": "cancelled"}


async def test_a_prompt_whose_turn_fails_is_refused_with_why(editor: Editor) -> None:
    failure = LlmFailure(message="the key is not valid", code="AUTH", status=401)
    editor.harness.model.add(Reply(failure=failure))
    session = await editor.session()

    code, said = await editor.far.refusal(
        "session/prompt", {"sessionId": session, "prompt": [{"type": "text", "text": "Go."}]}
    )

    assert code == INTERNAL_ERROR
    assert said.startswith("The turn failed: ")


async def test_a_prompt_whose_agent_has_stopped_for_good_is_refused(
    editor: Editor, monkeypatch: pytest.MonkeyPatch
) -> None:
    session = await editor.session()

    async def broken() -> None:
        raise RuntimeError("the log cannot be written")

    monkeypatch.setattr(editor.agent(), "when_idle", broken)

    code, said = await editor.far.refusal(
        "session/prompt", {"sessionId": session, "prompt": [{"type": "text", "text": "Go."}]}
    )

    assert (code, said) == (INTERNAL_ERROR, "The agent has stopped: the log cannot be written.")


@pytest.mark.parametrize(
    ("prompt", "said"),
    [
        ([{"type": "image", "data": "", "mimeType": "image/png"}], "'image' is not taken"),
        ([{"type": "resource", "resource": {"uri": "x", "blob": "AA=="}}], "only with its text"),
        ([{"type": "text", "text": "  "}], "There is nothing in the prompt"),
    ],
)
async def test_a_prompt_that_cannot_be_given_is_refused(
    editor: Editor, prompt: list[dict[str, Any]], said: str
) -> None:
    session = await editor.session()

    code, refusal = await editor.far.refusal(
        "session/prompt", {"sessionId": session, "prompt": prompt}
    )

    assert code == INVALID_PARAMS
    assert said in refusal


async def test_what_the_editor_asks_wrongly_is_refused(editor: Editor) -> None:
    far = editor.far

    assert await far.refusal("session/load", {}) == (-32601, "There is no method session/load.")
    code, said = await far.refusal("session/prompt", {"sessionId": "s"})
    assert (code, said.startswith("The params of session/prompt are not right: prompt")) == (
        INVALID_PARAMS,
        True,
    )
    assert await far.refusal("session/prompt", {"sessionId": "nobody", "prompt": []}) == (
        INVALID_PARAMS,
        "There is no session nobody.",
    )
    far.write(None)
    far.write(b"   ")
    far.write(b"{")
    await far.until(lambda: len(far.heard) == 5)
    assert [message["error"]["code"] for message in far.heard[3:]] == [INVALID_REQUEST, -32700]


async def test_what_the_editor_says_unasked_is_heard_or_passed_over(
    editor: Editor, caplog: pytest.LogCaptureFixture
) -> None:
    session = await editor.session()

    unasked: list[dict[str, Any]] = [
        {"method": "session/elsewhere", "params": {}},
        {"method": "session/cancel", "params": {}},
        {"method": "session/cancel", "params": {"sessionId": "nobody"}},
        {"method": "session/cancel", "params": {"sessionId": session}},
        {"id": 99, "result": {}},
    ]
    with caplog.at_level(logging.DEBUG, LOGGER):
        for said in unasked:
            editor.far.say({"jsonrpc": "2.0", **said})
        await editor.far.result("initialize", {"protocolVersion": 1})

    assert "session/elsewhere, which means nothing here" in caplog.text
    assert "a session/cancel names no session" in caplog.text
    assert "an answer to 99 came, and nothing waits for it" in caplog.text
    assert editor.agent().at_rest


async def test_a_request_that_fails_inside_is_answered_all_the_same(
    editor: Editor, monkeypatch: pytest.MonkeyPatch, caplog: pytest.LogCaptureFixture
) -> None:
    def broken(*args: object) -> str:
        raise RuntimeError("inside")

    monkeypatch.setattr(columbina.apps.acp, "text", broken)

    with caplog.at_level(logging.ERROR, LOGGER):
        code, said = await editor.far.refusal("initialize", {"protocolVersion": 1})

    assert (code, said) == (
        INTERNAL_ERROR,
        "Something went wrong inside this program. Its log says what.",
    )
    assert "the request initialize failed" in caplog.text


async def test_a_prompt_that_runs_when_the_editor_leaves_is_broken_off(harness: Harness) -> None:
    harness.model.add(Reply(text="slow", hold=True))
    async with editing(harness) as editor:
        session = await editor.session()
        asked = editor.far.ask(
            "session/prompt", {"sessionId": session, "prompt": [{"type": "text", "text": "Go."}]}
        )
        await asyncio.wait_for(harness.model.held(), 5)
        editor.far.hang_up()
        await asyncio.wait_for(editor.running, 10)

    (answer,) = editor.far.answers(asked)
    assert "result" in answer or answer["error"]["code"] == INTERNAL_ERROR


async def test_an_agent_that_cannot_be_ended_is_noted(
    harness: Harness, caplog: pytest.LogCaptureFixture, monkeypatch: pytest.MonkeyPatch
) -> None:
    with caplog.at_level(logging.ERROR, LOGGER):
        async with editing(harness) as editor:
            await editor.session()
            agent = editor.agent()

            async def broken() -> None:
                raise RuntimeError("stuck")

            monkeypatch.setattr(agent, "when_idle", broken)

    assert "stopped for good: stuck" in caplog.text


# Questions


async def put(editor: Editor, request: ApprovalRequest) -> "asyncio.Future[Outcome]":
    approval = editor.harness.ctx.use(APPROVAL)
    before = len(editor.far.asked())
    answering = asyncio.ensure_future(approval.ask(editor.agent().ctx, request))
    await editor.far.until(lambda: len(editor.far.asked()) > before or answering.done())
    return answering


def question(agent: Agent, **other: Any) -> ApprovalRequest:
    asked: dict[str, Any] = {
        "tool": "peek",
        "summary": "peek: a.txt",
        "reason": "No rule allows this.",
        "target": "a.txt",
        **other,
    }
    return ApprovalRequest(session=agent.session, call_id="c-1", **asked)


async def asking(editor: Editor, *, permissions: bool = False) -> None:
    harness = editor.harness
    if permissions:
        for plugin in (columbina.fs, columbina.sandbox):
            await harness.ctx.plugin(plugin)
    await harness.ctx.plugin(columbina.approval)
    if permissions:
        await harness.ctx.plugin(columbina.permissions, {"preset": "workspace-write"})
    peek_tool(harness)
    await editor.session()


@pytest.mark.parametrize(
    ("answer", "outcome"),
    [
        ({"outcome": {"outcome": "selected", "optionId": "allow"}}, "allowed-once"),
        ({"outcome": {"outcome": "selected", "optionId": "reject"}}, "rejected"),
        ({"outcome": {"outcome": "cancelled"}}, "rejected"),
        (None, "rejected"),
    ],
)
async def test_a_call_that_needs_a_yes_is_put_to_the_editor(
    editor: Editor, answer: dict[str, Any] | None, outcome: Outcome
) -> None:
    await asking(editor)
    answering = await put(editor, question(editor.agent()))

    (asked,) = editor.far.asked()
    assert asked["method"] == "session/request_permission"
    params = asked["params"]
    assert params["toolCall"] == {
        "toolCallId": "c-1",
        "title": "peek: a.txt",
        "kind": "read",
        "status": "pending",
        "content": [
            {"type": "content", "content": {"type": "text", "text": "No rule allows this."}}
        ],
    }
    # Without the permissions, nothing would write a longer yes down.
    assert [option["optionId"] for option in params["options"]] == ["allow", "reject"]
    if answer is None:
        editor.far.fail(asked["id"])
    else:
        editor.far.reply(asked["id"], answer)
    assert await asyncio.wait_for(answering, 5) == outcome


async def test_a_longer_yes_is_written_down(editor: Editor) -> None:
    await asking(editor, permissions=True)
    agent = editor.agent()
    answering = await put(editor, question(agent, standing="peek of a.txt"))

    (asked,) = editor.far.asked()
    always = asked["params"]["options"][1]
    assert always == {
        "optionId": "allow-always",
        "name": "Allow, and do not ask again about peek of a.txt",
        "kind": "allow_always",
    }
    editor.far.reply(asked["id"], {"outcome": {"outcome": "selected", "optionId": "allow-always"}})

    assert await asyncio.wait_for(answering, 5) == "allowed-once"
    assert editor.harness.ctx.use(PERMISSIONS).granted(agent.session) == (("peek", "a.txt"),)


async def test_a_longer_yes_that_cannot_be_written_down_is_a_yes_for_once(
    editor: Editor, monkeypatch: pytest.MonkeyPatch, caplog: pytest.LogCaptureFixture
) -> None:
    await asking(editor, permissions=True)
    granting = editor.harness.ctx.use(PERMISSIONS)

    def refused(*args: object) -> None:
        raise ValueError("no room")

    monkeypatch.setattr(type(granting), "grant", refused)
    answering = await put(editor, question(editor.agent(), standing="peek of a.txt"))
    (asked,) = editor.far.asked()

    with caplog.at_level(logging.WARNING, LOGGER):
        editor.far.reply(
            asked["id"], {"outcome": {"outcome": "selected", "optionId": "allow-always"}}
        )
        assert await asyncio.wait_for(answering, 5) == "allowed-once"

    assert "could not be written down: no room" in caplog.text


async def test_a_question_of_another_session_is_not_put_to_the_editor(
    editor: Editor, harness: Harness
) -> None:
    await asking(editor)
    mine = editor.agent()
    other = await harness.agents.create(harness.ctx, harness.spec(), session_id="other")

    outcome = await editor.harness.ctx.use(APPROVAL).ask(mine.ctx, question(other))

    assert outcome == "unavailable"
    assert editor.far.asked() == []


# The parts


@pytest.mark.parametrize(
    ("arguments", "title"),
    [
        ('{"path": "a.txt"}', "peek: a.txt"),
        ('{"command": "git   status\\n"}', "peek: git status"),
        ('{"query": "' + "x" * 100 + '"}', "peek: " + "x" * 77 + "..."),
        ('{"other": 1}', "peek"),
        ('{"path": ""}', "peek"),
        ("[1]", "peek"),
        ("{", "peek"),
    ],
)
def test_a_call_is_titled_by_what_it_acts_on(arguments: str, title: str) -> None:
    assert title_of("peek", arguments) == title


@pytest.mark.parametrize(
    ("reason", "stop"),
    [
        ("completed", "end_turn"),
        ("aborted", "cancelled"),
        ("blocked", "max_turn_requests"),
        ("max-tokens", "max_tokens"),
        ("interrupted", "end_turn"),
    ],
)
def test_the_end_of_a_turn_is_said_as_the_protocol_says_it(reason: Any, stop: str) -> None:
    assert stop_of(TurnEndEvent(turn=1, reason=reason)) == stop
    assert stop_of(None) == "end_turn"


@pytest.mark.parametrize(
    ("ended", "said"),
    [
        (TurnEndEvent(turn=1, reason="error", detail="it broke"), "The turn failed: it broke."),
        (TurnEndEvent(turn=1, reason="error", code="AUTH"), "The turn failed: AUTH."),
        (TurnEndEvent(turn=1, reason="error"), "The turn failed: an error."),
    ],
)
def test_a_turn_that_failed_is_said_as_an_error(ended: TurnEndEvent, said: str) -> None:
    with pytest.raises(RpcError, match=said):
        stop_of(ended)


def test_a_prompt_of_links_alone_is_given() -> None:
    assert said_in([{"type": "resource_link", "uri": "file:///x"}]) == "[file:///x](file:///x)"


# The command line


def test_the_program_for_an_editor_can_be_printed_instead_of_run(
    home: Path, work: Path, capsys: pytest.CaptureFixture[str]
) -> None:
    code = main(["acp", "--cwd", str(work), "--dump-config"])

    entries = {entry["id"]: entry for entry in yaml.safe_load(capsys.readouterr().out)}
    assert code == 0
    assert entries["frontend"]["plugin"] == "columbina.apps.acp"
    assert entries["frontend"]["config"]["cwd"] == str(work)


def test_the_program_for_an_editor_speaks_over_the_wire_of_its_process(
    home: Path, work: Path, tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    far = Far()
    monkeypatch.setattr(wire_module, "taken", lambda: far)
    far.say({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": 1}})
    far.say(
        {
            "jsonrpc": "2.0",
            "id": 2,
            "method": "session/new",
            "params": {"cwd": str(work), "mcpServers": []},
        }
    )
    far.hang_up()

    chosen = profile(tmp_path, extends="acp")

    code = main(["acp", "--profile", chosen, "--cwd", str(work)])

    assert code == 0
    greeted, made = far.heard
    assert greeted["result"]["protocolVersion"] == 1
    assert isinstance(made["result"]["sessionId"], str)
    assert far.closed


def test_the_program_for_an_editor_needs_a_wire(
    home: Path, work: Path, monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
) -> None:
    def none() -> object:
        raise OSError("closed")

    monkeypatch.setattr(wire_module, "taken", none)

    assert main(["acp", "--cwd", str(work)]) == 2
    assert "'columbina acp' talks over its standard input and output" in capsys.readouterr().err


# Workflows


@dataclass
class Workshop:
    """The workflows as ``acp.yml`` loads them, composed here with that config by hand."""

    service: Workflows
    store: RunStore
    runner: Runner

    async def records(self, cwd: Path) -> list[RunRecord]:
        """Return the records of the runs of a working directory, the newest first."""
        listed = await self.service.listed(cwd, superseded=True)
        return [self.store.read(self.store.files(cwd, one.run_id)) for one in listed]


@contextlib.asynccontextmanager
async def composed(harness: Harness, *, concurrent: int | None = None) -> AsyncGenerator[Workshop]:
    """Load what the workflows need, and the workflows with the config of ``acp.yml``.

    A test whose agents must run side by side says how many may, whatever the machine.
    """
    for plugin in (columbina.fs, columbina.sandbox, columbina.approval, columbina.permissions):
        await harness.ctx.plugin(plugin)
    harness.sessions.declare(harness.ctx, *WORKFLOW_EVENTS)
    home = harness.cwd / "runs"
    config = WorkflowsConfig(home=home, background=False, approvals="never", concurrent=concurrent)
    store = RunStore(home)
    runner = Runner()
    service = Workflows(
        harness.ctx,
        config,
        agents=harness.agents,
        sessions=harness.sessions,
        runner=runner,
        mode=Mode(harness.ctx, guideline=config.guideline),
        store=store,
    )
    harness.ctx.provide(WORKFLOWS, service)
    tool = WorkflowTool(harness.ctx, service, harness.agents, store)
    harness.tools.add(harness.ctx, tool.tool)
    harness.ctx.use(PERMISSIONS).consents.add(harness.ctx, "workflows", tool.consent)
    try:
        yield Workshop(service, store, runner)
    finally:
        await service.close()


META = 'META = {"name": "check", "description": "Check the work in parts."}\n'


def started(body: str) -> Call:
    """Return the call of the tool that runs a workflow with this body."""
    return Call(name="workflow", arguments={"script": META + body}, call_id="w1")


def prompted(editor: Editor, session: str) -> int:
    return editor.far.ask(
        "session/prompt", {"sessionId": session, "prompt": [{"type": "text", "text": "Check."}]}
    )


async def question_of(editor: Editor) -> dict[str, Any]:
    """Wait for the one question that the editor is asked, and return it."""
    await editor.far.until(lambda: editor.far.asked() != [])
    (asked,) = editor.far.asked()
    return asked


def answered(editor: Editor, asked: dict[str, Any], option: str) -> None:
    editor.far.reply(asked["id"], {"outcome": {"outcome": "selected", "optionId": option}})


def in_progress(editor: Editor) -> list[tuple[str, str]]:
    return [
        (update["toolCallId"], update["content"][0]["content"]["text"])
        for update in editor.updates("tool_call_update")
        if update["status"] == "in_progress"
    ]


async def test_the_editor_is_asked_before_a_workflow_begins_and_a_yes_runs_it_on_its_call(
    harness: Harness,
) -> None:
    async with composed(harness) as shop, editing(harness) as editor:
        harness.model.add(Reply(calls=(started("return 'checked'"),)), Reply(text="Done."))
        session = await editor.session()
        asked = prompted(editor, session)

        question = await question_of(editor)

        assert question["method"] == "session/request_permission"
        call = question["params"]["toolCall"]
        assert call["toolCallId"] == "w1"
        assert call["title"].startswith("workflow: Start a workflow.")
        assert await shop.records(harness.cwd) == []
        answered(editor, question, "allow")
        answer = await editor.far.answer(asked)
        assert answer["result"] == {"stopReason": "end_turn"}
        (record,) = await shop.records(harness.cwd)
        assert record.status == "completed"
        assert (record.delivery, record.approvals) == ("foreground", "never")
        (done,) = [
            update
            for update in editor.updates("tool_call_update")
            if update["status"] == "completed"
        ]
        assert done["toolCallId"] == "w1"
        assert '"result":"checked"' in done["content"][0]["content"]["text"]


async def test_a_no_from_the_editor_begins_no_workflow(harness: Harness) -> None:
    async with composed(harness) as shop, editing(harness) as editor:
        harness.model.add(Reply(calls=(started("return 1"),)), Reply(text="Not run."))
        session = await editor.session()
        asked = prompted(editor, session)

        answered(editor, await question_of(editor), "reject")

        answer = await editor.far.answer(asked)
        assert answer["result"] == {"stopReason": "end_turn"}
        assert await shop.records(harness.cwd) == []
        (refused,) = editor.updates("tool_call_update")
        assert (refused["toolCallId"], refused["status"]) == ("w1", "failed")


async def test_the_editor_is_told_on_its_call_how_a_workflow_is_getting_on(
    harness: Harness, monkeypatch: pytest.MonkeyPatch
) -> None:
    # The clock stands still: the editor is told once and no more.
    monkeypatch.setattr(columbina.apps.acp, "_now", lambda: 100.0)
    async with composed(harness) as shop, editing(harness) as editor:
        harness.model.add(Reply(calls=(started("return await agent('look')"),)), Reply(text="Ok."))
        session = await editor.session()
        asked = prompted(editor, session)
        answered(editor, await question_of(editor), "allow")
        order = await asyncio.wait_for(shop.runner.delegate.entered.get(), GUARD_SECONDS)

        told = in_progress(editor)
        shop.runner.delegate.release(order.key)

        assert (await editor.far.answer(asked))["result"] == {"stopReason": "end_turn"}
        assert told == [("w1", "check: 0 of 0 agents done, 0 running")]
        assert in_progress(editor) == told
        statuses = [update["status"] for update in editor.updates("tool_call_update")]
        assert statuses == ["in_progress", "completed"]


def summary(
    run_id: str,
    session_id: str,
    call_id: str | None,
    *,
    done: int = 0,
    status: RunStatus = "running",
    phases: tuple[PhaseView, ...] = (),
) -> RunSummary:
    """Return the snapshot of a run, as the workflows tell of one."""
    return RunSummary(
        run_id=run_id,
        session_id=session_id,
        call_id=call_id,
        name="check",
        description="Check the work in parts.",
        status=status,
        held=None,
        detail=None,
        started_at=0,
        ended_at=None,
        phases=phases,
        counts=Counts(done=done, running=2),
        agents=5,
        usage=Usage(),
        spent=(),
        unpriced=(),
        caps=(),
        chain_spent=(),
        task_spent=(),
        task_caps=(),
        fallback=FallbackView(limit=1_000_000, chain_used=0, task_used=0, unknown=False),
        budget=BudgetView(total=None, spent=0),
        log=(),
        here=True,
        resumed_from=None,
        resumed_by=None,
        script="script.py",
    )


class Nothing(BaseModel):
    pass


async def test_progress_is_told_on_an_open_call_at_most_every_three_seconds_for_each_run(
    editor: Editor, monkeypatch: pytest.MonkeyPatch
) -> None:
    clock = [100.0]
    monkeypatch.setattr(columbina.apps.acp, "_now", lambda: clock[0])
    over = asyncio.Event()

    async def waits(args: Nothing, run: ToolRun) -> str:
        await over.wait()
        return "over"

    harness = editor.harness
    harness.tools.add(
        harness.ctx, Tool(name="wait", description="Wait.", parameters=Nothing, execute=waits)
    )
    harness.model.add(Reply(calls=(Call(name="wait", call_id="c1"),)), Reply(text="Done."))
    session = await editor.session()
    asked = prompted(editor, session)
    await editor.far.until(lambda: editor.updates("tool_call") != [])

    def tell(
        run_id: str, at: float, *, held: str = session, call: str | None = "c1", done: int = 0
    ) -> None:
        clock[0] = at
        harness.ctx.emit(WORKFLOW_UPDATE, RunUpdate(summary(run_id, held, call, done=done), ()))

    tell("wr-1", 100.0, done=1)
    tell("wr-1", 102.9, done=2)
    tell("wr-2", 102.9)
    tell("wr-1", 103.0, done=3)
    # Nothing is told on a call that is not open, of a run with no call, or elsewhere.
    tell("wr-3", 200.0, call="c9")
    tell("wr-4", 200.0, call=None)
    tell("wr-5", 200.0, held="elsewhere")
    over.set()
    assert (await editor.far.answer(asked))["result"] == {"stopReason": "end_turn"}
    tell("wr-6", 300.0)

    assert in_progress(editor) == [
        ("c1", "check: 1 of 5 agents done, 2 running"),
        ("c1", "check: 0 of 5 agents done, 2 running"),
        ("c1", "check: 3 of 5 agents done, 2 running"),
    ]
    # A run of no phases has no plan, and an editor that said nothing of subagents is told
    # of no agent.
    assert editor.updates("plan") == []
    assert editor.updates("subagent_update") == []


async def test_a_cancel_stops_the_turn_and_with_it_the_workflow(harness: Harness) -> None:
    async with composed(harness) as shop, editing(harness) as editor:
        harness.model.add(Reply(calls=(started("return await agent('look')"),)))
        session = await editor.session()
        asked = prompted(editor, session)
        answered(editor, await question_of(editor), "allow")
        await asyncio.wait_for(shop.runner.delegate.entered.get(), GUARD_SECONDS)
        (live,) = shop.service.live()

        editor.far.say(
            {"jsonrpc": "2.0", "method": "session/cancel", "params": {"sessionId": session}}
        )

        answer = await editor.far.answer(asked)
        assert answer["result"] == {"stopReason": "cancelled"}
        # The prompt is answered once the run has stopped and let go.
        assert shop.service.live() == ()
        record = shop.store.read(shop.store.files(harness.cwd, live.id))
        assert (record.status, record.stop_cause) == ("stopped", "user")


async def test_a_prompt_is_answered_with_how_its_own_turn_ended(editor: Editor) -> None:
    async def notice(info: StepInfo, proceed: Next[StepInfo, StepDecision]) -> StepDecision:
        if info.turn == 2:
            return Reject(reason="the notice is not taken up")
        if info.step == 1:
            # A run that ended while nobody held the conversation tells of it now.
            info.agent.followup("A workflow has ended.", source="workflow")
        return await proceed(info)

    editor.harness.ctx.on(PRE_STEP, notice)
    editor.harness.model.add(Reply(text="Done."))
    session = await editor.session()

    answer = await editor.far.answer(prompted(editor, session))

    assert answer["result"] == {"stopReason": "end_turn"}
    ended = [
        event.data
        for event in editor.agent().session.events
        if isinstance(event.data, TurnEndEvent)
    ]
    assert [end.reason for end in ended] == ["completed", "blocked"]


# The plan of a run, and its agents told as sessions


def phase(
    title: str, *, total: int = 0, done: int = 0, running: int = 0, failed: int = 0, queued: int = 0
) -> PhaseView:
    return PhaseView(title, "", total, done, running, failed, queued)


def entry(title: str, status: str) -> dict[str, str]:
    return {"content": title, "priority": "medium", "status": status}


@pytest.mark.parametrize(
    ("seen", "status"),
    [
        (phase("Find"), "pending"),
        (phase("Find", total=2, queued=2), "pending"),
        (phase("Find", total=2, running=1, queued=1), "in_progress"),
        (phase("Find", total=2, done=1, queued=1), "in_progress"),
        (phase("Find", total=2, failed=1, queued=1), "in_progress"),
        (phase("Find", total=2, done=1, running=1), "in_progress"),
        (phase("Find", total=2, done=1, failed=1), "completed"),
        # An agent that was stopped is counted as none of the others.
        (phase("Find", total=1), "completed"),
    ],
)
def test_a_phase_is_pending_until_an_agent_begins_in_it_and_completed_once_all_have_ended(
    seen: PhaseView, status: str
) -> None:
    assert plan_of([seen, phase("Verify")]) == [entry("Find", status), entry("Verify", "pending")]


def row(key: str, state: AgentState, session_id: str | None, phase: str | None = None) -> AgentRow:
    """Return the row of an agent of a run, as the workflows tell of one."""
    return AgentRow(
        key=key,
        index=0,
        label=f"look at {key}",
        phase=phase,
        state=state,
        model=None,
        session_id=session_id,
        cwd=None,
        worktree=None,
        steps=0,
        calls=0,
        tool=None,
        doing=None,
        queued_at=0,
        started_at=None,
        ended_at=None,
        usage=Usage(),
        spent=(),
        result=None,
        why=None,
    )


def told_agent(
    session_id: str, title: str, description: str, state: str, cancel: bool
) -> dict[str, Any]:
    return {
        "sessionUpdate": "subagent_update",
        "sessionId": session_id,
        "title": title,
        "description": description,
        "state": state,
        "capabilities": {"cancel": cancel},
    }


def last_told(editor: Editor, session_id: str) -> dict[str, Any] | None:
    """Return what the editor was last told of the agent of a run with this session."""
    told = [
        update for update in editor.updates("subagent_update") if update["sessionId"] == session_id
    ]
    return told[-1] if told else None


def kinds(editor: Editor) -> list[str]:
    return [told["update"]["sessionUpdate"] for told in editor.far.told("session/update")]


def cancel(editor: Editor, session_id: str) -> None:
    editor.far.say(
        {"jsonrpc": "2.0", "method": "session/cancel", "params": {"sessionId": session_id}}
    )


async def a_waiting_call(
    editor: Editor, capabilities: object = None
) -> tuple[str, int, asyncio.Event]:
    """Begin a session whose prompt waits on the call c1 until the event is set.

    Returns:
        The session, the id of the prompt, and the event.
    """
    over = asyncio.Event()

    async def waits(args: Nothing, run: ToolRun) -> str:
        await over.wait()
        return "over"

    harness = editor.harness
    harness.tools.add(
        harness.ctx, Tool(name="wait", description="Wait.", parameters=Nothing, execute=waits)
    )
    harness.model.add(Reply(calls=(Call(name="wait", call_id="c1"),)), Reply(text="Done."))
    session = await editor.session(capabilities)
    asked = prompted(editor, session)
    await editor.far.until(lambda: editor.updates("tool_call") != [])
    return session, asked, over


async def test_the_plan_of_a_run_is_told_whole_on_its_call_and_only_when_it_changes(
    editor: Editor, monkeypatch: pytest.MonkeyPatch
) -> None:
    # The clock stands still while the call is open: how the run is getting on is told once,
    # with its first plan.
    clock = [100.0]
    monkeypatch.setattr(columbina.apps.acp, "_now", lambda: clock[0])
    session, asked, over = await a_waiting_call(editor)

    def tell(
        *phases: PhaseView,
        run: str = "wr-1",
        held: str = session,
        call: str = "c1",
        status: RunStatus = "running",
    ) -> None:
        update = RunUpdate(summary(run, held, call, phases=phases, status=status), ())
        editor.harness.ctx.emit(WORKFLOW_UPDATE, update)

    finding = phase("Find", total=1, running=1)
    tell(phase("Find"), phase("Verify"))
    tell(phase("Find"), phase("Verify"))
    tell(phase("Find", total=1, queued=1), phase("Verify"))
    tell(finding, phase("Verify"))
    # Nothing is told on a call that is not open, or elsewhere.
    tell(finding, phase("Verify", total=1), run="wr-2", call="c9")
    tell(finding, phase("Verify", total=1), run="wr-3", held="elsewhere")
    tell(
        phase("Find", total=1, done=1),
        phase("Verify", total=1, running=1),
        phase("Agents", total=1, queued=1),
    )
    over.set()
    assert (await editor.far.answer(asked))["result"] == {"stopReason": "end_turn"}
    # The call may be answered before the run is told to have ended: its plan is still told,
    # to its end, but how it is getting on is not.
    clock[0] = 200.0
    found = phase("Find", total=1, done=1)
    tell(found, phase("Verify", total=1, done=1), phase("Agents", total=1, running=1))
    ended = (found, phase("Verify", total=1, done=1), phase("Agents", total=1, done=1))
    tell(*ended, status="completed")
    # A run that has ended is forgotten.
    tell(phase("Find"))

    assert [update["entries"] for update in editor.updates("plan")] == [
        [entry("Find", "pending"), entry("Verify", "pending")],
        [entry("Find", "in_progress"), entry("Verify", "pending")],
        [entry("Find", "completed"), entry("Verify", "in_progress"), entry("Agents", "pending")],
        [entry("Find", "completed"), entry("Verify", "completed"), entry("Agents", "in_progress")],
        [entry("Find", "completed"), entry("Verify", "completed"), entry("Agents", "completed")],
    ]
    # The plan of an update comes before how the run is getting on.
    assert kinds(editor) == [
        "tool_call",
        "plan",
        "tool_call_update",
        "plan",
        "plan",
        "tool_call_update",
        "agent_message_chunk",
        "plan",
        "plan",
    ]


PHASED = (
    'META = {"name": "check", "description": "Check the work in parts.", "phases": '
    '[{"title": "Find", "detail": "look"}, {"title": "Verify", "detail": "check"}]}\n'
)

_RANK = {"pending": 0, "in_progress": 1, "completed": 2}


async def gone(shop: Workshop) -> None:
    """Wait until the runs of this process have ended and been told to have ended."""
    for run in shop.service.live():
        await asyncio.wait_for(shop.service.wait_cleaned(run.id), GUARD_SECONDS)


def statuses(editor: Editor) -> list[tuple[str, ...]]:
    """Return the statuses of the entries of each plan that the editor was told."""
    return [tuple(one["status"] for one in update["entries"]) for update in editor.updates("plan")]


async def test_the_plan_of_a_workflow_follows_its_phases_until_all_are_completed(
    harness: Harness, monkeypatch: pytest.MonkeyPatch
) -> None:
    # The clock stands still: how the run is getting on is told once, at its beginning.
    monkeypatch.setattr(columbina.apps.acp, "_now", lambda: 100.0)
    body = "found = await agent('find', phase='Find')\nreturn await agent('verify', phase='Verify')"
    async with composed(harness) as shop, editing(harness) as editor:
        harness.model.add(
            Reply(
                calls=(Call(name="workflow", arguments={"script": PHASED + body}, call_id="w1"),)
            ),
            Reply(text="Done."),
        )
        session = await editor.session()
        asked = prompted(editor, session)
        answered(editor, await question_of(editor), "allow")
        delegate = shop.runner.delegate

        find = await asyncio.wait_for(delegate.entered.get(), GUARD_SECONDS)
        await editor.far.until(
            lambda: statuses(editor)[-1:] == [("in_progress", "pending")], GUARD_SECONDS
        )
        delegate.release(find.key)
        verify = await asyncio.wait_for(delegate.entered.get(), GUARD_SECONDS)
        await editor.far.until(
            lambda: statuses(editor)[-1:] == [("completed", "in_progress")], GUARD_SECONDS
        )
        delegate.release(verify.key)

        assert (await editor.far.answer(asked))["result"] == {"stopReason": "end_turn"}
        await gone(shop)

    told = statuses(editor)
    assert (told[0], told[-1]) == (("pending", "pending"), ("completed", "completed"))
    # Each plan is told whole, in the order of the phases, and only when it changed; no
    # phase ever goes back.
    for update in editor.updates("plan"):
        assert [(one["content"], one["priority"]) for one in update["entries"]] == [
            ("Find", "medium"),
            ("Verify", "medium"),
        ]
    for before, after in itertools.pairwise(told):
        assert before != after
        assert all(_RANK[was] <= _RANK[now] for was, now in zip(before, after, strict=True))
    assert editor.updates("tool_call_update")[-1]["status"] == "completed"
    assert editor.updates("subagent_update") == []


async def test_the_agents_of_a_run_are_told_as_sessions_each_time_that_what_is_told_changes(
    editor: Editor, monkeypatch: pytest.MonkeyPatch
) -> None:
    monkeypatch.setattr(columbina.apps.acp, "_now", lambda: 100.0)
    session, asked, over = await a_waiting_call(editor, {"subagents": {}})
    rows = (
        row("a", "queued", None),
        row("b", "queued", "s-b", "Find"),
        row("c", "running", "s-c"),
        row("d", "done", "s-d", "Find"),
    )

    phases = (phase("Find", total=3, queued=1, running=1, done=1),)

    def tell(status: RunStatus, call: str = "c1", run: str = "wr-1") -> None:
        update = RunUpdate(summary(run, session, call, status=status, phases=phases), rows)
        editor.harness.ctx.emit(WORKFLOW_UPDATE, update)

    tell("running")
    tell("running")
    # A run that stops skips no agent any more.
    tell("stopping")
    tell("running", "c9", "wr-2")
    over.set()
    assert (await editor.far.answer(asked))["result"] == {"stopReason": "end_turn"}

    assert editor.updates("subagent_update") == [
        told_agent("s-b", "look at b", "Find", "idle", True),
        told_agent("s-c", "look at c", "Agents", "running", True),
        told_agent("s-d", "look at d", "Find", "idle", False),
        told_agent("s-b", "look at b", "Find", "idle", False),
        told_agent("s-c", "look at c", "Agents", "running", False),
    ]
    # They are told in the session of the run: the plan first, then the agents, then how
    # the run is getting on.
    assert {told["sessionId"] for told in editor.far.told("session/update")} == {session}
    assert kinds(editor)[:6] == [
        "tool_call",
        "plan",
        "subagent_update",
        "subagent_update",
        "subagent_update",
        "tool_call_update",
    ]
    # Where no workflows are loaded, a cancel of a told agent skips nothing and stops nothing.
    cancel(editor, "s-c")
    await editor.far.refusal("session/load", {})
    assert editor.agent().at_rest


async def test_an_editor_that_takes_subagents_is_told_of_each_agent_and_a_cancel_skips_that_one(
    harness: Harness, caplog: pytest.LogCaptureFixture
) -> None:
    body = (
        "return await parallel([agent('one', label='one', phase='Find'), "
        "agent('two', label='two')])"
    )
    async with composed(harness, concurrent=2) as shop, editing(harness) as editor:
        harness.model.add(Reply(calls=(started(body),)), Reply(text="Done."))
        session = await editor.session({"subagents": True})
        asked = prompted(editor, session)
        answered(editor, await question_of(editor), "allow")
        delegate = shop.runner.delegate
        orders: dict[str, AgentOrder] = {}
        for _ in range(2):
            order = await asyncio.wait_for(delegate.entered.get(), GUARD_SECONDS)
            orders[order.prompt] = order
        one, two = (f"child-{orders[prompt].index}" for prompt in ("one", "two"))
        running_two = told_agent(two, "two", "Agents", "running", True)
        await editor.far.until(
            lambda: (
                last_told(editor, one) == told_agent(one, "one", "Find", "running", True)
                and last_told(editor, two) == running_two
            ),
            GUARD_SECONDS,
        )
        (live,) = shop.service.live()

        cancel(editor, one)

        await editor.far.until(
            lambda: last_told(editor, one) == told_agent(one, "one", "Find", "idle", False),
            GUARD_SECONDS,
        )
        # The run goes on, and so does its other agent; the prompt is not cancelled.
        assert live.status == "running"
        assert last_told(editor, two) == running_two
        assert editor.far.answers(asked) == []
        # An agent that was skipped is not skipped again.
        with caplog.at_level(logging.DEBUG, LOGGER):
            cancel(editor, one)
            await editor.far.refusal("session/load", {})
        assert f"the agent {orders['one'].key} of the run {live.id} cannot be skipped" in (
            caplog.text
        )

        delegate.release(orders["two"].key)

        assert (await editor.far.answer(asked))["result"] == {"stopReason": "end_turn"}
        await gone(shop)
        # The agent keeps the session that the editor was told of, though the fake runner
        # gives another in its result.
        assert last_told(editor, two) == told_agent(two, "two", "Agents", "idle", False)
        record = shop.store.read(shop.store.files(harness.cwd, live.id))
        assert record.status == "completed"
        assert {agent.label: agent.state for agent in record.agents} == {
            "one": "skipped",
            "two": "done",
        }
        # A run that has ended is forgotten: a cancel of one of its agents asks nothing of it.
        caplog.clear()
        with caplog.at_level(logging.DEBUG, LOGGER):
            cancel(editor, two)
            await editor.far.refusal("session/load", {})
        assert "cannot be skipped" not in caplog.text


@pytest.mark.parametrize(
    "capabilities", [None, {}, {"subagents": False}, {"subagents": None}, ["subagents"]]
)
async def test_an_editor_that_does_not_take_subagents_is_told_of_no_agent_and_skips_none(
    harness: Harness, capabilities: object
) -> None:
    async with composed(harness) as shop, editing(harness) as editor:
        harness.model.add(
            Reply(calls=(started("return await agent('one', label='one')"),)), Reply(text="Done.")
        )
        session = await editor.session(capabilities)
        asked = prompted(editor, session)
        answered(editor, await question_of(editor), "allow")
        order = await asyncio.wait_for(shop.runner.delegate.entered.get(), GUARD_SECONDS)
        # Once the plan says that the agent runs, it has a session.
        await editor.far.until(lambda: statuses(editor)[-1:] == [("in_progress",)], GUARD_SECONDS)
        (live,) = shop.service.live()

        cancel(editor, f"child-{order.index}")
        await editor.far.refusal("session/load", {})

        assert [agent.state for agent in live.rows()] == ["running"]
        shop.runner.delegate.release(order.key)
        assert (await editor.far.answer(asked))["result"] == {"stopReason": "end_turn"}
        record = shop.store.read(shop.store.files(harness.cwd, live.id))
        assert [agent.state for agent in record.agents] == ["done"]
        assert editor.updates("subagent_update") == []


class Recorded(Far):
    """The far end of a wire that keeps every line that it was sent, as it was sent."""

    def __init__(self) -> None:
        super().__init__()
        self.sent: list[str] = []

    def send(self, line: str) -> None:
        self.sent.append(line)
        super().send(line)


def as_always(session: str, cwd: Path) -> list[str]:
    """Return the lines of a greeting, a session and a prompt of one call, as they always were."""
    place = json.dumps(str(cwd / "a.txt"), ensure_ascii=False)
    version = json.dumps(columbina.__version__, ensure_ascii=False)
    update = (
        '{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"'
        + session
        + '","update":'
    )
    return [
        '{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":1,"agentCapabilities":'
        '{"loadSession":false,"promptCapabilities":{"image":false,"audio":false,'
        '"embeddedContext":true},"mcpCapabilities":{"http":false,"sse":false}},'
        '"authMethods":[],"agentInfo":{"name":"columbina","title":"Columbina","version":'
        + version
        + "}}}",
        '{"jsonrpc":"2.0","id":2,"result":{"sessionId":"' + session + '"}}',
        update
        + '{"sessionUpdate":"tool_call","toolCallId":"c1","title":"peek: a.txt","kind":"read",'
        '"status":"pending","rawInput":{"path":"a.txt"},"locations":[{"path":' + place + "}]}}}",
        update + '{"sessionUpdate":"tool_call_update","toolCallId":"c1","status":"completed",'
        '"content":[{"type":"content","content":{"type":"text","text":"what a.txt holds"}}]}}}',
        update
        + '{"sessionUpdate":"agent_thought_chunk","content":{"type":"text","text":"Think."}}}}',
        update
        + '{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"Done."}}}}',
        '{"jsonrpc":"2.0","id":3,"result":{"stopReason":"end_turn"}}',
    ]


@pytest.mark.parametrize(
    ("capabilities", "workflows"),
    [
        (None, False),
        ({}, False),
        ({"subagents": True}, False),
        ({"subagents": True}, True),
        (None, True),
    ],
)
async def test_a_conversation_that_runs_no_workflow_is_told_byte_for_byte_as_before(
    harness: Harness, capabilities: object, workflows: bool
) -> None:
    far = Recorded()
    async with contextlib.AsyncExitStack() as stack:
        if workflows:
            await stack.enter_async_context(composed(harness))
        editor = await stack.enter_async_context(editing(harness, far))
        peek_tool(harness)
        harness.model.add(
            Reply(calls=(Call(name="peek", arguments={"path": "a.txt"}, call_id="c1"),)),
            Reply(reasoning="Think.", text="Done."),
        )
        session = await editor.session(capabilities)

        await editor.far.answer(prompted(editor, session))

        assert far.sent == as_always(session, harness.cwd)
