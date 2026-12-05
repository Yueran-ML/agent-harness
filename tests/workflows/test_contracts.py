"""Public data, configuration bounds and event contracts of wave one."""

import dataclasses
from pathlib import Path
from typing import get_args

import pytest
from pydantic import ValidationError

from columbina.llm import Usage
from columbina.prices import Money
from columbina.workflows.config import Config
from columbina.workflows.events import (
    WORKFLOW_ASK,
    WORKFLOW_ASKABLE,
    WORKFLOW_ENDED,
    WORKFLOW_EVENTS,
    WORKFLOW_UPDATE,
    RunAnswer,
    RunEnded,
    RunUpdate,
    WorkflowAgentEvent,
    WorkflowEndedEvent,
    WorkflowStartedEvent,
    WorkflowUsageEvent,
)
from columbina.workflows.types import (
    ENDED,
    LIVE,
    RESUMABLE,
    AgentRef,
    EditsInvalid,
    RunDeps,
    RunEnd,
    RunError,
    RunStatus,
)
from columbina.workflows.views import summary_of
from workflows.test_records import sample


def test_default_limits_and_authority_are_exact_and_mutable_defaults_are_not_shared(
    tmp_path: Path,
) -> None:
    config = Config(home=tmp_path)
    assert config.concurrent is None
    assert config.concurrent_all == 32
    assert config.agents == 1000
    assert config.items == 4096
    assert config.agent_steps == 300
    assert config.agent_seconds == 4 * 3600
    assert config.run_seconds == 12 * 3600
    assert config.guideline == 10
    assert config.approvals == "ask"
    assert config.consent
    assert config.caps == config.task_caps == {"USD": 20}
    assert config.fallback_tokens == 1_000_000
    assert config.live_runs_per_parent == 2
    assert config.isolated_calls == config.kept_worktrees == 64
    assert config.min_free_bytes == 2 * 1024**3
    assert config.copied_bytes == 4 * 1024**3
    assert config.allowed_services == ()
    assert config.left_out == ("computer", "video_*", "photo_*")
    assert not config.lsp
    assert config.background
    assert config.enabled
    assert config.keyword
    assert config.rate_wait_seconds == 1800
    assert config.auto_continue_seconds == 6 * 3600
    assert config.balance_seconds == 600
    assert config.script_steps == 20_000_000
    config.caps["USD"] = 2
    assert Config(home=tmp_path).caps["USD"] == 20
    assert config.task_caps["USD"] == 20
    assert Config(home=tmp_path, saved=tmp_path / "saved").saved == tmp_path / "saved"
    assert Config(home=tmp_path, saved=None).saved is None


@pytest.mark.parametrize(
    "field",
    [
        "guideline",
        "concurrent",
        "concurrent_all",
        "agents",
        "items",
        "agent_steps",
        "fallback_tokens",
        "live_runs_per_parent",
        "isolated_calls",
        "kept_worktrees",
        "agent_seconds",
        "run_seconds",
        "rate_wait_seconds",
        "balance_seconds",
        "script_steps",
    ],
)
def test_zero_is_rejected_for_positive_limits(tmp_path: Path, field: str) -> None:
    with pytest.raises(ValidationError):
        Config.model_validate({"home": tmp_path, field: 0})


@pytest.mark.parametrize("field", ["min_free_bytes", "copied_bytes", "auto_continue_seconds"])
def test_nonnegative_limits_accept_zero_only_upwards(tmp_path: Path, field: str) -> None:
    assert Config.model_validate({"home": tmp_path, field: 0})
    with pytest.raises(ValidationError):
        Config.model_validate({"home": tmp_path, field: -1})


@pytest.mark.parametrize("field", ["home", "saved"])
def test_config_requires_absolute_paths(tmp_path: Path, field: str) -> None:
    with pytest.raises(ValidationError, match="whole path"):
        Config.model_validate({"home": tmp_path, field: "relative"})


