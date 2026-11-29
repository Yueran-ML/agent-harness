"""The services that a model can come from, by name.

Many services speak the OpenAI Chat Completions protocol, and one adapter
talks to all of them. They differ in little: where they are, which
environment variable holds their key, and a few habits. Anthropic is spoken
to in its own protocol, by an adapter of its own, see
:mod:`columbina.llm.adapters.anthropic_messages`. So is OpenAI itself, whose
newer models call tools only in its Responses protocol, see
:mod:`columbina.llm.adapters.openai_responses` and :func:`protocol_at`. What
is known of a service is written down here once, so that a user names a
service and not its address.

A service that is not listed here needs no entry: its address is enough for
the adapter, and :func:`of_ones_own` makes a :class:`Service` of it.

What stands here was read in the documents of each service. Of the services
that are listed, the tests of this project talk only to DeepSeek.
"""

from collections.abc import Mapping
from dataclasses import dataclass
from typing import Any, Literal

__all__ = [
    "KEY_OF_ONES_OWN",
    "PRESETS",
    "Service",
    "adapter_config",
    "of_ones_own",
    "preset",
    "protocol_at",
]

Protocol = Literal["openai-chat", "openai-responses", "anthropic"]
"""What a service speaks, which is to say which adapter talks to it."""

KEY_OF_ONES_OWN = "COLUMBINA_API_KEY"
"""The environment variable that may hold the key of a service that is not listed here."""


@dataclass(frozen=True, slots=True)
class Service:
    """A service that a model comes from.

    Attributes:
        name: The name by which a user chooses the service. Its adapter is
            registered under it, and its stored key is kept under it.
        title: What the service is called, for a list.
        base_url: Its address, up to but without ``/chat/completions``, or
            for Anthropic without ``/v1``.
        key_env: The environment variable that may hold its key, or ``None``
            if no variable does.
        key_required: Whether the service is talked to only with a key. One
            that runs on the machine of the user asks for none.
        reasoning_style: How the service is told how much to reason.
        max_tokens_field: The name under which it takes the limit on the
            length of a reply.
        model: The model that is used where nothing names one, or ``None``
            if a model has to be named.
        context_window: How many tokens that model takes, or ``None`` if
            that is not known.
        base_url_env: An environment variable that may name another address
            for the service, or ``None``.
        key_page: The page of the service on which a key is made, as its own
            documents link to it, or ``None`` for a service that asks for none.
        effort: How hard its model is to think, as the user chose it for the
            service: ``default`` asks for nothing, and the others ask for that
            much reasoning. ``None`` where the user chose nothing, and the
            profile decides.
        protocol: What it speaks at its own address: Chat Completions, the
            Responses protocol of OpenAI, or the protocol of Anthropic. The
            first is spoken to by :mod:`columbina.llm.adapters.openai_chat`,
            the second by :mod:`columbina.llm.adapters.openai_responses`, the
            third by :mod:`columbina.llm.adapters.anthropic_messages`, which
            knows how the service is told how much to reason. What it speaks
            at another address is said by :func:`protocol_at`.
        balance: How the service is asked how much money its account has
            left, or ``None`` if it cannot be asked with its key: ``deepseek``
            for ``GET /user/balance``.
        drops_unbound_thinking: Whether the service can be asked to leave out
            thinking that was bound to a beginning of the conversation that
            has changed since, as a summary changes it, rather than refuse
            the request.
        pictures: Whether its models take pictures, over the protocol of
            OpenAI. Those of Anthropic all do.
        pictures_only: Which of its models take pictures, where not all of
            them do. Empty where ``pictures`` says it of all.
        tool_call_fields: Whether what it writes into a tool call besides the
            fields of the protocol has to come back with that call.
        listed_prefix: What it may write before the id of a model in its
            list, where a request takes the id alone. Empty for nothing.
    """

    name: str
    title: str
    base_url: str
    key_env: str | None = None
    key_required: bool = True
    reasoning_style: Literal["deepseek", "openai", "none"] = "none"
    max_tokens_field: Literal["max_tokens", "max_completion_tokens"] = "max_tokens"
    model: str | None = None
    context_window: int | None = None
    base_url_env: str | None = None
    key_page: str | None = None
    effort: Literal["default", "off", "low", "high", "max"] | None = None
    protocol: Protocol = "openai-chat"
    balance: Literal["deepseek"] | None = None
    drops_unbound_thinking: bool = False
    pictures: bool = False
    pictures_only: tuple[str, ...] = ()
    tool_call_fields: bool = False
    listed_prefix: str = ""


