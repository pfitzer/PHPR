//! `Run | Run...` (`Shift+F10`), `Run Current File` (`Ctrl+Shift+F10`) and `Rerun` (`Ctrl+F5`):
//! the run configurations of the project, starting a PHP script with the interpreter of the
//! project and showing its output in the Run tool window (`docs/parity/run.md`).

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use gpui_kit::gpui::{Context, Window};
use phpr_project::{PhpInterpreter, split_arguments};
use phpr_settings::{RunConfiguration, RunConfigurations};

use super::MainWindow;

/// The program and the arguments of a configuration: the script (made absolute against the
/// working folder) and what follows it.
pub(super) fn arguments_of(configuration: &RunConfiguration, working: &Path) -> Vec<OsString> {
    let mut arguments = Vec::new();
    let script = configuration.script.trim();
    if !script.is_empty() {
        let path = Path::new(script);
        arguments.push(if path.is_absolute() {
            path.as_os_str().to_owned()
        } else {
            working.join(path).into_os_string()
        });
    }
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

    /// Starts a configuration: the program runs off the UI thread and its output streams into the
    /// Run window, which is shown.
    pub(super) fn start_run(
        &mut self,
        configuration: &RunConfiguration,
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
        // What is run is what the editors show.
        self.save_all_now(cx);
        let working = working_folder(configuration, &project);
        let interpreter = PhpInterpreter::for_directory(&working, &self.session.php_paths());
        let arguments = arguments_of(configuration, &working);
        let variables: Vec<(String, String)> = configuration
            .environment
            .iter()
            .filter(|variable| !variable.name.trim().is_empty())
            .map(|variable| (variable.name.trim().to_owned(), variable.value.clone()))
            .collect();
        let title = configuration.name.clone();
        let line = command_line(&interpreter, &arguments);
        let started = interpreter.start(arguments, &variables);
        self.change_tool_windows(window, cx, |tool_windows| {
            tool_windows.show("Run");
        });
        match started {
            Ok(process) => self.run_view.update(cx, |view, cx| {
                view.begin(title, line, interpreter, process, cx)
            }),
            Err(err) => self
                .run_view
                .update(cx, |view, cx| view.fail(title, &err.to_string(), cx)),
        }
        cx.notify();
    }

    /// `Run` (`Shift+F10`): the selected configuration, or the current file if there is none.
    pub(super) fn run_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
            Some(configuration) => self.start_run(&configuration, window, cx),
            None => self.run_current_file(window, cx),
        }
    }

    /// `Run Current File` (`Ctrl+Shift+F10`): the file of the editor, as a configuration of its
    /// own that `Run` starts next time. A configuration for the same file keeps its settings.
    pub(super) fn run_current_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
        let fresh = configuration_for_file(&file, &project);
        let all = self.session.run_configurations(&key);
        let configuration = all
            .configurations
            .iter()
            .find(|c| c.script == fresh.script && c.name == fresh.name)
            .cloned()
            .unwrap_or(fresh);
        self.select_configuration(&key, configuration.clone());
        self.start_run(&configuration, window, cx);
    }

    /// `Rerun` (`Ctrl+F5`): the configuration of the last run, as it is saved now.
    pub(super) fn rerun(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.run_view.read(cx).is_running() {
            self.stop_run(cx);
        }
        self.run_selected(window, cx);
    }

    /// Ends the program in the Run window, if one runs. Returns whether there was one.
    pub(super) fn stop_run(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.run_view.read(cx).is_running() {
            return false;
        }
        self.run_view.update(cx, |view, cx| view.stop(cx));
        true
    }

    /// Runs the configuration of that name and makes it the selected one.
    pub(super) fn run_named(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some((_, key)) = self.run_key(cx) else {
            return;
        };
        let all = self.session.run_configurations(&key);
        let Some(configuration) = all.configurations.iter().find(|c| c.name == name).cloned()
        else {
            return;
        };
        self.select_configuration(&key, configuration.clone());
        self.start_run(&configuration, window, cx);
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
