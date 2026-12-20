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
colored; #26), no per-schema `Refresh` of just one node, no sequences,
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
  and `Export...`. The buttons are text, not icons (#26).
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
- `Ctrl+C` copies the selected cell (`NULL` as empty text). `Export...` opens `Export Data`
  (see below) for **all** rows that match the filter and the order (not only the page).
- Keys: arrows, `Tab`, `Home`, `End`, `PageUp`/`PageDown` (20 rows) move the selection.

Not there yet: several tables at once as editor tabs, selecting and copying ranges or rows,
column widths and hiding columns, transposed view, editing binary data and long text in a dialog,
`Set NULL` for a whole selection, `Clone Row`, paging by keyboard, `Rows per page`, cell value
conversions (dates, JSON) and editing of tables through foreign key lookups. The shortcuts above
were set from memory of PhpStorm and still have to be compared with the installed one.

## SQL console (#415)

- Open it with `Ctrl+Shift+F10` on a data source in the tree or `Query Console` in its menu. Like
  the table editor and the diff it takes the place of the editor area and closes with `x`; it is
  **not** an editor tab and one console is open at a time (a deviation from PhpStorm, which has
  consoles as tabs and shows results in the `Services` window).
- The editor highlights SQL (`tree-sitter-sequel`, one grammar for all dialects: a statement that
  only one dialect knows may show a syntax error that the database does not). `.sql` files are
  highlighted as well.
- `Ctrl+Enter` (`Execute`) runs the selection, else the statement at the caret. Statements are
  separated by `;`; a `;` inside a string, a quoted name or a comment does not count. At the caret
  behind a `;` or between statements it is the statement before. PhpStorm also splits at empty
  lines; PHPR does not. `Ctrl+Shift+Enter` runs the selection, else the whole console statement by
  statement (stops at the first error; what ran before stays).
- Below the editor: `Output` (each statement, then `3 rows retrieved in 12 ms` or `1 row affected
  in 3 ms`, errors in the error color), one tab `Result N` per statement that returns rows (also
  several sets of a procedure) with the grid of the table editor, and `History`. A result keeps
  the first 1,000 rows and says how many there were; the rest is read and dropped.
- Statements run on one connection that stays open, off the UI thread. `Cancel` stops the running
  statement (`KILL QUERY` on a second connection for MariaDB and MySQL, `sqlite3_interrupt` for
  SQLite).
- `Tx: Auto` / `Tx: Manual` switches the transaction mode. In `Manual` statements form a
  transaction until `Commit` or `Rollback` (which start the next one); switching back to `Auto`
  commits. Closing the console with an open transaction rolls it back (PhpStorm asks).
- `History`: the statements of a data source, newest first, each once, up to 200, kept in the
  settings. A click appends the statement to the console. `Ctrl+Alt+E` shows the tab (from
  memory of PhpStorm, to be verified).

Not there yet: SQL completion and inspections, running the statement under the caret with
parameters (`:name` asks for values), `Explain Plan`, stored procedures with `DELIMITER`, several
consoles per data source, the `Output` timestamps and the fetch/execution timing, paging of a
result (use the table editor for that), a popup for the history, `Services` window, console
files that are kept between runs.

## WSL and Docker (#416)

- **From Project and Docker** (`+` menu, next to `Data Source`): databases PHPR found for the open
  project. Choosing one opens the Data Source dialog filled in; **nothing connects and nothing is
  stored** until `OK` (or `Test Connection`). Databases that already are data sources (same host,
  port and database, or the same file) are not offered again.
- Sources: the project's `.env` (Laravel `DB_CONNECTION`/`DB_HOST`/`DB_PORT`/`DB_DATABASE`/
  `DB_USERNAME`/`DB_PASSWORD`, Symfony `DATABASE_URL` with `mysql://`, `mariadb://`, `sqlite://`),
  the services of the Compose file (`docker compose config --format json`, so `.env` variables
  of Compose are resolved) with an image `mariadb`, `mysql` or `percona` that publishes port
  3306, and the running containers (`docker inspect`) of such images with a published port. A
  `DB_HOST` that is the name of a Compose service (`db`) is not reachable from the IDE; the
  published host and port of that service are offered instead.
- User and password: from `MARIADB_USER`/`MYSQL_USER` and their password, else `root` with
  `MARIADB_ROOT_PASSWORD`/`MYSQL_ROOT_PASSWORD`. The password is shown in the dialog (as plain
  dots); it goes to the keychain only with `OK`.
- A project in a WSL distribution uses the `docker` of that distribution (as the Docker
  interpreters do). The search runs in the background when the project opens and when the `+`
  is pressed: what it finds is in the menu the next time it opens.
