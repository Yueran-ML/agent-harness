"""The install of Breeze inside WSL or Linux, in ``~/.clavilux/voice`` of the Linux user.

Its steps, each told as it goes:

- ``check``: curl, tar, sha256sum and ``nvidia-smi`` are there, and room on the disk for what is
  still to come; and which steps are done already.
- ``uv``: uv, of the version pinned, its archive checked against its SHA-256.
- ``code``: the code of Breeze at the commit pinned, unpacked into ``code/``.
- ``python``: an environment of Python 3.12 in ``venv/``, made by uv.
- ``packages``: what the code requires, PyTorch for CUDA 12.8 among it.
- ``weights``: the weights at the revision pinned, into ``weights/``; their bytes told as they
  come. A download that was stopped goes on where it was.
- ``launcher``: Clavilux's launcher copied in, and ``install.json`` written: the commit, the
  revision, and when the install finished.

A step that is done is passed over, as its files say: run again, the install goes on from the step
that did not finish. Stopping it is killing its process. uv keeps its cache and the Pythons that
it downloads in the install too, so that taking the install away leaves nothing behind.
"""

import json
import shlex
import shutil
import sys
from collections.abc import Callable
from datetime import UTC, datetime
from importlib import resources
from typing import Any

from clavilux.voice.breeze import (
    CODE_ARCHIVE,
    CODE_COMMIT,
    LINUX_HOME,
    UV_SHA256,
    UV_URL,
    UV_VERSION,
    WEIGHTS_BYTES,
    WEIGHTS_REPOSITORY,
    WEIGHTS_REVISION,
)
from clavilux.voice.host import Host
from clavilux.voice.settings import VoiceError

__all__ = ["STEPS", "Told", "installed", "launcher_source", "removed"]

Told = Callable[[dict[str, Any]], None]
"""What is told each line of progress, as the command line writes it."""

STEPS = ("uv", "code", "python", "packages", "weights", "launcher")
"""The steps after ``check``, in order."""

_BACKEND = "cu128"
"""The build of PyTorch: for CUDA 12.8."""
_PACKAGES_BYTES = 6_000_000_000
"""About how much room the environment and the packages take."""
_KEPT_LINES = 12
"""How many of the last lines of a step that failed are told."""

_PREAMBLE = f"""set -euo pipefail
V="{LINUX_HOME}"
mkdir -p "$V"
export PATH="$PATH:/usr/lib/wsl/lib"
export UV_CACHE_DIR="$V/cache" UV_PYTHON_INSTALL_DIR="$V/python" UV_NO_PROGRESS=1
"""
"""What every script begins with: where the install is, and where uv keeps what it downloads."""

_CHECK = f"""{_PREAMBLE}
for program in curl tar sha256sum; do
  command -v "$program" >/dev/null || echo "@@missing $program"
done
nvidia-smi -L >/dev/null 2>&1 || echo "@@missing gpu"
echo "@@free $(df -Pk "$V" | awk 'NR==2 {{print $4}}')"
echo "@@weights $(du -sb "$V/weights" 2>/dev/null | cut -f1)"
if [ -x "$V/uv" ] && "$V/uv" --version 2>/dev/null | grep -q " {UV_VERSION}"; then
  echo "@@done uv"
fi
if [ "$(cat "$V/code/.commit" 2>/dev/null)" = "{CODE_COMMIT}" ]; then echo "@@done code"; fi
if [ -x "$V/venv/bin/python" ] \\
  && "$V/venv/bin/python" -c 'import sys; assert sys.version_info[:2] == (3, 12)' 2>/dev/null
then
  echo "@@done python"
fi
if [ -f "$V/code/requirements.txt" ]; then
  wanted="$(sha256sum "$V/code/requirements.txt" | cut -d' ' -f1) {_BACKEND}"
  if [ "$(cat "$V/venv/.packages" 2>/dev/null)" = "$wanted" ]; then echo "@@done packages"; fi
fi
if [ "$(cat "$V/weights/.revision" 2>/dev/null)" = "{WEIGHTS_REVISION}" ]; then
  echo "@@done weights"
fi
"""

