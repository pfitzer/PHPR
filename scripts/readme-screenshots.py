#!/usr/bin/env python3
"""Takes the screenshots of the README from the running application (Windows only).

Usage: python scripts/readme-screenshots.py [path to phpr.exe]

Makes a small sample project (a git repository with a few commits and a PHP file that has real
problems), starts PHPR on it once per picture with a fixed window size and a settings file that
shows the wanted tool windows, waits until the language server has answered, captures the window
content without focusing it or sending input (`PrintWindow`), and writes `docs/images/*.png`.

The pictures depend on the display scale and the graphics driver. The bundled language server
(`phpantom_lsp.exe`) has to be next to `phpr.exe`: `scripts/backend.sh install`.

Needs Pillow (`pip install pillow`) and git.
"""
import ctypes
import json
import pathlib
import shutil
import subprocess
import sys
import time
from ctypes import wintypes

from PIL import Image

ROOT = pathlib.Path(__file__).resolve().parent.parent
OUT = ROOT / "docs" / "images"
SIZE = (1280, 780)
# The language server needs time to index and to answer; the first answer comes after a few seconds.
SETTLE = 14
# Where the sample project is made: writable for everybody, and the path says nothing about whom.
PUBLIC = "C:/Users/Public"

FILES = {
    "src/Money.php": """<?php

declare(strict_types=1);

namespace Shop;

/** An amount in cents. */
final class Money
{
    public function __construct(public readonly int $cents)
    {
    }

    public function plus(Money $other): Money
    {
        return new Money($this->cents + $other->cents);
    }

    public function format(): string
    {
        return number_format($this->cents / 100, 2) . ' EUR';
    }
}
""",
    "src/Product.php": """<?php

declare(strict_types=1);

namespace Shop;

final class Product
{
    public function __construct(
        public readonly string $sku,
        public readonly string $name,
        public readonly Money $price,
    ) {
    }
}
""",
    "src/Cart.php": """<?php

declare(strict_types=1);

namespace Shop;

/** What a customer is about to buy. */
final class Cart
{
    /** @var array<string, int> */
    private array $quantities = [];

    /** @var array<string, Product> */
    private array $products = [];

    public function add(Product $product, int $quantity = 1): void
    {
        $this->products[$product->sku] = $product;
        $this->quantities[$product->sku] = ($this->quantities[$product->sku] ?? 0) + $quantity;
    }

    public function total(): Money
    {
        $total = new Money(0);
        foreach ($this->products as $sku => $product) {
            for ($i = 0; $i < $this->quantities[$sku]; $i++) {
                $total = $total->plus($product->price);
            }
        }

        return $total;
    }

    public function isEmpty(): bool
    {
        return $this->quantities === [];
    }
}
""",
    "public/index.php": """<?php

declare(strict_types=1);

use Shop\\Cart;
use Shop\\Money;
use Shop\\Product;

require __DIR__ . '/../vendor/autoload.php';

$cart = new Cart();
$cart->add(new Product('A-1', 'Coffee', new Money(450)), 2);
$cart->add(new Product('B-7', 'Tea', new Money(320)));

$coupon = new Coupon('WELCOME');
echo format_price($cart->total()), "\\n";
echo $cart->total()->format(), "\\n";
""",
}


def git(folder, *args):
    subprocess.run(["git", "-c", "user.name=PHPR", "-c", "user.email=phpr@example.com", *args],
                   cwd=folder, check=True, capture_output=True)


def sample_project(base):
    """A git repository with history and one file changed since the last commit."""
    folder = base / "shop"
    for name, text in FILES.items():
        path = folder / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, newline="\n")
    (folder / "composer.json").write_text(
        json.dumps({"name": "shop/shop", "autoload": {"psr-4": {"Shop\\": "src/"}}}, indent=4) + "\n",
        newline="\n")
    git(folder, "init", "-q", "-b", "main")
    git(folder, "add", "src/Money.php", "src/Product.php", "composer.json")
    git(folder, "commit", "-qm", "feat: add money and product")
    git(folder, "add", "src/Cart.php")
    git(folder, "commit", "-qm", "feat: add the cart")
    git(folder, "add", "public/index.php")
    git(folder, "commit", "-qm", "feat: add the entry script")
    # A change since the last commit, so that the Project view shows a status color.
    cart = folder / "src" / "Cart.php"
    cart.write_text(cart.read_text().replace("What a customer is about to buy.",
                                             "What a customer is about to buy, with its quantities."),
                    newline="\n")
    return folder


def settings_for(folder, open_file, problems, theme):
    """The settings file: the window, the tool windows, the open file and the run configuration."""
    root = str(folder)
    key = root.replace("\\", "/").lower()
    layout = {"Project": {"visible": True, "size": 240.0}}
    layout["Problems"] = {"visible": problems, "size": 190.0}
    layout["Terminal"] = {"visible": False, "size": None}
    tab = {"path": str(folder / open_file), "pinned": False, "line": 0, "column": 0, "scroll": 0.0}
    window = {"x": 40.0, "y": 40.0, "width": SIZE[0], "height": SIZE[1], "maximized": False}
    return {
        "version": 1,
        "window": window,
        "layout": {"tool_windows": layout, "status_bar": True},
        "trusted_projects": [str(folder.parent)],
        # The Project view opens the folders down to the file in the editor.
        "project_view": {"always_select_opened_file": True},
        "editors": {key: {"groups": [{"tabs": [tab], "active": 0}],
                          "layout": {"kind": "group", "index": 0}, "active_group": 0}},
        "run_configurations": {root: {
            "configurations": [{"name": "index.php", "script": "public/index.php"}],
            "selected": "index.php"}},
    }


def capture(exe, theme, settings, folder, config):
    """The content of PHPR's window as an image."""
    user32, gdi32 = ctypes.windll.user32, ctypes.windll.gdi32
    user32.SetProcessDPIAware()
    handle = ctypes.c_void_p
    for function in (user32.GetWindowDC, gdi32.CreateCompatibleDC,
                     gdi32.CreateCompatibleBitmap, gdi32.SelectObject):
        function.restype = handle
    config.mkdir(parents=True)
    (config / "settings.json").write_text(json.dumps(settings))
    env = dict(__import__("os").environ, PHPR_CONFIG_DIR=str(config), PHPR_LOG="warn")
    process = subprocess.Popen([exe, "--theme", theme, str(folder)], env=env)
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
        time.sleep(SETTLE)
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


def main():
    exe = sys.argv[1] if len(sys.argv) > 1 else str(ROOT / "target" / "debug" / "phpr.exe")
    if not pathlib.Path(exe).is_file():
        raise SystemExit(f"{exe} does not exist: cargo build -p phpr-app")
    OUT.mkdir(parents=True, exist_ok=True)
    # A short path without the name of the user: the Project view shows it.
    work = pathlib.Path(PUBLIC) / "phpr-demo"
    shutil.rmtree(work, ignore_errors=True)
    work.mkdir(parents=True)
    try:
        folder = sample_project(work)
        shots = [
            ("editor-darcula", "darcula", "src/Cart.php", False),
            ("editor-light", "light", "src/Cart.php", False),
            ("problems-darcula", "darcula", "public/index.php", True),
        ]
        for name, theme, open_file, problems in shots:
            settings = settings_for(folder, open_file, problems, theme)
            image = capture(exe, theme, settings, folder, work / f"config-{name}")
            image.save(OUT / f"{name}.png", optimize=True)
            print(OUT / f"{name}.png", image.size)
    finally:
        shutil.rmtree(work, ignore_errors=True)


if __name__ == "__main__":
    main()
