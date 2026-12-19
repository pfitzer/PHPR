//! `Run | Run...` (`Shift+F10`), `Run Current File` (`Ctrl+Shift+F10`) and `Rerun` (`Ctrl+F5`):
//! the run configurations of the project, starting a PHP script with the interpreter of the
//! project and showing its output in the Run tool window (`docs/parity/run.md`).

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use gpui_kit::gpui::{AppContext as _, Context, Window};
use phpr_debug::Mapping;
use phpr_project::testing::{
    Configured, Runner, RunnerKind, Selection, is_test_file, test_method_at,
};
use phpr_project::wsl_shell::windows_host;
use phpr_project::{
    ComposerCommand, ComposerProgram, Docker, DockerTarget, PhpInterpreter, WslPath,
    composer_launch_with, composer_root, project_key, split_arguments, xdebug_options,
};
use phpr_settings::{ComposerExecution, RunConfiguration, RunConfigurations, RunKind};

use super::MainWindow;
use super::debugging::{
    NO_CONNECTION_AFTER, XDEBUG_CHECK_LIMIT, missing_xdebug_message, no_connection_hint,
};
use super::symbol_rename::display_name;

/// The name under which a container reaches the listener of PHPR on this system (Docker Desktop;
/// on Linux the container needs `host.docker.internal:host-gateway`, which PHPR does not write
/// into the user's Compose file).
pub(super) const DOCKER_HOST: &str = "host.docker.internal";

/// The program a run starts: `php`, or Composer of the project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Tool {
    /// `php` (or the runner of the tests) with the arguments.
    Php,
    /// Composer with the arguments, started as the settings of the project say.
    Composer(ComposerProgram),
}

impl Tool {
    /// The interpreter and the arguments that start this tool in the project folder `working`.
    fn prepare(
        self,
        interpreter: PhpInterpreter,
        working: &Path,
        arguments: Vec<OsString>,
    ) -> (PhpInterpreter, Vec<OsString>) {
        match self {
            Tool::Php => (interpreter, arguments),
            Tool::Composer(program) => {
                let launch = composer_launch_with(&interpreter, working, &program);
                let mut all: Vec<OsString> =
                    launch.prefix.into_iter().map(OsString::from).collect();
                all.extend(arguments);
                (launch.interpreter, all)
            }
        }
    }
}

/// The Composer command of an action of `Tools | Composer`.
pub(super) fn composer_command(action: &str) -> Option<ComposerCommand> {
    Some(match action {
        "ComposerInstallAction" => ComposerCommand::Install,
        "ComposerUpdateAction" => ComposerCommand::Update,
        "ComposerValidateAction" => ComposerCommand::Validate,
        "ComposerDumpAutoloadAction" => ComposerCommand::DumpAutoload,
        "ComposerDryRunUpdate" => ComposerCommand::SimulateUpdate,
        "ComposerStatusAction" => ComposerCommand::Status,
        "ComposerLicensesAction" => ComposerCommand::Licenses,
        "ComposerDiagnoseAction" => ComposerCommand::Diagnose,
        "ComposerSelfUpdateAction" => ComposerCommand::SelfUpdate,
        "ComposerClearCacheAction" => ComposerCommand::ClearCache,
        _ => return None,
    })
}

/// A test run: what it covers, how it was started and with which runner, so that `Rerun` does it
/// again.
#[derive(Debug, Clone)]
pub(super) struct TestRun {
    pub(super) selection: Selection,
    pub(super) mode: RunMode,
    /// The runner of a run configuration; none uses the one the project has.
    runner: Option<RunnerKind>,
    environment: Vec<(String, String)>,
    /// The folder the runner runs in; none is the project folder.
    working: Option<PathBuf>,
    /// The name of the run configuration, shown in the Run window.
    name: Option<String>,
}

impl TestRun {
    fn new(selection: Selection, mode: RunMode) -> TestRun {
        TestRun {
            selection,
            mode,
            runner: None,
            environment: Vec::new(),
            working: None,
            name: None,
        }
    }
}

/// How a configuration is started.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum RunMode {
    /// `Run`: the script alone.
    #[default]
    Run,
    /// `Debug`: with Xdebug, which connects to the listener of PHPR.
    Debug,
}

