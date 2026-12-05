"""Models of other services: adapters made when a workflow names them, and who may be asked."""

from __future__ import annotations

import asyncio
import json
import logging
from collections.abc import AsyncIterator, Callable
from dataclasses import replace
from functools import partial
from pathlib import Path
from typing import Any

import httpx
import pytest
from pydantic import JsonValue

import columbina.llm.others
import columbina.llm.throttle
from columbina.agent import REQUEST, RequestDraft
from columbina.kernel import Context, Next
from columbina.llm import LLM, CallConfig, LlmRequest, TextBlock, UserMessage
from columbina.llm.adapters.anthropic_messages import AnthropicMessages
from columbina.llm.adapters.openai_chat import OpenAIChat
from columbina.llm.adapters.openai_responses import OpenAIResponses
from columbina.llm.adapters.scripted import Call, Reply, Scripted
from columbina.llm.credentials import keep, origin_of
from columbina.llm.others import OTHERS, Others, known_services, named
from columbina.llm.services import PRESETS, preset
from columbina.llm.throttle import THROTTLE, ServiceState
from columbina.prices import SPENDING, Price, Prices, Spending, SpentElsewhereEvent
from columbina.session import ToolResultEvent
from columbina.workflows import RunError, Workflows
from columbina.workflows.agents import refused_service
from columbina.workflows.config import Config
from columbina.workflows.events import WorkflowStartedEvent
from columbina.workflows.journal import read_journal
from columbina.workflows.notices import SERVICE_DENIED
from columbina.workflows.records import RunFiles, RunRecord, RunStore
from columbina.workflows.types import RunHandle
from support.loop import Harness, idle
from workflows import test_run
from workflows.test_agents import AnthropicScripted
from workflows.test_agents import bench as runner_bench
from workflows.test_plugin import SECURITY, loaded, plugins
from workflows.test_primitives import Answers
from workflows.test_run import Factory
from workflows.test_tool import bench as tool_bench
from workflows.test_tool import data_of

# A stand-in for a key: it is never sent anywhere but to the fake services below, and no
# assertion repeats it, whether it holds or not.
KEY = "sk-other-service-test-0123456789"
TEXT = "from the other service"
HELLO = (UserMessage(content=(TextBlock(text="hello"),)),)
HEAD = 'META = {"name": "other", "description": "Ask another service."}\n'
STATIC = HEAD + 'return await agent("Say hello", model="moonshot/kimi-test", label="other")\n'
COMPUTED = STATIC.replace('"moonshot/kimi-test"', '"moon" + "shot/kimi-test"')


@pytest.fixture(autouse=True)
def no_keys_or_addresses_of_the_process(monkeypatch: pytest.MonkeyPatch) -> None:
    """Take every variable of a key or of an address of a known service out of the process."""
    for service in PRESETS:
        for variable in (service.key_env, service.base_url_env):
            if variable is not None:
                monkeypatch.delenv(variable, raising=False)


def stored_key(path: Path, service: str = "moonshot", place: str | None = None) -> Path:
    known = preset(service)
    assert known is not None
    keep(path, service, KEY, place or origin_of(known.base_url))
    return path


def chat_reply(text: str = TEXT) -> httpx.Response:
    """A streamed Chat Completions reply, with what it used."""
    events: list[dict[str, Any] | str] = [
        {"choices": [{"index": 0, "delta": {"role": "assistant", "content": text}}]},
        {"choices": [{"index": 0, "delta": {}, "finish_reason": "stop"}]},
        {"choices": [], "usage": {"prompt_tokens": 20, "completion_tokens": 5}},
        "[DONE]",
    ]
    lines = [event if isinstance(event, str) else json.dumps(event) for event in events]
    body = "".join(f"data: {line}\n\n" for line in lines).encode()
    return httpx.Response(200, headers={"content-type": "text/event-stream"}, content=body)


