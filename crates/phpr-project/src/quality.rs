//! Running PHPStan and PHP_CodeSniffer and reading their JSON reports. The tools are PHP programs,
//! so they run through [`PhpInterpreter`]: a project in WSL or in a container uses its own PHP and
//! its own copy of the tool (`vendor/bin`).

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::Value;

use crate::composer::ComposerManifest;
use crate::interpreter::{InterpreterError, PhpInterpreter, PhpOutput};

/// How long a tool may take for one run.
pub const RUN_LIMIT: Duration = Duration::from_secs(300);

/// The tools.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QualityTool {
    /// PHPStan.
    PhpStan,
    /// PHP_CodeSniffer.
    PhpCs,
    /// PHP CS Fixer.
    PhpCsFixer,
}

impl QualityTool {
    /// The name in messages.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            QualityTool::PhpStan => "PHPStan",
            QualityTool::PhpCs => "PHP_CodeSniffer",
            QualityTool::PhpCsFixer => "PHP CS Fixer",
        }
    }

    /// The program in `vendor/bin`.
    #[must_use]
    pub fn binary(self) -> &'static str {
        match self {
            QualityTool::PhpStan => "phpstan",
            QualityTool::PhpCs => "phpcs",
            QualityTool::PhpCsFixer => "php-cs-fixer",
        }
    }

    /// The Composer package, for the hint that it is missing.
    fn package(self) -> &'static str {
        match self {
            QualityTool::PhpStan => "phpstan/phpstan",
            QualityTool::PhpCs => "squizlabs/php_codesniffer",
            QualityTool::PhpCsFixer => "friendsofphp/php-cs-fixer",
        }
    }
}

/// Why a tool gave no report.
#[derive(Debug, thiserror::Error)]
pub enum QualityError {
    /// There is no program to run.
    #[error("{tool} is not installed: {program} is missing (composer require --dev {package})")]
    NotInstalled {
        /// The tool.
        tool: &'static str,
        /// Where it was looked for.
        program: String,
        /// The Composer package.
        package: &'static str,
    },
    /// PHP could not run it.
    #[error(transparent)]
    Interpreter(#[from] InterpreterError),
    /// The tool ended with a message instead of a report (bad configuration, crash).
    #[error("{tool} failed: {message}")]
    Failed {
        /// The tool.
        tool: &'static str,
        /// What it said.
        message: String,
    },
    /// The whole project cannot be analysed without paths.
    #[error(
        "{tool} needs something to check: there is no configuration file and none of the folders \
         src, app and lib"
    )]
    NoPaths {
        /// The tool.
        tool: &'static str,
    },
}

/// How serious a finding is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FindingSeverity {
    /// An error.
    Error,
    /// A warning (PHP_CodeSniffer only).
    Warning,
}

/// One thing a tool found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    /// 1-based line.
    pub line: u32,
    /// 1-based column, if the tool knows it (PHPStan does not).
    pub column: Option<u32>,
    /// How serious it is.
    pub severity: FindingSeverity,
    /// The message.
    pub message: String,
    /// The identifier of the rule: PHPStan's `identifier`, PHP_CodeSniffer's sniff name.
    pub identifier: String,
}

/// The findings of one file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileFindings {
    /// The file, as this system names it.
    pub path: PathBuf,
    /// What was found, in the order of the tool.
    pub findings: Vec<Finding>,
}

/// What a tool reported.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ToolReport {
    /// The files with findings.
    pub files: Vec<FileFindings>,
    /// Messages that belong to no file (PHPStan's general errors).
    pub errors: Vec<String>,
}

/// The settings of PHPStan for a run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhpStanOptions {
    /// `--level`; not passed when the project has a configuration file.
    pub level: u8,
    /// `--configuration`, empty for the one PHPStan finds.
    pub configuration_file: String,
    /// `--autoload-file`.
    pub autoload_file: String,
    /// `--memory-limit`.
    pub memory_limit: String,
    /// Check the text of the editor, not the file on disk (`--tmp-file` and `--instead-of`).
    pub editor_mode: bool,
}

/// The settings of PHP_CodeSniffer for a run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhpCsOptions {
    /// `--standard`; empty for the `phpcs.xml` of the project.
    pub standard: String,
    /// `--extensions`.
    pub extensions: String,
    /// `installed_paths` of `--runtime-set`.
    pub installed_standards_path: Option<String>,
}

/// The settings of PHP CS Fixer for a run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhpCsFixerOptions {
    /// A built-in ruleset (`PSR2`, `@Symfony`) or the path of a configuration file; empty leaves
    /// the choice to the configuration file of the project.
    pub ruleset: String,
    /// `--allow-risky=yes`.
    pub allow_risky: bool,
}

