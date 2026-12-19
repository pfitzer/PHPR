//! PHPStan and PHP_CodeSniffer in the window: when they run on the file in the editor (the run
//! mode of their settings), what they find as problems of the editor and of the `Problems` tool
//! window, and what is said when a tool itself fails (`docs/parity/quality-tools.md`).

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash as _, Hasher as _};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use gpui_kit::gpui::{AppContext as _, Context, Entity};
use phpr_lsp::{Diagnostic, FileDiagnostics, Severity};
use phpr_project::{
    FileFindings, FindingSeverity, PhpCsFixerOptions, PhpCsOptions, PhpInterpreter, PhpStanOptions,
    QualityError, QualityTool, Target, ToolReport, find_program, fix_file, project_key,
    run_csfixer, run_phpcs, run_phpstan,
};
use phpr_settings::{QualityRun, QualityRunMode, QualityTools, WarningSeverity};

use super::MainWindow;
use crate::editor_view::EditorView;

/// A short pause for `On the fly`, so that typing does not start a run for every key.
const ON_THE_FLY: Duration = Duration::from_millis(300);

/// Why a run is wanted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Trigger {
    /// The file was opened.
    Open,
    /// The text changed.
    Edit,
    /// The file was saved.
    Save,
}

/// The tools in the order of the state arrays.
const TOOLS: [QualityTool; 3] = [
    QualityTool::PhpStan,
    QualityTool::PhpCs,
    QualityTool::PhpCsFixer,
];

fn slot(tool: QualityTool) -> usize {
    match tool {
        QualityTool::PhpStan => 0,
        QualityTool::PhpCs => 1,
        QualityTool::PhpCsFixer => 2,
    }
}

/// What the window knows about the runs of the tools.
#[derive(Debug, Default)]
pub(super) struct QualityState {
    /// Identifies the latest request of a tool, so that an older wait does nothing.
    seq: [u64; 3],
    /// A run is going on.
    running: [bool; 3],
    /// A file that wanted a run while one was going on.
    pending: [Option<PathBuf>; 3],
    /// When the last run started.
    last_start: [Option<Instant>; 3],
    /// What was last said about a failure of the tool, so that it is said once.
    last_error: [Option<String>; 3],
    /// What the tools found in the files of the project, from the last project run.
    pub(super) project: Vec<FileDiagnostics>,
    /// What the language server found in the files of the project, from the last refresh.
    pub(super) server_project: Vec<FileDiagnostics>,
}

/// The settings of one tool as a run needs them.
fn run_of(tools: &QualityTools, tool: QualityTool) -> (&QualityRun, bool, &str) {
    match tool {
        QualityTool::PhpStan => (
            &tools.phpstan.run,
            tools.phpstan.inspection,
            &tools.phpstan.path,
        ),
        QualityTool::PhpCs => (&tools.phpcs.run, tools.phpcs.inspection, &tools.phpcs.path),
        QualityTool::PhpCsFixer => (
            &tools.php_cs_fixer.run,
            tools.php_cs_fixer.inspection,
            &tools.php_cs_fixer.path,
        ),
    }
}

fn fixer_options(tools: &QualityTools) -> PhpCsFixerOptions {
    PhpCsFixerOptions {
        ruleset: tools.php_cs_fixer.ruleset.clone(),
        allow_risky: tools.php_cs_fixer.allow_risky,
    }
}

fn stan_options(tools: &QualityTools) -> PhpStanOptions {
    PhpStanOptions {
        level: tools.phpstan.level,
        configuration_file: tools.phpstan.configuration_file.clone(),
        autoload_file: tools.phpstan.autoload_file.clone(),
        memory_limit: tools.phpstan.memory_limit.clone(),
        editor_mode: tools.phpstan.editor_mode,
    }
}

fn cs_options(tools: &QualityTools) -> PhpCsOptions {
    PhpCsOptions {
        standard: tools.phpcs.standard.clone(),
        extensions: tools.phpcs.extensions.clone(),
        installed_standards_path: tools.phpcs.installed_standards_path.clone(),
    }
}