/// What choosing a configuration in the list does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum RunChoice {
    /// `Run...`: runs it.
    Run,
    /// `Debug...`: debugs it.
    Debug,
    /// The selector of the run widget: only makes it the selected one.
    Select,
}

/// The script of a configuration, made absolute against the working folder; `None` for a
/// configuration without one.
pub(super) fn script_path(configuration: &RunConfiguration, working: &Path) -> Option<PathBuf> {
    let script = configuration.script.trim();
    if script.is_empty() {
        return None;
    }
    let path = Path::new(script);
    Some(if path.is_absolute() {
        path.to_owned()
    } else {
        working.join(path)
    })
}

/// A folder as the debugger of the same machine or distribution names it: the Linux path for a
/// folder in WSL, else the path with forward slashes.
fn server_path(folder: &Path) -> String {
    match WslPath::parse(folder) {
        Some(wsl) => wsl.linux_path().to_owned(),
        None => folder.to_string_lossy().replace('\\', "/"),
    }
}

/// The mappings for a script that PHPR started itself: the project folder and the folder of the
/// script map to themselves (in WSL to their Linux paths), so that the connection of Xdebug needs
/// no question and the breakpoints reach the script.
pub(super) fn launch_mappings(
    project: &Path,
    script: Option<&Path>,
    docker: Option<&DockerTarget>,
) -> Vec<Mapping> {
    // In a container the project folder is the folder the container mounts it at, and nothing
    // else of this system is there (ADR 0010).
    if let Some(target) = docker {
        return vec![Mapping {
            server: target.workdir.trim_end_matches('/').to_owned(),
            local: project.to_owned(),
        }];
    }
    let mut folders = vec![project.to_owned()];
    if let Some(folder) = script
        .and_then(Path::parent)
        .filter(|folder| !folder.starts_with(project))
    {
        folders.push(folder.to_owned());
    }
    folders
        .into_iter()
        .map(|folder| Mapping {
            server: server_path(&folder),
            local: folder,
        })
        .collect()
}

/// The program and the arguments of a configuration: the script (made absolute against the
/// working folder) and what follows it.
pub(super) fn arguments_of(configuration: &RunConfiguration, working: &Path) -> Vec<OsString> {
    let mut arguments: Vec<OsString> = script_path(configuration, working)
        .map(PathBuf::into_os_string)
        .into_iter()
        .collect();
    arguments.extend(
        split_arguments(&configuration.arguments)
            .into_iter()
            .map(OsString::from),
    );
    arguments
}

/// The folder a configuration runs in: its own, or the project folder.
pub(super) fn working_folder(configuration: &RunConfiguration, project: &Path) -> PathBuf {
    let own = configuration.working_directory.trim();
    if own.is_empty() {
        project.to_owned()
    } else {
        let path = Path::new(own);
        if path.is_absolute() {
            path.to_owned()
        } else {
            project.join(path)
        }
    }
}

/// The configuration of `Run Current File`: named after the file, which runs without arguments.
pub(super) fn configuration_for_file(file: &Path, project: &Path) -> RunConfiguration {
    let relative = file.strip_prefix(project).unwrap_or(file);
    RunConfiguration {
        name: file
            .file_name()
            .map_or_else(|| "script".to_owned(), |n| n.to_string_lossy().into_owned()),
        script: relative.to_string_lossy().replace('\\', "/"),
        ..RunConfiguration::default()
    }
}

/// `php` and its arguments as the first line of the output shows them.
fn command_line(interpreter: &PhpInterpreter, arguments: &[OsString]) -> String {
    let mut line = interpreter.program().to_owned();
    for argument in arguments {
        let text = argument.to_string_lossy();
        line.push(' ');
        if text.contains(' ') {
            line.push_str(&format!("\"{text}\""));
        } else {
            line.push_str(&text);
        }
    }
    line
}

impl MainWindow {
    fn run_key(&self, cx: &Context<Self>) -> Option<(PathBuf, String)> {
        let root = self.project_view.read(cx).project_root()?;
        let key = root.to_string_lossy().into_owned();
        Some((root, key))
    }

