//! A real PHPUnit run through the runner of PHPR: `Runner::detect`, the command line, the start by
//! `PhpInterpreter` and the tree built from the TeamCity messages. Runs only if `PHPR_TEST_PHP`
//! names a `php` and `PHPR_TEST_PHPUNIT_PROJECT` a folder with `vendor/bin/phpunit` (a scratch
//! project: `composer require --dev phpunit/phpunit`); the test writes its own tests into a
//! folder of it and removes them.

#![allow(clippy::unwrap_used, clippy::print_stderr, reason = "test code")]

use std::ffi::OsString;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use phpr_project::testing::{Runner, Selection, TestTree, parse_service_message};
use phpr_project::{OutputStream, PhpInterpreter, PhpPaths, RunEvent};

const TESTS: &str = r"<?php
use PHPUnit\Framework\TestCase;

final class RealTest extends TestCase
{
    public function testPasses(): void
    {
        $this->assertTrue(true);
    }

    public function testFails(): void
    {
        $this->assertSame(4, 3);
    }

    public function testSkipped(): void
    {
        $this->markTestSkipped('later');
    }
}
";

fn environment() -> Option<(String, PathBuf)> {
    let php = std::env::var("PHPR_TEST_PHP").ok()?;
    let project = PathBuf::from(std::env::var("PHPR_TEST_PHPUNIT_PROJECT").ok()?);
    Some((php, project))
}

struct Tests {
    folder: PathBuf,
    /// The configuration that makes `--filter` without a path find the tests.
    configuration: PathBuf,
}

impl Tests {
    fn new(project: &std::path::Path) -> Tests {
        let folder = project.join(format!("phpr-tests-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("RealTest.php"), TESTS).unwrap();
        let configuration = project.join("phpunit.xml");
        std::fs::write(
            &configuration,
            format!(
                "<?xml version=\"1.0\"?>
<phpunit bootstrap=\"vendor/autoload.php\">
  <testsuites>
    <testsuite name=\"phpr\"><directory>phpr-tests-{}</directory></testsuite>
  </testsuites>
</phpunit>
",
                std::process::id()
            ),
        )
        .unwrap();
        Tests {
            folder,
            configuration,
        }
    }
}

impl Drop for Tests {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
        let _ = std::fs::remove_file(&self.configuration);
    }
}

/// Runs PHPUnit on `selection` and returns the tree of the run and the exit event.
fn run(php: &str, project: &std::path::Path, selection: &Selection) -> (TestTree, RunEvent) {
    let runner = Runner::detect(project).unwrap();
    let paths = PhpPaths {
        local: Some(php.to_owned()),
        ..PhpPaths::default()
    };
    let interpreter = PhpInterpreter::for_directory(project, &paths);
    // Xdebug (if the php.ini loads it) would try to connect first.
    let mut arguments = vec![OsString::from("-dxdebug.mode=off")];
    arguments.extend(runner.arguments(selection).into_iter().map(OsString::from));
    let process = interpreter.start(arguments, &[]).unwrap();
    let mut tree = TestTree::default();
    let mut pending = String::new();
    let deadline = Instant::now() + Duration::from_secs(120);
    loop {
        let event = process
            .events()
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .unwrap();
        match event {
            RunEvent::Output {
                stream: OutputStream::Stdout,
                text,
            } => {
                pending.push_str(&text);
                while let Some(end) = pending.find('\n') {
                    let line: String = pending.drain(..=end).collect();
                    if let Some(message) = parse_service_message(line.trim_end()) {
                        tree.apply(&message);
                    }
                }
            }
            RunEvent::Output { .. } => {}
            last => return (tree, last),
        }
    }
}

#[test]
fn a_real_phpunit_run_gives_the_tree_and_the_failed_tests_run_again() {
    let Some((php, project)) = environment() else {
        eprintln!("skipped: PHPR_TEST_PHP or PHPR_TEST_PHPUNIT_PROJECT is not set");
        return;
    };
    let tests = Tests::new(&project);
    let (tree, last) = run(&php, &project, &Selection::Path(tests.folder.clone()));
    let counts = tree.counts();
    assert_eq!((counts.passed, counts.failed, counts.skipped), (1, 1, 1));
    // PHPUnit ends with a code of 1 or 2 when a test failed.
    assert!(
        matches!(last, RunEvent::Finished { code: Some(code) } if code != 0),
        "{last:?}"
    );
    assert_eq!(tree.failed_methods(), ["testFails"]);

    // One method of the file.
    let file = tests.folder.join("RealTest.php");
    let (tree, _) = run(
        &php,
        &project,
        &Selection::Method {
            file,
            name: "testPasses".to_owned(),
        },
    );
    let counts = tree.counts();
    assert_eq!((counts.passed, counts.failed, counts.skipped), (1, 0, 0));

    // `Rerun Failed Tests`: only the method that failed.
    let (tree, _) = run(
        &php,
        &project,
        &Selection::Failed {
            tests: vec!["testFails".to_owned()],
        },
    );
    let counts = tree.counts();
    assert_eq!((counts.passed, counts.failed, counts.skipped), (0, 1, 0));
}
