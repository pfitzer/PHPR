# ADR 0005: Terminal emulation and pseudo terminals

- Status: Accepted
- Ticket: #134
- Date: 2026-12-05

## Context

The Terminal tool window (#135, #136, #137, #90) needs two things: a **pseudo terminal** that runs
a shell as if on a terminal, and an **emulator** that turns the shell's output (text and control
sequences) into a screen of cells. The shell starts in the project directory; for WSL projects it
is the shell of the distribution. PHPR draws the screen itself with GPUI.

## Options considered

- Emulator: `alacritty_terminal` 0.26 (the core of the Alacritty terminal, Apache-2.0) or `vt100`
  0.18 (a small parser and screen, MIT).
- Pseudo terminal: `portable-pty` 0.9 (from WezTerm, MIT; ConPTY on Windows). `alacritty_terminal`
  also contains its own pseudo terminal module, which was **not** tried.
- Writing an emulator was not considered: the control sequences are too many.

### Measurements

Program: `spikes/terminal`, Windows 11, release build, 80×24 then 100×30. Shells: Windows
PowerShell, PowerShell 7, bash in Ubuntu 24.04 through `wsl.exe`, `cmd.exe`.

Through `portable-pty`, with **both** emulators:

| Check | Windows PowerShell | PowerShell 7 | bash in WSL |
|---|---|---|---|
| Starts in a directory with spaces | yes | yes | yes |
| Colors, umlauts, wide characters | yes | yes | yes |
| A resize reaches the program | yes | yes | yes |
| `vim` and `htop`: full screen on and off | | | yes, screens identical line by line |

- First prompt: 0.1 to 1.0 s.
- Windows PowerShell started in a `\\wsl.localhost` directory works.
- `cmd.exe` started there does not: it falls back to `C:\Windows`. `pushd` with the path works, it
  maps a temporary drive letter.
- Killing the WSL shell with a running `sleep` left no process in the distribution.

| | `alacritty_terminal` | `vt100` |
|---|---|---|
| Parsing plain lines | 50 to 67 MB/s | 10 to 12 MB/s |
| Parsing colored lines | 37 to 39 MB/s | 27 to 29 MB/s |
| Crates added (normal and build) | 43 | 16 |

Both are far faster than what arrives: 300,000 lines (2.3 MB) took 1.3 s through the pseudo
terminal, so ConPTY and `wsl.exe` set the pace.

Programs and ConPTY ask the terminal questions (such as the cursor position) and wait.
`alacritty_terminal` produces the answers and hands them to the application to write back; the
spike used them for both emulators. With `vt100` PHPR would have to build the answers itself.

Beyond what was measured, `alacritty_terminal` brings parts a terminal tool window needs and
`vt100` lacks: selection, search in the scrollback and the modes for mouse reporting and bracketed
paste.

## Decision

**`alacritty_terminal` as emulator and `portable-pty` for the pseudo terminal**, behind a
new crate `phpr-terminal` without UI code.

- The crate owns the process, a reader thread and the screen; the UI takes snapshots of the visible
  cells and sends input. Nothing blocks the UI thread, and redraws are limited to the frame rate,
  however fast output arrives.
- Drawing is a GPUI element like the editor view: a monospace grid, one shaped run per line and
  color, with JetBrains Mono and the theme's terminal colors.
- Keys: the terminal has its own key context. PHPR translates keys into the byte sequences itself
  (the libraries do not do that). As in PhpStorm, IDE shortcuts keep working only for a small
  documented set; everything else goes to the shell.
- For WSL projects the shell is started with `wsl.exe -d <distro> --cd <linux path> --exec
  <shell>`, never another distribution. `cmd.exe` for such a project is started with `pushd`.
- The versions are pinned exactly; `alacritty_terminal` changes its API between releases.

## Consequences

- Positive: a mature emulator with the features of a real terminal; one code path for Windows,
  WSL and Linux shells.
- Negative: more dependencies than `vt100`; keyboard and mouse encoding, selection drawing and
  rendering are PHPR's work.
- Settled in #137: `pushd`'s drive letter **does** stay behind when the terminal is killed, so
  Command Prompt is not offered for WSL projects instead of being started with `pushd`.
- Open: the exact set of
  IDE shortcuts that stay active in the terminal (#135).

## Not measured

Drawing in GPUI (no rendering spike), keyboard encoding, mouse reporting, Linux and macOS, and
very long sessions (memory of the scrollback).
