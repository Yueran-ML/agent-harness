"""The command that lists the workflows of a directory, shows one, and controls it.

This module is a plugin. Loading it registers the command ``/workflows``.

``/workflows`` lists the runs of the directory, the newest first. ``show``,
``log``, ``stop``, ``pause``, ``continue``, ``resume``, ``skip``, ``steer``
and ``reprompt`` take the id of a run: the whole id, its last eight letters, or
the beginning of either, as long as it names one run. ``continue`` may raise
the spending cap, and ``resume`` takes up a run that the user stopped: both are
asked for by the person, which no model can do through the tool. ``resume ID
--all`` reuses every finished call that comes again, wherever it stands.
``steer`` tells a running agent something, and ``reprompt`` gives a queued
call another prompt before it begins.

``saved`` lists the saved workflows, and ``save ID NAME`` saves the script
of a run as one of the project, or of the user with ``--home``; a file of
that name is written over only with ``--replace``. Saving, too, is the
person's: no tool of a model saves a workflow.

Only the commands are needed when the plugin is loaded. Where the workflows
are not loaded, the command is there all the same and says so: nothing waits
for a service that is switched off.
"""

import math
from collections.abc import Sequence
from datetime import datetime

from clavilux.agent import Agent
from clavilux.commands import COMMANDS, Command
from clavilux.kernel import Context
from clavilux.prices import Spent
from clavilux.workflows.directives import CURRENCIES, MONEY
from clavilux.workflows.saved import SaveRefused
from clavilux.workflows.script import ScriptInvalid
from clavilux.workflows.service import WORKFLOWS, Workflows
from clavilux.workflows.types import RunError
from clavilux.workflows.views import AgentRow, RunSummary

__all__ = ["apply", "inject", "name"]

name = "command-workflows"
inject = (COMMANDS,)

_USAGE = (
    "Usage: /workflows [list [--archived] | archive ID | restore ID | "
    "show ID | log ID | stop ID | pause ID | "
    "continue ID [CAP] | resume ID [--all] | skip ID KEY_OR_LABEL | "
    "steer ID KEY_OR_LABEL TEXT | reprompt ID KEY_OR_LABEL PROMPT | saved | "
    "save ID NAME [--home] [--replace]]"
)
_VERBS = {
    "archive",
    "restore",
    "show",
    "log",
    "stop",
    "pause",
    "continue",
    "resume",
    "skip",
    "steer",
    "reprompt",
}
_TOLD = {"steer", "reprompt"}
"""The verbs that name an agent of the run and then say something to it."""
_FLAGS = {"--home", "--replace"}
"""What ``save`` takes after the id and the name."""
_LISTED = 20
"""How many runs the list shows, the newest first."""
_ROWS = 200
"""How many agents of a run are shown."""
_LOG = 100
"""How many lines of the log of a run are shown, the last ones."""


def _header(run: RunSummary) -> str:
    counts = run.counts
    done = counts.done + counts.cached + counts.skipped
    held = "" if run.held is None else f"  held: {run.held.why}"
    money = Spent({item.currency: item.amount for item in run.spent}).told() or "—"
    started = datetime.fromtimestamp(run.started_at / 1000).strftime("%Y-%m-%d %H:%M")
    return (
        f"{run.run_id}  {run.name}  {run.status}  {done}/{run.agents}"
        f"{held}  {money}  started {started}"
    )


def _identified(runs: Sequence[RunSummary], prefix: str) -> str:
    for run in runs:
        if run.run_id == prefix:
            return run.run_id
    matches = [
        run.run_id
        for run in runs
        if run.run_id.startswith(prefix) or run.run_id.rsplit("-", 1)[-1].startswith(prefix)
    ]
    if not matches:
        raise RunError("NO_RUN", f"No workflow matches {prefix!r}.")
    if len(matches) != 1:
        raise RunError("RUN_STATE", f"The workflow id {prefix!r} is ambiguous; use a longer id.")
    return matches[0]


def _shown(run: RunSummary, rows: Sequence[AgentRow]) -> str:
    lines = [_header(run)]
    if run.held is not None:
        lines.append(f"Held: {run.held.said}")
    if run.detail:
        lines.append(run.detail)
    for phase in run.phases:
        lines.append(
            f"{phase.title}: {phase.done}/{phase.total} done, {phase.running} running, "
            f"{phase.failed} failed, {phase.queued} queued"
        )
        if phase.detail:
            lines.append(f"  {phase.detail}")
    lines.append("key  state  label  model  steps  tool  why")
    lines.extend(
        f"{row.key}  {row.state}  {row.label}  {row.model or '—'}  {row.steps}  "
        f"{row.tool or '—'}  {row.why or '—'}"
        for row in rows[:_ROWS]
    )
    if len(rows) > _ROWS:
        lines.append(f"… {len(rows) - _ROWS} more")
    return "\n".join(lines)


def _cap(text: str) -> dict[str, float]:
    # MONEY owns the syntax and currency aliases; a command omits the task's +.
    match = MONEY.fullmatch("+" + text)
    if match is None:
        raise ValueError("CAP must be an amount such as $40, ¥50, or 40 USD, without +.")
    prefix, first, second, suffix = match.groups()
    amount = float(first or second)
    if not math.isfinite(amount):
        raise ValueError("CAP must be finite.")
    return {CURRENCIES[(prefix or suffix).lower()]: amount}