class Service:
    """Stands in for every other service: keeps the requests, and answers each one."""

    def __init__(self, during: Callable[[], None] | None = None) -> None:
        self.requests: list[httpx.Request] = []
        self.during = during

    def __call__(self, request: httpx.Request) -> httpx.Response:
        self.requests.append(request)
        if self.during is not None:
            self.during()
        if request.url.path.endswith("/chat/completions"):
            return chat_reply()
        return httpx.Response(400, json={"error": {"message": "not served here"}})

    def keyed(self) -> bool:
        """Whether every request carried the key, told without showing it."""
        return bool(self.requests) and all(
            request.headers.get("authorization") == f"Bearer {KEY}"
            or request.headers.get("x-api-key") == KEY
            for request in self.requests
        )


def others_of(
    harness: Harness,
    keys: Path,
    *,
    env: dict[str, str] | None = None,
    service: Service | None = None,
) -> tuple[Others, Service]:
    fake = service or Service()
    made = Others(
        harness.ctx,
        harness.ctx.use(LLM),
        keys,
        env={} if env is None else env,
        transport=httpx.MockTransport(fake),
    )
    harness.ctx.provide(OTHERS, made)
    return made, fake


@pytest.fixture
async def factory(ctx: Context, tmp_path: Path) -> AsyncIterator[Factory]:
    made = Factory(ctx, tmp_path)
    yield made
    await made.dispose()


def leaked(text: str) -> bool:
    """Whether a text holds the key: asserted on its own, so that no failure shows either."""
    return KEY in text


# What a name says


@pytest.mark.parametrize(
    ("model", "said"),
    [
        ("kimi", (None, "kimi")),
        ("moonshot/kimi", ("moonshot", "kimi")),
        ("openrouter/anthropic/claude", ("openrouter", "anthropic/claude")),
        # A first part that is no service is part of the name of a model of the service in use.
        ("meta-llama/llama-3", (None, "meta-llama/llama-3")),
        ("Moonshot/kimi", (None, "Moonshot/kimi")),
    ],
)
def test_a_name_says_its_service_before_the_first_slash_where_that_is_a_known_one(
    model: str, said: tuple[str | None, str]
) -> None:
    assert named(model, frozenset({"moonshot", "openrouter"})) == said


def test_the_known_services_are_those_known_by_name_with_an_adapter_or_allowed(
    harness: Harness,
) -> None:
    known = known_services(harness.ctx, ("mine",))

    assert {service.name for service in PRESETS} < known
    assert {"scripted", "mine"} < known
    assert "meta-llama" not in known
    assert known_services(Context()) == frozenset(service.name for service in PRESETS)


# Which services can be asked, and their adapters


async def test_a_stored_key_makes_the_adapter_when_the_service_is_first_named(
    harness: Harness, tmp_path: Path, caplog: pytest.LogCaptureFixture
) -> None:
    caplog.set_level(logging.INFO, logger="columbina.llm.others")
    others, fake = others_of(harness, stored_key(tmp_path / "credentials.json"))
    llm = harness.ctx.use(LLM)

    usable = await others.usable()
    assert usable[0] == "scripted"
    assert {"moonshot", "ollama", "lmstudio"} <= set(usable)
    assert "openai" not in usable
    # Listing what can be asked makes no adapter.
    assert "moonshot" not in llm.adapters

    assert await others.adapter("moonshot")
    made = llm.adapters.get("moonshot")
    assert isinstance(made, OpenAIChat)
    assert await others.adapter("moonshot")
    assert llm.adapters.get("moonshot") is made
    assert fake.requests == []

    call = llm.call(
        LlmRequest(config=CallConfig(provider="moonshot", model="kimi"), messages=HELLO)
    )
    async for _ in call:
        pass
    (request,) = fake.requests
    assert (request.url.host, request.url.path) == ("api.moonshot.cn", "/v1/chat/completions")
    carried = fake.keyed()
    assert carried
    assert "its adapter is made" in caplog.text
    in_the_log = leaked(caplog.text)
    assert not in_the_log


async def test_without_a_key_or_a_known_name_nothing_is_made(
    harness: Harness, tmp_path: Path
) -> None:
    others, fake = others_of(harness, tmp_path / "credentials.json")
    llm = harness.ctx.use(LLM)

    assert not await others.adapter("moonshot")
    assert not await others.adapter("nowhere")
    assert "moonshot" not in await others.usable()
    assert "moonshot" not in llm.adapters
    assert "nowhere" not in llm.adapters
    assert fake.requests == []


