"""The fixtures of the tests of the voice: see ``support/breeze.py``."""

from collections.abc import Iterator

import pytest

from support.breeze import Breeze, FakeRunner, served


@pytest.fixture
def runner() -> FakeRunner:
    return FakeRunner()


@pytest.fixture
def breeze() -> Iterator[Breeze]:
    with served() as server:
        yield server