- A data source created in a project in WSL remembers the distribution. If `localhost` does not
  reach the server (WSL does not forward the port), the address of the distribution
  (`hostname -I` in it) is tried as well, after `localhost`. Data sources of other places are not
  touched.

Not there yet: PostgreSQL (not offered), servers behind SSH tunnels, containers whose port is
not published (their address in the Docker network), several `.env` files (`.env.local`), `compose`
files with profiles that are not started, a button in the dialog to search again, and detecting
`DB_HOST` values in `docker-compose` override files of another folder. PhpStorm has none of this
detection for data sources (it only lists the containers of the Docker plugin).

## Choosing schemas (#518)

- The Data Source dialog of a server has the tabs `General` and `Schemas` (SQLite has one schema,
  `main`, and no tab). `Schemas` reads the schemas of the server with the settings of the
  `General` tab (and the typed password) the first time it is shown; `Refresh` reads them again,
  a failure is shown in the list. Typing searches the list.
- The list: `All schemas` (also the system schemas), `Default schema` (on by default: the
  `Database` of the data source, or all but `information_schema`, `mysql`, `performance_schema`
  and `sys` if it names none) and one line per schema of the server. A click or `Space` checks,
  `Up`/`Down` move. Unchecking one schema while `All schemas` is on turns `All schemas` off and keeps
  the others checked.
- The choice is kept with the data source in the settings. The tree shows exactly the chosen
  schemas, in the server's order, and the data source shows their number after its name
  (`@localhost 2`). Without a choice beyond the default schema and with a `Database` set, the server
  is not asked (as before). Data sources from before this tab show their default schema.

