#!/usr/bin/env python3
"""Builds the website (GitHub Pages) from `scripts/build-site.py` and `site/` into `target/site`.

Usage: python3 scripts/build-site.py [output folder]

The text of the pages is in this file, the style and the screenshots are in `site/`. The build
fails if a page names a picture that does not exist, if a picture is on no page, or if a link
between the pages is broken, so that the site and `scripts/site-screenshots.py` stay together.
"""
import html
import pathlib
import re
import shutil
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
SOURCE = ROOT / "site"
REPOSITORY = "https://github.com/pfitzer/PHPR"


def docs(name, text="Details"):
    return f'<a href="{REPOSITORY}/blob/main/docs/{name}">{text}</a>'


def issue(number, text):
    return f'<a href="{REPOSITORY}/issues/{number}">{text}</a>'


# Each page: file name, title in the navigation, introduction, features.
# Each feature: picture (without `.png`), heading, text (HTML; also the caption), alternative text.
PAGES = [
    ("project", "Window and projects", "The IDE window, projects and their settings.", [
        ("welcome", "Welcome screen",
         "Recent projects, <code>New Project</code>, <code>Open</code> and "
         "<code>Clone Repository</code>. " + docs("parity/welcome-screen.md"),
         "The Welcome screen with three recent projects"),
        ("project-popup", "Project widget", "Switch between recent projects from the header.",
         "The project popup under the header"),
        ("new-project", "New Project",
         "On this system, in a running WSL distribution, or with a Docker container that runs the "
         "tools of the project. " + docs("parity/new-project.md"),
         "The New Project dialog"),
        ("clone-repository", "Clone Repository", "Clone with the Git of the system.",
         "The Clone Repository dialog"),
        ("project-view", "Project view",
         "Follows changes on disk, shows the status colors of Git, and offers the file operations "
         "of PhpStorm. " + docs("parity/project-view.md"),
         "The context menu of a folder in the Project view"),
        ("settings", "Settings", "<code>Ctrl+Alt+S</code>. " + docs("parity/settings.md"),
         "The Settings dialog"),
    ]),
    ("editor", "Editor", "Editing PHP and the languages around it.", [
        ("editor-darcula", "Darcula", "Editor tabs, change markers and Git status colors.",
         "A PHP class in the editor with the Darcula theme"),
        ("editor-light", "IntelliJ Light", "The light theme.",
         "The same class with the IntelliJ Light theme"),
        ("split", "Editor groups",
         "<code>Split Right</code> and <code>Split Down</code>, restored with the project. "
         + docs("parity/editor-tabs.md"), "Two editor groups side by side"),
        ("multiple-carets", "Multiple carets",
         "<code>Alt+J</code> selects the next occurrence. " + docs("parity/multiple-carets.md"),
         "Three selections of the same variable"),
        ("paste-history", "Paste history",
         "<code>Ctrl+Shift+V</code>. " + docs("parity/clipboard.md"),
         "The popup with earlier clipboard entries"),
        ("folding", "Code folding", docs("parity/folding.md"), "A class folded to its braces"),
        ("image-viewer", "Image viewer",
         "PNG, JPG, GIF, BMP, WebP, ICO and SVG with zoom. " + docs("parity/image-viewer.md"),
         "A picture in the image viewer"),
        ("twig", "Twig", "Highlighting for Twig templates.", "A highlighted Twig template"),
        ("javascript", "JavaScript", "Also HTML inside template literals. "
         + docs("parity/web-highlighting.md"), "Highlighted JavaScript with HTML in a string"),
        ("scss", "Stylesheets", "CSS, SCSS and Less.", "A highlighted SCSS file"),
    ]),
    ("navigation", "Search and navigation", "Find your way through a project.", [
        ("search-everywhere", "Search Everywhere",
         "Double <code>Shift</code>. " + docs("parity/search-everywhere.md"),
         "Search Everywhere with files, classes and actions"),
        ("find-action", "Find Action", "<code>Ctrl+Shift+A</code>.",
         "Find Action listing the split actions"),
        ("find-in-file", "Find and replace",
         "<code>Ctrl+F</code>, <code>Ctrl+R</code>. " + docs("parity/find-in-file.md"),
         "The find and replace bar above the editor"),
        ("find-in-files", "Find in Files",
         "<code>Ctrl+Shift+F</code>. " + docs("parity/find-in-files.md"),
         "The Find window with matches in several files"),
        ("go-to-class", "Go to Class",
         "<code>Ctrl+N</code>. " + docs("parity/go-to-class.md"), "Go to Class with one result"),
        ("recent-locations", "Recent Locations",
         "<code>Ctrl+Shift+E</code>. " + docs("parity/navigation.md"),
         "The Recent Locations popup"),
    ]),
    ("intelligence", "PHP intelligence", "Backed by the bundled PHP language server.", [
        ("completion", "Completion", "With <code>use</code> imports, <code>Ctrl+Space</code>.",
         "Completion of the members of an object"),
        ("parameter-info", "Parameter Info", "<code>Ctrl+P</code>.",
         "The parameters of a method above the call"),
        ("quick-documentation", "Quick Documentation",
         "<code>Ctrl+Q</code> or hover. " + docs("parity/quick-documentation.md"),
         "The documentation of a method below the caret"),
        ("find-usages", "Find Usages", "<code>Alt+F7</code>. " + docs("parity/find-usages.md"),
         "The Find window with the usage of a method"),
        ("rename", "Rename", "<code>Shift+F6</code>, across all files. " + docs("parity/rename.md"),
         "The Rename dialog"),
        ("problems", "Problems",
         "Underlines, the error stripe and <code>F2</code>. " + docs("parity/problems.md"),
         "The Problems window with an unknown class and function"),
    ]),
    ("run", "Run, debug and tools", "Run scripts and tests, debug them, check them.", [
        ("run", "Run", "<code>Shift+F10</code>, output with clickable paths. "
         + docs("parity/run.md"), "The Run window with the output of a script"),
        ("run-configurations", "Run configurations", "PHP Script, PHPUnit and Pest.",
         "The Run/Debug Configurations dialog"),
        ("debugger", "Xdebug", "Breakpoints, stepping, call stack, variables and watches. "
         + docs("parity/debugging.md"), "The debugger stopped at a breakpoint"),
        ("tests", "PHPUnit and Pest", "A results tree with the difference of a failed comparison. "
         + docs("parity/tests.md"), "Test results with two passed tests and a failed one"),
        ("composer", "Composer", "<code>Tools | Composer</code>. " + docs("parity/composer.md"),
         "The output of composer validate in the Run window"),
        ("interpreters", "PHP interpreter", "Per project: local, Docker Compose or a container.",
         "The PHP page of the settings"),
        ("cli-interpreters", "CLI Interpreters",
         "Named interpreters, local or remote. Projects in Docker run their tools in the "
         "container.", "The CLI Interpreters dialog"),
        ("quality-tools", "Quality tools",
         "PHPStan, PHP_CodeSniffer and PHP CS Fixer. " + docs("parity/quality-tools.md"),
         "The PHPStan page of the settings"),
    ]),
    ("git", "Version control", "Git, with the Git of the system the code is on.", [
        ("commit", "Commit", "Commit files or single blocks, with the diff next to it. "
         + docs("parity/git.md"), "The Commit window with a side-by-side diff"),
        ("git-log", "Log", "Commit graph, branches, tags and filters.",
         "The Git Log with a commit graph"),
        ("branches", "Branches", "Recent, local and remote branches and favorites.",
         "The branch popup"),
        ("blame", "Annotate", "<code>Annotate with Git Blame</code>.",
         "Authors and dates next to the lines"),
        ("merge-conflict", "Merge conflicts", "A three-column resolver.",
         "The merge dialog with both sides and the result"),
        ("worktrees", "Worktrees", "Add, open, lock and delete linked worktrees. A "
         "<code>Stash</code> tab is next to it.", "The Worktrees tab of the Git window"),
    ]),
    ("database", "Database and terminal", "Data sources and shells.", [
        ("database", "Data sources",
         "MariaDB, MySQL and SQLite; passwords go to the system keychain. The schema tree, a table "
         "editor with paging, sorting, a filter and editing in one transaction, and the SQL "
         "console (<code>Ctrl+Shift+F10</code>) with results, manual transactions and history. "
         "<code>+ | From Project and Docker</code> offers the databases of <code>.env</code>, the "
         "Compose file and running containers, also for projects in WSL. Show and copy the DDL; "
         "create, rename, drop and truncate tables, columns and indexes; import and export table "
         "data (CSV, TSV, JSON, SQL); copy tables; compare two schemas; show the tables of a "
         "schema as a diagram; dump and restore with <code>mysqldump</code> and "
         "<code>sqlite3</code>. " + docs("parity/database.md"),
         "The Database window with an SQLite data source"),
        ("terminal", "Terminal",
         "<code>Alt+F12</code>: several tabs, clickable URLs and file paths. "
         + docs("parity/terminal.md"), "The Terminal with the Git log and a PHP script"),
    ]),
]

