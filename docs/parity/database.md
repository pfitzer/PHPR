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
routines, triggers, or check constraints, a double click on a table opens it, on other nodes it toggles, and `Refresh` is `PHPR.DataSource.Refresh` (PhpStorm's
is `Synchronize`, whose shortcut `Ctrl+F5` it keeps).

## Table editor (#414)

- A table or view opens with a double click, `Enter` or `F4` on it, or `Open Table` in its menu. The
  editor takes the place of the editor area (as the diff does) and closes with `Escape` or `x`; it
  is **not** an editor tab yet, and one table is open at a time (a deviation from PhpStorm).
- Toolbar: `|<`, `<`, `>`, `>|` page through the rows (500 per page; `Rows per page` is not
  configurable yet), `1-500 of 12,345` shows where you are (the count is read in the background,
  the first page does not wait for it), `Reload` (`Ctrl+F5`), `+` adds a row (`Insert` or
  `Alt+Insert`), `-` deletes the selected row (`Ctrl+Delete`), `Revert`, `Submit` (`Ctrl+Enter`)
  and `Export CSV`. The buttons are text, not icons (#26).
- `WHERE` field below the toolbar: a condition without the keyword; `Enter` applies it and starts at
  the first page. An invalid condition shows the database's message in the status line; the last page stays.
- A click on a column header sorts: ascending, descending, unsorted. Primary key columns are bold.
- Cells: `NULL` is shown in grey italics, a new row's columns that were not set as `<default>`,
  binary data as `<binary N bytes>`, a long or multi-line text by its first line.
- Editing (tables with a primary key only; views and tables without one are read-only and say so in
  the status line): `F2`, `Enter` or a double click edits the cell, typing replaces it, `Enter`
  stores, `Tab` stores and moves on, `Escape` cancels, `Delete` sets `NULL`. Changed cells are
  tinted, new rows green, deleted rows red and struck through. Nothing is written before `Submit`;
  paging, sorting, filtering, reloading and closing wait until the changes are submitted or
  reverted.
- `Submit` writes updates, deletes and inserts in **one transaction**: if the database refuses one
  (a constraint, a type) or a row was removed meanwhile, nothing is written and the message
  is shown, the changes stay to be corrected. Rows are found by their primary key values.
- `Ctrl+C` copies the selected cell (`NULL` as empty text). `Export CSV` asks for a file and
  writes **all** rows that match the filter and the order (not only the page), streamed, with a
  header line and `NULL` as an empty field.
- Keys: arrows, `Tab`, `Home`, `End`, `PageUp`/`PageDown` (20 rows) move the selection.

Not there yet: several tables at once as editor tabs, selecting and copying ranges or rows,
column widths and hiding columns, transposed view, editing binary data and long text in a dialog,
`Set NULL` for a whole selection, `Clone Row`, paging by keyboard, `Rows per page`, cell value
conversions (dates, JSON) and editing of tables through foreign key lookups. The shortcuts above
were set from memory of PhpStorm and still have to be compared with the installed one.
