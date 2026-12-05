"""The shipped programs load workflows where they belong, and nothing waits when one is left out.

Each program is mounted for real, without its frontend and its model: every other
plugin of the bundle loads, with one family of plugins switched off at a time.
"""

from __future__ import annotations

from pathlib import Path

import pytest

from columbina.agent import AGENTS
from columbina.builtin_tools import shell
from columbina.kernel import Context, Entry, FiberState, flatten, mount
from columbina.permissions import PERMISSIONS
from columbina.tools import TOOLS
from columbina.workflows import OPTIONAL, WORKFLOWS
from columbina.workflows.saved import SOURCE as SAVED
from support.launch import bundle

PROGRAMS = ("base", "cli", "serve", "chat", "headless", "acp")
CHATS = ("chat", "feishu", "feishu-writable", "qq", "wecom", "wecom-writable")
FAMILIES: dict[str, tuple[str, ...]] = {
    "workflows": ("workflows", "command-workflows"),
    "subagents": ("subagents", "subagent-spawn", "tool-subagent"),
    "permissions": ("permissions",),
    "skills": ("skills", "command-skills"),
}
"""What is switched off together: a plugin and those that are of no use without it."""

TOOLS_OF_A_PROJECT = frozenset(
    {
        "web_fetch",
        "web_search",
        "lsp",
        "read",
        "write",
        "edit",
        "glob",
        "grep",
        "todo_write",
        "skill",
        "subagent",
        "workflow",
        shell.NAME,
    }
)
"""The tools offered where no GitHub App is registered for this build."""
SOURCES_OF_A_PROJECT = frozenset(
    {
        "interruption",
        "instructions",
        "reasoning-language",
        "hooks",
        "runtime",
        "delegated",
        "agents",
        "skills",
        "plan",
        "todo",
        OPTIONAL,
        "workflow-agent",
        "ultracode",
        SAVED,
    }
)
"""The sources of context of every program, without what a frontend adds."""
WORKFLOW_SOURCES = frozenset({OPTIONAL, "workflow-agent", "ultracode", SAVED})
"""What the workflows add: the list of saved workflows is among them, and says nothing to an
agent that is not the conversation with the user, or where workflows are switched off."""
GONE_TOOLS: dict[str, frozenset[str]] = {
    "workflows": frozenset({"workflow"}),
    "subagents": frozenset({"subagent"}),
    "permissions": frozenset({shell.NAME}),
    "skills": frozenset({"skill"}),
}
GONE_SOURCES: dict[str, frozenset[str]] = {
    "workflows": WORKFLOW_SOURCES,
    "subagents": frozenset({"delegated", "agents"}),
    "permissions": frozenset(),
    "skills": frozenset({"skills"}),
}
NOT_IN_A_CHAT_TOOLS = frozenset({"write", "edit", shell.NAME, "subagent", "workflow"})
NOT_IN_A_CHAT_SOURCES = frozenset({"delegated", "agents"}) | WORKFLOW_SOURCES
WAITS_FOR_PERMISSIONS = ("tool-shell", "command-permissions")
"""The entries that cannot work without the permissions, and wait for them."""


def entries(name: str) -> dict[str, Entry]:
    return {entry.id: entry for entry in flatten([bundle(name)], lookup=bundle)}


def without(name: str, family: str | None) -> list[Entry]:
    """The entries of a program, with one family switched off.

    The frontend is left out, and so is the service of the model: neither adds a tool or a
    source of context, and neither is of use where nobody talks to a model.
    """
    off = () if family is None else FAMILIES[family]
    return [
        entry.model_copy(update={"disabled": True}) if entry.id in off else entry
        for entry in entries(name).values()
        if entry.id not in {"frontend", "model"}
    ]


# What the bundles say


@pytest.mark.parametrize("name", ["base", "cli", "serve", "headless", "acp"])
def test_the_programs_of_a_project_load_workflows_after_the_subagents(name: str) -> None:
    actual = entries(name)
    workflow = actual["workflows"]
    expected: dict[str, object] = {
        "home": "${COLUMBINA_HOME}/runs",
        "saved": "${COLUMBINA_HOME}/workflows",
        "settings": "${COLUMBINA_HOME}/workflows.yml",
    }
    if name in {"headless", "acp"}:
        # Nobody waits for a run in the background there, and nobody answers its agents.
        expected.update(background=False, approvals="never")
    if name == "headless":
        expected["consent"] = False

    assert not workflow.disabled
    assert workflow.plugin == "columbina.workflows"
    assert workflow.config == expected
    order = list(actual)
    assert order.index("workflows") == order.index("tool-subagent") + 1


@pytest.mark.parametrize("name", CHATS)
def test_a_chat_loads_no_workflows_beside_no_subagents(name: str) -> None:
    actual = entries(name)

    assert actual["workflows"].disabled
    assert actual["tool-subagent"].disabled
    if "command-workflows" in actual:
        # A chat that has the commands of whoever is served has the one of workflows off.
        assert actual["command-workflows"].disabled
    assert ("command-workflows" in actual) == (name == "chat")


# What a mounted program holds


@pytest.mark.parametrize("family", [None, *FAMILIES], ids=lambda family: f"without-{family}")
@pytest.mark.parametrize("name", PROGRAMS)
async def test_a_program_without_one_family_composes_and_offers_exactly_the_rest(
    unregistered: None, ctx: Context, tmp_path: Path, name: str, family: str | None
) -> None:
    chosen = without(name, family)
    places = {
        "COLUMBINA_HOME": str(tmp_path / "home"),
        "COLUMBINA_AGENTS_HOME": str(tmp_path / "agents"),
    }

    composition = mount(ctx, chosen, env=places)
    await ctx.settled()

    enabled = [entry for entry in chosen if not entry.disabled]
    waiting = [
        f"{entry.id} ({entry.plugin}) is waiting for the service {PERMISSIONS.name!r}"
        for entry in enabled
        if family == "permissions" and entry.id in WAITS_FOR_PERMISSIONS
    ]
    assert composition.problems() == waiting
    # Nothing ever waits for the workflows, whichever family is left out.
    assert all(WORKFLOWS not in fiber.missing for fiber in composition.fibers.values())
    loaded = "workflows" in composition.fibers
    assert loaded == (name != "chat" and family != "workflows")
    if loaded:
        assert composition.fibers["workflows"].state is FiberState.ACTIVE
        assert ctx.use(TOOLS).registry["structured_output"].hidden
    assert (ctx.get(WORKFLOWS) is not None) == loaded
    tools, sources = TOOLS_OF_A_PROJECT, SOURCES_OF_A_PROJECT
    if name == "chat":
        tools, sources = tools - NOT_IN_A_CHAT_TOOLS, sources - NOT_IN_A_CHAT_SOURCES
    if family is not None:
        tools, sources = tools - GONE_TOOLS[family], sources - GONE_SOURCES[family]
    assert ctx.use(TOOLS).visible() == tools
    assert frozenset(ctx.use(AGENTS).context) == sources
