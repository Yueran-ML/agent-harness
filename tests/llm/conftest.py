import pytest

import clavilux.llm
from clavilux.kernel import Context
from clavilux.llm import LLM, Llm


@pytest.fixture
async def llm(ctx: Context) -> Llm:
    """The model service, loaded as a plugin with a short idle timeout."""
    await ctx.plugin(clavilux.llm, {"idle_timeout_seconds": 0.05})
    return ctx.use(LLM)
