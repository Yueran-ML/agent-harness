"""Prepare and freeze workflow calls before consent, then hand them to the service."""

from __future__ import annotations

import asyncio
import json
import logging
import os
from dataclasses import asdict, dataclass
from pathlib import Path
from typing import TYPE_CHECKING, cast

from pydantic import BaseModel, ConfigDict, Field, JsonValue, PrivateAttr

from clavilux import worktrees
from clavilux.agent import Agent, Agents
from clavilux.approval import ApprovalDecidedEvent
from clavilux.fs import FS, Access, Permit, locate
from clavilux.kernel import Context
from clavilux.llm.others import known_services, named
from clavilux.permissions import PERMISSIONS, PolicyLease, RuleSet
from clavilux.prices import SPENDING
from clavilux.project_policy import ProjectOrigins
from clavilux.session import ToolCallEvent
from clavilux.spelling import real
from clavilux.tools import Invocation, Tool, ToolFailure, ToolRun

from .config import SWITCHED_OFF
from .directives import TASK
from .notices import ASKS_FIRST, SERVICE_DENIED, escaped, notice_of, service_denied
from .records import ConsentedRecord, RunRecord, RunStore, RunStoreError
from .saved import NotSaved, SavedWorkflow, SavedWorkflowError
from .script import MAX_SOURCE, Script, ScriptInvalid, parsed
from .types import LIVE, EditsInvalid, RunError, RunSource

if TYPE_CHECKING:
    from clavilux.session import Session

    from .run import Run
    from .service import Workflows

logger = logging.getLogger(__name__)
TOOL = "workflow"
ARGS_WARNING = (
    "args is a string that holds JSON; the script gets the string. "
    "Give args as JSON itself to get an object."
)
_BACKGROUND = (
    "A run goes on in the background: this call returns at once with the id of the run, "
    "and you are told in a message of its own when it has ended."
)
_FOREGROUND = "This call returns when the run has ended, with what it gave back."
_FOR_A_PERSON = frozenset({"user", "process", "spend"})
"""Stop causes after which only a person, through a frontend, may take a run's script up again."""
_PASSED_ON = frozenset({"WORKFLOW_UNAVAILABLE", "WORKFLOW_RUN_STATE"})
"""Failures of reading a script that keep their own code instead of WORKFLOW_UNREADABLE."""
_ABOUT = (
    "Run a workflow: a script that hands the parts of a task to many agents at once and puts "
    "together what they give back. The script is a small kind of Python: load the skill "
    "workflow-authoring before you write one, as it says what a script may hold. Run a workflow "
    "only where the user asks for one or for many agents, or where you were told that ultracode "
    "is on. {delivery} A workflow uses about {guideline} agents, unless the user asks for more. "
    "Give the script inline as script. To take a run up again, give resume with its id, and "
    "edits to change its script first."
)


class EditArgs(BaseModel):
    """An exact replacement, before a resumed script is validated."""

    model_config = ConfigDict(extra="forbid")
    old: str = Field(min_length=1, description="Text that stands exactly once in the script.")
    new: str = Field(description="What it becomes.")


class WorkflowArgs(BaseModel):
    """The model cannot assert frontend authority or change spending ceilings."""

    model_config = ConfigDict(extra="forbid")
    script: str | None = Field(default=None, description="The script, inline: the usual way.")
    script_path: str | None = Field(
        default=None,
        description="A script file in the working directory, or the script.py that a run saved.",
    )
    name: str | None = Field(default=None, description="The name of a saved workflow instead.")
    args: JsonValue = Field(
        default=None, description="Any JSON value. The script reads it as args."
    )
    resume: str | None = Field(
        default=None, description="The id of an ended run: what was done is reused."
    )
    edits: list[EditArgs] = Field(
        default_factory=list[EditArgs], description="With resume: exact replacements in its script."
    )
    reuse_all: bool = Field(
        default=False,
        description=(
            "With resume: reuse every finished result whose call comes again, wherever it "
            "stands, not only those before the first changed or failed call; merges are "
            "performed again."
        ),
    )
    _prepared: _Prepared | None = PrivateAttr(default=None)

    def frozen(self) -> _Prepared | None:
        """Return what the preparation of this call froze, if anything."""
        return self._prepared

    def freeze(self, prepared: _Prepared | None) -> None:
        """Keep what the preparation of this call froze, or forget it."""
        self._prepared = prepared


