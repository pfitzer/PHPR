# Editor appearance

Reference: PhpStorm's `View | Active Editor` menu and PHP code style (right margin 120). Defaults
and colors follow general knowledge and were **not compared** with PhpStorm.

| Feature | Menu action | Setting (`editor.*`) | Default |
|---------|-------------|----------------------|---------|
| Indent guides | `EditorToggleShowIndentLines` | `show_indent_guides` | on |
| Whitespace marks | `EditorToggleShowWhitespaces` | `show_whitespaces` | off |
| Line numbers | `EditorToggleShowLineNumbers` | `show_line_numbers` | on |
| Right margin | | `right_margin` (0 = none) | 120 |
| Font size | | `font_size` (8–72) | 13 |
| Line spacing | | `line_spacing_percent` (80–300) | 100 |
| Ligatures | | `ligatures` | off |

The bracket pair next to the caret is highlighted; brackets in strings and comments are ignored.
The caret row and its line number are emphasized.

## Known deviations

- **No soft wrap yet** (ticket #38 stays open for it).
- No error stripe on the scrollbar: there are no inspections yet.
- The View toggles apply to all editors, not only the active one.
- Bracket matching scans the text instead of using the syntax tree.
- No settings dialog; sizes are read when PHPR starts.
