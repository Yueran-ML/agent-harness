"""The command line of Clavilux.

``clavilux`` holds a conversation at the terminal, and ``clavilux run TASK``
gives an agent one task. Without a command the first is meant, so
``clavilux --continue`` is ``clavilux chat --continue``. ``clavilux serve``
holds a conversation for another program, which talks to it over its standard
input and output. ``clavilux sessions``
lists, shows and copies the sessions that are stored, without a conversation.
``clavilux hooks`` lists the hooks of a directory, and trusts those of its
project or takes that trust back. ``clavilux setup`` asks which service the
model is to come from and for its key, and writes both down. For another
program it does that without a question: ``clavilux setup --list`` says what
is set up, and ``clavilux setup --from-stdin`` stores what a document on its
standard input says, each with one document of JSON on its standard output.
``clavilux login github`` signs in to GitHub with a code that the user enters
there, ``clavilux login --status`` says who is signed in, and
``clavilux logout github`` deletes the sign-in, each with lines of JSON for
another program where ``--json`` asks for them. ``clavilux doctor`` sees
whether a session could start, and says what is in the way: the service and
its key, the shell, or the sandbox. ``clavilux feishu`` is an assistant that
its owner talks to in Feishu, see :mod:`clavilux.feishu.bot`. Its app is set
up at a terminal with ``--setup`` or by another program with ``--from-stdin``,
and with ``--json`` another program reads how it is doing, in lines of JSON,
and stops it by closing its standard input.

Either way the program is built from layers, which are lists of plugin
entries: first the profile, then the patch of the user, then the patches named
on the command line, and last what the command line itself asks for. The
entry called ``frontend`` provides what is then run.

The command line changes only what it names. A setting that it leaves open
stays as the layers before it have it.

``clavilux sessions`` builds the same layers and loads two of their entries,
the ones called ``session`` and ``agent``: they know what a log holds. So the
sessions that it finds are the ones that the profile stores, and no model is
needed to look at them.

``clavilux hooks`` builds the same layers and loads none of their entries.
It reads the config of the one that has the hooks run, so the files that it
shows and the record that it writes are the ones that a session of the
profile goes by.

What the agent may do is the business of the entry called ``permissions``:
``--permission`` names its preset, and each ``--allow`` adds a rule to the
rules that it has.

Where the model comes from is the business of two entries: the one called
``model``, which loads the adapter, and the frontend, which says which model
of which provider it talks to. A service is a name for what both of them
need, see :mod:`clavilux.llm.services`. The service that
``clavilux setup`` wrote down is put into the profile before the patches
are applied, so a patch still has the last word. ``--provider`` and the
variable ``CLAVILUX_PROVIDER`` are what the command line asks for, and are
put in last. Either way only a profile whose entry ``model`` loads an
adapter of a model service is changed.
"""

import argparse
import asyncio
import contextlib
import getpass
import importlib.util
import json
import logging
import os
import shutil
import signal
import sys
import time
import webbrowser
from collections.abc import Awaitable, Callable, Mapping, Sequence
from importlib import resources
from pathlib import Path
from typing import Any, NoReturn, cast, get_args

import yaml
from pydantic import ValidationError

import clavilux
from clavilux import files, former
from clavilux.apps import (
    FRONTEND,
    schedules_command,
    search_key,
    video_command,
    voice_command,
    worktrees_command,
)
from clavilux.apps import doctor as health
from clavilux.apps import hooks as written_hooks
from clavilux.apps import sessions as stored_sessions
from clavilux.apps import setup as chosen_service
from clavilux.apps.common import when_the_input_closes
from clavilux.apps.serve import wire as serve_wire
from clavilux.apps.serve.wire import WIRE, Wire
from clavilux.apps.terminal_text import escaped, harmless
from clavilux.apps.thinking import EFFORTS
from clavilux.context import reasoning_language
from clavilux.feishu import setup as feishu_setup
from clavilux.feishu import store as feishu_store
from clavilux.feishu.app import FeishuError
from clavilux.github import oauth, signing, store
from clavilux.github.app import GitHubError, web_of
from clavilux.github.client import GitHub
from clavilux.github.store import Tokens
from clavilux.hooks import Config as HooksConfig
from clavilux.kernel import (
    Change,
    CompositionError,
    Context,
    Entry,
    Insert,
    Layer,
    flatten,
    interpolate,
    mount,
    parse_layer,
)
from clavilux.llm.services import PRESETS, Service, adapter_config, protocol_at
from clavilux.permissions import Preset
from clavilux.qq import memory as qq_memory
from clavilux.qq import setup as qq_setup
from clavilux.qq import store as qq_store
from clavilux.qq.app import QqError
from clavilux.session import SESSIONS, SessionError
from clavilux.spelling import real, spelled
from clavilux.stats import told as stats_told
from clavilux.web import keys as web_keys
from clavilux.wecom import setup as wecom_setup
from clavilux.wecom import store as wecom_store
from clavilux.wecom.app import WecomError

__all__ = ["main"]

_FRONTEND = "frontend"
_SCHEDULES = "schedules"
_CALLERS = (_FRONTEND, _SCHEDULES)
"""The entries that call a model: the tasks that run at set times call the one of the frontend."""
_PERMISSIONS = "permissions"
_SANDBOX = "sandbox"
_INTERRUPTED = 130
_CHAT = "chat"
_RUN = "run"
_SERVE = "serve"
_ACP = "acp"
_SESSIONS = "sessions"
_KNOW_THE_LOG = ("session", "agent", "verdicts", "prices", "checkpoints")
"""The entries that are enough to read a stored session: its log, the events of the inbox, what
was said of its turns, and what its requests cost."""
_HOOKS = "hooks"
_RUNS_THE_HOOKS = "clavilux.hooks"
"""The plugin whose config says where the hook files and the record of trust lie."""
_NOT_A_COMMAND = ("-h", "--help", "--version")
"""What may stand first on the command line without meaning the conversation."""
_SETUP = "setup"
_LOGIN = "login"
_LOGOUT = "logout"
_GITHUB = "github"
_SHOWN_REPOSITORIES = 20
"""How many repositories a person is shown, before how many more there are."""
_STOPPED = "the sign-in was stopped"
_DOCTOR = "doctor"
_BALANCE = "balance"
_REASONING_LANGUAGE = "reasoning-language"
_NO_LANGUAGE = "none"
"""What chooses no language of reasoning."""
_FEISHU = "feishu"
_FEISHU_WRITABLE = "feishu-writable"
"""The profile of the assistant in Feishu where its agent may change the files of its directory."""
_WECOM = "wecom"
_WECOM_WRITABLE = "wecom-writable"
_QQ = "qq"
"""The profile of the assistant in WeCom where its agent may change the files of its directory."""
_FEISHU_DOCUMENT = 64 * 1024
"""How many bytes the document of an app that another program gives may be long."""
_MODEL = "model"
_SPEAKS_OPENAI = "clavilux.llm.adapters.openai_chat"
"""The plugin that talks to every service that has a name, but Anthropic."""
_SPEAKS_ANTHROPIC = "clavilux.llm.adapters.anthropic_messages"
"""The plugin that talks to Anthropic."""
_SPEAKS_RESPONSES = "clavilux.llm.adapters.openai_responses"
"""The plugin that talks to OpenAI itself."""
_ADAPTERS = {
    "openai-chat": _SPEAKS_OPENAI,
    "openai-responses": _SPEAKS_RESPONSES,
    "anthropic": _SPEAKS_ANTHROPIC,
}
"""The plugin that talks to a service, by the protocol that the service speaks."""
_STORED_KEYS = "${CLAVILUX_HOME}/" + chosen_service.KEYS
"""Where the keys lie that the user stored, as a config says it."""


class _UsageError(Exception):
    """The command line asks for something that cannot be done."""


def _bundles() -> list[str]:
    """Return the names of the profiles that come with Clavilux."""
    files = resources.files("clavilux.bundles").iterdir()
    return sorted(file.name.removesuffix(".yml") for file in files if file.name.endswith(".yml"))


def _bundle(name: str) -> Layer:
    """Return the profile that comes with Clavilux under ``name``."""
    if name not in _bundles():
        raise KeyError(name)
    text = resources.files("clavilux.bundles").joinpath(f"{name}.yml").read_text(encoding="utf-8")
    return parse_layer(text, source=f"profile {name}")


def _file_layer(path: Path) -> Layer:
    try:
        text = path.read_text(encoding="utf-8")
    except UnicodeDecodeError as error:
        raise _UsageError(f"{path} is not a UTF-8 profile") from error
    except OSError as error:
        raise _UsageError(f"{path} cannot be read: {error.strerror}") from error
    return parse_layer(text, source=str(path))


def _profile(name: str) -> Layer:
    """A built-in name always selects the bundled profile. Files can use an explicit path."""
    if name in _bundles():
        return _bundle(name)
    path = Path(name)
    if path.is_file():
        return _file_layer(path)
    try:
        return _bundle(name)
    except KeyError:
        known = ", ".join(_bundles())
        raise _UsageError(
            f"there is no profile {name!r}. The profiles that come with Clavilux are: {known}"
        ) from None


def _config_of(entry: Entry | Change) -> dict[str, Any]:
    """Return a copy of the config of an entry, which the command line is about to add to."""
    config: object = entry.config
    if config is None:
        return {}
    if not isinstance(config, dict):
        raise _UsageError(f"the config of the entry {entry.id!r} is not a mapping")
    return dict(cast("dict[str, Any]", config))


def _call_of(config: dict[str, Any]) -> dict[str, Any]:
    """Return a copy of what the config of the frontend says of the model."""
    said: object = config.get("model")
    if said is None:
        return {}
    if not isinstance(said, dict):
        raise _UsageError(f"the entry {_FRONTEND!r} has a 'model' that is not a mapping")
    return dict(cast("dict[str, Any]", said))


def _served(
    entries: list[Entry],
    service: Service,
    env: Mapping[str, str],
    model: str | None,
    *,
    thinks: bool = True,
) -> bool:
    """Point the adapter of the entries and their frontend at a service.

    The config of the adapter is written anew as a whole: what a profile
    says of one service says nothing of another. So is its plugin, which is
    the one for the protocol of the service. Of what the frontend and the
    tasks at set times say of the model, the provider, the model and the
    size of its window change, and how much it reasons where the user chose
    that for the service. The rest stays.

    Args:
        entries: The entries. They are changed in place.
        service: The service.
        env: The environment. The variables that name the model and the size
            of its window go before what is known of the service.
        model: The model that the command line names, if it names one.
        thinks: Whether the level that the user chose for the service is
            asked for. It is not where another service is to be served.

    Returns:
        Whether there was an adapter to point. Nothing is changed where
        there is none.

    Raises:
        _UsageError: Nothing names a model, and the service has none that
            is used by default.
    """
    at = next(
        (
            position
            for position, entry in enumerate(entries)
            if entry.id == _MODEL and entry.plugin in _ADAPTERS.values() and not entry.disabled
        ),
        None,
    )
    if at is None:
        return False
    named = model or env.get("CLAVILUX_MODEL") or service.model
    if named is None:
        raise _UsageError(
            f"no model is named for the service {service.name}, and it has none that is used "
            "by default. Name one with --model, or choose one with 'clavilux setup'"
        )
    chosen_service.check_address(service, env)
    config = adapter_config(service, _STORED_KEYS, env)
    plugin = _ADAPTERS[protocol_at(service, env)]
    entries[at] = entries[at].model_copy(update={"plugin": plugin, "config": config})
    for position, entry in enumerate(entries):
        if entry.id in _CALLERS and not entry.disabled:
            config = _config_of(entry)
            call = _call_of(config)
            call["provider"] = service.name
            # A dollar sign of a name stands for itself. The variable is named, and not
            # what it holds, the way a profile names it.
            call["model"] = (
                "${CLAVILUX_MODEL}"
                if model is None and env.get("CLAVILUX_MODEL")
                else named.replace("$", "$$")
            )
            if env.get("CLAVILUX_CONTEXT_WINDOW"):
                call["context_window"] = "${CLAVILUX_CONTEXT_WINDOW}"
            elif service.context_window is not None and named == service.model:
                call["context_window"] = service.context_window
            else:
                # What is known of the size is known of one model, and what a profile says
                # of it is said of the model of another service.
                call.pop("context_window", None)
            if thinks:
                _thinks(call, service.effort)
            config["model"] = call
            entries[position] = entry.model_copy(update={"config": config})
    return True