/// What a run covers.
#[derive(Debug, Clone, Copy)]
pub enum Target<'a> {
    /// One file; `text` is what the editor shows when it is not what is on disk.
    File {
        /// The file.
        path: &'a Path,
        /// The text of the editor.
        text: Option<&'a str>,
    },
    /// The project: the configuration of the tool, else the usual source folders.
    Project,
}

/// The program of `tool` for the project `root`: the configured one, else `vendor/bin/<tool>` (the
/// vendor folder of `composer.json` counts).
///
/// # Errors
/// [`QualityError::NotInstalled`] if nothing was configured and `vendor/bin` has no such program.
pub fn find_program(
    root: &Path,
    tool: QualityTool,
    configured: &str,
) -> Result<String, QualityError> {
    let configured = configured.trim();
    if !configured.is_empty() {
        return Ok(configured.to_owned());
    }
    let vendor = ComposerManifest::read(root)
        .ok()
        .flatten()
        .map_or_else(|| "vendor".to_owned(), |manifest| manifest.vendor_dir);
    let relative = format!("{vendor}/bin/{}", tool.binary());
    if root.join(&relative).is_file() {
        Ok(relative)
    } else {
        Err(QualityError::NotInstalled {
            tool: tool.name(),
            program: relative,
            package: tool.package(),
        })
    }
}

fn has_file(root: &Path, names: &[&str]) -> bool {
    names.iter().any(|name| root.join(name).is_file())
}

fn source_folders(root: &Path) -> Vec<OsString> {
    ["src", "app", "lib"]
        .into_iter()
        .filter(|name| root.join(name).is_dir())
        .map(OsString::from)
        .collect()
}

/// The arguments for PHPStan, after `php`.
///
/// # Errors
/// [`QualityError::NoPaths`] for a project run without configuration and source folders.
pub fn phpstan_arguments(
    root: &Path,
    program: &str,
    options: &PhpStanOptions,
    target: Target<'_>,
    interpreter: &PhpInterpreter,
    temp: Option<&Path>,
) -> Result<Vec<OsString>, QualityError> {
    let mut args: Vec<OsString> = vec![
        program.into(),
        "analyse".into(),
        "--error-format=json".into(),
        "--no-progress".into(),
        "--no-interaction".into(),
    ];
    if !options.memory_limit.trim().is_empty() {
        args.push(format!("--memory-limit={}", options.memory_limit.trim()).into());
    }
    let configured = !options.configuration_file.trim().is_empty();
    let found = has_file(
        root,
        &["phpstan.neon", "phpstan.neon.dist", "phpstan.dist.neon"],
    );
    if configured {
        args.push("--configuration".into());
        args.push(options.configuration_file.trim().into());
    } else {
        args.push(format!("--level={}", options.level).into());
    }
    if !options.autoload_file.trim().is_empty() {
        args.push("--autoload-file".into());
        args.push(options.autoload_file.trim().into());
    }
    match target {
        Target::File { path, .. } => {
            if let Some(temp) = temp {
                args.push(format!("--tmp-file={}", interpreter.remote_path(temp)).into());
                args.push(format!("--instead-of={}", interpreter.remote_path(path)).into());
            }
            args.push(path.into());
        }
        Target::Project => {
            if !(configured || found) {
                let folders = source_folders(root);
                if folders.is_empty() {
                    return Err(QualityError::NoPaths {
                        tool: QualityTool::PhpStan.name(),
                    });
                }
                args.extend(folders);
            }
        }
    }
    Ok(args)
}

/// The arguments for PHP_CodeSniffer, after `php`.
///
/// # Errors
/// [`QualityError::NoPaths`] for a project run without the usual source folders.
pub fn phpcs_arguments(
    root: &Path,
    program: &str,
    options: &PhpCsOptions,
    target: Target<'_>,
    interpreter: &PhpInterpreter,
) -> Result<Vec<OsString>, QualityError> {
    let mut args: Vec<OsString> = vec![
        program.into(),
        "--report=json".into(),
        "-q".into(),
        "--no-colors".into(),
    ];
    if !options.standard.trim().is_empty() {
        args.push(format!("--standard={}", options.standard.trim()).into());
    }
    if !options.extensions.trim().is_empty() {
        args.push(format!("--extensions={}", options.extensions.trim()).into());
    }
    if let Some(path) = options
        .installed_standards_path
        .as_deref()
        .filter(|path| !path.trim().is_empty())
    {
        args.push("--runtime-set".into());
        args.push("installed_paths".into());
        args.push(path.trim().into());
    }
    match target {
        Target::File { path, text } => {
            if text.is_some() {
                args.push(format!("--stdin-path={}", interpreter.remote_path(path)).into());
                args.push("-".into());
            } else {
                args.push(path.into());
            }
        }
        Target::Project => {
            let folders = source_folders(root);
            if folders.is_empty() {
                return Err(QualityError::NoPaths {
                    tool: QualityTool::PhpCs.name(),
                });
            }
            args.extend(folders);
        }
    }
    Ok(args)
}