HOME = f"""
<p class="lead">PHPR is an open source re-implementation of the PhpStorm IDE in Rust: the same
look and feel, the same default keymap and the same features, on a native, fast code base.</p>
<p class="notice"><strong>Alpha, unsigned.</strong> PHPR can browse, edit, run and debug PHP
projects, but large parts of an IDE are still missing (see <a href="#missing">Not there yet</a>).
Do not use it for work you cannot lose: it saves files, so keep backups and version control.</p>
<figure><a href="images/editor-darcula.png"><img src="images/editor-darcula.png" width="1280"
height="780" alt="PHPR with the Project view and a PHP class"></a></figure>

<h2>Features</h2>
<ul class="areas">{{areas}}</ul>

<h2 id="get">Get PHPR</h2>
<p>The <a href="{REPOSITORY}/releases">releases</a> have builds for <strong>Windows 10/11
x64</strong> (installer and ZIP) and <strong>Linux x86_64</strong> (<code>.deb</code>, <code>.rpm</code>, AppImage and archive).
Windows is the platform PHPR is developed and tested on; Linux is less tested. macOS is not
supported yet. See <a href="{REPOSITORY}#get-phpr">how to install</a>.</p>
<h3>Build from source</h3>
<pre><code>git clone {REPOSITORY}.git
cd PHPR
scripts/backend.sh install   # once: builds the language server
cargo run</code></pre>
<p>Requirements and system libraries are in the
<a href="{REPOSITORY}#build-from-source">README</a>.</p>

<h2 id="wsl">WSL</h2>
<p>Projects opened through <code>\\\\wsl.localhost\\...</code> on Windows use the shell, Git, PHP,
language servers and file watching of their distribution. The screenshots here are taken on
Linux, so there is none of this.</p>

<h2 id="missing">Not there yet</h2>
<ul>
<li>{issue(349, "Quick fixes, intentions and Extract refactorings")},
{issue(350, "the File Structure popup and the Structure window")},
{issue(351, "Go to Implementation and the hierarchies")}. Rename is the only refactoring, and the
Problems window does not have the inspections of PhpStorm.</li>
<li>{issue(336, "Drop-downs for the Log filters")},
{issue(337, "several branches in the Log tree")}, single lines in a partial commit,
<code>Unstash Changes</code>.</li>
<li>{issue(325, "Unsplit")}, resizing editor groups and
{issue(326, "dragging tabs between them")}.</li>
<li>The table editor is not an editor tab yet and opens one table at a time; the Database tool
window supports MariaDB, MySQL and SQLite only.</li>
<li>A {issue(266, "signed Windows installer")}; macOS.</li>
<li>The <code>Structure</code> and <code>Notifications</code> tool windows are still empty.</li>
</ul>
"""