@pytest.mark.parametrize("amount", [-1, float("nan"), float("inf"), float("-inf")])
@pytest.mark.parametrize("field", ["caps", "task_caps"])
def test_invalid_caps_cannot_disable_allowance_checks(
    tmp_path: Path, field: str, amount: float
) -> None:
    with pytest.raises(ValidationError, match="spending cap"):
        Config.model_validate({"home": tmp_path, field: {"USD": amount}})


def test_empty_currency_is_rejected_but_zero_caps_and_empty_cap_maps_are_valid(
    tmp_path: Path,
) -> None:
    with pytest.raises(ValidationError, match="currency"):
        Config(home=tmp_path, caps={"": 1})
    assert Config(home=tmp_path, caps={}, task_caps={"USD": 0}).task_caps == {"USD": 0}


def test_run_states_are_exhaustive_and_errors_keep_machine_codes() -> None:
    assert LIVE.isdisjoint(ENDED)
    assert frozenset(get_args(RunStatus)) == LIVE | ENDED
    assert RESUMABLE == ENDED
    assert "interrupted" in RESUMABLE
    error = RunError("RUN_STATE", "already stopped", tool_code="WORKFLOW_FRONTEND")
    assert error.code == "RUN_STATE"
    assert error.tool_code == "WORKFLOW_FRONTEND"
    assert str(error) == "already stopped"
    assert RunError("NO_RUN", "missing").tool_code is None
    edit = EditsInvalid(2, "old text occurs twice")
    assert edit.index == 2
    assert edit.message == "old text occurs twice"
    assert "old text occurs twice" in str(edit)


def test_cross_package_contract_field_names_stay_fixed() -> None:
    assert [field.name for field in dataclasses.fields(RunDeps)] == [
        "runner",
        "store",
        "places",
        "prices",
        "clock",
        "changed",
        "resolve",
        "task_output",
        "kinds",
        "readable",
        "origins",
        "spending",
        "balance",
        "config",
        "services",
        "steer",
        "merging",
    ]
    assert [field.name for field in dataclasses.fields(RunEnd)] == [
        "status",
        "detail",
        "result",
        "result_path",
        "summary",
    ]
    assert [field.name for field in dataclasses.fields(AgentRef)] == [
        "run",
        "key",
        "label",
        "phase",
    ]
    assert get_args(RunAnswer) == ("allowed-once", "allowed-for-run", "rejected")


def test_events_are_ignorable_for_old_clients_and_keep_published_fields(tmp_path: Path) -> None:
    events = (
        WorkflowStartedEvent(call_id=None, run_id="run", name="n", description="d", script="s"),
        WorkflowEndedEvent(
            run_id="run",
            name="n",
            status="interrupted",
            detail=None,
            agents=1,
            done=0,
            failed=0,
            skipped=0,
            cached=0,
            duration_ms=2,
            usage=Usage(output_tokens=3),
            money=(Money(currency="USD", amount=0.1),),
            unpriced=(),
            result=None,
            kept=("branch",),
        ),
        WorkflowAgentEvent(run_id="run", key="key", label="label", phase=None),
        WorkflowUsageEvent(),
    )
    assert tuple(type(event) for event in events) == WORKFLOW_EVENTS
    assert [event.event_type for event in events] == [
        "workflow/started",
        "workflow/ended",
        "workflow/agent",
        "workflow/usage",
    ]
    for event in events:
        assert event.ignorable
        assert type(event).model_validate_json(event.model_dump_json()) == event
        assert event.for_model() is None
    view = summary_of(sample(tmp_path), here=True)
    assert RunUpdate(view, ()).summary is view
    assert RunEnded(view, "notice").notice == "notice"
    assert WORKFLOW_UPDATE.name == "workflows/update"
    assert WORKFLOW_ENDED.name == "workflows/ended"
    assert WORKFLOW_ASK.name == "workflows/ask"
    assert WORKFLOW_ASKABLE.name == "workflows/askable"