@pytest.mark.parametrize(("value", "usable"), [(KEY, True), ("  \n", False)])
async def test_a_key_in_the_variable_of_the_service_counts(
    harness: Harness, tmp_path: Path, value: str, usable: bool
) -> None:
    others, _ = others_of(harness, tmp_path / "credentials.json", env={"MOONSHOT_API_KEY": value})
    assert ("moonshot" in await others.usable()) is usable


@pytest.mark.parametrize(
    ("service", "place", "env", "usable"),
    [
        ("moonshot", "https://elsewhere.test", {}, False),
        ("anthropic", "https://api.anthropic.com", {}, True),
        (
            "anthropic",
            "https://api.anthropic.com",
            {"ANTHROPIC_BASE_URL": "https://proxy.test"},
            False,
        ),
        ("anthropic", "https://proxy.test", {"ANTHROPIC_BASE_URL": "https://proxy.test/v"}, True),
    ],
)
async def test_a_stored_key_counts_only_for_the_place_that_the_service_is_asked_at(
    harness: Harness,
    tmp_path: Path,
    service: str,
    place: str,
    env: dict[str, str],
    usable: bool,
) -> None:
    keys = stored_key(tmp_path / "credentials.json", service, place)
    others, _ = others_of(harness, keys, env=env)
    assert (service in await others.usable()) is usable
    assert await others.adapter(service) is usable


async def test_an_adapter_that_is_registered_already_is_the_one_used(
    harness: Harness, tmp_path: Path
) -> None:
    own = Scripted()
    llm = harness.ctx.use(LLM)
    llm.adapters.add(harness.ctx, "moonshot", own)
    others, _ = others_of(harness, tmp_path / "credentials.json")

    assert await others.adapter("moonshot")
    assert llm.adapters.get("moonshot") is own
    assert "moonshot" in await others.usable()


@pytest.mark.parametrize(
    ("service", "kind"),
    [("deepseek", OpenAIChat), ("openai", OpenAIResponses), ("anthropic", AnthropicMessages)],
)
async def test_each_service_gets_the_adapter_of_what_it_speaks(
    harness: Harness, tmp_path: Path, service: str, kind: type[object]
) -> None:
    others, _ = others_of(harness, stored_key(tmp_path / "credentials.json", service))
    assert await others.adapter(service)
    assert isinstance(harness.ctx.use(LLM).adapters.get(service), kind)


async def test_a_dollar_sign_in_an_address_is_asked_as_it_is_written(
    harness: Harness, tmp_path: Path
) -> None:
    keys = stored_key(tmp_path / "credentials.json", "anthropic", "https://proxy.test")
    others, fake = others_of(harness, keys, env={"ANTHROPIC_BASE_URL": "https://proxy.test/a$b"})
    assert await others.adapter("anthropic")

    call = harness.ctx.use(LLM).call(
        LlmRequest(config=CallConfig(provider="anthropic", model="claude"), messages=HELLO)
    )
    # The fake answers what is not Chat Completions with a failure, which the call reports.
    async for _ in call:
        pass
    (request,) = fake.requests
    assert request.url.path == "/a$b/v1/messages"
    carried = fake.keyed()
    assert carried


async def test_stored_keys_that_cannot_be_read_are_warned_of_without_what_they_hold(
    harness: Harness, tmp_path: Path, caplog: pytest.LogCaptureFixture
) -> None:
    keys = tmp_path / "credentials.json"
    keys.write_text('{"moonshot": {"key": "' + KEY, encoding="utf-8")
    others, _ = others_of(harness, keys)

    assert not await others.adapter("moonshot")
    assert "moonshot" not in await others.usable()
    assert "the stored keys cannot be used by the agents of workflows" in caplog.text
    in_the_log = leaked(caplog.text)
    assert not in_the_log


async def test_two_agents_that_name_a_service_at_once_make_one_adapter(
    harness: Harness, tmp_path: Path
) -> None:
    others, _ = others_of(harness, stored_key(tmp_path / "credentials.json"))
    assert await asyncio.gather(others.adapter("moonshot"), others.adapter("moonshot")) == [
        True,
        True,
    ]
    assert isinstance(harness.ctx.use(LLM).adapters.get("moonshot"), OpenAIChat)


