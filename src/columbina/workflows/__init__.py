"""Workflows: scripts that hand the parts of a task to many agents, and the mode ultracode.

This module is the plugin. It needs only the agents, the sessions, the tools and
the models. Everything else it works with is optional and looked up when it is
needed: the files, the permissions, the skills, the subagents, the language
servers and the approval. A service that is loaded after this plugin still gets
its entries before its first use, because they are bound again, at most once
for each service instance, by a context source that comes before every other,
when a call of the tool is prepared, when a run starts and when a frontend
adopts a conversation. An operation that needs a service of security which is
not there is refused with a named failure; it never leaves the plugin waiting.

When the plugin is unloaded it stops every run first and waits until each has
been cleaned up; only then do its tools, listeners and entries go.
"""

from __future__ import annotations

from pathlib import Path

from columbina.agent import AGENTS, REQUEST, Agent, ContextSource
from columbina.fs import FS, Access, locate
from columbina.kernel import Context
from columbina.llm import LLM
from columbina.permissions import PERMISSIONS
from columbina.session import SESSIONS
from columbina.skills import SKILLS
from columbina.spelling import real
from columbina.subagents import SUBAGENTS
from columbina.tools import TOOLS, ToolFailure

from .agents import WorkflowAgents
from .config import Config, settled
from .directives import TASK, TaskState
from .events import (
    WORKFLOW_ASK,
    WORKFLOW_ENDED,
    WORKFLOW_EVENTS,
    WORKFLOW_UPDATE,
    RunAnswer,
    RunEnded,
    RunQuestion,
    RunUpdate,
    WorkflowAgentEvent,
    WorkflowEndedEvent,
    WorkflowStartedEvent,
    WorkflowUsageEvent,
)
from .isolation import Isolation
from .mode import SKILL_DIRECTORY, Mode
from .records import RunStore, RunStoreError
from .saved import SOURCE as SAVED_SOURCE
from .saved import SavedWorkflow, SavedWorkflows, SaveRefused
from .service import WORKFLOWS, StartRequest, Workflows, git_program
from .structured import StructuredAnswers
from .tool import WorkflowTool
from .types import EditsInvalid, RunError
from .views import (
    AgentRow,
    BudgetView,
    Counts,
    FallbackView,
    HeldView,
    PhaseView,
    RunSummary,
    summary_of,
)

__all__ = [
    "OPTIONAL",
    "TASK",
    "WORKFLOWS",
    "WORKFLOW_ASK",
    "WORKFLOW_ENDED",
    "WORKFLOW_EVENTS",
    "WORKFLOW_UPDATE",
    "AgentRow",
    "BudgetView",
    "Config",
    "Counts",
    "EditsInvalid",
    "FallbackView",
    "HeldView",
    "Mode",
    "PhaseView",
    "RunAnswer",
    "RunEnded",
    "RunError",
    "RunQuestion",
    "RunSummary",
    "RunUpdate",
    "SaveRefused",
    "SavedWorkflow",
    "SavedWorkflows",
    "StartRequest",
    "TaskState",
    "WorkflowAgentEvent",
    "WorkflowEndedEvent",
    "WorkflowStartedEvent",
    "WorkflowUsageEvent",
    "Workflows",
    "apply",
    "git_program",
    "inject",
    "name",
    "summary_of",
]

name = "workflows"
inject = (AGENTS, SESSIONS, TOOLS, LLM)

OPTIONAL = "workflows-optional"
"""The context source that binds the optional services before every other source is asked."""

_ENTRY = "workflows"
"""The name of this plugin's entries in the registries of other services."""


