//! Running PHPStan and PHP_CodeSniffer through a stand-in for `php` that prints a recorded report
//! and what reached it.

#![allow(clippy::unwrap_used, reason = "test code")]

use std::path::{Path, PathBuf};

use phpr_project::{
    FindingSeverity, PhpCsFixerOptions, PhpCsOptions, PhpInterpreter, PhpPaths, PhpStanOptions,
    QualityError, Target, fix_file, run_csfixer, run_phpcs, run_phpstan,
};

fn project(name: &str, script: &str) -> (PathBuf, PhpInterpreter) {
    let dir = std::env::temp_dir().join(format!("phpr-quality-run-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let program = dir.join(if cfg!(windows) { "php.cmd" } else { "php" });
    std::fs::write(&program, script).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let paths = PhpPaths {
        local: Some(program.display().to_string()),
        ..PhpPaths::default()
    };
    let interpreter = PhpInterpreter::for_directory(&dir, &paths);
    (dir, interpreter)
}

fn stan_options() -> PhpStanOptions {
    PhpStanOptions {
        level: 4,
        configuration_file: String::new(),
        autoload_file: String::new(),
        memory_limit: "2G".to_owned(),
        editor_mode: false,
    }
}

fn cs_options() -> PhpCsOptions {
    PhpCsOptions {
        standard: "PSR2".to_owned(),
        extensions: "php".to_owned(),
        installed_standards_path: None,
    }
}

#[cfg(windows)]
fn script(json: &str, code: i32) -> String {
    format!("@echo off\r\necho {json}\r\nexit /b {code}\r\n")
}

#[cfg(not(windows))]
fn script(json: &str, code: i32) -> String {
    format!("#!/bin/sh\ncat <<'EOF'\n{json}\nEOF\nexit {code}\n")
}

#[test]
fn phpstan_findings_come_back_with_the_path_of_the_file() {
    let json = r#"{"totals":{"errors":0,"file_errors":1},"files":{"A.php":{"errors":1,"messages":[{"message":"Undefined variable: $x","line":3,"identifier":"variable.undefined"}]}},"errors":[]}"#;
    let (dir, interpreter) = project("stan", &script(json, 1));
    let file = dir.join("A.php");
    let report = run_phpstan(
        &interpreter,
        &dir,
        "vendor/bin/phpstan",
        &stan_options(),
        Target::File {
            path: &file,
            text: None,
        },
    )
    .unwrap();
    assert_eq!(report.files.len(), 1);
    // A relative path of the report is relative to the project.
    assert_eq!(report.files[0].path, dir.join("A.php"));
    assert_eq!(report.files[0].findings[0].line, 3);
    assert_eq!(report.files[0].findings[0].identifier, "variable.undefined");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn phpstan_trouble_of_its_own_is_an_error_not_an_empty_report() {
    let (dir, interpreter) = project(
        "stan-broken",
        &script("Invalid configuration: phpstan.neon is not valid", 255),
    );
    let file: &Path = &dir.join("A.php");
    let error = run_phpstan(
        &interpreter,
        &dir,
        "vendor/bin/phpstan",
        &stan_options(),
        Target::File {
            path: file,
            text: None,
        },
    )
    .unwrap_err();
    assert!(
        matches!(&error, QualityError::Failed { message, .. } if message.contains("Invalid configuration")),
        "{error}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn phpcs_findings_have_their_types() {
    let json = r#"{"totals":{"errors":1,"warnings":1,"fixable":0},"files":{"A.php":{"errors":1,"warnings":1,"messages":[{"message":"bad","source":"PSR2.A.B","severity":5,"fixable":false,"type":"ERROR","line":1,"column":2},{"message":"meh","source":"Generic.C.D","severity":5,"fixable":false,"type":"WARNING","line":4,"column":9}]}}}"#;
    let (dir, interpreter) = project("cs", &script(json, 2));
    let file = dir.join("A.php");
    let report = run_phpcs(
        &interpreter,
        &dir,
        "vendor/bin/phpcs",
        &cs_options(),
        Target::File {
            path: &file,
            text: None,
        },
    )
    .unwrap();
    let findings = &report.files[0].findings;
    assert_eq!(findings[0].severity, FindingSeverity::Error);
    assert_eq!(findings[1].severity, FindingSeverity::Warning);
    assert_eq!(findings[1].column, Some(9));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn phpcs_with_a_bad_standard_says_so() {
    let (dir, interpreter) = project(
        "cs-broken",
        &script("ERROR: the \"Nope\" coding standard is not installed.", 3),
    );
    let file = dir.join("A.php");
    let error = run_phpcs(
        &interpreter,
        &dir,
        "vendor/bin/phpcs",
        &cs_options(),
        Target::File {
            path: &file,
            text: None,
        },
    )
    .unwrap_err();
    assert!(error.to_string().contains("not installed"), "{error}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn phpcs_gets_the_text_of_the_editor_on_standard_input_and_names_it_stdin() {
    // The stand-in answers with the number of bytes it read as the line of a finding.
    let script = "#!/bin/sh\nn=$(wc -c)\nprintf '{\"files\":{\"STDIN\":{\"messages\":[{\"message\":\"m\",\"source\":\"S\",\"type\":\"ERROR\",\"line\":%s,\"column\":1}]}}}' \"$n\"\nexit 1\n";
    let (dir, interpreter) = project("cs-stdin", script);
    let file = dir.join("A.php");
    let report = run_phpcs(
        &interpreter,
        &dir,
        "vendor/bin/phpcs",
        &cs_options(),
        Target::File {
            path: &file,
            text: Some("<?php echo 1;"),
        },
    )
    .unwrap();
    assert_eq!(
        report.files[0].path, file,
        "STDIN is the file of the editor"
    );
    assert_eq!(report.files[0].findings[0].line, 13);
    let _ = std::fs::remove_dir_all(&dir);
}

fn fixer_options() -> PhpCsFixerOptions {
    PhpCsFixerOptions {
        ruleset: "PSR2".to_owned(),
        allow_risky: false,
    }
}

#[test]
fn php_cs_fixer_findings_name_the_changed_line_and_the_fixers() {
    let json = r#"{"files":[{"name":"A.php","appliedFixers":["braces"],"diff":"@@ -3,2 +3,2 @@@@NL@@ x@@NL@@-a@@NL@@+b@@NL@@"}]}"#
        .replace("@@NL@@", "\\n");
    let (dir, interpreter) = project("fixer", &script(&json, 8));
    let file = dir.join("A.php");
    let report = run_csfixer(
        &interpreter,
        &dir,
        "vendor/bin/php-cs-fixer",
        &fixer_options(),
        Target::File {
            path: &file,
            text: None,
        },
    )
    .unwrap();
    assert_eq!(report.files[0].path, file);
    assert_eq!(report.files[0].findings[0].line, 4);
    assert_eq!(
        report.files[0].findings[0].severity,
        FindingSeverity::Warning
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn php_cs_fixer_without_findings_and_with_trouble() {
    let (dir, interpreter) = project("fixer-clean", &script(r#"{"files":[]}"#, 0));
    let file = dir.join("A.php");
    let target = Target::File {
        path: &file,
        text: None,
    };
    let report = run_csfixer(&interpreter, &dir, "p", &fixer_options(), target).unwrap();
    assert!(report.files.is_empty());
    let (dir2, broken) = project("fixer-broken", &script("Configuration file not found", 32));
    let error = run_csfixer(&broken, &dir2, "p", &fixer_options(), target).unwrap_err();
    assert!(
        error.to_string().contains("Configuration file not found"),
        "{error}"
    );
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&dir2);
}

#[test]
fn fixing_a_file_succeeds_with_code_zero_and_fails_otherwise() {
    let (dir, interpreter) = project("fix-ok", &script("Fixed 1 of 1 files", 0));
    let file = dir.join("A.php");
    assert!(fix_file(&interpreter, &dir, "p", &fixer_options(), &file).is_ok());
    let (dir2, broken) = project("fix-bad", &script("The ruleset is invalid", 16));
    let error = fix_file(&broken, &dir2, "p", &fixer_options(), &file).unwrap_err();
    assert!(error.to_string().contains("ruleset is invalid"), "{error}");
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&dir2);
}
