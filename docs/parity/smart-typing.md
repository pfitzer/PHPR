# Smart typing and auto-indent

Reference: PhpStorm's *Settings | Editor | General | Smart Keys* and the PSR-12 code style. The
rules below follow general knowledge of the IntelliJ Platform editor; they were **neither checked
against the online documentation nor compared side by side** with PhpStorm.

## Rules

Applies to PHP code, JavaScript/TypeScript/SCSS/Java/Rust and CSS (by file extension; a text
without a file counts as PHP). HTML, including the HTML parts of PHP files, has no rules yet.

| Key | Behavior |
|-----|----------|
| `(` `[` `{` | The closing bracket is added if a blank, the end of the line, a closing bracket, `,`, `;` or `:` follows. |
| `'` `"` `` ` `` | Paired under the same condition, not directly behind a word character. |
| Closing character | Typed over if it is already there: quotes at the end of their string (not after `\`), brackets if none is left open. |
| Bracket or quote with a selection | Surrounds the selection. |
| `)` `]` `}` on an empty line | Moves to the indentation of the line with the opening bracket. |
| Enter | Keeps the indentation; one level deeper behind a bracket left open on the line and after `case`/`default:`. Between a pair, the closing bracket gets its own line. After the last line of a `->` chain the indentation returns to the start of the statement. |
| Backspace | Removes an empty pair together; in the indentation goes back to the previous level. |
| Tab | With a selection indents the lines, else fills up to the next level. |
| Shift+Tab (`EditorUnindentSelection`) | Removes one level from the touched lines. |

No pairs are added inside strings and comments. A pair or indent is one undo step together with
the typed key; plain typing stays merged into words.

## Settings

`code_style` in the settings file; there is no settings dialog yet.

```json
"code_style": { "tab_size": 4, "indent_size": 4, "use_tab_character": false }
```

Sizes are limited to 1..16. The settings apply to files opened afterwards.

## Known deviations

- Indentation comes from the brackets in the text, not from the syntax tree. Alternative syntax
  (`if (x):`), braceless `if`/`for` and operator continuation lines are not indented further.
- Heredoc and nowdoc are not recognized.
- Enter in `/** */` comments continues the ` * ` lines, see
  [phpdoc-generation.md](phpdoc-generation.md); plain `/* */` comments only keep their indentation.
- HTML tags and `<script>`/`<style>` parts have no rules.
- No settings dialog, no per-language settings, no `.editorconfig`.

## To compare with PhpStorm

1. Type `{` after `if (x) ` in PhpStorm: is `}` added at once or on Enter?
2. Select a word and type `(` or `'`: is it surrounded?
3. Press Enter after the last line of a method chain.