class _Composition:
    """The entries of one service instance in the registries of optional services.

    The skill of writing workflows is offered only where the workflows were switched on when
    the plugin was loaded, as the tool is.
    """

    def __init__(
        self,
        ctx: Context,
        workflows: Workflows,
        store: RunStore,
        tool: WorkflowTool,
        *,
        skill: bool,
    ) -> None:
        self.ctx = ctx
        self.workflows = workflows
        self.store = store
        self.tool = tool
        self.skill = skill

    async def before_context(self, agent: Agent) -> str | None:
        """Bind what has come since, before any other source or tool of the turn runs."""
        self.workflows.bind_optional()
        return None

    def artifact(self, access: Access) -> bool:
        """Grant a read of the files of a run of this conversation or of its resume chain.

        A workflow agent reads those of the chain of the run that owns it. Nothing
        here asks a permission or a grant, writes a record or opens a parent: the
        record chain itself says who owns a run, read again for every access.
        """
        if access.kind != "read":
            return False
        try:
            path = locate(access.cwd, access.where.written).path
            # The places of the store are spelled as the disk spells them, as the path is.
            relative = path.relative_to(real(self.store.home))
            if len(relative.parts) < 2:
                return False
            owner = self.workflows.owner(access.session)
            if owner is None:
                cwd, parent, owner_id = access.cwd, access.session.id, None
            else:
                record = owner.run.record
                cwd, parent, owner_id = Path(record.cwd), record.parent_session, record.id
            run_id = relative.parts[1]
            if not path.is_relative_to(real(self.store.files(cwd, run_id).directory)):
                return False
            return self.store.owns(cwd, run_id, parent, owner_run_id=owner_id)
        except (OSError, RuntimeError, ValueError, ToolFailure, RunStoreError):
            return False

    def bind(self) -> None:
        """Add this instance's entries to the optional services that are there and lack them."""
        fs = self.ctx.get(FS)
        if fs is not None and fs.grants.get(_ENTRY) != self.artifact:
            fs.grants.add(self.ctx, _ENTRY, self.artifact)
        permissions = self.ctx.get(PERMISSIONS)
        if permissions is not None:
            if permissions.consents.get(_ENTRY) != self.tool.consent:
                permissions.consents.add(self.ctx, _ENTRY, self.tool.consent)
            if permissions.lease_read_grants.get(_ENTRY) != self.artifact:
                permissions.lease_read_grants.add(self.ctx, _ENTRY, self.artifact)
        skills = self.ctx.get(SKILLS)
        if self.skill and skills is not None and skills.packaged.get(_ENTRY) != SKILL_DIRECTORY:
            skills.packaged.add(self.ctx, _ENTRY, SKILL_DIRECTORY)


def apply(ctx: Context, config: Config) -> None:
    """Provide the workflows, with no optional service among what the plugin waits for.

    Raises:
        ValueError: The settings file of the user cannot be read or holds what the config
            refuses. Nothing is loaded then: limits that are not known are not loosened.
    """
    # The user's settings count from here on, for everything below: they are read once.
    config = settled(config)
    agents, sessions, tools = ctx.use(AGENTS), ctx.use(SESSIONS), ctx.use(TOOLS)
    # Everything below is registered in one scope that is made first, so that it is undone
    # last: entries bound lazily later belong to it too, and stay until every run is clean.
    bound = ctx.scope(ctx.scope_key)
    sessions.declare(bound, *WORKFLOW_EVENTS)
    store = RunStore(config.home)
    mode = Mode(bound, guideline=config.guideline, keyword=config.keyword, enabled=config.enabled)
    structured = StructuredAnswers()
    runner = WorkflowAgents(
        bound,
        agents=agents,
        subagents=ctx.get(SUBAGENTS),
        tools=tools,
        isolation=Isolation(git_program),
        structured=structured,
        config=config,
    )
    workflows = Workflows(
        bound, config, agents=agents, sessions=sessions, runner=runner, mode=mode, store=store
    )
    tool = WorkflowTool(bound, workflows, agents, store)
    composition = _Composition(bound, workflows, store, tool, skill=config.enabled)
    workflows.set_optional(composition.bind)
    # Switched off, the model is not offered the tool at all; the tool still refuses a call
    # where the switch is turned off while the program runs.
    tools.add(bound, *((tool.tool,) if config.enabled else ()), structured.tool())
    agents.context.add(bound, OPTIONAL, ContextSource(composition.before_context, 0, "note"))
    agents.context.add(bound, "ultracode", mode.source())
    agents.context.add(
        bound, SAVED_SOURCE, workflows.saved.source(lambda: workflows.config.enabled)
    )
    bound.on(REQUEST, mode.requested)
    workflows.bind_optional()
    ctx.provide(WORKFLOWS, workflows)
    # Undone first: the runs stop and are cleaned up while their tools and entries are there.
    ctx.effect(lambda: workflows.close)
