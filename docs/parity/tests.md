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

## Run icons in the gutter and `Debug` for tests (#379)

- A test file (as above) shows a green triangle in the breakpoint area of the gutter next to
  - a **test class** (`class Name`, not `abstract`, with at least one test method),
  - each **test method** (`test...`, `@test` or `#[Test]`),
  - each **Pest test** (`it('...')` is `it ...`, `test('...')` is the description alone).
  The icons are found from the text and follow it while the file is edited.
- A click on the icon opens a menu, as in PhpStorm, with `Run '<name>'` (`RunClass`) and `Debug
  '<name>'` (`DebugClass`); the name is `CartTest`, `testAdd()` or the Pest description. `Run`
  runs the class (the file), the method (`--filter`) or the Pest test (`--filter` on its
  description). A breakpoint on the same line is drawn instead of the icon, and a click there
  removes it (`Ctrl+F8` sets one on a line that has an icon; PhpStorm draws both).
- `Debug` starts the runner with the Xdebug options in front (as `Shift+F9` does for a script):
  the listener starts if needed, the connection of the test is accepted without a question and
  stops at the breakpoints. In a container the checks of #459 apply (Xdebug installed, hint when
  nothing connects). `Shift+F9` and `Ctrl+Shift+F9` on a test file now debug the tests, not the
  file as a script, and `Rerun` (`Ctrl+F5`) repeats the run the way it was started.
- Pest's `--filter` on a description was **not tried against a real Pest**; PHPUnit's was
  (`--filter` for a method). Checked with a stand-in runner in the tests.

## Run configurations of the types `PHPUnit` and `Pest` (#483)

- `Run | Edit Configurations...` has the types `PHP Script`, `PHPUnit` and `Pest`: `Type:` at the
  top of the form changes the type of the configuration that is shown (PhpStorm chooses it from
  the `+` menu and has the templates side by side). The fields of a test type:
  - `Directory or file:` (the tests; empty runs all of them), with `...`,
  - `Filter (--filter):` (a name or `/regular expression/`),
  - `Configuration file:` (`--configuration`; empty lets the runner find `phpunit.xml`), with `...`,
  - `Test runner options:` (separated by spaces, quotes keep spaces together),
  - `Working directory:` and `Environment variables:` as for a script.
  `PHPUnit` runs `vendor/bin/phpunit` and `Pest` runs `vendor/bin/pest`; one that the project does
  not have is named in the status bar. The test types are saved like the scripts (`run_configurations`
  in the settings file; one from before has no type and is a script). `OK` refuses a folder or file
  that is not there and a configuration file that is not there.
- `Shift+F10` / `Ctrl+F5` run the chosen configuration, `Shift+F9` debugs it; the Run window shows
  the tree. `Rerun` starts the same configuration again (its fields, runner and environment).
- The Project view menu of a folder or of a test file has `Run '<name>'` and `Debug '<name>'`
  (`RunClass` / `DebugClass`, after `Bookmarks`) for the tests in it; a file that is not a test
  and a selection of several items have them greyed out. PhpStorm names them after the folder and
  also offers `Run with Coverage` and `Modify Run Configuration...`, which PHPR does not.
- A run from the gutter icon or the Project view menu is not saved as a configuration (PhpStorm
  makes a temporary one that can be saved).

## The tools of the tree (#484)

- **The root `Test Results`** is the first row of the tree (#492). It shows the counts and, when
  chosen, the whole result in the pane at the right: the output of the runner with its header and
  summary. That is also what the pane shows while a run goes on and no test is chosen; a click
  on the root, `Up` from the first test, or `Escape` (with nothing typed in the search) goes back
  to it from a chosen test or suite. The first failure is still chosen by itself when a run ends,
  until something is chosen.
- **Show Ignored** (toolbar, on by default as in PhpStorm) shows the skipped and incomplete
  tests; off, only the passed ones (`Show Passed`) and the failed ones are left, with their suites.
- **Search**: typing in the tree (with the keyboard in the Run window) shows the tests whose name
  has the text, without regard to case, with the suites around them; a suite whose name has it
  shows everything below it. The toolbar says `Search: <text>`; `Backspace` edits it and `Escape`
  clears it. The closed suites are open while a search is on.
- **Collapse and expand**: an arrow in front of a suite closes and opens it, `Left` and `Right`
  do the same for the chosen suite, the toolbar has `Collapse All` and `Expand All`. A chosen test
  below a suite that `Collapse All` closes is replaced by that suite.
- **The difference of a failed comparison**: the runner's `comparisonFailure` message carries the
  expected and the actual value; the pane at the right lists the lines of both under `Expected (-)
  and actual (+):`, with what only the expected value has as `- ` in red, what only the actual one
  has as `+ ` in green and the common lines in between. PhpStorm links `Click to see difference`
  and opens a diff window; PHPR shows the difference inline (the diff window of PHPR belongs to
  Git).

## Known deviations

- A run from the gutter icon or the Project view is not kept as a configuration (above).
- Coverage is not there. The icon has no `Run with Coverage` and no `Modify Run Configuration...`.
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