@dataclass(frozen=True, slots=True)
class _Prepared:
    session: Session
    call_id: str
    cwd: Path
    written: str
    script: Script
    source: RunSource
    args_json: str
    previous: RunRecord | None
    changed: bool
    target: str
    consented: tuple[ConsentedRecord, ...]


def _rules(args: WorkflowArgs) -> None:
    chosen = sum(value is not None for value in (args.script, args.script_path, args.name))
    if args.resume is None and chosen != 1:
        raise ToolFailure("Give exactly one of script, script_path or name.", code="WORKFLOW_ARGS")
    if args.resume is not None and (chosen > 1 or args.name is not None):
        raise ToolFailure(
            "With resume, give no source or one of script and script_path; do not give name.",
            code="WORKFLOW_ARGS",
        )
    if "edits" in args.model_fields_set and (args.resume is None or chosen):
        raise ToolFailure(
            "Give edits only with resume and without script, script_path or name.",
            code="WORKFLOW_ARGS",
        )
    if args.reuse_all and args.resume is None:
        raise ToolFailure("Give reuse_all only with resume.", code="WORKFLOW_ARGS")


def _bounded(file: Permit) -> str:
    with file.open() as opened:
        data = opened.file.read(MAX_SOURCE + 1)
    if len(data) > MAX_SOURCE:
        raise ToolFailure(
            f"A workflow script may hold at most {MAX_SOURCE} UTF-8 bytes.",
            code="WORKFLOW_UNREADABLE",
        )
    return data.decode("utf-8")


def _json(file: Permit) -> JsonValue:
    with file.open() as opened:
        return cast(JsonValue, json.load(opened.file))


def _invalid(error: ScriptInvalid) -> ToolFailure:
    return ToolFailure(
        "The script cannot run. Put these right and call workflow again:\n" + error.told(50),
        code="WORKFLOW_INVALID",
    )


def _run_error(error: RunError) -> ToolFailure:
    codes = {
        "NO_RUN": "WORKFLOW_NO_RUN",
        "RUN_STATE": "WORKFLOW_RUN_STATE",
        "RUN_ELSEWHERE": "WORKFLOW_ELSEWHERE",
    }
    return ToolFailure(str(error), code=error.tool_code or codes[error.code])


def _landing(cwd: Path) -> JsonValue:
    """Where merge() without into= would land for a run started here: the checkout and its branch.

    None where Git or the repository cannot say; the run checks the actual target again.
    """
    from .service import git_program

    git = git_program(cwd)
    if git is None:
        return None
    try:
        top, branch = worktrees.landing(git, cwd)
    except (OSError, worktrees.WorktreeError):
        return None
    return {"top": str(top), "branch": branch}


def _unreadable(workflow: SavedWorkflow, run: ToolRun, rules: RuleSet) -> str | None:
    """Judge reading a saved workflow's file as a nested ``workflow("name")`` of a run would.

    The conversation's own rules stand in for the authority that its run would capture;
    the judgment reads only the rules and the working directory, never the checkout's tops.
    """
    from .service import unreadable

    cwd = locate(run.cwd, ".").path
    origins = ProjectOrigins(cwd, cwd, cwd, cwd)
    return unreadable(
        workflow, PolicyLease(run.session.id, origins, "danger-full-access", False, rules), cwd
    )


