#!/usr/bin/env python3
"""Takes the screenshots of the website (`site/images/`) from the running application.

Usage: python3 scripts/site-screenshots.py [--binary-dir target/debug] [name ...]

Needs Docker. Every picture is taken in a container of its own (`scripts/site-screenshots/`): a
virtual X server with software rendering, a sample project in `/home/demo/shop`, and no network.
Nothing of the machine it runs on can get into a picture, and the desktop is not touched. PHPR is
started with a settings file that opens the wanted files, driven with keys and clicks (xdotool),
and captured. Without names all pictures are taken.

The binary directory has to hold `phpr` (`cargo build -p phpr-app`) and the language server
(`scripts/backend.sh install`).
"""
import concurrent.futures
import json
import os
import pathlib
import shutil
import subprocess
import sys
import time

ROOT = pathlib.Path(__file__).resolve().parent.parent
OUT = ROOT / "site" / "images"
IMAGE = "phpr-screenshots"
SIZE = (1280, 780)
# The language server needs time to index before it answers.
SETTLE = 9
HOME = pathlib.Path("/home/demo")
PROJECT = HOME / "shop"

CART = """<?php

declare(strict_types=1);

namespace Shop;

/** What a customer is about to buy. */
final class Cart
{
    /** @var array<string, int> */
    private array $quantities = [];

    /** @var array<string, Product> */
    private array $products = [];

    /** Puts a product into the cart; adding it again raises the quantity. */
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
"""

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
    "src/Cart.php": CART,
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
    "bin/report.php": """<?php

declare(strict_types=1);

use Shop\\Cart;
use Shop\\Money;
use Shop\\Product;

require __DIR__ . '/../vendor/autoload.php';

$cart = new Cart();
$coffee = new Product('A-1', 'Coffee', new Money(450));
$cart->add($coffee, 2);
$cart->add(new Product('B-7', 'Tea', new Money(320)));

$total = $cart->total();
echo "Cart total: ", $total->format(), "\\n";
echo "See ", __FILE__, ":17\\n";
""",
    "tests/CartTest.php": """<?php

declare(strict_types=1);

use PHPUnit\\Framework\\TestCase;
use Shop\\Cart;
use Shop\\Money;
use Shop\\Product;

final class CartTest extends TestCase
{
    public function testStartsEmpty(): void
    {
        self::assertTrue((new Cart())->isEmpty());
    }

    public function testAddsTheQuantities(): void
    {
        $cart = new Cart();
        $cart->add(new Product('A-1', 'Coffee', new Money(450)), 2);

        self::assertSame(900, $cart->total()->cents);
    }

    public function testFormatsTheTotal(): void
    {
        self::assertSame('4.50 USD', (new Money(450))->format());
    }
}
""",
    "phpunit.xml": """<?xml version="1.0"?>
<phpunit bootstrap="vendor/autoload.php" colors="false">
    <testsuites>
        <testsuite name="shop"><directory>tests</directory></testsuite>
    </testsuites>
</phpunit>
""",
    "templates/cart.html.twig": """{% extends 'base.html.twig' %}

{% block body %}
    <h1 class="title">Your cart</h1>
    <ul>
        {% for line in cart.lines %}
            <li data-sku="{{ line.sku }}">{{ line.name|title }} &times; {{ line.quantity }}</li>
        {% else %}
            <li class="empty">Nothing here yet.</li>
        {% endfor %}
    </ul>
{% endblock %}
""",
    "assets/cart.js": """const format = (cents) => `${(cents / 100).toFixed(2)} EUR`;

export function render(cart, target) {
    target.innerHTML = `
        <ul class="cart">
            ${cart.lines.map((line) => `<li>${line.name}: ${format(line.cents)}</li>`).join('')}
        </ul>`;
}
""",
    "assets/cart.scss": """$accent: #3574f0;

.cart {
    margin: 0 auto;
    max-width: 40rem;

    li {
        border-bottom: 1px solid lighten($accent, 30%);
        padding: 0.5rem 0;

        &:hover { color: $accent; }
    }
}
""",
    "composer.json": json.dumps(
        {"name": "shop/shop", "description": "The sample project of the screenshots",
         "autoload": {"psr-4": {"Shop\\": "src/"}},
         "require-dev": {"phpunit/phpunit": "*", "phpstan/phpstan": "*",
                         "squizlabs/php_codesniffer": "*"}}, indent=4) + "\n",
    ".gitignore": "vendor/\ndata/\n.phpunit.result.cache\n",
}


