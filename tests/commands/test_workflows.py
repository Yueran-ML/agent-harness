"""The command /workflows, through the commands, as the person at a terminal gives it.

Most tests hold the runs in a typed stand-in of the service, to show every
state and every form of the command; the last ones run the real service.

Bounds of this file, guessed and not measured:

| bound | value | why |
|-------|-------|-----|
| WAIT  | 10 s  | a guard against a test that hangs, never a promise of how long anything takes |
"""

import asyncio
from dataclasses import replace
from datetime import datetime

import pytest

import clavilux.commands
from apps.cli.workflow_support import INLINE, RUN_ID, FrontendWorkflows, row, served, summary
from clavilux.commands import COMMANDS, Commands
from clavilux.commands import workflows as workflow_commands
from clavilux.kernel import FiberState
from clavilux.llm import UserMessage
from clavilux.llm.adapters.scripted import Reply
from clavilux.prices import Money
from clavilux.session import UserMessageEvent
from clavilux.workflows.script import ScriptInvalid
from clavilux.workflows.script.errors import NOWHERE, Problem
from clavilux.workflows.service import WORKFLOWS, StartRequest
from clavilux.workflows.types import RunError
from clavilux.workflows.views import HeldView, PhaseView
from support.loop import Harness, user
from support.terminal import until
from support.workflows import script

WAIT = 10


async def loaded(harness: Harness, service: FrontendWorkflows | None = None) -> Commands:
    await harness.ctx.plugin(clavilux.commands)
    fiber = await harness.ctx.plugin(workflow_commands)
    assert fiber.state is FiberState.ACTIVE
    assert fiber.missing == ()
    if service is not None:
        harness.ctx.provide(WORKFLOWS, service)
    return harness.ctx.use(COMMANDS)


async def test_the_command_loads_without_workflows_and_explains_that_they_are_disabled(
    harness: Harness,
) -> None:
    commands = await loaded(harness)
    agent = await harness.agent()
    assert workflow_commands.inject == (COMMANDS,)
    assert await commands.run(agent, "/workflows") == "Workflows are disabled."
    service = FrontendWorkflows()
    harness.ctx.provide(WORKFLOWS, service)
    assert await commands.run(agent, "/workflows") == "No workflows in this workspace."
    assert "workflows" in await commands.run(agent, "/help")
    assert harness.model.requests == []


@pytest.mark.parametrize("command", ["/workflows", "/workflows list"])
async def test_the_list_shows_the_newest_twenty_without_superseded_runs(
    harness: Harness,
    command: str,
) -> None:
    runs = [
        replace(summary(f"wr-20261202T010000-{number:08x}"), started_at=number * 1000)
        for number in range(25)
    ]
    runs.append(replace(summary("wr-20261202T010000-ffffffff"), resumed_by=RUN_ID))
    service = FrontendWorkflows(runs)
    commands = await loaded(harness, service)
    agent = await harness.agent()
    lines = (await commands.run(agent, command)).splitlines()
    assert len(lines) == 20
    assert lines[0].startswith(runs[24].run_id)
    assert lines[-1].startswith(runs[5].run_id)
    assert all("ffffffff" not in line for line in lines)
    assert service.calls == [("list", agent.cwd, False)]


async def test_show_reports_held_reason_phases_and_two_hundred_rows(harness: Harness) -> None:
    shown = replace(
        summary(),
        held=HeldView("spend", None, "At the cap.", None, None),
        detail="Waiting for the user.",
        spent=(Money(currency="USD", amount=3.5),),
        phases=(
            PhaseView("Read", "Read each file.", 201, 12, 4, 2, 183),
            PhaseView("Review", "", 0, 0, 0, 0, 0),
        ),
    )
    service = FrontendWorkflows((shown,))
    service.agents = tuple(row(str(number), f"worker {number}") for number in range(201))
    service.agents = (
        replace(service.agents[0], model=None, tool=None, why="limited"),
        *service.agents[1:],
    )
    commands = await loaded(harness, service)
    text = await commands.run(await harness.agent(), "/workflows show abc")
    started = datetime.fromtimestamp(1).strftime("%Y-%m-%d %H:%M")
    assert text.startswith(
        f"{RUN_ID}  review  running  12/40  held: spend  $3.50  started {started}\n"
        "Held: At the cap.\n"
    )
    assert (
        "Waiting for the user.\n"
        "Read: 12/201 done, 4 running, 2 failed, 183 queued\n  Read each file." in text
    )
    assert "running  worker 0  —  3  —  limited" in text
    assert "running  worker 199  model  3  read  —" in text
    assert "worker 200" not in text
    assert text.endswith("… 1 more")