Not there yet: `add pattern`, `Schema pattern` and `Object filter` (patterns), the lightning
marker of schemas that are not introspected by default (#525), `Server Objects` and `virtual
views` in the tree, expanding and collapsing the list, removing schemas that the server no longer
has (they stay in the list so that they can be unchecked).

## DDL (#519)

- `Ctrl+Q` on a table or view in the tree, or `SQL Scripts | Show DDL` in its menu, shows the
  `CREATE` statement in a dialog (`Copy`, `Close`; `Escape`/`Enter` close, `Ctrl+C` copies).
  `SQL Scripts | Copy DDL to Clipboard` copies it without the dialog.
- MariaDB and MySQL: `SHOW CREATE TABLE` / `SHOW CREATE VIEW`. SQLite: the statement from
  `sqlite_master`, followed by those of the table's indexes. Read off the UI thread; a missing object
  or a server error is shown in the dialog.
- Differences: PhpStorm shows the DDL in its documentation popup next to the node and highlights
  it; PHPR shows plain monospaced text in a dialog. No `SQL Generator...` (a dialog to pick objects
  and options), no DDL of a whole schema or of columns and indexes alone, no DDL for other
  databases than MariaDB, MySQL and SQLite.

## Drop, truncate and rename (#520)

- `Delete` or `Drop...` on a table, view, column or index drops it, `Shift+F6` or `Rename...`
  renames it, `Object Actions | Truncate...` empties a table (in SQLite as `DELETE FROM`: it has
  no `TRUNCATE`). Each opens a dialog that names the object and the data source, shows the SQL that
  will run (quoted for the database) and asks. A drop or a truncate starts on `Cancel`: `Enter`
  closes the dialog; `Tab` or `Shift+Tab` moves to the button, `Enter` or `Space` presses it. The
  new name of a rename is typed in the dialog, `Enter` renames.
- The statements: `DROP TABLE`/`DROP VIEW`, `ALTER TABLE ... DROP COLUMN`, `DROP INDEX` (with
  `ON table` in MariaDB and MySQL), `TRUNCATE TABLE`, `RENAME TABLE` (MariaDB, MySQL; also views),
  `ALTER TABLE ... RENAME TO` (SQLite), `ALTER TABLE ... RENAME COLUMN`, `ALTER TABLE ... RENAME
  INDEX`. SQLite cannot rename a view or an index (the entry is not offered and the shortcut says
  so). SQLite runs the change in a transaction; every change is one statement.
- A failing statement keeps the dialog open with the database's message and changes nothing; after a
  success the tree of the data source is read again.
- Not there yet: dropping keys and foreign keys, dropping several objects at once, the list of
  what else is dropped (dependent objects), `Show SQL` as a separate button (the SQL is always
  shown), the other entries of `Object Actions`, keeping an open table editor or console in step
  with the change (reload it).

## Creating tables, columns and indexes (#521)

- `Alt+Insert` or `New` in the menu of a schema (or its `tables` folder) opens `New table in
  <schema>`; on a table `New | Column...` and `New | Index...` open the dialogs for those.
- The table dialog has the name and a grid of columns: `Name`, `Type` (as the database writes it:
  `INT`, `VARCHAR(255)`), `Not null`, `Key` (primary key; several make a composite key), `Auto`
  (counts up by itself) and `Default` (an SQL expression, typed as it is: `0`, `'new'`,
  `CURRENT_TIMESTAMP`). A new table starts with the `id` key that counts up. `Add column` and
  `Remove column` change the grid. `Tab`/`Shift+Tab` move through the cells, `Space` toggles a
  check box, typing fills a text cell, `Enter` creates, `Escape` cancels.
- The column dialog is one such row (`ALTER TABLE ... ADD COLUMN`); the index dialog has the name,
  the columns separated by commas and `Unique`.
- The SQL that will run is shown below the grid and follows the typing; if the definition is
  not valid the reason is shown there instead (no name, no type, a column twice, a counting column
  that is not the only key, SQLite's `AUTOINCREMENT` rules). A refusal of the database stays in the
  dialog and creates nothing; SQLite runs it in a transaction; the tree is read again afterwards.
- Not there yet: foreign keys, indexes and keys while creating a table (add the index afterwards),
  column comments, charsets and collations, table options (engine), generated columns, a type
  list/completion, `DDL` tab editing, `New | Schema`, `New | View`.

## Import, export and copy (#522)

- `Import/Export | Export Data to File...` on a table or view (and `Export...` in the table
  editor's toolbar, for the rows of its filter and order) opens `Export Data` (#547). `Extractor`
  chooses the format, below it are the options of that format, and the data goes to a file
  (`Save to File...`, which asks for the name; the suggested extension follows the format) or to
  the clipboard (`Copy to Clipboard`). **All rows** are written (streamed, off the UI thread); a
  message says how many. Keys: `Tab`/`Shift+Tab` move, `Left`/`Right` change the extractor, `Space`
  switches an option, `Enter` saves, `Escape` closes. The last choices are remembered per data
  source (`export_options` in the settings).
  - `CSV` and `TSV`: a header line, `NULL` as an empty field; no options.
  - `JSON`: `Rows as arrays instead of objects` (off), `Numbers and booleans as such` (on; by the
    column type, and only if the text is a valid JSON number, so `007` stays a string; off writes
    every value as a string), `One row per line` (on; off writes everything on one line). `NULL` is
    `null`.
  - `SQL`: `INSERT statements` (on), `CREATE TABLE statement` (off; the table's DDL, with the
    indexes for SQLite), `DROP TABLE IF EXISTS before it` (off, only with the `CREATE`), `Name the
    columns in the INSERT` (on), `One INSERT for up to 100 rows` (off), `Table name with its
    schema` (off, so the dump restores into any schema; the `CREATE` statement is the DDL as the
    database wrote it). Numbers are not quoted, strings are (`'` doubled, and `\` doubled for
    MariaDB/MySQL); binary data cannot be written and becomes `NULL`. Neither `INSERT` nor
    `CREATE` is refused. Without `INSERT` only the structure is written.
  - Not there yet: the formats XML, HTML, Markdown, Excel and `SQL Updates`, `Open in editor`,
    exporting several tables at once (one file or one per table) and the files of a whole schema
    (use `Tools | Dump with 'mysqldump'`, #526). The option names are PHPR's own: the PhpStorm
    dialog (`Extractor`, `Output: Copy to clipboard / Save to file`) was not compared option by
    option.
- `Import/Export | Import Data from File...` on a table reads a CSV (or `.tsv`, or `;` separated)
  file and opens a dialog: how many rows, how many columns of the file match, the matching per
  column of the table and the first rows. `The first row names the columns` is on if the first row
  has a column name; the columns are matched by name (case does not matter), without the header by
  position. `Import` inserts all rows in **one transaction**: if the table refuses one (a key, a
  type) nothing is written and the message stays in the dialog. An empty field is `NULL`.
- `Copy/Paste | Copy Table to...` copies a table with its rows under another name (`schema.name`
  into another schema of a server). MariaDB and MySQL use `CREATE TABLE ... LIKE` and `INSERT ...
  SELECT`, so keys and indexes come along; SQLite uses `CREATE TABLE ... AS SELECT`, which keeps the
  columns and rows only.
- Not there yet: choosing the format or options in a dialog (delimiter, quote, `NULL` text, a
  different mapping per column), Excel and Markdown/HTML, importing JSON or SQL dumps (#526 for
  dumps), copying to another data source, a progress bar and `Cancel` for long transfers,
  detecting the character set (files are read as UTF-8).

## Introspection level and diagnostics (#525)

- `Introspection Level >` in the menu of a data source or a schema chooses how much the tree reads
  of the data source: `Level 1: names` (schemas and the names of tables and views; a table has
  nothing below it), `Level 2: columns` (the columns of a table, without keys and indexes, so the
  columns are not marked `PK`/`FK`) and `Level 3: everything` (the default). The current level is
  ticked. Changing it reads the open nodes again; the choice is kept with the data source.
  The table editor and the other tools still read what they need (a table editor needs the keys).
- `Diagnostics | Introspection Statistics` (in the menu of a data source) says how many reads the
  tree did, how long they took in all and which was the slowest; `Show Introspection Errors` lists the
  reads that failed (the failures are in the tree as well).
- Differences: PhpStorm sets the level per schema and also reads sequences, routines and
  triggers at higher levels; PHPR has one level for the data source. The statistics are in a
  message, not in a dialog, and cover the reads since PHPR started.

## Dump and restore (#526)

- `Tools | Dump with 'mysqldump'...` and `Restore with 'mysql'...` (`sqlite3` for SQLite) in the
  menu of a data source, and of a schema (which then is the database). The dialog has the
  **program** (empty: `mysqldump`, `mysql` or `sqlite3` from the `PATH`; `...` chooses a file), the
  **database** (empty: all databases when dumping), the **file** (`...` asks where to save a dump or
  which file to read) and more **options** (typed as for a shell, quotes group), and shows the
  command line that will run.
- MariaDB and MySQL: `--protocol=TCP --host --port --user`, your options, then `--result-file=` and
  the database for a dump, or the database and `--execute=source <file>` for a restore. SQLite: the
  options, the file of the data source and the dot commands `.output <file>` and `.dump`, or
  `.read <file>`. Paths are written with `/`.
- The program runs on **this system**; its output (and exit code) is in the Run window as
  `dump <name>` or `restore <name>`. The password is handed over in `MYSQL_PWD` and never appears
  in the command line, the dialog or the log. For a database in WSL or a container the program of
  this system connects through the published port, like PHPR does.
- Not there yet: running the tool in the WSL distribution or the container, a progress bar,
  presets of options (`--single-transaction`, routines, triggers) as check boxes, choosing tables,
  compressing the dump, other databases than MariaDB, MySQL and SQLite.

## Compare schema structure (#524)

- `Compare Schema Structure` in the menu of a schema (`Ctrl+D` on it; MariaDB and MySQL, SQLite has
  one schema) opens a dialog with the other schemas of the data source. Choosing one reads both
  schemas (all tables and views, their columns, keys and indexes) off the UI thread and shows the
  differences with `+` (only in the first schema), `-` (only in the second) and `~` (differs):
  tables and views, columns (type, `NOT NULL`, default), indexes (columns, `UNIQUE`) and the
  primary and foreign keys (as a whole).
- Below the list is the **migration** that makes the second schema like the first: `CREATE
  TABLE` (from the table's DDL) for new tables, `ADD COLUMN`, `MODIFY COLUMN` (not in SQLite:
  said in a comment), `CREATE INDEX`, `DROP INDEX` plus `CREATE INDEX` for a changed index. What
  destroys data (`DROP TABLE`, `DROP COLUMN`, `DROP INDEX` of an index only the second has) and
  differing keys are written as **comments** for the maintainer to decide. `Copy Migration`
  (`Ctrl+C`) copies it, for example into the SQL console.
- Not there yet: comparing across data sources and servers, comparing single tables, ignoring
  differences (charsets, comments), views' definitions, triggers and routines, and running the
  migration from the dialog.

## Diagrams (#523)

- `Diagrams | Show Diagram` in the menu of a schema shows all its tables and views as boxes (the
  name in a header, the columns below with their type and `PK`/`FK`, primary key columns in bold,
  at most 14 columns and `... n more`), and every foreign key as a line with an arrow head at the
  table it points to; in the menu of a table it shows that table and the tables it is linked with
  in either direction. The structure is read off the UI thread. The diagram takes the place of the
  editor area; `Escape` or `x` closes it.
- Layout: automatic. Tables that are linked are placed next to each other (the most linked first),
  in a grid; lines leave the key's column on the side that faces the other table and go through
  right angles; a table in the same column as the other, or pointing at itself, loops out on its
  right side. Scrolling moves, `+`, `-` and the buttons zoom (40% to 200%), `0` and `100%` reset.
- `Export SVG` writes the diagram as an SVG image with the boxes, the lines (with the columns as a
  tooltip) and arrow heads, to a file of your choice.
- Not there yet: moving boxes by dragging, saving the layout, PNG export, a diagram of selected
  tables (`Show Visualization` of PhpStorm with its popup variant, `Ctrl+Alt+Shift+U`), the
  `Ctrl+Alt+U` popup, hiding columns, edge routing around boxes, view dependencies, and diagram
  settings.
