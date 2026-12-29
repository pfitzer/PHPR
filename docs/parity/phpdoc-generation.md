# PHPDoc blocks on Enter

Reference: typing `/**` and Enter above a declaration in PhpStorm (*Settings | Editor | General |
Smart Keys | Enter | Insert documentation comment stub*). There is no action ID of its own: the key is
`EditorEnter`.

Sources (read on 2026-12-29):

- <https://www.jetbrains.com/help/phpstorm/phpdoc-comments.html>: `/**` and Enter creates the
  block; parameters, return values and properties are taken from the code where possible, else the
  stub is empty; properties get `@var`.
- <https://www.jetbrains.com/help/phpstorm/settings-code-style-php.html>, tab *PHPDoc*: options for
  aligned names, `null` in types (`string|null`), fully qualified names, sorted tags and blank
  lines. The page does not name the defaults.

The pages show no generated text for each kind of declaration. The rules below come from the
ticket and these pages; they were **not compared with PhpStorm**.

## New block

Enter behind a `/**` that starts its line writes the whole block as one undo step. The caret is in
the empty description line. An empty `/** */` on one line is opened up the same way.

```php
/**
 * |
 * @param int         $id
 * @param string|null $name
 * @return bool
 * @throws NotFound
 */
public function rename(int $id, ?string $name): bool
```

| Declaration | Tags |
|-------------|------|
| Function, method | `@param` for each parameter, `@return`, `@throws` |
| Property, promoted property | `@var` with the type, `@var mixed` without one |
| Constant | `@var` with the type, none without one |
| Class, interface, trait, enum | none |
| Anything else, or nothing | none |

- Types are the native ones as they are written: `?A` becomes `A|null`, a default of `null` adds
  `|null`. A parameter without a type has only its name. `&` is left out, `...` stays.
- The names of the parameters are aligned.
- No `@return` for `void`, `__construct`, `__destruct` and `__clone`, or without a return type.
- `@throws` lists the class of each `throw new X` in the body once. Closures, nested functions and
  anonymous classes do not count, nor do exceptions that a `catch` around them names (or
  `Throwable`).
- Attributes, modifiers and comments may stand between the block and the declaration.
- If the comment has its end already (the next line starts with `*`, or a `*/` follows in the
  code), Enter only adds a line. A declaration that has a PHPDoc block gives no tags.
- Indentation and line ends are those of the document.

## Inside a block

Enter in a line of a `/** */` comment that starts with `*` (or with the `/**`) begins the next line
with ` * `. In front of `*/` or of the asterisk of the line only the indentation is added. Strings,
heredocs, code, `//` and `/* */` comments and lines without an asterisk are not continued.

With several carets each one continues its block. If one of them is behind a new `/**`, all are plain
line breaks.

## Other languages

JavaScript, TypeScript, SCSS, Less, Java, Rust and CSS get the empty block and the ` * ` lines but no
tags. A regular expression that contains `*/` may hide that the block has no end; then only the ` * `
line is added.

## Known deviations

- No types for undeclared parameters and return values, no `@throws` for exceptions of called
  functions or of rethrown variables.
- `Exception` in a `catch` does not hide its subclasses: the class hierarchy is not known.
- A `*/` in a PHP string further down (such as `'*/5 * * * *'`) hides that the block has no end if no
  declaration follows the `/**`; then only the ` * ` line is added.
- No settings: the block cannot be switched off, names are always aligned, class names stay as
  written, the tags are not sorted.
- The code behind the `/**` is parsed only up to 512 KB per declaration; larger ones get no tags.
- No `Generate | PHPDoc blocks`.

## To compare with PhpStorm

1. The block above: alignment, a blank line in front of the tags, the caret.
2. `/**` and Enter above an untyped property, a constant and a class.
3. A by-reference and a variadic parameter.
4. Enter inside a promoted constructor parameter list and in a block of several carets.