/// Whether `tool` checks the file at all (PHP_CodeSniffer: its extensions).
fn checks(tools: &QualityTools, tool: QualityTool, path: &Path) -> bool {
    let extension = path
        .extension()
        .map(|extension| extension.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    match tool {
        QualityTool::PhpStan | QualityTool::PhpCsFixer => extension == "php",
        QualityTool::PhpCs => tools.phpcs.extensions.split(',').any(|wanted| {
            wanted
                .trim()
                .trim_start_matches('.')
                .eq_ignore_ascii_case(&extension)
        }),
    }
}

/// How long to wait before a run for `trigger`, or `None` if this mode does not run for it.
fn delay(run: &QualityRun, trigger: Trigger) -> Option<Duration> {
    match (run.mode, trigger) {
        (_, Trigger::Open) => Some(Duration::ZERO),
        (QualityRunMode::OnTheFly, Trigger::Edit) => Some(ON_THE_FLY),
        (QualityRunMode::OnIdle, Trigger::Edit) => {
            Some(Duration::from_millis(u64::from(run.idle_threshold_ms)))
        }
        (QualityRunMode::OnSave, Trigger::Save) => Some(Duration::ZERO),
        (QualityRunMode::OnTheFly | QualityRunMode::OnIdle, Trigger::Save) => Some(Duration::ZERO),
        (QualityRunMode::OnSave, Trigger::Edit) => None,
    }
}

/// The findings of a file as problems of the editor.
fn diagnostics(tools: &QualityTools, tool: QualityTool, file: &FileFindings) -> Vec<Diagnostic> {
    let mut items = Vec::new();
    for finding in &file.findings {
        let severity = match (tool, finding.severity) {
            (_, FindingSeverity::Error) => Severity::Error,
            // PHP CS Fixer's validation is a weak warning in PhpStorm.
            (QualityTool::PhpCsFixer, FindingSeverity::Warning) => Severity::Information,
            (_, FindingSeverity::Warning) => match tools.phpcs.show_warning_as {
                Some(WarningSeverity::Error) => Severity::Error,
                Some(WarningSeverity::Warning) => Severity::Warning,
                Some(WarningSeverity::WeakWarning) => Severity::Information,
                Some(WarningSeverity::Information) => Severity::Hint,
                None => continue,
            },
        };
        let (character, end_character) = match finding.column {
            Some(column) => (column.saturating_sub(1), column),
            // The whole line: the editor cuts the end at the line.
            None => (0, u32::MAX / 2),
        };
        let show_code = match tool {
            QualityTool::PhpStan => true,
            QualityTool::PhpCs => tools.phpcs.show_sniff_name,
            QualityTool::PhpCsFixer => false,
        };
        items.push(Diagnostic {
            line: finding.line.saturating_sub(1),
            character,
            end_line: finding.line.saturating_sub(1),
            end_character,
            severity,
            message: format!("{}: {}", tool.name(), finding.message),
            code: if show_code {
                finding.identifier.clone()
            } else {
                String::new()
            },
        });
    }
    items
}

fn text_hash(text: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

impl MainWindow {
    /// A file was opened, edited or saved: runs the tools whose run mode wants that, after their
    /// pause.
    pub(super) fn schedule_quality(
        &mut self,
        path: &Path,
        trigger: Trigger,
        cx: &mut Context<Self>,
    ) {
        let Some(project) = self.project_view.read(cx).project_root() else {
            return;
        };
        if !path.starts_with(&project) {
            return;
        }
        let tools = self.session.quality_tools(&project_key(&project));
        for tool in TOOLS {
            let (run, enabled, _) = run_of(&tools, tool);
            if !enabled || !checks(&tools, tool, path) {
                continue;
            }
            let Some(wait) = delay(run, trigger) else {
                continue;
            };
            let index = slot(tool);
            self.quality.seq[index] += 1;
            let (seq, path) = (self.quality.seq[index], path.to_owned());
            cx.spawn(async move |this, cx| {
                if !wait.is_zero() {
                    cx.background_executor().timer(wait).await;
                }
                this.update(cx, |this, cx| {
                    if this.quality.seq[index] == seq {
                        this.request_quality(tool, path, cx);
                    }
                })
                .ok();
            })
            .detach();
        }
    }

    /// Starts a run of `tool` on a file, or remembers it for after the one that is going on. The
    /// minimum interval since the last start is kept.
    fn request_quality(&mut self, tool: QualityTool, path: PathBuf, cx: &mut Context<Self>) {
        let index = slot(tool);
        if self.quality.running[index] {
            self.quality.pending[index] = Some(path);
            return;
        }
        let Some(project) = self.project_view.read(cx).project_root() else {
            return;
        };
        let tools = self.session.quality_tools(&project_key(&project));
        let minimum = Duration::from_millis(u64::from(run_of(&tools, tool).0.minimum_interval_ms));
        if let Some(since) = self.quality.last_start[index].map(|start| start.elapsed())
            && since < minimum
        {
            // Too soon after the last run: wait the rest of the interval, then run what is newest.
            self.quality.pending[index] = Some(path);
            let (seq, left) = (self.quality.seq[index], minimum - since);
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(left).await;
                this.update(cx, |this, cx| {
                    if this.quality.seq[index] == seq
                        && !this.quality.running[index]
                        && let Some(path) = this.quality.pending[index].take()
                    {
                        this.request_quality(tool, path, cx);
                    }
                })
                .ok();
            })
            .detach();
            return;
        }
        self.start_quality(tool, path, project, tools, cx);
    }

    /// The editor that shows `path`, if any.
    fn editor_of(&self, path: &Path, cx: &Context<Self>) -> Option<Entity<EditorView>> {
        self.tabs
            .all()
            .find(|editor| editor.read(cx).path() == Some(path))
            .cloned()
    }

    fn start_quality(
        &mut self,
        tool: QualityTool,
        path: PathBuf,
        project: PathBuf,
        tools: QualityTools,
        cx: &mut Context<Self>,
    ) {
        let index = slot(tool);
        if !self.session.is_trusted(&project) {
            self.report_quality_failure(
                tool,
                "the project is not trusted: trust it to run the tool".to_owned(),
                cx,
            );
            return;
        }
        let text = self
            .editor_of(&path, cx)
            .map(|editor| editor.read(cx).document().buffer().text());
        let started_with = text.as_deref().map(text_hash);
        self.quality.running[index] = true;
        self.quality.last_start[index] = Some(Instant::now());
        let environment = self.quality_environment(&project, &path, cx);
        let (file, root) = (path.clone(), project.clone());
        cx.spawn(async move |this, cx| {
            let target_path = file.clone();
            let configured = run_of(&tools, tool).2.to_owned();
            let result = cx
                .background_spawn(async move {
                    let interpreter = environment()?;
                    let program = find_program(&root, tool, &configured)?;
                    // A file that is not modified is checked as it is on disk.
                    let target = Target::File {
                        path: &target_path,
                        text: text.as_deref(),
                    };
                    match tool {
                        QualityTool::PhpStan => run_phpstan(
                            &interpreter,
                            &root,
                            &program,
                            &stan_options(&tools),
                            target,
                        )
                        .map(|report| (report, tools)),
                        QualityTool::PhpCs => {
                            run_phpcs(&interpreter, &root, &program, &cs_options(&tools), target)
                                .map(|report| (report, tools))
                        }
                        QualityTool::PhpCsFixer => run_csfixer(
                            &interpreter,
                            &root,
                            &program,
                            &fixer_options(&tools),
                            target,
                        )
                        .map(|report| (report, tools)),
                    }
                })
                .await;
            this.update(cx, |this, cx| {
                this.finish_quality(tool, &file, started_with, result, cx);
            })
            .ok();
        })
        .detach();
    }

    /// What the tool found, or why it could not: shown in the editor and the Problems window.
    fn finish_quality(
        &mut self,
        tool: QualityTool,
        path: &Path,
        started_with: Option<u64>,
        result: Result<(ToolReport, QualityTools), QualityError>,
        cx: &mut Context<Self>,
    ) {
        let index = slot(tool);
        self.quality.running[index] = false;
        match result {
            Ok((report, tools)) => {
                self.quality.last_error[index] = None;
                // The findings belong to the text the run started with.
                let current = self
                    .editor_of(path, cx)
                    .map(|editor| text_hash(&editor.read(cx).document().buffer().text()));
                if started_with.is_none() || started_with == current {
                    let items = report
                        .files
                        .iter()
                        .find(|file| file.path == path)
                        .map(|file| diagnostics(&tools, tool, file))
                        .unwrap_or_default();
                    self.show_tool_problems(tool, path, &items, cx);
                }
                if let Some(message) = report.errors.first() {
                    self.report_quality_failure(tool, message.clone(), cx);
                }
            }
            Err(err) => self.report_quality_failure(tool, err.to_string(), cx),
        }
        if let Some(next) = self.quality.pending[index].take() {
            self.request_quality(tool, next, cx);
        }
    }

    /// Gives the problems of a tool to every editor of the file and refreshes the window.
    fn show_tool_problems(
        &mut self,
        tool: QualityTool,
        path: &Path,
        items: &[Diagnostic],
        cx: &mut Context<Self>,
    ) {
        for editor in self.tabs.all() {
            if editor.read(cx).path() == Some(path) {
                editor.update(cx, |editor, cx| {
                    editor.set_problems_of(tool.name(), items, cx)
                });
            }
        }
        self.sync_problems_view(cx);
        cx.notify();
    }

    /// Says, once, why a tool gave no report: the message of the status bar and the log.
    fn report_quality_failure(
        &mut self,
        tool: QualityTool,
        message: String,
        cx: &mut Context<Self>,
    ) {
        tracing::warn!(tool = tool.name(), %message, "quality tool failed");
        let index = slot(tool);
        if self.quality.last_error[index].as_ref() != Some(&message) {
            self.quality.last_error[index] = Some(message.clone());
            self.show_message(first_line(&message), cx);
        }
    }

    /// How the interpreter for a tool is found: a closure for the background, since a container
    /// is asked first.
    fn quality_environment(
        &self,
        project: &Path,
        working: &Path,
        cx: &Context<Self>,
    ) -> Box<dyn FnOnce() -> Result<PhpInterpreter, QualityError> + Send> {
        let docker = self
            .session
            .docker_target(&project_key(project))
            .map(|target| (self.docker_for(project), target));
        let (project, working) = (project.to_owned(), working.to_owned());
        let trusted = self.session.is_trusted(&project);
        let paths = self.session.php_paths();
        let _ = cx;
        Box::new(move || match docker {
            None => Ok(PhpInterpreter::for_directory(&project, &paths)),
            Some((docker, target)) => {
                let running = docker
                    .is_running(&project, &target)
                    .map_err(|err| failed(err.to_string()))?;
                let working = if working.starts_with(&project) {
                    &project
                } else {
                    &working
                };
                PhpInterpreter::for_docker_in(docker, &project, working, &target, running, trusted)
                    .map_err(QualityError::from)
            }
        })
    }

    /// Runs the tools that are switched on over the whole project, for the tab `Project Errors`;
    /// the findings are kept and shown with those of the language server.
    pub(super) fn run_project_quality(&mut self, cx: &mut Context<Self>) {
        let Some(project) = self.project_view.read(cx).project_root() else {
            return;
        };
        let tools = self.session.quality_tools(&project_key(&project));
        let wanted: Vec<QualityTool> = TOOLS
            .into_iter()
            .filter(|tool| run_of(&tools, *tool).1)
            .collect();
        if wanted.is_empty() || !self.session.is_trusted(&project) {
            if !self.quality.project.is_empty() {
                self.quality.project.clear();
            }
            return;
        }
        let environment = self.quality_environment(&project, &project, cx);
        cx.spawn(async move |this, cx| {
            let root = project.clone();
            let (results, tools) = cx
                .background_spawn(async move {
                    let mut results = Vec::new();
                    let interpreter = match environment() {
                        Ok(interpreter) => interpreter,
                        Err(err) => {
                            return (
                                wanted
                                    .iter()
                                    .map(|tool| (*tool, Err(failed(err.to_string()))))
                                    .collect::<Vec<_>>(),
                                tools,
                            );
                        }
                    };
                    for tool in wanted {
                        let configured = run_of(&tools, tool).2.to_owned();
                        let report =
                            find_program(&root, tool, &configured).and_then(|program| match tool {
                                QualityTool::PhpStan => run_phpstan(
                                    &interpreter,
                                    &root,
                                    &program,
                                    &stan_options(&tools),
                                    Target::Project,
                                ),
                                QualityTool::PhpCs => run_phpcs(
                                    &interpreter,
                                    &root,
                                    &program,
                                    &cs_options(&tools),
                                    Target::Project,
                                ),
                                QualityTool::PhpCsFixer => run_csfixer(
                                    &interpreter,
                                    &root,
                                    &program,
                                    &fixer_options(&tools),
                                    Target::Project,
                                ),
                            });
                        results.push((tool, report));
                    }
                    (results, tools)
                })
                .await;
            this.update(cx, |this, cx| {
                let mut files: Vec<FileDiagnostics> = Vec::new();
                for (tool, result) in results {
                    match result {
                        Ok(report) => {
                            this.quality.last_error[slot(tool)] = None;
                            for file in &report.files {
                                let items = diagnostics(&tools, tool, file);
                                match files.iter_mut().find(|known| known.path == file.path) {
                                    Some(known) => known.items.extend(items),
                                    None => files.push(FileDiagnostics {
                                        path: file.path.clone(),
                                        items,
                                    }),
                                }
                            }
                        }
                        Err(err) => this.report_quality_failure(tool, err.to_string(), cx),
                    }
                }
                this.quality.project = files;
                this.show_project_problems(cx);
            })
            .ok();
        })
        .detach();
    }
}

