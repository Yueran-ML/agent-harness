"""Clavilux: a plugin-based agent harness."""

import os
from importlib.metadata import version

from clavilux.former import carry_variables

# The variables that Columbina, as the program was called before, was given hold from here
# under the new names too, for everything that this process reads and starts.
carry_variables(os.environ)

__version__ = version("clavilux")

__all__ = ["__version__"]
