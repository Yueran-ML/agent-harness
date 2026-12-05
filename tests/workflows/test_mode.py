"""Ultracode belongs to the parent task and preserves the chosen model."""

from dataclasses import dataclass

import pytest

from columbina.agent import CONTEXT_PREFIX, Agent
from columbina.agent.events import RequestDraft
from columbina.apps import FRONTEND
from columbina.apps.effort import Effort, EffortHolder
from columbina.llm import CallConfig
from columbina.session import Session, UserMessageEvent
from columbina.workflows.mode import LEFT_ULTRACODE, ORDER, SOURCE, ULTRACODE, Mode
from support.loop import Harness, user
from support.thinking import Thinking


@dataclass
class Frontend:
    level: Effort | None

    def effort_for(self, agent: Agent) -> Effort | None:
        return self.level

    async def run(self) -> int:
        return 0


class PlainFrontend:
    async def run(self) -> int:
        return 0


def said(session: Session, text: str, *, source: str = SOURCE) -> None:
    session.append(UserMessageEvent(message=user(text), source=CONTEXT_PREFIX + source))


def keyword_present(session: Session) -> bool:
    return True


async def test_standing_checks_the_runtime_frontend_protocol(harness: Harness) -> None:
    agent = await harness.agent()
    mode = Mode(harness.ctx, guideline=10, keyword=False)
    assert not mode.standing(agent)
    handle = harness.ctx.provide(FRONTEND, PlainFrontend())
    assert not mode.standing(agent)
    await handle.dispose()
    frontend = Frontend(None)
    harness.ctx.provide(FRONTEND, frontend)
    assert isinstance(frontend, EffortHolder)
    assert not mode.standing(agent)
    frontend.level = "high"
    assert not mode.standing(agent)
    frontend.level = "ultra"
    assert mode.standing(agent)
    assert mode.on(agent)
    agent.session.delegation_depth = 1
    assert not mode.on(agent)
    assert await mode.source().render(agent) is None


async def test_keyword_can_be_disabled_without_touching_standing(
    harness: Harness, monkeypatch: pytest.MonkeyPatch
) -> None:
    agent = await harness.agent()
    monkeypatch.setattr("columbina.workflows.mode.keyword_on", keyword_present)
    mode = Mode(harness.ctx, guideline=7)
    assert mode.keyword(agent.session)
    assert mode.on(agent)
    off = Mode(harness.ctx, guideline=7, keyword=False)
    assert not off.keyword(agent.session)
    assert not off.on(agent)
    harness.ctx.provide(FRONTEND, Frontend("ultra"))
    assert off.on(agent)


async def test_source_writes_leave_once_only_while_its_own_text_is_visible(
    harness: Harness, monkeypatch: pytest.MonkeyPatch
) -> None:
    agent = await harness.agent()
    keyword = False

    def enabled(session: Session) -> bool:
        assert session is agent.session
        return keyword

    monkeypatch.setattr("columbina.workflows.mode.keyword_on", enabled)
    mode = Mode(harness.ctx, guideline=23)
    source = mode.source()
    assert (source.order, source.kind) == (ORDER, "append") == (165, "append")
    assert await source.render(agent) is None
    said(agent.session, mode.text(), source="another")
    assert await source.render(agent) is None
    keyword = True
    assert await source.render(agent) == ULTRACODE.format(guideline=23)
    said(agent.session, mode.text())
    keyword = False
    assert await source.render(agent) == LEFT_ULTRACODE.format(guideline=23)
    changed = Mode(harness.ctx, guideline=8)
    assert await changed.source().render(agent) == LEFT_ULTRACODE.format(guideline=8)
    said(agent.session, mode.left())
    assert await source.render(agent) is None
    keyword = True
    assert await source.render(agent) == mode.text()


@pytest.mark.parametrize(
    ("depth", "keyword", "standing"), [(1, True, False), (0, False, False), (0, True, True)]
)
async def test_reasoning_is_unchanged_outside_keyword_parent(
    harness: Harness, monkeypatch: pytest.MonkeyPatch, depth: int, keyword: bool, standing: bool
) -> None:
    agent = await harness.agent()
    agent.session.delegation_depth = depth

    def enabled(session: Session) -> bool:
        return keyword

    monkeypatch.setattr("columbina.workflows.mode.keyword_on", enabled)
    harness.ctx.provide(FRONTEND, Frontend("ultra" if standing else "low"))
    mode = Mode(harness.ctx, guideline=10)
    selected = CallConfig(provider="planned", model="other", reasoning="high")
    draft = RequestDraft(agent, 1, 2, 3, agent.spec.model)

    async def proceed(given: RequestDraft) -> CallConfig:
        assert given is draft
        return selected

    assert await mode.requested(draft, proceed) is selected
    assert mode.call_of(agent) is agent.spec.model


