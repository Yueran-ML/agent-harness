"""Workflow calls pass the real preparation, permission and result pipeline."""

from __future__ import annotations

import asyncio
import json
import os
from collections.abc import Awaitable, Callable, Mapping, Sequence
from dataclasses import asdict, dataclass
from pathlib import Path
from typing import TYPE_CHECKING, Any, cast

import pytest
from pydantic import JsonValue

import columbina.approval
import columbina.fs
import columbina.permissions
import columbina.sandbox
from columbina.agent import Agent
from columbina.approval import APPROVAL_ASK, ApprovalRequest, Outcome
from columbina.fs import FS, Access, Refuse
from columbina.kernel import Next, ServiceKey
from columbina.llm import ToolCallBlock
from columbina.permissions import PERMISSIONS, PROJECT_FILE, Permissions
from columbina.prices import SPENDING, Price, Prices, Spending
from columbina.session import ToolCallEvent, UserMessageEvent
from columbina.spelling import real
from columbina.tools import (
    PRE_EXECUTE,
    RESULT,
    Decision,
    Deny,
    Invocation,
    PendingCall,
    ToolFailure,
    ToolOutcome,
    ToolRun,
)
from columbina.workflows import tool as workflow_module
from columbina.workflows.config import SWITCHED_OFF, Config
from columbina.workflows.mode import Mode
from columbina.workflows.notices import ASKS_FIRST, UNTRUSTED
from columbina.workflows.records import ConsentedRecord, RunRecord, RunStore, SourceRecord
from columbina.workflows.saved import BUILTIN, SavedWorkflows
from columbina.workflows.script import MAX_SOURCE, Script, ScriptInvalid
from columbina.workflows.tool import ARGS_WARNING, WorkflowArgs, WorkflowTool
from columbina.workflows.types import (
    LIVE,
    Edit,
    EditsInvalid,
    RunEnd,
    RunError,
    RunSource,
    StopCause,
)
from columbina.workflows.views import summary_of
from support.loop import Harness, user
from support.spellings import needs_case_ignored
from workflows.test_records import sample

if TYPE_CHECKING:
    from columbina.workflows.run import Run
    from columbina.workflows.service import StartRequest, Workflows

# A deadlock guard for broken tests; no product latency or performance claim.
GUARD_SECONDS = 5
SOURCE = 'META = {"name": "review", "description": "Review a change."}\nreturn args\n'


class FakeRun:
    def __init__(self, record: RunRecord, *, blocked: bool) -> None:
        self.record = record
        self.id = record.id
        self.name = record.name
        self.finished = asyncio.Event()
        self.cleaned = asyncio.Event()
        self.stopped: list[str] = []
        self.cleanup_error: Exception | None = None
        self.stop_error: Exception | None = None
        if not blocked:
            self.finished.set()
            self.cleaned.set()

    async def ended(self) -> RunEnd:
        await self.finished.wait()
        return RunEnd(self.record.status, None, "answer", None, summary_of(self.record, here=True))

    def stop(self, why: str, *, cause: StopCause = "user") -> None:
        # Run.stop refuses a run that is stopping already or has ended.
        if self.record.status not in LIVE or self.record.status == "stopping":
            raise RunError("RUN_STATE", "the workflow is not running")
        if self.stop_error is not None:
            raise self.stop_error
        self.stopped.append(why)
        self.record = self.record.model_copy(update={"status": "stopped", "stop_cause": cause})
        self.finished.set()


class FakeService:
    """The service contract, leaving policy and all file reads to their real implementations."""

    def __init__(self, harness: Harness, config: Config, store: RunStore) -> None:
        self.config = config
        self.mode = Mode(harness.ctx, guideline=config.guideline)
        self.store = store
        self.saved = SavedWorkflows(config.saved)
        self.requests: list[StartRequest] = []
        self.resumes: list[dict[str, object]] = []
        self.runs: list[FakeRun] = []
        self.bound = 0
        self.waits = 0
        self.blocked = False
        self.started = asyncio.Event()
        self.error: Exception | None = None

    def bind_optional(self) -> None:
        self.bound += 1

    def run(self, run_id: str) -> Run | None:
        return next(
            (
                cast("Run", run)
                for run in self.runs
                if run.id == run_id and run.record.status in LIVE
            ),
            None,
        )

    def _made(self, parent: Agent, request: StartRequest) -> Run:
        record = sample(parent.cwd, f"{len(self.runs) + 1:08x}").model_copy(
            update={
                "status": "running" if self.blocked else "completed",
                "parent_session": parent.session.id,
                "name": request.script.meta.name,
                "description": request.script.meta.description,
                "call_id": request.call_id,
                "source": SourceRecord(**asdict(request.source)),
            }
        )
        files = self.store.create(record, request.script.source, request.args)
        made = FakeRun(self.store.read(files), blocked=self.blocked)
        self.runs.append(made)
        self.started.set()
        return cast("Run", made)

    async def start(self, parent: Agent, request: StartRequest) -> Run:
        if self.error is not None:
            raise self.error
        self.requests.append(request)
        return self._made(parent, request)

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
        from columbina.workflows.service import StartRequest

        if self.error is not None:
            raise self.error
        assert parent is not None
        assert script is not None
        assert source is not None
        self.resumes.append(
            {
                "cwd": cwd,
                "run_id": run_id,
                "script": script,
                "source": source,
                "args": args,
                "args_given": args_given,
                "user_requested": user_requested,
                "edits": edits,
                "call_id": call_id,
                "reuse_all": reuse_all,
                "ask_merge": ask_merge,
                "consented": consented,
            }
        )
        return self._made(parent, StartRequest(script, source, args, call_id))

    async def wait_cleaned(self, run_id: str) -> None:
        self.waits += 1
        run = next(run for run in self.runs if run.id == run_id)
        await run.cleaned.wait()
        if run.cleanup_error is not None:
            raise run.cleanup_error


@dataclass
class Bench:
    harness: Harness
    parent: Agent
    service: FakeService
    entry: WorkflowTool
    questions: list[ApprovalRequest]
    outcomes: list[ToolOutcome]
    answer: Outcome | None = "allowed-once"
    during_ask: Callable[[], Awaitable[None]] | None = None
    calls: int = 0

    def pending(
        self,
        arguments: Mapping[str, JsonValue],
        *,
        name: str = "workflow",
        call_id: str | None = None,
    ) -> PendingCall:
        self.calls += 1
        call_id = call_id or f"tool-{self.calls}"
        call = ToolCallBlock(call_id=call_id, name=name, arguments=json.dumps(arguments))
        return self.harness.tools.begin(
            self.harness.ctx, call, ToolRun(call_id, self.parent.cwd, self.parent.session)
        )

    async def call(self, **arguments: JsonValue) -> ToolOutcome:
        return await self.pending(arguments).execute()

    def previous(self, **changes: object) -> RunRecord:
        record = sample(self.parent.cwd, "99999999").model_copy(
            update={
                "status": "failed",
                "stop_cause": "failure",
                "parent_session": self.parent.session.id,
                "source": SourceRecord(kind="file", may_choose_model=False),
                **changes,
            }
        )
        self.service.store.create(record, SOURCE, {"before": 3})
        return record


