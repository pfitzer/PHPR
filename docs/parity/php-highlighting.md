# PHP syntax highlighting

Parity reference for ticket #7. Implementation: `crates/phpr-syntax` (`PhpSyntax`, `SyntaxWorker`,
`SyntaxTheme`).

## Reference

- Product: PhpStorm 2026.3 (build 263.7307.352), Windows.
- Where: Settings | Editor | Color Scheme | PHP (and *Language Defaults*).
- Source of the values: the color scheme resources shipped with the product, read locally:
  - `DefaultColorSchemesManager.xml` (platform): schemes `Default` (classic light) and `Darcula`;
    language defaults `DEFAULT_*`.
  - `themes/Light.xml` (platform): scheme `IntelliJ Light` (parent `Default`), the editor scheme of
    the *IntelliJ Light* UI theme. **PHPR's Light theme uses this scheme.**
  - `colorScheme/PhpDefault.xml` and `colorScheme/PhpDarcula.xml` (PHP plugin): `PHP_*` entries.
- Only color/font facts were taken; no JetBrains code, icons or fonts are copied.

A child scheme entry replaces the parent's entry completely (so Darcula keywords are not bold even
though `Default` keywords are).

## Verified styles

| PHPR group | PhpStorm entry | Darcula | Light (`IntelliJ Light`) |
|---|---|---|---|
| `Keyword` | `DEFAULT_KEYWORD` | `#CC7832` | `#0033B3` |
| `String` | `DEFAULT_STRING` | `#6A8759` | `#067D17` |
| `Number` | `DEFAULT_NUMBER` | `#6897BB` | `#1750EB` |
| `Comment` | `DEFAULT_LINE_COMMENT` / `DEFAULT_BLOCK_COMMENT` | `#808080` | `#8C8C8C` italic |
| `DocComment` | `DEFAULT_DOC_COMMENT` | `#629755` italic | `#8C8C8C` italic |
| `Variable` | `PHP_VAR` | `#9876AA` | `#660000` |
| `Constant` | `PHP_CONSTANT` (Darcula) / `DEFAULT_CONSTANT` (Light) | `#9876AA` italic | `#871094` italic |
| default text | `TEXT` | `#A9B7C6` | `#080808` |

`Constant` in the Light scheme: `PhpDefault.xml` has no `PHP_CONSTANT` entry; the value is the
`DEFAULT_CONSTANT` of `IntelliJ Light`, assuming `PHP_CONSTANT` falls back to it. `Variable` (`PHP_VAR`,
`#660000`) comes from `PhpDefault.xml`, which `IntelliJ Light` inherits through its parent `Default`.

Note: hex values in the scheme XML omit leading zeros (`33b3` is `#0033B3`).

Correction (ticket #5): the first version of this table used the classic `Default` scheme
(keyword `#000080` bold, string `#008000` bold, ...) for Light; it was replaced by `IntelliJ Light`.

## Token mapping

tree-sitter-php 0.25.2 `highlights.scm` captures are mapped to groups (`HighlightGroup::from_capture`):

| Capture | Group |
|---|---|
| `keyword` | `Keyword` |
| `string` | `String` |
| `number` | `Number` |
| `comment` (text starts with `/**` but not `/**/`) | `DocComment` |
| `comment` (otherwise) | `Comment` |
| `variable`, `variable.builtin` | `Variable` |
| `constant` | `Constant` |
| `constant.builtin` | `BuiltinConstant` |
| `type`, `type.builtin`, `module`, `module.builtin`, `constructor` | `Type` |
| `function`, `function.method`, `function.builtin` | `Function` |
| `property` | `Property` |
| `tag` (`<?php`, `?>`) | `PhpTag` |

Where captures nest, the innermost wins; ties go to the earlier query pattern.

## Not yet verified (plain text color for now)

The scheme files do not show which entry PhpStorm applies to these, so they use the plain text
color instead of a guess. Verify by side-by-side screenshots of the same PHP file in PhpStorm and
PHPR, then add the values:

- `BuiltinConstant` (`true`, `false`, `null`, `__LINE__`)
- `Type` (class, interface, builtin type and namespace names)
- `Function` (declarations and calls; `DEFAULT_FUNCTION_DECLARATION` is `#FFC66D` in Darcula but
  it is unknown whether the PHP plugin uses it)
- `Property`
- `PhpTag` (`<?php`, `?>`)

## Known gaps

- PHPDoc tags (`@param`, `@return`), string escapes (`\n`) and `{$var}` interpolation boundaries
  are not distinguished from the surrounding comment/string.
- Semantic highlighting (parameters, reassigned variables, deprecated symbols) needs symbol
  resolution and belongs to `phpr-index`.
- The upstream query does not capture class names in declarations (`class A extends B`).
- Inline HTML (outside `<?php ... ?>`) is parsed but not highlighted; HTML/CSS/JS injection is a
  separate ticket.
- PhpStorm 2026.3 uses the *New UI* schemes (`Dark`, `Light`, files `expUI_darkScheme.xml` and
  `expUI_lightScheme.xml`) by default. Decision (maintainer, 2026-12-02, ticket #5): PHPR keeps the
  classic `Darcula` and `Darcula` and `IntelliJ Light` schemes documented here.

## Behavior

- Highlights are requested for a byte range (the visible lines) and returned as sorted,
  non-overlapping spans.
- Edits reparse incrementally (tree-sitter reuses unchanged subtrees); parsing and highlight
  queries run on a background thread (`SyntaxWorker`). The UI discards responses whose
  `revision` is older than the displayed text.
- Offsets are UTF-8 byte offsets. Converting from/to `phpr-editor` char offsets happens in the
  editor integration (#6).