async def test_keyword_changes_only_reasoning_after_other_request_listeners(
    harness: Harness, monkeypatch: pytest.MonkeyPatch
) -> None:
    from columbina.llm import LLM

    harness.ctx.use(LLM).adapters.add(harness.ctx, "thinking", Thinking(harness.model))
    agent = await harness.agent(
        model=CallConfig(provider="thinking", model="initial", reasoning="low")
    )
    monkeypatch.setattr("columbina.workflows.mode.keyword_on", keyword_present)
    mode = Mode(harness.ctx, guideline=10)
    selected = agent.spec.model.model_copy(update={"model": "plan"})

    async def proceed(draft: RequestDraft) -> CallConfig:
        assert draft.config is agent.spec.model
        return selected

    result = await mode.requested(RequestDraft(agent, 1, 1, 1, agent.spec.model), proceed)
    assert result == selected.model_copy(update={"reasoning": "max"})
    assert selected.reasoning == "low"
    assert mode.call_of(agent) == agent.spec.model.model_copy(update={"reasoning": "max"})
    assert agent.spec.model.reasoning == "low"


async def test_keyword_unknown_style_keeps_configured_reasoning(
    harness: Harness, monkeypatch: pytest.MonkeyPatch
) -> None:
    agent = await harness.agent()
    monkeypatch.setattr("columbina.workflows.mode.keyword_on", keyword_present)
    mode = Mode(harness.ctx, guideline=10)
    assert mode.call_of(agent) == agent.spec.model


# Switched off in the settings (§17.10 C1)


async def test_switched_off_the_mode_is_never_on_says_nothing_and_leaves_reasoning(
    harness: Harness, monkeypatch: pytest.MonkeyPatch
) -> None:
    from columbina.llm import LLM

    harness.ctx.use(LLM).adapters.add(harness.ctx, "thinking", Thinking(harness.model))
    agent = await harness.agent(
        model=CallConfig(provider="thinking", model="initial", reasoning="low")
    )
    # The word stands in the task, and later the frontend holds ultra: neither counts.
    monkeypatch.setattr("columbina.workflows.mode.keyword_on", keyword_present)
    on = Mode(harness.ctx, guideline=10)
    off = Mode(harness.ctx, guideline=10, enabled=False)
    assert on.on(agent)
    assert on.keyword(agent.session)
    assert on.call_of(agent) == agent.spec.model.model_copy(update={"reasoning": "max"})
    assert not off.on(agent)
    assert not off.keyword(agent.session)
    assert off.call_of(agent) is agent.spec.model
    selected = agent.spec.model.model_copy(update={"model": "plan"})

    async def proceed(draft: RequestDraft) -> CallConfig:
        return selected

    assert await off.requested(RequestDraft(agent, 1, 1, 1, agent.spec.model), proceed) is selected
    assert await off.source().render(agent) is None
    # Not even the end of ultracode is said where its text is in view: nothing is said.
    said(agent.session, on.text())
    assert await on.source().render(agent) == on.text()
    assert await off.source().render(agent) is None
    harness.ctx.provide(FRONTEND, Frontend("ultra"))
    assert off.standing(agent)
    assert not off.on(agent)
    assert await off.source().render(agent) is None


async def test_switched_off_the_keyword_alone_leaves_standing_ultra_and_the_reasoning(
    harness: Harness, monkeypatch: pytest.MonkeyPatch
) -> None:
    from columbina.llm import LLM

    harness.ctx.use(LLM).adapters.add(harness.ctx, "thinking", Thinking(harness.model))
    agent = await harness.agent(
        model=CallConfig(provider="thinking", model="initial", reasoning="low")
    )
    monkeypatch.setattr("columbina.workflows.mode.keyword_on", keyword_present)
    mode = Mode(harness.ctx, guideline=10, keyword=False, enabled=True)
    assert not mode.on(agent)
    assert await mode.source().render(agent) is None
    assert mode.call_of(agent) is agent.spec.model
    harness.ctx.provide(FRONTEND, Frontend("ultra"))
    assert mode.on(agent)
    assert await mode.source().render(agent) == mode.text()
    # A standing ultra reasons as the frontend asks; the mode adds nothing to it.
    assert mode.call_of(agent) is agent.spec.model
