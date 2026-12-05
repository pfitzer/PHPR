# Editor appearance

Reference: PhpStorm's `View | Active Editor` menu and PHP code style (right margin 120). Defaults
and colors follow general knowledge and were **not compared** with PhpStorm.

| Feature | Menu action | Setting (`editor.*`) | Default |
|---------|-------------|----------------------|---------|
| Soft wrap | `EditorToggleUseSoftWraps` | `soft_wrap` | off |
| Indent guides | `EditorToggleShowIndentLines` | `show_indent_guides` | on |
| Whitespace marks | `EditorToggleShowWhitespaces` | `show_whitespaces` | off |
| Line numbers | `EditorToggleShowLineNumbers` | `show_line_numbers` | on |
| Right margin | | `right_margin` (0 = none) | 120 |
| Font size | | `font_size` (8–72) | 13 |
| Line spacing | | `line_spacing_percent` (80–300) | 100 |
| Ligatures | | `ligatures` | off |

The bracket pair next to the caret is highlighted; brackets in strings and comments are ignored.
The caret row and its line number are emphasized.

PHP files are parsed in the background; the syntax tree gives the bracket pairs and the **syntax
errors**, which are underlined and marked red on the error stripe at the right edge. Search matches
are marked there too. A click on a mark goes to its line.

With soft wrap, lines break behind the last blank that fits, else at the edge. Up, Down and Page
Up/Down move by rows; folding works together with it.

## Known deviations

- Soft wrap: Home and End go to the ends of the line, not of the row; continuation rows are not
  indented and have no wrap marks; tab stops count from the start of the row.
- Soft wrap: the rows of the whole file are computed again after every edit.
- The error stripe shows syntax errors and search matches only: no inspections or warnings, no
  tooltips, no overall status icon.
- Errors appear at once while typing (PhpStorm waits a moment). The grammar may not know the
  newest PHP syntax.
- The View toggles apply to all editors, not only the active one.
- Bracket matching uses the syntax tree for PHP only; other files are scanned.
- No settings dialog; sizes are read when PHPR starts.
