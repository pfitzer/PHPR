# ADR 0010: Docker projects run their tools in the container, the code stays on the host

- Status: **Accepted** (2026-12-17), implemented with #388 to #393 (see "As built")
- Ticket: #302
- Date: 2026-12-17

## Context

ADR 0003 made WSL a place where a project can run and left Docker "(Compose, DDEV) as a later,
separate decision". The New Project dialog (#88) offers Local and WSL; #302 asks for Docker as the
third target. The question the ADR 0003 raises is how a project in a container is **read, watched
and run**.

What exists that Docker work can build on:

- `phpr_project::PhpInterpreter` runs `php` for a local project or for a WSL distribution
  (#91, #329) and turns paths of the other side into local paths (`local_paths_in`).
- The Xdebug client (ADR 0007) already maps server paths to local ones (`Path Mappings`) and was
  measured against PHP in Docker Desktop with `xdebug.client_host=host.docker.internal`.
- The language server needs no PHP and no project environment, only the files (ADR 0003).
- Projects must be trusted before anything of the project is run (trust dialog).

How PhpStorm does it (to be compared side by side in the parity doc of the implementing ticket):
Docker and Docker Compose are **remote PHP interpreters** (`Settings | PHP | CLI Interpreter`).
The project stays on the host, the folder is mounted into the container, and a path mapping
translates between the two. Run, PHPUnit, Composer and the debugger use that interpreter. The
Terminal can open a shell in a service.

## Measurement

Docker Desktop 29.10.1 (Compose v5.8.1) on Windows 11, `php:8.3-cli-alpine`, a one-line script in
a folder bind-mounted at `/app`; wall time of one invocation of `php t.php`.

| How PHP is started | Time |
|---|---|
| `docker run --rm -v <dir>:/app -w /app <image> php t.php` | 2.13 s, 4.97 s, 0.74 s (first runs, then warm) |
| `docker exec -w /app <running container> php t.php` | 0.19 s, 0.16 s, 0.16 s |

- A change of a file on the host is seen at once in the container (the bind mount is the same
  file; `exec after host edit` printed the new output).
- PHP reports container paths (`__FILE__` is `/app/t.php`), so output with paths needs the mapping.
- The container process ran as root (`id -u` is `0`); files it writes into the mount get the
  owner Docker Desktop assigns on the host.

Not measured: Docker on Linux (bind mounts keep the host uid), a Compose service with a build
step, a remote Docker context, a project whose files live only in a named volume.

## Options

1. **Interpreter in the container, files on the host.** Run PHP and the project tools with
   `docker compose exec` / `run` (or `docker exec` / `run` for a plain container or image) and map
   paths. Reading, watching, indexing and the language server stay local and unchanged.
2. **The project lives in the container** (a volume, a Dev Container). Backend, watcher and
   terminal run inside, as ADR 0003 does for WSL; the files are read through `docker exec` or
   `docker cp`. Works without a host copy, but needs a Linux backend and a watcher helper in
   every container, a transport for file contents, and path handling for every feature.
3. **Both**, in this order.

## Decision

Option 1 first; option 2 only if a ticket shows that people need it.

- **Docker is a property of the project**, next to Local and WSL (`CodeLocation`): the project
  folder is a local folder; the project settings say which container runs its tools. The New
  Project dialog's third target asks for the container: a **Compose service** (listed with
  `docker compose config --services` in the project folder), a **running container**, or an
  **image** (started per command with the folder mounted at its workdir).
- **Start:** a Compose service or a running container is used with `exec -T -w <workdir>` (0.16 s);
  if it is not running, `compose run --rm -T` starts a one-off container (0.7 s and more). An
  image is `run --rm -v <folder>:<workdir> -w <workdir>`. PHPR does not start long-lived
  containers on its own.
