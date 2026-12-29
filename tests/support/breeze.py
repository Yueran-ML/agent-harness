"""Fakes for the tests of the voice: a runner of commands, and a Breeze server that streams PCM.

No test of the voice runs ``wsl.exe``, ``bash`` or ``nvidia-smi``, downloads anything, or starts
Breeze.
"""

import contextlib
import email.parser
import email.policy
import socketserver
import threading
from collections.abc import Callable, Generator, Mapping, Sequence
from dataclasses import dataclass, field
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from typing import Any, TypeAlias

from clavilux.voice.host import Lines, Ran


@dataclass
class Call:
    """A command that the fake runner was asked to run."""

    argv: list[str]
    input: bytes | None
    env: Mapping[str, str] | None
    how: str

    @property
    def script(self) -> str:
        """The script of bash that it runs, or the command line where it is none."""
        if "-lc" in self.argv:
            return self.argv[self.argv.index("-lc") + 1]
        return " ".join(self.argv)


Answer: TypeAlias = Ran | OSError | Callable[[Call], "Ran | OSError"]
"""What a command is answered: its output, an error, or what a function makes of the call."""


@dataclass
class FakeRunner:
    """Answers each command by the first rule whose text is in its script."""

    rules: list[tuple[str, Answer]] = field(default_factory=list[tuple[str, Answer]])
    calls: list[Call] = field(default_factory=list[Call])

    def on(self, text: str, answer: Answer) -> None:
        self.rules.insert(0, (text, answer))

    def _answer(self, call: Call) -> Ran:
        self.calls.append(call)
        for text, answer in self.rules:
            if text in call.script:
                given = answer(call) if callable(answer) else answer
                if isinstance(given, OSError):
                    raise given
                return given
        return Ran(0)

    def run(
        self,
        argv: Sequence[str],
        *,
        input: bytes | None = None,
        timeout: float = 30.0,
        env: Mapping[str, str] | None = None,
    ) -> Ran:
        return self._answer(Call(list(argv), input, env, "run"))

    def lines(
        self,
        argv: Sequence[str],
        *,
        input: bytes | None = None,
        env: Mapping[str, str] | None = None,
    ) -> Lines:
        ran = self._answer(Call(list(argv), input, env, "lines"))
        said = ran.said().splitlines()
        return Lines(iter(said), lambda: ran.code, lambda: None)

    def detached(self, argv: Sequence[str], *, env: Mapping[str, str] | None = None) -> None:
        self._answer(Call(list(argv), None, env, "detached"))

    def scripts(self, how: str | None = None) -> list[str]:
        return [call.script for call in self.calls if how is None or call.how == how]


def listed(*lines: str) -> bytes:
    """What ``wsl.exe -l -v`` writes: UTF-16LE, its first line the names of the columns."""
    text = "\r\n".join(["  NAME      STATE           VERSION", *lines]) + "\r\n"
    return text.encode("utf-16-le")


@dataclass
class Asked:
    """A request that the fake server was sent: the fields of its form."""

    fields: dict[str, bytes]

    def text(self, name: str) -> str | None:
        value = self.fields.get(name)
        return None if value is None else value.decode()


@dataclass
class Breeze:
    """A fake server of Breeze: ``/docs`` answers, and ``/v1/audio/speech`` streams PCM.

    Each request is answered with ``seconds`` of PCM made of the number of the request, in
    chunks, or with ``status`` and ``detail`` where ``status`` is not 200.
    """

    url: str
    asked: list[Asked] = field(default_factory=list[Asked])
    seconds: float = 0.5
    status: int = 200
    detail: bytes = b'{"detail": "no"}'
    odd: bool = False
    docs: int = 200
    """What ``/docs`` answers: 200 once the server is ready."""


def _form(content_type: str, body: bytes) -> dict[str, bytes]:
    message = email.parser.BytesParser(policy=email.policy.HTTP).parsebytes(
        f"Content-Type: {content_type}\r\n\r\n".encode() + body
    )
    fields: dict[str, bytes] = {}
    for part in message.iter_parts():
        name = part.get_param("name", header="content-disposition")
        payload = part.get_payload(decode=True)
        assert isinstance(name, str)
        assert isinstance(payload, bytes)
        fields[name] = payload
    return fields


class _Loopback(ThreadingHTTPServer):
    """A server of this machine, not named by DNS: on macOS that can take half a minute."""

    def server_bind(self) -> None:
        socketserver.TCPServer.server_bind(self)
        self.server_name = "127.0.0.1"
        self.server_port = self.server_address[1]


@contextlib.contextmanager
def served() -> Generator[Breeze]:
    holder: list[Breeze] = []

    class Handler(BaseHTTPRequestHandler):
        def log_message(self, format: str, *args: Any) -> None:
            pass

        def do_GET(self) -> None:
            schema = self.path == "/openapi.json"
            body = b'{"paths":{"/v1/audio/speech":{}}}' if schema else b""
            self.send_response(holder[0].docs if schema or self.path == "/docs" else 404)
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

        def do_POST(self) -> None:
            server = holder[0]
            length = int(self.headers["Content-Length"])
            body = self.rfile.read(length)
            server.asked.append(Asked(_form(self.headers["Content-Type"], body)))
            if server.status != 200:
                self.send_response(server.status)
                self.send_header("Content-Length", str(len(server.detail)))
                self.end_headers()
                self.wfile.write(server.detail)
                return
            sample = len(server.asked).to_bytes(2, "little", signed=True)
            pcm = sample * round(24000 * server.seconds)
            if server.odd:
                pcm += b"\x01"
            self.send_response(200)
            self.send_header("Content-Type", "application/octet-stream")
            self.send_header("Content-Length", str(len(pcm)))
            self.end_headers()
            for at in range(0, len(pcm), 4800):
                self.wfile.write(pcm[at : at + 4800])
                self.wfile.flush()

    httpd = _Loopback(("127.0.0.1", 0), Handler)
    holder.append(Breeze(f"http://127.0.0.1:{httpd.server_address[1]}"))
    serving = threading.Thread(target=httpd.serve_forever, daemon=True)
    serving.start()
    try:
        yield holder[0]
    finally:
        httpd.shutdown()
        httpd.server_close()
        serving.join(timeout=5)


def silent_port() -> int:
    """A port where nothing listens."""
    import socket

    with socket.socket() as one:
        one.bind(("127.0.0.1", 0))
        return int(one.getsockname()[1])


def wav(path: Path, seconds: float, rate: int = 24000) -> Path:
    """A WAV of one channel of 16 bits, of a quiet tone."""
    import wave

    with wave.open(str(path), "wb") as file:
        file.setnchannels(1)
        file.setsampwidth(2)
        file.setframerate(rate)
        file.writeframes(b"\x10\x00" * round(rate * seconds))
    return path