async def test_show_of_a_run_with_no_rows_does_not_invent_a_phase(harness: Harness) -> None:
    service = FrontendWorkflows((summary(),))
    service.agents = ()
    commands = await loaded(harness, service)
    lines = (await commands.run(await harness.agent(), "/workflows show abc")).splitlines()
    assert len(lines) == 2
    assert lines[1] == "key  state  label  model  steps  tool  why"


@pytest.mark.parametrize("size", [0, 2, 100, 101])
async def test_log_returns_the_last_hundred_lines(harness: Harness, size: int) -> None:
    service = FrontendWorkflows((summary(),))
    service.logs = tuple(f"line {number}" for number in range(size))
    commands = await loaded(harness, service)
    result = await commands.run(await harness.agent(), "/workflows log abcdef01")
    assert result == ("\n".join(service.logs[-100:]) or "No log lines for this workflow.")


@pytest.mark.parametrize("prefix", [RUN_ID, RUN_ID[:20], "abcdef01", "abc"])
@pytest.mark.parametrize("verb", ["stop", "pause", "continue"])
async def test_controls_resolve_full_ids_and_unique_prefixes(
    harness: Harness,
    prefix: str,
    verb: str,
) -> None:
    service = FrontendWorkflows((summary(),))
    commands = await loaded(harness, service)
    result = await commands.run(await harness.agent(), f"/workflows {verb} {prefix}")
    assert RUN_ID in result
    assert service.calls[-1] == ((verb, RUN_ID, None) if verb == "continue" else (verb, RUN_ID))


@pytest.mark.parametrize(
    ("text", "currency", "amount"),
    [
        ("$40", "USD", 40),
        ("¥50", "CNY", 50),
        ("40 USD", "USD", 40),
        ("￥0", "CNY", 0),
        ("€2.5", "EUR", 2.5),
        ("3元", "CNY", 3),
    ],
)
async def test_only_an_explicit_continue_cap_changes_the_limit(
    harness: Harness,
    text: str,
    currency: str,
    amount: float,
) -> None:
    service = FrontendWorkflows((summary(),))
    commands = await loaded(harness, service)
    assert (
        await commands.run(await harness.agent(), f"/workflows continue abc {text}")
        == f"Continued workflow {RUN_ID}."
    )
    assert service.calls[-1] == ("continue", RUN_ID, {currency: amount})


@pytest.mark.parametrize(
    "text", ["+$40", "-4 USD", "40", "$3 trailing", "$1 $2", "NaN", "$" + "9" * 400]
)
async def test_invalid_caps_fail_before_any_control_or_listing(harness: Harness, text: str) -> None:
    service = FrontendWorkflows((summary(),))
    commands = await loaded(harness, service)
    result = await commands.run(await harness.agent(), f"/workflows continue abc {text}")
    assert result.startswith("CAP must")
    assert service.calls == []


async def test_a_script_that_can_no_longer_run_is_said_with_its_problems(
    harness: Harness,
) -> None:
    service = FrontendWorkflows((replace(summary(), status="failed"),))
    service.refused = ScriptInvalid([Problem(NOWHERE, "the script is not Python")])
    commands = await loaded(harness, service)
    assert await commands.run(await harness.agent(), "/workflows resume abc") == (
        "The script of the workflow cannot run:\n- line 0, column 0: the script is not Python"
    )


async def test_resume_marks_the_command_as_an_explicit_user_request(harness: Harness) -> None:
    service = FrontendWorkflows((replace(summary(), status="stopped"),))
    commands = await loaded(harness, service)
    agent = await harness.agent()
    result = await commands.run(agent, "/workflows resume abc")
    assert result == f"Workflow {RUN_ID} resumed as wr-20261202T020000-12345678."
    assert service.calls[-1] == ("resume", agent.cwd, RUN_ID, agent, True, False)
    assert harness.model.requests == []


async def test_resume_with_all_reuses_every_finished_call_that_comes_again(
    harness: Harness,
) -> None:
    service = FrontendWorkflows((replace(summary(), status="stopped"),))
    commands = await loaded(harness, service)
    agent = await harness.agent()
    result = await commands.run(agent, "/workflows resume abc --all")
    assert result == f"Workflow {RUN_ID} resumed as wr-20261202T020000-12345678."
    assert service.calls[-1] == ("resume", agent.cwd, RUN_ID, agent, True, True)