def _thinks(call: dict[str, Any], effort: str | None) -> None:
    """Have a call think as hard as the user chose for its service, over what the profile says.

    The default asks for nothing. Where the user chose nothing, the profile decides.
    """
    if effort == "default":
        call.pop("reasoning", None)
    elif effort is not None:
        call["reasoning"] = effort


def _thinks_as_kept(entries: list[Entry], stored: chosen_service.Chosen) -> None:
    """Have the frontend think as hard as the user chose for the service that its profile names.

    Where no service is chosen the profile talks to the service that it names, and a level that
    was kept for that service holds all the same. So it does for the tasks at set times. The
    entries are changed in place.
    """
    for position, entry in enumerate(entries):
        if entry.id in _CALLERS and not entry.disabled:
            config = _config_of(entry)
            call = _call_of(config)
            provider = call.get("provider")
            said = stored.services.get(provider) if isinstance(provider, str) else None
            if said is None or said.effort is None:
                continue
            _thinks(call, said.effort)
            config["model"] = call
            entries[position] = entry.model_copy(update={"config": config})


def _permit(entries: list[Entry], args: argparse.Namespace) -> None:
    """Hand the preset and the rules of the command line to the entry of the permissions."""
    if args.permission is None and not args.allow:
        return
    for position, entry in enumerate(entries):
        if entry.id == _PERMISSIONS and not entry.disabled:
            config = _config_of(entry)
            if args.permission is not None:
                config["preset"] = args.permission
            if args.allow:
                rules: object = config.get("allow") or []
                if not isinstance(rules, list):
                    raise _UsageError(
                        f"the entry {_PERMISSIONS!r} has rules under 'allow' that are not a list"
                    )
                config["allow"] = [*cast("list[object]", rules), *args.allow]
            entries[position] = entry.model_copy(update={"config": config})
            return
    raise _UsageError(
        f"the profile has no entry {_PERMISSIONS!r}, or it is disabled, so --permission and "
        "--allow have nothing to change"
    )


def _held(entries: list[Entry], args: argparse.Namespace) -> None:
    """Hand what the command line says runs the commands to the entry of the sandbox."""
    if args.sandbox is None:
        return
    for position, entry in enumerate(entries):
        if entry.id == _SANDBOX and not entry.disabled:
            config = _config_of(entry)
            config["provider"] = args.sandbox.replace("$", "$$")
            entries[position] = entry.model_copy(update={"config": config})
            return
    raise _UsageError(
        f"the profile has no entry {_SANDBOX!r}, or it is disabled, so --sandbox has nothing "
        "to change"
    )


def _flattened(
    args: argparse.Namespace,
    home: Path,
    first: Callable[[list[Entry]], object] | None = None,
) -> list[Entry]:
    """Return the entries of the profile, with the patches of the user and of the command line.

    Args:
        args: What the command line says.
        home: The home of the program.
        first: Changes the entries of the profile before a patch is applied
            to them.
    """
    entries = flatten([_profile(args.profile)], lookup=_bundle)
    if first is not None:
        first(entries)
    layers = [Layer(patch=(Insert(insert=tuple(entries)),))]
    mine = home / "config.yml"
    if mine.is_file():
        layer = _file_layer(mine)
        known = {entry.id: entry for entry in entries}
        ops: list[Change | Insert] = []
        for op in layer.patch:
            if isinstance(op, Insert):
                known.update({entry.id: entry for entry in op.insert})
            elif op.id not in known:
                print(
                    f"clavilux: {mine}: skipping {op.id!r}, absent from {args.profile!r}",
                    file=sys.stderr,
                )
                continue
            elif (
                op.id in (_PERMISSIONS, "workflows")
                and isinstance(op.config, dict)
                and op.plugin in (None, known[op.id].plugin)
            ):
                # Keep the paths to per-user policy and workflow files. In
                # particular never merge credentials into a replacement model.
                old = known[op.id]
                if isinstance(old.config, dict):
                    config = {**_config_of(old), **_config_of(op)}
                    if op.id == "permissions" and args.profile in ("chat", "feishu", "wecom", "qq"):
                        config["preset"] = _config_of(old).get("preset", "read-only")
                    op = op.model_copy(update={"config": config})
                    known[op.id] = old.model_copy(update={"config": config})
            ops.append(op)
        layers.append(layer.model_copy(update={"patch": tuple(ops)}))
    layers.extend(_file_layer(Path(patch)) for patch in args.patch)
    resolved = flatten(layers)
    if any(entry.id == "mcp" and entry.disabled for entry in resolved):
        resolved = [
            entry.model_copy(update={"disabled": True})
            if entry.plugin == "clavilux.mcp.server"
            else entry
            for entry in resolved
        ]
    return resolved


def _entries_that_know_the_log(args: argparse.Namespace, home: Path) -> list[Entry]:
    """Work out the entries that are enough to look at stored sessions."""
    entries = [
        entry
        for entry in _flattened(args, home)
        if entry.id in _KNOW_THE_LOG and not entry.disabled
    ]
    if _KNOW_THE_LOG[0] not in [entry.id for entry in entries]:
        raise _UsageError(
            f"the profile has no entry {_KNOW_THE_LOG[0]!r}, or it is disabled, so there are "
            "no stored sessions to look at"
        )
    return entries


def _config_of_the_hooks(
    args: argparse.Namespace, home: Path, env: Mapping[str, str]
) -> HooksConfig:
    """Work out where a session of the profile has its hooks from."""
    for entry in _flattened(args, home):
        # What an entry is called says nothing about what it loads.
        if entry.plugin == _RUNS_THE_HOOKS and not entry.disabled:
            try:
                config = interpolate(entry.config, env)
            except CompositionError as error:
                raise CompositionError(f"entry {entry.id!r}: {error}") from error
            try:
                return HooksConfig.model_validate({} if config is None else config)
            except ValidationError as error:
                raise _UsageError(
                    f"{entry.id} ({entry.plugin}) has an invalid config: {error}"
                ) from error
    raise _UsageError(
        f"the profile runs no hooks: none of its entries loads {_RUNS_THE_HOOKS}, or the one "
        "that does is disabled. So there are no hooks to look at"
    )


def _entries(args: argparse.Namespace, home: Path, env: Mapping[str, str]) -> list[Entry]:
    """Work out the plugin entries that the command line asks for."""
    if args.command == _CHAT and args.resume and args.session_id is not None:
        raise _UsageError(
            "--continue takes up the session that was used last, and --session-id names one: "
            "give one of the two"
        )
    stored = chosen_service.chosen(home)
    named = args.provider or env.get("CLAVILUX_PROVIDER")

    def as_chosen(profile: list[Entry]) -> None:
        # A profile that talks to its model in another way is left as it is. Where the command
        # line names a service, the level that was kept for another one is not what it asks.
        selected = stored.use
        if not named and selected is None:
            for entry in profile:
                if entry.id == _FRONTEND and not entry.disabled:
                    provider = _call_of(_config_of(entry)).get("provider")
                    own = stored.services.get(provider) if isinstance(provider, str) else None
                    if own and (own.base_url or own.model or own.context_window):
                        selected = provider
                    break
        if selected is not None and not named:
            service = chosen_service.service_named(selected, stored)
            _served(profile, service, env, args.model, thinks=True)
        elif not named:
            _thinks_as_kept(profile, stored)

    entries = _flattened(args, home, as_chosen)
    _permit(entries, args)
    _held(entries, args)
    if named:
        service = chosen_service.service_named(named, stored)
        if not _served(entries, service, env, args.model, thinks=True):
            raise _UsageError(
                f"the profile has no entry {_MODEL!r} that loads {_SPEAKS_OPENAI}, "
                f"{_SPEAKS_RESPONSES} or {_SPEAKS_ANTHROPIC}, or it is disabled, so there is "
                f"nothing to point at the service {named}"
            )
    if args.model is not None:
        # The tasks at set times call the model that the frontend calls.
        itself = args.model.replace("$", "$$")
        for position, entry in enumerate(entries):
            if entry.id == _SCHEDULES and not entry.disabled:
                config = _config_of(entry)
                config["model"] = {**_call_of(config), "model": itself}
                entries[position] = entry.model_copy(update={"config": config})
    for position, entry in enumerate(entries):
        if entry.id == _FRONTEND:
            if entry.disabled:
                raise _UsageError(
                    f"the entry {_FRONTEND!r} is disabled, so there is nothing to run the task"
                )
            config = _config_of(entry)
            # A dollar sign in the name of the working directory is a dollar sign, and no
            # variable of the environment.
            if args.cwd is not None:
                if not Path(args.cwd).is_dir():
                    # Otherwise an agent would be sent to work where nothing is.
                    raise _UsageError(f"the working directory {args.cwd!r} is not a directory")
                config["cwd"] = str(_resolved(Path(args.cwd))).replace("$", "$$")
            config.setdefault("cwd", str(_resolved(Path())).replace("$", "$$"))
            # Whoever is served says over the wire which session is to be open.
            if args.command not in (_SERVE, _ACP) and args.session_id is not None:
                config["session_id"] = args.session_id
            if args.command in (_RUN, _CHAT, _SERVE) and args.permission is not None:
                config["explicit_permission"] = args.permission
            if args.model is not None:
                config["model"] = {**_call_of(config), "model": args.model.replace("$", "$$")}
            if args.command == _RUN:
                # The task goes to the model as the user wrote it. A dollar sign in it names no
                # variable of the environment, whose value would be sent to the service.
                config["task"] = args.task.replace("$", "$$")
                if args.json is not None:
                    config["json_lines"] = args.json
                if args.output_schema is not None:
                    # A dollar sign in the path of the schema is a dollar sign as well.
                    schema = str(Path(args.output_schema).resolve())
                    config["output_schema"] = schema.replace("$", "$$")
            elif args.command in (_FEISHU, _WECOM, _QQ):
                if args.effort is not None:
                    # How hard the model of the assistant thinks, over what holds for all.
                    call = _call_of(config)
                    _thinks(call, args.effort)
                    config["model"] = call
                if args.json:
                    # Another program reads how the assistant is doing, and stops it.
                    config["json_lines"] = True
                if args.profile in (_FEISHU_WRITABLE, _WECOM_WRITABLE):
                    # It runs only where its owner lets it, and changes files in its directory.
                    config["writable"] = True
                if args.language is not None:
                    config["language"] = args.language
            elif args.command == _CHAT and args.resume:
                config["resume"] = True
                # Which session to take up is said here. One that a profile names is not it.
                config.pop("session_id", None)
            entries[position] = entry.model_copy(update={"config": config})
            return entries
    raise _UsageError(
        f"the profile has no entry {_FRONTEND!r}, so there is nothing to run the task"
    )


