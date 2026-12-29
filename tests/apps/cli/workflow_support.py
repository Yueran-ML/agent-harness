"""What the tests of the workflows at the terminal share.

A typed stand-in for the service shows the terminal and the commands runs in
every state without running them; the keys and the commands still travel
their real paths. :func:`served` makes the real service, with only the model
of the agents of a run stood in for.
"""

from collections.abc import Callable, Mapping, Sequence
from dataclasses import dataclass, replace
from pathlib import Path

from pydantic import JsonValue

import clavilux.approval
import clavilux.fs
import clavilux.permissions
import clavilux.sandbox
from clavilux.agent import Agent
from clavilux.kernel import Context
from clavilux.llm import Usage
from clavilux.prices import SpentElsewhereEvent
from clavilux.session import Session
from clavilux.workflows.agents import WorkflowAgents
from clavilux.workflows.config import Config
from clavilux.workflows.events import WORKFLOW_EVENTS
from clavilux.workflows.isolation import IsolationUsage
from clavilux.workflows.mode import Mode
from clavilux.workflows.records import ConsentedRecord, RunStore
from clavilux.workflows.run import Run
from clavilux.workflows.script import Script
from clavilux.workflows.service import Workflows
from clavilux.workflows.types import AgentRef, AgentRunner, Edit, RunError, RunSource, RunStatus
from clavilux.workflows.views import (
    AgentRow,
    BudgetView,
    Counts,
    FallbackView,
    RunSummary,
)
from support.loop import Harness
from support.workflows import FakeRunner

RUN_ID = "wr-20261202T010000-abcdef01"
INLINE = RunSource("inline", None, None, True)
EMPTY_ISOLATION = IsolationUsage()


def summary(run_id: str = RUN_ID, *, session: str = "parent") -> RunSummary:
    return RunSummary(
        run_id=run_id,
        session_id=session,
        call_id="call",
        name="review",
        description="Review the code.",
        status="running",
        held=None,
        detail=None,
        started_at=1_000,
        ended_at=None,
        phases=(),
        counts=Counts(done=9, cached=2, skipped=1, running=4, queued=24),
        agents=40,
        usage=Usage(),
        spent=(),
        unpriced=(),
        caps=(),
        chain_spent=(),
        task_spent=(),
        task_caps=(),
        fallback=FallbackView(1_000_000, 0, 0, False),
        budget=BudgetView(None, 0),
        log=(),
        here=True,
        resumed_from=None,
        resumed_by=None,
        script="/runs/script.py",
    )


def row(key: str = "key", label: str = "worker") -> AgentRow:
    return AgentRow(
        key=key,
        index=0,
        label=label,
        phase=None,
        state="running",
        model="model",
        session_id=None,
        cwd=None,
        worktree=None,
        steps=3,
        calls=2,
        tool="read",
        doing=None,
        queued_at=0,
        started_at=1,
        ended_at=None,
        usage=Usage(),
        spent=(),
        result=None,
        why=None,
    )


class ShownRun(Run):
    def __init__(self, value: RunSummary) -> None:
        self.value = value

    @property
    def id(self) -> str:
        return self.value.run_id

    @property
    def parent_session_id(self) -> str:
        return self.value.session_id

    @property
    def status(self) -> RunStatus:
        return self.value.status

    def summary(self) -> RunSummary:
        return self.value


