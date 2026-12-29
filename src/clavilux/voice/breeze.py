"""What of Breeze TTS 2 is pinned, and where it lives inside WSL or Linux.

Nothing of Breeze comes with Clavilux: its code (Apache-2.0) and its weights are downloaded at
the user's request, at the commit and the revision pinned here, which were tried together. The
weights are under the BreezeBlue Research and Non-Commercial License: they, and what is made
with them on one's own machine, are for research and non-commercial use only.
"""

__all__ = [
    "CODE_ARCHIVE",
    "CODE_COMMIT",
    "LICENCE_URL",
    "LINUX_HOME",
    "MEMORY_MIB",
    "READY_SECONDS",
    "SAMPLE_RATE",
    "UV_SHA256",
    "UV_URL",
    "UV_VERSION",
    "WEIGHTS_BYTES",
    "WEIGHTS_REPOSITORY",
    "WEIGHTS_REVISION",
]

CODE_COMMIT = "a43d19e718b322e1cb3b2aa66f6d37d7945f4b21"
"""The commit of https://github.com/breezeblue-ai/breeze-tts that is installed."""
CODE_ARCHIVE = f"https://codeload.github.com/breezeblue-ai/breeze-tts/tar.gz/{CODE_COMMIT}"
WEIGHTS_REPOSITORY = "BreezeBlue/Breeze-TTS-2"
WEIGHTS_REVISION = "3e28c5151381a722f1d8661b4118c298caa77aa4"
WEIGHTS_BYTES = 7_690_000_000
"""About how many bytes the weights are: what the progress of their download is told against."""
LICENCE_URL = f"https://huggingface.co/BreezeBlue/Breeze-TTS-2/blob/{WEIGHTS_REVISION}/LICENSE"
UV_VERSION = "0.13.13"
UV_URL = (
    f"https://github.com/astral-sh/uv/releases/download/{UV_VERSION}/"
    "uv-x86_64-unknown-linux-gnu.tar.gz"
)
UV_SHA256 = "f5721ccf97321af0b405ca7d615a830a332848e3dfb293bcd93e95c829ab37a9"
LINUX_HOME = "$HOME/.clavilux/voice"
"""Where the install lives, in the home of the Linux user: as bash reads it, in double quotes."""
MEMORY_MIB = 8000
"""How much free graphics memory the server needs to start: it holds about 7.5 GB loaded."""
READY_SECONDS = 180.0
"""How long the server may take to load before it is given up: it takes about 40 seconds."""
SAMPLE_RATE = 24000
"""The rate of the speech that the server answers: mono, signed 16 bits, little-endian."""