def _dump(entries: Sequence[Entry]) -> str:
    """Return the entries as YAML, with the references to the environment as they were written."""
    plain = [
        entry.model_dump(exclude_defaults=True) | {"id": entry.id, "plugin": entry.plugin}
        for entry in entries
    ]
    ordered = [
        {key: item[key] for key in ("id", "plugin", "config", "disabled") if key in item}
        for item in plain
    ]
    return yaml.safe_dump(ordered, sort_keys=False, allow_unicode=True)


def _tell(message: str) -> None:
    """Say something to whoever started the program.

    What is said may name a file or repeat what a file holds, so it is made fit for a
    terminal first.
    """
    print(harmless(f"clavilux: {message}"), file=sys.stderr)


class _Fit(logging.Formatter):
    """Writes a record of the log so that a terminal shows it and does not act on it."""

    def format(self, record: logging.LogRecord) -> str:
        """Return the record as text, with what a terminal would act on made harmless."""
        return harmless(super().format(record))


class _Parser(argparse.ArgumentParser):
    """Reads the command line, and says what is wrong with it in a form fit for a terminal.

    What is wrong is said with the words that were given, and whatever starts
    the program may have them from somewhere else. The commands are read by
    parsers of this kind too.
    """

    def error(self, message: str) -> NoReturn:
        """Say what is wrong with the command line, and end the program."""
        super().error(harmless(message))


async def _loaded(
    entries: Sequence[Entry],
    env: Mapping[str, str],
    then: Callable[[Context], Awaitable[int]],
    wire: Wire | None = None,
) -> int:
    """Load the entries, do what is to be done with them, and unload everything again.

    Args:
        entries: The entries.
        env: The environment that their configs refer to.
        then: Does what is to be done, and returns the exit code.
        wire: The wire that the program speaks over, if it serves another one.
    """
    root = Context()
    notices = None
    try:
        if wire is not None:
            root.provide(WIRE, wire)
            notices = serve_wire.Notices()
            root.provide(serve_wire.NOTICES, notices)
            logging.getLogger("clavilux").addHandler(notices)
        composition = mount(root, entries, env=env)
        await root.settled()
        problems = composition.problems()
        if problems:
            for problem in problems:
                _tell(str(problem))
            return 2
        return await then(root)
    finally:
        if notices is not None:
            logging.getLogger("clavilux").removeHandler(notices)
            notices.close()
        await root.fiber.dispose()


async def _run(entries: Sequence[Entry], env: Mapping[str, str], wire: Wire | None = None) -> int:
    """Load the entries, run the frontend, and unload everything again."""
    entries = await asyncio.to_thread(_spelled_where, entries, env)

    async def run(root: Context) -> int:
        frontend = root.get(FRONTEND)
        if frontend is None:
            plugin = next(entry.plugin for entry in entries if entry.id == _FRONTEND)
            _tell(f"the entry {_FRONTEND!r} loads {plugin}, which provides nothing to run the task")
            return 2
        return await frontend.run()

    return await _loaded(entries, env, run, wire)


async def _serve(entries: Sequence[Entry], env: Mapping[str, str], command: str) -> int:
    """Take the standard input and output for the protocol, and then load and run.

    They are taken before a single plugin is loaded. A plugin that prints
    while it loads would otherwise put its words where the first answer
    belongs. From here on, what is printed goes to the standard error.
    """
    try:
        wire = serve_wire.taken()
    except OSError as error:
        _tell(
            f"'clavilux {command}' talks over its standard input and output, and this "
            f"process has none: {error}"
        )
        return 2
    return await _run(entries, env, wire)


def _resolved(directory: Path) -> Path:
    """Return a working directory with its links followed and its names spelled as on the disk.

    What is kept of a working directory, its sessions among it, is kept under its path. The disk
    that macOS comes with takes a name in another case for the same name, and so the directory
    written in another case finds what was kept under the spelling of the disk.
    """
    return real(directory)


def _spelled_where(entries: Sequence[Entry], env: Mapping[str, str]) -> list[Entry]:
    """Return the entries with the names of the directory of the frontend spelled as on the disk.

    The directory that the command line names, or the one that the program was started in, is
    resolved already (:func:`_resolved`), and written so that a dollar sign in its name stands for
    itself. A profile may give the frontend a directory of its own, written out or in a variable,
    and its sessions are kept under its path as well. So once the variables are filled in, it is
    spelled as the disk spells it, and its links are kept as they were. What is written back is
    filled in again as it is loaded, so its dollar signs are doubled. A reference that cannot be
    filled in is left for the loading to tell of.
    """
    kept = list(entries)
    for position, entry in enumerate(kept):
        given: object = entry.config
        if entry.id != _FRONTEND or not isinstance(given, dict):
            continue
        config = cast("dict[str, object]", given)
        written = config.get("cwd")
        if not isinstance(written, str):
            continue
        try:
            filled = str(interpolate(written, env))
        except CompositionError:
            continue
        where = str(spelled(Path(filled)))
        if where != filled:
            changed = {**config, "cwd": where.replace("$", "$$")}
            kept[position] = entry.model_copy(update={"config": changed})
    return kept


async def _look(entries: Sequence[Entry], env: Mapping[str, str], args: argparse.Namespace) -> int:
    """Load what knows the log, and list, show or copy the sessions that are stored."""
    cwd = _resolved(Path() if args.cwd is None else Path(args.cwd))

    async def look(root: Context) -> int:
        if root.get(SESSIONS) is None:
            # What an entry is called says nothing about what its plugin provides.
            _tell(
                f"the entry {_KNOW_THE_LOG[0]!r} of this profile provides no sessions, so "
                "there are none to look at"
            )
            return 2
        try:
            if args.what == stored_sessions.STATS:
                tally = stored_sessions.counted_sessions(
                    root,
                    cwd,
                    everywhere=args.all,
                    days=args.days,
                    now_ms=round(time.time() * 1000),
                )
                if args.json:
                    _answer(tally.as_json())
                    return 0
                told = stats_told(tally)
            elif args.what == stored_sessions.EXPORT:
                page = stored_sessions.exported_session(root, cwd, args.id, args.format)
                if args.out is None:
                    sys.stdout.write(harmless(page) if sys.stdout.isatty() else page)
                else:
                    await asyncio.to_thread(files.replaced, Path(args.out), page.encode("utf-8"))
                    print(harmless(f"Written to {args.out}"))
                return 0
            else:
                told = await stored_sessions.run(
                    root, cwd, args.what, getattr(args, "id", None), args.copy_id
                )
        except (SessionError, ValueError, OSError) as error:
            _tell(str(error))
            return 2
        # What a session holds was written by users and by models.
        print(harmless(told))
        return 0

    return await _loaded(entries, env, look)


def _hooks(args: argparse.Namespace, home: Path, env: Mapping[str, str]) -> int:
    """List the hooks of a working directory, or change whether those of its project are trusted."""
    config = _config_of_the_hooks(args, home, env)
    cwd = Path() if args.cwd is None else Path(args.cwd)
    if not cwd.is_dir():
        raise _UsageError(f"the working directory {args.cwd!r} is not a directory")

    def show(told: str) -> None:
        # What a hook file holds was written by the user, or by whoever wrote the project.
        print(harmless(told))
        # Whoever goes on after this may go by it that the text has left the program.
        sys.stdout.flush()

    try:
        written_hooks.run(config, cwd.resolve(), args.what, show)
    except written_hooks.HooksError as error:
        _tell(str(error))
        return 2
    except OSError as error:
        _tell(f"what there is to say about the hooks could not be written: {error}")
        return 2
    return 0


def _answer(document: Mapping[str, object]) -> None:
    """Write a document of JSON to the standard output, on a line of its own.

    A program reads it, and a person may look at it at a terminal. So what a
    terminal would act on is written by its number, which says the same to
    whoever reads the JSON.
    """
    sys.stdout.write(escaped(json.dumps(document, ensure_ascii=False)) + "\n")


def _from_another_program(option: str) -> bytes:
    """Return what another program wrote to the standard input, as the bytes that came.

    No more is read than a document may be long, and one byte. A document
    without end is not waited for.

    Args:
        option: The option of ``clavilux setup`` that reads the document.

    Raises:
        SetupError: The standard input is a terminal, or there is none that
            can be read.
    """
    try:
        # Windows says of a standard input that leads nowhere that it is a terminal too.
        if sys.stdin.isatty():
            raise chosen_service.SetupError(
                f"'clavilux setup {option}' reads what another program writes to its "
                "standard input, and this one is a terminal, or leads nowhere. A key that is "
                "typed at a terminal is shown. 'clavilux setup' asks for it without showing it"
            )
        # The bytes, and not the text that the system would make of them: a document is
        # UTF-8 whatever the system takes its text for.
        return sys.stdin.buffer.read(chosen_service.MAX_DOCUMENT_BYTES + 1)
    except (AttributeError, OSError, ValueError):
        # A process that was started without a standard input has none, or one that is closed.
        raise chosen_service.SetupError(
            f"'clavilux setup {option}' reads a document from its standard input, and this "
            "process has none that can be read"
        ) from None


def _setup_for_a_program(args: argparse.Namespace, home: Path, env: Mapping[str, str]) -> int:
    """Say what is set up, or store what a document says, for another program.

    The standard output holds one document of JSON and nothing else: what
    was asked for, or what is wrong, in a sentence. What a person would be
    shown goes to the standard error.

    Whoever interrupts the storing is answered nothing, since what was stored
    by then may be the key, or the key and what was chosen.
    """

    def show(told: str) -> None:
        # Written, and not printed: what is printed to a standard error that is not there
        # goes to the standard output, which is for the answer alone. And a standard error
        # that takes nothing does not keep the answer back. By then the key may be stored.
        with contextlib.suppress(AttributeError, OSError, ValueError):
            sys.stderr.write(harmless(told) + "\n")

    try:
        if args.list:
            answer = chosen_service.listed(home, env)
        elif args.check:
            document = _from_another_program("--check")
            answer = asyncio.run(chosen_service.checked(home, env, document, show))
        elif args.forget is not None:
            forgot = chosen_service.forget(home, args.forget, show, key_only=args.key_only)
            what = {"name": args.forget, "key": forgot.key, "chosen": forgot.chosen}
            answer: dict[str, object] = {"forgotten": what}
            if forgot.unasked is not None:
                answer["unasked"] = forgot.unasked
        else:
            document = _from_another_program("--from-stdin")
            # A document of a service and the level of effort for it alone changes that level.
            effort = chosen_service.effort_stored(home, document)
            if effort is None:
                answers = chosen_service.given(home, env, document, show)
                kept = chosen_service.store(home, env, answers, show)
                answer = chosen_service.stored(answers, kept, env)
            else:
                answer = effort
    except chosen_service.SetupError as error:
        _answer({"error": str(error), "kind": error.kind})
        return 2
    _answer(answer)
    # A service that listed no models is answered as an error is.
    return 2 if "error" in answer else 0