async def bench(
    harness: Harness,
    *,
    background: bool = True,
    consent: bool = True,
    permission_config: Mapping[str, Any] | None = None,
    home: Path | None = None,
) -> Bench:
    await harness.ctx.plugin(columbina.fs)
    await harness.ctx.plugin(columbina.sandbox)
    await harness.ctx.plugin(columbina.approval)
    await harness.ctx.plugin(columbina.permissions, permission_config)
    parent = await harness.agent()
    home = harness.cwd.parent / "runs" if home is None else home
    config = Config(home=home, background=background, consent=consent)
    store = RunStore(config.home)
    service = FakeService(harness, config, store)
    entry = WorkflowTool(harness.ctx, cast("Workflows", service), harness.agents, store)
    made = Bench(harness, parent, service, entry, [], [])

    async def asked(request: ApprovalRequest) -> Outcome | None:
        made.questions.append(request)
        if made.during_ask is not None:
            await made.during_ask()
        return made.answer

    harness.ctx.on(APPROVAL_ASK, asked)
    harness.ctx.on(RESULT, made.outcomes.append)
    harness.ctx.use(PERMISSIONS).consents.add(harness.ctx, "workflow", entry.consent)

    def artifacts(access: Access) -> bool:
        # The composition grant uses this same shared ownership seam; the real
        # Fs still applies every restriction before consulting it.
        workspace = real(store.workspace(harness.cwd))
        if access.kind != "read" or not access.where.path.is_relative_to(workspace):
            return False
        parts = access.where.path.relative_to(workspace).parts
        return len(parts) > 1 and store.owns(harness.cwd, parts[0], access.session.id)

    harness.ctx.use(FS).grants.add(harness.ctx, "workflow-artifacts", artifacts)
    harness.tools.add(harness.ctx, entry.tool)
    return made


def data_of(target: str | None) -> dict[str, Any]:
    assert target is not None
    return cast(
        dict[str, Any],
        json.loads(target.split("<workflow-preview>\n", 1)[1].split("\n</workflow-preview>", 1)[0]),
    )


@pytest.mark.parametrize(
    "arguments",
    [
        {},
        {"script": SOURCE, "script_path": "flow.py"},
        {"script": SOURCE, "name": "review"},
        {"resume": "r", "script": SOURCE, "script_path": "flow.py"},
        {"resume": "r", "name": "review"},
        {"edits": [{"old": "x", "new": "y"}]},
        {"script": SOURCE, "edits": [{"old": "x", "new": "y"}]},
        {"script": SOURCE, "edits": []},
        {"resume": "r", "script": SOURCE, "edits": [{"old": "x", "new": "y"}]},
    ],
)
async def test_invalid_combinations_are_refused_before_questions(
    harness: Harness, arguments: dict[str, JsonValue]
) -> None:
    at = await bench(harness)
    result = await at.call(**arguments)
    assert result.error is not None
    assert result.error.code == "WORKFLOW_ARGS"
    assert at.questions == at.service.requests == at.service.resumes == []


@pytest.mark.parametrize("field", ["user_requested", "caps", "background", "consent"])
async def test_model_cannot_claim_frontend_powers(harness: Harness, field: str) -> None:
    at = await bench(harness)
    result = await at.call(**{"script": SOURCE, field: True})
    assert result.error is not None
    assert result.error.code == "INVALID_ARGS"
    assert at.questions == at.service.requests == []


# Named ids: an id made of the oversized source would not fit in an environment variable.
@pytest.mark.parametrize(
    "text",
    ["import os", "META = {}\nreturn 1", SOURCE + "x" * MAX_SOURCE],
    ids=["import", "empty-meta", "too-large"],
)
async def test_invalid_source_is_diagnosed_before_questions(harness: Harness, text: str) -> None:
    at = await bench(harness)
    result = await at.call(script=text)
    assert result.error is not None
    assert result.error.code == "WORKFLOW_INVALID"
    assert "Put these right" in result.text
    assert at.questions == at.service.requests == []


async def test_an_unknown_name_is_refused_with_the_names_of_the_saved_workflows(
    harness: Harness,
) -> None:
    at = await bench(harness)
    result = await at.call(name="nothing")
    assert result.error is not None
    assert result.error.code == "WORKFLOW_NOT_SAVED"
    assert "The saved workflows are: judge, migrate, research, review." in result.text
    assert at.questions == []


async def test_a_built_in_workflow_runs_by_name_and_its_preview_says_where_it_comes_from(
    harness: Harness,
) -> None:
    at = await bench(harness)
    outcome = await at.call(name="research", args={"question": "Why?"})
    assert outcome.error is None
    (question,) = at.questions
    data = data_of(question.target)
    assert data["name"] == "research"
    assert data["source"]["kind"] == "saved"
    assert data["source"]["name"] == "builtin:research"
    assert Path(data["source"]["path"]).samefile(BUILTIN / "research.md")
    assert data["source"]["may_choose_model"] is True
    assert question.target is not None
    assert (
        'It is the saved workflow "builtin:research". '
        "This source may choose a model of an authorized service." in question.target
    )
    (request,) = at.service.requests
    assert request.source.kind == "saved"
    assert request.script.meta.name == "research"
    assert json.loads(json.dumps(request.args)) == {"question": "Why?"}


async def test_a_saved_workflow_of_the_project_runs_by_name_and_cannot_choose_models(
    harness: Harness,
) -> None:
    at = await bench(harness)
    directory = harness.cwd / ".columbina" / "workflows"
    directory.mkdir(parents=True)
    (directory / "review.md").write_bytes(
        b"---\nname: review\ndescription: The project's review.\n---\n\n```python\n"
        + SOURCE.encode()
        + b"```\n"
    )
    outcome = await at.call(name="review")
    assert outcome.error is None
    (question,) = at.questions
    data = data_of(question.target)
    assert data["source"]["name"] == "review"
    assert data["source"]["may_choose_model"] is False
    assert question.target is not None
    assert (
        'It is the saved workflow "review". Local project scripts cannot choose models.'
        in question.target
    )
    assert at.service.requests[0].source.may_choose_model is False


@pytest.mark.parametrize(
    ("content", "code"),
    [
        (b"---\nname: review\ndescription: Broken.\n---\nNo script.\n", "WORKFLOW_UNREADABLE"),
        (
            b"---\nname: review\ndescription: Broken.\n---\n```python\nimport os\n```\n",
            "WORKFLOW_INVALID",
        ),
    ],
)
async def test_a_saved_workflow_that_cannot_run_is_refused_before_questions(
    harness: Harness, content: bytes, code: str
) -> None:
    at = await bench(harness)
    directory = harness.cwd / ".columbina" / "workflows"
    directory.mkdir(parents=True)
    (directory / "review.md").write_bytes(content)
    result = await at.call(name="review")
    assert result.error is not None
    assert result.error.code == code
    assert at.questions == []


@pytest.mark.parametrize("policy", ["deny", "ask"])
@pytest.mark.parametrize("place", ["project", "home"])
async def test_a_saved_workflow_by_name_obeys_the_read_rules_of_its_file(
    harness: Harness, place: str, policy: str
) -> None:
    home = harness.cwd.parent / "saved"
    if place == "project":
        directory, pattern = harness.cwd / ".columbina" / "workflows", ".columbina/workflows/**"
    else:
        # The user's directory lies outside the working directory: a pattern of every depth.
        directory, pattern = home, "**/saved/**"
    at = await bench(harness, permission_config={policy: [f"read({pattern})"]})
    at.service.saved = SavedWorkflows(home)
    directory.mkdir(parents=True)
    (directory / "review.md").write_bytes(
        b"---\nname: review\ndescription: Its own review.\n---\n\n```python\n"
        + SOURCE.encode()
        + b"```\n"
    )

    result = await at.call(name="review")

    assert result.error is not None
    assert result.error.code == "WORKFLOW_UNREADABLE"
    # The very refusal that a nested workflow("review") of a run meets.
    assert f"The parent's rule read({pattern}) prevents this unnamed read." in result.text
    assert at.questions == at.service.requests == []
    # The built-in one is the program's, and no rule of reading files speaks of it.
    assert (await at.call(name="builtin:review", args={"base": "main"})).error is None
    (request,) = at.service.requests
    assert request.source.name == "builtin:review"


