"""Talk to a paid service only when explicitly selected with -m live."""

import pytest


@pytest.fixture(autouse=True)
def explicit_live_run(request: pytest.FixtureRequest) -> None:
    if (request.config.getoption("markexpr") or "").strip() != "live":
        pytest.skip("Use -m live explicitly to run paid model requests")