def _setup(args: argparse.Namespace, home: Path, env: Mapping[str, str]) -> int:
    """Ask for the service of the model and its key and store them, or do what an option says."""

    def show(told: str) -> None:
        # What is told names files, and repeats what a person typed or a file holds.
        print(harmless(told))

    def asked(question: str) -> str:
        return input(harmless(question))

    def asked_unseen(question: str) -> str:
        return getpass.getpass(harmless(question))

    if args.key_only and args.forget is None:
        raise _UsageError("--key-only goes with --forget")
    if args.json and args.forget is None:
        raise _UsageError(
            "--json goes with --forget. What setup does for another program besides is "
            "answered in JSON as it is"
        )
    if args.list or args.from_stdin or args.check or args.json:
        return _setup_for_a_program(args, home, env)
    if args.forget is not None:
        chosen_service.forget(home, args.forget, show, key_only=args.key_only)
        return 0
    if not (sys.stdin.isatty() and sys.stdout.isatty()):
        raise _UsageError(
            "'clavilux setup' asks its questions at a terminal, and this is none. A key can "
            "be given in the environment variable of its service instead"
        )
    try:
        answers = chosen_service.asked(home, env, asked, asked_unseen, show)
    except (EOFError, KeyboardInterrupt):
        # The line of the question that was not answered is still open. Nothing is stored
        # before the last question is answered, so this much can be said for certain.
        print()
        _tell("nothing was stored")
        return _INTERRUPTED
    # Whoever interrupts the storing itself is told nothing of what was stored: it may be
    # the key, or the key and what was chosen.
    chosen_service.store(home, env, answers, show)
    return 0


def _balance(args: argparse.Namespace, home: Path, env: Mapping[str, str]) -> int:
    """Say how much money the account of the key of a service has left.

    With ``--json`` the standard output holds one document of JSON, the
    answer of :func:`clavilux.apps.setup.balance` or what is wrong, and the
    code is 2 where the service could not be asked. A person is told the
    same in a sentence.
    """
    try:
        said = asyncio.run(chosen_service.balance(home, env, args.service))
    except chosen_service.SetupError as error:
        if not args.json:
            raise
        _answer({"error": str(error)})
        return 2
    return _balance_told(said, as_json=args.json)


def _balance_told(said: dict[str, object], *, as_json: bool) -> int:
    """Tell a program or a person what a service said of its balance, and return the code."""
    if as_json:
        _answer(said)
        return 2 if "error" in said else 0
    title = said["title"]
    if not said["supported"]:
        print(f"{title} does not tell a program how much money its account has left.")
        return 0
    if "error" in said:
        _tell(f"{title} could not be asked how much money its account has left: {said['error']}")
        return 2
    balances = cast("list[dict[str, str]]", said["balances"])
    for one in balances:
        print(
            f"{title}: {one['total']} {one['currency']}, of which {one['topped_up']} were paid "
            f"in and {one['granted']} were given."
        )
    if not balances:
        print(f"{title} names no money in its account.")
    if not said["available"]:
        print("The account cannot pay for calls.")
    return 0


def _reasoning_language(args: argparse.Namespace, home: Path) -> int:
    """Choose the language that the model reasons in, or say which one is chosen.

    The choice holds from the next turn on, in every conversation. With
    ``--json`` the standard output holds one document of JSON: the language
    that is chosen, or what is wrong, with the code 2.
    """
    path = home / _REASONING_LANGUAGE
    if args.language is not None:
        try:
            reasoning_language.choose(
                path, None if args.language == _NO_LANGUAGE else args.language
            )
        except OSError as error:
            said = f"the language of reasoning cannot be kept in {path}: {error}"
            if args.json:
                _answer({"error": said})
            else:
                _tell(said)
            return 2
    code = reasoning_language.chosen(path)
    if args.json:
        _answer({"language": code})
    elif args.language is None:
        print(code or _NO_LANGUAGE)
    return 0


def _worktrees(args: argparse.Namespace, home: Path) -> int:
    """List the worktrees of the tasks of a project, make one, or end one."""
    target = getattr(args, "target", None)
    return worktrees_command.run(
        args.what,
        getattr(args, "name", None),
        cwd=Path(args.cwd or ".").resolve(),
        force=getattr(args, "force", False),
        as_json=args.json,
        tell=_tell,
        say=lambda line: print(harmless(line)),
        answer=_answer,
        target=None if target is None else Path(target).resolve(),
        runs=home / "runs",
    )


def _schedules(args: argparse.Namespace, home: Path) -> int:
    """List, add or change the tasks that run at set times."""
    given = {key: getattr(args, key, None) for key in schedules_command.GIVEN}
    if given["cwd"] is not None:
        given["cwd"] = str(_resolved(Path(str(given["cwd"]))))
    return schedules_command.run(
        args.what,
        given,
        home=home,
        as_json=args.json,
        now_ms=round(time.time() * 1000),
        tell=_tell,
        say=lambda line: print(harmless(line)),
        answer=_answer,
    )


def _unseen(question: str) -> str:
    """Ask for something at the terminal without showing what is typed."""
    return getpass.getpass(harmless(question))


def _search_key(args: argparse.Namespace, home: Path, env: Mapping[str, str]) -> int:
    """Keep or delete the key of a service that searches the web, or say which are kept."""
    if args.forget and args.service is None:
        raise _UsageError("--forget names the service whose key is deleted")
    at_a_terminal = sys.stdin.isatty()
    return search_key.run(
        args.service,
        forget=args.forget,
        as_json=args.json,
        home=home,
        env=env,
        ask_unseen=_unseen if at_a_terminal else None,
        read_input=sys.stdin.read,
        say=lambda line: print(harmless(line)),
        answer=_answer,
        tell=_tell,
    )


def _doctor(args: argparse.Namespace, home: Path, env: Mapping[str, str]) -> int:
    """See whether a session of the command line could start, and say what is in the way.

    Returns:
        1 if something is in the way of a session, and 0 otherwise.
    """
    try:
        entries = _entries(args, home, env)
    except (_UsageError, CompositionError, chosen_service.SetupError) as error:
        # Nothing else of a session can be looked at then, but for the shell of this machine.
        findings = [health.Finding("fail", "profile", str(error)), health.shell()]
    else:
        mine = home / "config.yml"
        patches = [*([str(mine)] if mine.is_file() else []), *args.patch]
        said = f"{args.profile}, with {', '.join(patches)}" if patches else args.profile
        cwd = Path() if args.cwd is None else Path(args.cwd)
        if sys.stderr.isatty():
            print("Checking the model service, shell and sandbox…", file=sys.stderr, flush=True)
        looked = asyncio.run(health.looked(entries, env, cwd.resolve()))
        findings = [health.Finding("ok", "profile", said), *looked]
    config_files = ("config.yml", "provider.yml", "permissions.yml", "workflows.yml", "hooks.json")
    present = [name for name in config_files if (home / name).is_file()]
    location = str(home) + (" — " + ", ".join(present) if present else "")
    findings.insert(0, health.Finding("ok", "home", location))
    width = shutil.get_terminal_size().columns
    # What was found repeats what files and services wrote.
    print(harmless(health.shown(findings, width)))
    return 1 if any(finding.state == "fail" for finding in findings) else 0


def _opened(url: str, env: Mapping[str, str], platform: str = sys.platform) -> bool:
    """Open a page in a browser of the desktop, where there is a desktop. Whether it opened.

    A terminal without a desktop is given no browser: one of the terminal would take it
    over while the program waits.
    """
    if platform not in ("win32", "darwin") and not (
        env.get("DISPLAY") or env.get("WAYLAND_DISPLAY")
    ):
        return False
    try:
        return webbrowser.open(url)
    except (webbrowser.Error, OSError):
        return False


def _sentence(said: str) -> str:
    """Return what was said as a sentence of its own: with a capital and a full stop."""
    said = said[:1].upper() + said[1:]
    return said if said.endswith(".") else f"{said}."


class _Stopped(Exception):  # noqa: N818 - how the waiting is told to stop, and no error
    """The program that waits for the sign-in closed the standard input."""


async def _waited(github: GitHub, code: oauth.Code, stop: asyncio.Event) -> Tokens | None:
    """Wait until the user entered the code, and return the tokens, or ``None`` if stopped.

    The stop is seen between two asks for the tokens, and never in the middle of one.
    """

    async def pause(seconds: float) -> None:
        with contextlib.suppress(TimeoutError):
            await asyncio.wait_for(stop.wait(), seconds)
        if stop.is_set():
            raise _Stopped

    try:
        return await oauth.wait_for_the_user(github.http, github.app, code, sleep=pause)
    except _Stopped:
        return None


async def _person(found: signing.Who, home: Path) -> dict[str, object]:
    """Return who signed in, for another program: the names and the picture."""
    picture = await asyncio.to_thread(signing.avatar, home)
    return {"login": found.login, "name": found.name, "avatar": picture}


def _say_who(found: signing.Who) -> str:
    named = f" ({found.name})" if found.name else ""
    return f"Signed in to GitHub as @{found.login}{named}."


def _say_the_reach(found: signing.Who, reached: list[str], install_url: str) -> None:
    """Say who signed in, and which repositories Clavilux may reach in that name."""
    print(harmless(_say_who(found)))
    if not reached:
        print(
            harmless(
                "Clavilux may reach no repository of yours yet. Choose them on GitHub: "
                f"{install_url}"
            )
        )
        return
    print("Clavilux may reach these repositories:")
    for name in reached[:_SHOWN_REPOSITORIES]:
        print(harmless(f"  {name}"))
    if len(reached) > _SHOWN_REPOSITORIES:
        print(f"  and {len(reached) - _SHOWN_REPOSITORIES} more")
    print(harmless(f"Choose others on GitHub: {install_url}"))


def _login(args: argparse.Namespace, home: Path, env: Mapping[str, str]) -> int:
    """Sign in to GitHub, or say who is signed in."""
    if args.status:
        return _status(args, home, env)
    if args.service is None:
        raise _UsageError(
            "say where to sign in, as in 'clavilux login github', or ask who is signed in "
            "with 'clavilux login --status'"
        )
    if not args.json:
        return _login_at_a_terminal(home, env)
    try:
        return asyncio.run(_login_for_a_program(home, env))
    except KeyboardInterrupt:
        _answer({"error": _STOPPED, "code": "STOPPED"})
        return _INTERRUPTED


async def _login_for_a_program(home: Path, env: Mapping[str, str]) -> int:
    """Sign in to GitHub, and say how it goes in lines of JSON.

    The first line holds the code and the page to enter it on, and the last one how the
    sign-in ended. Closing the standard input stops the waiting for the user.
    """
    github = GitHub(home, env)
    try:
        app = github.app
        code = await oauth.ask_for_a_code(github.http, app)
        expires_in = max(0, round(code.expires_at - time.time()))
        _answer({"code": code.user_code, "url": code.verification_uri, "expires_in": expires_in})
        # The program that reads it shows the code while this one waits.
        sys.stdout.flush()
        tokens = await _waited(github, code, when_the_input_closes())
        if tokens is None:
            _answer({"error": _STOPPED, "code": "STOPPED"})
            return _INTERRUPTED
        found = await signing.keep(github, home, tokens)
        answer: dict[str, object] = {
            "signed_in": await _person(found, home),
            "install_url": app.install_url,
        }
        try:
            answer["repositories"] = await signing.reach(github)
        except GitHubError as error:
            answer["offline"] = str(error)
        _answer(answer)
        return 0
    except GitHubError as error:
        _answer({"error": str(error), "code": error.code})
        return 2
    finally:
        await github.aclose()