PRESETS: tuple[Service, ...] = (
    Service(
        name="deepseek",
        title="DeepSeek",
        base_url="https://api.deepseek.com",
        key_env="DEEPSEEK_API_KEY",
        reasoning_style="deepseek",
        model="deepseek-flash",
        context_window=1_048_576,
        base_url_env="DEEPSEEK_BASE_URL",
        key_page="https://platform.deepseek.com/api_keys",
        balance="deepseek",
        # Its Flash takes pictures, under its name and under the two older ones that the
        # service still reads as that model. Its Pro takes none.
        pictures=True,
        pictures_only=("deepseek-flash", "deepseek-v4-flash", "deepseek-v4-flash-vision-exp"),
    ),
    Service(
        name="openai",
        title="OpenAI",
        base_url="https://api.openai.com/v1",
        key_env="OPENAI_API_KEY",
        reasoning_style="openai",
        # The models that reason refuse the older name, and the others take both.
        max_tokens_field="max_completion_tokens",
        key_page="https://platform.openai.com/api-keys",
        # Its newer models call a tool and reason in one reply only here.
        protocol="openai-responses",
        pictures=True,
    ),
    Service(
        name="anthropic",
        title="Anthropic (Claude)",
        base_url="https://api.anthropic.com",
        key_env="ANTHROPIC_API_KEY",
        model="claude-opus-5-5",
        context_window=1_000_000,
        base_url_env="ANTHROPIC_BASE_URL",
        key_page="https://platform.claude.com/settings/keys",
        protocol="anthropic",
        drops_unbound_thinking=True,
    ),
    Service(
        name="google",
        title="Google (Gemini)",
        # The address at which the Gemini API speaks Chat Completions.
        base_url="https://generativelanguage.googleapis.com/v1beta/openai",
        key_env="GEMINI_API_KEY",
        # It takes reasoning_effort as the models of OpenAI do. Its models of Gemini 3 and
        # after cannot be told not to think, and are told nothing where the effort is off.
        reasoning_style="openai",
        model="gemini-3.8-flash",
        context_window=1_048_576,
        key_page="https://aistudio.google.com/apikey",
        pictures=True,
        # A call carries the signature of the thinking that made it, which has to come back.
        tool_call_fields=True,
        # It may list a model as models/ID, the name of its own protocol.
        listed_prefix="models/",
    ),
    Service(
        name="openrouter",
        title="OpenRouter",
        base_url="https://openrouter.ai/api/v1",
        key_env="OPENROUTER_API_KEY",
        key_page="https://openrouter.ai/keys",
        pictures=True,
    ),
    Service(
        name="moonshot",
        title="Moonshot AI (Kimi)",
        base_url="https://api.moonshot.cn/v1",
        key_env="MOONSHOT_API_KEY",
        # The console of Moonshot moved to the domain of Kimi. Its address for requests stays.
        key_page="https://platform.kimi.com/console/api-keys",
    ),
    Service(
        name="zhipu",
        title="Zhipu AI (GLM)",
        base_url="https://open.bigmodel.cn/api/paas/v4",
        key_env="ZAI_API_KEY",
        key_page="https://bigmodel.cn/usercenter/proj-mgmt/apikeys",
    ),
    Service(
        name="siliconflow",
        title="SiliconFlow",
        base_url="https://api.siliconflow.cn/v1",
        key_env="SILICONFLOW_API_KEY",
        key_page="https://cloud.siliconflow.cn/account/ak",
    ),
    Service(
        name="ollama",
        title="Ollama on this machine",
        base_url="http://localhost:11434/v1",
        key_required=False,
    ),
    Service(
        name="lmstudio",
        title="LM Studio on this machine",
        base_url="http://localhost:1234/v1",
        key_required=False,
    ),
)
"""The services that are known by name, in the order in which they are listed.

A user may already have given the name of a new one to a service of their own. It stays theirs
where the name is in ``_ONCE_FREE`` of :mod:`columbina.apps.setup`.
"""


