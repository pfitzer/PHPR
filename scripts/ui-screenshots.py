#!/usr/bin/env python3
"""Compares screenshots of the running application with reference images (Windows only).

Usage: python scripts/ui-screenshots.py [--update] [path to phpr.exe]

Starts PHPR with a fixed window size on a fixed file, once per theme, captures the window content
without focusing it or sending input, and compares it with `tests-ui/reference/<theme>.png`.
`--update` writes the references instead. The pictures depend on the display scale and graphics
driver, so references are only comparable on the machine setup they were made on.

Needs Pillow (`pip install pillow`).
"""
import ctypes
import json
import os
import pathlib
import subprocess
import sys
import tempfile
import time
from ctypes import wintypes

from PIL import Image, ImageChops

ROOT = pathlib.Path(__file__).resolve().parent.parent
REFERENCES = ROOT / "tests-ui" / "reference"
SIZE = (900, 560)
# A blinking caret (about 0.01% of the pixels) stays below this share of changed pixels; a missing
# icon (about 0.1%) does not.
TOLERANCE = 0.0003
SAMPLE = """<?php

declare(strict_types=1);

final class Cart
{
    /** @var array<string, int> */
    private array $quantities = [];

    public function add(string $sku, int $quantity = 1): void
    {
        $this->quantities[$sku] = $quantity; // in pieces
    }
}
"""


def capture(exe, theme, folder):
    """The content of PHPR's window as an image."""
    user32, gdi32 = ctypes.windll.user32, ctypes.windll.gdi32
    user32.SetProcessDPIAware()
    handle = ctypes.c_void_p
    for function in (user32.GetWindowDC, gdi32.CreateCompatibleDC,
                     gdi32.CreateCompatibleBitmap, gdi32.SelectObject):
        function.restype = handle
    sample = folder / "sample.php"
    sample.write_text(SAMPLE, newline="\n")
    config = folder / theme
    config.mkdir()
    window = {"x": 40.0, "y": 40.0, "width": SIZE[0], "height": SIZE[1], "maximized": False}
    (config / "settings.json").write_text(json.dumps({"version": 1, "window": window}))
    env = dict(os.environ, PHPR_CONFIG_DIR=str(config), PHPR_LOG="warn")
    process = subprocess.Popen([exe, "--theme", theme, str(sample)], env=env)
    try:
        found = []
        callback_type = ctypes.WINFUNCTYPE(ctypes.c_bool, wintypes.HWND, wintypes.LPARAM)

        def visit(window_handle, _):
            owner = wintypes.DWORD()
            user32.GetWindowThreadProcessId(window_handle, ctypes.byref(owner))
            if owner.value == process.pid and user32.IsWindowVisible(window_handle):
                found.append(window_handle)
            return True

        for _ in range(60):
            time.sleep(0.5)
            user32.EnumWindows(callback_type(visit), 0)
            if found:
                break
        if not found:
            raise SystemExit("the PHPR window did not appear")
        time.sleep(3)
        window_handle = handle(found[0])
        rect = wintypes.RECT()
        user32.GetWindowRect(window_handle, ctypes.byref(rect))
        origin = wintypes.POINT(0, 0)
        user32.ClientToScreen(window_handle, ctypes.byref(origin))
        width, height = rect.right - rect.left, rect.bottom - rect.top
        device = handle(user32.GetWindowDC(window_handle))
        memory = handle(gdi32.CreateCompatibleDC(device))
        bitmap = handle(gdi32.CreateCompatibleBitmap(device, width, height))
        gdi32.SelectObject(memory, bitmap)
        user32.PrintWindow(window_handle, memory, 2)  # PW_RENDERFULLCONTENT

        class Header(ctypes.Structure):
            _fields_ = [("size", wintypes.DWORD), ("width", wintypes.LONG),
                        ("height", wintypes.LONG), ("planes", wintypes.WORD),
                        ("bits", wintypes.WORD), ("rest", wintypes.DWORD * 6)]

        header = Header(40, width, -height, 1, 32)
        data = ctypes.create_string_buffer(width * height * 4)
        gdi32.GetDIBits(memory, bitmap, 0, height, data, ctypes.byref(header), 0)
        image = Image.frombuffer("RGB", (width, height), data, "raw", "BGRX", 0, 1)
        # The client area only: the title bar belongs to Windows.
        left, top = origin.x - rect.left, origin.y - rect.top
        return image.crop((left, top, width - left, height - left))
    finally:
        process.kill()
        process.wait()


def difference(image, reference):
    """The share of pixels that differ noticeably."""
    if image.size != reference.size:
        return 1.0
    delta = ImageChops.difference(image, reference).convert("L")
    changed = sum(delta.histogram()[16:])
    return changed / (image.width * image.height)


def main():
    arguments = sys.argv[1:]
    update = "--update" in arguments
    paths = [a for a in arguments if a != "--update"]
    exe = paths[0] if paths else str(ROOT / "target" / "debug" / "phpr.exe")
    failed = False
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as directory:
        for theme in ("darcula", "light"):
            image = capture(exe, theme, pathlib.Path(directory))
            reference = REFERENCES / f"{theme}.png"
            if update:
                REFERENCES.mkdir(parents=True, exist_ok=True)
                image.save(reference, optimize=True)
                print(f"{theme}: reference written")
                continue
            share = difference(image, Image.open(reference).convert("RGB"))
            ok = share <= TOLERANCE
            print(f"{theme}: {share:.4%} of the pixels differ - {'ok' if ok else 'FAILED'}")
            if not ok:
                actual = ROOT / "target" / f"ui-{theme}.png"
                image.save(actual)
                print(f"  compare {actual} with {reference}")
                failed = True
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