- **Path mapping:** the project folder maps to the workdir of the container. For Compose the
  mount is read from `docker compose config --format json` (the bind mount whose source is the
  project folder); otherwise the dialog asks. The mapping is the one of ADR 0007's `Path
  Mappings`, so Run, PHPUnit, Composer and Xdebug share it.
- **`PhpInterpreter` gets a third place** (Local, Wsl, Docker) with the same `detect()`,
  `run()` and `local_paths_in()`; features do not learn what Docker is.
- **The language server, the file watcher and the index stay on the host.** They only need the
  files, which are on the host. A `vendor/` directory that exists only inside the container
  (anonymous volume) is not indexed; the dialog warns when the Compose file mounts a volume over
  it.
- **The Docker CLI is the interface**: no Docker API client and no new dependency. The CLI honors
  `docker context`, so remote hosts need no extra work, but a project on a remote host has no
  bind mount to the local files and is not supported (it fails the mount check).
- **Windows with Docker Desktop:** the Windows folder is mounted as is (measured). A WSL project
  uses the `docker` of its distribution through the login shell (`wsl_shell`), so a WSL project
  can also be a Docker project.
- **Trust:** `docker` runs what the Compose file says, so it is started only for trusted projects.
- **Failures are named:** `docker` not installed, the daemon not running, the service not found,
  the folder not mounted (`InterpreterError` variants, not "PHP is missing").
- **Terminal:** a shell in the container (`docker compose exec <service> sh`) is a separate
  ticket after the interpreter; the terminal design is ADR 0005.
- **Out of scope:** DDEV, Lando, Dev Containers (`devcontainer.json`) and Kubernetes. DDEV and
  Lando are Compose projects with a wrapper and may work as Compose services; this is not promised.

## Consequences

- Positive: the part that is slow and fragile across the boundary (files, watching, indexing)
  never crosses it; only commands do, and those are the same ones PhpStorm sends. Run, Test and
  Debug get Docker through one abstraction.
- Negative: the host needs the project files and the dependencies in them (`vendor/`); a project
  that is only a Docker volume is not supported. Output containing container paths depends on the
  mapping being right. Each command costs at least 0.16 s; `run` costs seconds on a cold start.
- Resolved in #393: Xdebug's `client_host` is `host.docker.internal`, passed as a PHP option of the
  run and shown in the command line of the Run window. PHPR does not write it into the user's
  Compose file; on Linux the container needs `host-gateway` there.
- Open: whether `docker compose exec` of a stopped project should offer to start it
  (`compose up -d`); what happens with several mounts of the project.

## As built

The decision held. What the implementation does differently or adds:

- **No `CodeLocation::Docker`.** `Location` stays derived from the path (Local, Wsl). The container
  is a setting of the project: `Settings::docker`, by `project_key`, in the user's `settings.json`
  and never in a file of the project (#388).
- **`PhpInterpreter` has an optional Docker part, not a third `Location`.** `for_docker`,
  `for_docker_with` and `for_docker_in` build it from the target, the answer of `is_running`, and
  the trust of the project. `exec` is used for a service or container that runs, `run --rm` for a
  stopped service and for an image. A stopped plain container is **not** started: the error says
  to start it (#389).
- **Which start applies is asked first**, with `docker compose ps --status running` or `docker
  inspect`, off the UI thread. That is the reason why the interpreter is built in a background
  task in the Run window.
- **The folder in the container** is read from the bind mounts (`docker compose config --format
  json`, `docker inspect`), including the `/run/desktop/mnt/host/c/...` form of Docker Desktop. A
  folder the container does not mount is refused. A volume over a folder inside it (`/app/vendor`)
  is a warning. The dialog has no text field for the folder, so an image always gets `/app`; the
  Settings page has a field and a `Detect` button (#390, #391).
- **The mapping is the one of the interpreter** (project folder <-> its folder in the container).
  The debugger gets it as its launch mapping, in front of the user's `Path Mappings` of ADR 0007,
  which still apply as well (#393).
- **A working folder inside the project is the same folder in the container** (`-w /app/tools`).
- **Xdebug:** `client_host` is `host.docker.internal`, passed as a PHP option of the run and shown
  in the command line of the Run window. PHPR does not write it into the user's Compose file; on
  Linux the container needs `host.docker.internal:host-gateway` there. The listener stays on
  `127.0.0.1`, which Docker Desktop reaches (ADR 0007).
- **Terminal:** the shell menu of a Docker project has a `Docker` entry (`compose exec`, `exec
  -it`, `run --rm -it -v`; bash if present, else `sh`). The default `Local` tab stays the shell of
  the host (#392).
- **Windows:** a pseudo terminal must start `docker.exe`; it finds the extensionless script
  `docker` of Docker Desktop otherwise.
- **Settings:** the container is chosen on a page `Docker` of its own, not on the `PHP` page,
  because PHPR has no list of interpreters yet.

### Verified and not verified

Verified against Docker Desktop on Windows with `php:8.3-cli-alpine`: PHP in an image and in a
running container with a bind mount, the mount lookup, and an interactive shell in a pseudo
terminal. Everything else (the dialogs, Run, Debug options, the menu) is tested against a stand-in
`docker`.

Not verified: a real Xdebug in a container, Docker on Linux, a remote Docker context, a Compose
service with a build step, a WSL project together with Docker.

## Follow-up tickets

All done.

1. #388 (PR #395): the setting for the container; detection of Compose services, containers and
   images through the CLI, with typed errors.
2. #389 (PR #397): `PhpInterpreter` for Docker: exec/run, the path mapping and its detection.
3. #390 (PR #398): New Project dialog, the third target and the mount check.
4. #391 (PR #399): Settings dialog, the container of an existing project, `Detect` and `Test`.
5. #392 (PR #400): Terminal, a shell in the container.
6. #393 (PR #401): Run, tests and Debug in the container, `client_host` and the mapping.
