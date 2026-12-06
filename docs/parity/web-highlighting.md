# JavaScript, TypeScript, HTML, CSS and YAML highlighting

Parity reference for ticket #182. Implementation: `crates/phpr-syntax` (`Language`, `Syntax`).
Color facts come from PhpStorm 2026.3 (`DefaultColorSchemesManager.xml`, `themes/Light.xml`); see
[php-highlighting.md](php-highlighting.md) for the method.

## Languages

| Language | Extensions | Grammar (license) |
|---|---|---|
| JavaScript, JSX | `js jsx mjs cjs` | tree-sitter-javascript (MIT) |
| TypeScript | `ts mts cts` | tree-sitter-typescript (MIT) |
| TSX | `tsx` | tree-sitter-typescript (MIT) |
| HTML | `html htm xhtml` | tree-sitter-html (MIT) |
| CSS | `css` | tree-sitter-css (MIT) |
| YAML | `yml yaml` | tree-sitter-yaml (MIT) |

Files with other extensions are shown as plain text (before, every file used the PHP grammar).

## Embedded languages

Each embedded language is parsed as its own tree over the same text (tree-sitter included
ranges) and re-parsed incrementally with the text:

- HTML between `?>` and `<?php` in PHP files.
- `<script>` (JavaScript; `lang="ts"` TypeScript, `lang="tsx"` TSX; data blocks such as
  `type="application/json"` are skipped) and `<style>` (CSS) in HTML, also inside PHP files.

## Styles

| PHPR group | Used for | Darcula | Light |
|---|---|---|---|
| `Tag` | HTML/CSS/JSX tag names, doctype | `#E8BF6A` (`HTML_TAG_NAME`) | `#0033B3` (keyword color) |
| `Attribute` | HTML/JSX attribute names, CSS pseudo and attribute selectors | `#BABABA` (`HTML_ATTRIBUTE_NAME`) | `#174AD4` (`DEFAULT_ATTRIBUTE`) |
| `AttributeValue` | HTML attribute values incl. quotes | `#A5C261` (`HTML_ATTRIBUTE_VALUE`) | `#067D17` (string color) |
| `Key` | YAML mapping keys | `#CC7832` (keyword color) | `#0033B3` (keyword color) |

All other groups reuse the PHP styles (`Keyword`, `String`, `Number`, `Comment`, `DocComment`,
`Constant`, `Variable`). Mappings: JS `this`, `super`, `true`, `false`, `null`, `undefined` are
keywords; YAML `true`/`false`/`null` are keywords; CSS colors and units use the number color;
CSS custom properties use the variable color.

## Not yet verified (plain text color)

- Light `HTML_TAG_NAME`, YAML key colors in both schemes, CSS property/class/id colors, JS/TS
  function, property and type colors, and HTML entity references (`HTML_ENTITY_REFERENCE`,
  Darcula `#6D9CBE`) are guesses or unimplemented; compare side by side with PhpStorm.
- Folding and syntax errors for these languages: #211. Completion and navigation: #207.