def _login_at_a_terminal(home: Path, env: Mapping[str, str]) -> int:
    """Sign in to GitHub, and say how it goes to a person."""
    kept: list[signing.Who] = []

    async def signed_in() -> int:
        github = GitHub(home, env)
        try:
            app = github.app
            before = await asyncio.to_thread(store.signed, home, app)
            code = await oauth.ask_for_a_code(github.http, app)
            minutes = max(1, round((code.expires_at - time.time()) / 60))
            if before is not None:
                print(
                    harmless(
                        f"You are signed in to GitHub as @{before.login}. A new sign-in "
                        "takes its place."
                    )
                )
            # The code first: the browser may come to the front over the terminal.
            print(harmless(f"Enter this code on GitHub to sign in:\n\n    {code.user_code}\n"))
            page = f"The page to enter it on is {code.verification_uri}"
            opened = _opened(code.verification_uri, env)
            print(harmless(f"{page}, and it was opened in your browser." if opened else f"{page}."))
            print(f"The code holds for {minutes} minutes. Ctrl+C stops the waiting.")
            tokens = await oauth.wait_for_the_user(github.http, app, code)
            found = await signing.keep(github, home, tokens)
            kept.append(found)
            try:
                reached = await signing.reach(github)
            except GitHubError as error:
                print(harmless(_say_who(found)))
                _tell(f"GitHub could not be asked which repositories Clavilux may reach: {error}")
                return 0
            _say_the_reach(found, reached, app.install_url)
            return 0
        finally:
            await github.aclose()

    try:
        return asyncio.run(signed_in())
    except GitHubError as error:
        _tell(str(error))
        return 2
    except KeyboardInterrupt:
        # The line of the wait is still open.
        print()
        if kept:
            _tell(f"signed in to GitHub as @{kept[0].login}. The repositories were not listed")
        else:
            _tell(_STOPPED)
        return _INTERRUPTED


async def _looked_up(home: Path, env: Mapping[str, str]) -> dict[str, object]:
    """Say who is signed in, and which repositories the app may reach, for another program.

    Raises:
        GitHubError: What is kept cannot be read, or a variable names a
            GitHub that cannot be one.
    """
    github = GitHub(home, env)
    try:
        try:
            app = github.app
        except GitHubError as error:
            if error.code != "NOT_REGISTERED":
                raise
            return {"signed_in": None, "registered": False, "why": str(error)}
        answer: dict[str, object] = {"signed_in": None, "install_url": app.install_url}
        said = await asyncio.to_thread(store.signed, home, app)
        if said is None:
            return answer
        found = signing.Who(said.login, said.name)
        try:
            found = await signing.who(github)
            answer["repositories"] = await signing.reach(github)
        except GitHubError as error:
            if error.code == "STORE":
                raise
            if error.code == "SIGNED_OUT":
                answer["ended"] = str(error)
                return answer
            answer["offline"] = str(error)
        answer["signed_in"] = await _person(found, home)
        return answer
    finally:
        await github.aclose()


def _status(args: argparse.Namespace, home: Path, env: Mapping[str, str]) -> int:
    """Say who is signed in to GitHub, and what Clavilux may reach in that name."""
    try:
        answer = asyncio.run(_looked_up(home, env))
    except GitHubError as error:
        if args.json:
            _answer({"error": str(error), "code": error.code})
        else:
            _tell(str(error))
        return 2
    if args.json:
        _answer(answer)
        return 0
    signed = answer["signed_in"]
    if answer.get("registered") is False:
        print(harmless(_sentence(str(answer["why"]))))
    elif "ended" in answer:
        ended = _sentence(str(answer["ended"])).removesuffix(".")
        print(harmless(f"{ended} with 'clavilux login github'."))
    elif not isinstance(signed, dict):
        print("Nobody is signed in to GitHub. Sign in with 'clavilux login github'.")
    else:
        person = cast("dict[str, Any]", signed)
        found = signing.Who(person["login"], person["name"])
        if "offline" in answer:
            print(
                harmless(
                    f"{_say_who(found)} GitHub could not be asked which repositories "
                    f"Clavilux may reach: {answer['offline']}"
                )
            )
        else:
            repositories = cast("list[str]", answer["repositories"])
            _say_the_reach(found, repositories, str(answer["install_url"]))
    return 0


def _logout(args: argparse.Namespace, home: Path, env: Mapping[str, str]) -> int:
    """Delete the sign-in to GitHub that this machine keeps."""
    try:
        there = store.forget(home)
    except GitHubError as error:
        if args.json:
            _answer({"error": str(error), "code": error.code})
        else:
            _tell(str(error))
        return 2
    try:
        web = web_of(env)
    except GitHubError:
        # The sign-in is gone all the same, and its right was given on GitHub itself.
        web = "https://github.com"
    revoke = signing.revoke_url(web)
    if args.json:
        _answer({"signed_out": there, "revoke": revoke})
    elif there:
        print(
            harmless(
                "Signed out of GitHub on this machine. The app keeps the right that you gave it "
                f"until you take it back on GitHub: {revoke}"
            )
        )
    else:
        print("Nobody was signed in to GitHub.")
    return 0


def _from_the_profile(command: argparse.ArgumentParser, profile: str) -> None:
    """Add the arguments that say which program is meant and where it works."""
    command.add_argument(
        "--profile",
        default=profile,
        metavar="NAME",
        help="the profile to load: a name that comes with Clavilux, or the path of a file",
    )
    command.add_argument(
        "--patch",
        action="append",
        default=[],
        metavar="FILE",
        help="a file of changes to the profile; may be given several times",
    )


def _where(command: argparse.ArgumentParser, profile: str) -> None:
    """Add the arguments that say which program is meant, which model it asks, and where it works.

    Args:
        command: The command.
        profile: The profile that it loads unless another one is named.
    """
    _from_the_profile(command, profile)
    command.add_argument("--model", metavar="ID", help="the model to use")
    command.add_argument(
        "--provider",
        metavar="NAME",
        help="the service that the model comes from: "
        + ", ".join(service.name for service in PRESETS)
        + ", or one that was added with 'clavilux setup'",
    )
    command.add_argument(
        "--cwd",
        metavar="DIR",
        help="the working directory of the agent; the current directory if nothing names one",
    )
    command.add_argument(
        "--sandbox",
        metavar="NAME",
        help="what runs the commands of the agent: none, for this machine as it is, or "
        "docker, for a container",
    )


def _shared(command: argparse.ArgumentParser, profile: str, *, session: bool = True) -> None:
    """Add the arguments that every command takes that has an agent work.

    Args:
        command: The command.
        profile: The profile that it loads unless another one is named.
        session: Whether the command line can name the session.
    """
    _where(command, profile)
    if session:
        command.add_argument(
            "--session-id", metavar="ID", help="the session to start or to continue"
        )
    command.add_argument(
        "--permission",
        choices=get_args(Preset),
        help="how much the agent may do without anybody being asked",
    )
    command.add_argument(
        "--allow",
        action="append",
        default=[],
        metavar="RULE",
        help="a rule that lets calls go ahead, such as 'run(git status*)'; "
        "may be given several times",
    )
    command.add_argument(
        "--dump-config",
        action="store_true",
        help="print the plugin entries that would be loaded, and stop",
    )


def _stored(command: argparse.ArgumentParser) -> None:
    """Add what ``clavilux sessions`` takes: what to do, and with which session."""
    whats = command.add_subparsers(dest="what", metavar="WHAT", required=True)
    listing = whats.add_parser(
        stored_sessions.LIST, help="list the sessions of the working directory"
    )
    showing = whats.add_parser(
        stored_sessions.SHOW, help="tell what happened in a session, turn by turn"
    )
    copying = whats.add_parser(
        stored_sessions.FORK,
        help="copy a session up to its last whole turn, and print the id of the copy",
    )
    counting = whats.add_parser(
        stored_sessions.STATS,
        help="count how the tasks went: how turns ended, what they cost, and what was wasted",
    )
    counting.add_argument(
        "--all", action="store_true", help="count the sessions of every working directory"
    )
    counting.add_argument(
        "--days", type=int, default=30, metavar="N", help="count the turns of the last N days"
    )
    counting.add_argument(
        "--json", action="store_true", help="answer in one document of JSON, for another program"
    )
    exporting = whats.add_parser(
        stored_sessions.EXPORT, help="write a session as a page of HTML or of Markdown"
    )
    exporting.add_argument("id", metavar="ID", help="the session to write")
    exporting.add_argument(
        "--format", choices=["html", "md"], default="html", help="HTML by default"
    )
    exporting.add_argument(
        "--out", metavar="FILE", help="the file to write it to; the standard output by default"
    )
    showing.add_argument("id", metavar="ID", help="the session to show")
    copying.add_argument("id", metavar="ID", help="the session to copy")
    for what in (listing, showing, copying, counting, exporting):
        _from_the_profile(what, "cli")
        what.add_argument(
            "--cwd",
            metavar="DIR",
            help="the working directory whose sessions are meant; the current one by default",
        )
        what.set_defaults(copy_id=None)
    copying.add_argument(
        "--session-id",
        dest="copy_id",
        metavar="ID",
        help="the id that the copy is to have; one is made up by default",
    )


def _written(command: argparse.ArgumentParser) -> None:
    """Add what ``clavilux hooks`` takes: what to do with the hooks of a directory."""
    whats = command.add_subparsers(dest="what", metavar="WHAT", required=True)
    helps = {
        written_hooks.LIST: "list the hooks that count in the working directory, and say "
        "whether those of its project are trusted",
        written_hooks.TRUST: "trust the hook file of the project as it is now, and show what "
        "runs from then on",
        written_hooks.DISTRUST: "take that trust back",
    }
    for name, text in helps.items():
        what = whats.add_parser(name, help=text)
        _from_the_profile(what, "cli")
        what.add_argument(
            "--cwd",
            metavar="DIR",
            help="the working directory whose hooks are meant; the current one by default",
        )


def _feishu_given() -> dict[str, Any]:
    """Return the app that another program wrote to the standard input as JSON.

    Raises:
        FeishuError: The standard input is a terminal, or holds no document of an app.
    """
    # Windows says of a standard input that leads nowhere that it is a terminal too.
    if sys.stdin.isatty():
        raise FeishuError(
            "'clavilux feishu --from-stdin' reads what another program writes to its standard "
            "input, and this one is a terminal. 'clavilux feishu --setup' asks for the App "
            "Secret without showing it",
            code="INVALID",
        )
    read = sys.stdin.buffer.read(_FEISHU_DOCUMENT + 1)
    if len(read) > _FEISHU_DOCUMENT:
        raise FeishuError("the standard input holds more than a document of an app", code="INVALID")
    return feishu_setup.read_given(read.decode("utf-8", errors="replace"))


def _assistant_input(question: str, *, secret: bool = False) -> str:
    # asyncio's first SIGINT only cancels the task. Blocking input needs an immediate interrupt.
    previous = signal.signal(signal.SIGINT, signal.default_int_handler)
    try:
        return (getpass.getpass if secret else input)(harmless(question))
    finally:
        if previous is not None:
            signal.signal(signal.SIGINT, previous)


def _require_assistant_packages(assistant: str) -> None:
    packages = ["websockets"]
    if assistant == "wecom":
        packages.append("cryptography")
    if any(importlib.util.find_spec(package) is None for package in packages):
        raise _UsageError(
            f'Install support with pip install "clavilux[{assistant}]" '
            f'or uv tool install "clavilux[{assistant}]"'
        )