LAYOUT = """<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta name="description" content="{description}">
<title>{title}</title>
<link rel="stylesheet" href="style.css">
</head>
<body>
<header><a class="brand" href="index.html">PHPR</a><nav>{navigation}
<a href="{repository}">GitHub</a></nav></header>
<main>
<h1>{heading}</h1>
{body}
</main>
<footer><p>PHPR is not affiliated with, endorsed by or sponsored by JetBrains s.r.o. "PhpStorm" and
"JetBrains" are trademarks of JetBrains s.r.o. PHPR is licensed under the
<a href="{repository}/blob/main/LICENSE">Apache License 2.0</a>.</p></footer>
</body>
</html>
"""


def page(current, heading, description, body):
    links = []
    for name, title, _, _ in PAGES:
        mark = ' aria-current="page"' if name == current else ""
        links.append(f'<a href="{name}.html"{mark}>{title}</a>')
    title = "PHPR, a PHP IDE in Rust" if current == "index" else f"{heading} - PHPR"
    return LAYOUT.format(description=html.escape(description), title=title, heading=heading,
                         navigation="\n".join(links), body=body, repository=REPOSITORY)


def figure(picture, heading, text, alternative):
    source = f"images/{picture}.png"
    return (f'<section id="{picture}">\n<h2>{heading}</h2>\n<p>{text}</p>\n'
            f'<figure><a href="{source}"><img src="{source}" width="1280" height="780" '
            f'loading="lazy" alt="{html.escape(alternative)}"></a></figure>\n</section>')


def render():
    """The pages by file name."""
    areas = "\n".join(f'<li><a href="{name}.html"><strong>{title}</strong><span>{intro}</span></a>'
                      "</li>" for name, title, intro, _ in PAGES)
    pages = {"index.html": page("index", "PHPR", "A PHP IDE in Rust that works like PhpStorm.",
                                HOME.replace("{areas}", areas))}
    for name, title, intro, features in PAGES:
        body = f'<p class="lead">{intro}</p>\n' + "\n".join(figure(*f) for f in features)
        pages[f"{name}.html"] = page(name, title, intro, body)
    return pages


def check(pages, pictures):
    """What is wrong with the pages: missing and unused pictures, broken links between pages."""
    used = set()
    problems = []
    for name, text in pages.items():
        for target in re.findall(r'(?:href|src)="([^"#]+)', text):
            if target.startswith("https://") or target == "style.css":
                continue
            if target.startswith("images/"):
                used.add(target.removeprefix("images/"))
                if target.removeprefix("images/") not in pictures:
                    problems.append(f"{name}: {target} does not exist")
            elif target not in pages:
                problems.append(f"{name}: broken link {target}")
    problems += [f"images/{picture} is on no page" for picture in sorted(pictures - used)]
    return problems


def main():
    output = pathlib.Path(sys.argv[1]) if len(sys.argv) > 1 else ROOT / "target" / "site"
    pages = render()
    problems = check(pages, {path.name for path in (SOURCE / "images").glob("*.png")})
    if problems:
        raise SystemExit("\n".join(problems))
    shutil.rmtree(output / "images", ignore_errors=True)
    shutil.copytree(SOURCE / "images", output / "images")
    shutil.copy(SOURCE / "style.css", output / "style.css")
    for name, text in pages.items():
        (output / name).write_text(text, encoding="utf-8")
    print(f"{len(pages)} pages in {output}")


if __name__ == "__main__":
    main()