def preset(name: str) -> Service | None:
    """Return the service that is known by this name, or ``None`` if none is."""
    return next((service for service in PRESETS if service.name == name), None)


def of_ones_own(name: str, base_url: str) -> Service:
    """Return a service that is not listed here, from its address.

    Nothing is known of it but where it is. So nothing is assumed: it is
    sent a key if one is found, and it is not told how much to reason.

    Args:
        name: The name that its user gave it.
        base_url: Its address, up to but without ``/chat/completions``.
    """
    return Service(
        name=name, title=base_url, base_url=base_url, key_env=KEY_OF_ONES_OWN, key_required=False
    )


def _as_written(text: str) -> str:
    """Return a text so that a config holds it as it is: its dollar signs stand for themselves."""
    return text.replace("$", "$$")


def _address(service: Service, env: Mapping[str, str]) -> str:
    """Return where a service is asked: at its address, or where its variable says."""
    if service.base_url_env is not None:
        return env.get(service.base_url_env) or service.base_url
    return service.base_url


def protocol_at(service: Service, env: Mapping[str, str]) -> Protocol:
    """Return what a service speaks where it is asked.

    The Responses protocol is known to be spoken at the address of OpenAI
    itself. Another address under the same name, such as one that passes
    requests on, is taken to speak Chat Completions, as nearly all do.

    Args:
        service: The service, with the address that its user may have given it.
        env: The environment, in which a variable may name another address.
    """
    if service.protocol == "openai-responses":
        known = preset(service.name)
        if known is None or _address(service, env) != known.base_url:
            return "openai-chat"
    return service.protocol


def adapter_config(service: Service, keys: str, env: Mapping[str, str]) -> dict[str, Any]:
    """Return the config of the adapter that talks to a service.

    Args:
        service: The service.
        keys: Where the file of stored keys lies, as a config says it. It
            may refer to environment variables.
        env: The environment. The variable of the service that names another
            address is looked up here.

    Returns:
        The config, as it stands in a plugin entry.
    """
    base_url = _address(service, env)
    config: dict[str, Any] = {"provider": service.name, "base_url": _as_written(base_url)}
    if service.key_env is not None:
        config["api_key_env"] = service.key_env
    config["api_key_file"] = keys
    if not service.key_required:
        config["api_key_required"] = False
    if service.reasoning_style != "none":
        config["reasoning_style"] = service.reasoning_style
    # The Responses protocol has one name for the limit on the length of a reply.
    if service.max_tokens_field != "max_tokens" and (
        protocol_at(service, env) != "openai-responses"
    ):
        config["max_tokens_field"] = service.max_tokens_field
    if service.pictures:
        config["pictures"] = True
    if service.pictures_only:
        config["pictures_only"] = list(service.pictures_only)
    if service.tool_call_fields:
        config["tool_call_fields"] = True
    if service.listed_prefix:
        config["listed_prefix"] = service.listed_prefix
    # What another address takes, such as one that answers as Anthropic does, is not known.
    if service.drops_unbound_thinking and base_url == service.base_url:
        config["drop_unbound_thinking"] = True
    return config