def _key(rows: Sequence[AgentRow], named: str) -> str:
    for row in rows:
        if row.key == named:
            return row.key
    matches = [row.key for row in rows if row.label == named]
    if not matches:
        raise RunError("RUN_STATE", f"No agent has the key or label {named!r}.")
    if len(matches) != 1:
        raise RunError("RUN_STATE", f"The label {named!r} is ambiguous; use the agent's key.")
    return matches[0]


async def _saved(workflows: Workflows, agent: Agent) -> str:
    found = await workflows.saved.found(agent.cwd)
    lines = [f"{one.qualified}  {one.place}  {one.description}" for one in found.workflows.values()]
    lines += [
        f"{one.qualified}  {one.place}  passed over for one of the same name"
        for one in found.shadowed
    ]
    lines.extend(f"Invalid workflow {one.file}: {one.reason}" for one in found.invalid)
    return "\n".join(lines) or "No saved workflows."


async def _save(workflows: Workflows, agent: Agent, words: Sequence[str]) -> str:
    flags = set(words[2:])
    if len(words) < 2 or not flags <= _FLAGS or len(flags) != len(words) - 2:
        return _USAGE
    run_id = _identified(await workflows.listed(agent.cwd, superseded=True), words[0])
    path = await workflows.save(
        agent.cwd, run_id, words[1], home="--home" in flags, replace="--replace" in flags
    )
    note = (
        ""
        if "--home" in flags
        else (
            " Project workflows inherit the parent model. "
            "Save with --home to preserve model choices."
        )
    )
    return f"Saved workflow {run_id} as {words[1]} at {path}.{note}"


async def _run(workflows: Workflows, agent: Agent, rest: str) -> str:
    every = rest.split()
    if every == ["saved"]:
        return await _saved(workflows, agent)
    if every[:1] == ["save"]:
        return await _save(workflows, agent, every[1:])
    words = rest.split(maxsplit=2)
    if not words or words in (["list"], ["list", "--archived"]):
        if words == ["list", "--archived"]:
            runs = tuple(
                run for run in await workflows.listed(agent.cwd, archived=True) if run.archived
            )
        else:
            runs = await workflows.listed(agent.cwd)
        newest = sorted(runs, key=lambda run: (run.started_at, run.run_id), reverse=True)[:_LISTED]
        return "\n".join(_header(run) for run in newest) or "No workflows in this workspace."
    verb = words[0]
    if len(words) < 2 or verb not in _VERBS:
        return _USAGE
    extra = words[2] if len(words) == 3 else ""
    told = extra.split(maxsplit=1) if verb in _TOLD else []
    if (
        (extra and verb not in {"continue", "skip", "resume", *_TOLD})
        or (verb == "skip" and not extra)
        or (verb == "resume" and extra not in {"", "--all"})
        or (verb in _TOLD and len(told) != 2)
    ):
        return _USAGE
    caps = _cap(extra) if verb == "continue" and extra else None
    if verb in {"archive", "restore"}:
        run_id = _identified(
            await workflows.listed(agent.cwd, superseded=True, archived=True), words[1]
        )
        await workflows.archive(agent.cwd, run_id, archived=verb == "archive")
        return f"{'Archived' if verb == 'archive' else 'Restored'} workflow {run_id}."
    run_id = _identified(await workflows.listed(agent.cwd, superseded=True), words[1])
    if verb in {"show", "log", "skip", *_TOLD}:
        summary, rows, log, _, _ = await workflows.detail(agent.cwd, run_id)
        if verb == "show":
            return _shown(summary, rows)
        if verb == "log":
            return "\n".join(log[-_LOG:]) or "No log lines for this workflow."
        if verb == "skip":
            workflows.skip(run_id, _key(rows, extra))
            return f"Skipping {extra} in workflow {run_id}."
        named, said = told
        if verb == "steer":
            workflows.steer(run_id, _key(rows, named), said)
            return f"Told {named} in workflow {run_id}."
        workflows.reprompt(run_id, _key(rows, named), said)
        return f"Gave {named} in workflow {run_id} another prompt."
    if verb == "resume":
        run = await workflows.resume(
            agent.cwd, run_id, parent=agent, user_requested=True, reuse_all=extra == "--all"
        )
        return f"Workflow {run_id} resumed as {run.id}."
    if verb == "stop":
        workflows.stop(run_id)
        return f"Stopping workflow {run_id}."
    if verb == "pause":
        workflows.pause(run_id)
        return f"Paused workflow {run_id}."
    workflows.proceed(run_id, caps)
    return f"Continued workflow {run_id}."


def apply(ctx: Context, config: object) -> None:
    """Register the command without making workflows a required dependency."""

    async def execute(agent: Agent, rest: str) -> str:
        workflows = ctx.get(WORKFLOWS)
        if workflows is None:
            return "Workflows are disabled."
        try:
            return await _run(workflows, agent, rest)
        except (RunError, ValueError, SaveRefused) as error:
            return str(error)
        except ScriptInvalid as error:
            return f"The script of the workflow cannot run:\n{error}"

    ctx.use(COMMANDS).registry.add(
        ctx,
        "workflows",
        Command(execute, "List the workflows of this directory, show one, or control it."),
    )
