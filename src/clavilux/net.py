"""Where the requests that Clavilux makes itself go: straight, or through the proxy of the system.

httpx reads ``HTTPS_PROXY``, ``HTTP_PROXY``, ``ALL_PROXY`` and ``NO_PROXY`` by itself, and a
program that is started at a terminal has them where its user set them. An application that is
opened from the Start menu or the Finder often has none of them, while the system has a proxy:
the Internet settings of Windows or the network settings of macOS, which a tool such as Clash
sets. So where none of the three variables names a proxy, a request that Clavilux makes itself
follows what the system says, :func:`proxy_for`. The commands that an agent runs are not
touched: they have their environment as it is.
"""

import os
import ssl
import sys
import urllib.request
from collections.abc import Callable, Mapping
from functools import lru_cache
from ipaddress import ip_address
from typing import TypedDict
from urllib.parse import urlsplit

import httpx

__all__ = ["http_options", "proxy_bypass_environment", "proxy_for"]

_VARIABLES = ("https_proxy", "http_proxy", "all_proxy")
"""The variables of the environment that name a proxy, in small letters. httpx reads them."""

_HERE = ("localhost", "127.0.0.1", "::1")
"""The names of this machine. A request to it goes straight."""

_SPOKEN = ("http", "https", "socks5", "socks5h")


class _Options(TypedDict, total=False):
    proxy: str | None
    trust_env: bool
    verify: ssl.SSLContext


@lru_cache(maxsize=4)
def _tls(cafile: str | None, capath: str | None) -> ssl.SSLContext:
    """Load the CA bundle once per trust configuration, including proxy transports."""
    if cafile:
        return ssl.create_default_context(cafile=cafile)
    if capath:
        return ssl.create_default_context(capath=capath)
    return httpx.create_ssl_context(trust_env=False)


def _local(host: str) -> bool:
    if host.rstrip(".") in _HERE:
        return True
    try:
        return ip_address(host).is_loopback
    except ValueError:
        return False


def _normalized(proxy: str) -> str:
    if proxy.lower().startswith("socks://"):
        return "socks5://" + proxy[len("socks://") :]
    return proxy if "://" in proxy else f"http://{proxy}"


def http_options(url: str, env: Mapping[str, str], transport: object = None) -> _Options:
    """Handle the SOCKS shorthand before httpx parses every proxy in the environment."""
    if transport is not None:
        return {"proxy": None, "trust_env": False}
    parts = urlsplit(url)
    host = parts.hostname or ""
    verify = _tls(os.getenv("SSL_CERT_FILE"), os.getenv("SSL_CERT_DIR"))
    if _local(host):
        return {"trust_env": False, "proxy": None, "verify": verify}
    named = {name.lower(): value for name, value in env.items() if value}
    if not any(named.get(key, "").lower().startswith("socks://") for key in _VARIABLES):
        return {
            "proxy": proxy_for(url, env),
            "trust_env": any(name in named for name in _VARIABLES),
            "verify": verify,
        }
    address = f"{host}:{parts.port}" if parts.port else host
    proxy = named.get(f"{parts.scheme}_proxy") or named.get("all_proxy")
    bypass = (name.strip().lower().lstrip(".") for name in named.get("no_proxy", "").split(","))
    if any(
        rule == "*" or host == rule or host.endswith("." + rule) or address == rule
        for rule in bypass
        if rule
    ):
        proxy = None
    return {"trust_env": False, "proxy": _normalized(proxy) if proxy else None, "verify": verify}


def proxy_bypass_environment(host: str, proxies: Mapping[str, str]) -> bool:
    """Match NO_PROXY with the urllib environment-only implementation on every platform."""
    bypass: Callable[[str, Mapping[str, str]], bool] = vars(urllib.request)[
        "proxy_bypass_environment"
    ]
    return bypass(host, proxies)


def proxy_for(
    url: str,
    env: Mapping[str, str],
    *,
    system: Callable[[], Mapping[str, str]] | None = None,
    bypassed: Callable[[str], bool] | None = None,
) -> str | None:
    """Return the proxy of the system that a request to an address goes through.

    Args:
        url: The address of the request.
        env: The environment of this program.
        system: Asks the system for its proxies, by scheme, as ``urllib`` does.
        bypassed: Says whether the system lets a host go straight.

    Returns:
        The address of the proxy, or ``None``: the request goes straight, or a
        variable of the environment names a proxy, which httpx takes by itself.
        A proxy of a kind that httpx does not speak here is not taken either.
    """
    if any(name.lower() in _VARIABLES and value for name, value in env.items()):
        return None
    parts = urlsplit(url)
    host = parts.hostname or ""
    if _local(host):
        return None
    if proxy_bypass_environment(
        parts.netloc, {"no": next((v for k, v in env.items() if k.lower() == "no_proxy"), "")}
    ):
        return None
    suffix = {"win32": "registry", "darwin": "macosx_sysconf"}.get(sys.platform, "")
    if system is None:
        system = getattr(urllib.request, f"getproxies_{suffix}", urllib.request.getproxies)
    if bypassed is None:
        bypassed = getattr(urllib.request, f"proxy_bypass_{suffix}", urllib.request.proxy_bypass)
    assert system is not None
    assert bypassed is not None
    try:
        said = system()
    except OSError:
        # Settings that cannot be read say nothing of a proxy.
        return None
    proxy = said.get(parts.scheme) or said.get("all")
    if not proxy or bypassed(host):
        return None
    # The settings of Windows name a proxy without its scheme, and mean http.
    proxy = _normalized(proxy)
    return proxy if urlsplit(proxy).scheme in _SPOKEN else None