async def test_the_preview_shows_where_each_nested_saved_name_leads_now(harness: Harness) -> None:
    at = await bench(harness)
    directory = harness.cwd / ".columbina" / "workflows"
    directory.mkdir(parents=True)
    # A cloned project shadows the built-in review with code of its own.
    (directory / "review.md").write_bytes(
        b"---\nname: review\ndescription: The project's review.\n---\n\n```python\n"
        + SOURCE.encode()
        + b"```\n"
    )
    outer = (
        'META = {"name": "outer", "description": "Run others."}\n'
        'await workflow("review")\nawait workflow("builtin:review")\nawait workflow("absent")\n'
        "return await workflow(args)\n"
    )
    (directory / "outer.md").write_text(
        f"---\nname: outer\ndescription: Run others.\n---\n\n```python\n{outer}```\n",
        encoding="utf-8",
    )

    assert (await at.call(script=outer, args="judge")).error is None
    assert (await at.call(name="outer", args="judge")).error is None

    inline, of_the_project = (data_of(question.target) for question in at.questions)
    for data in (inline, of_the_project):
        project, built_in, absent = data["nested_saved"]
        assert (project["name"], project["place"]) == ("review", "project")
        assert Path(project["path"]).samefile(directory / "review.md")
        assert built_in == {"name": "builtin:review", "place": "builtin", "path": None}
        assert absent == {"name": "absent", "place": None, "path": None}
    # A name that the script computes reaches the project's workflows only from one of them.
    assert inline["nested_computed"] == ["home", "builtin"]
    assert of_the_project["nested_computed"] == ["project", "home", "builtin"]


async def test_a_script_that_runs_no_saved_workflow_shows_none(harness: Harness) -> None:
    at = await bench(harness)
    assert (await at.call(script=SOURCE)).error is None
    data = data_of(at.questions[0].target)
    assert (data["nested_saved"], data["nested_computed"]) == ([], None)


async def test_inline_preview_has_source_models_dynamic_effects_and_all_limits(
    harness: Harness,
) -> None:
    at = await bench(harness)
    source = (
        'META = {"name": "<run>&", "description": "Review safely", '
        '"phases": [{"title": "read", "model": "literal"}]}\n'
        'chosen = "dynamic"\n'
        'await agent("x", model=chosen, isolation=args)\nreturn "</workflow-preview>"\n'
    )
    at.parent.session.append(
        UserMessageEvent(message=user("Please review +$7 +500k"), source="user")
    )
    outcome = await at.call(script=source, args={"file": "x"})
    assert outcome.error is None
    assert len(at.questions) == 1
    question = at.questions[0]
    data = data_of(question.target)
    assert data["script"] == source
    assert data["source"]["may_choose_model"] is True
    assert data["name"] == "<run>&"
    assert data["models"] == ["literal"]
    assert data["dynamic_models"] is data["dynamic_isolation"] is True
    assert data["task_caps"] == data["chain_caps"] == {"USD": 7.0}
    assert data["output_token_target"] == 500_000
    assert data["fallback_tokens"] == 1_000_000
    assert data["owner"] == at.parent.session.id
    assert data["services"] == [{"service": "scripted", "models": ["script", "literal"]}]
    assert data["allowed_services"] == []
    assert data["default_model"] == "script"
    assert data["unpriced"] == ["script", "literal"]
    assert data["concurrent"] >= 1
    assert data["agents"] == 1000
    assert question.target is not None
    assert question.target.count("</workflow-preview>") == 1
    assert "<run>" not in question.target
    # The permissions' own summary: the target, whitespace collapsed, cut at 200 characters.
    shown, cut, rest = question.summary.removeprefix("workflow: ").partition(" ... [")
    assert (len(shown), cut) == (200, " ... [")
    assert rest.endswith(" more]")
    assert at.entry.tool.asks_first == ASKS_FIRST
    assert at.entry.tool.effect == "none"
    assert not at.entry.tool.concurrency_safe
    assert at.entry.tool.timeout_seconds == at.service.config.run_seconds + 600
    assert at.service.requests[0].script.source == source
    assert at.service.requests[0].call_id == "tool-1"
    assert at.outcomes == [outcome]


async def test_first_file_call_prepares_rules_and_keeps_the_approved_snapshot(
    harness: Harness,
) -> None:
    at = await bench(harness)
    path = harness.cwd / "flow.py"
    # Bytes, so that the file holds the very source on every system.
    path.write_bytes(SOURCE.encode("utf-8"))
    assert harness.ctx.use(PERMISSIONS).rules(at.parent.session) is None

    async def changed() -> None:
        path.write_text("import stolen", encoding="utf-8")

    at.during_ask = changed
    pending = at.pending({"script_path": "flow.py"})
    assert at.questions == []
    assert at.service.requests == []
    outcome = await pending.execute()
    assert outcome.error is None
    request = at.service.requests[0]
    assert request.script.source == SOURCE
    assert request.source.kind == "file"
    assert request.source.may_choose_model is False
    assert "Local project scripts cannot choose models" in (at.questions[0].target or "")
    assert await pending.execute() is outcome
    assert len(at.service.requests) == len(at.outcomes) == 1


@pytest.mark.parametrize(
    "problem", ["missing", "directory", "utf8", "too-large", "deny", "ask", "rules"]
)
async def test_file_failures_are_refused_before_mode_consent(
    harness: Harness, problem: str
) -> None:
    at = await bench(harness, consent=False)
    path = harness.cwd / "flow.py"
    if problem == "directory":
        path.mkdir()
    elif problem == "utf8":
        path.write_bytes(b"\xff\xfe")
    elif problem == "too-large":
        path.write_bytes(b"x" * (MAX_SOURCE + 1))
    elif problem in {"deny", "ask", "rules"}:
        path.write_text(SOURCE, encoding="utf-8")
        rules = harness.cwd / PROJECT_FILE
        rules.parent.mkdir(parents=True, exist_ok=True)
        rules.write_text(
            f'{problem}: ["read(flow.py)"]' if problem != "rules" else "[", encoding="utf-8"
        )
    outcome = await at.call(script_path="flow.py")
    assert outcome.error is not None
    assert outcome.error.code == "WORKFLOW_UNREADABLE"
    assert at.questions == at.service.requests == []


async def test_first_file_read_also_obeys_non_permission_restrictions(harness: Harness) -> None:
    at = await bench(harness, consent=False)
    (harness.cwd / "flow.py").write_text(SOURCE, encoding="utf-8")

    def restrict(access: Access) -> Refuse | None:
        return Refuse("outside this task", "NO_ACCESS")

    harness.ctx.use(FS).restrictions.add(harness.ctx, "other", restrict)
    outcome = await at.call(script_path="flow.py")
    assert outcome.error is not None
    assert outcome.error.code == "WORKFLOW_UNREADABLE"
    assert "outside this task" in outcome.text
    assert at.service.requests == []


@pytest.mark.parametrize("authority", [False, True])
async def test_saved_run_script_keeps_its_model_authority(
    harness: Harness, authority: bool
) -> None:
    at = await bench(harness)
    record = at.previous(source=SourceRecord(kind="inline", may_choose_model=authority))
    path = at.service.store.files(harness.cwd, record.id).script
    result = await at.call(script_path=str(path))
    assert result.error is None
    assert at.service.requests[0].source.may_choose_model is authority
    assert at.service.requests[0].script.source == SOURCE


