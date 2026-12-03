# PHP intelligence: result quality

Tickets: #45 (ADR 0002), #69. Backend: `phpantom_lsp` 1.1.0.

## Fixture questions

`spikes/php-intelligence/eval_fixtures.py` asks 27 questions (go to declaration and member
completion) on a hand-written project; CI runs them against the pinned backend. The expected
answers are what the PHP and PHPDoc semantics say, **not** recorded from PhpStorm.

| Category | Covers | Result |
|---|---|---|
| generics | `@template`, `@extends Repository<User>`, `class-string<T>` | all pass |
| phpdoc | inline `@var`, `User[]`, `@return`, conditional return type, array shape | all pass |
| traits | trait method, `as` alias | all pass |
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

## PhpStorm comparison (open)

PhpStorm cannot be queried headless, so this is manual and **not done yet**. To do it:

1. `python spikes/php-intelligence/make_fixtures.py <directory>` and open the directory in
   PhpStorm; wait for indexing.
2. For every entry of `spikes/php-intelligence/fixture_questions.json`, find the line containing
   `line`. For `definition`, press `Ctrl+B` on `at` and compare the target with `expect_file` /
   `expect_line`. For `completion`, press `Ctrl+Space` right after `after` and note the position of
   `expect_label` in the list.
3. Record differences in the table below.

| Question | PhpStorm | PHPR |
|---|---|---|
| _not compared yet_ | | |