async def test_the_plugin_provides_the_adapters_and_takes_them_when_it_goes(
    harness: Harness, tmp_path: Path
) -> None:
    keys = stored_key(tmp_path / "credentials.json")
    fiber = harness.ctx.plugin(columbina.llm.others, {"keys": keys})
    await fiber
    others = harness.ctx.use(OTHERS)
    assert await others.adapter("moonshot")
    assert "moonshot" in harness.ctx.use(LLM).adapters

    await fiber.dispose()
    assert "moonshot" not in harness.ctx.use(LLM).adapters
    assert harness.ctx.get(OTHERS) is None


# The preview of a workflow


async def test_the_preview_names_every_service_that_will_receive_prompts(harness: Harness) -> None:
    at = await tool_bench(harness)
    at.service.config = at.service.config.model_copy(update={"allowed_services": ("moonshot",)})
    harness.ctx.provide(
        SPENDING,
        Spending(Prices(known=(Price(provider="moonshot", model="kimi", input=1, output=1),))),
    )
    source = (
        HEAD + 'await agent("a", model="moonshot/kimi-test")\n'
        'await agent("b", model="moonshot/glm")\n'
        'await agent("c", model="scripted/other")\n'
        'await agent("e", model="scripted/script")\n'
        'chosen = "x" + "y"\n'
        'return await agent("d", model=chosen)\n'
    )
    outcome = await at.call(script=source)

    assert outcome.error is None
    (question,) = at.questions
    data = data_of(question.target)
    assert data["services"] == [
        {"service": "scripted", "models": ["script", "other"]},
        {"service": "moonshot", "models": ["kimi-test", "glm"]},
    ]
    assert data["allowed_services"] == ["moonshot"]
    # The price is the one of the service that is asked.
    assert data["unpriced"] == ["script", "other", "moonshot/glm"]
    assert 'to ["moonshot"] as well as to "scripted"' in (question.target or "")
    assert 'A model that it computes may also be one of ["moonshot"]' in (question.target or "")


async def test_a_service_that_the_user_did_not_allow_is_refused_before_any_question(
    harness: Harness,
) -> None:
    at = await tool_bench(harness)
    outcome = await at.call(script=STATIC)

    assert outcome.error is not None
    assert outcome.error.code == SERVICE_DENIED
    assert "allowed_services" in outcome.error.reason
    assert at.questions == []
    assert at.service.requests == []


async def test_a_preview_names_no_other_service_without_one_or_for_a_project_script(
    harness: Harness,
) -> None:
    at = await tool_bench(harness)
    at.service.config = at.service.config.model_copy(update={"allowed_services": ("moonshot",)})
    (harness.cwd / "flow.py").write_bytes(STATIC.encode())
    outcome = await at.call(script_path="flow.py")

    assert outcome.error is None
    target = at.questions[0].target or ""
    assert data_of(target)["services"] == [{"service": "scripted", "models": ["script"]}]
    assert "as well as to" not in target
    assert "A model that it computes" not in target


# Runs through the real plugins


async def run_of(
    harness: Harness,
    script: str | None,
    *replies: Reply,
    allowed: tuple[str, ...] = (),
    keys: bool = True,
    service: Service | None = None,
    path: str | None = None,
) -> tuple[Workflows, Service, RunRecord, RunFiles]:
    """Run a workflow from a turn of a parent, and return what its run kept."""
    await plugins(harness, *SECURITY)
    credentials = harness.cwd.parent / "credentials.json"
    _, fake = others_of(harness, stored_key(credentials) if keys else credentials, service=service)
    _, workflows = await loaded(harness, allowed_services=list(allowed))
    arguments: dict[str, JsonValue] = {"script": script} if path is None else {"script_path": path}
    parent = await harness.agent(
        Reply(calls=(Call(name="workflow", arguments=arguments, call_id="start"),)),
        *replies,
        Reply(text="done"),
        session_id="parent",
    )
    workflows.adopted(parent)
    parent.followup("Use a workflow.")
    await idle(parent)
    (started,) = (
        event.data
        for event in parent.session.events
        if isinstance(event.data, WorkflowStartedEvent)
    )
    store = RunStore(workflows.config.home)
    files = store.files(harness.cwd, started.run_id)
    return workflows, fake, store.read(files), files


