"""Models of other services: an adapter for a service that a workflow names, made when it is named.

A conversation talks to one service, through the adapter that its profile
loads. A workflow may hand a part of its task to a model of another service,
named as ``service/model``. This plugin makes the adapter of such a service
the first time that one of its models is named, and not before: the adapter
of a service of :data:`columbina.llm.services.PRESETS` whose key is there,
in its variable or among the keys that the user stored (see
:mod:`columbina.llm.credentials`), or that asks for no key, and for which no
adapter is registered yet. Its config is the one that ``columbina setup``
would write for the service, see :func:`columbina.llm.services.adapter_config`.

That a key is there says only that the service can be asked. It is never a
yes to send a prompt there: who may receive the prompts of a workflow is said
by the user in the config of the workflows, and checked there before every
agent and every request. This module answers only which services can be
asked, and makes their adapters.

No key is read here, and none is logged: what is looked at is whether one is
stored, and the adapter looks for the key itself when it makes a request, as
every adapter does. A file of keys that cannot be read is said in a warning
that names the file and what is wrong with it, never what it holds.
"""

from __future__ import annotations

import asyncio
import logging
import os
from collections.abc import Callable, Container, Iterable, Mapping
from pathlib import Path
from typing import Any, Protocol

import httpx
from pydantic import BaseModel

from columbina.kernel import Context, ServiceKey
from columbina.llm.adapters import anthropic_messages, openai_chat, openai_responses
from columbina.llm.credentials import CredentialsError, origin_of, stored, trimmed
from columbina.llm.runtime import LLM, Llm, LlmAdapter
from columbina.llm.services import PRESETS, Service, adapter_config, preset, protocol_at

__all__ = ["OTHERS", "Config", "Others", "apply", "inject", "known_services", "name", "named"]

name = "llm-others"
inject = (LLM,)

logger = logging.getLogger(__name__)


class _Adapter(LlmAdapter, Protocol):
    """An adapter that holds connections, which are closed when it goes."""

    async def aclose(self) -> None:
        """Close the connections to the service."""
        ...


_Make = Callable[[dict[str, Any], httpx.AsyncBaseTransport | None], _Adapter]


def _chat(config: dict[str, Any], transport: httpx.AsyncBaseTransport | None) -> _Adapter:
    return openai_chat.OpenAIChat(openai_chat.Config.model_validate(config), transport=transport)


def _responses(config: dict[str, Any], transport: httpx.AsyncBaseTransport | None) -> _Adapter:
    return openai_responses.OpenAIResponses(
        openai_responses.Config.model_validate(config), transport=transport
    )


def _anthropic(config: dict[str, Any], transport: httpx.AsyncBaseTransport | None) -> _Adapter:
    return anthropic_messages.AnthropicMessages(
        anthropic_messages.Config.model_validate(config), transport=transport
    )


_MAKERS: dict[str, _Make] = {
    "openai-chat": _chat,
    "openai-responses": _responses,
    "anthropic": _anthropic,
}
"""How the adapter of a service is made, by what the service speaks where it is asked."""


def named(model: str, known: Container[str]) -> tuple[str | None, str]:
    """Return the service and the model that a name of a model says.

    ``service/model`` names a model of a service when what comes before the
    first ``/`` is a service in ``known``, and the model is all that follows:
    ``openrouter/anthropic/claude`` is the model ``anthropic/claude`` of
    OpenRouter. Any other name names no service, and is the whole name of a
    model of the service in use, such as ``meta-llama/llama-3`` of OpenRouter.

    Args:
        model: The name of the model.
        known: The names of the services, see :func:`known_services`.
    """
    service, slash, rest = model.partition("/")
    return (service, rest) if slash and service in known else (None, model)


def known_services(ctx: Context, allowed: Iterable[str] = ()) -> frozenset[str]:
    """Return the names of the services that a name of a model can start with.

    They are the services that are known by name, those with an adapter, and
    those that the user allowed.

    Args:
        ctx: Where the model service is found.
        allowed: The services that the user allowed.
    """
    llm = ctx.get(LLM)
    return frozenset(
        (*(service.name for service in PRESETS), *(() if llm is None else llm.adapters), *allowed)
    )


