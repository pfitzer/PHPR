# Quality tools (PHPStan, PHP_CodeSniffer, PHP CS Fixer)

Reference: screenshots of `Settings | PHP | Quality Tools` of PhpStorm 2026.3 taken by the
maintainer. Epic #355. The settings pages of PHPStan and PHP_CodeSniffer exist (#503); running the tools
and their findings are #504 (done), PHP CS Fixer is #505 (done).

Tree: `PHP | Quality Tools` with `PHP_CodeSniffer`, `PHP CS Fixer`, `Laravel Pint`, `PHPStan`,
`Psalm`, `Mess Detector`.

Every page starts with `<tool> inspection:` (a toggle, off by default), `Configuration:` (a
drop-down, default `By default project interpreter`, and a `...` button) and `Show ignored files`.
An error line at the bottom names the missing path: `<tool> path is empty for selected
configuration`. `Options` follow:

**PHPStan**: `Full project run (batch mode only)` (off), `Editor mode (requires PHPStan 1.12.27+ /
2.1.17+)` (on), `Level` (4), `Configuration file`, `Autoload file` (both with a folder button),
`Memory limit` (`2G`).

**PHP_CodeSniffer**: `Check files with extensions` (`php,js,css,inc`), `Show warning as`
(`Warning`), `Show sniff name` (off), `Installed standards path` (off), `Coding standard` (`PSR2`).

**PHP CS Fixer**: `Allow risky rules for built-in rulesets` (off), `Ruleset` (`PSR2`).

Common to PHPStan, PHP_CodeSniffer and PHP CS Fixer: `Run mode` (`On idle`), `Idle threshold (ms)`
(1500), `Minimum interval (ms)` (5000).

## What PHPR has (#503)

`Settings | Quality Tools | PHPStan` and `PHP_CodeSniffer` (`settings_dialog/quality.rs`), saved per
project in the user's `settings.json` under `quality_tools.<project key>` (never in a file of the
project). Defaults are those above; settings equal to the defaults are not stored. `Tab` goes
through the controls of the page and then to the search; `Space` toggles a check box and steps a
drop-down (`Up`/`Down` too); numbers take digits only, `Level` is 0 to 10.

`Run mode` offers `On the fly`, `On idle` and `On save` (texts from the PhpStorm bundle); the
idle threshold and minimum interval are stored, and used by the run ticket (#504).

The error line `<tool> path is empty for selected configuration` shows while the path is empty
and the project has no `vendor/bin/<tool>`.

Deviations (intentional for now):
- There is one configuration, `By default project interpreter`: the `Configuration` drop-down with
  `...` (named configurations) and `Show ignored files` are not there. A `Path to <tool>
  executable` field takes the place of the path PhpStorm keeps in a configuration.
- A drop-down is a button that steps through its values (no popup list).
- `Coding standard` is a text field (PhpStorm lists the standards that `phpcs -i` reports) and the
  tree shows `Quality Tools` as a group of its own, not below `PHP`.
- `Editor mode` and `Full project run` are stored and act in #504.

## Running PHPStan and PHP_CodeSniffer (#504)

`window/quality_tools.rs` (when), `phpr-project/src/quality.rs` (how). A tool runs for a file when
its `inspection` is on, the project is trusted and the file fits (PHPStan: `.php`;
PHP_CodeSniffer: its `extensions`).

| Run mode | A run starts |
|---|---|
| `On the fly` | 300 ms after the last edit, and after open and save |
| `On idle` | `Idle threshold (ms)` after the last edit, and after open and save |
| `On save` | after open and save |

Two runs of one tool never overlap: a file that wants a run meanwhile is checked afterwards (the
newest one), and `Minimum interval (ms)` is kept between two starts. A result is dropped if the
text of the editor changed since the run began; the edit has scheduled the next run.

How they run: always `php <tool> ...` with the interpreter of the project (WSL, Nix, container), in
the project folder, off the UI thread, 5 minutes at most. The tool is `Path to <tool> executable`
or `vendor/bin/<tool>` (the vendor folder of `composer.json` counts).
- PHPStan: `analyse --error-format=json --no-progress --no-interaction --memory-limit=...`, `--level`
  unless the project has a configuration (a `Configuration file` or `phpstan.neon[.dist]`),
  `--configuration`, `--autoload-file`. With `Editor mode` the text of the editor goes through a
  temporary file (`--tmp-file`, `--instead-of`); only on this system. PHPStan gives lines only: the
  whole line is marked.
- PHP_CodeSniffer: `--report=json -q --standard=... --extensions=...`, `--runtime-set installed_paths`.
  The text of the editor goes in on standard input (`--stdin-path`, `-`); not through `docker
  exec`, which does not forward it (that file is checked as it is on disk). An empty `Coding
  standard` leaves the choice to the `phpcs.xml` of the project. `Show warning as` maps warnings to
  error, warning, weak warning or information; off hides them; `Show sniff name` adds the sniff.

Findings are problems of their own source: underlines, stripe marks and hover text
`PHPStan: message (identifier)`, the list `Current File`, and, for the whole project (tab `Project
Errors`, each time it refreshes; the configuration of the tool or the folders `src`, `app`, `lib`),
the list `Project Errors` together with the problems of the language server.

Failures are said, not swallowed: no `vendor/bin/<tool>` (`PHPStan is not installed: ...
(composer require --dev phpstan/phpstan)`), a project that is not trusted, PHP that cannot run,
a bad configuration or standard (the first lines of what the tool printed). The status bar says it
once per message; the log has it too.

PHP CS Fixer (#505): see below. Deviations: PhpStorm's separate `Full project run (batch mode only)` is not used (the project run
is the tab `Project Errors`); named configurations, `Show ignored files`, and quick fixes (ignore
the error, `Fix` of PHP_CodeSniffer) are not there.

## PHP CS Fixer (#505)

Settings page `Quality Tools | PHP CS Fixer`: `PHP CS Fixer inspection`, `Path to PHP CS Fixer
executable`, `Allow risky rules for built-in rulesets`, `Ruleset` (a text field here; PhpStorm has a
drop-down with `Custom`) and the run mode fields (`Run mode`, `Idle threshold (ms)`; the minimum
interval is kept at its default).

Findings: `php-cs-fixer fix --dry-run --diff --format=json --using-cache=no` on the file (the
editor text through a temporary file on this system; the saved file elsewhere) or on the project
(its configuration file, else `src`, `app`, `lib`). Every changed region of the diff is a weak
warning at its first changed line: `PHP CS Fixer: Should be fixed: <fixers of the file>`
(PhpStorm: `PHP CS Fixer validation`, level weak warning, off by default). Exit code 0 and 8 are
reports; anything else is shown as a failure of the tool.

`Ruleset`: a file that exists (`.php-cs-fixer.php`) is passed as `--config`; `PSR2` becomes
`--rules=@PSR2`; text with `@`, `,`, `{` or `=` is a rule list and passed as it is; empty leaves
it to the `.php-cs-fixer(.dist).php` of the project.

The fix: `Code | PHP CS Fixer: fix the whole file` (PhpStorm's text of the quick fix; PHPR has no
`Alt+Enter` list yet, #349) saves the file, runs `php-cs-fixer fix <file>` and loads the result
into the editor as one undo step. The action id `PhprCsFixerFixFile` is PHPR's own.
