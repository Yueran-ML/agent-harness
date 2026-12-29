"""The desktop of macOS asking to be allowed, with the functions of the system played by a fake.

No test puts up a dialog of the system: the library that ``MacOS`` loads is a
fake that answers as it is told and notes what is called of it.
"""

import ctypes
import ctypes.util
import platform
from typing import Any

import pytest

from clavilux.computer import macos
from clavilux.computer.desktop import DesktopError
from clavilux.computer.macos import MacOS

OPTIONS = 0x5EED
"""What the options that prompt are made as, in place of a dictionary of Core Foundation."""


class Native:
    """A function of the system: it takes the types it is given, answers, and is noted."""

    def __init__(self, library: "Library", name: str) -> None:
        self.library = library
        self.name = name
        self.argtypes: Any = None
        self.restype: Any = None

    def __call__(self, *arguments: Any) -> Any:
        self.library.called.append(self.name)
        if self.name == "AXUIElementCopyAttributeValue":
            arguments[2]._obj.value = 7
            return 0
        if self.name == "AXUIElementGetPid":
            arguments[1]._obj.value = 42
            return 0
        if self.name == "proc_pidpath":
            arguments[1].value = b"/Applications/Editor.app/Editor"
            return len(arguments[1].value)
        return self.library.answers.get(self.name, 1)


class Library:
    """ApplicationServices, which trusts this program with nothing until told to."""

    def __init__(self) -> None:
        self.called: list[str] = []
        self.answers: dict[str, Any] = {
            "AXIsProcessTrusted": False,
            "AXIsProcessTrustedWithOptions": False,
            "CGPreflightScreenCaptureAccess": False,
            "CGRequestScreenCaptureAccess": False,
        }

    def __getattr__(self, name: str) -> Native:
        made = Native(self, name)
        setattr(self, name, made)
        return made

    def asked(self) -> list[str]:
        """Return the callings that ask macOS for something, in their order."""
        asking = ("AXIsProcessTrustedWithOptions", "CGRequestScreenCaptureAccess")
        return [name for name in self.called if name in asking]


def loaded(name: str) -> str:
    return f"/System/{name}"


def prompting(library: Any) -> Any:
    return OPTIONS


def prompting_nothing(library: Any) -> Any:
    return None


def ran(*command: str) -> None:
    pass


def released(release: str) -> Any:
    def mac_ver() -> tuple[str, tuple[str, str, str], str]:
        return (release, ("", "", ""), "arm64")

    return mac_ver


@pytest.fixture
def library(monkeypatch: pytest.MonkeyPatch) -> Library:
    """Load the fake in place of ApplicationServices, in a process that has asked nothing yet."""
    fake = Library()
    asked: set[str] = set()

    def load(path: str) -> Library:
        return fake

    monkeypatch.setattr(ctypes.util, "find_library", loaded)
    monkeypatch.setattr(ctypes, "CDLL", load)
    monkeypatch.setattr(macos, "_ASKED", asked)
    monkeypatch.setattr(macos, "_prompting", prompting)
    on(monkeypatch, "15.1")
    return fake


def on(monkeypatch: pytest.MonkeyPatch, release: str) -> None:
    monkeypatch.setattr(platform, "mac_ver", released(release))


# Asking once


def test_acting_unallowed_asks_macos_once_in_a_process(library: Library) -> None:
    desktop = MacOS()
    with pytest.raises(DesktopError, match="pointer or the keyboard"):
        desktop.move(1, 2)
    with pytest.raises(DesktopError, match="pointer or the keyboard"):
        desktop.key("a", True)
    # Another desktop in the same process does not ask again either.
    with pytest.raises(DesktopError, match="pointer or the keyboard"):
        MacOS().scroll(0, 1)
    assert library.asked() == ["AXIsProcessTrustedWithOptions"]
    assert library.called.count("CFRelease") == 1
    assert "CGEventPost" not in library.called