/// Whether PHP CS Fixer finds its configuration by itself or from the ruleset.
fn csfixer_config(root: &Path, options: &PhpCsFixerOptions) -> CsFixerConfig {
    let ruleset = options.ruleset.trim();
    let as_file = Path::new(ruleset);
    if !ruleset.is_empty()
        && (ruleset.ends_with(".php") || ruleset.ends_with(".dist"))
        && (as_file.is_file() || root.join(as_file).is_file())
    {
        return CsFixerConfig::File(ruleset.to_owned());
    }
    if !ruleset.is_empty() {
        // A bare name is a built-in set: `PSR2` is `@PSR2`; a list of rules is passed as it is.
        let rules = if ruleset.starts_with('@') || ruleset.contains([',', '{', '=']) {
            ruleset.to_owned()
        } else {
            format!("@{ruleset}")
        };
        return CsFixerConfig::Rules(rules);
    }
    if has_file(
        root,
        &[
            ".php-cs-fixer.php",
            ".php-cs-fixer.dist.php",
            ".php_cs",
            ".php_cs.dist",
        ],
    ) {
        CsFixerConfig::Discovered
    } else {
        CsFixerConfig::None
    }
}

enum CsFixerConfig {
    File(String),
    Rules(String),
    Discovered,
    None,
}

/// The arguments for PHP CS Fixer, after `php`. A `dry_run` only reports what would change (as a
/// JSON report with the diff); without it the file is fixed.
///
/// # Errors
/// [`QualityError::NoPaths`] for a project run without a configuration file or source folders.
pub fn csfixer_arguments(
    root: &Path,
    program: &str,
    options: &PhpCsFixerOptions,
    target: &Path,
    dry_run: bool,
) -> Result<Vec<OsString>, QualityError> {
    let mut args: Vec<OsString> = vec![
        program.into(),
        "fix".into(),
        "--using-cache=no".into(),
        "--no-interaction".into(),
    ];
    if dry_run {
        args.push("--dry-run".into());
        args.push("--diff".into());
        args.push("--format=json".into());
    }
    if options.allow_risky {
        args.push("--allow-risky=yes".into());
    }
    match csfixer_config(root, options) {
        CsFixerConfig::File(file) => args.push(format!("--config={file}").into()),
        CsFixerConfig::Rules(rules) => args.push(format!("--rules={rules}").into()),
        CsFixerConfig::Discovered | CsFixerConfig::None => {}
    }
    args.push(target.into());
    Ok(args)
}

/// The arguments of a run over the project: its configuration decides the files, else the usual
/// source folders.
fn csfixer_project_arguments(
    root: &Path,
    program: &str,
    options: &PhpCsFixerOptions,
) -> Result<Vec<OsString>, QualityError> {
    let mut args = csfixer_arguments(root, program, options, Path::new(""), true)?;
    // The empty target of the common builder goes: the configuration or the folders follow.
    args.pop();
    if matches!(
        csfixer_config(root, options),
        CsFixerConfig::Rules(_) | CsFixerConfig::None
    ) {
        let folders = source_folders(root);
        if folders.is_empty() {
            return Err(QualityError::NoPaths {
                tool: QualityTool::PhpCsFixer.name(),
            });
        }
        args.extend(folders);
    }
    Ok(args)
}

/// The line of the first change of every hunk of a unified `diff`, counted in the old file.
fn changed_lines(diff: &str) -> Vec<u32> {
    let mut lines = Vec::new();
    let mut old = 0u32;
    let mut in_hunk_changed = false;
    for line in diff.lines() {
        if let Some(rest) = line.strip_prefix("@@ -") {
            let start = rest
                .split([',', ' '])
                .next()
                .and_then(|n| n.parse::<u32>().ok())
                .unwrap_or(1);
            old = start;
            in_hunk_changed = false;
        } else if line.starts_with("---") || line.starts_with("+++") {
            continue;
        } else if line.starts_with('-') || line.starts_with('+') {
            if !in_hunk_changed {
                lines.push(old.max(1));
                in_hunk_changed = true;
            }
            if line.starts_with('-') {
                old += 1;
            }
        } else {
            in_hunk_changed = false;
            old += 1;
        }
    }
    lines
}

