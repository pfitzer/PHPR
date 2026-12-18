# JavaScript, TypeScript, HTML, CSS, YAML, JSON and XML highlighting

Parity reference for tickets #182 and #319. Implementation: `crates/phpr-syntax` (`Language`, `Syntax`).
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
| SCSS | `scss` | cortexkit-tree-sitter-scss 1.0.1 (MIT; the MSVC build fix of tree-sitter-scss 1.0.0, which does not build on Windows) |
| Less | `less` | tree-sitter-less 1.0.0 (MIT) |
| Twig | `twig` (also `*.html.twig`) | tree-sitter-jinja-dialects 0.1.1 (MIT; Jinja2, Twig and Nunjucks) |
| YAML | `yml yaml` | tree-sitter-yaml (MIT) |
| JSON | `json jsonc geojson webmanifest` | tree-sitter-json 0.24.8 (MIT) |
| XML | `xml xsd xsl xslt svg plist xliff wsdl csproj` | tree-sitter-xml 0.7.0 (MIT) |

A file ending in `.dist` (`phpunit.xml.dist`, `composer.json.dist`) has the language of the extension before it. Files with other extensions are shown as plain text (before, every file used the PHP grammar).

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

## JSON and XML (ticket #319)

Colors from PhpStorm 2026.3 (`DefaultColorSchemesManager.xml`): `XML_TAG`, `XML_TAG_NAME` and
`XML_PROLOGUE` `#E8BF6A` (Darcula), `XML_ATTRIBUTE_NAME` `#BABABA`. They use the HTML groups.

- XML: tag names together with the brackets (`<phpunit`, `/>`, `</phpunit>`) and the prolog
  (`<?xml`, `?>`), processing instruction targets and `DOCTYPE` in the `Tag` group; attribute names
  (also `version` and `encoding` of the prolog) in `Attribute`; attribute values with their quotes in
  `AttributeValue`; comments. Text between tags stays plain.
- JSON (with `//` and `/* */` comments, JSONC): property keys use the `Property` group, which
  is the color of PhpStorm's `INSTANCE_FIELD` that `JSON.PROPERTY_KEY` falls back to (from IntelliJ's
  JSON highlighter, not verified side by side); strings, numbers, comments as everywhere;
  `true`, `false` and `null` the keyword color. Braces, brackets, commas and colons stay plain.

Not there: entity references (`XML_ENTITY_REFERENCE`, Darcula `#6D9CBE`), the color of CDATA,
valid and invalid escape sequences in JSON strings, JSON5, folding and syntax errors (the grammars
report errors, but the editor does not use them for these languages yet), completion and schemas.

## SCSS and Less (ticket #208)

Highlighted like CSS (same colors, the CSS query is the base) plus: `//` comments, `$variable`
(SCSS) and `@variable` (Less) in the variable color, mixin and function names, and the SCSS
directives (`@mixin`, `@include`, `@use`, `@function`, `@each`, ...) and Less `@import` as keywords.
Folding of blocks works. **No syntax errors are reported** for these two languages: the grammars
fail on valid code (SCSS `@extend %placeholder` and `@each $i in 1, 2`, Less `@b: 2` parameter
defaults, `~"escape"`, `when` guards), which would mark correct files. Variable colors for SCSS
and Less are not verified against PhpStorm (`CSS.VARIABLE`, `LESS_VARIABLE`). No completion for
SCSS and Less (CSS completion would offer properties in nested selector positions).

## Twig (ticket #210)

The Twig grammar covers `{{ }}`, `{% %}`, `{# #}` including the whitespace control markers. The
text between the Twig tags (everything that is not Twig, also inside `{% block %}` and
`{% if %}` bodies) is parsed as HTML over the same text, so tags, attributes and `<script>` and
`<style>` blocks are colored. Colors: delimiters (`{{`, `{%`, `}}`, `%}`) use the `PhpTag` group
(plain until verified, like `<?php`); keywords (`for`, `if`, `extends`, `block`, `and`, `true`,
...) the keyword color; strings, numbers, comments as everywhere; filters and functions the
`Function` group; member names the `Property` group. Delimiters of a `{# #}` comment are part of
the comment.

No syntax errors and no folding for Twig: the grammar fails on valid input (observed:
`{% include 'a.twig' with {a: 1} only %}`), and Twig's block structure folds are not implemented.
Not verified against PhpStorm: the delimiter colors (`TWIG_*` entries of its color scheme) and
which names it treats as built-in. No completion.

## HTML in template literals (ticket #424)

PhpStorm injects HTML into the template literals of JavaScript and TypeScript (language injection
`HTML` for template strings that look like HTML). PHPR does the same for `.js`, `.jsx`, `.mjs`,
`.cjs`, `.ts` and `.tsx`, in the editor and in diffs:

- A literal is HTML if it is tagged with the function name `html`, follows a `/* html */` comment, or its
  text starts with a tag (`<div`, `</p>`, `<!--`) and has a `>` after it. Text with a `<` that does
  not open a tag (`1 < 2`, SQL, plain sentences) is left alone.
- The `${...}` expressions are cut out of the HTML and stay JavaScript; the rest of the literal is
  parsed as HTML (tags, attribute names, values, comments) over the string color.
- Every literal is its own HTML layer, so an unclosed tag in one literal does not reach the next.
  At most 256 literals per file get a layer.
- A `<script>` or `<style>` inside such a literal gets its language as in an HTML file.
- Not covered: other injections (SQL, `css` tagged templates, regular expressions).

## Not yet verified (plain text color)

- Light `HTML_TAG_NAME`, YAML key colors in both schemes, CSS property/class/id colors, JS/TS
  function, property and type colors, and HTML entity references (`HTML_ENTITY_REFERENCE`,
  Darcula `#6D9CBE`) are guesses or unimplemented; compare side by side with PhpStorm.
- Folding and syntax errors for these languages: #211. Completion and navigation: #207.