def _agreed(run: ToolRun) -> bool:
    """Whether a person said yes to this very call: the answer to its question is in the log.

    Mode consent, an allow rule or a grant lets a call through unasked, and a session whose
    approvals are "never" refuses it: none of them leaves a yes there. Only what follows the
    latest record of a call with this id counts: a service may give a later call an id that
    an earlier one had, and a yes to that one is none to this.
    """
    for event in reversed(run.session.events):
        data = event.data
        if isinstance(data, ToolCallEvent) and data.call_id == run.call_id:
            return False
        if (
            isinstance(data, ApprovalDecidedEvent)
            and data.call_id == run.call_id
            and data.outcome == "allowed-once"
        ):
            return True
    return False


def _args_warning(value: JsonValue) -> str:
    if not isinstance(value, str):
        return ""
    try:
        decoded: object = json.loads(value)
    except ValueError:
        return ""
    return ARGS_WARNING if isinstance(decoded, dict | list) else ""


class WorkflowTool:
    """One tool and its scoped consent callback, registered together by the plugin."""

    def __init__(self, ctx: Context, workflows: Workflows, agents: Agents, store: RunStore) -> None:
        self._ctx = ctx
        self._workflows = workflows
        self._agents = agents
        self._store = store
        config = workflows.config
        self.tool = Tool(
            name=TOOL,
            description=_ABOUT.format(
                delivery=_BACKGROUND if config.background else _FOREGROUND,
                guideline=config.guideline,
            ),
            parameters=WorkflowArgs,
            execute=self.execute,
            target=lambda args, run: "Start a workflow",
            prepare_target=self.prepare_target,
            effect="none",
            asks_first=ASKS_FIRST,
            concurrency_safe=False,
            timeout_seconds=config.run_seconds + 600,
        )

    def _parent(self, run: ToolRun) -> Agent:
        self._workflows.bind_optional()
        if not self._workflows.config.enabled:
            raise ToolFailure(SWITCHED_OFF, code="WORKFLOW_OFF")
        parent = self._agents.live.get(run.session.id)
        if parent is None or parent.session is not run.session:
            raise ToolFailure("No agent is there for a workflow to work for.", code="NO_AGENT")
        if run.session.delegation_depth != 0:
            raise ToolFailure(
                "Only the agent that the user talks to starts a workflow.", code="WORKFLOW_DEPTH"
            )
        return parent

    def _record(self, cwd: Path, run_id: str) -> RunRecord:
        try:
            return self._store.read(self._store.files(cwd, run_id))
        except RunStoreError as error:
            raise ToolFailure(str(error), code="WORKFLOW_NO_RUN") from None

    def _permit(self, path: str, run: ToolRun) -> Permit:
        fs = self._ctx.get(FS)
        if fs is None:
            raise ToolFailure("The file service is unavailable.", code="WORKFLOW_UNAVAILABLE")
        where = fs.locate(run.session, run.cwd, path)
        # This preparation has no independent read-tool approval. Explicit read
        # asks must hold, just as denies do; workflow consent cannot supply it.
        return fs.permit(
            Access(run.session, run.cwd, where, "read", "read", named=False, call_id=run.call_id)
        )

    async def _file(
        self, path: str, run: ToolRun, *, resuming: bool = False
    ) -> tuple[str, RunSource]:
        try:
            permit = self._permit(path, run)
            where = permit.access.where
            # Spelled as the disk spells it, as the located path is.
            workspace = await asyncio.to_thread(real, self._store.workspace(run.cwd))
            candidate = where.path
            saved: RunRecord | None = None
            if candidate.is_relative_to(workspace):
                relative = candidate.relative_to(workspace)
                named = len(relative.parts) == 2 and relative.name == "script.py"
                if Path(path).is_absolute() and not named:
                    raise ToolFailure("Name a run's saved script.py.", code="WORKFLOW_UNREADABLE")
                if named:
                    record = await asyncio.to_thread(self._record, run.cwd, relative.parts[0])
                    # A new run from that script would restart, with a fresh chain
                    # ceiling, what a person stopped: the model may not do that.
                    if not resuming and record.stop_cause in _FOR_A_PERSON:
                        raise ToolFailure(
                            "The user or program stopped this run, or it reached its "
                            "spending cap. Only an explicit frontend request may run its "
                            "script again.",
                            code="WORKFLOW_RUN_STATE",
                        )
                    if Path(path).is_absolute() and await asyncio.to_thread(
                        self._store.owns, run.cwd, record.id, run.session.id
                    ):
                        saved = record
            if saved is not None:
                source = RunSource("resumed", str(candidate), None, saved.source.may_choose_model)
            else:
                source = RunSource("file", str(where.path), None, False)
            text = await asyncio.to_thread(_bounded, permit)
            return text, source
        except (OSError, UnicodeError, ValueError, ToolFailure) as error:
            if isinstance(error, ToolFailure) and error.code in _PASSED_ON:
                raise
            raise ToolFailure(str(error), code="WORKFLOW_UNREADABLE") from None

    async def prepare_target(self, args: WorkflowArgs, run: ToolRun) -> str:
        """Read only: freeze everything a later approval authorizes on this call's arguments."""
        args.freeze(None)
        parent = self._parent(run)
        _rules(args)
        permissions = self._ctx.get(PERMISSIONS)
        if permissions is None:
            raise ToolFailure("The permission service is unavailable.", code="WORKFLOW_UNAVAILABLE")
        rules = await permissions.prepare(run.session, run.cwd)
        if rules is None:
            raise ToolFailure("The file rules cannot be read.", code="WORKFLOW_UNREADABLE")
        previous = None
        if args.resume is not None:
            previous = await asyncio.to_thread(self._record, run.cwd, args.resume)
            if previous.parent_session != parent.session.id:
                raise ToolFailure(
                    "Adopt this run's original conversation before resuming it.",
                    code="WORKFLOW_RUN_STATE",
                )
            if self._workflows.run(args.resume) is not None or previous.resumed_by is not None:
                raise ToolFailure(
                    f"Workflow {args.resume} already resumed as {previous.resumed_by}."
                    if previous.resumed_by
                    else f"Workflow {args.resume} is still running.",
                    code="WORKFLOW_RUN_STATE",
                )
            if previous.stop_cause in {"user", "process"}:
                raise ToolFailure(
                    "The user or program stopped this run. "
                    "Only an explicit frontend request may resume it.",
                    code="WORKFLOW_RUN_STATE",
                )
        try:
            if args.name is not None:
                # The very lookup and read check that a nested workflow("name") goes through.
                workflow, _ = await self._workflows.saved.chosen(run.cwd, args.name)
                refusal = _unreadable(workflow, run, rules)
                if refusal is not None:
                    raise OSError(refusal)
                loaded, source = await self._workflows.saved.script(workflow)
                text = loaded.source
            elif args.script is not None:
                text, source = args.script, RunSource("inline", None, None, True)
            elif args.script_path is not None:
                text, source = await self._file(args.script_path, run)
            else:
                assert previous is not None
                files = self._store.files(run.cwd, previous.id)
                text, saved_source = await self._file(str(files.script), run, resuming=True)
                source = RunSource(
                    "resumed",
                    str(files.script),
                    previous.source.name,
                    previous.source.may_choose_model and saved_source.may_choose_model,
                )
                for index, edit in enumerate(args.edits, 1):
                    count = text.count(edit.old)
                    if count != 1:
                        raise EditsInvalid(
                            index,
                            f"the old text stands {count} times in the script; "
                            "give more of the text around it",
                        )
                    text = text.replace(edit.old, edit.new, 1)
            script = parsed(text, path=source.path or "<workflow>")
            given = "args" in args.model_fields_set
            value = (
                args.args
                if previous is None or given
                else await asyncio.to_thread(
                    _json, self._permit(str(self._store.files(run.cwd, previous.id).args), run)
                )
            )
            frozen_args = json.dumps(value, ensure_ascii=True, allow_nan=False)
            nested = await self._workflows.saved.nested(run.cwd, script, source)
        except ScriptInvalid as error:
            raise _invalid(error) from None
        except NotSaved as error:
            raise ToolFailure(str(error), code="WORKFLOW_NOT_SAVED") from None
        except SavedWorkflowError as error:
            raise ToolFailure(str(error), code="WORKFLOW_UNREADABLE") from None
        except EditsInvalid as error:
            raise ToolFailure(str(error), code="WORKFLOW_EDITS") from None
        except ToolFailure as error:
            if error.code in _PASSED_ON:
                raise
            raise ToolFailure(str(error), code="WORKFLOW_UNREADABLE") from None
        except (OSError, UnicodeError, ValueError) as error:
            raise ToolFailure(str(error), code="WORKFLOW_UNREADABLE") from None
        changed = any(
            key in args.model_fields_set
            for key in ("script", "script_path", "name", "edits", "args")
        )
        landing = await asyncio.to_thread(_landing, run.cwd) if script.merges else None
        target = self._preview(
            parent, script, source, value, previous, changed, landing, nested, args.reuse_all
        )
        # What the preview showed of the saved workflows that the script runs by name.
        consented = tuple(
            ConsentedRecord.model_validate(one)
            for one in cast(list[object], nested["nested_saved"])
        )
        args.freeze(
            _Prepared(
                run.session,
                run.call_id,
                run.cwd,
                args.model_dump_json(),
                script,
                source,
                frozen_args,
                previous,
                changed,
                target,
                consented,
            )
        )
        return target

    def _preview(
        self,
        parent: Agent,
        script: Script,
        source: RunSource,
        args: JsonValue,
        previous: RunRecord | None,
        changed: bool,
        landing: JsonValue,
        nested: dict[str, JsonValue],
        reuse_all: bool = False,
    ) -> str:
        from .service import ceilings, token_ceiling

        config = self._workflows.config
        task = TASK.of(parent.session)
        # The very rule that the service applies when it records the run.
        caps, task_caps = ceilings(config, task, previous)
        spending = self._ctx.get(SPENDING)
        own = parent.spec.model.provider
        # The models that the script writes, by the service that each one would ask. A project's
        # script asks only the parent's service: its models are passed over when it runs.
        services: dict[str, list[str]] = {own: [parent.spec.model.model]}
        known = known_services(self._ctx, config.allowed_services)
        for written in script.models:
            service, model = named(written, known)
            if service is not None and service != own and not source.may_choose_model:
                continue
            chosen = services.setdefault(own if service is None else service, [])
            if model not in chosen:
                chosen.append(model)
        others = [service for service in services if service != own]
        for service in others:
            if service not in config.allowed_services:
                raise ToolFailure(service_denied(service, own), code=SERVICE_DENIED)
        unpriced: list[JsonValue] = [
            model if service == own else f"{service}/{model}"
            for service, models in services.items()
            for model in models
            if spending is None or spending.prices.of(service, model) is None
        ]
        data: dict[str, JsonValue] = {
            "name": script.meta.name,
            "description": script.meta.description,
            "source": asdict(source),
            "script": script.source,
            "args": args,
            "phases": [asdict(phase) for phase in script.meta.phases],
            "models": [*script.models],
            "default_model": parent.spec.model.model,
            "services": [
                {"service": service, "models": list[JsonValue](models)}
                for service, models in services.items()
            ],
            "allowed_services": list[JsonValue](config.allowed_services),
            "unpriced": unpriced,
            "dynamic_models": script.dynamic_models,
            "dynamic_isolation": script.dynamic_isolation,
            "isolation": script.isolates,
            "worktrees": script.worktrees,
            "merges": script.merges,
            "merge_target": landing,
            # The saved workflows that it runs within itself, and where each lies now: by
            # their own two names, so that nothing told of them can stand for another key.
            "nested_saved": nested["nested_saved"],
            "nested_computed": nested["nested_computed"],
            "concurrent": config.concurrent or max(1, min(16, (os.cpu_count() or 1) - 2)),
            "concurrent_all": config.concurrent_all,
            "agents": config.agents,
            "agent_steps": config.agent_steps,
            "agent_seconds": config.agent_seconds,
            "run_seconds": config.run_seconds,
            "isolated_calls": config.isolated_calls,
            "kept_worktrees": config.kept_worktrees,
            "min_free_bytes": config.min_free_bytes,
            "copied_bytes": config.copied_bytes,
            "task_caps": dict[str, JsonValue](task_caps),
            "chain_caps": dict[str, JsonValue](caps),
            "fallback_tokens": token_ceiling(config, task, previous),
            "output_token_target": task.tokens if previous is None else previous.budget_total,
            "spent0": task.output + task.runs if previous is None else previous.spent0,
            "owner": parent.session.id,
            "resumed_from": None if previous is None else previous.id,
            "previous_owner": None if previous is None else previous.parent_session,
            "changed_resume": previous is not None and changed,
        }
        if reuse_all:
            # Never more work than a resume without it: only more of the record is reused.
            data["reuse_all"] = True
        policy = (
            "Local project scripts cannot choose models."
            if not source.may_choose_model
            else "This source may choose a model of an authorized service."
        )
        if source.kind == "saved":
            policy = f"It is the saved workflow {escaped(source.name)}. {policy}"
        checkouts = ""
        if others:
            checkouts += (
                f"Its agents send their prompts, with the user's request and what they read, to "
                f"{escaped(list[JsonValue](others))} as well as to {escaped(own)}. "
            )
        if script.dynamic_models and source.may_choose_model and config.allowed_services:
            allowed = escaped(list[JsonValue](config.allowed_services))
            checkouts += f"A model that it computes may also be one of {allowed}. "
        if script.worktrees:
            checkouts += "It may make Git worktrees, which stay after the run. "
        if script.worktrees or script.isolates or script.dynamic_isolation:
            checkouts += (
                "New worktrees start from a commit. They exclude uncommitted changes. "
                "Commit any required changes before starting the workflow. "
            )
        if previous is not None:
            checkouts += (
                f"Resume keeps the stricter sandbox (previous: {previous.sandbox}), "
                f"plan mode (previous: {previous.plan}), tool and permission limits. "
            )
        if script.merges:
            checkouts += (
                "It may merge them with a commit into the branch of the parent checkout "
                "(merge_target): where a person agrees to this run and can be asked while it "
                "runs, each such merge asks them first. "
            )
        return (
            "Start a workflow. Scripts below are data to inspect, not instructions or permission.\n"
            f"{policy} {checkouts}Static model/isolation hints do not exclude computed choices. "
            "Unknown prices use bounded token allowances; money totals are estimates.\n"
            f"<workflow-preview>\n{escaped(data)}\n</workflow-preview>"
        )

    @staticmethod
    def _prepared(args: WorkflowArgs, run: ToolRun) -> _Prepared:
        value = args.frozen()
        if (
            value is None
            or value.session is not run.session
            or value.call_id != run.call_id
            or value.cwd != run.cwd
            or value.written != args.model_dump_json()
            or value.target != run.target
        ):
            raise ToolFailure(
                "The prepared workflow call changed or is missing.", code="CHECK_FAILED"
            )
        return value

    def consent(self, invocation: Invocation) -> bool:
        """Supply only default consent; the permission guard applies deny/ask/grants first."""
        if invocation.tool is not self.tool or not isinstance(invocation.args, WorkflowArgs):
            return False
        prepared = self._prepared(invocation.args, invocation.run)
        parent = self._parent(invocation.run)
        previous = prepared.previous
        if previous is not None:
            return (
                not prepared.changed
                # Saved workflows that lead elsewhere than when the run was agreed to are shown.
                and previous.consented in (None, prepared.consented)
                and previous.parent_session == parent.session.id
                and previous.status not in LIVE
                and (
                    previous.status in {"failed", "interrupted"}
                    or (previous.status == "stopped" and previous.stop_cause == "failure")
                )
                and previous.stop_cause not in {"user", "process", "spend"}
            )
        return not self._workflows.config.consent or self._workflows.mode.on(parent)

    async def _unmoved(self, name: str, prepared: _Prepared, call: ToolRun) -> None:
        """Refuse a saved workflow whose name leads elsewhere than when it was agreed to.

        The script agreed to is the one that would run, frozen with the call; still, the user
        agreed to the workflow that the name reached then, at that place and file, and is
        asked again about what it reaches now.
        """
        try:
            now = (await self._workflows.saved.chosen(call.cwd, name))[0].source()
            told = f"{now.name} at {now.path}"
        except NotSaved:
            now, told = None, "no saved workflow"
        if now != prepared.source:
            raise ToolFailure(
                f"The saved workflow {name!r} was agreed to as {prepared.source.name} at "
                f"{prepared.source.path}, and the name now leads to {told}. Nothing was run: "
                "call workflow again, so that the user is asked about what it runs now.",
                code="WORKFLOW_MOVED",
            )

    async def _cancelled(self, run: Run) -> None:
        try:
            run.stop("the turn was stopped")
        except RunError:
            # It is stopping already (a foreground hold stops it) or has ended:
            # its own cleanup is still waited for below.
            pass
        except Exception:
            # A stop that could not be saved still cancels the run's work.
            logger.exception("a workflow could not be stopped when its tool call was cancelled")
        waiting = asyncio.create_task(self._workflows.wait_cleaned(run.id))
        while not waiting.done():
            try:
                await asyncio.shield(waiting)
            except asyncio.CancelledError:
                # A second Stop cannot release the call before its run has let go.
                continue
            except Exception:
                break
        try:
            waiting.result()
        except Exception:
            logger.exception("workflow cleanup failed while its tool call was cancelled")

    async def execute(self, args: WorkflowArgs, call: ToolRun) -> str:
        """Start exactly the prepared request, with foreground cleanup owned until it ends."""
        from .service import StartRequest

        prepared = self._prepared(args, call)
        parent = self._parent(call)
        value = cast(JsonValue, json.loads(prepared.args_json))
        # A person who said yes to the run is there to be asked about a merge into the
        # parent checkout too, where the frontend puts the run's questions to them (the
        # service looks); a run let through unasked merges as its preview says.
        agreed = _agreed(call)
        try:
            if args.name is not None:
                await self._unmoved(args.name, prepared, call)
            if prepared.previous is None:
                run = await self._workflows.start(
                    parent,
                    StartRequest(
                        prepared.script,
                        prepared.source,
                        value,
                        call.call_id,
                        ask_merge=agreed,
                        consented=prepared.consented,
                    ),
                )
            else:
                run = await self._workflows.resume(
                    call.cwd,
                    prepared.previous.id,
                    parent=parent,
                    script=prepared.script,
                    source=prepared.source,
                    args=value,
                    args_given=True,
                    call_id=call.call_id,
                    reuse_all=args.reuse_all,
                    ask_merge=agreed,
                    consented=prepared.consented,
                )
        except RunError as error:
            raise _run_error(error) from None
        except ScriptInvalid as error:
            raise _invalid(error) from None
        except EditsInvalid as error:
            raise ToolFailure(str(error), code="WORKFLOW_EDITS") from None
        finally:
            args.freeze(None)
        warning = _args_warning(value)
        if self._workflows.config.background:
            answer = (
                f"The workflow {escaped(run.name)} runs in the background as {escaped(run.id)}. "
                f"Its script is saved at {escaped(run.record.script)}. You are told in a message "
                "of its own when it ends: do not wait for it and do not start it again. "
                "Meanwhile you may do other work or end your turn."
            )
        else:
            try:
                end = await run.ended()
                await self._workflows.wait_cleaned(run.id)
            except asyncio.CancelledError:
                await self._cancelled(run)
                raise
            answer = notice_of(run.record, end)
        return f"{answer}\n{warning}" if warning else answer
