"""The exact diagnostic passed through by the YAML reader depends on Python's datetime."""

from datetime import datetime

import pytest


def timestamp_error(value: str) -> str:
    with pytest.raises(ValueError, match=r"\b(day|month|hour)\b") as error:
        datetime.fromisoformat(value)
    return str(error.value)
