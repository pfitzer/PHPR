# Tests: PHPUnit and Pest

Reference: PhpStorm's run configurations `PHPUnit` and `Pest`, the test results view of the Run
window and `Rerun Failed Tests`. The behavior follows general knowledge of the IntelliJ Platform
and was **not compared side by side**. Implementation: `crates/phpr-project/src/testing.rs` (the
runner, the command line, the TeamCity messages and the tree), `crates/phpr-ui/src/run_view.rs`
(the view) and `window/running.rs` (starting), ticket #353.

| Aspect | PhpStorm | PHPR |
|---|---|---|
| Runner | The interpreter, the composer package and its configuration | `vendor/bin/pest` if the project has it, else `vendor/bin/phpunit`, run by the PHP interpreter of the project (Settings \| PHP; also in WSL and in `direnv` and Nix environments, #329). Without either the status bar says so |
| `Ctrl+Shift+F10` in a test file | Runs the class, or the method at the caret | The same. A file is a test file if its name ends in `Test.php` or `test.php` or it lies in a folder called `tests`. The caret in a method (`test...`, `@test` or `#[Test]`) runs that method alone (`--filter`), else the file |
| `Run \| Run All Tests` | Run the configuration of the folder `tests` | Every test of the project: the runner without a path, so it reads `phpunit.xml` |
| Output | Console and the tree | The runner is started with `--teamcity` and its service messages build the tree **while the run goes on**; what else it writes (the header, the summary) is the text of the Run window |
| The tree | Suites, tests, status icons, times | Suites (classes, data set groups) and tests with a colored dot (green passed, red failed, gray skipped, blue running) and the time; the first failure is chosen by itself |
| The pane at the right | Message, diff, stack trace, output | For the chosen test: its name and time, the message (red for a failure), the stack trace with the paths as links that open the file at the line, and what it wrote. Without a choice: the text of the runner |
| Keys | `Up`/`Down`, `Enter` or `F4` opens the test | `Up`/`Down` choose, `Enter` or a double click opens the file at the method |
| Toolbar | Rerun, stop, filters, `Rerun Failed Tests` | `Rerun`, `Stop`, `Rerun Failed` (the methods that failed, `--filter`), `Show Passed` |
| `Ctrl+F5` | Rerun | The same tests again (also a method or the failed ones) |
| Summary | `Tests passed: 3 of 4` | `1 passed, 1 failed, 1 skipped` in the toolbar, also while it runs |

## Known deviations

- No run icons in the gutter next to test classes and methods, no run configuration of the type
  `PHPUnit` in `Edit Configurations` (a test run is not saved), no folders as a target from the
  Project view.
- No diff of a failed `assertSame`/`assertEquals` (the message is shown as the runner words it,
  with expected and actual in it), no `Show Ignored` filter, no search in the tree, no
  collapsing of suites.
- The debugger does not run tests (`Shift+F9` on a test file runs it as a script); coverage is not
  there.
- `--teamcity` has to be understood by the runner: PHPUnit 9 and later and Pest do. A test whose
  data set name has an odd character is rerun by its method.
- Checked with PHPUnit 13.5.4 on PHP 8.5.13 (Windows): the tree, the data provider as a suite of
  its own, an exception, the Windows paths of the stack trace, `--filter` for a method and for the
  failed tests (the real output is a fixture of the unit tests). Pest and PHPUnit in WSL were not
  tried.

## Testing it against a real PHPUnit

`crates/phpr-project/tests/real_phpunit.rs` runs only if `PHPR_TEST_PHP` names a `php` and
`PHPR_TEST_PHPUNIT_PROJECT` a scratch project with `composer require --dev phpunit/phpunit`; it puts
its own tests and a `phpunit.xml` there and removes them:

```
PHPR_TEST_PHP=C:/tools/php85/php.exe PHPR_TEST_PHPUNIT_PROJECT=C:/scratch/phpunit cargo test -p phpr-project --test real_phpunit
```
- Passed tests are shown by default (as PhpStorm does) and can be hidden with `Show Passed`.
