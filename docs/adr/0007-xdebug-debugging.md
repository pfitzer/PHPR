# ADR 0007: PHP debugging with Xdebug (DBGp)

- Status: Proposed
- Ticket: #186
- Date: 2026-12-06

## Context

PhpStorm debugs PHP through Xdebug: the IDE **listens** (`Start Listening for PHP Debug
Connections`), Xdebug connects to it when a request starts, and the IDE maps the paths of the
server to project files (`Settings | PHP | Servers`). The tickets #187 (breakpoints and
listening), #188 (stepping) and #189 (expressions) build on this decision.

Xdebug 3 speaks **DBGp**: a TCP connection from Xdebug (client) to the IDE (server), port 9003 by
default. A packet from Xdebug is `<length> NUL <xml> NUL`; a command from the IDE is a line of
text ending in NUL, for example `breakpoint_set -i 1 -t line -f file:///app/src/Cart.php -n 25`.

## Options considered

- **An existing client crate.** `cargo search` finds `xdebug` 0.4.1 (MIT, one maintainer, no
  releases to speak of) and the empty name reservation `dbgp` 0.0.1. Neither is a base for an IDE
  that must stay responsive and handle several connections.
- **An own DBGp client** in a new crate `phpr-debug`, without UI code. DBGp is small: about 20
  commands are needed for #187 to #189, and the XML responses are flat.
- **A debug adapter** (DAP, such as `vscode-php-debug`) as a child process. It needs Node.js, adds
  a second protocol and hides the connection from PHPR (who connected, from where).

### Spike

Program: `spikes/xdebug-dbgp` (standard library only). Setup: the test project in Docker
Desktop (FrankenPHP, PHP 8.5.13, Xdebug 3.5.3, `xdebug.client_host=host.docker.internal`),
Windows 11, PHPR's listener stand-in on the Windows host. Sequence: accept, read `init`,
`breakpoint_set` (line), `run`, `stack_get`, `context_get`, `run`.

- The sequence works as described. `run` answers `status="break"` with file URI and line when the
  breakpoint is hit, and `status="stopping"` at the end of the request.
- The `init` packet carries `fileuri` (the entry script, here `file:///app/public/index.php`),
  the PHP version, the engine version and `appid`. It does not name the host or the project.
- Strings come base64-encoded (`encoding="base64"`), the XML declares `iso-8859-1`; values are in
  CDATA. Objects list their properties with `children`, `numchildren` and `page`/`pagesize` (32),
  so large arrays and objects have to be fetched page by page.
- `stack_get` gives the frames `App\Cart->add`, `App\Api->addItem`, ... with `file:///app/...`
  URIs: the server's paths, not the project's.
- Time to a stopped request: 1.06 s from starting the listener to the connection, including the
  start of `curl`. Without a listener the request is not slower in a noticeable way (0.1 s).
- **Docker Desktop reaches a listener bound to `127.0.0.1`**: Xdebug in the container connects to
  `host.docker.internal`, and the connection arrives at the host from `127.0.0.1`.
- **WSL 2 (NAT mode, the default) does not reach `127.0.0.1` of Windows.** It does reach a
  listener bound to `0.0.0.0` at the gateway address of the distribution (`172.19.48.1` here, the
  `default via` of `ip route`); the connection arrives from the distribution's own address
  (`172.19.60.33`). With `networkingMode=mirrored` in `.wslconfig` loopback works in both
  directions; this was **not** tried.
- Xdebug itself inside WSL (PHP 8.5.13 and Xdebug 3.5.3 from a Nix devenv, with
  `xdebug.client_host` set to the gateway address) connected to the spike's listener on
  `0.0.0.0:9003` from `172.19.60.33`, stopped on a breakpoint and delivered stack and variables
  like the Docker and Windows runs. Windows PHP 8.5 with Xdebug connected to `127.0.0.1:9003`.
- Xdebug 3 reads `start_with_request` **only from an ini file**, not from `XDEBUG_CONFIG`. The
  test project's `docker-compose.yml` had it there and Xdebug silently did not connect; it is an
  ini file now.

## Decision

**Write an own DBGp client in a new crate `phpr-debug`**, in this shape:

- **Protocol layer** without UI and without async runtime: packet framing, XML parsing of the
  responses into typed values, and typed errors (`thiserror`). It is tested against recorded
  packets, including the ones of the spike.
- **Listener**: a thread per listener plus one thread per connection; they talk to the UI through
  channels, so the UI thread never blocks. Several connections at once (for example a request and
  a second one from the browser) are shown as separate sessions, as in PhpStorm.
- **Listening is explicit**: it starts with the toolbar button (and stops with it), never on
  project open, and the state is visible. Default port 9003 as in Xdebug; configurable.
- **Binding**: `127.0.0.1` by default, which covers Docker Desktop and local PHP. For WSL projects
  the listener binds `0.0.0.0` **only while listening**, because WSL 2 in NAT mode cannot reach
  the loopback address; PHPR then tells the user, and the Windows firewall prompt is expected.
  Under mirrored networking `127.0.0.1` is enough.
- **Who connected**: the peer address and the `init` data (entry script, PHP and Xdebug version)
  are shown in a dialog before a session is accepted, as PhpStorm's "Incoming Connection" dialog
  does (verify it in #187). Connections from addresses outside the machine, the WSL gateway
  network and Docker's networks are refused unless the user allows them.
- **Trusted projects only**: listening is offered only in a trusted project, because a debug
  connection lets the server read variables and, with `eval`, run code in the debugged process.
- **Path mapping** is a list of `server path = project path` per project, kept in the project's
  settings (the equivalent of `Settings | PHP | Servers`). It is applied to every file URI that
  comes from Xdebug and, reversed, to every breakpoint. When nothing is configured, PHPR proposes
  a mapping from the `init` packet: the project file with the same name as `fileuri`'s entry
  script, which gives `/app/public/index.php` ↔ `public/index.php` and so `/app` ↔ project root.
  An unmapped file is shown read-only from the server's path, with a hint.
- **Breakpoints** are stored per project with the project's paths and sent after the connection
  is up, before the first `run`.
- `docker-compose` handling, `ssh` tunnels and `Xdebug trigger` cookies/extensions are **not**
  part of this decision; the first version works with `start_with_request=yes` or a trigger the
  user sets up.

## Consequences

- Positive: no new runtime, full control over connections and the security prompts, one code path
  for local, Docker and WSL sessions.
- Negative: PHPR maintains a DBGp client, including Xdebug's quirks (base64 values, paging,
  `max_depth`/`max_children` settings, the `breakpoint_update` and `property_set` variants).
- Done in #187 and #243: listener, sessions, the connection prompt (`Incoming Connection From
  Xdebug`, with the request read from `$_SERVER`) and path mappings saved per project (see
  `docs/parity/debugging.md`).
- Open: `mirrored` networking; PHPR itself against a project opened from WSL (the spike was run
  without PHPR's UI); PHPR's own Windows firewall rule; several simultaneous sessions in the UI (#188).
- Follow-up: #187 builds the crate, listener and breakpoints; #188 the Debug tool window; #189
  expressions. Update the Xdebug note in the test project's documentation if one is added.