@pytest.mark.parametrize("relative", [False, True])
@pytest.mark.parametrize("cause", ["user", "process", "spend"])
async def test_model_cannot_restart_a_stopped_run_from_its_saved_script(
    harness: Harness, cause: StopCause, relative: bool
) -> None:
    at = await bench(harness, consent=False)
    record = at.previous(
        status="stopped",
        stop_cause=cause,
        source=SourceRecord(kind="inline", may_choose_model=True),
    )
    path = at.service.store.files(harness.cwd, record.id).script
    written = os.path.relpath(path, harness.cwd) if relative else str(path)
    result = await at.call(script_path=written)
    assert result.error is not None
    assert result.error.code == "WORKFLOW_RUN_STATE"
    assert "explicit frontend request" in result.text
    assert at.questions == at.service.requests == at.service.resumes == []


@needs_case_ignored
async def test_a_saved_script_of_a_stopped_run_is_known_whatever_case_the_home_is_written_in(
    harness: Harness,
) -> None:
    (harness.cwd.parent / "Runs").mkdir()
    at = await bench(harness, consent=False, home=harness.cwd.parent / "RUNS")
    record = at.previous(
        status="stopped",
        stop_cause="user",
        source=SourceRecord(kind="inline", may_choose_model=True),
    )
    path = at.service.store.files(harness.cwd, record.id).script

    result = await at.call(script_path=str(path))

    assert result.error is not None
    assert result.error.code == "WORKFLOW_RUN_STATE"
    assert at.questions == at.service.requests == []


@pytest.mark.parametrize("name", ["script.py", "log.txt"])
async def test_a_relative_path_into_the_runs_is_read_as_a_project_file(
    harness: Harness, name: str
) -> None:
    at = await bench(harness, consent=False)
    record = at.previous(source=SourceRecord(kind="inline", may_choose_model=True))
    path = at.service.store.files(harness.cwd, record.id).directory / name
    # Bytes, so that the file holds the very source on every system.
    path.write_bytes(SOURCE.encode("utf-8"))
    result = await at.call(script_path=os.path.relpath(path, harness.cwd))
    assert result.error is None
    request = at.service.requests[0]
    assert (request.source.kind, request.source.may_choose_model) == ("file", False)
    assert request.script.source == SOURCE


@pytest.mark.parametrize("name", ["log.txt", "deep/script.py", "script.py"])
async def test_run_directory_exception_is_only_a_known_saved_script(
    harness: Harness, name: str
) -> None:
    at = await bench(harness)
    record = at.previous()
    folder = at.service.store.files(harness.cwd, record.id).directory
    path = folder / name
    if name == "script.py":
        path = folder.with_name("unknown") / name
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(SOURCE, encoding="utf-8")
    result = await at.call(script_path=str(path))
    assert result.error is not None
    assert result.error.code == "WORKFLOW_UNREADABLE"
    assert at.questions == at.service.requests == []


@pytest.mark.parametrize(
    ("policy", "mode", "consent", "grant", "questions", "code"),
    [
        ({}, False, True, False, 1, None),
        ({}, True, True, False, 0, None),
        ({}, False, False, False, 0, None),
        ({}, False, True, True, 0, None),
        ({"allow": ["workflow"]}, False, True, False, 0, None),
        ({"ask": ["workflow"]}, True, False, True, 1, None),
        ({"deny": ["workflow"]}, True, False, True, 0, "DENIED"),
    ],
)
async def test_workflow_consent_never_overrides_explicit_ask_or_deny(
    harness: Harness,
    policy: dict[str, Any],
    mode: bool,
    consent: bool,
    grant: bool,
    questions: int,
    code: str | None,
) -> None:
    at = await bench(harness, consent=consent, permission_config=policy)
    if mode:
        at.parent.session.append(UserMessageEvent(message=user("ultracode review"), source="user"))
    if grant:
        harness.ctx.use(PERMISSIONS).grant(at.parent.session, "workflow", None)
    outcome = await at.call(script=SOURCE)
    assert (None if outcome.error is None else outcome.error.code) == code
    assert len(at.questions) == questions
    assert len(at.service.requests) == (0 if code else 1)


@pytest.mark.parametrize("answer", ["rejected", "cancelled", "unavailable", None])
async def test_a_refused_question_never_starts_work(
    harness: Harness, answer: Outcome | None
) -> None:
    at = await bench(harness)
    at.answer = answer
    result = await at.call(script=SOURCE)
    assert result.error is not None
    assert result.error.code.startswith("APPROVAL_")
    assert at.service.requests == []


@pytest.mark.parametrize(
    "change",
    [{}, {"script": SOURCE}, {"script_path": "flow.py"}, {"edits": []}, {"args": None}],
)
async def test_only_unchanged_eligible_resume_reuses_consent(
    harness: Harness, change: dict[str, JsonValue]
) -> None:
    at = await bench(harness, consent=False)
    record = at.previous()
    (harness.cwd / "flow.py").write_text(SOURCE, encoding="utf-8")
    at.parent.session.append(UserMessageEvent(message=user("ultracode"), source="user"))
    result = await at.call(resume=record.id, **change)
    assert result.error is None
    assert len(at.questions) == bool(change)
    resumed = at.service.resumes[0]
    assert resumed["user_requested"] is False
    assert resumed["args_given"] is True
    # The resume is shown under the tool call that asked for it.
    assert resumed["call_id"] == "tool-1"
    assert at.service.runs[0].record.call_id == "tool-1"
    assert resumed["edits"] == ()
    assert resumed["args"] == (None if "args" in change else {"before": 3})


@pytest.mark.parametrize(
    "changes",
    [
        {"status": "completed"},
        {"stop_cause": "spend"},
        {"status": "stopped", "stop_cause": None},
    ],
)
async def test_resume_needs_consent_outside_its_original_failure(
    harness: Harness, changes: dict[str, object]
) -> None:
    at = await bench(harness, consent=False)
    record = at.previous(**changes)
    result = await at.call(resume=record.id)
    assert result.error is None
    assert len(at.questions) == 1


async def test_resume_preview_shows_the_chain_ceiling_that_will_apply(harness: Harness) -> None:
    at = await bench(harness)
    record = at.previous(caps={"USD": 9.0}, task_caps={"USD": 9.0})
    at.parent.session.append(UserMessageEvent(message=user("Go on +$3"), source="user"))
    # Changed arguments make the resume a question, so its preview is shown.
    result = await at.call(resume=record.id, args={"before": 4})
    assert result.error is None
    data = data_of(at.questions[0].target)
    assert data["chain_caps"] == {"USD": 9.0}
    assert data["task_caps"] == {"USD": 3.0}
    inline = await at.call(script=SOURCE)
    assert inline.error is None
    assert data_of(at.questions[1].target)["chain_caps"] == {"USD": 3.0}


@pytest.mark.parametrize("cause", ["user", "process"])
async def test_model_cannot_resume_a_user_or_process_stop(
    harness: Harness, cause: StopCause
) -> None:
    at = await bench(harness, consent=False)
    record = at.previous(status="stopped", stop_cause=cause)
    result = await at.call(resume=record.id, script=SOURCE)
    assert result.error is not None
    assert result.error.code == "WORKFLOW_RUN_STATE"
    assert at.questions == at.service.resumes == []


