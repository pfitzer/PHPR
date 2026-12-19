# Database client (#417)

PhpStorm's `Database` tool window, built up in steps (#412 to #416). This page records what PHPR has
and where it differs. The reference is PhpStorm; the entries below were written from its
documented behavior and **not yet compared side by side** with the installed PhpStorm (to be done
with `phpstorm-parity` before each step is called finished).

## Data sources (#412)

- The `Database` tool window (right side) lists the data sources of the project. `+` opens
  `Data Source` with `MariaDB`, `MySQL` and `SQLite`; `F4` edits the selected one, `Delete`
  removes it. The context menu of a data source has `Properties...` and
  `Remove Data Source`.
- The dialog has `Name`, `Host`, `Port` (3306), `User`, `Password` and `Database` for a server, and
  `Name` and `File` for SQLite. `Tab` moves, `Enter` is `OK`, `Escape` cancels. `Test Connection`
  connects off the UI thread and shows `Succeeded: <product> <version>` or the driver's message.
  An unnamed data source is named `@<host>` (a file: its file name).
- The password is kept in the **system keychain** (Windows Credential Manager, macOS Keychain, the
  Secret Service) under the id of the data source, never in the settings file or the logs. If it is
  not typed again when editing, the keychain's stays.
- Data sources are stored per project in PHPR's user settings (not in a file of the project: a
  repository must not choose where PHPR connects).
- An SQLite file must exist; a mistyped path is an error and does not create a database.
- Drivers: synchronous `mysql` (MariaDB and MySQL) and `rusqlite` (ADR 0011).

Not there yet: TLS (a server that requires it is refused with the driver's message), a URL field,
the save options of the password (`Forever`/`Until restart`/`Never`), SSH tunnels, PostgreSQL and
other databases and the driver download dialog.
Deviations: PHPR's entries are named `PHPR.DataSource.*` (PhpStorm has other action ids), and the
`+` is a text button instead of an icon.

## Schema tree (#413)

- A data source opens like a tree node (`Right`, `Enter`, a double click or the arrow): data source
  > schema > `tables` (with their count) > table or view > `columns`, `keys`, `indexes` > entries.
  Everything is read when it is opened (off the UI thread) and shown as `Loading...` until then;
  a failure is shown as the node's only child and is tried again when the node is opened again.
- Columns show the type, `PK`, `FK` and `NOT NULL`; keys show their columns and, for a foreign
  key, the table it points to; indexes show their columns and `UNIQUE`. Groups without entries are
  left out.
- MariaDB and MySQL: the schema named in the data source, else all but `information_schema`,
  `mysql`, `performance_schema` and `sys`. SQLite: `main`. Names come from `information_schema`
  and the `PRAGMA`s; `PRIMARY` is the primary key's name where the database has none.
- Keys: `Up`/`Down` move, `Right` opens or goes to the first child, `Left` closes or goes to the
  parent, `Enter` opens/closes, `F4` edits a data source, `Ctrl+F5` reads the data source again,
  `Ctrl+C` copies the name. The context menu has `Refresh`, `Properties...` and `Remove Data
  Source` for a data source, and `Refresh` and `Copy` for the rows below.
- `Refresh` drops what was read and reads again what is open. Results that arrive after a
  refresh for nodes nobody waits for are dropped; a running read is not aborted (it ends with the
  connection's timeouts).

Differences from PhpStorm: the icons are placeholders from the Lucide set (a node's kind is not
colored; #26), no `1 of N` schema filter, no per-schema `Refresh` of just one node, no sequences,
routines, triggers, or check constraints, a double click toggles instead of opening the table
editor (#414), `F4` on a table does nothing yet, and `Refresh` is `PHPR.DataSource.Refresh` (PhpStorm's
is `Synchronize`, whose shortcut `Ctrl+F5` it keeps).