_SCRIPTS = {
    "uv": f"""{_PREAMBLE}
t="$(mktemp -d "$V/.download.XXXXXX")"
trap 'rm -rf "$t"' EXIT
echo "Downloading uv {UV_VERSION}"
curl -fsSL --retry 3 -o "$t/uv.tar.gz" {shlex.quote(UV_URL)}
if ! echo "{UV_SHA256}  $t/uv.tar.gz" | sha256sum -c --status; then echo "@@checksum"; exit 3; fi
tar -xzf "$t/uv.tar.gz" -C "$t"
install -m 755 "$t/uv-x86_64-unknown-linux-gnu/uv" "$V/uv"
""",
    "code": f"""{_PREAMBLE}
t="$(mktemp -d "$V/.download.XXXXXX")"
trap 'rm -rf "$t"' EXIT
echo "Downloading the code of Breeze at {CODE_COMMIT[:12]}"
curl -fsSL --retry 3 -o "$t/code.tar.gz" {shlex.quote(CODE_ARCHIVE)}
mkdir "$t/code"
tar -xzf "$t/code.tar.gz" -C "$t/code" --strip-components=1
echo "{CODE_COMMIT}" > "$t/code/.commit"
rm -rf "$V/code"
mv "$t/code" "$V/code"
""",
    "python": f"""{_PREAMBLE}
echo "Making an environment of Python 3.12"
"$V/uv" venv --clear --python 3.12 "$V/venv"
""",
    "packages": f"""{_PREAMBLE}
echo "Installing the packages of Breeze, PyTorch among them (some 4 GB)"
"$V/uv" pip install --python "$V/venv/bin/python" -r "$V/code/requirements.txt" \\
  --torch-backend={_BACKEND}
if [ ! -x "$V/venv/bin/hf" ]; then
  "$V/uv" pip install --python "$V/venv/bin/python" "huggingface_hub>=0.34"
fi
echo "$(sha256sum "$V/code/requirements.txt" | cut -d' ' -f1) {_BACKEND}" > "$V/venv/.packages"
""",
    "weights": f"""{_PREAMBLE}
mkdir -p "$V/weights"
echo "Downloading the weights of Breeze (7.2 GB)"
"$V/venv/bin/hf" download {WEIGHTS_REPOSITORY} --revision {WEIGHTS_REVISION} \\
  --local-dir "$V/weights" &
p=$!
while kill -0 "$p" 2>/dev/null; do
  echo "@@bytes $(du -sb "$V/weights" | cut -f1)"
  sleep 2
done
wait "$p"
echo "{WEIGHTS_REVISION}" > "$V/weights/.revision"
echo "@@bytes $(du -sb "$V/weights" | cut -f1)"
""",
}

_MESSAGES = {
    "uv": "uv is installed",
    "code": "The code of Breeze is in place",
    "python": "Python 3.12 is ready",
    "packages": "The packages are installed",
    "weights": "The weights are downloaded",
    "launcher": "Breeze is installed",
}

_REMOVE = f"""V="{LINUX_HOME}"
if [ -n "$HOME" ] && [ -d "$V" ]; then rm -rf "$V"; fi
"""


def launcher_source() -> bytes:
    """The launcher as Linux text, including when installed from a Windows checkout."""
    source = resources.files("clavilux.voice").joinpath("launcher.py")
    return source.read_text(encoding="utf-8").encode("utf-8")


def _finish(now: datetime) -> str:
    record = json.dumps(
        {
            "code": CODE_COMMIT,
            "weights": WEIGHTS_REVISION,
            "finished": now.isoformat(timespec="seconds"),
        }
    )
    return f"""{_PREAMBLE}
cat > "$V/launcher.py"
printf '%s\\n' {shlex.quote(record)} > "$V/install.json"
"""


def _host_space(distro: str) -> int | None:
    """Space for the selected WSL virtual disk on its actual Windows volume."""
    if sys.platform == "win32":
        import winreg

        try:
            with winreg.OpenKey(
                winreg.HKEY_CURRENT_USER, r"Software\Microsoft\Windows\CurrentVersion\Lxss"
            ) as root:
                for index in range(winreg.QueryInfoKey(root)[0]):
                    with winreg.OpenKey(root, winreg.EnumKey(root, index)) as item:
                        if winreg.QueryValueEx(item, "DistributionName")[0] == distro:
                            return shutil.disk_usage(winreg.QueryValueEx(item, "BasePath")[0]).free
        except OSError:
            return None
    return None