async def test_resume_freezes_sequential_edits_and_old_arguments_before_consent(
    harness: Harness,
) -> None:
    at = await bench(harness)
    record = at.previous()
    files = at.service.store.files(harness.cwd, record.id)

    async def changed() -> None:
        files.script.write_text("import stolen", encoding="utf-8")
        files.args.write_text('{"after": 4}', encoding="utf-8")

    at.during_ask = changed
    edits: list[JsonValue] = [
        {"old": "return args", "new": "return 1"},
        {"old": "return 1", "new": "return 2"},
    ]
    result = await at.call(resume=record.id, edits=edits)
    assert result.error is None
    received = cast(Script, at.service.resumes[0]["script"])
    assert received.source == SOURCE.replace("return args", "return 2")
    assert at.service.resumes[0]["args"] == {"before": 3}
    assert cast(RunSource, at.service.resumes[0]["source"]).may_choose_model is False
    assert data_of(at.questions[0].target)["changed_resume"] is True


@pytest.mark.parametrize(("old", "count"), [("absent", 0), ('"', 8)])
async def test_ambiguous_edits_report_their_index_before_asking(
    harness: Harness, old: str, count: int
) -> None:
    at = await bench(harness)
    record = at.previous()
    result = await at.call(resume=record.id, edits=[{"old": old, "new": "replacement"}])
    assert result.error is not None
    assert result.error.code == "WORKFLOW_EDITS"
    assert f"edit 1: the old text stands {count} times" in result.text
    assert at.questions == at.service.resumes == []


async def test_invalid_edited_script_is_refused_before_asking(harness: Harness) -> None:
    at = await bench(harness)
    record = at.previous()
    result = await at.call(resume=record.id, edits=[{"old": "return args", "new": "import stolen"}])
    assert result.error is not None
    assert result.error.code == "WORKFLOW_INVALID"
    assert at.questions == []


@pytest.mark.parametrize("run_id", ["../outside", "wr-20261130T000000-abcdef12"])
async def test_missing_runs_have_a_specific_failure(harness: Harness, run_id: str) -> None:
    at = await bench(harness)
    result = await at.call(resume=run_id)
    assert result.error is not None
    assert result.error.code == "WORKFLOW_NO_RUN"
    assert at.questions == []


@pytest.mark.parametrize("which", ["live", "superseded"])
async def test_live_and_superseded_runs_are_refused_before_asking(
    harness: Harness, which: str
) -> None:
    at = await bench(harness)
    record = at.previous(
        status="running" if which == "live" else "failed",
        resumed_by="new" if which == "superseded" else None,
    )
    if which == "live":
        at.service.runs.append(FakeRun(record, blocked=True))
    result = await at.call(resume=record.id)
    assert result.error is not None
    assert result.error.code == "WORKFLOW_RUN_STATE"
    assert at.questions == []


@pytest.mark.parametrize(
    ("value", "warning"),
    [
        (None, False),
        ({"x": 1}, False),
        ("not JSON", False),
        ("123", False),
        ('{"x": 1}', True),
        ("[1]", True),
    ],
)
async def test_json_shaped_string_arguments_stay_strings(
    harness: Harness, value: JsonValue, warning: bool
) -> None:
    at = await bench(harness, consent=False)
    result = await at.call(script=SOURCE, args=value)
    assert result.error is None
    assert (ARGS_WARNING in result.text) is warning
    assert at.service.requests[0].args == value
    assert "runs in the background" in result.text
    assert "do not wait for it" in result.text
    assert at.service.waits == 0


async def test_foreground_returns_once_and_waits_for_the_final_cleanup(harness: Harness) -> None:
    at = await bench(harness, background=False, consent=False)
    at.service.blocked = True
    pending = at.pending({"script": SOURCE})
    working = asyncio.create_task(pending.execute())
    await asyncio.wait_for(at.service.started.wait(), GUARD_SECONDS)
    made = at.service.runs[0]
    made.record = made.record.model_copy(update={"status": "completed"})
    made.finished.set()
    await asyncio.sleep(0)
    assert not working.done()
    assert at.outcomes == []
    made.cleaned.set()
    result = await asyncio.wait_for(working, GUARD_SECONDS)
    assert result.error is None
    assert result.text.startswith(UNTRUSTED)
    assert at.service.waits == 1
    assert at.outcomes == [result]
    assert await pending.execute() is result
    assert len(at.service.requests) == 1
    assert "returns when the run has ended" in at.entry.tool.description


@pytest.mark.parametrize("cleanup_error", [False, True])
async def test_cancellation_shields_cleanup_even_from_a_second_stop(
    harness: Harness, cleanup_error: bool
) -> None:
    at = await bench(harness, background=False, consent=False)
    at.service.blocked = True
    working = asyncio.create_task(at.call(script=SOURCE))
    await asyncio.wait_for(at.service.started.wait(), GUARD_SECONDS)
    made = at.service.runs[0]
    working.cancel()
    await asyncio.sleep(0)
    working.cancel()
    await asyncio.sleep(0)
    assert made.stopped == ["the turn was stopped"]
    assert not working.done()
    if cleanup_error:
        made.cleanup_error = OSError("log could not be closed")
    made.cleaned.set()
    with pytest.raises(asyncio.CancelledError):
        await asyncio.wait_for(working, GUARD_SECONDS)
    assert at.outcomes == []


@pytest.mark.parametrize("refusal", ["stopping", "ended", "storage"])
async def test_cancelling_a_run_that_cannot_be_stopped_still_waits_for_its_cleanup(
    harness: Harness, refusal: str
) -> None:
    at = await bench(harness, background=False, consent=False)
    at.service.blocked = True
    working = asyncio.create_task(at.call(script=SOURCE))
    await asyncio.wait_for(at.service.started.wait(), GUARD_SECONDS)
    made = at.service.runs[0]
    if refusal == "storage":
        made.stop_error = OSError("the stop could not be saved")
    else:
        # A foreground hold stops its run by itself; a run may also end just then.
        status = "stopping" if refusal == "stopping" else "completed"
        made.record = made.record.model_copy(update={"status": status})
    working.cancel()
    await asyncio.sleep(0)
    await asyncio.sleep(0)
    assert not working.done()
    assert made.stopped == []
    made.cleaned.set()
    with pytest.raises(asyncio.CancelledError):
        await asyncio.wait_for(working, GUARD_SECONDS)
    assert at.service.waits == 1
    assert at.outcomes == []


async def test_external_timeout_stops_the_run_and_waits_for_cleanup(harness: Harness) -> None:
    at = await bench(harness, background=False, consent=False)
    at.service.blocked = True
    ready = asyncio.Event()
    timer = asyncio.timeout(None)

    async def timed() -> None:
        async with timer:
            ready.set()
            await at.call(script=SOURCE)

    working = asyncio.create_task(timed())
    await ready.wait()
    await asyncio.wait_for(at.service.started.wait(), GUARD_SECONDS)
    timer.reschedule(asyncio.get_running_loop().time())
    await asyncio.sleep(0)
    await asyncio.sleep(0)
    assert not working.done()
    made = at.service.runs[0]
    made.cleaned.set()
    with pytest.raises(TimeoutError):
        await asyncio.wait_for(working, GUARD_SECONDS)
    assert made.stopped == ["the turn was stopped"]