@pytest.mark.parametrize("named", ["key", "worker"])
async def test_steer_and_reprompt_name_an_agent_and_keep_every_word_after_it(
    harness: Harness, named: str
) -> None:
    service = FrontendWorkflows((summary(),))
    service.agents = (row("key", "worker"),)
    commands = await loaded(harness, service)
    agent = await harness.agent()
    told = await commands.run(agent, f"/workflows steer abc {named}  look at  the tests")
    assert told == f"Told {named} in workflow {RUN_ID}."
    assert service.calls[-1] == ("steer", RUN_ID, "key", "look at  the tests")
    given = await commands.run(agent, f"/workflows reprompt abc {named} Review only the docs.")
    assert given == f"Gave {named} in workflow {RUN_ID} another prompt."
    assert service.calls[-1] == ("reprompt", RUN_ID, "key", "Review only the docs.")
    assert harness.model.requests == []


@pytest.mark.parametrize("named", ["key", "worker two"])
async def test_skip_resolves_an_exact_key_or_unique_label(harness: Harness, named: str) -> None:
    service = FrontendWorkflows((summary(),))
    service.agents = (row("key", "worker two"),)
    commands = await loaded(harness, service)
    assert (
        await commands.run(await harness.agent(), f"/workflows skip abc {named}")
        == f"Skipping {named} in workflow {RUN_ID}."
    )
    assert service.calls[-1] == ("skip", RUN_ID, "key")


@pytest.mark.parametrize(("named", "message"), [("missing", "No agent"), ("worker", "ambiguous")])
async def test_skip_refuses_unknown_or_ambiguous_labels(
    harness: Harness, named: str, message: str
) -> None:
    service = FrontendWorkflows((summary(),))
    service.agents = (row("first"), row("second"))
    commands = await loaded(harness, service)
    assert message in await commands.run(await harness.agent(), f"/workflows skip abc {named}")
    assert service.calls[-1][0] == "detail"


async def test_an_exact_key_wins_over_an_agent_whose_label_matches_it(harness: Harness) -> None:
    service = FrontendWorkflows((summary(),))
    service.agents = (row("first", "key"), row("key"))
    commands = await loaded(harness, service)
    await commands.run(await harness.agent(), "/workflows skip abc key")
    assert service.calls[-1] == ("skip", RUN_ID, "key")


@pytest.mark.parametrize(("prefix", "message"), [("missing", "No workflow"), ("abc", "ambiguous")])
async def test_an_unknown_or_ambiguous_id_never_controls_a_run(
    harness: Harness, prefix: str, message: str
) -> None:
    service = FrontendWorkflows((summary(), summary("wr-20261202T020000-abcdef01")))
    commands = await loaded(harness, service)
    assert message in await commands.run(await harness.agent(), f"/workflows stop {prefix}")
    assert len(service.calls) == 1


async def test_a_full_id_still_identifies_a_run_when_its_short_id_is_ambiguous(
    harness: Harness,
) -> None:
    service = FrontendWorkflows((summary(), summary("wr-20261202T020000-abcdef01")))
    commands = await loaded(harness, service)
    await commands.run(await harness.agent(), f"/workflows stop {RUN_ID}")
    assert service.calls[-1] == ("stop", RUN_ID)


async def test_service_errors_are_shown_in_their_own_words(harness: Harness) -> None:
    service = FrontendWorkflows()
    service.error = RunError("RUN_ELSEWHERE", "The workflow is held by another process.")
    commands = await loaded(harness, service)
    assert (
        await commands.run(await harness.agent(), "/workflows list")
        == "The workflow is held by another process."
    )


@pytest.mark.parametrize(
    "rest",
    [
        "unknown",
        "list extra",
        "show",
        "stop abc extra",
        "resume abc changed",
        "resume abc --all again",
        "steer abc",
        "steer abc key",
        "reprompt abc key",
        "skip abc",
        "pause",
        "saved extra",
        "save",
        "save abc",
        "save abc kept --everywhere",
        "save abc kept --home --home",
        "save abc kept extra",
    ],
)
async def test_other_forms_get_usage_without_touching_the_service(
    harness: Harness, rest: str
) -> None:
    service = FrontendWorkflows()
    commands = await loaded(harness, service)
    assert (await commands.run(await harness.agent(), f"/workflows {rest}")).startswith(
        "Usage: /workflows"
    )
    assert service.calls == []


