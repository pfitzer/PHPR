# PHP syntax highlighting

Parity reference for ticket #7. Implementation: `crates/phpr-syntax` (`PhpSyntax`, `SyntaxWorker`,
`SyntaxTheme`).

## Reference

- Product: PhpStorm 2026.3 (build 263.7307.352), Windows.
- Where: Settings | Editor | Color Scheme | PHP (and *Language Defaults*).
- Source of the values: the color scheme resources shipped with the product, read locally:
  - `DefaultColorSchemesManager.xml` (platform): schemes `Default` (the classic light scheme,
    "IntelliJ Light" editor colors) and `Darcula`; language defaults `DEFAULT_*`.
  - `colorScheme/PhpDefault.xml` and `colorScheme/PhpDarcula.xml` (PHP plugin): `PHP_*` entries.
- Only color/font facts were taken; no JetBrains code, icons or fonts are copied.

A child scheme entry replaces the parent's entry completely (so Darcula keywords are not bold even
though `Default` keywords are).

## Verified styles

| PHPR group | PhpStorm entry | Darcula | Light (`Default`) |
|---|---|---|---|
| `Keyword` | `DEFAULT_KEYWORD` | `#CC7832` | `#000080` bold |
| `String` | `DEFAULT_STRING` | `#6A8759` | `#008000` bold |
| `Number` | `DEFAULT_NUMBER` | `#6897BB` | `#0000FF` |
| `Comment` | `DEFAULT_LINE_COMMENT` / `DEFAULT_BLOCK_COMMENT` | `#808080` | `#808080` italic |
| `DocComment` | `DEFAULT_DOC_COMMENT` | `#629755` italic | `#808080` italic |
| `Variable` | `PHP_VAR` | `#9876AA` | `#660000` |
| `Constant` | `PHP_CONSTANT` (Darcula) / `DEFAULT_CONSTANT` (Light) | `#9876AA` italic | `#660E7A` bold italic |
| default text | `TEXT` / `DEFAULT_IDENTIFIER` | `#A9B7C6` | `#000000` |

`Constant` in the Light scheme: `PhpDefault.xml` has no `PHP_CONSTANT` entry; the value is the
language default `DEFAULT_CONSTANT`, assuming `PHP_CONSTANT` falls back to it.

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
  `expUI_lightScheme.xml`) by default. This ticket follows the classic `Darcula` / `Default`
  schemes named in tickets #5 and #7; whether to base the default themes on the New UI schemes is
  an open decision for #5.

## Behavior

- Highlights are requested for a byte range (the visible lines) and returned as sorted,
  non-overlapping spans.
- Edits reparse incrementally (tree-sitter reuses unchanged subtrees); parsing and highlight
  queries run on a background thread (`SyntaxWorker`). The UI discards responses whose
  `revision` is older than the displayed text.
- Offsets are UTF-8 byte offsets. Converting from/to `phpr-editor` char offsets happens in the
  editor integration (#6).