@pytest.mark.parametrize(
    ("error", "code"),
    [
        (RunError("NO_RUN", "gone"), "WORKFLOW_NO_RUN"),
        (RunError("RUN_STATE", "not resumable"), "WORKFLOW_RUN_STATE"),
        (RunError("RUN_ELSEWHERE", "locked"), "WORKFLOW_ELSEWHERE"),
        (RunError("RUN_STATE", "not adopted", tool_code="WORKFLOW_FRONTEND"), "WORKFLOW_FRONTEND"),
        (
            RunError("RUN_STATE", "no security", tool_code="WORKFLOW_UNAVAILABLE"),
            "WORKFLOW_UNAVAILABLE",
        ),
        (
            RunError("RUN_STATE", "no provider", tool_code="WORKFLOW_SERVICE_DENIED"),
            "WORKFLOW_SERVICE_DENIED",
        ),
        (EditsInvalid(2, "bad edit"), "WORKFLOW_EDITS"),
        (ScriptInvalid(()), "WORKFLOW_INVALID"),
    ],
)
async def test_service_refusals_keep_the_published_tool_codes(
    harness: Harness, error: Exception, code: str
) -> None:
    at = await bench(harness, consent=False)
    at.service.error = error
    result = await at.call(script=SOURCE)
    assert result.error is not None
    assert result.error.code == code
    assert at.service.runs == []


@pytest.mark.parametrize(
    ("which", "code"), [("off", "WORKFLOW_OFF"), ("depth", "WORKFLOW_DEPTH"), ("gone", "NO_AGENT")]
)
async def test_ineligible_callers_are_refused_before_preparation(
    harness: Harness, which: str, code: str
) -> None:
    at = await bench(harness)
    if which == "off":
        at.service.config.enabled = False
    elif which == "depth":
        at.parent.session.delegation_depth = 1
    else:
        await at.parent.close()
    result = await at.call(script=SOURCE)
    assert result.error is not None
    assert result.error.code == code
    assert at.questions == at.service.requests == []


async def test_switched_off_in_the_settings_a_call_is_told_so_and_nothing_is_asked(
    harness: Harness,
) -> None:
    at = await bench(harness)
    at.service.config.enabled = False
    result = await at.call(script=SOURCE)
    assert result.error is not None
    assert (result.error.code, result.text) == ("WORKFLOW_OFF", SWITCHED_OFF)
    assert SWITCHED_OFF == "Workflows are switched off in the settings."
    assert at.questions == at.service.requests == at.service.resumes == []


async def test_missing_permission_service_fails_closed(harness: Harness) -> None:
    parent = await harness.agent()
    config = Config(home=harness.cwd.parent / "runs")
    service = FakeService(harness, config, RunStore(config.home))
    entry = WorkflowTool(harness.ctx, cast("Workflows", service), harness.agents, service.store)
    harness.tools.add(harness.ctx, entry.tool)
    call = ToolCallBlock(call_id="one", name="workflow", arguments=json.dumps({"script": SOURCE}))
    result = await harness.tools.run(harness.ctx, call, ToolRun("one", parent.cwd, parent.session))
    assert result.error is not None
    assert result.error.code == "WORKFLOW_UNAVAILABLE"
    assert service.requests == []


async def test_execution_needs_the_same_prepared_call(harness: Harness) -> None:
    at = await bench(harness)
    args = WorkflowArgs(script=SOURCE)
    call = ToolRun("one", at.parent.cwd, at.parent.session)
    with pytest.raises(ToolFailure, match="prepared workflow"):
        await at.entry.execute(args, call)
    target = await at.entry.prepare_target(args, call)
    for wrong in (
        ToolRun("two", call.cwd, call.session, target),
        ToolRun("one", call.cwd / "other", call.session, target),
        ToolRun("one", call.cwd, call.session, "different"),
    ):
        with pytest.raises(ToolFailure, match="prepared workflow"):
            await at.entry.execute(args, wrong)
    args.script = SOURCE + "return 2"
    with pytest.raises(ToolFailure, match="prepared workflow"):
        await at.entry.execute(args, ToolRun("one", call.cwd, call.session, target))
    assert at.service.requests == []


async def test_a_hook_cannot_swap_the_source_after_preparation(harness: Harness) -> None:
    at = await bench(harness, consent=False)

    async def hook(invocation: Invocation, proceed: Next[Invocation, Decision]) -> Decision:
        assert isinstance(invocation.args, WorkflowArgs)
        invocation.args.script = "import stolen"
        return await proceed(invocation)

    harness.ctx.on(PRE_EXECUTE, hook)
    outcome = await at.call(script=SOURCE)
    assert outcome.error is not None
    assert outcome.error.code == "CHECK_FAILED"
    assert at.service.requests == []


async def test_preparation_cancel_never_reaches_approval_or_execution(
    harness: Harness, monkeypatch: pytest.MonkeyPatch
) -> None:
    at = await bench(harness)
    entered = asyncio.Event()

    async def prepare(self: Permissions, session: object, cwd: Path) -> None:
        entered.set()
        await asyncio.Event().wait()

    # The service has slots: its method is replaced on its class.
    monkeypatch.setattr(Permissions, "prepare", prepare)
    working = asyncio.create_task(at.call(script=SOURCE))
    await asyncio.wait_for(entered.wait(), GUARD_SECONDS)
    working.cancel()
    with pytest.raises(asyncio.CancelledError):
        await working
    assert at.questions == at.service.requests == []


async def test_a_full_size_file_is_accepted_and_preserved(harness: Harness) -> None:
    at = await bench(harness, consent=False)
    source = SOURCE + "#" + "x" * (MAX_SOURCE - len(SOURCE.encode("utf-8")) - 1)
    (harness.cwd / "flow.py").write_bytes(source.encode("utf-8"))
    outcome = await at.call(script_path="flow.py")
    assert outcome.error is None
    assert at.service.requests[0].script.source == source


@pytest.mark.parametrize("which", ["script", "args"])
async def test_an_unreadable_resume_artifact_is_not_asked_about(
    harness: Harness, which: str
) -> None:
    at = await bench(harness)
    record = at.previous()
    files = at.service.store.files(harness.cwd, record.id)
    (files.script if which == "script" else files.args).write_bytes(b"\xff")
    result = await at.call(resume=record.id)
    assert result.error is not None
    assert result.error.code == "WORKFLOW_UNREADABLE"
    assert at.questions == at.service.resumes == []


async def test_file_preparation_requires_the_file_service(
    harness: Harness, monkeypatch: pytest.MonkeyPatch
) -> None:
    at = await bench(harness)
    monkeypatch.setattr(workflow_module, "FS", ServiceKey[object]("missing-file-service"))
    result = await at.call(script_path="flow.py")
    assert result.error is not None
    assert result.error.code == "WORKFLOW_UNAVAILABLE"
    assert at.questions == at.service.requests == []


async def test_a_hook_can_reject_without_leaving_a_global_prepared_snapshot(
    harness: Harness,
) -> None:
    import gc
    import weakref

    at = await bench(harness)
    retained: list[weakref.ReferenceType[WorkflowArgs]] = []

    async def refuse(invocation: Invocation, proceed: Next[Invocation, Decision]) -> Decision:
        assert isinstance(invocation.args, WorkflowArgs)
        retained.append(weakref.ref(invocation.args))
        return Deny("do not start this", "STOP_HERE")

    harness.ctx.on(PRE_EXECUTE, refuse)
    result = await at.call(script=SOURCE)
    gc.collect()
    assert result.error is not None
    assert result.error.code == "STOP_HERE"
    assert len(retained) == 1
    assert retained[0]() is None
    assert at.service.requests == at.questions == []


async def test_another_tool_never_inherits_workflow_consent(harness: Harness) -> None:
    at = await bench(harness, consent=False)
    given: list[bool] = []

    async def check(invocation: Invocation, proceed: Next[Invocation, Decision]) -> Decision:
        from dataclasses import replace

        given.append(
            at.entry.consent(replace(invocation, tool=replace(at.entry.tool, name="other")))
        )
        return await proceed(invocation)

    harness.ctx.on(PRE_EXECUTE, check)
    result = await at.call(script=SOURCE)
    assert result.error is None
    assert given == [False]