fn failed(message: String) -> QualityError {
    QualityError::Failed {
        tool: "the tool",
        message,
    }
}

impl MainWindow {
    /// `PHP CS Fixer: fix the whole file`: saves the file, lets PHP CS Fixer change it on disk, and
    /// loads the result into the editor (one undo step).
    pub(super) fn fix_with_cs_fixer(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.active_editor().cloned() else {
            return;
        };
        let Some(path) = editor.read(cx).path().map(Path::to_owned) else {
            return;
        };
        let Some(project) = self.project_view.read(cx).project_root() else {
            self.show_message("Open a project to use PHP CS Fixer".to_owned(), cx);
            return;
        };
        if !self.session.is_trusted(&project) {
            self.show_message(
                "Trust the project to run PHP CS Fixer (it runs code of the project)".to_owned(),
                cx,
            );
            return;
        }
        if !checks(&QualityTools::default(), QualityTool::PhpCsFixer, &path) {
            self.show_message("PHP CS Fixer fixes PHP files".to_owned(), cx);
            return;
        }
        let tools = self.session.quality_tools(&project_key(&project));
        // What is fixed is what the editor shows.
        editor.update(cx, |editor, _| editor.save_now());
        let environment = self.quality_environment(&project, &path, cx);
        let (file, root) = (path.clone(), project.clone());
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    let interpreter = environment()?;
                    let program =
                        find_program(&root, QualityTool::PhpCsFixer, &tools.php_cs_fixer.path)?;
                    fix_file(&interpreter, &root, &program, &fixer_options(&tools), &file)
                })
                .await;
            this.update(cx, |this, cx| match result {
                Ok(()) => {
                    editor.update(cx, |editor, cx| editor.reload(cx));
                    this.show_message("PHP CS Fixer: the file is fixed".to_owned(), cx);
                }
                Err(err) => {
                    this.report_quality_failure(QualityTool::PhpCsFixer, err.to_string(), cx);
                }
            })
            .ok();
        })
        .detach();
    }
}

