
## Data derived from the IntelliJ Platform

The action IDs, action texts and descriptions, the default keymap, the structure of the main menu
and the colors of the Darcula and IntelliJ Light themes and color schemes in
`crates/phpr-keymap/data/`, `crates/phpr-ui/themes/` and `crates/phpr-syntax/src/theme.rs` were
read from the resources of the IntelliJ Platform (`ActionsBundle.properties`, `$default.xml`,
`PlatformActions.xml`, `darcula.theme.json`, `DefaultColorSchemesManager.xml` and related files),
which JetBrains publishes as open source software under the Apache License 2.0
(https://github.com/JetBrains/intellij-community). Copyright (C) JetBrains s.r.o. and
contributors. PHPR changed the format and left out or reworded entries that refer to JetBrains
services. See [docs/jetbrains-references.md](docs/jetbrains-references.md).

"PhpStorm", "IntelliJ", "JetBrains" and "Darcula" are names of JetBrains s.r.o. PHPR is not
affiliated with, endorsed by or sponsored by JetBrains.