async def test_the_commands_control_a_real_run_and_only_raise_its_cap(harness: Harness) -> None:
    real = await served(harness)
    service, runner = real.service, real.runner.delegate
    commands = await loaded(harness)
    harness.ctx.provide(WORKFLOWS, service)
    # The answer of the conversation to the notice of the run, once the run has ended.
    agent = await harness.agent(Reply(text="Noted."))
    agent.session.append(UserMessageEvent(message=user("Review this project.")))
    service.adopted(agent)
    try:
        run = await service.start(
            agent,
            StartRequest(
                script(
                    'META = {"name": "pair", "description": "Two readers."}\n'
                    "log('begun')\n"
                    "return await parallel([\n"
                    "    agent('first', label='reader one'),\n"
                    "    agent('second', label='reader two'),\n"
                    "])"
                ),
                INLINE,
                None,
            ),
        )
        orders = [await asyncio.wait_for(runner.entered.get(), WAIT) for _ in range(2)]
        await until(lambda: [row.state for row in run.rows()] == ["running", "running"])
        short = run.id[-8:]
        listed = await commands.run(agent, "/workflows")
        assert listed.startswith(f"{run.id}  pair  running  0/2  ")
        shown = await commands.run(agent, f"/workflows show {short[:5]}")
        assert "running  reader one  fake  0  " in shown
        assert await commands.run(agent, f"/workflows pause {short}") == (
            f"Paused workflow {run.id}."
        )
        # A cap below the one in force is refused in the words of the run.
        assert await commands.run(agent, f"/workflows continue {short} $1") == (
            "continuing a run must raise a spending ceiling"
        )
        assert await commands.run(agent, f"/workflows continue {short} $40") == (
            f"Continued workflow {run.id}."
        )
        assert run.record.caps == {"USD": 40.0}
        assert await commands.run(agent, f"/workflows skip {short} reader two") == (
            f"Skipping reader two in workflow {run.id}."
        )
        runner.release(next(order.key for order in orders if order.prompt == "first"))
        await asyncio.wait_for(service.wait_cleaned(run.id), WAIT)
        assert "begun" in await commands.run(agent, f"/workflows log {run.id}")
        assert await commands.run(agent, f"/workflows stop {short}") == (
            f"There is no live workflow {run.id} in this process."
        )
        # The run ended by itself, so its notice opened one turn of the conversation; none of
        # the commands asked the model anything.
        await asyncio.wait_for(agent.when_idle(), WAIT)
        (request,) = harness.model.requests
        notice = request.messages[-1]
        assert isinstance(notice, UserMessage)
        told = "".join(block.text for block in notice.content)
        assert told.endswith("</workflow-output>")
        assert run.id in told
    finally:
        await service.close()


async def test_the_user_saves_a_run_as_a_workflow_and_lists_the_saved_ones(
    harness: Harness,
) -> None:
    real = await served(harness)
    service = real.service
    commands = await loaded(harness)
    harness.ctx.provide(WORKFLOWS, service)
    agent = await harness.agent()
    agent.session.append(UserMessageEvent(message=user("Review this project.")))
    service.adopted(agent)
    try:
        listed = (await commands.run(agent, "/workflows saved")).splitlines()
        assert listed[0].startswith("builtin:judge  builtin  Have several agents attempt a task")
        assert len(listed) == 4
        run = await service.start(agent, StartRequest(script("return 1"), INLINE, None))
        await asyncio.wait_for(service.wait_cleaned(run.id), WAIT)
        short = run.id[-8:]
        path = harness.cwd.resolve() / ".clavilux" / "workflows" / "review.md"

        assert await commands.run(agent, f"/workflows save {short} review") == (
            f"Saved workflow {run.id} as review at {path}."
            " Project workflows inherit the parent model. "
            "Save with --home to preserve model choices."
        )

        listed = (await commands.run(agent, "/workflows saved")).splitlines()
        assert "review  project  Run a deterministic test." in listed
        assert "builtin:review  builtin  passed over for one of the same name" in listed
        taken = await commands.run(agent, f"/workflows save {short} review")
        assert taken.startswith("A saved workflow review is there already")
        assert await commands.run(agent, f"/workflows save {short} review --replace") == (
            f"Saved workflow {run.id} as review at {path}."
            " Project workflows inherit the parent model. "
            "Save with --home to preserve model choices."
        )
        assert await commands.run(agent, f"/workflows save {short} mine --home") == (
            "This program has no directory for workflows of the user."
        )
        assert await commands.run(agent, "/workflows save nothing kept") == (
            "No workflow matches 'nothing'."
        )
    finally:
        await service.close()