    /// Makes `configuration` the one that `Run` starts, adding it (or replacing the one with its
    /// name).
    fn select_configuration(&mut self, key: &str, configuration: RunConfiguration) {
        let mut all = self.session.run_configurations(key);
        let name = configuration.name.clone();
        match all.configurations.iter_mut().find(|c| c.name == name) {
            Some(existing) => *existing = configuration,
            None => all.configurations.push(configuration),
        }
        all.selected = Some(name);
        self.session.set_run_configurations(key.to_owned(), all);
        self.session.save();
    }

    /// Starts a configuration, with or without the debugger.
    pub(super) fn start_run(
        &mut self,
        configuration: &RunConfiguration,
        mode: RunMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((project, _)) = self.run_key(cx) else {
            self.show_message("Open a project to run a script".to_owned(), cx);
            return;
        };
        if !self.session.is_trusted(&project) {
            self.show_message(
                "Trust the project to run its scripts (they can do anything you can)".to_owned(),
                cx,
            );
            return;
        }
        if configuration.kind != RunKind::Script {
            self.start_test_configuration(configuration, mode, &project, window, cx);
            return;
        }
        self.debugging.debug_run = mode == RunMode::Debug;
        match mode {
            RunMode::Run => {
                self.debugging.launch.clear();
                self.launch(configuration, Vec::new(), window, cx);
            }
            RunMode::Debug => self.start_debug(configuration, &project, window, cx),
        }
    }

    /// A configuration of the type `PHPUnit` or `Pest`: its runner with its folder or file, filter,
    /// configuration file, options and environment, in its working folder.
    fn start_test_configuration(
        &mut self,
        configuration: &RunConfiguration,
        mode: RunMode,
        project: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let runner = match configuration.kind {
            RunKind::Pest => RunnerKind::Pest,
            RunKind::PhpUnit | RunKind::Script => RunnerKind::PhpUnit,
        };
        let working = working_folder(configuration, project);
        let selection = Selection::Configured(Box::new(Configured {
            path: script_path(configuration, &working),
            filter: configuration.filter.trim().to_owned(),
            config_file: configuration.config_file.trim().to_owned(),
            options: split_arguments(&configuration.arguments),
        }));
        let environment = configuration
            .environment
            .iter()
            .filter(|variable| !variable.name.trim().is_empty())
            .map(|variable| (variable.name.trim().to_owned(), variable.value.clone()))
            .collect();
        self.run_tests(
            TestRun {
                selection,
                mode,
                runner: Some(runner),
                environment,
                working: Some(working),
                name: Some(configuration.name.clone()),
            },
            window,
            cx,
        );
    }

    /// `Debug`: listens for Xdebug if PHPR does not yet and starts the script so that it connects.
    fn start_debug(
        &mut self,
        configuration: &RunConfiguration,
        project: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let working = working_folder(configuration, project);
        let configuration = configuration.clone();
        self.with_debug_host(
            project,
            &working,
            window,
            cx,
            move |this, host, port, window, cx| {
                this.launch_debug(&configuration, host, port, window, cx);
            },
        );
    }

