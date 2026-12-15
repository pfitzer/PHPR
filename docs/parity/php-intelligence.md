# PHP intelligence: result quality

Tickets: #45 (ADR 0002), #69. Backend: `phpantom_lsp` 1.1.0.

## Fixture questions

`spikes/php-intelligence/eval_fixtures.py` asks 27 questions (go to declaration and member
completion) on a hand-written project; CI runs them against the pinned backend. The expected
answers follow the PHP and PHPDoc semantics and were compared with PhpStorm (below).

| Category | Covers | Result |
|---|---|---|
| generics | `@template`, `@extends Repository<User>`, `class-string<T>` | all pass |
| phpdoc | inline `@var`, `User[]`, `@return`, conditional return type, array shape | all pass |
| traits | trait method, `as` alias | alias differs from PhpStorm |
| magic | `@property-read`, `@method` | all pass |
| types | `static`, closure parameter, `instanceof`, `match` | all pass |
| vendor | class and return type from a Composer package | all pass |

The questions are small and isolated. They show that the features exist, not that they hold up in
large real code.

## Large `vendor/` directories

Time from `initialize` to the first answer with generated classes in `vendor/` (Windows 11,
i7-10700F, local NVMe disk, one run each):

| Generated vendor classes | First answer |
|---|---|
| 0 | 0.1 s |
| 1,000 | 0.8 s |
| 5,000 | 6 s |
| 20,000 | 27 s |

Later answers stay around a millisecond. PHPR says that it is waiting (#77), but shows no progress.

## Known gaps

- Go to declaration on a trait alias (`greet as protected traitGreet`): PhpStorm goes to the alias
  in the `use` block, the backend to the trait method (listed in `fixture_gaps.json`).
- Completion order of members: PHPR orders them itself after `->` (#96), see below. The rule is
  derived from one measured case.

## PhpStorm comparison

Done by hand by the maintainer with PhpStorm 2026.3 on the fixture project (no generated vendor
classes), 2026-12-03; details in #69.

| Questions | PhpStorm | PHPR |
|---|---|---|
| 19 of 20 go to declaration | the expected target | same |
| `def-trait-alias` | `Aliased.php`, the alias declaration | `Greets.php`, the method (**gap**) |
| completion after `first()->`, `find(1)->`, `$item->`, `send('a')->` | expected member first (only member) | member present |
| completion after `$model->` | `creator()`, `owner`, `greet()`, no magic methods | the same since #96 (the server answers `owner`, `creator()`, `greet()`, `__call`, `__get`) |

### Member order after `->` (#96)

The server sorts properties before methods and lists `__call` and `__get`. PHPR re-ranks the list
after `->` and `?->` (`crates/phpr-ui/src/completion.rs`, `order_members`):

- Members of the class that comes first in the server's answer stay first, then those of the next
  class or trait; within one class they are ordered by name, ignoring case, property or method. A
  PHPDoc `@method` or `@property` member stands among the others.
- Magic methods (`__call`, `__get`, ...) are not offered, unless the typed text starts with `_`.
- Other lists (after `::`, plain words, `new`) keep the order of the server.

Evidence: **one case**, the three questions 16-18 above (PhpStorm 2026.3). They fit this rule,
and "properties before methods", "alphabetical over all classes" and "magic members first" do not
(`owner`, a property, comes after the method `creator()`; `greet()` comes after both although
`greet` sorts before `owner`). Not measured, so unknown: the order of inherited members across
several parent classes and interfaces, of static members after `::`, whether PhpStorm shows magic
methods for a prefix such as `_` (assumed), and the influence of its machine learning ranking
(`PhpCompletionMLRanking`), which may order differently in other contexts. The fixture runner
still only checks that the label is present.

The runner only checks that the expected completion label is in the top 20, not its position. The
expected answer of `def-trait-alias` is PhpStorm's.

To repeat it: `python spikes/php-intelligence/make_fixtures.py <directory>`, open the directory in
PhpStorm and ask the questions of `fixture_questions.json` with `Ctrl+B` / `Ctrl+Space`.
