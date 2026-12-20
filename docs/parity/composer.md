# Composer

Reference: PhpStorm 2026.3 (`plugins/php-impl`: `plugin.xml`, `PhpBundle.properties`) and
screenshots of `Settings | PHP | Composer` taken by the maintainer. Ticket #354. Implementation:
`crates/phpr-project/src/composer.rs` (manifest, package state, commands, launch),
`crates/phpr-ui/src/window/composer_bar.rs` (the bar), `window/running.rs` (`run_composer`).

## Tools | Composer (`ComposerToolsGroup`)

| Action id | Text | PHPR |
|---|---|---|
| `com.jetbrains.php.composer.ComposerInitSupportAction` | Init Composer... | dialog for the package name, then `composer init --name=<name>` |
| `ComposerSelfUpdateAction` | Self-Update | `composer self-update` |
| `ComposerClearCacheAction` | Clear Cache | `composer clear-cache` |
| `ComposerShowLogAction` | Show Log | shows the Run window (see below) |
| `ComposerInstallAction` | Install | `composer install` |
| `ComposerUpdateAction` | Update | `composer update` |
| `ComposerAddDependencyAction` | Manage Dependencies... | dialog: `composer require` / `remove` (see below) |
| `ComposerValidateAction` | Validate... | `composer validate` |
| `ComposerDumpAutoloadAction` | Dump Autoloader... | `composer dump-autoload` |
| `ComposerDryRunUpdate` | Simulate Update | `composer update --dry-run` |
| `ComposerStatusAction` | Check for Changes in Dependencies | `composer status` |
| `ComposerLicensesAction` | List Licenses | `composer licenses` |
| `ComposerDiagnoseAction` | Diagnose | `composer diagnose` |

Every command runs with `--no-interaction --no-ansi` in the project folder, with the output in the
Run window (title `composer <command>`). Only a trusted project runs Composer. PHPR uses the
interpreter of the project, so a project in WSL or a container uses the Composer of that place.

## Starting Composer

PhpStorm (`Settings | PHP | Composer | Execution`): `'composer' executable` (with a path field),
`composer.phar`, or `Remote Interpreter`; without a path the page warns `Execution not set up.
Empty path to composer executable`.

PHPR (`Execution` on the settings page, see below; unset): a `composer.phar` in the project folder runs with the `php` of
the project; otherwise `composer` is found as the terminal of the place finds it (`composer.bat` on
Windows).

## The bar above composer.json

PhpStorm shows a top panel with quick actions (setting `Show composer.json top panel with quick
actions`) and notifies about a missing `vendor` directory (`Notify about missing 'vendor'
directory`). PHPR shows a bar with `Install`, `Update` and `Dismiss` while a `composer.json` is the
file in the editor and

- `vendor/composer/installed.json` is missing (`Composer dependencies are not installed`), or
- `composer.lock` is newer than it, or
- `composer.json` is newer than `composer.lock`.

`Dismiss` hides the bar until the state changes. The files are looked at every two seconds off the
UI thread. The texts of the bar were **not compared side by side**.

## Settings | PHP | Composer (#501)

Screenshot of PhpStorm: `Path to composer.json` (with `Open In Editor`); check boxes `Add packages
as libraries`, `Synchronize IDE Settings with composer.json` (PSR-0/PSR-4 roots and PHP language
level, on), `Check for available package updates`, `Show composer.json top panel with quick
actions`, `Notify about missing 'vendor' directory` (all on), `Run install/update with
--ignore-platform-reqs` (off); `Execution` as above.

PHPR: the page `Composer` (a page at the top of the tree, per project, in the settings of the
user and never in a file of the project). What each control does:

| Control | Effect |
|---|---|
| `Path to composer.json` | Composer runs in the folder of that file (relative to the project, or absolute); empty = the project folder. `Open In Editor` applies the settings, closes the dialog and opens the file. |
| `Show composer.json top panel...` | Off: no bar above `composer.json`. |
| `Notify about missing 'vendor' directory` | Off: the bar does not say `Composer dependencies are not installed` (it still offers `Install`/`Update` for the other two states). |
| `Run install/update with --ignore-platform-reqs` | `--ignore-platform-reqs` is added to `install`, `update`, `update --dry-run` and `require`. |
| `Execution` | `'composer' executable` (path, empty = `composer` as the terminal finds it) or `composer.phar` (path, empty = `composer.phar` of the project; run with the PHP of the project). |
| `Add packages as libraries`, `Synchronize IDE Settings with composer.json`, `Check for available package updates` | Saved, **no effect yet**: PHPR has no library model, always reads the PSR-4 roots from `composer.json` (`New | PHP Class`), and has no update check. |

Deviations (intentional): no `Remote Interpreter` choice (a project in WSL or a container always
uses its own interpreter, see above); no `Execution not set up` warning (an empty path falls back
to the search); `Open In Editor` is a mouse-only button; the page is not a child of `PHP` (the tree
has one level of groups).

## Init Composer, Manage Dependencies, Show Log (#501)

- `Init Composer...`: a dialog asks for the package name (`vendor/package`, lower case; it starts
  as `vendor/<folder>`) and runs `composer init --name=<name> --no-interaction`. It refuses in a
  project that has a `composer.json` already. PhpStorm's dialog has more choices (download of
  `composer.phar`, existing file); these are not copied.
- `Manage Dependencies...`: a dialog lists the `require` and `require-dev` entries of the file and
  takes packages (`vendor/package` or `vendor/package:constraint`, separated by blanks) with the
  boxes `Dev dependency` (`Alt+D`) and `Remove` (`Alt+R`): `composer require [--dev]` or
  `composer remove [--dev]`. PhpStorm's dialog is a table with versions and a search of Packagist;
  PHPR has a text field.
- `Show Log`: shows the Run window, which holds the output of the last Composer run. PHPR keeps no
  separate Composer log.

## Namespaces

`New | PHP Class` takes the namespace from the PSR-4 mapping (`namespace_of`, `new_file.rs`).

### Browse buttons (#517)

`Path to composer.json`, `'composer' executable` and `composer.phar` each have a `...` button
that opens the file chooser of the system and puts the file into the field. The `composer.json`
stays a path of this system (PHPR reads it); the executable and the phar are paths where Composer
runs: for a project in WSL the Linux path in the distribution (a file outside it is refused with
the reason). The button of the path that `Execution` does not use is disabled. Where the chooser
starts is #497.

### Path chooser for a container (#530)

For a project that runs Composer in a Docker (Compose) container, the `...` of `'composer'
executable` and `composer.phar` opens `Select Path in service|container|image <name>`: the path
field, the folder of the container as a list (`..`, folders first, then files) and `OK` / `Cancel`.
It starts in the folder of the path in the field, else the project folder in the container. `Enter`
or a double click on a folder lists it, on a file chooses it; a single click on a file fills the
path field; `Backspace` in the list goes up; `Tab` moves between path, list and buttons. The
listing runs off the UI thread with `ls` through `docker exec` (a Compose service that does not
run through `docker compose run --rm`, like every other tool run). A stopped container, a missing
`docker` or a folder that does not exist is a message in the dialog. The `composer.json` stays a
file of this system and keeps the system chooser.

Not there yet: no tree (one folder at a time), no `Create Folder`, no SSH hosts, and no other
settings page takes a path in the container (the PHP in the container of the `PHP` page is typed).