def _checked(host: Host, told: Told, where: str) -> set[str]:
    """Run the step ``check``, and return the steps that are done.

    Raises:
        VoiceError: Something that the install needs is not there.
    """
    told({"step": "check", "message": f"Checking {where}"})
    lines = host.lines(_CHECK)
    try:
        said = list(lines)
        code = lines.code()
    finally:
        lines.stop()
    if code != 0:
        raise VoiceError("install", f"{where} could not be checked: {_last(said)}")
    found = {line.split()[0]: line.split()[1:] for line in said if line.startswith("@@")}
    done = {line.split()[1] for line in said if line.startswith("@@done ")}
    missing = {line.split()[1] for line in said if line.startswith("@@missing ")}
    if missing & {"curl", "tar", "sha256sum"}:
        programs = ", ".join(sorted(missing & {"curl", "tar", "sha256sum"}))
        raise VoiceError(
            "no_curl",
            f"{where} lacks {programs}: install them there, as with "
            "'sudo apt install curl tar coreutils'",
        )
    if "gpu" in missing:
        raise VoiceError(
            "no_gpu",
            f"nvidia-smi does not work in {where}: Breeze needs an NVIDIA graphics card, and on "
            "Windows the NVIDIA driver of Windows, which brings it to WSL",
        )
    needed = 0
    if "packages" not in done:
        needed += _PACKAGES_BYTES
    if "weights" not in done:
        have = found.get("@@weights", [])
        needed += max(0, WEIGHTS_BYTES - (int(have[0]) if have and have[0].isdigit() else 0))
    if host.platform == "wsl" and host.distro and needed:
        available = _host_space(host.distro)
        if available is None:
            told({"step": "check", "message": "Check the free space on the WSL host drive."})
        elif available < needed:
            raise VoiceError(
                "disk",
                f"WSL host drive: {available / 1e9:.1f} GB available, "
                f"about {needed / 1e9:.1f} GB needed.",
            )
    free = found.get("@@free", [])
    if free and free[0].isdigit() and int(free[0]) * 1024 < needed:
        raise VoiceError(
            "disk",
            f"{where} has {int(free[0]) / 1024**2:.1f} GB free, and the install needs about "
            f"{needed / 1000**3:.0f} GB more",
        )
    told({"step": "check", "message": f"{where} has what Breeze needs"})
    return done


def _last(lines: list[str]) -> str:
    kept = [line for line in lines if line.strip() and not line.startswith("@@")][-_KEPT_LINES:]
    return " / ".join(kept) or "it said nothing"


def _step(host: Host, step: str, script: str, told: Told, *, input: bytes | None = None) -> None:
    """Run one step, telling what it says.

    Raises:
        VoiceError: It failed: its last lines say why.
    """
    if input is not None:
        ran = host.run(script, input=input, timeout=60.0)
        if ran.code != 0:
            raise VoiceError("install", f"the step {step} failed: {ran.complaint()}")
        return
    lines = host.lines(script)
    try:
        said: list[str] = []
        for line in lines:
            said.append(line)
            if line.startswith("@@bytes "):
                amount = line.split()[1] if len(line.split()) > 1 else ""
                if amount.isdigit():
                    told(
                        {
                            "step": step,
                            "message": "Downloading the weights",
                            "done": min(int(amount), WEIGHTS_BYTES),
                            "total": WEIGHTS_BYTES,
                        }
                    )
            elif line.startswith("@@checksum"):
                raise VoiceError(
                    "checksum",
                    "the archive of uv that was downloaded is not the one expected: its SHA-256 "
                    "differs. Nothing was installed from it",
                )
            elif line.strip() and not line.startswith("@@"):
                told({"step": step, "message": line.strip()[:300]})
        if lines.code() != 0:
            raise VoiceError("install", f"the step {step} failed: {_last(said)}")
    finally:
        lines.stop()


def installed(
    host: Host, told: Told, *, where: str, now: Callable[[], datetime] | None = None
) -> None:
    """Install Breeze, or go on with an install that did not finish. This blocks.

    Args:
        host: Where it is installed.
        told: Told each line of progress.
        where: What the place is called for a person: the distribution of WSL, or "this machine".
        now: The clock that the install is dated by.

    Raises:
        VoiceError: A step failed, or something that the install needs is not there.
    """
    done = _checked(host, told, where)
    for step in STEPS:
        if step in done:
            told({"step": step, "message": f"{_MESSAGES[step]} already"})
            continue
        if step == "launcher":
            finished = (now or (lambda: datetime.now(UTC)))()
            _step(host, step, _finish(finished), told, input=launcher_source())
        else:
            _step(host, step, _SCRIPTS[step], told)
        told({"step": step, "message": _MESSAGES[step]})


def removed(host: Host) -> None:
    """Take the install away, whole. This blocks.

    Raises:
        VoiceError: It could not be taken away.
    """
    ran = host.run(_REMOVE, timeout=120.0)
    if ran.code != 0:
        raise VoiceError("uninstall", f"the install could not be taken away: {ran.complaint()}")