def result_of(files: RunFiles) -> object:
    return json.loads(files.result.read_text(encoding="utf-8"))


async def test_an_allowed_service_is_asked_through_the_adapter_made_for_it(
    harness: Harness,
) -> None:
    _, fake, record, files = await run_of(harness, STATIC, allowed=("moonshot",))

    assert result_of(files) == TEXT
    (request,) = fake.requests
    assert (request.url.host, request.url.path) == ("api.moonshot.cn", "/v1/chat/completions")
    assert json.loads(request.content)["model"] == "kimi-test"
    carried = fake.keyed()
    assert carried
    assert [(row.label, row.state, row.model) for row in record.agents] == [
        ("other", "done", "moonshot/kimi-test")
    ]
    assert isinstance(harness.ctx.use(LLM).adapters.get("moonshot"), OpenAIChat)
    assert harness.model.remaining == 0
    journal = files.journal.read_text(encoding="utf-8")
    in_the_journal = leaked(journal)
    assert not in_the_journal


async def test_the_parents_own_service_named_with_its_name_is_the_parents_model(
    harness: Harness,
) -> None:
    script = HEAD + 'return await agent("Say hello", model="scripted/other", label="own")\n'
    _, fake, record, files = await run_of(harness, script, Reply(text="own answer"))

    assert result_of(files) == "own answer"
    assert fake.requests == []
    assert [(row.label, row.model) for row in record.agents] == [("own", "other")]
    assert harness.model.requests[1].config.model == "other"


async def test_a_name_whose_first_part_is_no_service_is_a_model_of_the_parents_service(
    harness: Harness,
) -> None:
    script = HEAD + 'return await agent("Say hello", model="meta-llama/llama-3", label="own")\n'
    _, fake, record, files = await run_of(harness, script, Reply(text="own answer"))

    assert result_of(files) == "own answer"
    assert fake.requests == []
    assert [(row.label, row.model) for row in record.agents] == [("own", "meta-llama/llama-3")]
    assert harness.model.requests[1].config.model == "meta-llama/llama-3"
    assert harness.model.requests[1].config.provider == "scripted"


async def test_a_preview_counts_a_name_whose_first_part_is_no_service_as_the_parents(
    harness: Harness,
) -> None:
    at = await tool_bench(harness)
    source = HEAD + 'return await agent("a", model="meta-llama/llama-3")\n'
    outcome = await at.call(script=source)

    assert outcome.error is None
    data = data_of(at.questions[0].target)
    assert data["services"] == [{"service": "scripted", "models": ["script", "meta-llama/llama-3"]}]
    assert "as well as to" not in (at.questions[0].target or "")


async def test_a_service_that_the_user_allowed_is_one_that_a_name_can_start_with(
    harness: Harness,
) -> None:
    at = await tool_bench(harness)
    at.service.config = at.service.config.model_copy(update={"allowed_services": ("mine",)})
    outcome = await at.call(script=HEAD + 'return await agent("a", model="mine/m")\n')

    assert outcome.error is None
    assert data_of(at.questions[0].target)["services"] == [
        {"service": "scripted", "models": ["script"]},
        {"service": "mine", "models": ["m"]},
    ]


async def test_a_service_named_statically_and_not_allowed_starts_no_run(harness: Harness) -> None:
    await plugins(harness, *SECURITY)
    credentials = stored_key(harness.cwd.parent / "credentials.json")
    _, fake = others_of(harness, credentials)
    _, workflows = await loaded(harness)
    parent = await harness.agent(
        Reply(calls=(Call(name="workflow", arguments={"script": STATIC}, call_id="start"),)),
        Reply(text="refused"),
        session_id="parent",
    )
    workflows.adopted(parent)
    parent.followup("Use a workflow.")
    await idle(parent)

    events = [event.data for event in parent.session.events]
    (told,) = (data for data in events if isinstance(data, ToolResultEvent))
    assert told.error is not None
    assert told.error.code == SERVICE_DENIED
    assert not any(isinstance(data, WorkflowStartedEvent) for data in events)
    assert fake.requests == []
    assert "moonshot" not in harness.ctx.use(LLM).adapters
    assert harness.model.remaining == 0


