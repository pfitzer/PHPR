# PHPR

PHPR is an open source re-implementation of the [PhpStorm](https://www.jetbrains.com/phpstorm/) IDE
in Rust. The goal is the same look and feel, the same default keymap and the same features, on a
native, fast code base.

> **Status: early development.** PHPR can open a main window with the PhpStorm layout and themes
> (Darcula and IntelliJ Light), but it cannot edit files yet. Follow the
> [roadmap epics](https://github.com/pfitzer/PHPR/issues?q=is%3Aissue+label%3Aepic) for progress.

PHPR is not affiliated with, endorsed by or sponsored by JetBrains s.r.o. "PhpStorm" and "JetBrains"
are trademarks of JetBrains s.r.o. PHPR does not ship JetBrains logos or icons.

| Darcula | IntelliJ Light |
|---|---|
| ![Darcula](docs/parity/images/main-window-darcula.png) | ![IntelliJ Light](docs/parity/images/main-window-light.png) |

## Building and running

Requirements: the current stable Rust toolchain (see `rust-version` in `Cargo.toml`).

- **Windows:** MSVC build tools (Visual Studio Build Tools) only.
- **Linux:** system packages for GPUI, see [docs/development.md](docs/development.md#system-libraries).
- macOS is not supported yet.

```
cargo run                      # opens the main window (Darcula)
cargo run -- --theme light     # IntelliJ Light; also PHPR_THEME=light
PHPR_LOG=debug cargo run       # log filter
```

## Project layout

PHPR is a Cargo workspace:

| Crate | Responsibility |
|---|---|
| `phpr-app` | Binary `phpr`: startup, command line, logging |
| `phpr-ui` | Windowing, theming, widgets (GPUI), PhpStorm look and feel |
| `phpr-editor` | Text buffer (rope), selections, undo/redo |
| `phpr-syntax` | PHP parsing and highlighting (tree-sitter) |
| `phpr-keymap` | Action system and the PhpStorm default keymap |
| `phpr-settings` | Settings storage, window state, recent projects |
| `phpr-project` | Project model |

Design decisions are recorded as [ADRs](docs/adr/), measured PhpStorm reference behavior in
[docs/parity](docs/parity/), and performance numbers in [docs/benchmarks](docs/benchmarks/).

## Contributing

Every change starts with an issue. Please read [CONTRIBUTING.md](CONTRIBUTING.md) and the
[Code of Conduct](CODE_OF_CONDUCT.md). Report security problems as described in
[SECURITY.md](SECURITY.md).

## License

PHPR is licensed under the [Apache License 2.0](LICENSE). Third-party licenses are listed in
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md). The bundled JetBrains Mono font is licensed under
the SIL Open Font License 1.1.
