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

- Completing a class in a file with a `namespace` does not add the `use` import (#81, observed in
  #68).
- Go to declaration on a trait alias (`greet as protected traitGreet`): PhpStorm goes to the alias
  in the `use` block, the backend to the trait method (listed in `fixture_gaps.json`).
- Completion order differs for magic members, see below.

## PhpStorm comparison

Done by hand by the maintainer with PhpStorm 2026.3 on the fixture project (no generated vendor
classes), 2026-12-03; details in #69.

| Questions | PhpStorm | PHPR |
|---|---|---|
| 19 of 20 go to declaration | the expected target | same |
| `def-trait-alias` | `Aliased.php`, the alias declaration | `Greets.php`, the method (**gap**) |
| completion after `first()->`, `find(1)->`, `$item->`, `send('a')->` | expected member first (only member) | member present |
| completion after `$model->` | `creator`, `owner`, `greet` | `owner`, `creator`, `greet`, then `__call`, `__get` (**order differs**) |

The runner only checks that the expected completion label is in the top 20, not its position. The
expected answer of `def-trait-alias` is PhpStorm's.

To repeat it: `python spikes/php-intelligence/make_fixtures.py <directory>`, open the directory in
PhpStorm and ask the questions of `fixture_questions.json` with `Ctrl+B` / `Ctrl+Space`.
