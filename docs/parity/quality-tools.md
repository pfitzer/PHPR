# Quality tools (PHPStan, PHP_CodeSniffer, PHP CS Fixer)

Reference: screenshots of `Settings | PHP | Quality Tools` of PhpStorm 2026.3 taken by the
maintainer. Ticket #355. Not implemented yet; this records what to build.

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
