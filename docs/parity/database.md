# Database client (#417)

PhpStorm's `Database` tool window, built up in steps (#412 to #416). This page records what PHPR has
and where it differs. The reference is PhpStorm; the entries below were written from its
documented behavior and **not yet compared side by side** with the installed PhpStorm (to be done
with `phpstorm-parity` before each step is called finished).

## Data sources (#412)

- The `Database` tool window (right side) lists the data sources of the project. `+` opens
  `Data Source` with `MariaDB`, `MySQL` and `SQLite`; `F4`, `Enter` or a double click edits the
  selected one, `Delete` removes it. The context menu of a data source has `Properties...` and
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
other databases, the driver download dialog, and the schema (#413).
Deviations: PHPR's entries are named `PHPR.DataSource.*` (PhpStorm has other action ids), and the
`+` is a text button instead of an icon.
