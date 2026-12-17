# ADR 0011: Database access

- Status: Proposed
- Ticket: #412
- Date: 2026-12-17

## Context

The Database tool window (epic #417) connects to MariaDB, MySQL and SQLite first; PostgreSQL and
others may follow. The tickets #413 (schema), #414 (table editor) and #415 (SQL console) build on
the access layer chosen here.

PHPR has no async runtime. Work that blocks (indexing, git, WSL, the Xdebug listener) runs on
threads and reports back through channels or GPUI's `background_spawn` (ADR 0004, 0007). The
access layer should fit that model and not add a second runtime to the process.

## Options considered

All licenses are MIT or MIT/Apache-2.0 (checked with `cargo info`, 2026-12-17).

- **`sqlx`** (0.9.1). One API for MariaDB/MySQL, PostgreSQL and SQLite. It is async and needs a
  runtime (tokio or async-std), pulls in a large dependency tree, and its strength (compile-time
  checked queries, typed rows) does not help an IDE that runs arbitrary SQL against unknown
  schemas. Rows would still be read dynamically.
- **One synchronous driver per backend behind a small trait of our own:** `mysql` 28.0.4
  (MariaDB and MySQL; pure Rust with the `default-rust` feature, no C and no TLS library for now),
  `rusqlite` 0.44.0 (SQLite; `bundled` compiles SQLite from C, so no system library is needed on
  Windows) and, later, `postgres`. Each is the reference driver of its database, blocks, and runs
  on a worker thread like the rest of PHPR.
- **`mysql_async` + `tokio-postgres` + `rusqlite`.** Async for the servers, but still needs a
  runtime, and SQLite stays synchronous anyway.

## Decision

Synchronous drivers, one crate `phpr-db` that hides them. It exposes data source settings and the
operations the UI needs (`test_connection` first; schema, queries and paging with #413 to #415).
Every call blocks and is made off the UI thread. A connection is owned by one worker thread, which
also makes cancelling a statement possible (a second connection issues `KILL QUERY`, SQLite has
`interrupt`).

Passwords are not part of the settings: they live in the system keychain and are passed to the
driver as a `Password` that `Debug` does not print.

PostgreSQL stays addable: a `Kind` and a driver module, with the `postgres` crate (also
synchronous).

## Consequences

- No second async runtime, and the code looks like the rest of PHPR.
- TLS is not in the first version (`mysql` without `rustls`/`native-tls`): connections to servers
  that require TLS fail with the driver's message. A follow-up adds `rustls` (the license of its
  dependencies has to pass `cargo-deny`).
- `rusqlite` with `bundled` adds a C build step (`cc`) for SQLite; CI runners have a compiler.
- Streaming large results needs care in #414: drivers return rows through iterators, and the UI
  asks for pages.