/// The first line of a message, for the status bar.
fn first_line(message: &str) -> String {
    message.lines().next().unwrap_or(message).to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use phpr_project::Finding;

    fn finding(column: Option<u32>, severity: FindingSeverity) -> Finding {
        Finding {
            line: 4,
            column,
            severity,
            message: "msg".to_owned(),
            identifier: "rule.id".to_owned(),
        }
    }

    #[test]
    fn the_run_mode_decides_what_starts_a_run() {
        let mut run = QualityRun::default();
        assert_eq!(
            delay(&run, Trigger::Edit),
            Some(Duration::from_millis(1500))
        );
        assert_eq!(delay(&run, Trigger::Save), Some(Duration::ZERO));
        run.mode = QualityRunMode::OnSave;
        assert_eq!(delay(&run, Trigger::Edit), None);
        assert_eq!(delay(&run, Trigger::Save), Some(Duration::ZERO));
        assert_eq!(delay(&run, Trigger::Open), Some(Duration::ZERO));
        run.mode = QualityRunMode::OnTheFly;
        assert_eq!(delay(&run, Trigger::Edit), Some(ON_THE_FLY));
    }

    #[test]
    fn phpcs_only_checks_its_extensions_and_phpstan_php_files() {
        let tools = QualityTools::default();
        assert!(checks(&tools, QualityTool::PhpCs, Path::new("/p/a.css")));
        assert!(!checks(&tools, QualityTool::PhpCs, Path::new("/p/a.md")));
        assert!(checks(&tools, QualityTool::PhpStan, Path::new("/p/a.PHP")));
        assert!(!checks(&tools, QualityTool::PhpStan, Path::new("/p/a.css")));
    }

    #[test]
    fn phpstan_marks_the_line_and_phpcs_the_column() {
        let tools = QualityTools::default();
        let stan = FileFindings {
            path: PathBuf::from("/p/a.php"),
            findings: vec![finding(None, FindingSeverity::Error)],
        };
        let items = diagnostics(&tools, QualityTool::PhpStan, &stan);
        assert_eq!((items[0].line, items[0].character), (3, 0));
        assert_eq!(items[0].message, "PHPStan: msg");
        assert_eq!(items[0].code, "rule.id");
        assert_eq!(items[0].severity, Severity::Error);

        let cs = FileFindings {
            path: PathBuf::from("/p/a.php"),
            findings: vec![
                finding(Some(7), FindingSeverity::Error),
                finding(Some(2), FindingSeverity::Warning),
            ],
        };
        let items = diagnostics(&tools, QualityTool::PhpCs, &cs);
        assert_eq!((items[0].character, items[0].end_character), (6, 7));
        assert_eq!(
            items[0].code, "",
            "the sniff name is only shown if asked for"
        );
        assert_eq!(items[1].severity, Severity::Warning);
    }

    #[test]
    fn the_severity_of_warnings_follows_the_setting() {
        let mut tools = QualityTools::default();
        let cs = FileFindings {
            path: PathBuf::from("/p/a.php"),
            findings: vec![finding(Some(1), FindingSeverity::Warning)],
        };
        tools.phpcs.show_sniff_name = true;
        tools.phpcs.show_warning_as = Some(WarningSeverity::Error);
        let items = diagnostics(&tools, QualityTool::PhpCs, &cs);
        assert_eq!(items[0].severity, Severity::Error);
        assert_eq!(items[0].code, "rule.id");
        tools.phpcs.show_warning_as = Some(WarningSeverity::WeakWarning);
        assert_eq!(
            diagnostics(&tools, QualityTool::PhpCs, &cs)[0].severity,
            Severity::Information
        );
        tools.phpcs.show_warning_as = None;
        assert!(diagnostics(&tools, QualityTool::PhpCs, &cs).is_empty());
    }

    #[test]
    fn only_the_first_line_of_a_failure_goes_to_the_status_bar() {
        assert_eq!(first_line("PHPStan failed: a\nb\nc"), "PHPStan failed: a");
    }
}
