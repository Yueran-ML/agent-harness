"""Mutants of the reaper of macOS, which ends what the commands of a process left once it ends.

They live apart from ``mutants.py`` only to keep that file from growing
further. ``mutants.py`` adds the sets of this file to its own at its end, so
that ``mutate.py`` and ``test_mutants.py`` find them under their names like
any other.

None of them has the reaper kill a group that it was not told of: a fault like
that would kill programs of the machine that have nothing to do with a test.
"""

from mutation.mutants import MutantSet, mutant, on_macos

REAPER = "src/columbina/reaper.py"
PROCESS = "src/columbina/process.py"

_REAPER = (
    mutant(
        "a line without a plus tells of a program",
        REAPER,
        '    if not text.startswith(b"+") or not digits.isdigit():\n',
        "    if not digits.isdigit():\n",
    ),
    mutant(
        "the first process of the machine can be told of",
        REAPER,
        "    return number if 1 < number <= _LARGEST else None\n",
        "    return number if 0 < number <= _LARGEST else None\n",
    ),
    mutant(
        "a number that no process has is taken",
        REAPER,
        "    return number if 1 < number <= _LARGEST else None\n",
        "    return number if 1 < number else None\n",
    ),
    mutant(
        "a program that has ended is still watched",
        REAPER,
        "        self._leaders.discard(leader)\n",
        "",
    ),
    mutant(
        "the group of a program that ended before it was watched is left",
        REAPER,
        "        return error in (0, errno.ESRCH)\n",
        "        return error == 0\n",
    ),
    mutant(
        "a group is killed although its program could not be watched",
        REAPER,
        "        return error in (0, errno.ESRCH)\n",
        "        return True\n",
    ),
    on_macos(
        mutant(
            "the reaper is told of no program",
            PROCESS,
            "            self._group = pid\n"
            '            if sys.platform == "darwin":  # pragma: macos only\n'
            "                reaper.watch(pid)\n",
            "            self._group = pid\n",
        )
    ),
    on_macos(
        mutant(
            "a Python that does not know its own program has every command fail",
            REAPER,
            "except (OSError, TypeError, ValueError, subprocess.SubprocessError)",
            "except (OSError, ValueError, subprocess.SubprocessError)",
        )
    ),
    on_macos(
        mutant(
            "the reaper is in the session of this process",
            REAPER,
            "                    start_new_session=True,\n",
            "",
        )
    ),
    on_macos(
        mutant(
            "the reaper holds the error stream of this process",
            REAPER,
            "                    stderr=subprocess.DEVNULL,\n",
            "",
        )
    ),
    on_macos(
        mutant(
            "the reaper holds the working directory of this process",
            REAPER,
            '                    cwd="/",\n',
            "",
        )
    ),
    on_macos(
        mutant(
            "a reaper that has gone is not started again",
            REAPER,
            "                for _ in range(2):\n",
            "                for _ in range(1):\n",
        )
    ),
    on_macos(
        mutant(
            "a reaper that cannot be told of a command is given up without a word",
            REAPER,
            '                self._fail("the reaper could not be told of a command")\n',
            "",
        )
    ),
    on_macos(
        mutant(
            "a program that says something else is taken for a reaper",
            REAPER,
            "        if heard != _READY:\n",
            "        if not heard:\n",
        )
    ),
    on_macos(
        mutant(
            "a program that says nothing is waited for without end",
            REAPER,
            "                if left <= 0:\n",
            "                if False:\n",
        )
    ),
    on_macos(
        mutant(
            "a program that is not the reaper is left running",
            REAPER,
            "            with contextlib.suppress(OSError):\n                running.kill()\n",
            "",
        )
    ),
    on_macos(
        mutant(
            "what is left of a group is not killed as its program ends",
            REAPER,
            "                    if watched.ended(event.ident, error):\n"
            "                        _kill_group(event.ident)\n",
            "                    watched.ended(event.ident, error)\n",
        )
    ),
    on_macos(
        mutant(
            "the reaper kills every group and ends as soon as one program ends",
            REAPER,
            "                    if watched.ended(event.ident, error):\n"
            "                        _kill_group(event.ident)\n",
            "                    if watched.ended(event.ident, error):\n"
            "                        _end(watched)\n",
        )
    ),
    on_macos(
        mutant(
            "the reaper kills nothing as its input closes",
            REAPER,
            "        for leader in watched.left():\n            _kill_group(leader)\n",
            "",
        )
    ),
)

REAPER_SETS: dict[str, MutantSet] = {"reaper": MutantSet(("tests/test_process.py",), _REAPER)}
"""The sets of this file, by the name that ``mutate.py`` takes."""