async def test_a_computed_service_that_is_not_allowed_fails_its_call_before_any_request(
    harness: Harness,
) -> None:
    _, fake, record, _ = await run_of(harness, COMPUTED)

    # The script is told why at its call, and the run fails as a script does with an error.
    said = record.detail or ""
    assert f'{SERVICE_DENIED}: the workflow names the service "moonshot"' in said
    assert "allowed_services" in said
    assert record.status == "failed"
    assert record.agents == ()
    assert fake.requests == []
    # Neither the key nor the adapter is looked at for a service that may not be asked.
    assert "moonshot" not in harness.ctx.use(LLM).adapters
    assert harness.model.remaining == 0


async def test_an_allowed_service_without_a_key_names_the_services_that_can_be_used(
    harness: Harness,
) -> None:
    _, fake, record, _ = await run_of(harness, STATIC, allowed=("moonshot", "ollama"), keys=False)

    assert (
        "there is no usable service 'moonshot' for the model 'moonshot/kimi-test': it is not "
        "known, or no key is stored for it. Services that can be used: scripted, ollama"
    ) in (record.detail or "")
    assert record.status == "failed"
    assert record.agents == ()
    assert fake.requests == []
    assert "moonshot" not in harness.ctx.use(LLM).adapters


async def test_a_project_script_never_reaches_another_service(harness: Harness) -> None:
    (harness.cwd / "flow.py").write_bytes(STATIC.encode())
    _, fake, record, files = await run_of(
        harness, None, Reply(text="from the parent's service"), path="flow.py"
    )

    assert result_of(files) == "from the parent's service"
    assert fake.requests == []
    assert [(row.label, row.model) for row in record.agents] == [("other", "script")]
    assert "moonshot" not in harness.ctx.use(LLM).adapters


async def test_another_service_is_priced_and_throttled_as_itself(harness: Harness) -> None:
    await harness.ctx.plugin(
        columbina.llm.throttle, {"services": {"moonshot": {"start": 1, "most": 1}}}
    )
    throttle = harness.ctx.use(THROTTLE)
    seen: list[tuple[ServiceState, ServiceState]] = []
    harness.sessions.declare(harness.ctx, SpentElsewhereEvent)
    harness.ctx.provide(
        SPENDING,
        Spending(
            Prices(
                known=(
                    Price(provider="moonshot", model="kimi", input=1_000_000, output=2_000_000),
                    # The same name under the parent's service is another model.
                    Price(provider="scripted", model="kimi", input=9_000_000, output=9_000_000),
                )
            )
        ),
    )
    fake = Service(lambda: seen.append((throttle.state("moonshot"), throttle.state("scripted"))))

    _, _, record, _ = await run_of(harness, STATIC, allowed=("moonshot",), service=fake)

    ((other, own),) = seen
    assert (other.limit, other.in_flight) == (1, 1)
    assert own.in_flight == 0
    # 20 tokens sent at 1 per token and 5 written at 2 per token, by the prices of moonshot.
    assert record.money == {"USD": 30.0}
    assert record.unpriced == ()


# The runner and every request


async def test_the_runner_asks_an_allowed_service_with_the_parents_reasoning_alone(
    harness: Harness,
) -> None:
    other = AnthropicScripted([Reply(text="other answer")])
    harness.ctx.use(LLM).adapters.add(harness.ctx, "other", other)
    made = await runner_bench(
        harness,
        config=Config(home=harness.cwd / "workflow-home", allowed_services=("other",)),
    )
    made.run.parent = replace(
        made.run.parent,
        call=CallConfig(
            provider="scripted",
            model="script",
            reasoning="off",
            max_output_tokens=100,
            temperature=0.5,
            options={"thinking": "on"},
        ),
    )

    done = await made.result(replace(made.order(), model="other/m2"))

    assert done.outcome == "done"
    assert made.run.children[0].spec.model == CallConfig(
        provider="other", model="m2", reasoning="low"
    )
    assert made.run.starts[0][4] == "other/m2"
    assert other.remaining == 0
    assert harness.model.requests == []


