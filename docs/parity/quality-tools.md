# Quality tools (PHPStan, PHP_CodeSniffer, PHP CS Fixer)

Reference: screenshots of `Settings | PHP | Quality Tools` of PhpStorm 2026.3 taken by the
maintainer. Epic #355. The settings pages of PHPStan and PHP_CodeSniffer exist (#503); running the tools
and their findings are #504, PHP CS Fixer is #505.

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
