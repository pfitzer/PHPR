# References to JetBrains and PhpStorm

Review for ticket #228 before the repository is made public. It records what PHPR takes from
PhpStorm and the IntelliJ Platform, under which terms, and what was changed. **It is an inventory
of what was checked, not legal advice**; the open questions at the end are for the maintainer and,
if wanted, a lawyer.

## 1. Data taken from PhpStorm 2026.3

PHPR was developed against a local PhpStorm installation as the behavior reference. Only data was
read, never code (see "Clean-room rule" in `CONTRIBUTING.md`).

| Data in PHPR | Read from | Where it is | Terms |
|---|---|---|---|
| Action IDs, texts, descriptions (385 actions) | `messages/ActionsBundle.properties` | `crates/phpr-keymap/data/actions.json` | Apache-2.0 (IntelliJ Platform, public repository) |
| Default keymap (shortcuts) | `keymaps/$default.xml` | `crates/phpr-keymap/data/default-keymap.json` | Apache-2.0 |
| Structure of the main menu | `PlatformActions.xml`, `LangActions.xml`, `ExecutionActions.xml` | `crates/phpr-keymap/data/main-menu.json` | Apache-2.0 (the first two names were not found by path in the public repository; the structure itself is the product's visible menu) |
| UI theme colors (Darcula, IntelliJ Light) | `darcula.theme.json`, `intellijlaf.theme.json`, `Light.xml` | `crates/phpr-ui/themes/*.json` | Apache-2.0 |
| Editor color scheme defaults (keyword, string, number, comment colors) | `DefaultColorSchemesManager.xml` | `crates/phpr-syntax/src/theme.rs` | Apache-2.0 |
| PHP colors (`PHP_VAR`, `PHP_CONSTANT`) and web-language colors (HTML tag and attribute names, ...) | `PhpDefault.xml`, `PhpDarcula.xml`, scheme files of the HTML/JS plugins | `crates/phpr-syntax/src/theme.rs` | **PHP and web plugins are not part of the open source repository.** Only about ten individual color values (facts about default colors) were read; no file, text or structure was copied |
| Behavior notes (what a dialog or shortcut does) | observation of the running product and its documentation | `docs/parity/*.md` | own words |

Evidence for the Apache-2.0 column: the public repository `JetBrains/intellij-community` contains
`keymaps/$default.xml`, `messages/ActionsBundle.properties`, `themes/darcula.theme.json` and
`DefaultColorSchemesManager.xml` (checked 2026-12-06), and its `LICENSE.txt` ("JetBrains Open-Source
Build Terms") states that the open-source builds consist of software subject to the Apache 2.0
license. The files carry no per-file license headers. PhpStorm itself is proprietary; this review
could not check which texts of the installed product's bundles come from the open repository and
which from closed plugins. `actions.json` was built from the platform bundle only.

**Consequences, done in this change:**

- Apache-2.0 asks to keep notices when derived data is redistributed: a notice was added
  (`docs/notices/intellij-platform.md`, part of `THIRD_PARTY_NOTICES.md`).
- Entries that point to JetBrains services were removed from the Help menu and the action data
  (`Help.JetBrainsTV` "Product on YouTube", `TechnicalSupport` "Contact Support on the JetBrains
  website", `Help.KeymapReference` the JetBrains keymap PDF). `ReportProblem` now says "in the PHPR
  issue tracker". They would have sent users of PHPR to JetBrains.

## 2. Use of the names

| Where | What | Assessment |
|---|---|---|
| README, docs | "PhpStorm" to say what PHPR reimplements and compares to | Descriptive use of a name to say what a product is compatible with. The README states: not affiliated, endorsed or sponsored; the names are trademarks of JetBrains s.r.o. |
| README, docs, settings | Theme names "Darcula" and "IntelliJ Light" | Names of JetBrains' themes, used to say which look PHPR follows. User-visible theme names in PHPR are "Darcula" and "Light"; "IntelliJ Light" only appears in docs and the README |
| UI strings | no "PhpStorm", "IntelliJ" or "JetBrains" in user-visible text (checked all string literals in `crates/`), the window title is "PHPR" | ok |
| Action IDs (`GotoAction`, `SaveAll`, ...) | identical to the IDs of PhpStorm | Functional identifiers needed for keymap compatibility |
| Code comments and tests | "PhpStorm" in comments such as "like PhpStorm" | ok |
| Product name "PHPR" | not a JetBrains name; it is a short form of "PHP" plus "R" (Rust) | The maintainer should check that it does not collide with an existing PHP tool or trademark (not searched here) |

## 3. Bundled assets

| Asset | License | Status |
|---|---|---|
| JetBrains Mono 2.304 (4 `.ttf` files) | SIL Open Font License 1.1 | `OFL.txt` is next to the fonts, the notice is in `THIRD_PARTY_NOTICES.md`; the fonts are unmodified. The name appears in the UI as the font family |
| Lucide icons 1.43.0 | ISC (some MIT) | texts in `docs/notices/LICENSE-LUCIDE`; JetBrains icons are not used (`docs/parity/icons.md`) |
| `@vscode/web-custom-data` names | MIT | `docs/notices/web-data.md` |
| Application icon / logo | not there yet | #184: must not look like a JetBrains icon or use its colors and shapes |

## 4. Look and feel

PHPR aims at the same look and keymap. The icons, the logo and all code are its own; layout,
colors and behavior follow what any user can see. Whether the overall appearance of a user
interface can be protected as trade dress or by design rights is a legal question that was not
analyzed here.

## 5. Open questions for the maintainer (or a lawyer)

1. Is the reuse of the Apache-2.0 data of the IntelliJ Platform (texts, shortcuts, colors) with the
   added notice enough? The license allows it; the open point is whether every file of the
   installed product that was read is in fact under it.
2. Is the descriptive use of "PhpStorm", "IntelliJ" and "Darcula" acceptable in the README, docs
   and the text "same look and feel"?
3. Does the goal "same look and feel as a commercial product" need more than the disclaimer?
4. Does the name "PHPR" need a trademark search?

The maintainer decides whether to ask a lawyer; this document lists what was checked so that the
question can be put precisely. Nothing else needs to be changed for publishing as an alpha unless
the answers say so.