async def test_the_runner_refuses_a_service_that_the_config_does_not_allow_now(
    harness: Harness,
) -> None:
    other = Scripted([Reply(text="never")])
    harness.ctx.use(LLM).adapters.add(harness.ctx, "other", other)
    made = await runner_bench(harness)

    with pytest.raises(RunError) as refused:
        await made.result(replace(made.order(), model="other/m2"))

    assert refused.value.tool_code == SERVICE_DENIED
    assert other.requests == []
    assert made.run.children == []


async def test_the_runner_fails_one_agent_whose_service_cannot_be_asked(harness: Harness) -> None:
    made = await runner_bench(
        harness,
        config=Config(home=harness.cwd / "workflow-home", allowed_services=("nowhere",)),
    )

    failed = await made.result(replace(made.order(), model="nowhere/m"))

    assert failed.outcome == "failed"
    assert "the service nowhere cannot be asked" in (failed.reason or "")
    assert made.run.children == []


async def test_every_request_is_judged_whatever_chose_its_service(harness: Harness) -> None:
    other = Scripted([Reply(text="never")])
    harness.ctx.use(LLM).adapters.add(harness.ctx, "other", other)
    made = await runner_bench(harness)

    async def elsewhere(draft: RequestDraft, proceed: Next[RequestDraft, CallConfig]) -> CallConfig:
        chosen = await proceed(draft)
        return chosen.model_copy(update={"provider": "other"})

    harness.ctx.on(REQUEST, elsewhere)
    failed = await made.result()

    assert failed.outcome == "failed"
    assert other.requests == []
    assert harness.model.requests == []


# What a resume asks again


async def test_a_resume_judges_uncached_calls_by_the_config_as_it_is_now(
    factory: Factory, monkeypatch: pytest.MonkeyPatch
) -> None:
    judged: list[str] = []
    verdicts: list[str | None] = []
    now: list[Config] = []

    async def services(run: RunHandle, model: str) -> str | None:
        judged.append(model)
        # Before the change of the config the service was allowed and could be asked.
        verdict = None if not now else await refused_service(factory.ctx, now[0], run, model)
        verdicts.append(verdict)
        return verdict

    monkeypatch.setattr(test_run, "RunDeps", partial(test_run.RunDeps, services=services))
    body = (
        "a = await agent('a', model='moonshot/kimi')\n"
        "try:\n"
        "    b = await agent(PROMPT, model='moonshot/kimi')\n"
        "except WorkflowError:\n"
        "    b = 'refused'\n"
        "return [a, b]\n"
    )
    first = factory.make(body.replace("PROMPT", "'b'"), runner=Answers())
    first.begin()
    assert (await factory.finish(first)).result == ["a", "b"]
    assert judged == ["moonshot/kimi", "moonshot/kimi"]
    replay = read_journal(factory.files(first).journal, first.id)

    judged.clear()
    now.append(Config(home=factory.path / "home"))
    unused = Answers()
    resumed = factory.make(body.replace("PROMPT", "'c'"), replay=replay, runner=unused)
    resumed.begin()
    end = await factory.finish(resumed)

    assert end.result == ["a", "refused"]
    # The cached call is delivered without being judged; the new one is judged now.
    assert judged == ["moonshot/kimi"]
    assert (verdicts[-1] or "").startswith(f"{SERVICE_DENIED}: ")
    assert unused.orders == []
    assert resumed.record.counts.cached == 1


async def test_a_service_that_nothing_can_ask_is_refused_with_none_to_use(
    factory: Factory,
) -> None:
    config = Config(home=factory.path / "home", allowed_services=("moonshot",))
    run = factory.make("return 1")
    refusal = await refused_service(factory.ctx, config, run, "moonshot/kimi")
    # It says which services may be asked and how one of them becomes usable, never an empty list.
    assert refusal == (
        "there is no usable service 'moonshot' for the model 'moonshot/kimi': it is not known, "
        "or no key is stored for it. None of the services that may receive the prompts of this "
        "run can be used now (fake, moonshot): enter a key for one of them with 'columbina setup'."
    )
    assert await refused_service(factory.ctx, config, run, "fake/m") is None
    assert await refused_service(factory.ctx, config, run, "m") is None