/// Reads the report of `php-cs-fixer fix --dry-run --diff --format=json`: one finding for every
/// changed region of a file, named after the fixers that apply to the file.
///
/// # Errors
/// [`QualityError::Failed`] if `json` is no PHP CS Fixer report.
pub fn parse_csfixer(
    json: &str,
    path_of: &dyn Fn(&str) -> PathBuf,
) -> Result<ToolReport, QualityError> {
    let value: Value = serde_json::from_str(json).map_err(|err| QualityError::Failed {
        tool: QualityTool::PhpCsFixer.name(),
        message: format!("the report is not JSON ({err})"),
    })?;
    let mut report = ToolReport::default();
    for file in value["files"].as_array().into_iter().flatten() {
        let fixers: Vec<&str> = file["appliedFixers"]
            .as_array()
            .map(|names| names.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        let message = if fixers.is_empty() {
            "The file does not follow the ruleset".to_owned()
        } else {
            format!("Should be fixed: {}", fixers.join(", "))
        };
        let mut lines = changed_lines(file["diff"].as_str().unwrap_or_default());
        if lines.is_empty() {
            lines.push(1);
        }
        report.files.push(FileFindings {
            path: path_of(file["name"].as_str().unwrap_or_default()),
            findings: lines
                .into_iter()
                .map(|line| Finding {
                    line,
                    column: None,
                    severity: FindingSeverity::Warning,
                    message: message.clone(),
                    identifier: fixers.join(","),
                })
                .collect(),
        });
    }
    Ok(report)
}

fn number(value: &Value) -> Option<u32> {
    value.as_u64().and_then(|n| u32::try_from(n).ok())
}

/// Reads the report of `phpstan analyse --error-format=json`. `path_of` turns a path of the
/// report into one of this system.
///
/// # Errors
/// [`QualityError::Failed`] if `json` is no PHPStan report.
pub fn parse_phpstan(
    json: &str,
    path_of: &dyn Fn(&str) -> PathBuf,
) -> Result<ToolReport, QualityError> {
    let value: Value = serde_json::from_str(json).map_err(|err| QualityError::Failed {
        tool: QualityTool::PhpStan.name(),
        message: format!("the report is not JSON ({err})"),
    })?;
    let mut report = ToolReport::default();
    if let Some(files) = value["files"].as_object() {
        for (name, file) in files {
            // PHPStan names a file in the context of a trait as `file.php (in context of ...)`.
            let name = name.split(" (in context of").next().unwrap_or(name);
            let findings: Vec<Finding> = file["messages"]
                .as_array()
                .map(|messages| {
                    messages
                        .iter()
                        .map(|message| Finding {
                            line: number(&message["line"]).unwrap_or(1).max(1),
                            column: None,
                            severity: FindingSeverity::Error,
                            message: message["message"].as_str().unwrap_or_default().to_owned(),
                            identifier: message["identifier"]
                                .as_str()
                                .unwrap_or_default()
                                .to_owned(),
                        })
                        .collect()
                })
                .unwrap_or_default();
            if !findings.is_empty() {
                report.files.push(FileFindings {
                    path: path_of(name),
                    findings,
                });
            }
        }
    }
    report.errors = value["errors"]
        .as_array()
        .map(|errors| {
            errors
                .iter()
                .filter_map(|error| error.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    Ok(report)
}

/// Reads the report of `phpcs --report=json`.
///
/// # Errors
/// [`QualityError::Failed`] if `json` is no PHP_CodeSniffer report.
pub fn parse_phpcs(
    json: &str,
    path_of: &dyn Fn(&str) -> PathBuf,
) -> Result<ToolReport, QualityError> {
    let value: Value = serde_json::from_str(json).map_err(|err| QualityError::Failed {
        tool: QualityTool::PhpCs.name(),
        message: format!("the report is not JSON ({err})"),
    })?;
    let mut report = ToolReport::default();
    if let Some(files) = value["files"].as_object() {
        for (name, file) in files {
            let findings: Vec<Finding> = file["messages"]
                .as_array()
                .map(|messages| {
                    messages
                        .iter()
                        .map(|message| Finding {
                            line: number(&message["line"]).unwrap_or(1).max(1),
                            column: number(&message["column"]),
                            severity: if message["type"].as_str() == Some("WARNING") {
                                FindingSeverity::Warning
                            } else {
                                FindingSeverity::Error
                            },
                            message: message["message"].as_str().unwrap_or_default().to_owned(),
                            identifier: message["source"].as_str().unwrap_or_default().to_owned(),
                        })
                        .collect()
                })
                .unwrap_or_default();
            if !findings.is_empty() {
                report.files.push(FileFindings {
                    path: path_of(name),
                    findings,
                });
            }
        }
    }
    Ok(report)
}

/// What a tool wrote when it gave no report: the first lines of its messages.
fn failure(tool: QualityTool, output: &PhpOutput) -> QualityError {
    let text = if output.stderr.trim().is_empty() {
        output.stdout.trim()
    } else {
        output.stderr.trim()
    };
    let message: Vec<&str> = text.lines().take(6).collect();
    QualityError::Failed {
        tool: tool.name(),
        message: if message.is_empty() {
            format!("it ended with the code {:?}", output.code)
        } else {
            message.join("\n")
        },
    }
}

fn local_path(interpreter: &PhpInterpreter, root: &Path, name: &str) -> PathBuf {
    let local = interpreter.local_paths_in(name);
    let path = PathBuf::from(&local);
    if path.is_absolute() || name == "STDIN" {
        path
    } else {
        root.join(local)
    }
}

/// Runs PHPStan on `target` and reads its report. Blocks: call it off the UI thread.
///
/// # Errors
/// [`QualityError`] if there is no PHPStan, PHP cannot run it, or it gives no report.
pub fn run_phpstan(
    interpreter: &PhpInterpreter,
    root: &Path,
    program: &str,
    options: &PhpStanOptions,
    target: Target<'_>,
) -> Result<ToolReport, QualityError> {
    // The text of the editor goes through a temporary file, which only a program on this
    // system can read.
    let local =
        matches!(interpreter.location(), crate::Location::Local) && interpreter.forwards_input();
    let temp = match target {
        Target::File {
            text: Some(text), ..
        } if options.editor_mode && local => {
            let path = std::env::temp_dir().join(format!(
                "phpr-phpstan-{}-{}.php",
                std::process::id(),
                TEMP_COUNTER.fetch_add(1, std::sync::atomic::Ordering::SeqCst)
            ));
            fs::write(&path, text).map_err(|err| QualityError::Failed {
                tool: QualityTool::PhpStan.name(),
                message: format!("cannot write a temporary file: {err}"),
            })?;
            Some(path)
        }
        _ => None,
    };
    let args = phpstan_arguments(root, program, options, target, interpreter, temp.as_deref());
    let output = args.and_then(|args| {
        interpreter
            .run_within(args, Some(RUN_LIMIT))
            .map_err(QualityError::from)
    });
    if let Some(temp) = &temp {
        let _ = fs::remove_file(temp);
    }
    let output = output?;
    // 0: nothing found, 1: findings; anything else is the tool's own trouble.
    if !matches!(output.code, Some(0 | 1)) || !output.stdout.trim_start().starts_with('{') {
        return Err(failure(QualityTool::PhpStan, &output));
    }
    parse_phpstan(&output.stdout, &|name| local_path(interpreter, root, name))
}

static TEMP_COUNTER: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Runs PHP_CodeSniffer on `target` and reads its report. Blocks: call it off the UI thread.
///
/// # Errors
/// [`QualityError`] if there is no PHP_CodeSniffer, PHP cannot run it, or it gives no report.
pub fn run_phpcs(
    interpreter: &PhpInterpreter,
    root: &Path,
    program: &str,
    options: &PhpCsOptions,
    target: Target<'_>,
) -> Result<ToolReport, QualityError> {
    // The text of the editor goes in as standard input, which a container does not forward.
    let target = match target {
        Target::File {
            path,
            text: Some(_),
        } if !interpreter.forwards_input() => Target::File { path, text: None },
        other => other,
    };
    let args = phpcs_arguments(root, program, options, target, interpreter)?;
    let input = match target {
        Target::File {
            text: Some(text), ..
        } => Some(text.as_bytes()),
        _ => None,
    };
    let output = interpreter.run_with_input(args, input, Some(RUN_LIMIT))?;
    // 0: clean, 1 and 2: violations, 3 and more: the tool's own trouble.
    if !matches!(output.code, Some(0..=2)) || !output.stdout.trim_start().starts_with('{') {
        return Err(failure(QualityTool::PhpCs, &output));
    }
    let stdin_path = match target {
        Target::File {
            path,
            text: Some(_),
        } => Some(path.to_owned()),
        _ => None,
    };
    parse_phpcs(&output.stdout, &|name| match (&stdin_path, name) {
        (Some(path), "STDIN") => path.clone(),
        _ => local_path(interpreter, root, name),
    })
}

/// Runs PHP CS Fixer on `target` without changing anything and reads what it would change.
/// Blocks: call it off the UI thread.
///
/// # Errors
/// [`QualityError`] if there is no PHP CS Fixer, PHP cannot run it, or it gives no report.
pub fn run_csfixer(
    interpreter: &PhpInterpreter,
    root: &Path,
    program: &str,
    options: &PhpCsFixerOptions,
    target: Target<'_>,
) -> Result<ToolReport, QualityError> {
    // The text of the editor goes through a temporary file, which only a program on this
    // system can read.
    let local =
        matches!(interpreter.location(), crate::Location::Local) && interpreter.forwards_input();
    let (args, temp, original) = match target {
        Target::File { path, text } => {
            let temp = match text {
                Some(text) if local => {
                    let temp = std::env::temp_dir().join(format!(
                        "phpr-csfixer-{}-{}.php",
                        std::process::id(),
                        TEMP_COUNTER.fetch_add(1, std::sync::atomic::Ordering::SeqCst)
                    ));
                    fs::write(&temp, text).map_err(|err| QualityError::Failed {
                        tool: QualityTool::PhpCsFixer.name(),
                        message: format!("cannot write a temporary file: {err}"),
                    })?;
                    Some(temp)
                }
                _ => None,
            };
            let checked = temp.as_deref().unwrap_or(path);
            (
                csfixer_arguments(root, program, options, checked, true),
                temp,
                Some(path.to_owned()),
            )
        }
        Target::Project => (
            csfixer_project_arguments(root, program, options),
            None,
            None,
        ),
    };
    let output = args.and_then(|args| {
        interpreter
            .run_within(args, Some(RUN_LIMIT))
            .map_err(QualityError::from)
    });
    if let Some(temp) = &temp {
        let _ = fs::remove_file(temp);
    }
    let output = output?;
    // 0: nothing to fix, 8: something to fix; anything else is the tool's own trouble.
    let json = output.stdout.trim_start();
    if !matches!(output.code, Some(0 | 8)) || !json.starts_with('{') {
        return Err(failure(QualityTool::PhpCsFixer, &output));
    }
    let mut report = parse_csfixer(&output.stdout, &|name| match (&temp, &original) {
        (Some(temp), Some(original)) if Path::new(name) == temp => original.clone(),
        _ => local_path(interpreter, root, name),
    })?;
    // A temporary file may be reported under a name this system spells differently.
    if let (Some(original), true) = (&original, temp.is_some()) {
        for file in &mut report.files {
            file.path.clone_from(original);
        }
    }
    Ok(report)
}

/// Fixes the file with PHP CS Fixer, in place. Blocks: call it off the UI thread.
///
/// # Errors
/// [`QualityError`] if there is no PHP CS Fixer, PHP cannot run it, or it fails.
pub fn fix_file(
    interpreter: &PhpInterpreter,
    root: &Path,
    program: &str,
    options: &PhpCsFixerOptions,
    path: &Path,
) -> Result<(), QualityError> {
    let args = csfixer_arguments(root, program, options, path, false)?;
    let output = interpreter.run_within(args, Some(RUN_LIMIT))?;
    // 0: fixed or nothing to fix.
    if output.code == Some(0) {
        Ok(())
    } else {
        Err(failure(QualityTool::PhpCsFixer, &output))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn identity(name: &str) -> PathBuf {
        PathBuf::from(name)
    }

    const PHPSTAN: &str = r#"{"totals":{"errors":1,"file_errors":2},"files":{
        "/p/src/A.php":{"errors":2,"messages":[
            {"message":"Call to undefined function foo().","line":5,"ignorable":true,"identifier":"function.notFound"},
            {"message":"Parameter #1 $x expects int, string given.","line":9,"ignorable":true}]},
        "/p/src/B.php (in context of class B)":{"errors":0,"messages":[]},
        "/p/src/T.php (in context of class C)":{"errors":1,"messages":[{"message":"m","line":0}]}},
        "errors":["Ignored error pattern #x# was not matched."]}"#;

    #[test]
    fn a_phpstan_report_gives_files_lines_and_identifiers() {
        let report = parse_phpstan(PHPSTAN, &identity).unwrap_or_default();
        assert_eq!(
            report.errors,
            ["Ignored error pattern #x# was not matched."]
        );
        assert_eq!(report.files.len(), 2, "a file without messages is left out");
        let a = &report.files[0];
        assert_eq!(a.path, PathBuf::from("/p/src/A.php"));
        assert_eq!(a.findings.len(), 2);
        assert_eq!(a.findings[0].line, 5);
        assert_eq!(a.findings[0].identifier, "function.notFound");
        assert_eq!(a.findings[0].column, None);
        assert_eq!(a.findings[1].identifier, "");
        // The context of a trait is not part of the file name; line 0 becomes line 1.
        assert_eq!(report.files[1].path, PathBuf::from("/p/src/T.php"));
        assert_eq!(report.files[1].findings[0].line, 1);
    }

    const PHPCS: &str = r#"{"totals":{"errors":1,"warnings":1,"fixable":1},"files":{
        "/p/src/A.php":{"errors":1,"warnings":1,"messages":[
            {"message":"Missing doc comment","source":"PEAR.Commenting.FileComment.Missing","severity":5,"fixable":false,"type":"ERROR","line":2,"column":1},
            {"message":"Line exceeds 120 characters","source":"Generic.Files.LineLength.TooLong","severity":5,"fixable":false,"type":"WARNING","line":7,"column":121}]},
        "/p/src/Clean.php":{"errors":0,"warnings":0,"messages":[]}}}"#;

    #[test]
    fn a_phpcs_report_gives_columns_types_and_sniff_names() {
        let report = parse_phpcs(PHPCS, &identity).unwrap_or_default();
        assert_eq!(report.files.len(), 1);
        let findings = &report.files[0].findings;
        assert_eq!(findings[0].severity, FindingSeverity::Error);
        assert_eq!(findings[0].column, Some(1));
        assert_eq!(
            findings[0].identifier,
            "PEAR.Commenting.FileComment.Missing"
        );
        assert_eq!(findings[1].severity, FindingSeverity::Warning);
        assert_eq!((findings[1].line, findings[1].column), (7, Some(121)));
    }

    #[test]
    fn text_that_is_no_report_is_an_error() {
        assert!(parse_phpstan("Fatal error: x", &identity).is_err());
        assert!(parse_phpcs("", &identity).is_err());
    }

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("phpr-quality-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap_or_default();
        dir
    }

    fn php(root: &Path) -> PhpInterpreter {
        PhpInterpreter::for_directory(root, &crate::PhpPaths::default())
    }

    #[test]
    fn the_program_is_the_configured_one_or_in_vendor_bin() {
        let root = temp("program");
        assert!(matches!(
            find_program(&root, QualityTool::PhpStan, ""),
            Err(QualityError::NotInstalled { .. })
        ));
        assert_eq!(
            find_program(&root, QualityTool::PhpStan, " /opt/phpstan.phar ").unwrap_or_default(),
            "/opt/phpstan.phar"
        );
        fs::create_dir_all(root.join("vendor").join("bin")).unwrap_or_default();
        fs::write(root.join("vendor/bin/phpstan"), "").unwrap_or_default();
        assert_eq!(
            find_program(&root, QualityTool::PhpStan, "").unwrap_or_default(),
            "vendor/bin/phpstan"
        );
        // The vendor folder of composer.json counts.
        fs::create_dir_all(root.join("libs").join("bin")).unwrap_or_default();
        fs::write(root.join("libs/bin/phpcs"), "").unwrap_or_default();
        fs::write(
            root.join("composer.json"),
            r#"{"config":{"vendor-dir":"libs"}}"#,
        )
        .unwrap_or_default();
        assert_eq!(
            find_program(&root, QualityTool::PhpCs, "").unwrap_or_default(),
            "libs/bin/phpcs"
        );
        let _ = fs::remove_dir_all(&root);
    }

    fn strings(args: &[OsString]) -> Vec<String> {
        args.iter()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn phpstan_gets_the_level_unless_a_configuration_decides() {
        let root = temp("stan-args");
        let options = PhpStanOptions {
            level: 6,
            configuration_file: String::new(),
            autoload_file: "bootstrap.php".to_owned(),
            memory_limit: "1G".to_owned(),
            editor_mode: true,
        };
        let file = root.join("src").join("A.php");
        let interpreter = php(&root);
        let args = phpstan_arguments(
            &root,
            "vendor/bin/phpstan",
            &options,
            Target::File {
                path: &file,
                text: None,
            },
            &interpreter,
            None,
        )
        .unwrap_or_default();
        let args = strings(&args);
        assert_eq!(
            args[..3],
            ["vendor/bin/phpstan", "analyse", "--error-format=json"]
        );
        assert!(args.contains(&"--level=6".to_owned()));
        assert!(args.contains(&"--memory-limit=1G".to_owned()));
        assert!(
            args.windows(2)
                .any(|w| w == ["--autoload-file", "bootstrap.php"])
        );
        assert_eq!(
            args.last().map(String::as_str),
            Some(file.to_string_lossy().as_ref())
        );

        let with_config = PhpStanOptions {
            configuration_file: "phpstan.neon".to_owned(),
            ..options.clone()
        };
        let args = strings(
            &phpstan_arguments(
                &root,
                "p",
                &with_config,
                Target::File {
                    path: &file,
                    text: Some("x"),
                },
                &interpreter,
                Some(Path::new("/tmp/x.php")),
            )
            .unwrap_or_default(),
        );
        assert!(!args.iter().any(|arg| arg.starts_with("--level")));
        assert!(
            args.windows(2)
                .any(|w| w == ["--configuration", "phpstan.neon"])
        );
        assert!(args.contains(&"--tmp-file=/tmp/x.php".to_owned()));
        assert!(args.iter().any(|arg| arg.starts_with("--instead-of=")));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_project_run_needs_paths_or_a_configuration() {
        let root = temp("paths");
        let options = PhpStanOptions {
            level: 4,
            configuration_file: String::new(),
            autoload_file: String::new(),
            memory_limit: String::new(),
            editor_mode: false,
        };
        let interpreter = php(&root);
        let run = |root: &Path| {
            phpstan_arguments(root, "p", &options, Target::Project, &interpreter, None)
        };
        assert!(matches!(run(&root), Err(QualityError::NoPaths { .. })));
        fs::create_dir_all(root.join("src")).unwrap_or_default();
        assert_eq!(
            strings(&run(&root).unwrap_or_default())
                .last()
                .map(String::as_str),
            Some("src")
        );
        // With a configuration file the tool knows its paths.
        fs::write(root.join("phpstan.neon"), "").unwrap_or_default();
        assert!(!strings(&run(&root).unwrap_or_default()).contains(&"src".to_owned()));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn phpcs_reads_the_text_of_the_editor_from_standard_input() {
        let root = temp("cs-args");
        let options = PhpCsOptions {
            standard: "PSR12".to_owned(),
            extensions: "php,inc".to_owned(),
            installed_standards_path: Some("/rules".to_owned()),
        };
        let file = root.join("A.php");
        let interpreter = php(&root);
        let args = strings(
            &phpcs_arguments(
                &root,
                "vendor/bin/phpcs",
                &options,
                Target::File {
                    path: &file,
                    text: Some("<?php"),
                },
                &interpreter,
            )
            .unwrap_or_default(),
        );
        assert!(args.contains(&"--report=json".to_owned()));
        assert!(args.contains(&"--standard=PSR12".to_owned()));
        assert!(args.contains(&"--extensions=php,inc".to_owned()));
        assert!(
            args.windows(3)
                .any(|w| w == ["--runtime-set", "installed_paths", "/rules"])
        );
        assert_eq!(args.last().map(String::as_str), Some("-"));
        assert!(args.iter().any(|arg| arg.starts_with("--stdin-path=")));
        let _ = fs::remove_dir_all(&root);
    }

    const CSFIXER: &str = r#"{"about":{"version":"3.0"},"files":[{"name":"src/A.php","appliedFixers":["braces","single_blank_line_at_eof"],"diff":"--- /p/src/A.php\n+++ /p/src/A.php\n@@ -1,6 +1,6 @@\n <?php\n \n-class A{\n+class A\n+{\n     function f() {}\n }\n@@ -20,3 +21,3 @@\n x\n-y\n+z\n"}],"time":{"total":0.1},"memory":10}"#;

    #[test]
    fn a_php_cs_fixer_report_marks_every_changed_region_with_the_fixers() {
        let report =
            parse_csfixer(CSFIXER, &|name| PathBuf::from("/p").join(name)).unwrap_or_default();
        assert_eq!(report.files.len(), 1);
        assert_eq!(report.files[0].path, PathBuf::from("/p/src/A.php"));
        let lines: Vec<u32> = report.files[0].findings.iter().map(|f| f.line).collect();
        assert_eq!(lines, [3, 21]);
        assert_eq!(
            report.files[0].findings[0].message,
            "Should be fixed: braces, single_blank_line_at_eof"
        );
        assert!(parse_csfixer("nope", &identity).is_err());
    }

    #[test]
    fn the_ruleset_is_a_built_in_set_a_rule_list_or_a_configuration_file() {
        let root = temp("fixer-args");
        let run = |ruleset: &str, risky: bool| {
            let options = PhpCsFixerOptions {
                ruleset: ruleset.to_owned(),
                allow_risky: risky,
            };
            strings(
                &csfixer_arguments(
                    &root,
                    "vendor/bin/php-cs-fixer",
                    &options,
                    Path::new("a.php"),
                    true,
                )
                .unwrap_or_default(),
            )
        };
        let args = run("PSR2", true);
        assert_eq!(args[..2], ["vendor/bin/php-cs-fixer", "fix"]);
        assert!(args.contains(&"--rules=@PSR2".to_owned()));
        assert!(args.contains(&"--allow-risky=yes".to_owned()));
        assert!(args.contains(&"--dry-run".to_owned()));
        assert!(args.contains(&"--format=json".to_owned()));
        assert_eq!(args.last().map(String::as_str), Some("a.php"));
        assert!(run("@Symfony", false).contains(&"--rules=@Symfony".to_owned()));
        assert!(
            run("@PSR12,array_syntax", false).contains(&"--rules=@PSR12,array_syntax".to_owned())
        );
        assert!(!run("PSR2", false).contains(&"--allow-risky=yes".to_owned()));
        // A file that exists is the configuration.
        fs::write(root.join("my.php-cs-fixer.php"), "").unwrap_or_default();
        assert!(
            run("my.php-cs-fixer.php", false).contains(&"--config=my.php-cs-fixer.php".to_owned())
        );
        // Without a ruleset the project's own file decides.
        assert!(
            !run("", false)
                .iter()
                .any(|a| a.starts_with("--rules") || a.starts_with("--config"))
        );
        let _ = fs::remove_dir_all(&root);
    }
}