class Config(BaseModel):
    """The config of the plugin.

    Attributes:
        keys: The file of the keys that the user stored, as ``columbina setup``
            writes it. The adapters look for their keys there.
    """

    keys: Path


class Others:
    """The adapters of the services that the agents of workflows name.

    Args:
        ctx: The context of the plugin. The adapters that are made belong to
            it, and go when it goes.
        llm: The model service, in which the adapters are registered.
        keys: The file of the keys that the user stored.
        env: The environment in which keys and addresses are looked up, or
            ``None`` for the one of the process, as it is when it is asked.
        transport: The transport of the HTTP clients of the adapters, for
            tests. A request that goes to it goes through no proxy.
    """

    def __init__(
        self,
        ctx: Context,
        llm: Llm,
        keys: Path,
        *,
        env: Mapping[str, str] | None = None,
        transport: httpx.AsyncBaseTransport | None = None,
    ) -> None:
        self._ctx = ctx
        self._llm = llm
        self._keys = keys
        self._env = env
        self._transport = transport

    def _environment(self) -> Mapping[str, str]:
        return os.environ if self._env is None else self._env

    def _stored(self) -> Mapping[str, str]:
        """Return the place of each key that is stored, by its service, without reading any key."""
        try:
            return stored(self._keys)
        except CredentialsError as error:
            # The error names the file and what is wrong with it, and holds no key.
            logger.warning("the stored keys cannot be used by the agents of workflows: %s", error)
            return {}

    def _keyed(self, service: Service, keys: Mapping[str, str]) -> bool:
        """Tell whether a request to a service can be made: it has a key, or needs none.

        A stored key counts where it was stored for the place that the service is asked at:
        the adapter would send it nowhere else.
        """
        if not service.key_required:
            return True
        env = self._environment()
        variable = service.key_env
        if variable is not None and trimmed(env.get(variable, "")):
            return True
        address = (env.get(service.base_url_env) if service.base_url_env else None) or (
            service.base_url
        )
        return keys.get(service.name) == origin_of(address)

    async def usable(self) -> tuple[str, ...]:
        """Return the services that can be asked: those with an adapter, then those that need one.

        No adapter is made, and nothing is asked of a service.
        """
        keys = await asyncio.to_thread(self._stored)
        found = dict.fromkeys(self._llm.adapters)
        found.update(
            dict.fromkeys(service.name for service in PRESETS if self._keyed(service, keys))
        )
        return tuple(found)

    async def adapter(self, service: str) -> bool:
        """Make sure that a service has an adapter, and tell whether it has one.

        An adapter that is registered already is the one that is used: the
        user's own config for a service comes before what is known of it here.
        Otherwise one is made for a service that is known by name and can be
        asked. Nothing is asked of the service.

        Args:
            service: The name of the service.
        """
        if service in self._llm.adapters:
            return True
        known = preset(service)
        if known is None:
            return False
        keys = await asyncio.to_thread(self._stored)
        if not self._keyed(known, keys):
            return False
        # Another agent may have made it while the keys were looked at.
        if service not in self._llm.adapters:
            self._register(known)
        return True

    def _register(self, service: Service) -> None:
        env = self._environment()
        config = adapter_config(service, str(self._keys), env)
        # The config is written for a profile, in which a dollar sign stands for itself twice.
        config["base_url"] = str(config["base_url"]).replace("$$", "$")
        adapter = _MAKERS[protocol_at(service, env)](config, self._transport)
        self._ctx.effect(lambda: adapter.aclose)
        self._llm.adapters.add(self._ctx, service.name, adapter)
        logger.info("the agents of workflows may ask %s: its adapter is made", service.name)


OTHERS = ServiceKey[Others]("llm-others")
"""The adapters of the services that the agents of workflows name."""


def apply(ctx: Context, config: Config) -> None:
    """Provide the adapters of other services, made when they are named."""
    ctx.provide(OTHERS, Others(ctx, ctx.use(LLM), config.keys))