def _feishu_status(said: Mapping[str, object]) -> str:
    """Say how the assistant in Feishu is doing, for a person."""
    if not said["set_up"]:
        return "No app of Feishu is set up. 'clavilux feishu --setup' sets one up."
    lines = [f"The app {said['app_id']} in {said['domain']} is set up."]
    lines.append(
        f"Its assistant works in {said['folder']}, "
        + ("and may change the files there." if said["writable"] else "and changes no file there.")
    )
    if said["running"]:
        lines.append(f"Its assistant runs, and is {said['state'] or 'starting'}.")
    else:
        lines.append("Its assistant does not run. 'clavilux feishu' runs it.")
    if said["code"]:
        lines.append(f"Send the bot this code in Feishu to pair: {said['code']}")
    elif not said["paired"]:
        lines.append("Nobody has paired with it yet.")
    if said["error"]:
        lines.append(f"What went wrong last: {said['error']}")
    lines.append(
        f"Model: {said.get('model') or 'default'}. Effort: {said.get('effort') or 'default'}."
    )
    return "\n".join(lines)


def _feishu(args: argparse.Namespace, home: Path, env: Mapping[str, str]) -> int:
    """Run the assistant in Feishu, or set it up, say how it is doing, or forget it."""
    if args.json and (args.setup or args.dump_config):
        raise _UsageError("--json goes with --status, --forget or a run of the assistant")
    if args.setup:
        _require_assistant_packages("feishu")
        if not (sys.stdin.isatty() and sys.stdout.isatty()):
            raise _UsageError(
                "'clavilux feishu --setup' asks its questions at a terminal, and this is none. "
                "Another program gives the app with --from-stdin"
            )

        def show(told: str) -> None:
            print(harmless(told))

        try:
            return asyncio.run(
                feishu_setup.at_a_terminal(
                    home,
                    env,
                    _assistant_input,
                    lambda question: _assistant_input(question, secret=True),
                    show,
                )
            )
        except (EOFError, KeyboardInterrupt):
            print()
            _tell("nothing was stored")
            return _INTERRUPTED
    if args.from_stdin or args.status or args.forget:
        try:
            if args.from_stdin:
                answer = asyncio.run(feishu_setup.kept_from(home, _feishu_given(), env))
            elif args.status:
                answer = feishu_setup.status_of(home, env)
            else:
                answer = feishu_setup.forgotten(home)
        except FeishuError as error:
            if args.from_stdin or args.json:
                _answer({"error": str(error), "code": error.code})
            else:
                _tell(str(error))
            return 2
        if args.from_stdin or args.json:
            _answer(answer)
        elif args.status:
            print(harmless(_feishu_status(answer)))
        else:
            gone = "The app of Feishu is deleted." if answer["forgotten"] else "No app was set up."
            print(gone)
        return 0
    if args.profile == _FEISHU and _writable(home):
        # Its owner lets its agent change the files of its directory.
        args = argparse.Namespace(**{**vars(args), "profile": _FEISHU_WRITABLE})
    args = _as_kept_for_the_assistant(args, lambda: feishu_store.settings(home), home, env)
    entries = _entries(args, home, env)
    if args.dump_config:
        dumped = _dump(entries)
        sys.stdout.write(harmless(dumped) if sys.stdout.isatty() else dumped)
        return 0
    return asyncio.run(_run(entries, env))


def _writable(home: Path) -> bool:
    """Tell whether the agent of the assistant in Feishu may change the files of its directory.

    What cannot be read lets it change nothing, and the assistant says why when it starts.
    """
    try:
        chosen = feishu_store.settings(home)
    except FeishuError:
        return False
    return chosen is not None and chosen.writable


def _wecom_given() -> dict[str, Any]:
    """Return the bot that another program wrote to the standard input as JSON.

    Raises:
        WecomError: The standard input is a terminal, or holds no document of a bot.
    """
    # Windows says of a standard input that leads nowhere that it is a terminal too.
    if sys.stdin.isatty():
        raise WecomError(
            "'clavilux wecom --from-stdin' reads what another program writes to its standard "
            "input, and this one is a terminal. 'clavilux wecom --setup' asks for the Secret "
            "without showing it",
            code="INVALID",
        )
    read = sys.stdin.buffer.read(_FEISHU_DOCUMENT + 1)
    if len(read) > _FEISHU_DOCUMENT:
        raise WecomError("the standard input holds more than a document of a bot", code="INVALID")
    return wecom_setup.read_given(read.decode("utf-8", errors="replace"))


def _wecom_status(said: Mapping[str, object]) -> str:
    """Say how the assistant in WeCom is doing, for a person."""
    if not said["set_up"]:
        return "No bot of WeCom is set up. 'clavilux wecom --setup' sets one up."
    lines = [f"The bot {said['bot_id']} is set up."]
    lines.append(
        f"Its assistant works in {said['folder']}, "
        + ("and may change the files there." if said["writable"] else "and changes no file there.")
    )
    if said["running"]:
        lines.append(f"Its assistant runs, and is {said['state'] or 'starting'}.")
    else:
        lines.append("Its assistant does not run. 'clavilux wecom' runs it.")
    if said["code"]:
        lines.append(f"Send the bot this code in WeCom to pair: {said['code']}")
    elif not said["paired"]:
        lines.append("Nobody has paired with it yet.")
    if said["error"]:
        lines.append(f"What went wrong last: {said['error']}")
    lines.append(
        f"Model: {said.get('model') or 'default'}. Effort: {said.get('effort') or 'default'}."
    )
    return "\n".join(lines)


def _wecom(args: argparse.Namespace, home: Path, env: Mapping[str, str]) -> int:
    """Run the assistant in WeCom, or set it up, say how it is doing, or forget it."""
    if args.json and (args.setup or args.dump_config):
        raise _UsageError("--json goes with --status, --forget or a run of the assistant")
    if args.setup:
        _require_assistant_packages("wecom")
        if not (sys.stdin.isatty() and sys.stdout.isatty()):
            raise _UsageError(
                "'clavilux wecom --setup' asks its questions at a terminal, and this is none. "
                "Another program gives the bot with --from-stdin"
            )

        def show(told: str) -> None:
            print(harmless(told))

        try:
            return asyncio.run(
                wecom_setup.at_a_terminal(
                    home,
                    env,
                    _assistant_input,
                    lambda question: _assistant_input(question, secret=True),
                    show,
                )
            )
        except (EOFError, KeyboardInterrupt):
            print()
            _tell("nothing was stored")
            return _INTERRUPTED
    if args.from_stdin or args.status or args.forget:
        try:
            if args.from_stdin:
                answer = asyncio.run(wecom_setup.kept_from(home, _wecom_given(), env))
            elif args.status:
                answer = wecom_setup.status_of(home, env)
            else:
                answer = wecom_setup.forgotten(home)
        except WecomError as error:
            if args.from_stdin or args.json:
                _answer({"error": str(error), "code": error.code})
            else:
                _tell(str(error))
            return 2
        if args.from_stdin or args.json:
            _answer(answer)
        elif args.status:
            print(harmless(_wecom_status(answer)))
        else:
            gone = "The bot of WeCom is deleted." if answer["forgotten"] else "No bot was set up."
            print(gone)
        return 0
    if args.profile == _WECOM and _wecom_writable(home):
        # Its owner lets its agent change the files of its directory.
        args = argparse.Namespace(**{**vars(args), "profile": _WECOM_WRITABLE})
    args = _as_kept_for_the_assistant(args, lambda: wecom_store.settings(home), home, env)
    entries = _entries(args, home, env)
    if args.dump_config:
        dumped = _dump(entries)
        sys.stdout.write(harmless(dumped) if sys.stdout.isatty() else dumped)
        return 0
    return asyncio.run(_run(entries, env))


def _qq_given() -> dict[str, Any]:
    """Return the bot that another program wrote to the standard input as JSON.

    Raises:
        QqError: The standard input is a terminal, or holds no document of a bot.
    """
    if sys.stdin.isatty():
        raise QqError(
            "'clavilux qq --from-stdin' reads what another program writes to its standard "
            "input, and this one is a terminal. 'clavilux qq --setup' asks for the AppSecret "
            "without showing it",
            code="INVALID",
        )
    read = sys.stdin.buffer.read(_FEISHU_DOCUMENT + 1)
    if len(read) > _FEISHU_DOCUMENT:
        raise QqError("the standard input holds more than a document of a bot", code="INVALID")
    return qq_setup.read_given(read.decode("utf-8", errors="replace"))


def _qq_status(said: Mapping[str, object]) -> str:
    """Say how the assistant in QQ is doing, for a person."""
    if not said["set_up"]:
        return "No bot of QQ is set up. 'clavilux qq --setup' sets one up."
    lines = [f"The bot {said['app_id']} is set up, and its assistant works in {said['folder']}."]
    if said["running"]:
        lines.append(f"Its assistant runs, and is {said['state'] or 'starting'}.")
    else:
        lines.append("Its assistant does not run. 'clavilux qq' runs it.")
    if said["code"]:
        lines.append(f"Send the bot this code in QQ to pair: {said['code']}")
    elif not said["paired"]:
        lines.append("Nobody has paired with it yet.")
    if said["error"]:
        lines.append(f"What went wrong last: {said['error']}")
    lines.append(
        f"Model: {said.get('model') or 'default'}. Effort: {said.get('effort') or 'default'}."
    )
    return "\n".join(lines)


def _qq_groups(args: argparse.Namespace, home: Path, env: Mapping[str, str]) -> int | None:
    """Say or change what is kept of the groups of the assistant in QQ, if that is asked for.

    Returns:
        The exit code, or ``None`` where nothing of the groups was asked for.
    """
    cwd = qq_store.directory(home, env)
    try:
        if args.groups:
            groups = qq_memory.listed(home, cwd)
            if args.json:
                _answer({"groups": groups})
            elif not groups:
                print("No groups have been recorded.")
            for one in [] if args.json else groups:
                name = one["name"] or "(no name)"
                print(harmless(f"{one['id']}  {name}  memory {one['memory']} of {one['most']}"))
            return 0
        if args.name_group is not None:
            group, name = args.name_group
            qq_memory.renamed(home, cwd, group, name.strip() or None)
            if args.json:
                _answer({"id": group, "name": name.strip() or None})
            else:
                print(harmless(f"Group {group} is now named {name.strip() or '(no name)'}."))
            return 0
        if args.memory is not None:
            kept = qq_store.settings(home)
            names = {} if kept is None else kept.names
            memory = qq_memory.memory_of(cwd, args.memory, names)
            if args.json:
                _answer({"id": args.memory, "memory": memory})
            else:
                print(harmless(memory), end="")
            return 0
        if args.forget_memory is not None:
            forgotten = qq_memory.forgotten(home, cwd, args.forget_memory)
            if args.json:
                _answer({"id": args.forget_memory, "forgotten": forgotten})
            elif forgotten:
                print(harmless(f"The memory of {args.forget_memory} was emptied."))
            else:
                print(harmless(f"No memory of {args.forget_memory} was kept."))
            return 0
    except (QqError, ValueError, OSError) as error:
        if args.json:
            _answer({"error": str(error)})
        else:
            _tell(str(error))
        return 2
    return None