def test_seeing_unallowed_asks_macos_once_in_a_process(library: Library) -> None:
    desktop = MacOS()
    for _ in range(2):
        with pytest.raises(DesktopError, match="see the screen"):
            desktop.capture((0, 0, 10, 10), (10, 10))
    assert library.asked() == ["CGRequestScreenCaptureAccess"]


def test_acting_and_seeing_are_each_asked_for(library: Library) -> None:
    desktop = MacOS()
    with pytest.raises(DesktopError):
        desktop.capture((0, 0, 10, 10), (10, 10))
    with pytest.raises(DesktopError):
        desktop.text("hi")
    assert library.asked() == ["CGRequestScreenCaptureAccess", "AXIsProcessTrustedWithOptions"]


def test_what_is_allowed_is_never_asked_for(
    library: Library, monkeypatch: pytest.MonkeyPatch
) -> None:
    library.answers |= {"AXIsProcessTrusted": True, "CGPreflightScreenCaptureAccess": True}
    monkeypatch.setattr(macos, "_ran", ran)
    desktop = MacOS()
    desktop.move(1, 2)
    desktop.key("a", True)
    with pytest.raises(DesktopError, match="took no picture"):
        desktop.capture((0, 0, 10, 10), (10, 10))
    assert library.asked() == []
    assert "CGEventPost" in library.called


def test_an_asking_that_macos_grants_at_once_lets_the_act_go_on(library: Library) -> None:
    library.answers["AXIsProcessTrustedWithOptions"] = True
    MacOS().move(1, 2)
    assert library.asked() == ["AXIsProcessTrustedWithOptions"]
    assert "CGEventPost" in library.called


def test_options_that_could_not_be_made_ask_nothing(
    library: Library, monkeypatch: pytest.MonkeyPatch
) -> None:
    monkeypatch.setattr(macos, "_prompting", prompting_nothing)
    with pytest.raises(DesktopError):
        MacOS().move(1, 2)
    assert library.asked() == []
    assert "CFRelease" not in library.called


# Where in the settings


@pytest.mark.parametrize(
    ("release", "acting", "seeing"),
    [
        (
            "12.7.4",
            "System Preferences, Security & Privacy, Privacy, Accessibility",
            "System Preferences, Security & Privacy, Privacy, Screen Recording",
        ),
        (
            "13.6",
            "System Settings, Privacy & Security, Accessibility",
            "System Settings, Privacy & Security, Screen Recording",
        ),
        (
            "14.5",
            "System Settings, Privacy & Security, Accessibility",
            "System Settings, Privacy & Security, Screen Recording",
        ),
        (
            "15.1",
            "System Settings, Privacy & Security, Accessibility",
            "System Settings, Privacy & Security, Screen & System Audio Recording",
        ),
        (
            "26.0",
            "System Settings, Privacy & Security, Accessibility",
            "System Settings, Privacy & Security, Screen & System Audio Recording",
        ),
    ],
)
def test_the_settings_are_named_as_this_version_of_macos_names_them(
    library: Library, monkeypatch: pytest.MonkeyPatch, release: str, acting: str, seeing: str
) -> None:
    on(monkeypatch, release)
    desktop = MacOS()
    with pytest.raises(DesktopError) as refused:
        desktop.move(1, 2)
    assert f"Allow it in {acting}, for the program" in str(refused.value)
    with pytest.raises(DesktopError) as refused:
        desktop.capture((0, 0, 10, 10), (10, 10))
    assert f"Allow it in {seeing}, for the program" in str(refused.value)


def test_a_version_that_is_not_said_is_taken_for_one_of_the_newest(
    library: Library, monkeypatch: pytest.MonkeyPatch
) -> None:
    on(monkeypatch, "")
    with pytest.raises(DesktopError, match="Screen & System Audio Recording"):
        MacOS().capture((0, 0, 10, 10), (10, 10))
