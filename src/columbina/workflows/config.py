"""Bounds and locations for workflow runs."""

import math
from pathlib import Path
from typing import Literal

from pydantic import BaseModel, Field, field_validator


class Config(BaseModel):
    """The workflow plugin's limits, independent of any running service."""

    home: Path
    saved: Path | None = None
    background: bool = True
    approvals: Literal["ask", "never"] = "ask"
    consent: bool = True
    guideline: int = Field(default=10, ge=1)
    concurrent: int | None = Field(default=None, ge=1)
    concurrent_all: int = Field(default=32, ge=1)
    agents: int = Field(default=1000, ge=1)
    items: int = Field(default=4096, ge=1)
    agent_steps: int = Field(default=300, ge=1)
    agent_seconds: float = Field(default=4 * 3600, gt=0, allow_inf_nan=False)
    run_seconds: float = Field(default=12 * 3600, gt=0, allow_inf_nan=False)
    caps: dict[str, float] = Field(default_factory=lambda: {"USD": 20.0})
    task_caps: dict[str, float] = Field(default_factory=lambda: {"USD": 20.0})
    fallback_tokens: int = Field(default=1_000_000, ge=1)
    live_runs_per_parent: int = Field(default=2, ge=1)
    isolated_calls: int = Field(default=64, ge=1)
    kept_worktrees: int = Field(default=64, ge=1)
    min_free_bytes: int = Field(default=2 * 1024**3, ge=0)
    copied_bytes: int = Field(default=4 * 1024**3, ge=0)
    allowed_services: tuple[str, ...] = ()
    left_out: tuple[str, ...] = ("computer", "video_*", "photo_*")
    lsp: bool = False
    rate_wait_seconds: float = Field(default=1800, gt=0, allow_inf_nan=False)
    auto_continue_seconds: float = Field(default=6 * 3600, ge=0, allow_inf_nan=False)
    balance_seconds: float = Field(default=600, gt=0, allow_inf_nan=False)
    script_steps: int = Field(default=20_000_000, ge=1000)
    enabled: bool = True
    keyword: bool = True

    @field_validator("home", "saved")
    @classmethod
    def _whole(cls, given: Path | None) -> Path | None:
        if given is not None and not given.is_absolute():
            raise ValueError(f"{given} does not begin at a root. Give the whole path")
        return given

    @field_validator("caps", "task_caps")
    @classmethod
    def _caps(cls, given: dict[str, float]) -> dict[str, float]:
        for currency, amount in given.items():
            if not currency or not math.isfinite(amount) or amount < 0:
                raise ValueError("a spending cap needs a currency and a finite, nonnegative amount")
        return given