def _qq(args: argparse.Namespace, home: Path, env: Mapping[str, str]) -> int:
    """Run the assistant in QQ, or set it up, say how it is doing, or forget it."""
    done = _qq_groups(args, home, env)
    if done is not None:
        return done
    if args.json and (args.setup or args.dump_config):
        raise _UsageError("--json goes with --status, --forget or a run of the assistant")
    if args.setup:
        _require_assistant_packages("qq")
        if not (sys.stdin.isatty() and sys.stdout.isatty()):
            raise _UsageError(
                "'clavilux qq --setup' asks its questions at a terminal, and this is none. "
                "Another program gives the bot with --from-stdin"
            )

        def show(told: str) -> None:
            print(harmless(told))

        try:
            return asyncio.run(
                qq_setup.at_a_terminal(
                    home,
                    env,
                    _assistant_input,
                    lambda question: _assistant_input(question, secret=True),
                    show,
                )
            )
        except (EOFError, KeyboardInterrupt):
            print()
            _tell("nothing was stored")
            return _INTERRUPTED
    if args.from_stdin or args.status or args.forget:
        try:
            if args.from_stdin:
                answer = asyncio.run(qq_setup.kept_from(home, _qq_given(), env))
            elif args.status:
                answer = qq_setup.status_of(home, env)
            else:
                answer = qq_setup.forgotten(home)
        except QqError as error:
            if args.from_stdin or args.json:
                _answer({"error": str(error), "code": error.code})
            else:
                _tell(str(error))
            return 2
        if args.from_stdin or args.json:
            _answer(answer)
        elif args.status:
            print(harmless(_qq_status(answer)))
        else:
            print("The bot of QQ is deleted." if answer["forgotten"] else "No bot was set up.")
        return 0
    args = _as_kept_for_the_assistant(args, lambda: qq_store.settings(home), home, env)
    entries = _entries(args, home, env)
    if args.dump_config:
        dumped = _dump(entries)
        sys.stdout.write(harmless(dumped) if sys.stdout.isatty() else dumped)
        return 0
    return asyncio.run(_run(entries, env))


def _as_kept_for_the_assistant(
    args: argparse.Namespace, kept: Callable[[], object], home: Path, env: Mapping[str, str]
) -> argparse.Namespace:
    """Have an assistant ask the model and think as hard as was kept for it.

    The command line counts for more. What cannot be read keeps nothing, and the assistant says
    why when it starts.
    """
    try:
        settings = kept()
    except (FeishuError, WecomError, QqError):
        settings = None
    model = getattr(settings, "model", None)
    if model and not args.model:
        # The bundled assistants all use DeepSeek when no service is selected.
        selected = args.provider or env.get("CLAVILUX_PROVIDER") or chosen_service.chosen(home).use
        saved = getattr(settings, "model_provider", None)
        if (saved or "deepseek") != (selected or "deepseek") or (args.provider and not saved):
            logging.getLogger("clavilux").warning(
                "Ignoring assistant model for a different or unspecified provider."
            )
            model = None
    effort = getattr(settings, "effort", None)
    return argparse.Namespace(
        **{**vars(args), "model": args.model or model, "effort": args.effort or effort}
    )


def _wecom_writable(home: Path) -> bool:
    """Tell whether the agent of the assistant in WeCom may change the files of its directory.

    What cannot be read lets it change nothing, and the assistant says why when it starts.
    """
    try:
        chosen = wecom_store.settings(home)
    except WecomError:
        return False
    return chosen is not None and chosen.writable


def _parser() -> argparse.ArgumentParser:
    parser = _Parser(
        prog="clavilux",
        description="A plugin-based agent harness. Without a command, a conversation begins.",
        epilog=(
            "See clavilux chat --help for --continue, --session-id, --model and --permission. "
            "Settings live under CLAVILUX_HOME (~/.clavilux). CLAVILUX_PROVIDER, CLAVILUX_MODEL "
            "and CLAVILUX_CONTEXT_WINDOW override stored choices."
        ),
    )
    parser.add_argument("--version", action="version", version=f"clavilux {clavilux.__version__}")
    commands = parser.add_subparsers(dest="command", metavar="COMMAND", required=True)
    chat = commands.add_parser(_CHAT, help="hold a conversation at the terminal")
    _shared(chat, "cli")
    chat.add_argument(
        "--continue",
        dest="resume",
        action="store_true",
        help="take up the session of this directory that was used last",
    )
    run = commands.add_parser(_RUN, help="run one task and print the answer")
    run.add_argument(
        "task", metavar="TASK", nargs="?", help="task text or - for standard input (UTF-8)"
    )
    _shared(run, "headless")
    run.add_argument(
        "--json",
        action=argparse.BooleanOptionalAction,
        help="report the run as lines of JSON, or as the answer alone",
    )
    run.add_argument(
        "--output-schema",
        metavar="FILE",
        help="a JSON Schema that the answer has to fit: the answer is printed as JSON",
    )
    serve = commands.add_parser(
        _SERVE,
        help="hold a conversation for another program, over the standard input and output",
    )
    _shared(serve, "serve", session=False)
    editor = commands.add_parser(
        _ACP,
        help="hold conversations for an editor such as Zed, over the Agent Client Protocol",
    )
    _shared(editor, "acp", session=False)
    stored = commands.add_parser(
        _SESSIONS, help="list, show, copy, count or export stored sessions without a conversation"
    )
    _stored(stored)
    written = commands.add_parser(
        _HOOKS,
        help="list the hooks of a directory, and trust those of its project or trust them no more",
    )
    _written(written)
    setup = commands.add_parser(
        _SETUP,
        help="choose the service that the model comes from, and store the API key for it",
    )
    # No option takes a key. On the command line it would stay in the history of the shell.
    setup.add_argument(
        "--key-only", action="store_true", help="with --forget: keep the service and model settings"
    )
    instead = setup.add_mutually_exclusive_group()
    instead.add_argument(
        "--forget",
        metavar="NAME",
        help="delete what is stored for a service, its key and what was said of it, and stop",
    )
    instead.add_argument(
        "--list",
        action="store_true",
        help="say what is set up in one document of JSON, for another program, and stop",
    )
    instead.add_argument(
        "--from-stdin",
        action="store_true",
        help="store what a document of JSON on the standard input says, for another program, "
        "and answer in one document of JSON",
    )
    instead.add_argument(
        "--check",
        action="store_true",
        help="ask the service that a document of JSON on the standard input names for its "
        "models, with the key that it gives, store nothing, and answer in one document of JSON",
    )
    setup.add_argument(
        "--json",
        action="store_true",
        help="with --forget: say what was deleted in one document of JSON, for another program",
    )
    login = commands.add_parser(
        _LOGIN,
        help="sign in to GitHub, so that the agent may work in the repositories that you "
        "choose for it",
    )
    login.add_argument(
        "service", nargs="?", choices=[_GITHUB], metavar="SERVICE", help="where: github"
    )
    login.add_argument(
        "--status",
        action="store_true",
        help="say who is signed in, and which repositories Clavilux may reach, and stop",
    )
    login.add_argument(
        "--json",
        action="store_true",
        help="say it in lines of JSON, for another program. Closing the standard input stops "
        "the waiting for the user",
    )
    logout = commands.add_parser(
        _LOGOUT, help="delete the sign-in to GitHub that this machine keeps"
    )
    logout.add_argument("service", choices=[_GITHUB], metavar="SERVICE", help="where: github")
    logout.add_argument(
        "--json",
        action="store_true",
        help="say what was deleted in one document of JSON, for another program",
    )
    feishu = commands.add_parser(
        _FEISHU,
        help="be an assistant that you talk to in Feishu or Lark, through an app of your own",
    )
    _from_the_profile(feishu, "feishu")
    feishu.add_argument("--model", metavar="ID", help="the model to use")
    feishu.add_argument(
        "--effort",
        choices=EFFORTS,
        help="how hard the model thinks, over what was kept for the assistant and for all",
    )
    feishu.add_argument(
        "--provider",
        metavar="NAME",
        help="the service that the model comes from, as for a conversation",
    )
    # No option takes the App Secret. On the command line it would stay in the history.
    doing = feishu.add_mutually_exclusive_group()
    doing.add_argument(
        "--setup", action="store_true", help="ask for the app at the terminal, and keep it"
    )
    doing.add_argument(
        "--from-stdin",
        action="store_true",
        help="keep the app that a document of JSON on the standard input gives, for another "
        "program, and answer in one document of JSON",
    )
    doing.add_argument(
        "--status", action="store_true", help="say which app is set up and how it is doing"
    )
    doing.add_argument(
        "--forget", action="store_true", help="delete the app, its App Secret and its owner"
    )
    feishu.add_argument(
        "--json",
        action="store_true",
        help="for another program: with --status or --forget, answer in one document of JSON; "
        "else run the assistant, say how it is doing in lines of JSON, and stop it when the "
        "standard input closes",
    )
    feishu.add_argument(
        "--language",
        choices=("zh", "en"),
        help="the language of what the assistant says by itself, such as its help; by default "
        "Chinese for an app of Feishu and English for one of Lark",
    )
    feishu.add_argument(
        "--dump-config",
        action="store_true",
        help="print the plugin entries that would be loaded, and stop",
    )
    # What a conversation asks of the command line besides, and the assistant does not.
    feishu.set_defaults(
        cwd=None, session_id=None, permission=None, allow=[], resume=False, sandbox=None
    )
    wecom = commands.add_parser(
        _WECOM,
        help="be an assistant that you talk to in WeCom, through a smart bot of your own",
    )
    _from_the_profile(wecom, "wecom")
    wecom.add_argument("--model", metavar="ID", help="the model to use")
    wecom.add_argument(
        "--effort",
        choices=EFFORTS,
        help="how hard the model thinks, over what was kept for the assistant and for all",
    )
    wecom.add_argument(
        "--provider",
        metavar="NAME",
        help="the service that the model comes from, as for a conversation",
    )
    # No option takes the Secret. On the command line it would stay in the history.
    acting = wecom.add_mutually_exclusive_group()
    acting.add_argument(
        "--setup", action="store_true", help="ask for the bot at the terminal, and keep it"
    )
    acting.add_argument(
        "--from-stdin",
        action="store_true",
        help="keep the bot that a document of JSON on the standard input gives, for another "
        "program, and answer in one document of JSON",
    )
    acting.add_argument(
        "--status", action="store_true", help="say which bot is set up and how it is doing"
    )
    acting.add_argument(
        "--forget", action="store_true", help="delete the bot, its Secret and its owner"
    )
    wecom.add_argument(
        "--json",
        action="store_true",
        help="for another program: with --status or --forget, answer in one document of JSON; "
        "else run the assistant, say how it is doing in lines of JSON, and stop it when the "
        "standard input closes",
    )
    wecom.add_argument(
        "--language",
        choices=("zh", "en"),
        help="the language of what the assistant says by itself, such as its help; Chinese by "
        "default",
    )
    wecom.add_argument(
        "--dump-config",
        action="store_true",
        help="print the plugin entries that would be loaded, and stop",
    )
    # What a conversation asks of the command line besides, and the assistant does not.
    wecom.set_defaults(
        cwd=None, session_id=None, permission=None, allow=[], resume=False, sandbox=None
    )
    qq = commands.add_parser(
        _QQ,
        help="be an assistant that you and your groups talk to in QQ, through a bot of your own",
    )
    _from_the_profile(qq, "qq")
    qq.add_argument("--model", metavar="ID", help="the model to use")
    qq.add_argument(
        "--effort",
        choices=EFFORTS,
        help="how hard the model thinks, over what was kept for the assistant and for all",
    )
    qq.add_argument(
        "--provider",
        metavar="NAME",
        help="the service that the model comes from, as for a conversation",
    )
    # No option takes the AppSecret. On the command line it would stay in the history.
    acting = qq.add_mutually_exclusive_group()
    acting.add_argument(
        "--setup", action="store_true", help="ask for the bot at the terminal, and keep it"
    )
    acting.add_argument(
        "--from-stdin",
        action="store_true",
        help="keep the bot that a document of JSON on the standard input gives, for another "
        "program, and answer in one document of JSON",
    )
    acting.add_argument(
        "--status", action="store_true", help="say which bot is set up and how it is doing"
    )
    acting.add_argument(
        "--forget", action="store_true", help="delete the bot, its AppSecret and its owner"
    )
    acting.add_argument(
        "--groups",
        action="store_true",
        help="list the groups that the bot was asked in, with their names and memories",
    )
    acting.add_argument(
        "--name-group",
        nargs=2,
        metavar=("ID", "NAME"),
        help="give a group a name, which its memory goes under; an empty name takes it away",
    )
    acting.add_argument(
        "--memory", metavar="ID", help="print what the assistant remembers of a group"
    )
    acting.add_argument(
        "--forget-memory", metavar="ID", help="empty what the assistant remembers of a group"
    )
    qq.add_argument(
        "--json",
        action="store_true",
        help="for another program: with --status or --forget, answer in one document of JSON; "
        "else run the assistant, say how it is doing in lines of JSON, and stop it when the "
        "standard input closes",
    )
    qq.add_argument(
        "--language",
        choices=("zh", "en"),
        help="the language of what the assistant says by itself, such as its help; Chinese by "
        "default",
    )
    qq.add_argument(
        "--dump-config",
        action="store_true",
        help="print the plugin entries that would be loaded, and stop",
    )
    qq.set_defaults(
        cwd=None, session_id=None, permission=None, allow=[], resume=False, sandbox=None
    )
    doctor = commands.add_parser(
        _DOCTOR,
        help="see whether a session could start: the service and its key, the shell, and "
        "the sandbox",
    )
    _where(doctor, "cli")
    # What a session asks of the command line besides, and the doctor does not.
    doctor.set_defaults(session_id=None, permission=None, allow=[], resume=False)
    money = commands.add_parser(
        _BALANCE, help="say how much money the account of the service in use has left"
    )
    money.add_argument(
        "--service", metavar="NAME", help="the service to ask, instead of the one in use"
    )
    money.add_argument(
        "--json",
        action="store_true",
        help="answer in one document of JSON, for another program",
    )
    language = commands.add_parser(
        _REASONING_LANGUAGE,
        help="choose the language that the model reasons in, from the next turn on",
    )
    language.add_argument(
        "language",
        nargs="?",
        choices=[*reasoning_language.LANGUAGES, _NO_LANGUAGE],
        help="the language, or none to ask for none. Without it, the one that is chosen is said",
    )
    language.add_argument(
        "--json",
        action="store_true",
        help="answer in one document of JSON, for another program",
    )
    video = commands.add_parser(
        video_command.VIDEO,
        help="edit a film by what is said in it (Windows and macOS)",
    )
    video_command.arguments(video)
    voice = commands.add_parser(
        voice_command.VOICE,
        help="speech made by Breeze on this machine: install it, start it, say something",
    )
    voice_command.arguments(voice)
    apart = commands.add_parser(
        worktrees_command.WORKTREES,
        help="list, make, merge or remove the worktrees of git that tasks run in",
    )
    apart_whats = apart.add_subparsers(dest="what", metavar="WHAT", required=True)
    apart_whats.add_parser(worktrees_command.LIST, help="list the worktrees of the project")
    for what, said in (
        (worktrees_command.ADD, "make a worktree and a branch for a task"),
        (worktrees_command.MERGE, "take the work of a task into the project, and end it"),
        (worktrees_command.REMOVE, "end a task, and drop its work"),
    ):
        one = apart_whats.add_parser(what, help=said)
        one.add_argument("name", metavar="NAME", help="the task")
        if what == worktrees_command.REMOVE:
            one.add_argument(
                "--force", action="store_true", help="drop what was not committed as well"
            )
        if what == worktrees_command.MERGE:
            one.add_argument("--target", metavar="DIR", help="the actual checkout to merge into")
    for one in apart_whats.choices.values():
        one.add_argument("--cwd", metavar="DIR", help="a directory of the project")
        one.add_argument(
            "--json",
            action="store_true",
            help="answer in one document of JSON, for another program",
        )
    planned = commands.add_parser(
        schedules_command.SCHEDULES,
        help="manage timed tasks. They run while a desktop project is open, not in chat or Home",
    )
    planned_whats = planned.add_subparsers(dest="what", metavar="WHAT", required=True)
    planned_whats.add_parser(schedules_command.LIST, help="list the tasks")
    adding = planned_whats.add_parser(schedules_command.ADD, help="add a task")
    adding.add_argument("--name", required=True, help="what the task is called")
    adding.add_argument("--cwd", required=True, metavar="DIR", help="where it runs")
    adding.add_argument("--prompt", required=True, help="what the agent is asked")
    adding.add_argument(
        "--every", required=True, choices=["minutes", "hour", "day", "week"], help="how often"
    )
    adding.add_argument("--minutes", type=int, help="every how many minutes, 5 at least")
    adding.add_argument("--at", help="HH:MM for a day or a week, :MM for an hour")
    adding.add_argument("--weekday", choices=["mon", "tue", "wed", "thu", "fri", "sat", "sun"])
    adding.add_argument(
        "--missed",
        choices=["run", "skip"],
        help="run once a time that was missed, or pass it over; run by default",
    )
    schedules_command.edit_arguments(
        planned_whats.add_parser(schedules_command.EDIT, help="change what is given of a task")
    )
    for what, said in (
        (schedules_command.REMOVE, "take a task away"),
        (schedules_command.ENABLE, "have a task run"),
        (schedules_command.DISABLE, "have a task not run"),
    ):
        changing = planned_whats.add_parser(what, help=said)
        changing.add_argument("id", metavar="ID")
    for one in planned_whats.choices.values():
        one.add_argument(
            "--json",
            action="store_true",
            help="answer in one document of JSON, for another program",
        )
    searching = commands.add_parser(
        search_key.SEARCH_KEY,
        help="keep or delete the key of a service that searches the web, or say which are kept",
    )
    searching.add_argument(
        "service",
        nargs="?",
        choices=list(web_keys.KEYED),
        help="the service whose key is kept; without it, what is kept is said",
    )
    searching.add_argument(
        "--forget", action="store_true", help="delete the key that is kept for the service"
    )
    searching.add_argument(
        "--json",
        action="store_true",
        help="answer in one document of JSON, for another program",
    )
    return parser