def run(*command, **kwargs):
    subprocess.run(command, check=True, capture_output=True, **kwargs)


def git(*args, author="Ada", check=True):
    subprocess.run(["git", "-c", f"user.name={author}", "-c",
                    f"user.email={author.lower()}@example.com", *args],
                   cwd=PROJECT, check=check, capture_output=True)


def write(name, text):
    path = PROJECT / name
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text)


def sample_project(state):
    """A git repository with branches, history and uncommitted changes."""
    for name, text in FILES.items():
        write(name, text)
    run("cp", "-r", "/opt/demo-tools/vendor", str(PROJECT / "vendor"))
    run("composer", "dump-autoload", "--quiet", cwd=PROJECT)
    (PROJECT / "data").mkdir()
    run("sqlite3", str(PROJECT / "data" / "shop.sqlite"),
        "create table product (sku text primary key, name text, cents integer);")
    run("magick", "-size", "480x320", "gradient:#3574f0-#62b543", "-fill", "white", "-gravity",
        "center", "-font", "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        "-pointsize", "48", "-annotate", "0", "Shop", str(PROJECT / "public" / "logo.png"))

    git("init", "-q", "-b", "main")
    git("add", "src/Money.php", "src/Product.php", "composer.json", ".gitignore")
    git("commit", "-qm", "feat: add money and product")
    git("add", "src/Cart.php", author="Grace")
    git("commit", "-qm", "feat: add the cart", author="Grace")
    git("switch", "-qc", "feature/templates")
    git("add", "templates", "assets", "public/logo.png")
    git("commit", "-qm", "feat: add the cart page")
    git("switch", "-q", "main")
    git("add", "tests", "phpunit.xml", author="Grace")
    git("commit", "-qm", "test: cover the cart", author="Grace")
    git("merge", "--no-ff", "-qm", "Merge branch 'feature/templates'", "feature/templates")
    git("add", "public/index.php", "bin")
    git("commit", "-qm", "feat: add the entry scripts")
    git("tag", "v0.1.0")
    git("branch", "fix/rounding", "HEAD~2")

    if state == "worktree":
        git("worktree", "add", "-q", str(HOME / "shop-rounding"), "fix/rounding")
    if state == "conflict":
        money = FILES["src/Money.php"]
        git("switch", "-qc", "feature/dollar")
        write("src/Money.php", money.replace("' EUR'", "' USD'"))
        git("commit", "-qam", "feat: show dollars", author="Grace")
        git("switch", "-q", "main")
        write("src/Money.php", money.replace("' EUR'", "' €'"))
        git("commit", "-qam", "feat: show the euro sign")
        git("merge", "feature/dollar", check=False)
        return
    # Changes since the last commit, so that there is something to commit and to see.
    write("src/Cart.php", CART.replace("What a customer is about to buy.",
                                       "What a customer is about to buy, with its quantities.")
          .replace("return $this->quantities === [];", "return count($this->quantities) === 0;"))
    write("src/Coupon.php", "<?php\n\nnamespace Shop;\n\nfinal class Coupon\n{\n}\n")


def tab(name, line=0, column=0):
    return {"path": str(PROJECT / name), "pinned": False, "line": line, "column": column,
            "scroll": 0.0}


def settings(shot):
    key = str(PROJECT)
    tools = {"Project": {"visible": True, "size": 230.0}}
    for name in ("Problems", "Terminal", "Run", "Debug", "Commit", "Git", "Database"):
        tools.setdefault(name, {"visible": False, "size": None})
    tabs = [tab(*entry) for entry in shot.get("tabs", [("src/Cart.php", 17, 4)])]
    groups = [{"tabs": tabs, "active": len(tabs) - 1}]
    layout = {"kind": "group", "index": 0}
    configurations = [
        {"name": "report.php", "script": "bin/report.php"},
        {"name": "All tests", "kind": "phpunit"},
    ]
    result = {
        "version": 1,
        "window": {"x": 0.0, "y": 0.0, "width": SIZE[0], "height": SIZE[1], "maximized": False},
        "layout": {"tool_windows": tools, "status_bar": True},
        "trusted_projects": [str(HOME)],
        "project_view": {"always_select_opened_file": True},
        "editors": {key: {"groups": groups, "layout": layout, "active_group": 0}},
        "run_configurations": {key: {"configurations": configurations, "selected": "report.php"}},
        "data_sources": {key: [{"id": "shop", "name": "shop.sqlite", "kind": "sqlite", "host": "",
                                "port": 0, "user": "",
                                "database": str(PROJECT / "data" / "shop.sqlite")}]},
        "recent_projects": [{"path": str(HOME / name), "last_opened": 1_790_000_000 - index}
                            for index, name in enumerate(("shop", "blog", "intranet"))],
    }
    result.update(shot.get("settings", {}))
    return result


def xdotool(*args):
    run("xdotool", *[str(arg) for arg in args])


def perform(step):
    kind, *args = step
    if kind == "key":
        for chord in args:
            xdotool("key", chord)
            time.sleep(0.4)
    elif kind == "type":
        xdotool("type", "--delay", 60, args[0])
    elif kind == "action":  # Find Action, the way to everything without a shortcut.
        xdotool("key", "ctrl+shift+a")
        time.sleep(0.8)
        xdotool("type", "--delay", 40, args[0])
        time.sleep(0.8)
        xdotool("key", "Return")
    elif kind in ("click", "right", "double", "move"):
        xdotool("mousemove", *args[:2])
        time.sleep(0.2)
        if kind == "click":
            xdotool("click", 1)
        elif kind == "right":
            xdotool("click", 3)
        elif kind == "double":
            xdotool("click", "--repeat", 2, "--delay", 80, 1)
    elif kind == "sleep":
        time.sleep(args[0])
    else:
        raise SystemExit(f"unknown step {kind}")
    time.sleep(0.6)


# Lines and columns of the tabs count from 0.
SHOTS = {
    # Window and projects
    "editor-darcula": {},
    "editor-light": {"theme": "light"},
    "welcome": {"open": False, "settings": {"project_closed": True}},
    "new-project": {"steps": [("click", 680, 19), ("click", 378, 268), ("sleep", 2)]},
    "settings": {"steps": [("key", "ctrl+alt+s"), ("sleep", 1)]},
    "project-popup": {"steps": [("click", 680, 19)]},
    "clone-repository": {"steps": [("click", 680, 19), ("click", 378, 292), ("sleep", 2)]},
    # Project view
    "project-view": {"steps": [("right", 100, 143)]},
    # Editor
    "split": {"steps": [("action", "Split Right"), ("sleep", 1)],
              "tabs": [("src/Money.php",), ("src/Cart.php", 17, 4)]},
    "multiple-carets": {"tabs": [("src/Cart.php", 24, 10)],
                        "steps": [("key", "alt+j", "alt+j", "alt+j")]},
    "folding": {"steps": [("action", "Collapse All"), ("sleep", 1)]},
    "image-viewer": {"tabs": [("public/logo.png",)]},
    "twig": {"tabs": [("templates/cart.html.twig",)]},
    "javascript": {"tabs": [("assets/cart.js",)]},
    "scss": {"tabs": [("assets/cart.scss",)]},
    "paste-history": {"tabs": [("src/Cart.php", 16, 4)],
                      "steps": [("key", "ctrl+c", "Down", "Down", "Down", "ctrl+c", "ctrl+shift+v"),
                                ("sleep", 2)]},
    # Search and navigation
    "search-everywhere": {"tabs": [("src/Money.php",), ("src/Product.php",), ("src/Cart.php", 17, 4)],
                          "steps": [("key", "ctrl+n"), ("click", 348, 115), ("type", "cart"), ("sleep", 3)]},
    "find-action": {"steps": [("key", "ctrl+shift+a"), ("type", "split"), ("sleep", 1)]},
    "find-in-file": {"steps": [("key", "ctrl+r"), ("type", "quantities"), ("sleep", 1)]},
    "find-in-files": {"steps": [("key", "ctrl+shift+f"), ("type", "total"), ("key", "Return"), ("sleep", 3)]},
    "go-to-class": {"tabs": [("src/Money.php",), ("src/Product.php",), ("src/Cart.php", 17, 4)],
                    "steps": [("key", "ctrl+n"), ("type", "Cart"), ("sleep", 4)]},
    "recent-locations": {"tabs": [("src/Money.php", 13, 8), ("src/Cart.php", 16, 4)],
                         "steps": [("key", "ctrl+g"), ("type", "26"), ("key", "Return"),
                                   ("key", "ctrl+g"), ("type", "8"), ("key", "Return"),
                                   ("key", "ctrl+shift+e"), ("sleep", 2)]},
    # PHP intelligence
    "completion": {"tabs": [("src/Cart.php", 29, 33)],
                   "steps": [("key", "End", "Return"), ("type", "$total->"), ("sleep", 2),
                             ("key", "ctrl+space"), ("sleep", 3)]},
    "find-usages": {"tabs": [("src/Money.php", 13, 22)],
                    "steps": [("key", "alt+F7"), ("sleep", 4)]},
    "rename": {"tabs": [("src/Cart.php", 22, 22)],
               "steps": [("action", "Rename"), ("sleep", 4)]},
    "quick-documentation": {"tabs": [("bin/report.php", 12, 8)],
                            "steps": [("action", "Quick Documentation"), ("sleep", 5)]},
    "parameter-info": {"tabs": [("bin/report.php", 13, 11)],
                       "steps": [("key", "ctrl+p"), ("sleep", 2)]},
    "problems": {"tabs": [("public/index.php",)], "steps": [("key", "alt+6"), ("sleep", 2)]},
    # Run, debug, tests, tools
    "run": {"tabs": [("bin/report.php",)],
            "steps": [("key", "shift+F10"), ("sleep", 1), ("key", "Return"), ("sleep", 4)]},
    "run-configurations": {"steps": [("action", "Edit Configurations"), ("sleep", 1)]},
    "debugger": {"tabs": [("bin/report.php", 16, 0)],
                 "settings": {"breakpoints": [{"path": str(PROJECT / "bin/report.php"),
                                               "line": 15}]},
                 "steps": [("key", "shift+F9"), ("sleep", 1), ("key", "Return"), ("sleep", 7)]},
    "tests": {"tabs": [("tests/CartTest.php",)],
              "steps": [("action", "Run All Tests"), ("sleep", 6)]},
    "composer": {"tabs": [("composer.json",)],
                 "steps": [("action", "Validate"), ("sleep", 5)]},
    "quality-tools": {"steps": [("key", "ctrl+alt+s"), ("sleep", 1), ("click", 300, 344), ("sleep", 1)]},
    "interpreters": {"steps": [("key", "ctrl+alt+s"), ("sleep", 1), ("click", 272, 256), ("sleep", 2)]},
    "cli-interpreters": {"steps": [("key", "ctrl+alt+s"), ("sleep", 1), ("click", 272, 256),
                                   ("sleep", 1), ("click", 627, 176), ("sleep", 2)]},
    # Git
    "worktrees": {"state": "worktree", "steps": [("key", "alt+9"), ("sleep", 1), ("click", 222, 528), ("sleep", 3)]},
    "commit": {"steps": [("key", "alt+0"), ("sleep", 3), ("double", 120, 126), ("sleep", 3)]},
    "git-log": {"steps": [("key", "alt+9"), ("sleep", 1), ("click", 102, 528), ("sleep", 3)]},
    "branches": {"steps": [("action", "Branches"), ("sleep", 2)]},
    "blame": {"steps": [("action", "Annotate with Git Blame"), ("sleep", 3)]},
    "merge-conflict": {"state": "conflict", "tabs": [("src/Money.php",)],
                       "steps": [("key", "alt+0"), ("sleep", 3), ("double", 128, 119), ("sleep", 3)]},
    # Database and terminal
    "database": {"steps": [("click", 1261, 693), ("sleep", 2)]},
    "terminal": {"steps": [("key", "alt+F12"), ("sleep", 2),
                           ("type", "git log --oneline --graph -6"), ("key", "Return"), ("sleep", 1),
                           ("type", "php bin/report.php"), ("key", "Return"), ("sleep", 2)]},
}


def inside(name):
    """Runs in the container: takes one picture and writes it to /out."""
    shot = SHOTS[name]
    PROJECT.mkdir(parents=True)
    for other in ("blog", "intranet"):
        (HOME / other).mkdir()
    sample_project(shot.get("state"))
    (HOME / ".bashrc").write_text("PS1='\\w$ '\n")
    config = pathlib.Path("/tmp/config")
    config.mkdir()
    (config / "settings.json").write_text(json.dumps(settings(shot)))
    env = dict(os.environ, DISPLAY=":99", HOME=str(HOME), SHELL="/bin/bash",
               LANG="C.UTF-8", PHPR_CONFIG_DIR=str(config), PHPR_LOG="warn")
    os.environ.update(env)
    server = subprocess.Popen(["Xvfb", ":99", "-screen", "0", f"{SIZE[0]}x{SIZE[1]}x24"],
                              stderr=subprocess.DEVNULL)
    time.sleep(1)
    command = ["/phpr/phpr", "--theme", shot.get("theme", "darcula")]
    if shot.get("open", True):
        command.append(str(PROJECT))
    application = subprocess.Popen(command, env=env, cwd=HOME)
    try:
        time.sleep(SETTLE)
        if application.poll() is not None:
            raise SystemExit("PHPR stopped")
        # Without a window manager the keys go to the window under the pointer. It rests on the
        # status bar: over the code it would open and close the popups of hovering.
        perform(("move", SIZE[0] // 2, SIZE[1] - 12))
        for step in shot.get("steps", []):
            perform(step)
        time.sleep(1)
        run("import", "-window", "root", "-strip", f"/out/{name}.png")
    finally:
        application.kill()
        server.kill()


def take(name, binaries):
    result = subprocess.run(
        ["docker", "run", "--rm", "--network", "none", "--user", f"{os.getuid()}:{os.getgid()}",
         "--tmpfs", f"{HOME}:exec,mode=1777",
         "-v", f"{binaries}:/phpr:ro", "-v", f"{OUT}:/out",
         "-v", f"{ROOT / 'scripts'}:/scripts:ro",
         IMAGE, "python3", "-I", "/scripts/site-screenshots.py", "--inside", name],
        capture_output=True, text=True, timeout=300)
    ok = result.returncode == 0
    print(f"{name}: {'ok' if ok else 'FAILED'}", flush=True)
    if not ok:
        print(result.stdout[-2000:], result.stderr[-2000:], sep="\n")
    return ok


def main():
    arguments = sys.argv[1:]
    if arguments[:1] == ["--inside"]:
        inside(arguments[1])
        return
    binaries = ROOT / "target" / "debug"
    if arguments[:1] == ["--binary-dir"]:
        binaries = pathlib.Path(arguments[1]).resolve()
        arguments = arguments[2:]
    for program in ("phpr", "phpantom_lsp"):
        if not (binaries / program).is_file():
            raise SystemExit(f"{binaries / program} does not exist, see --help in the docstring")
    if shutil.which("docker") is None:
        raise SystemExit("Docker is needed")
    unknown = [name for name in arguments if name not in SHOTS]
    if unknown:
        raise SystemExit(f"unknown pictures: {', '.join(unknown)}")
    subprocess.run(["docker", "build", "-q", "-t", IMAGE, str(ROOT / "scripts" / "site-screenshots")],
                   check=True)
    OUT.mkdir(parents=True, exist_ok=True)
    with concurrent.futures.ThreadPoolExecutor(max_workers=4) as pool:
        results = list(pool.map(lambda name: take(name, binaries), arguments or SHOTS))
    sys.exit(0 if all(results) else 1)


if __name__ == "__main__":
    main()