    /// Listens for Xdebug if PHPR does not yet, finds the name under which the PHP that is started
    /// reaches the listener, and calls `then` with it and the port. A container reaches the
    /// listener by the name Docker gives it; for a project in WSL the script reaches Windows by the
    /// address of the gateway of the distribution, which is asked for first.
    fn with_debug_host(
        &mut self,
        project: &Path,
        working: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, &str, u16, &mut Window, &mut Context<Self>) + 'static,
    ) {
        if !self.is_listening() {
            self.toggle_listening(window, cx);
        }
        let Some(port) = self
            .debugging
            .listener
            .as_ref()
            .map(|listener| listener.local_addr().port())
        else {
            return;
        };
        if self.session.docker_target(&project_key(project)).is_some() {
            then(self, DOCKER_HOST, port, window, cx);
            return;
        }
        match WslPath::parse(working) {
            Some(wsl) => {
                let distro = wsl.distro().to_owned();
                cx.spawn_in(window, async move |this, cx| {
                    let host = cx
                        .background_spawn(async move { windows_host(&distro) })
                        .await;
                    this.update_in(cx, |this, window, cx| {
                        // Without an answer the loopback address works under mirrored networking.
                        let host = host.unwrap_or_else(|| "127.0.0.1".to_owned());
                        then(this, &host, port, window, cx);
                    })
                    .ok();
                })
                .detach();
            }
            None => then(self, "127.0.0.1", port, window, cx),
        }
    }

    fn launch_debug(
        &mut self,
        configuration: &RunConfiguration,
        host: &str,
        port: u16,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((project, _)) = self.run_key(cx) else {
            return;
        };
        let working = working_folder(configuration, &project);
        let script = script_path(configuration, &working);
        let docker = self.session.docker_target(&project_key(&project));
        self.debugging.launch = launch_mappings(&project, script.as_deref(), docker.as_ref());
        self.launch(configuration, xdebug_options(host, port), window, cx);
        if docker.is_some() {
            self.expect_connection_from_container(window, cx);
        }
    }

    /// Says what to check if the script in the container has not connected after a while.
    fn expect_connection_from_container(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.debugging.connected = false;
        self.debugging.attempt += 1;
        let attempt = self.debugging.attempt;
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(NO_CONNECTION_AFTER).await;
            this.update(cx, |this, cx| this.hint_no_connection(attempt, cx))
                .ok();
        })
        .detach();
    }

    /// The hint for a connection that did not come, unless it came, the run is not the one the
    /// hint was set up for, or the run did not even start (Xdebug missing, Docker not running).
    fn hint_no_connection(&mut self, attempt: u64, cx: &mut Context<Self>) {
        let debugging = &self.debugging;
        if debugging.attempt != attempt || debugging.connected || debugging.session.is_some() {
            return;
        }
        let Some(listen) = debugging
            .listener
            .as_ref()
            .map(|listener| listener.local_addr())
        else {
            return;
        };
        if self.run_view.read(cx).has_failed() {
            return;
        }
        let hint = no_connection_hint(listen, cfg!(target_os = "linux"));
        self.run_view.update(cx, |view, cx| view.note(&hint, cx));
        self.show_message(
            "No debug connection from the container: see the Run window".to_owned(),
            cx,
        );
    }

    /// Starts the program with `options` for PHP in front of the script: it runs off the UI
    /// thread and its output streams into the Run window, which is shown.
    fn launch(
        &mut self,
        configuration: &RunConfiguration,
        options: Vec<OsString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((project, _)) = self.run_key(cx) else {
            return;
        };
        let working = working_folder(configuration, &project);
        let mut arguments = options;
        arguments.extend(arguments_of(configuration, &working));
        let variables: Vec<(String, String)> = configuration
            .environment
            .iter()
            .filter(|variable| !variable.name.trim().is_empty())
            .map(|variable| (variable.name.trim().to_owned(), variable.value.clone()))
            .collect();
        self.spawn(
            configuration.name.clone(),
            &working,
            arguments,
            &variables,
            false,
            Tool::Php,
            window,
            cx,
        );
    }

    /// Starts `php` with `arguments` in `working` and shows the output in the Run window: it runs
    /// off the UI thread. With `tests` the window shows a tree of the tests.
    #[allow(clippy::too_many_arguments, reason = "everything a run needs")]
    fn spawn(
        &mut self,
        title: String,
        working: &Path,
        arguments: Vec<OsString>,
        variables: &[(String, String)],
        tests: bool,
        tool: Tool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // What is run is what the editors show.
        self.save_all_now(cx);
        let docker = self.run_key(cx).and_then(|(project, _)| {
            let target = self.session.docker_target(&project_key(&project))?;
            Some((project, target))
        });
        let Some((project, target)) = docker else {
            let interpreter = PhpInterpreter::for_directory(working, &self.session.php_paths());
            let (interpreter, arguments) = tool.prepare(interpreter, working, arguments);
            self.begin_run(title, interpreter, arguments, variables, tests, window, cx);
            return;
        };
        // A project with a container asks Docker first, which takes a moment: off the UI thread.
        let trusted = self.session.is_trusted(&project);
        let docker = self.docker_for(&project);
        let (working, variables) = (working.to_owned(), variables.to_vec());
        let folder = working.clone();
        // A debug run needs Xdebug in the container: without it nothing would connect.
        let needs_xdebug = self.debugging.debug_run;
        cx.spawn_in(window, async move |this, cx| {
            let interpreter = cx
                .background_spawn(async move {
                    let running = docker
                        .is_running(&project, &target)
                        .map_err(|err| err.to_string())?;
                    let interpreter = PhpInterpreter::for_docker_in(
                        docker, &project, &working, &target, running, trusted,
                    )
                    .map_err(|err| err.to_string())?;
                    // An answer that is not a clear `no` (or an error of the check itself) lets
                    // the run go on: it shows its own errors.
                    if needs_xdebug
                        && let Ok(Some(false)) = interpreter.xdebug_loaded(XDEBUG_CHECK_LIMIT)
                    {
                        return Err(missing_xdebug_message(&target));
                    }
                    Ok(interpreter)
                })
                .await;
            this.update_in(cx, |this, window, cx| match interpreter {
                Ok(interpreter) => {
                    let (interpreter, arguments) = tool.prepare(interpreter, &folder, arguments);
                    this.begin_run(title, interpreter, arguments, &variables, tests, window, cx);
                }
                Err(message) => {
                    this.change_tool_windows(window, cx, |tool_windows| {
                        tool_windows.show("Run");
                    });
                    this.run_view
                        .update(cx, |view, cx| view.fail(title, &message, cx));
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// `Tools | Composer`: runs a Composer command in the project folder and shows its output in
    /// the Run window.
    pub(super) fn run_composer(
        &mut self,
        command: &ComposerCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((project, _)) = self.run_key(cx) else {
            self.show_message("Open a project to run Composer".to_owned(), cx);
            return;
        };
        if !self.session.is_trusted(&project) {
            self.show_message(
                "Trust the project to run Composer (its scripts can do anything you can)"
                    .to_owned(),
                cx,
            );
            return;
        }
        let settings = self.session.composer_settings(&project_key(&project));
        // `composer init` makes the file the settings name, so it runs where that file belongs.
        let working = composer_root(&project, &settings.composer_json);
        let program = match settings.execution {
            ComposerExecution::Executable => ComposerProgram::Executable(settings.executable),
            ComposerExecution::Phar => ComposerProgram::Phar(settings.phar),
        };
        let arguments = command
            .arguments_with(settings.ignore_platform_reqs)
            .into_iter()
            .map(OsString::from)
            .collect();
        self.spawn(
            command.title(),
            &working,
            arguments,
            &[],
            false,
            Tool::Composer(program),
            window,
            cx,
        );
    }

    /// The Docker CLI that serves a project.
    pub(super) fn docker_for(&self, project: &Path) -> Docker {
        let docker = Docker::for_directory(project);
        #[cfg(test)]
        if let Some(program) = &self.docker_program {
            return docker.with_program(program);
        }
        docker
    }

    /// Starts the program with the interpreter that was found and shows the output.
    #[allow(clippy::too_many_arguments, reason = "everything a run needs")]
    pub(super) fn begin_run(
        &mut self,
        title: String,
        interpreter: PhpInterpreter,
        arguments: Vec<OsString>,
        variables: &[(String, String)],
        tests: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let line = command_line(&interpreter, &arguments);
        let started = interpreter.start(arguments, variables);
        self.change_tool_windows(window, cx, |tool_windows| {
            tool_windows.show("Run");
        });
        match started {
            Ok(process) => self.run_view.update(cx, |view, cx| {
                view.begin(title, line, interpreter, process, tests, cx)
            }),
            Err(err) => self
                .run_view
                .update(cx, |view, cx| view.fail(title, &err.to_string(), cx)),
        }
        cx.notify();
    }

    /// `Run` (`Shift+F10`): the selected configuration, or the current file if there is none.
    pub(super) fn run_selected(
        &mut self,
        mode: RunMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((_, key)) = self.run_key(cx) else {
            self.show_message("Open a project to run a script".to_owned(), cx);
            return;
        };
        let all = self.session.run_configurations(&key);
        let selected = all
            .selected
            .as_ref()
            .and_then(|name| all.configurations.iter().find(|c| &c.name == name))
            .cloned();
        match selected {
            Some(configuration) => self.start_run(&configuration, mode, window, cx),
            None => self.run_current_file(mode, window, cx),
        }
    }

    /// `Run Current File` (`Ctrl+Shift+F10`): the file of the editor, as a configuration of its
    /// own that `Run` starts next time. A configuration for the same file keeps its settings.
    pub(super) fn run_current_file(
        &mut self,
        mode: RunMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((project, key)) = self.run_key(cx) else {
            self.show_message("Open a project to run a script".to_owned(), cx);
            return;
        };
        let file = self
            .active_editor()
            .and_then(|editor| editor.read(cx).path().map(Path::to_owned));
        let Some(file) = file else {
            self.show_message("Open a PHP file to run it".to_owned(), cx);
            return;
        };
        // A test of PHPUnit or Pest runs with its runner, the method at the caret alone.
        if is_test_file(&file) && Runner::detect(&project).is_some() {
            let selection = self.test_selection(&file, cx);
            self.start_tests(selection, mode, window, cx);
            return;
        }
        let fresh = configuration_for_file(&file, &project);
        let all = self.session.run_configurations(&key);
        let configuration = all
            .configurations
            .iter()
            .find(|c| c.script == fresh.script && c.name == fresh.name)
            .cloned()
            .unwrap_or(fresh);
        self.select_configuration(&key, configuration.clone());
        self.start_run(&configuration, mode, window, cx);
    }

    /// What to run of a test file: the method at the caret if the caret is in one, else the file.
    fn test_selection(&self, file: &Path, cx: &Context<Self>) -> Selection {
        let method = self.active_editor().and_then(|editor| {
            let editor = editor.read(cx);
            let text = editor.document().buffer().text();
            let lines: Vec<&str> = text.lines().collect();
            test_method_at(&lines, editor.caret_position().line)
        });
        match method {
            Some(name) => Selection::Method {
                file: file.to_owned(),
                name,
            },
            None => Selection::Path(file.to_owned()),
        }
    }

    /// Runs tests with the runner of the project and shows the results as a tree.
    pub(super) fn start_tests(
        &mut self,
        selection: Selection,
        mode: RunMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.run_tests(TestRun::new(selection, mode), window, cx);
    }

    /// Starts a test run: what to run, how, and with which runner. `Rerun` does it again.
    fn run_tests(&mut self, run: TestRun, window: &mut Window, cx: &mut Context<Self>) {
        let Some((project, _)) = self.run_key(cx) else {
            self.show_message("Open a project to run its tests".to_owned(), cx);
            return;
        };
        if !self.session.is_trusted(&project) {
            self.show_message(
                "Trust the project to run its tests (they can do anything you can)".to_owned(),
                cx,
            );
            return;
        }
        let runner = match run.runner {
            Some(kind) => Runner::of(&project, kind),
            None => Runner::detect(&project),
        };
        let Some(runner) = runner else {
            let message = match run.runner {
                Some(RunnerKind::Pest) => {
                    "No Pest: vendor/bin/pest is missing (composer require --dev pestphp/pest)"
                }
                Some(RunnerKind::PhpUnit) => {
                    "No PHPUnit: vendor/bin/phpunit is missing (composer require --dev phpunit/phpunit)"
                }
                None => {
                    "No PHPUnit or Pest: vendor/bin/phpunit and vendor/bin/pest are missing (composer install)"
                }
            };
            self.show_message(message.to_owned(), cx);
            return;
        };
        let what = run.name.clone().unwrap_or_else(|| match &run.selection {
            Selection::All => "all tests".to_owned(),
            Selection::Failed { .. } => "failed tests".to_owned(),
            Selection::Path(path) => display_name(path),
            Selection::Method { file, name } => format!("{}::{name}", display_name(file)),
            Selection::Described { file, description } => {
                format!("{}: {description}", display_name(file))
            }
            Selection::Configured(_) => "tests".to_owned(),
        });
        let arguments: Vec<OsString> = runner
            .arguments(&run.selection)
            .into_iter()
            .map(OsString::from)
            .collect();
        let mode = run.mode;
        self.debugging.debug_run = mode == RunMode::Debug;
        self.debugging.launch.clear();
        let working = run.working.clone().unwrap_or_else(|| project.clone());
        let variables = run.environment.clone();
        self.last_test_run = Some(run);
        let title = format!("{}: {what}", runner.kind.name());
        if mode == RunMode::Run {
            self.spawn(
                title,
                &working,
                arguments,
                &variables,
                true,
                Tool::Php,
                window,
                cx,
            );
            return;
        }
        // Debugging: the runner is started with the Xdebug options, as a script is.
        let script = runner.script.clone();
        self.with_debug_host(
            &project.clone(),
            &working.clone(),
            window,
            cx,
            move |this, host, port, window, cx| {
                let docker = this.session.docker_target(&project_key(&project));
                this.debugging.launch = launch_mappings(&project, Some(&script), docker.as_ref());
                let mut options = xdebug_options(host, port);
                options.extend(arguments);
                this.spawn(
                    title,
                    &working,
                    options,
                    &variables,
                    true,
                    Tool::Php,
                    window,
                    cx,
                );
                if docker.is_some() {
                    this.expect_connection_from_container(window, cx);
                }
            },
        );
    }

    /// `Run All Tests`: every test of the project.
    pub(super) fn run_all_tests(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.start_tests(Selection::All, RunMode::Run, window, cx);
    }

    /// `Rerun Failed Tests`: the methods that failed in the run shown.
    pub(super) fn rerun_failed_tests(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let failed = self.run_view.read(cx).failed_methods();
        if failed.is_empty() {
            self.show_message("No failed tests to run again".to_owned(), cx);
            return;
        }
        self.start_tests(
            Selection::Failed { tests: failed },
            RunMode::Run,
            window,
            cx,
        );
    }

    /// Opens the file of a test at its method.
    pub(super) fn open_test_method(
        &mut self,
        path: &Path,
        method: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let line = (!method.is_empty())
            .then(|| phpr_project::read_file(path).ok())
            .flatten()
            .and_then(|file| {
                let needle = format!("function {method}");
                file.text
                    .lines()
                    .position(|line| line.contains(&needle))
                    .map(|index| index + 1)
            });
        self.pending_goto = line.map(|line| (path.to_owned(), line, None));
        self.open_file(path, window, cx);
    }

    /// `Rerun` (`Ctrl+F5`): the configuration of the last run, as it is saved now.
    pub(super) fn rerun(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let tests = self.run_view.read(cx).is_test_run();
        if self.run_view.read(cx).is_running() {
            self.stop_run(cx);
        }
        // The same tests again.
        if tests && let Some(run) = self.last_test_run.clone() {
            self.run_tests(run, window, cx);
            return;
        }
        let mode = if self.debugging.debug_run {
            RunMode::Debug
        } else {
            RunMode::Run
        };
        self.run_selected(mode, window, cx);
    }

    /// Ends the program in the Run window, if one runs. Returns whether there was one.
    pub(super) fn stop_run(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.run_view.read(cx).is_running() {
            return false;
        }
        self.run_view.update(cx, |view, cx| view.stop(cx));
        true
    }

    /// Makes the configuration of that name the selected one, without running it.
    pub(super) fn select_named(&mut self, name: &str, cx: &mut Context<Self>) {
        let Some((_, key)) = self.run_key(cx) else {
            return;
        };
        let all = self.session.run_configurations(&key);
        if let Some(configuration) = all.configurations.iter().find(|c| c.name == name).cloned() {
            self.select_configuration(&key, configuration);
            cx.notify();
        }
    }

    /// Runs the configuration of that name and makes it the selected one.
    pub(super) fn run_named(
        &mut self,
        name: &str,
        mode: RunMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((_, key)) = self.run_key(cx) else {
            return;
        };
        let all = self.session.run_configurations(&key);
        let Some(configuration) = all.configurations.iter().find(|c| c.name == name).cloned()
        else {
            return;
        };
        self.select_configuration(&key, configuration.clone());
        self.start_run(&configuration, mode, window, cx);
    }

    /// The run configurations of the project; none without a project.
    pub(super) fn run_configurations_here(&self, cx: &Context<Self>) -> RunConfigurations {
        self.run_key(cx)
            .map(|(_, key)| self.session.run_configurations(&key))
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use phpr_settings::EnvironmentVariable;

    #[test]
    fn the_script_is_made_absolute_and_the_arguments_follow() {
        let configuration = RunConfiguration {
            name: "x".to_owned(),
            script: "bin/console".to_owned(),
            arguments: "migrate --force 'a b'".to_owned(),
            ..RunConfiguration::default()
        };
        let working = Path::new("/p");
        let arguments = arguments_of(&configuration, working);
        assert_eq!(arguments[0], OsString::from(working.join("bin/console")));
        assert_eq!(
            arguments[1..],
            ["migrate", "--force", "a b"].map(OsString::from)
        );
        // No script: the arguments alone (`-r`).
        let alone = RunConfiguration {
            arguments: "-r 'echo 1;'".to_owned(),
            ..RunConfiguration::default()
        };
        assert_eq!(
            arguments_of(&alone, working),
            ["-r", "echo 1;"].map(OsString::from)
        );
    }

    #[test]
    fn the_working_folder_is_the_project_unless_the_configuration_names_one() {
        let project = Path::new("/p");
        let mut configuration = RunConfiguration::default();
        assert_eq!(working_folder(&configuration, project), project);
        configuration.working_directory = "public".to_owned();
        assert_eq!(
            working_folder(&configuration, project),
            project.join("public")
        );
        let absolute = std::env::temp_dir();
        configuration.working_directory = absolute.display().to_string();
        assert_eq!(working_folder(&configuration, project), absolute);
    }

    #[test]
    fn a_started_script_maps_the_project_and_a_folder_outside_it_to_themselves() {
        let project = Path::new("/p");
        let inside = launch_mappings(project, Some(Path::new("/p/src/a.php")), None);
        assert_eq!(inside.len(), 1);
        assert_eq!(
            (inside[0].server.as_str(), inside[0].local.as_path()),
            ("/p", project)
        );
        let outside = launch_mappings(project, Some(Path::new("/x/y/b.php")), None);
        assert_eq!(outside.len(), 2);
        assert_eq!(outside[1].server, "/x/y");
        assert_eq!(launch_mappings(project, None, None).len(), 1);
    }

    #[test]
    fn in_a_container_the_project_maps_to_its_folder_there_and_nothing_else() {
        let project = Path::new("/work/shop");
        let target = DockerTarget {
            kind: phpr_project::DockerKind::Service,
            name: "php".to_owned(),
            workdir: "/app/".to_owned(),
            ..Default::default()
        };
        let maps = launch_mappings(project, Some(Path::new("/x/y/b.php")), Some(&target));
        assert_eq!(maps.len(), 1);
        assert_eq!(
            (maps[0].server.as_str(), maps[0].local.as_path()),
            ("/app", project)
        );
    }

    #[test]
    fn a_folder_in_wsl_maps_to_its_linux_path() {
        let project = Path::new(r"\\wsl.localhost\Ubuntu\home\me\app");
        let maps = launch_mappings(project, Some(&project.join("bin").join("run.php")), None);
        assert_eq!(maps.len(), 1);
        assert_eq!(maps[0].server, "/home/me/app");
        assert_eq!(maps[0].local, project);
    }

    #[test]
    fn the_configuration_of_a_file_is_named_after_it() {
        let configuration = configuration_for_file(Path::new("/p/src/a.php"), Path::new("/p"));
        assert_eq!(configuration.name, "a.php");
        assert_eq!(configuration.script, "src/a.php");
        assert!(configuration.environment.is_empty());
        let outside = configuration_for_file(Path::new("/x/b.php"), Path::new("/p"));
        assert_eq!(outside.script, "/x/b.php");
        let _ = EnvironmentVariable {
            name: String::new(),
            value: String::new(),
        };
    }
}
