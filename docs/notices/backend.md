
## Language server backend

The default backend of the PHP intelligence (ADR 0002) is shipped next to the `phpr` executable.
It is built from the pinned sources by `scripts/backend.sh` (version and dependency versions in
`backend/Cargo.toml` and `backend/Cargo.lock`).

- **PHPantom (`phpantom_lsp`)**, Copyright (c) 2026 PHPantom Contributors
  (https://github.com/PHPantom-dev/phpantom_lsp), licensed under the MIT License. Its license
  text is included below with the crates it is built from.
- **phpstorm-stubs** (https://github.com/JetBrains/phpstorm-stubs), pinned in the `stubs.lock` of
  `phpantom_lsp` and embedded in its binary: stubs for the PHP standard library and extensions,
  Copyright JetBrains s.r.o. and contributors, licensed under the Apache License 2.0 (text below).
  The stubs contain material by the PHP Documentation Group, licensed under the Creative Commons
  Attribution 3.0 license (CC-BY 3.0, https://creativecommons.org/licenses/by/3.0/): the
  documentation comments are taken from the PHP manual (https://www.php.net/manual/), (c) the PHP
  Documentation Group. They are used unchanged by the backend for hover and completion
  documentation.