class FrontendWorkflows(Workflows):
    """The service as the frontend sees it, with runs that stand still until a test moves them.

    A run that is stopped is ``stopping`` until it is waited for, and then it
    has put its work away and is gone, as with the real service.
    """

    def __init__(self, runs: Sequence[RunSummary] = (), *, enabled: bool = True) -> None:
        # Only the switch of the settings is read of the config; no run is kept anywhere.
        self._config = Config(home=Path.cwd().resolve() / "never-written", enabled=enabled)
        self.runs = [ShownRun(run) for run in runs]
        self.calls: list[tuple[object, ...]] = []
        self.agents: tuple[AgentRow, ...] = (row(),)
        self.logs: tuple[str, ...] = ()
        self.error: RunError | None = None
        self.refused: Exception | None = None
        self.unstoppable: set[str] = set()
        self.unclean: set[str] = set()
        self.adoptions: list[Agent] = []

    def live(self) -> tuple[Run, ...]:
        return tuple(run for run in self.runs if run.value.here)

    def adopted(self, agent: Agent) -> None:
        self.adoptions.append(agent)

    async def listed(
        self, cwd: Path, *, superseded: bool = False, archived: bool = False
    ) -> tuple[RunSummary, ...]:
        self.calls.append(("list", cwd, superseded))
        if self.error is not None:
            raise self.error
        return tuple(
            run.summary() for run in self.runs if superseded or run.value.resumed_by is None
        )

    async def detail(
        self, cwd: Path, run_id: str
    ) -> tuple[RunSummary, tuple[AgentRow, ...], tuple[str, ...], str, JsonValue]:
        self.calls.append(("detail", cwd, run_id))
        return (
            next(run.summary() for run in self.runs if run.id == run_id),
            self.agents,
            self.logs,
            "",
            None,
        )

    def stop(self, run_id: str) -> None:
        self.calls.append(("stop", run_id))
        for run in self.runs:
            if run.id == run_id:
                run.value = replace(run.value, status="stopping")
        if run_id in self.unstoppable:
            raise OSError("the record could not be written")

    async def wait_cleaned(self, run_id: str) -> None:
        self.calls.append(("wait", run_id))
        self.runs = [run for run in self.runs if run.id != run_id]
        if run_id in self.unclean:
            raise OSError("the journal could not be closed")

    def pause(self, run_id: str) -> None:
        self.calls.append(("pause", run_id))

    def proceed(
        self,
        run_id: str,
        caps: Mapping[str, float] | None = None,
        *,
        fallback_tokens: int | None = None,
    ) -> None:
        self.calls.append(("continue", run_id, caps))

    def skip(self, run_id: str, key: str) -> None:
        self.calls.append(("skip", run_id, key))

    def steer(self, run_id: str, key: str, text: str) -> None:
        self.calls.append(("steer", run_id, key, text))

    def reprompt(self, run_id: str, key: str, prompt: str) -> None:
        self.calls.append(("reprompt", run_id, key, prompt))

    async def resume(
        self,
        cwd: Path,
        run_id: str,
        *,
        parent: Agent | None = None,
        edits: Sequence[Edit] = (),
        script: Script | None = None,
        source: RunSource | None = None,
        args: JsonValue | None = None,
        args_given: bool = False,
        user_requested: bool = False,
        call_id: str | None = None,
        reuse_all: bool = False,
        ask_merge: bool = False,
        consented: tuple[ConsentedRecord, ...] | None = None,
    ) -> Run:
        self.calls.append(("resume", cwd, run_id, parent, user_requested, reuse_all))
        if self.refused is not None:
            raise self.refused
        return ShownRun(summary("wr-20261202T020000-12345678"))


class Runner(WorkflowAgents):
    """Only the model of the agents is stood in for: the journal, stop and resume are real."""

    def __init__(self) -> None:
        self.delegate = FakeRunner()

    def install(self, ctx: Context, owner: Callable[[Session], AgentRef | None]) -> None:
        pass

    def for_run(
        self,
        run_id: str,
        *,
        usage: IsolationUsage = EMPTY_ISOLATION,
        changed: Callable[[IsolationUsage], None],
        name: str | None = None,
    ) -> AgentRunner:
        return self.delegate


@dataclass
class Served:
    """The real service of a test, its records and the stand-in for the model of its agents."""

    service: Workflows
    store: RunStore
    runner: Runner


async def served(harness: Harness) -> Served:
    """Make the real service of workflows, with what it needs around it."""
    for plugin in (clavilux.fs, clavilux.sandbox, clavilux.approval, clavilux.permissions):
        await harness.ctx.plugin(plugin)
    harness.sessions.declare(harness.ctx, *WORKFLOW_EVENTS, SpentElsewhereEvent)
    runner = Runner()
    # The places of a run are given: by default they follow the processors of the machine, and
    # a runner of three leaves one, where the agents of a test that run side by side wait.
    config = Config(home=harness.cwd.parent / "runs", concurrent=4)
    store = RunStore(config.home)
    service = Workflows(
        harness.ctx,
        config,
        agents=harness.agents,
        sessions=harness.sessions,
        runner=runner,
        mode=Mode(harness.ctx, guideline=10),
        store=store,
    )
    return Served(service, store, runner)