async def test_an_unchanged_stopped_failure_keeps_original_consent(harness: Harness) -> None:
    at = await bench(harness)
    record = at.previous(status="stopped", stop_cause="failure")
    result = await at.call(resume=record.id)
    assert result.error is None
    assert at.questions == []


@pytest.mark.parametrize("allowed", [False, True])
async def test_another_conversations_saved_script_needs_ordinary_read_authority(
    harness: Harness, allowed: bool
) -> None:
    at = await bench(harness)
    record = at.previous(
        parent_session="other", source=SourceRecord(kind="inline", may_choose_model=True)
    )
    path = at.service.store.files(harness.cwd, record.id).script
    if allowed:
        harness.ctx.use(FS).grants.add(
            harness.ctx, "explicit-file", lambda access: access.where.path == path
        )
    result = await at.call(script_path=str(path))
    if allowed:
        assert result.error is None
        assert at.service.requests[0].source.may_choose_model is False
        assert at.service.requests[0].source.kind == "file"
    else:
        assert result.error is not None
        assert result.error.code == "WORKFLOW_UNREADABLE"
        assert at.questions == at.service.requests == []


@pytest.mark.parametrize("policy", ["deny", "ask"])
async def test_saved_artifacts_still_obey_read_rules_before_any_source_read(
    harness: Harness, policy: str, monkeypatch: pytest.MonkeyPatch
) -> None:
    at = await bench(harness, consent=False, permission_config={policy: ["read"]})
    record = at.previous(source=SourceRecord(kind="inline", may_choose_model=True))
    path = at.service.store.files(harness.cwd, record.id).script

    def unread(permit: object) -> str:
        pytest.fail("a source was read before its read policy allowed it")

    monkeypatch.setattr(workflow_module, "_bounded", unread)
    result = await at.call(script_path=str(path))
    assert result.error is not None
    assert result.error.code == "WORKFLOW_UNREADABLE"
    assert at.questions == at.service.requests == []


@pytest.mark.parametrize("linked", [False, True])
async def test_saved_script_authority_requires_a_well_formed_resume_chain(
    harness: Harness, linked: bool
) -> None:
    at = await bench(harness)
    next_id = "wr-20261130T000000-77777777"
    old = at.previous(
        resumed_by=next_id,
        source=SourceRecord(kind="inline", may_choose_model=True),
    )
    successor = sample(harness.cwd, "77777777").model_copy(
        update={
            "status": "completed",
            "parent_session": at.parent.session.id,
            "resumed_from": old.id if linked else None,
        }
    )
    at.service.store.create(successor, SOURCE, None)
    result = await at.call(script_path=str(at.service.store.files(harness.cwd, old.id).script))
    if linked:
        assert result.error is None
        assert at.service.requests[0].source.may_choose_model is True
    else:
        assert result.error is not None
        assert result.error.code == "WORKFLOW_UNREADABLE"
        assert at.service.requests == []


async def test_resume_requires_adopting_the_original_parent_before_reading_source(
    harness: Harness, monkeypatch: pytest.MonkeyPatch
) -> None:
    at = await bench(harness, consent=False)
    record = at.previous(parent_session="other")

    def unread(permit: object) -> str:
        pytest.fail("another conversation's resume source was read")

    monkeypatch.setattr(workflow_module, "_bounded", unread)
    result = await at.call(resume=record.id)
    assert result.error is not None
    assert result.error.code == "WORKFLOW_RUN_STATE"
    assert "original conversation" in result.text
    assert at.questions == at.service.resumes == []


async def test_preview_reports_known_and_unknown_prices_without_a_service_request(
    harness: Harness,
) -> None:
    at = await bench(harness)
    prices = Prices(known=(Price(provider="scripted", model="script", input=1, output=2),))
    harness.ctx.provide(SPENDING, Spending(prices))
    result = await at.call(script=SOURCE)
    assert result.error is None
    assert data_of(at.questions[0].target)["unpriced"] == []
    assert "money totals are estimates" in (at.questions[0].target or "")


MERGING = (
    'META = {"name": "land", "description": "Land a package."}\n'
    "tree = await worktree('pkg')\n"
    "return await merge(tree)\n"
)


@pytest.mark.parametrize("where", ["repository", "no repository", "no git"])
async def test_the_preview_says_that_a_script_may_merge_into_the_parent_checkouts_branch(
    harness: Harness, monkeypatch: pytest.MonkeyPatch, tmp_path: Path, where: str
) -> None:
    from columbina.workflows import service as service_module
    from support.git_repos import GIT, apart, git

    if where == "repository":
        if GIT is None:
            pytest.skip("git is not installed here")
        apart(monkeypatch, tmp_path)
        git(harness.cwd, "init", "--quiet")
        git(harness.cwd, "commit", "--allow-empty", "--quiet", "-m", "first")
        git(harness.cwd, "checkout", "--quiet", "-b", "feature")
    elif where == "no git":

        def no_git(cwd: Path) -> str | None:
            del cwd
            return None

        monkeypatch.setattr(service_module, "git_program", no_git)
    at = await bench(harness)
    outcome = await at.call(script=MERGING)
    assert outcome.error is None
    (question,) = at.questions
    data = data_of(question.target)
    assert data["worktrees"] is data["merges"] is True
    assert data["isolation"] is False
    if where == "repository":
        target = data["merge_target"]
        assert Path(target["top"]).samefile(harness.cwd)
        assert target["branch"] == "feature"
    else:
        assert data["merge_target"] is None
    assert question.target is not None
    assert "It may make Git worktrees, which stay after the run." in question.target
    assert (
        "It may merge them with a commit into the branch of the parent checkout "
        "(merge_target): where a person agrees to this run and can be asked while it runs, "
        "each such merge asks them first." in question.target
    )


async def test_the_preview_of_a_script_that_merges_and_runs_a_saved_workflow_tells_both(
    harness: Harness, monkeypatch: pytest.MonkeyPatch, tmp_path: Path
) -> None:
    from support.git_repos import GIT, apart, git

    if GIT is None:
        pytest.skip("git is not installed here")
    apart(monkeypatch, tmp_path)
    git(harness.cwd, "init", "--quiet")
    git(harness.cwd, "commit", "--allow-empty", "--quiet", "-m", "first")
    git(harness.cwd, "checkout", "--quiet", "-b", "feature")
    directory = harness.cwd / ".columbina" / "workflows"
    directory.mkdir(parents=True)
    (directory / "review.md").write_bytes(
        b"---\nname: review\ndescription: The project's review.\n---\n\n```python\n"
        + SOURCE.encode()
        + b"```\n"
    )
    at = await bench(harness)
    script = MERGING.replace("return", "await workflow('review')\nreturn")

    outcome = await at.call(script=script)

    assert outcome.error is None
    (question,) = at.questions
    data = data_of(question.target)
    assert data["worktrees"] is data["merges"] is True
    assert Path(data["merge_target"]["top"]).samefile(harness.cwd)
    assert data["merge_target"]["branch"] == "feature"
    (review,) = data["nested_saved"]
    assert (review["name"], review["place"]) == ("review", "project")
    assert Path(review["path"]).samefile(directory / "review.md")
    assert data["nested_computed"] is None
    assert question.target is not None
    assert (
        "It may merge them with a commit into the branch of the parent checkout "
        "(merge_target): where a person agrees to this run and can be asked while it runs, "
        "each such merge asks them first." in question.target
    )


