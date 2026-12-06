# HTML and CSS completion

Ticket: #216, ADR 0006. Implementation: `phpr_syntax::complete_web` (context from the text before
the caret, data from `crates/phpr-syntax/data/`), wired in `window/intelligence.rs`
(`EditorView::web_completion`). No server is involved.

## PhpStorm reference

`Code | Code Completion | Basic` (`Ctrl+Space`) offers tag and attribute names, attribute values,
CSS properties and values, at-rules and pseudo classes in HTML and CSS files and in `<style>`
blocks and `style` attributes. Not compared side by side with a running PhpStorm (the list order,
the inserted text and the extra items below are from memory of its behavior).

## Behavior in PHPR

- HTML: tag names after `<` (and `</`, without void elements), attribute names of the tag plus the
  global attributes (inserted as `name=""` with the caret between the quotes, as `name` if an `=`
  follows), values of attributes that have a fixed set (`type`, `target`, ...).
- CSS (`.css`, `<style>` and `style="..."`): property names (inserted as `name: ;`, the caret
  before `;`), values of the property plus `inherit initial revert unset` and, for color
  properties, the named colors, at-rules after `@`, pseudo classes after `:`, pseudo elements
  after `::`, tag names in selectors. Rules inside `@media` and the like are selectors again.
- Nothing is offered in text content, comments, strings, function arguments, `<script>` blocks,
  class and id selectors.
- The popup, keys, narrowing and "No suggestions" are those of
  [code-completion.md](code-completion.md). The list is sorted alphabetically.

## Known deviations

- No ranking by popularity (PhpStorm puts common items first), no documentation or browser
  support in the list, no icons.
- Class names, ids and `id` references of the project are not offered; no color preview.
- `<style>` content is found by text search for `<style` and `</style>`, so a PHP file with HTML
  gets no CSS completion (only `.html`/`.htm`/`.xhtml` files and `.css`).
- A closing tag is completed to any tag, not only to the open one; no auto-closing of tags.
- SCSS, Less and inline `<script>` are not covered (out of scope: #208, #207/#215).
- Data from `@vscode/web-custom-data` 0.6.4 without descriptions; regenerate with
  `scripts/web-data.py`.