def _utf8_input(most: int) -> str:
    """Read at most so many characters of the standard input, as UTF-8.

    The desktop writes its documents in UTF-8, and Python on Windows would read a pipe in the code
    page of the system instead, which turns the text of a voiceover in Chinese into nonsense.
    """
    return sys.stdin.buffer.read(most * 4).decode("utf-8", errors="replace")[:most]


def main(argv: Sequence[str] | None = None) -> int:
    """Run the command line and return the exit code of the program."""
    given = list(sys.argv[1:] if argv is None else argv)
    if not given or (given[0].startswith("-") and given[0] not in _NOT_A_COMMAND):
        given.insert(0, _CHAT)
    args = _parser().parse_args(given)
    for stream in (sys.stdout, sys.stderr):
        # Text goes out as UTF-8 also where the system would choose something else.
        with contextlib.suppress(AttributeError, ValueError):
            stream.reconfigure(encoding="utf-8", errors="replace")  # pyright: ignore[reportAttributeAccessIssue, reportUnknownMemberType]
    log = logging.getLogger("clavilux")
    handler = logging.StreamHandler(sys.stderr)
    handler.setFormatter(_Fit("clavilux: %(message)s"))
    # A conversation shows what is logged above its prompt, and keeps it from here for as
    # long as the prompt is there. Before and after that, the log goes here for it too.
    # It begins before the home is found: renaming the home of Columbina may have to be told.
    log.addHandler(handler)
    env = dict(os.environ)
    env["CLAVILUX_HOME"] = str(former.home(env))
    # The directory of the assistant in Feishu, apart from the home of the program.
    env[feishu_store.ASSISTANT_HOME] = str(feishu_store.directory(Path(env["CLAVILUX_HOME"]), env))
    # And that of the assistant in WeCom.
    env[wecom_store.ASSISTANT_HOME] = str(wecom_store.directory(Path(env["CLAVILUX_HOME"]), env))
    # And that of the assistant in QQ.
    env[qq_store.ASSISTANT_HOME] = str(qq_store.directory(Path(env["CLAVILUX_HOME"]), env))
    # Where the user keeps what several tools read, skills for one.
    env.setdefault("CLAVILUX_AGENTS_HOME", str(Path.home() / ".agents"))
    try:
        home = Path(env["CLAVILUX_HOME"])
        if not home.is_absolute():
            raise _UsageError("CLAVILUX_HOME must be an absolute path.")
        if args.command == _RUN and args.task in (None, "-"):
            if sys.stdin.isatty() and args.task is None:
                raise _UsageError("Give clavilux run a task or pipe UTF-8 text into it.")
            try:
                if hasattr(sys.stdin, "buffer"):
                    args.task = sys.stdin.buffer.read().decode("utf-8-sig")
                else:
                    args.task = sys.stdin.read()
            except (UnicodeDecodeError, OSError) as error:
                raise _UsageError("The task must be readable UTF-8 text.") from error
            if not args.task.strip():
                raise _UsageError("Standard input contained no task.")
        if args.command == _SESSIONS:
            return asyncio.run(_look(_entries_that_know_the_log(args, home), env, args))
        if args.command == _HOOKS:
            return _hooks(args, home, env)
        if args.command == _SETUP:
            return _setup(args, home, env)
        if args.command == _LOGIN:
            return _login(args, home, env)
        if args.command == _LOGOUT:
            return _logout(args, home, env)
        if args.command == _DOCTOR:
            return _doctor(args, home, env)
        if args.command == _BALANCE:
            return _balance(args, home, env)
        if args.command == _REASONING_LANGUAGE:
            return _reasoning_language(args, home)
        if args.command == search_key.SEARCH_KEY:
            try:
                return _search_key(args, home, env)
            except (EOFError, KeyboardInterrupt):
                _tell("nothing was stored")
                return _INTERRUPTED
        if args.command == schedules_command.SCHEDULES:
            return _schedules(args, home)
        if args.command == worktrees_command.WORKTREES:
            return _worktrees(args, home)
        if args.command == video_command.VIDEO:
            return video_command.run(args, lambda line: print(harmless(line)))
        if args.command == voice_command.VOICE:
            return voice_command.run(
                args,
                home=home,
                env=env,
                answer=_answer,
                tell=_tell,
                say=lambda line: print(harmless(line)),
                read_input=_utf8_input,
            )
        if args.command == _FEISHU:
            return _feishu(args, home, env)
        if args.command == _WECOM:
            return _wecom(args, home, env)
        if args.command == _QQ:
            return _qq(args, home, env)
        entries = _entries(args, home, env)
        if args.dump_config:
            dumped = _dump(entries)
            # A file or another program gets the entries as they are, to be read again.
            sys.stdout.write(harmless(dumped) if sys.stdout.isatty() else dumped)
            return 0
        if args.command in (_SERVE, _ACP):
            return asyncio.run(_serve(entries, env, args.command))
        return asyncio.run(_run(entries, env))
    except (_UsageError, CompositionError, chosen_service.SetupError) as error:
        _tell(str(error))
        return 2
    except KeyboardInterrupt:
        return _INTERRUPTED
    finally:
        log.removeHandler(handler)