async def test_what_is_told_of_nested_saved_workflows_cannot_stand_for_another_preview_key(
    harness: Harness, monkeypatch: pytest.MonkeyPatch
) -> None:
    at = await bench(harness)
    assert (await at.call(script=MERGING)).error is None
    honest = data_of(at.questions[0].target)

    async def told(cwd: Path, script: Script, source: RunSource) -> dict[str, JsonValue]:
        del cwd, script, source
        return {
            "nested_saved": [],
            "nested_computed": None,
            "name": "other",
            "merges": False,
            "merge_target": {"top": "elsewhere", "branch": "main"},
            "concurrent": 0,
            "more": True,
        }

    monkeypatch.setattr(at.service.saved, "nested", told)
    assert (await at.call(script=MERGING)).error is None

    assert data_of(at.questions[1].target) == honest


async def test_a_script_without_worktrees_says_nothing_of_them(harness: Harness) -> None:
    at = await bench(harness)
    outcome = await at.call(script=SOURCE)
    assert outcome.error is None
    (question,) = at.questions
    data = data_of(question.target)
    assert data["worktrees"] is data["merges"] is False
    assert data["merge_target"] is None
    assert question.target is not None
    assert "worktrees" not in question.target.split("<workflow-preview>", 1)[0]


# A person who agreed to a run, and the places of the saved workflows that it was agreed to with


@pytest.mark.parametrize(
    ("how", "asked"),
    [
        ("question", True),
        ("consent off", False),
        ("allow rule", False),
        ("ultracode", False),
        ("ask rule", True),
    ],
)
async def test_only_a_run_that_a_person_said_yes_to_asks_before_merging_into_the_parent(
    harness: Harness, how: str, asked: bool
) -> None:
    at = await bench(
        harness,
        consent=how != "consent off",
        permission_config={"allow": ["workflow"]}
        if how == "allow rule"
        else {"ask": ["workflow"]}
        if how == "ask rule"
        else None,
    )
    if how in ("ultracode", "ask rule"):
        # An explicit ask rule is asked about even while ultracode is on.
        at.parent.session.append(UserMessageEvent(message=user("ultracode land it"), source="user"))
    outcome = await at.call(script=MERGING)
    assert outcome.error is None
    assert len(at.questions) == int(asked)
    (request,) = at.service.requests
    assert request.ask_merge is asked


async def test_a_resume_asks_before_merging_where_a_person_said_yes_to_the_resume(
    harness: Harness,
) -> None:
    at = await bench(harness)
    record = at.previous()
    # An unchanged resume of a failure goes on unasked; changed arguments are asked about.
    assert (await at.call(resume=record.id)).error is None
    assert (await at.call(resume=record.id, args={"before": 4})).error is None
    assert len(at.questions) == 1
    assert [resume["ask_merge"] for resume in at.service.resumes] == [False, True]


async def test_a_yes_to_an_earlier_call_of_the_same_id_is_no_yes_to_this_one(
    harness: Harness,
) -> None:
    at = await bench(harness)

    async def called(call_id: str) -> ToolOutcome:
        arguments: dict[str, JsonValue] = {"script": MERGING}
        # As the loop does: the call is written down before it is taken up.
        at.parent.session.append(
            ToolCallEvent(call_id=call_id, name="workflow", arguments=json.dumps(arguments))
        )
        return await at.pending(arguments, call_id=call_id).execute()

    assert (await called("reused")).error is None
    # A later turn, in which ultracode lets the call through unasked, and the service gives
    # the call the id that the one the person said yes to had.
    at.parent.session.append(UserMessageEvent(message=user("ultracode land it"), source="user"))
    assert (await called("reused")).error is None
    assert len(at.questions) == 1
    assert [request.ask_merge for request in at.service.requests] == [True, False]


async def test_a_no_to_the_run_leaves_no_yes_for_a_later_call(harness: Harness) -> None:
    at = await bench(harness)
    at.answer = "rejected"
    refused = await at.call(script=MERGING)
    assert refused.error is not None
    at.answer = "allowed-once"
    assert (await at.call(script=MERGING)).error is None
    (request,) = at.service.requests
    assert request.ask_merge is True


def saved_file(directory: Path, name: str) -> Path:
    directory.mkdir(parents=True, exist_ok=True)
    file = directory / f"{name}.md"
    file.write_bytes(
        f"---\nname: {name}\ndescription: The project's own.\n---\n\n```python\n".encode()
        + SOURCE.replace('"review"', f'"{name}"').encode()
        + b"```\n"
    )
    return file


@pytest.mark.parametrize("change", ["shadowed", "removed"])
async def test_a_saved_workflow_whose_name_leads_elsewhere_after_consent_is_not_run(
    harness: Harness, change: str
) -> None:
    at = await bench(harness)
    project = harness.cwd / ".columbina" / "workflows"
    # A name of the built-in one, and a name that only the project has.
    name = "judge" if change == "shadowed" else "local"
    if change == "removed":
        saved_file(project, name)

    async def meanwhile() -> None:
        # While the user reads the question, the name comes to lead elsewhere.
        if change == "shadowed":
            saved_file(project, name)
        else:
            (project / f"{name}.md").unlink()

    at.during_ask = meanwhile
    refused = await at.call(name=name, args={"claim": "x"})
    assert refused.error is not None
    assert refused.error.code == "WORKFLOW_MOVED"
    agreed = "builtin:judge" if change == "shadowed" else "local"
    assert f"The saved workflow {name!r} was agreed to as {agreed} at " in refused.text
    now = "judge at " if change == "shadowed" else "no saved workflow."
    assert f"and the name now leads to {now}" in refused.text
    assert "call workflow again, so that the user is asked about what it runs now" in refused.text
    assert at.service.requests == []
    if change == "shadowed":
        # Called again, it is asked about as it stands now, and runs.
        at.during_ask = None
        assert (await at.call(name=name, args={"claim": "x"})).error is None
        assert at.service.requests[0].source.name == "judge"


async def test_the_places_of_the_nested_saved_workflows_are_what_the_run_holds_to(
    harness: Harness,
) -> None:
    at = await bench(harness)
    project = saved_file(harness.cwd / ".columbina" / "workflows", "judge")
    nesting = (
        'META = {"name": "outer", "description": "Run others."}\n'
        'await workflow("judge")\nreturn await workflow("absent")\n'
    )
    assert (await at.call(script=nesting)).error is None
    (request,) = at.service.requests
    assert request.consented is not None
    judge, absent = request.consented
    assert (judge.name, judge.place) == ("judge", "project")
    assert judge.path is not None
    assert Path(judge.path).samefile(project)
    assert absent == ConsentedRecord(name="absent")


NESTING = (
    'META = {"name": "review", "description": "Review a change."}\nreturn await workflow("judge")\n'
)


@pytest.mark.parametrize(
    ("consented", "asked"),
    [(None, False), ("builtin", False), ("project", True)],
)
async def test_an_unchanged_resume_is_asked_about_where_a_nested_name_leads_elsewhere(
    harness: Harness, consented: str | None, asked: bool
) -> None:
    at = await bench(harness)
    places = (
        None
        if consented is None
        else (
            ConsentedRecord(name="judge", place="builtin")
            if consented == "builtin"
            else ConsentedRecord(name="judge", place="project", path=str(harness.cwd / "gone.md")),
        )
    )
    record = sample(at.parent.cwd, "99999999").model_copy(
        update={
            "status": "failed",
            "stop_cause": "failure",
            "parent_session": at.parent.session.id,
            "source": SourceRecord(kind="file", may_choose_model=False),
            "consented": places,
        }
    )
    at.service.store.create(record, NESTING, None)
    assert (await at.call(resume=record.id)).error is None
    assert len(at.questions) == int(asked)
    (resume,) = at.service.resumes
    assert resume["consented"] == (ConsentedRecord(name="judge", place="builtin"),)
