"""Capture stays in memory. Moving the pointer requires an explicit opt-in."""

import os
import struct
import sys

import pytest

from clavilux.computer.desktop import screen_pixel


@pytest.mark.parametrize(
    ("real", "expected"),
    [((800, 600), (200, 100)), ((1200, 900), (300, 150)), ((1600, 1200), (401, 201))],
)
def test_screen_pixel_at_display_scale(real: tuple[int, int], expected: tuple[int, int]) -> None:
    assert screen_pixel((200, 100), real, (800, 600)) == expected
    assert screen_pixel((799, 599), real, (800, 600)) == (real[0] - 1, real[1] - 1)


def test_windows_display() -> None:
    if sys.platform != "win32" or os.getenv("CLAVILUX_TEST_DISPLAY") != "1":
        pytest.skip("Set CLAVILUX_TEST_DISPLAY=1 on a dedicated interactive Windows desktop")
    import ctypes

    from clavilux.computer.windows import Windows

    user = ctypes.WinDLL("user32", use_last_error=True)
    user.OpenInputDesktop.restype = ctypes.c_void_p
    handle = user.OpenInputDesktop(0, False, 0x0100)
    if not handle:
        pytest.skip("No interactive input desktop available to the Windows runner")
    user.CloseDesktop(ctypes.c_void_p(handle))
    desktop = Windows()
    try:
        width, height = desktop.size()
        assert width > 0
        assert height > 0
        picture = desktop.capture((0, 0, width, height), (width, height))
        assert picture[:8] == b"\x89PNG\r\n\x1a\n"
        assert struct.unpack(">II", picture[16:24]) == (width, height)
        before = desktop.pointer()
        try:
            middle = (width // 2, height // 2)
            desktop.move(*middle)
            assert desktop.pointer() == middle
        finally:
            desktop.move(*before)
    finally:
        desktop.close()
