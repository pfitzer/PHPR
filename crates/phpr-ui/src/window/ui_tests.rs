//! The main window driven like a user does it, without a screen: keys, typed text and mouse go
//! through the same paths as in the application. See `docs/development.md`.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use crate::commit_view::CheckState;
use crate::database_view::StructureAction;
use gpui_kit::gpui::Context as ViewContext;
use gpui_kit::gpui::Entity as ViewEntity;
use gpui_kit::gpui::{
    AppContext as _, Bounds, Entity, KeyDownEvent, Keystroke, Modifiers, MouseButton,
    MouseDownEvent, Pixels, Point, TestAppContext, VisualTestContext, WindowBounds, WindowOptions,
    point, px, size,
};
use phpr_settings::Settings;

use super::new_project_dialog::Target;
use super::{FileStatus, MainWindow, StartTarget};
use crate::session::Session;
use crate::theme::{Theme, ThemeKind};

/// A main window with one open file.
struct Ui {
    window: Entity<MainWindow>,
    cx: VisualTestContext,
    dir: PathBuf,
}

/// The names of the folders tests have taken. A folder is deleted when its window goes, so two
/// tests with one name would delete each other's files while they run.
static TAKEN: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// The folder of the test `name`.
///
/// # Panics
/// If another test used `name` already.
#[track_caller]
fn test_dir(name: &str) -> PathBuf {
    let mut taken = TAKEN
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    assert!(
        !taken.iter().any(|used| used == name),
        "the test name {name:?} is used twice; its folder would be shared"
    );
    taken.push(name.to_owned());
    std::env::temp_dir().join(format!("phpr-ui-{}-{name}", std::process::id()))
}

impl Drop for Ui {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Ui {
    /// Opens a window of a fixed size on a file with `text`; `name` must be unique per test.
    fn open(cx: &mut TestAppContext, name: &str, text: &str) -> Ui {
        Self::start(cx, name, text, Settings::default(), false)
    }

    /// Like [`Ui::open`] with these settings, opening the folder of the file as the project
    /// instead of the file if `project`.
    fn start(
        cx: &mut TestAppContext,
        name: &str,
        text: &str,
        settings: Settings,
        project: bool,
    ) -> Ui {
        let dir = test_dir(name);
        std::fs::create_dir_all(&dir).unwrap();
        // A name that starts with `css` opens a stylesheet.
        let file = dir.join(if name.starts_with("css") {
            "test.css"
        } else {
            "test.php"
        });
        std::fs::write(&file, text).unwrap();
        let target = if project {
            StartTarget::Project(dir.clone())
        } else {
            StartTarget::File(file)
        };
        Self::launch(cx, dir, target, settings, name, !project)
    }

    /// A window without project and file, with `settings` (the recent projects).
    fn welcome(cx: &mut TestAppContext, name: &str, settings: Settings) -> Ui {
        let dir = test_dir(name);
        std::fs::create_dir_all(&dir).unwrap();
        Self::launch(cx, dir, StartTarget::Empty, settings, name, false)
    }

    /// Opens the window on `target`; with `editor` it waits for the start file to open.
    fn launch(
        cx: &mut TestAppContext,
        dir: PathBuf,
        target: StartTarget,
        settings: Settings,
        name: &str,
        editor: bool,
    ) -> Ui {
        // The folder is trusted, so that no test but those of the question meets it.
        let mut settings = settings;
        if !name.starts_with("untrusted") {
            let trusted = std::env::temp_dir().to_string_lossy().into_owned();
            settings.trusted_projects.push(trusted);
        }
        // Files are read and parsed on other threads.
        cx.executor().allow_parking();
        let theme = Theme::builtin(ThemeKind::Darcula).unwrap();
        let (handle, window) = cx.update(|cx| {
            gpui_kit::init(cx);
            crate::app::bind_keys(cx);
            let bounds = Bounds::new(Point::default(), size(px(1000.0), px(700.0)));
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..WindowOptions::default()
            };
            let mut root = None;
            let handle = gpui_kit::open_window(options, cx, |window, cx| {
                let session = Session::new(settings, None);
                let main = cx.new(|cx| {
                    MainWindow::new(theme, ThemeKind::Darcula, session, target, window, cx)
                });
                root = Some(main.clone());
                main
            })
            .unwrap()
            .0;
            (handle, root.unwrap())
        });
        let mut ui = Ui {
            window,
            cx: VisualTestContext::from_window(handle, cx),
            dir,
        };
        ui.wait("the start file to open", |ui| {
            ui.window
                .read_with(&ui.cx, |w, _| !editor || w.active_editor().is_some())
        });
        ui
    }

    /// Lets everything run until `done`, for work on threads GPUI does not drive. A timeout
    /// names `what` was awaited and where, so that a CI log shows the step.
    #[track_caller]
    fn wait(&mut self, what: &str, done: impl Fn(&Ui) -> bool) {
        let end = Instant::now() + Duration::from_secs(10);
        loop {
            self.cx.run_until_parked();
            if done(self) {
                return;
            }
            assert!(Instant::now() < end, "timed out waiting for {what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Presses keys, like `"ctrl-d"` or `"down down enter"`.
    fn keys(&mut self, keys: &'static str) {
        for key in keys.split(' ') {
            // Only the key event: Windows forwards no text for Enter, Tab or shortcuts, while
            // GPUI's simulated keystrokes would insert a line break or a tab after the action.
            let keystroke = Keystroke::parse(key).unwrap();
            self.cx.simulate_event(KeyDownEvent {
                keystroke,
                is_held: false,
                prefer_character_input: false,
            });
            self.cx.run_until_parked();
        }
    }

    /// Types text through the platform's text input.
    fn type_text(&mut self, text: &str) {
        self.cx.simulate_input(text);
        self.cx.run_until_parked();
    }

    fn text(&self) -> String {
        self.window.read_with(&self.cx, |w, cx| {
            let editor = w.active_editor().unwrap().read(cx);
            editor.document().buffer().text()
        })
    }

    /// The selections as `(anchor, head)` char offsets.
    fn selections(&self) -> Vec<(usize, usize)> {
        self.window.read_with(&self.cx, |w, cx| {
            let editor = w.active_editor().unwrap().read(cx);
            let selections = editor.document().selections();
            selections.iter().map(|s| (s.anchor, s.head)).collect()
        })
    }

    /// Where the char at `offset` is on the screen.
    fn point_of(&mut self, offset: usize) -> Point<Pixels> {
        self.cx.run_until_parked();
        self.window.read_with(&self.cx, |w, cx| {
            w.active_editor()
                .unwrap()
                .read(cx)
                .point_of(offset)
                .unwrap()
        })
    }
}

#[gpui_kit::test]
fn typing_closes_pairs(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "pairs", "<?php\n");
    ui.keys("down");
    ui.type_text("foo(\"a\")");
    assert_eq!(ui.text(), "<?php\nfoo(\"a\")");
    ui.keys("enter");
    ui.type_text("if (1) {");
    ui.keys("enter");
    assert_eq!(ui.text(), "<?php\nfoo(\"a\")\nif (1) {\n    \n}");
}

#[gpui_kit::test]
fn enter_behind_a_doc_comment_start_generates_the_phpdoc_block(cx: &mut TestAppContext) {
    let start = "<?php\nclass A\n{\n    \n    public function a(int $b): ?string {}\n}\n";
    let mut ui = Ui::open(cx, "phpdoc", start);
    ui.keys("down down down end");
    ui.type_text("/**");
    ui.keys("enter");
    let block = |text: &str| {
        let tags = "     * @param int $b\n     * @return string|null\n     */";
        start.replacen("{\n    \n", &format!("{{\n    /**\n{text}\n{tags}\n"), 1)
    };
    assert_eq!(ui.text(), block("     * "));
    // The caret is in the description line, and the next line continues the block.
    ui.type_text("Does a.");
    ui.keys("enter");
    ui.type_text("Well.");
    assert_eq!(ui.text(), block("     * Does a.\n     * Well."));
}

#[gpui_kit::test]
fn line_actions_have_their_shortcuts(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "lines", "<?php\n$a;\n$b;\n");
    ui.keys("down ctrl-d");
    assert_eq!(ui.text(), "<?php\n$a;\n$a;\n$b;\n");
    ui.keys("ctrl-y");
    assert_eq!(ui.text(), "<?php\n$a;\n$b;\n");
    ui.keys("ctrl-/");
    assert_eq!(ui.text(), "<?php\n$a;\n//$b;\n");
    ui.keys("ctrl-z ctrl-z");
    assert_eq!(ui.text(), "<?php\n$a;\n$a;\n$b;\n");
}

#[gpui_kit::test]
fn next_occurrences_are_edited_together(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "occurrences", "<?php\n$id = $id;\n");
    ui.keys("down right alt-j alt-j");
    assert_eq!(ui.selections().len(), 2);
    ui.type_text("key");
    assert_eq!(ui.text(), "<?php\n$key = $key;\n");
    ui.keys("escape");
    assert_eq!(ui.selections().len(), 1);
}

#[gpui_kit::test]
fn the_mouse_adds_carets_and_columns(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "mouse", "<?php\naaaa\nbbbb\ncccc\n");
    let first = ui.point_of(6);
    ui.cx.simulate_click(first, Modifiers::default());
    let second = ui.point_of(13);
    let alt_shift = Modifiers {
        alt: true,
        shift: true,
        ..Modifiers::default()
    };
    ui.cx.simulate_click(second, alt_shift);
    assert_eq!(ui.selections(), [(6, 6), (13, 13)]);
    ui.type_text("x");
    assert_eq!(ui.text(), "<?php\nxaaaa\nbbxbb\ncccc\n");
    ui.keys("ctrl-z escape");
    // Alt+drag over three lines.
    let from = ui.point_of(7);
    let to = ui.point_of(18);
    let alt = Modifiers {
        alt: true,
        ..Modifiers::default()
    };
    ui.cx.simulate_mouse_down(from, MouseButton::Left, alt);
    ui.cx.simulate_mouse_move(to, MouseButton::Left, alt);
    ui.cx.simulate_mouse_up(to, MouseButton::Left, alt);
    assert_eq!(ui.selections().len(), 3);
}

#[gpui_kit::test]
fn whole_lines_are_pasted_above_the_caret_line(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "clipboard", "<?php\none\ntwo\n");
    ui.keys("down ctrl-c down ctrl-v");
    assert_eq!(ui.text(), "<?php\none\none\ntwo\n");
    // The history offers what was copied.
    ui.keys("end shift-home ctrl-c end ctrl-shift-v down enter");
    assert_eq!(ui.text(), "<?php\none\none\none\ntwo\n");
}

#[gpui_kit::test]
fn find_and_replace_all(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "replace", "<?php\n$a = $a;\n");
    ui.keys("ctrl-r");
    ui.type_text("$a");
    ui.keys("tab");
    ui.type_text("$value");
    ui.keys("ctrl-alt-enter");
    assert_eq!(ui.text(), "<?php\n$value = $value;\n");
    ui.keys("escape");
    ui.type_text("!");
    assert!(ui.text().contains('!'), "the editor has the focus again");
}

#[gpui_kit::test]
fn go_to_line_and_back(cx: &mut TestAppContext) {
    let text = format!("<?php\n{}", "$x;\n".repeat(60));
    let mut ui = Ui::open(cx, "goto", &text);
    ui.keys("ctrl-g");
    ui.type_text("41:2");
    ui.keys("enter");
    let line_40 = 6 + 4 * 39 + 1;
    assert_eq!(ui.selections(), [(line_40, line_40)]);
    ui.keys("ctrl-alt-left");
    assert_eq!(ui.selections(), [(0, 0)]);
    ui.keys("ctrl-alt-right");
    assert_eq!(ui.selections(), [(line_40, line_40)]);
}

#[gpui_kit::test]
fn folding_keys_hide_and_show_lines(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "folding", "<?php\nfunction f()\n{\n    g();\n}\n");
    // Wait for the analysis of the background thread.
    ui.wait("the regions of the file", |ui| {
        ui.window.read_with(&ui.cx, |w, cx| {
            w.active_editor().unwrap().read(cx).region_at(2).is_some()
        })
    });
    ui.keys("down down ctrl--");
    let folded = |ui: &Ui| {
        ui.window.read_with(&ui.cx, |w, cx| {
            w.active_editor().unwrap().read(cx).folded_headers()
        })
    };
    assert_eq!(folded(&ui), [2]);
    ui.keys("down");
    // The hidden line is skipped.
    let closing = ui.text().find('}').unwrap();
    assert_eq!(ui.selections()[0].1, closing);
    ui.keys("up ctrl-=");
    assert!(folded(&ui).is_empty());
}

#[gpui_kit::test]
fn css_files_fold_and_show_syntax_errors(cx: &mut TestAppContext) {
    let mut ui = Ui::open(
        cx,
        "css-fold",
        "a {
  color: red;
}
b {
  color: ;
  }}
",
    );
    let regions = |ui: &Ui| {
        ui.window.read_with(&ui.cx, |w, cx| {
            let editor = w.active_editor().unwrap().read(cx);
            (editor.region_at(0).is_some(), editor.syntax_errors().len())
        })
    };
    ui.wait("the regions of the file", |ui| regions(ui).0);
    assert!(regions(&ui).1 > 0, "the stray brace is an error");
}

#[gpui_kit::test]
fn css_files_are_completed_from_static_data(cx: &mut TestAppContext) {
    let mut ui = Ui::open(
        cx,
        "css-complete",
        "a {
  back",
    );
    ui.keys("ctrl-end ctrl-space");
    let labels = |ui: &Ui| {
        ui.window.read_with(&ui.cx, |w, cx| {
            w.active_editor()
                .map(|editor| editor.read(cx).completion_labels())
                .unwrap_or_default()
        })
    };
    ui.wait("the completion labels", |ui| !labels(ui).is_empty());
    let shown = labels(&ui);
    assert!(
        shown.iter().all(|label| label.starts_with("back")),
        "{shown:?}"
    );
    assert!(shown.contains(&"background-color".to_owned()), "{shown:?}");
    ui.keys("enter");
    // The first of the alphabetical list, with `: ;` after it.
    assert_eq!(
        ui.text(),
        "a {
  backdrop-filter: ;"
    );
}

/// A language server that never says anything.
fn silent_server() -> Settings {
    let command: &[&str] = if cfg!(windows) {
        &["powershell", "-NoProfile", "-Command", "Start-Sleep 8"]
    } else {
        &["sleep", "8"]
    };
    let mut settings = Settings::default();
    settings.intelligence.backend = phpr_settings::Backend::Custom;
    settings.intelligence.command = command.iter().map(|&part| part.to_owned()).collect();
    settings
}

#[gpui_kit::test]
fn exit_does_not_wait_for_the_language_server(cx: &mut TestAppContext) {
    let mut ui = Ui::start(
        cx,
        "exit",
        "<?php
",
        silent_server(),
        true,
    );
    assert!(
        ui.window
            .read_with(&ui.cx, |w, _| !w.intelligence.is_empty()),
        "the server was not started"
    );
    // Give the worker time to be in the middle of the start.
    std::thread::sleep(Duration::from_millis(500));
    let before = Instant::now();
    let window = ui.window.clone();
    ui.cx.update(|handle, cx| {
        window.update(cx, |w, cx| {
            w.perform(&phpr_keymap::ActionId::new("Exit"), handle, cx);
        });
    });
    let took = before.elapsed();
    assert!(took < Duration::from_secs(1), "the UI waited {took:?}");
}

/// Presses and releases Shift twice.
fn double_shift(ui: &mut Ui) {
    for _ in 0..2 {
        ui.cx.simulate_modifiers_change(Modifiers::shift());
        ui.cx.simulate_modifiers_change(Modifiers::default());
    }
    ui.cx.run_until_parked();
}

/// The titles of the open popup.
fn popup_titles(ui: &Ui) -> Option<Vec<String>> {
    ui.window.read_with(&ui.cx, |w, cx| {
        let popup = w.popup.as_ref()?;
        Some(popup.read(cx).titles())
    })
}

#[gpui_kit::test]
fn double_shift_finds_actions_and_runs_them(cx: &mut TestAppContext) {
    let mut ui = Ui::open(
        cx,
        "everywhere",
        "<?php
abc
",
    );
    ui.keys("down");
    double_shift(&mut ui);
    assert!(popup_titles(&ui).is_some(), "double Shift opens the popup");
    // All, Classes, Files, Symbols, Actions.
    ui.keys("tab tab tab tab");
    ui.type_text("toggle case");
    let first = popup_titles(&ui).and_then(|titles| titles.first().cloned());
    assert_eq!(first.as_deref(), Some("Toggle Case"));
    ui.keys("enter");
    assert_eq!(
        ui.text(),
        "<?php
ABC
"
    );
    assert!(popup_titles(&ui).is_none());
}

fn problem(line: u32, severity: phpr_lsp::Severity, message: &str) -> phpr_lsp::Diagnostic {
    phpr_lsp::Diagnostic {
        line,
        character: 0,
        end_line: line,
        end_character: 3,
        severity,
        message: message.to_owned(),
        code: "unknown_class".to_owned(),
    }
}

/// Gives the active editor the problems of a server.
fn set_problems(ui: &mut Ui, items: &[phpr_lsp::Diagnostic]) {
    let window = ui.window.clone();
    ui.cx.update(|_, cx| {
        window.update(cx, |w, cx| {
            if let Some(editor) = w.active_editor().cloned() {
                editor.update(cx, |editor, cx| editor.set_problems(items, cx));
            }
            w.sync_problems_view(cx);
        });
    });
    ui.cx.run_until_parked();
}

fn caret_line(ui: &Ui) -> usize {
    ui.window.read_with(&ui.cx, |w, cx| {
        w.active_editor()
            .map_or(0, |editor| editor.read(cx).caret_position().line)
    })
}

#[gpui_kit::test]
fn problems_are_marked_counted_and_visited_with_f2(cx: &mut TestAppContext) {
    use phpr_lsp::Severity::{Error, Hint, Warning};
    let mut ui = Ui::open(
        cx,
        "problems-f2",
        "<?php
foo();
$a = 1;
new Bar();
baz();
",
    );
    set_problems(
        &mut ui,
        &[
            problem(1, Error, "Function foo() not found"),
            problem(3, Warning, "Class Bar not found"),
            problem(4, Hint, "A hint"),
        ],
    );
    let (counts, marks) = ui.window.read_with(&ui.cx, |w, cx| {
        let editor = w.active_editor().unwrap().read(cx);
        (editor.problem_counts(), editor.stripe_marks())
    });
    assert_eq!(counts, (1, 1));
    let severities: Vec<_> = marks.iter().filter_map(|mark| mark.severity).collect();
    assert_eq!(severities, [Hint, Warning, Error]);
    assert_eq!(
        ui.window
            .read_with(&ui.cx, |w, cx| w.problem_summary(cx).unwrap_or_default()),
        "1 error, 1 warning"
    );
    // F2 visits errors and warnings, not hints, and wraps around.
    ui.keys("ctrl-home");
    ui.keys("f2");
    assert_eq!(caret_line(&ui), 1);
    ui.keys("f2");
    assert_eq!(caret_line(&ui), 3);
    ui.keys("f2");
    assert_eq!(caret_line(&ui), 1);
    ui.keys("shift-f2");
    assert_eq!(caret_line(&ui), 3);
}

#[gpui_kit::test]
fn the_problems_window_lists_the_current_file_and_the_project(cx: &mut TestAppContext) {
    use phpr_lsp::Severity::{Error, Warning};
    let mut ui = Ui::open(
        cx,
        "problems-window",
        "<?php
foo();
new Bar();
",
    );
    set_problems(
        &mut ui,
        &[
            problem(2, Warning, "Class Bar not found"),
            problem(1, Error, "Function foo() not found"),
        ],
    );
    let texts = |ui: &Ui| {
        ui.window
            .read_with(&ui.cx, |w, cx| w.problems_view.read(cx).texts())
    };
    assert_eq!(
        texts(&ui),
        [
            "Function foo() not found (unknown_class)",
            "Class Bar not found (unknown_class)"
        ]
    );
    // The project tab lists files with their problems; without a server it says so.
    let window = ui.window.clone();
    ui.cx.update(|_, cx| {
        window.update(cx, |w, cx| {
            w.problems_view.update(cx, |view, cx| {
                view.choose_tab(crate::problems_view::ProblemsTab::Project, cx);
            });
        });
    });
    ui.cx.run_until_parked();
    assert!(texts(&ui).is_empty());
    ui.cx.update(|_, cx| {
        window.update(cx, |w, cx| {
            w.problems_view.update(cx, |view, cx| {
                view.set_project(
                    vec![crate::problems_view::FileProblems {
                        path: PathBuf::from("/p/A.php"),
                        display: "A.php".to_owned(),
                        items: vec![crate::problems_view::ProblemItem {
                            line: 3,
                            column: 5,
                            severity: Error,
                            message: "x".to_owned(),
                        }],
                    }],
                    cx,
                );
            });
        });
    });
    assert_eq!(texts(&ui), ["A.php", "x"]);
}

#[gpui_kit::test]
fn go_to_class_and_symbol_open_their_tabs(cx: &mut TestAppContext) {
    let mut ui = Ui::open(
        cx,
        "go-to-class",
        "<?php
",
    );
    for (keys, tab) in [("ctrl-n", 1), ("ctrl-alt-shift-n", 3)] {
        ui.keys(keys);
        let shown = ui
            .window
            .read_with(&ui.cx, |w, _| w.everywhere.as_ref().map(|e| e.tab as usize));
        assert_eq!(shown, Some(tab), "{keys}");
        ui.keys("escape");
        assert!(popup_titles(&ui).is_none());
    }
}

fn rename_edit(
    path: &std::path::Path,
    line: u32,
    from: u32,
    to: u32,
    name: &str,
) -> phpr_lsp::FileEdits {
    phpr_lsp::FileEdits {
        path: path.to_owned(),
        edits: vec![phpr_lsp::TextEdit {
            range: phpr_lsp::TextRange {
                line,
                character: from,
                end_line: line,
                end_character: to,
            },
            new_text: name.to_owned(),
        }],
    }
}

/// Opens the dialog of a symbol rename on the active file.
fn open_symbol_rename(ui: &mut Ui, name: &str) {
    let window = ui.window.clone();
    let path = ui.dir.join("test.php");
    let name = name.to_owned();
    ui.cx.update(|handle, cx| {
        window.update(cx, |w, cx| {
            w.open_symbol_rename(path, 1, 6, name, handle, cx)
        });
    });
    ui.cx.run_until_parked();
}

#[gpui_kit::test]
fn a_rename_changes_open_and_closed_files_and_one_undo_takes_it_back(cx: &mut TestAppContext) {
    let mut ui = Ui::open(
        cx,
        "rename-symbol",
        "<?php
class Foo {}
new Foo();
",
    );
    let other = ui.dir.join("B.php");
    std::fs::write(&other, "<?php\n$x = new Foo();\n").unwrap();
    open_symbol_rename(&mut ui, "Foo");
    let edit = phpr_lsp::WorkspaceEdit {
        files: vec![
            // Two replacements in the open file, one in the file that is not open.
            phpr_lsp::FileEdits {
                path: ui.dir.join("test.php"),
                edits: [(1, 6, 9), (2, 4, 7)]
                    .into_iter()
                    .flat_map(|(line, from, to)| {
                        rename_edit(&ui.dir.join("test.php"), line, from, to, "Bar").edits
                    })
                    .collect(),
            },
            rename_edit(&other, 1, 9, 12, "Bar"),
        ],
        unsupported: false,
    };
    let window = ui.window.clone();
    ui.cx.update(|handle, cx| {
        window.update(cx, |w, cx| w.apply_rename(edit, handle, cx));
    });
    ui.wait("the closed file", |_| {
        std::fs::read_to_string(&other).is_ok_and(|text| text.contains("Bar"))
    });
    ui.cx.run_until_parked();
    assert_eq!(
        ui.text(),
        "<?php
class Bar {}
new Bar();
"
    );
    assert_eq!(
        std::fs::read_to_string(&other).unwrap(),
        "<?php\n$x = new Bar();\n"
    );
    assert!(
        ui.window
            .read_with(&ui.cx, |w, _| w.file_op_dialog.is_none())
    );
    // One undo step for the whole file.
    ui.keys("ctrl-z");
    assert_eq!(
        ui.text(),
        "<?php
class Foo {}
new Foo();
"
    );
}

#[gpui_kit::test]
fn a_rename_with_file_operations_or_nothing_to_do_is_refused_in_the_dialog(
    cx: &mut TestAppContext,
) {
    let mut ui = Ui::open(
        cx,
        "rename-refused",
        "<?php
class Foo {}
",
    );
    open_symbol_rename(&mut ui, "Foo");
    let window = ui.window.clone();
    let problem = |ui: &Ui| {
        ui.window.read_with(&ui.cx, |w, _| {
            w.file_op_dialog
                .as_ref()
                .and_then(|dialog| dialog.problem().map(str::to_owned))
        })
    };
    for edit in [
        phpr_lsp::WorkspaceEdit {
            files: vec![],
            unsupported: true,
        },
        phpr_lsp::WorkspaceEdit::default(),
    ] {
        ui.cx.update(|handle, cx| {
            window.update(cx, |w, cx| w.apply_rename(edit, handle, cx));
        });
        ui.cx.run_until_parked();
        assert!(problem(&ui).is_some(), "the dialog says why");
    }
    ui.keys("escape");
    assert!(
        ui.window
            .read_with(&ui.cx, |w, _| w.file_op_dialog.is_none())
    );
}

#[gpui_kit::test]
fn the_name_of_a_rename_must_be_one_word_and_a_variable_is_shown_without_its_dollar(
    cx: &mut TestAppContext,
) {
    let mut ui = Ui::open(
        cx,
        "rename-name",
        "<?php
$value = 1;
",
    );
    open_symbol_rename(&mut ui, "$value");
    let shown = ui.window.read_with(&ui.cx, |w, _| {
        w.file_op_dialog
            .as_ref()
            .map(|dialog| dialog.field().text())
    });
    assert_eq!(shown.as_deref(), Some("value"));
    // The old name selected: typing replaces it.
    ui.type_text("two words");
    ui.keys("enter");
    let problem = ui.window.read_with(&ui.cx, |w, _| {
        w.file_op_dialog
            .as_ref()
            .and_then(|dialog| dialog.problem().map(str::to_owned))
    });
    assert_eq!(problem.as_deref(), Some("The name must be one word"));
    // The same name closes the dialog without asking the server.
    ui.keys("ctrl-a");
    ui.type_text("value");
    ui.keys("enter");
    assert!(
        ui.window
            .read_with(&ui.cx, |w, _| w.file_op_dialog.is_none())
    );
}

#[gpui_kit::test]
fn show_usages_lists_the_lines_filters_them_and_opens_one(cx: &mut TestAppContext) {
    let mut ui = Ui::open(
        cx,
        "show-usages",
        "<?php
new Foo();
$a = new Foo();
",
    );
    let path = ui.dir.join("test.php");
    let rows = vec![
        crate::navigation::UsageRow {
            path: path.clone(),
            display: "test.php".to_owned(),
            line: 1,
            column: 4,
            text: "new Foo();".to_owned(),
            highlights: vec![4, 5, 6],
        },
        crate::navigation::UsageRow {
            path,
            display: "test.php".to_owned(),
            line: 2,
            column: 9,
            text: "$a = new Foo();".to_owned(),
            highlights: vec![],
        },
    ];
    let window = ui.window.clone();
    ui.cx.update(|handle, cx| {
        window.update(cx, |w, cx| {
            w.open_usages_popup("Usages of Foo", rows, handle, cx)
        });
    });
    ui.cx.run_until_parked();
    assert_eq!(
        popup_titles(&ui),
        Some(vec!["new Foo();".to_owned(), "$a = new Foo();".to_owned()])
    );
    ui.type_text("$a");
    assert_eq!(popup_titles(&ui), Some(vec!["$a = new Foo();".to_owned()]));
    ui.keys("enter");
    assert!(popup_titles(&ui).is_none());
    let caret = ui.window.read_with(&ui.cx, |w, cx| {
        let position = w.active_editor().unwrap().read(cx).caret_position();
        (position.line, position.column)
    });
    assert_eq!(caret, (2, 9));
}

#[gpui_kit::test]
fn highlighted_usages_go_with_escape_and_with_an_edit(cx: &mut TestAppContext) {
    let mut ui = Ui::open(
        cx,
        "highlight-usages",
        "<?php
new Foo();
",
    );
    let place = phpr_lsp::Highlight {
        line: 1,
        character: 4,
        end_line: 1,
        end_character: 7,
    };
    let marked = |ui: &Ui| {
        ui.window.read_with(&ui.cx, |w, cx| {
            w.active_editor()
                .unwrap()
                .read(cx)
                .usage_highlights()
                .to_vec()
        })
    };
    let window = ui.window.clone();
    let mark = |ui: &mut Ui| {
        ui.cx.update(|_, cx| {
            window.update(cx, |w, cx| {
                if let Some(editor) = w.active_editor().cloned() {
                    editor.update(cx, |editor, cx| {
                        editor.set_usage_highlights(std::slice::from_ref(&place), cx);
                    });
                }
            });
        });
    };
    mark(&mut ui);
    // The second line starts at char 6; the name is at 4..7 of it.
    assert_eq!(marked(&ui), vec![10..13]);
    ui.keys("escape");
    assert!(marked(&ui).is_empty());
    mark(&mut ui);
    ui.type_text("x");
    assert!(marked(&ui).is_empty());
}

/// A stand-in for `php` in the folder of the test (a batch file on Windows): it prints what it
/// is run with, a PHP error with the path of the script, and ends with the code 2. With `slow`
/// it prints one line and then waits.
fn run_stand_in(name: &str, slow: bool) -> (Settings, PathBuf) {
    let dir = std::env::temp_dir().join(format!("phpr-ui-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (file, text) = if cfg!(windows) {
        let wait = if slow {
            "ping -n 30 127.0.0.1 > nul\r\n"
        } else {
            ""
        };
        (
            "php.cmd",
            format!(
                "@echo off\r\necho hello from php\r\necho args:%*\r\n{wait}echo PHP Fatal error:  oops in %1 on line 2\r\necho to stderr 1>&2\r\nexit /b 2\r\n"
            ),
        )
    } else {
        let wait = if slow { "sleep 30\n" } else { "" };
        (
            "php",
            format!(
                "#!/bin/sh\necho hello from php\necho \"args:$*\"\n{wait}echo \"PHP Fatal error:  oops in $1 on line 2\"\necho to stderr >&2\nexit 2\n"
            ),
        )
    };
    let program = dir.join(file);
    std::fs::write(&program, text).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let mut settings = Settings::default();
    settings.php.path = Some(program.display().to_string());
    (settings, dir)
}

/// Like `Ui::wait`, and the clock moves on, so that the Run window looks at the output.
#[track_caller]
fn wait_run(ui: &mut Ui, what: &str, done: impl Fn(&Ui) -> bool) {
    let end = Instant::now() + Duration::from_secs(20);
    loop {
        ui.cx.executor().advance_clock(Duration::from_millis(50));
        ui.cx.run_until_parked();
        if done(ui) {
            return;
        }
        assert!(Instant::now() < end, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn run_texts(ui: &Ui) -> Vec<String> {
    ui.window
        .read_with(&ui.cx, |w, cx| w.run_view.read(cx).texts())
}

fn run_running(ui: &Ui) -> bool {
    ui.window
        .read_with(&ui.cx, |w, cx| w.run_view.read(cx).is_running())
}

fn open_test_file(ui: &mut Ui) {
    let (window, file) = (ui.window.clone(), ui.dir.join("test.php"));
    ui.cx.update(|w, cx| {
        window.update(cx, |this, cx| this.open_file(&file, w, cx));
    });
    ui.wait("the file to open", |ui| {
        ui.window
            .read_with(&ui.cx, |w, _| w.active_editor().is_some())
    });
}

#[gpui_kit::test]
fn run_current_file_shows_the_output_links_the_path_and_saves_the_configuration(
    cx: &mut TestAppContext,
) {
    let (settings, _) = run_stand_in("run-file", false);
    let mut ui = Ui::start(
        cx,
        "run-file",
        "<?php
echo 1;
",
        settings,
        true,
    );
    open_test_file(&mut ui);
    ui.keys("ctrl-shift-f10");
    wait_run(&mut ui, "the end of the run", |ui| {
        run_texts(ui)
            .iter()
            .any(|line| line.starts_with("Process finished with exit code 2"))
    });
    let texts = run_texts(&ui);
    assert!(
        texts.iter().any(|line| line == "hello from php"),
        "{texts:?}"
    );
    assert!(
        texts.iter().any(|line| line.trim() == "to stderr"),
        "{texts:?}"
    );
    // The script was given to php as an absolute path.
    let script = ui.dir.join("test.php").display().to_string();
    assert!(
        texts
            .iter()
            .any(|line| line.starts_with("args:") && line.contains(&script)),
        "{texts:?}"
    );
    // The tool window is shown, and the configuration is kept and selected.
    assert!(
        ui.window
            .read_with(&ui.cx, |w, _| w.tool_windows.is_visible("Run"))
    );
    let key = ui.dir.to_string_lossy().into_owned();
    let saved = ui
        .window
        .read_with(&ui.cx, |w, _| w.session.run_configurations(&key));
    assert_eq!(saved.selected.as_deref(), Some("test.php"));
    assert_eq!(saved.configurations.len(), 1);
    assert_eq!(saved.configurations[0].script, "test.php");
    // A click on the path of the error goes to that line.
    let window = ui.window.clone();
    ui.cx.update(|_, cx| {
        window.update(cx, |w, cx| {
            w.run_view.update(cx, |_, cx| {
                cx.emit(crate::run_view::RunViewEvent::Open {
                    path: ui.dir.join("test.php"),
                    line: 2,
                    column: None,
                });
            });
        });
    });
    ui.wait("the caret to move to the line", |ui| {
        ui.window.read_with(&ui.cx, |w, cx| {
            w.active_editor()
                .is_some_and(|e| e.read(cx).caret_position().line == 1)
        })
    });
    // `Shift+F10` runs the selected configuration again, without a second one.
    let runs = |ui: &Ui| {
        ui.window
            .read_with(&ui.cx, |w, cx| w.run_view.read(cx).runs())
    };
    let first = runs(&ui);
    ui.keys("shift-f10");
    wait_run(&mut ui, "the second run", |ui| runs(ui) == first + 1);
    wait_run(&mut ui, "its end", |ui| !run_running(ui));
    let again = ui
        .window
        .read_with(&ui.cx, |w, _| w.session.run_configurations(&key));
    assert_eq!(again.configurations.len(), 1);
    // `Run...` lists the configurations; choosing one runs it.
    let before = runs(&ui);
    ui.keys("alt-shift-f10");
    assert_eq!(
        popup_titles(&ui),
        Some(vec![
            "test.php".to_owned(),
            "Edit Configurations...".to_owned()
        ])
    );
    ui.keys("enter");
    assert!(popup_titles(&ui).is_none());
    // The stand-in may end before it is seen running: the count tells a new run.
    wait_run(&mut ui, "the third run", |ui| runs(ui) == before + 1);
    wait_run(&mut ui, "its end", |ui| !run_running(ui));
}

#[gpui_kit::test]
fn stop_ends_a_running_script(cx: &mut TestAppContext) {
    let (settings, _) = run_stand_in("run-stop", true);
    let mut ui = Ui::start(
        cx, "run-stop", "<?php
", settings, true,
    );
    open_test_file(&mut ui);
    ui.keys("shift-f10");
    wait_run(&mut ui, "the first line of output", |ui| {
        run_texts(ui).iter().any(|line| line == "hello from php")
    });
    assert!(run_running(&ui), "the script waits");
    ui.keys("ctrl-f2");
    wait_run(&mut ui, "the end of the run", |ui| !run_running(ui));
    let status = ui
        .window
        .read_with(&ui.cx, |w, cx| w.run_view.read(cx).status().clone());
    assert_eq!(status, crate::run_view::RunStatus::Stopped);
    assert!(
        run_texts(&ui)
            .iter()
            .all(|line| !line.contains("PHP Fatal error")),
        "the script did not get to its end"
    );
}

#[gpui_kit::test]
fn debug_starts_listening_and_the_script_with_the_xdebug_options_and_its_connection_needs_no_question(
    cx: &mut TestAppContext,
) {
    let (settings, _) = run_stand_in("debug-run", false);
    let mut ui = Ui::start(
        cx,
        "debug-run",
        "<?php
echo 1;
",
        settings,
        true,
    );
    open_test_file(&mut ui);
    ui.window.update_in(&mut ui.cx, |w, _, _| {
        w.debugging.address = Some("127.0.0.1:0".parse().unwrap());
    });
    ui.keys("shift-f9");
    // PHPR listens now, and the script was started with the port of the listener.
    let addr = ui.window.read_with(&ui.cx, |w, _| {
        w.debugging.listener.as_ref().unwrap().local_addr()
    });
    wait_run(&mut ui, "the end of the run", |ui| {
        run_texts(ui)
            .iter()
            .any(|line| line.starts_with("Process finished"))
    });
    let script = ui.dir.join("test.php").display().to_string();
    let texts = run_texts(&ui);
    let args = texts
        .iter()
        .find(|line| line.starts_with("args:"))
        .cloned()
        .unwrap_or_default();
    assert!(args.contains("-dxdebug.mode=debug"), "{texts:?}");
    assert!(
        args.contains(&format!("-dxdebug.client_port={}", addr.port())),
        "{args}"
    );
    assert!(args.contains("-dxdebug.client_host=127.0.0.1"), "{args}");
    // The options come before the script.
    let options = args.find("-dxdebug.mode").unwrap();
    assert!(options < args.find(&script).unwrap(), "{args}");

    // Xdebug of that script connects: no question, the session starts.
    let uri = phpr_debug::path_to_file_uri(&script.replace(std::path::MAIN_SEPARATOR, "/"));
    let client = std::thread::spawn(move || {
        use std::io::{Read, Write};
        let mut stream = std::net::TcpStream::connect(addr).unwrap();
        let xml = format!(
            r#"<init xmlns="urn:debugger_protocol_v1" fileuri="{uri}" language="PHP" appid="1"><engine version="3.5.3"><![CDATA[Xdebug]]></engine></init>"#
        );
        let mut bytes = format!("{}\0{xml}", xml.len()).into_bytes();
        bytes.push(0);
        stream.write_all(&bytes).unwrap();
        // Keeps the connection until PHPR closes it.
        let mut sink = [0u8; 1024];
        while matches!(stream.read(&mut sink), Ok(read) if read > 0) {}
    });
    let end = Instant::now() + Duration::from_secs(10);
    loop {
        ui.cx.executor().advance_clock(Duration::from_millis(60));
        ui.cx.run_until_parked();
        let (session, dialog) = ui.window.read_with(&ui.cx, |w, _| {
            (w.debugging.session.is_some(), w.incoming_dialog.is_some())
        });
        assert!(
            !dialog,
            "the connection of a script that PHPR started is not asked about"
        );
        if session {
            break;
        }
        assert!(Instant::now() < end, "the session did not start");
        std::thread::sleep(Duration::from_millis(5));
    }
    // Ending the debug run ends the session.
    ui.window
        .update_in(&mut ui.cx, |w, window, cx| w.toggle_listening(window, cx));
    ui.window
        .update_in(&mut ui.cx, |w, _, cx| w.stop_debugging(cx));
    drop(client);
}

#[gpui_kit::test]
fn debug_without_a_trusted_project_or_file_does_not_listen(cx: &mut TestAppContext) {
    let (settings, _) = run_stand_in("debug-nofile", false);
    let mut ui = Ui::start(
        cx,
        "debug-nofile",
        "<?php
",
        settings,
        true,
    );
    // No file is open: nothing to debug, and nothing listens.
    ui.keys("ctrl-shift-f9");
    assert!(
        ui.window
            .read_with(&ui.cx, |w, _| w.debugging.listener.is_none())
    );
}

#[gpui_kit::test]
fn the_edit_configurations_dialog_adds_changes_copies_removes_and_checks(cx: &mut TestAppContext) {
    let mut ui = Ui::start(cx, "edit-runs", "<?php\n", Settings::default(), true);
    std::fs::write(ui.dir.join("b.php"), "<?php").unwrap();
    let window = ui.window.clone();
    ui.cx
        .update(|w, cx| window.update(cx, |this, cx| this.open_run_config_dialog(w, cx)));
    assert!(ui.window.read_with(&ui.cx, |w, _| w.run_dialog.is_some()));
    let key = ui.dir.to_string_lossy().into_owned();
    let stored = |ui: &Ui| {
        ui.window
            .read_with(&ui.cx, |w, _| w.session.run_configurations(&key))
    };
    // Two configurations: the first for `b.php` with arguments and a variable, the second a copy.
    ui.cx.update(|_, cx| {
        window.update(cx, |w, _| {
            let dialog = w.run_dialog.as_mut().unwrap();
            dialog.add(false);
            dialog.type_into(0, "Build");
            dialog.type_into(1, "b.php");
            dialog.type_into(2, "--fast 'a b'");
            dialog.type_into(4, "APP_ENV=dev;X=1");
            dialog.add(true);
            assert_eq!(dialog.names(), ["Build", "Build 2"]);
        });
    });
    // A repeated name is refused, and nothing is written.
    ui.cx.update(|_, cx| {
        window.update(cx, |w, _| {
            w.run_dialog.as_mut().unwrap().type_into(0, "Build");
        });
    });
    ui.keys("enter");
    assert!(
        ui.window.read_with(&ui.cx, |w, _| w.run_dialog.is_some()),
        "the dialog stays"
    );
    let problem = ui.window.read_with(&ui.cx, |w, _| {
        w.run_dialog.as_ref().unwrap().problem().map(str::to_owned)
    });
    assert!(problem.unwrap_or_default().contains("two configurations"));
    assert!(stored(&ui).configurations.is_empty());
    // A free name, and `OK` keeps both and selects the one that is shown.
    ui.cx.update(|_, cx| {
        window.update(cx, |w, _| {
            w.run_dialog.as_mut().unwrap().type_into(0, "Build again");
        });
    });
    ui.keys("enter");
    assert!(ui.window.read_with(&ui.cx, |w, _| w.run_dialog.is_none()));
    let saved = stored(&ui);
    assert_eq!(saved.configurations.len(), 2);
    assert_eq!(saved.selected.as_deref(), Some("Build again"));
    let first = &saved.configurations[0];
    assert_eq!(
        (first.name.as_str(), first.script.as_str()),
        ("Build", "b.php")
    );
    assert_eq!(first.arguments, "--fast 'a b'");
    assert_eq!(first.environment.len(), 2);
    assert_eq!(first.environment[0].name, "APP_ENV");
    // Open again, remove the shown one, and `Escape` writes nothing.
    ui.cx
        .update(|w, cx| window.update(cx, |this, cx| this.open_run_config_dialog(w, cx)));
    ui.cx.update(|_, cx| {
        window.update(cx, |w, _| w.run_dialog.as_mut().unwrap().remove());
    });
    ui.keys("escape");
    assert_eq!(stored(&ui).configurations.len(), 2);
}

#[gpui_kit::test]
fn the_run_widget_shows_the_selected_configuration_and_its_selector_chooses_without_running(
    cx: &mut TestAppContext,
) {
    let (settings, _) = run_stand_in("run-widget", false);
    let mut ui = Ui::start(cx, "run-widget", "<?php\n", settings, true);
    open_test_file(&mut ui);
    let label = |ui: &Ui| {
        ui.window
            .read_with(&ui.cx, |w, cx| w.run_selector_label(cx))
    };
    assert_eq!(label(&ui), "Current File");
    // Running the file makes its configuration the selected one.
    ui.keys("ctrl-shift-f10");
    wait_run(&mut ui, "the end of the run", |ui| {
        run_texts(ui)
            .iter()
            .any(|line| line.starts_with("Process finished"))
    });
    assert_eq!(label(&ui), "test.php");
    // The selector lists the configurations and `Edit Configurations...`.
    let window = ui.window.clone();
    ui.cx.update(|w, cx| {
        window.update(cx, |this, cx| {
            this.open_run_chooser(super::running::RunChoice::Select, w, cx);
        });
    });
    assert_eq!(
        popup_titles(&ui),
        Some(vec![
            "test.php".to_owned(),
            "Edit Configurations...".to_owned()
        ])
    );
    let runs = |ui: &Ui| {
        ui.window
            .read_with(&ui.cx, |w, cx| w.run_view.read(cx).runs())
    };
    let before = runs(&ui);
    ui.keys("enter");
    // Choosing only selects: no new run.
    assert_eq!(runs(&ui), before);
    // The last row opens the dialog.
    ui.cx.update(|w, cx| {
        window.update(cx, |this, cx| {
            this.open_run_chooser(super::running::RunChoice::Select, w, cx);
        });
    });
    ui.keys("down enter");
    assert!(ui.window.read_with(&ui.cx, |w, _| w.run_dialog.is_some()));
}

/// A project with a PHPUnit test and a stand-in for `php` that prints the output of a run with a
/// passed, a failed and a skipped test, and writes the arguments it got to `args.txt`.
fn test_project(name: &str) -> (Settings, PathBuf) {
    let dir = std::env::temp_dir().join(format!("phpr-ui-{}-{name}", std::process::id()));
    std::fs::create_dir_all(dir.join("vendor").join("bin")).unwrap();
    std::fs::create_dir_all(dir.join("tests")).unwrap();
    std::fs::write(dir.join("vendor").join("bin").join("phpunit"), "<?php").unwrap();
    std::fs::write(
        dir.join("tests").join("CartTest.php"),
        "<?php
use PHPUnit\\Framework\\TestCase;

final class CartTest extends TestCase
{
    public function testAdds(): void
    {
        $this->assertTrue(true);
    }

    public function testTotal(): void
    {
        $this->assertSame(4, 3);
    }

    public function testLater(): void
    {
        $this->markTestSkipped('later');
    }
}
",
    )
    .unwrap();
    let file = dir.join("tests").join("CartTest.php").display().to_string();
    let output = format!(
        "PHPUnit 10.5.2 by Sebastian Bergmann and contributors.
##teamcity[testSuiteStarted name='CartTest' locationHint='php_qn://{file}::\\CartTest' flowId='1']
##teamcity[testStarted name='testAdds' locationHint='php_qn://{file}::\\CartTest::testAdds' flowId='1']
##teamcity[testFinished name='testAdds' duration='4' flowId='1']
##teamcity[testStarted name='testTotal' locationHint='php_qn://{file}::\\CartTest::testTotal' flowId='1']
##teamcity[testFailed name='testTotal' message='Failed asserting that 3 is identical to 4.' details=' {file}:14|n' duration='2' flowId='1']
##teamcity[testFinished name='testTotal' duration='2' flowId='1']
##teamcity[testStarted name='testLater' locationHint='php_qn://{file}::\\CartTest::testLater' flowId='1']
##teamcity[testIgnored name='testLater' message='later' duration='0' flowId='1']
##teamcity[testFinished name='testLater' duration='0' flowId='1']
##teamcity[testSuiteFinished name='CartTest' flowId='1']
"
    );
    std::fs::write(dir.join("output.txt"), output).unwrap();
    let (script, text) = if cfg!(windows) {
        (
            "php.cmd",
            "@echo off\r\necho %* > \"%~dp0args.txt\"\r\ntype \"%~dp0output.txt\"\r\nexit /b 1\r\n",
        )
    } else {
        (
            "php",
            "#!/bin/sh\necho \"$*\" > \"$(dirname \"$0\")/args.txt\"\ncat \"$(dirname \"$0\")/output.txt\"\nexit 1\n",
        )
    };
    let program = dir.join(script);
    std::fs::write(&program, text).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let mut settings = Settings::default();
    settings.php.path = Some(program.display().to_string());
    (settings, dir)
}

/// Opens `tests/CartTest.php` of a project made by `test_project` and waits for the editor.
fn open_cart_test(ui: &mut Ui, dir: &std::path::Path) {
    let file = dir.join("tests").join("CartTest.php");
    let (window, opened) = (ui.window.clone(), file);
    ui.cx.update(|w, cx| {
        window.update(cx, |this, cx| this.open_file(&opened, w, cx));
    });
    ui.wait("the test file", |ui| {
        ui.window.read_with(&ui.cx, |w, cx| {
            w.active_editor()
                .is_some_and(|e| e.read(cx).path() == Some(opened.as_path()))
        })
    });
}

#[gpui_kit::test]
fn a_test_file_has_run_icons_for_its_class_and_its_methods(cx: &mut TestAppContext) {
    use phpr_project::testing::TestMarkKind;

    let (settings, dir) = test_project("tests-icons");
    let mut ui = Ui::start(
        cx,
        "tests-icons",
        "<?php
",
        settings,
        true,
    );
    open_cart_test(&mut ui, &dir);
    let marks = ui.window.read_with(&ui.cx, |w, cx| {
        w.active_editor()
            .unwrap()
            .read(cx)
            .test_marks()
            .iter()
            .map(|mark| (mark.line, mark.kind.clone()))
            .collect::<Vec<_>>()
    });
    assert_eq!(
        marks,
        [
            (3, TestMarkKind::Class("CartTest".to_owned())),
            (5, TestMarkKind::Method("testAdds".to_owned())),
            (10, TestMarkKind::Method("testTotal".to_owned())),
            (15, TestMarkKind::Method("testLater".to_owned())),
        ]
    );
    // The icons follow the text: two lines more above moves them down by two.
    ui.cx.update(|_, cx| {
        ui.window.update(cx, |w, cx| {
            let editor = w.active_editor().unwrap().clone();
            editor.update(cx, |editor, cx| {
                editor.replace_bytes(
                    0..0,
                    "<?php
// edit
",
                    cx,
                );
            });
        });
    });
    let lines = ui.window.read_with(&ui.cx, |w, cx| {
        w.active_editor()
            .unwrap()
            .read(cx)
            .test_marks()
            .iter()
            .map(|mark| mark.line)
            .collect::<Vec<_>>()
    });
    assert_eq!(lines, [5, 7, 12, 17], "the icons moved with the text");
    let _ = std::fs::remove_dir_all(&dir);
}

#[gpui_kit::test]
fn the_menu_of_a_run_icon_runs_and_debugs_that_test(cx: &mut TestAppContext) {
    use phpr_keymap::ActionId;

    let (settings, dir) = test_project("tests-icon-menu");
    let mut ui = Ui::start(
        cx,
        "tests-icon-menu",
        "<?php
",
        settings,
        true,
    );
    ui.window.update_in(&mut ui.cx, |w, _, _| {
        w.debugging.address = Some("127.0.0.1:0".parse().unwrap());
    });
    open_cart_test(&mut ui, &dir);
    let window = ui.window.clone();
    // The icon of `testTotal` (line 10) offers `Run` and `Debug` for that method.
    let open_menu = |ui: &mut Ui| {
        ui.cx.update(|_, cx| {
            window.update(cx, |this, cx| {
                let editor = this.active_editor().unwrap().clone();
                this.open_test_mark_menu(&editor, 10, Default::default(), cx);
            });
        });
    };
    open_menu(&mut ui);
    let texts = ui.window.read_with(&ui.cx, |w, _| {
        let menu = w.context_menu.as_ref().unwrap();
        (
            menu.text_of(&ActionId::new("RunClass")),
            menu.text_of(&ActionId::new("DebugClass")),
        )
    });
    assert_eq!(
        texts,
        (
            Some("Run 'testTotal()'".to_owned()),
            Some("Debug 'testTotal()'".to_owned())
        )
    );
    ui.cx.update(|w, cx| {
        window.update(cx, |this, cx| {
            this.perform_context(&ActionId::new("RunClass"), w, cx);
        });
    });
    wait_run(&mut ui, "the run", |_| runner_args_written(&dir));
    let args = runner_args(&dir);
    assert!(
        args.contains("--filter") && args.contains("testTotal"),
        "{args}"
    );
    assert!(
        !args.contains("xdebug"),
        "a plain run has no debugger: {args}"
    );
    wait_run(&mut ui, "its end", |ui| !run_running(ui));
    // `Debug` starts the same test with the Xdebug options in front of the runner.
    std::fs::remove_file(dir.join("args.txt")).unwrap();
    open_menu(&mut ui);
    ui.cx.update(|w, cx| {
        window.update(cx, |this, cx| {
            this.perform_context(&ActionId::new("DebugClass"), w, cx);
        });
    });
    wait_run(&mut ui, "the debug run", |_| runner_args_written(&dir));
    let args = runner_args(&dir);
    assert!(args.contains("-dxdebug.mode=debug"), "{args}");
    assert!(args.contains("-dxdebug.client_host=127.0.0.1"), "{args}");
    assert!(args.contains("testTotal"), "{args}");
    let options = args.find("-dxdebug.mode").unwrap();
    assert!(
        options < args.find("phpunit").unwrap(),
        "options first: {args}"
    );
    // The debugger listens now.
    assert!(ui.window.read_with(&ui.cx, |w, _| w.is_listening()));
    // `Rerun` does the same again, with the debugger.
    wait_run(&mut ui, "its end", |ui| !run_running(ui));
    std::fs::remove_file(dir.join("args.txt")).unwrap();
    ui.cx
        .update(|w, cx| window.update(cx, |this, cx| this.rerun(w, cx)));
    wait_run(&mut ui, "the rerun", |_| runner_args_written(&dir));
    assert!(runner_args(&dir).contains("-dxdebug.mode=debug"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[gpui_kit::test]
fn debug_on_a_test_file_debugs_the_tests_not_the_script(cx: &mut TestAppContext) {
    let (settings, dir) = test_project("tests-debug-key");
    let mut ui = Ui::start(
        cx,
        "tests-debug-key",
        "<?php
",
        settings,
        true,
    );
    ui.window.update_in(&mut ui.cx, |w, _, _| {
        w.debugging.address = Some("127.0.0.1:0".parse().unwrap());
    });
    open_cart_test(&mut ui, &dir);
    ui.keys("ctrl-shift-f9");
    wait_run(&mut ui, "the debug run", |_| runner_args_written(&dir));
    let args = runner_args(&dir);
    assert!(args.contains("--teamcity"), "{args}");
    assert!(args.contains("-dxdebug.mode=debug"), "{args}");
    let is_test_run = ui
        .window
        .read_with(&ui.cx, |w, cx| w.run_view.read(cx).is_test_run());
    assert!(is_test_run);
    let _ = std::fs::remove_dir_all(&dir);
}

#[gpui_kit::test]
fn a_phpunit_configuration_runs_with_its_fields_and_rerun_does_the_same(cx: &mut TestAppContext) {
    use phpr_settings::{EnvironmentVariable, RunConfiguration, RunKind};

    use super::running::RunMode;

    let (settings, dir) = test_project("tests-config");
    let mut ui = Ui::start(cx, "tests-config", "<?php\n", settings, true);
    std::fs::write(dir.join("phpunit.ci.xml"), "<phpunit/>").unwrap();
    let window = ui.window.clone();
    let configuration = RunConfiguration {
        name: "Cart unit".to_owned(),
        kind: RunKind::PhpUnit,
        script: "tests/CartTest.php".to_owned(),
        filter: "testTotal".to_owned(),
        config_file: "phpunit.ci.xml".to_owned(),
        arguments: "--stop-on-failure".to_owned(),
        environment: vec![EnvironmentVariable {
            name: "APP_ENV".to_owned(),
            value: "testing".to_owned(),
        }],
        ..RunConfiguration::default()
    };
    let start = |ui: &mut Ui, mode: RunMode| {
        ui.cx.update(|w, cx| {
            window.update(cx, |this, cx| this.start_run(&configuration, mode, w, cx));
        });
    };
    start(&mut ui, RunMode::Run);
    wait_run(&mut ui, "the run", |_| runner_args_written(&dir));
    let args = runner_args(&dir);
    assert!(args.contains("--teamcity"), "{args}");
    assert!(args.contains("--configuration phpunit.ci.xml"), "{args}");
    assert!(args.contains("--stop-on-failure"), "{args}");
    assert!(args.contains("--filter testTotal"), "{args}");
    assert!(args.contains("CartTest.php"), "{args}");
    let is_tests = |ui: &Ui| {
        ui.window
            .read_with(&ui.cx, |w, cx| w.run_view.read(cx).is_test_run())
    };
    wait_run(&mut ui, "its end", |ui| !run_running(ui));
    assert!(is_tests(&ui), "the tree of the tests");
    assert!(!args.contains("xdebug"), "{args}");
    // `Rerun` starts the same configuration again.
    std::fs::remove_file(dir.join("args.txt")).unwrap();
    ui.cx
        .update(|w, cx| window.update(cx, |this, cx| this.rerun(w, cx)));
    wait_run(&mut ui, "the rerun", |_| runner_args_written(&dir));
    assert_eq!(runner_args(&dir), args);
    // `Debug` of the configuration puts the Xdebug options in front.
    wait_run(&mut ui, "its end", |ui| !run_running(ui));
    ui.window.update_in(&mut ui.cx, |w, _, _| {
        w.debugging.address = Some("127.0.0.1:0".parse().unwrap());
    });
    std::fs::remove_file(dir.join("args.txt")).unwrap();
    start(&mut ui, RunMode::Debug);
    wait_run(&mut ui, "the debug run", |_| runner_args_written(&dir));
    let debug = runner_args(&dir);
    assert!(debug.contains("-dxdebug.mode=debug"), "{debug}");
    assert!(debug.contains("--configuration phpunit.ci.xml"), "{debug}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[gpui_kit::test]
fn a_pest_configuration_without_pest_says_so(cx: &mut TestAppContext) {
    use phpr_settings::{RunConfiguration, RunKind};

    use super::running::RunMode;

    // The project has PHPUnit only.
    let (settings, dir) = test_project("tests-config-pest");
    let mut ui = Ui::start(cx, "tests-config-pest", "<?php\n", settings, true);
    let window = ui.window.clone();
    let configuration = RunConfiguration {
        name: "Feature".to_owned(),
        kind: RunKind::Pest,
        ..RunConfiguration::default()
    };
    ui.cx.update(|w, cx| {
        window.update(cx, |this, cx| {
            this.start_run(&configuration, RunMode::Run, w, cx);
        });
    });
    let message = ui.window.read_with(&ui.cx, |w, _| {
        w.message.as_ref().map(|(_, text)| text.clone())
    });
    assert!(
        message.unwrap_or_default().starts_with("No Pest"),
        "the status bar says that Pest is missing"
    );
    assert!(!runner_args_written(&dir), "nothing was started");
    let _ = std::fs::remove_dir_all(&dir);
}

#[gpui_kit::test]
fn the_project_view_menu_of_a_folder_runs_and_debugs_its_tests(cx: &mut TestAppContext) {
    use phpr_keymap::ActionId;

    let (settings, dir) = test_project("tests-folder-menu");
    let mut ui = Ui::start(cx, "tests-folder-menu", "<?php\n", settings, true);
    ui.window.update_in(&mut ui.cx, |w, _, _| {
        w.debugging.address = Some("127.0.0.1:0".parse().unwrap());
    });
    let window = ui.window.clone();
    let folder = dir.join("tests");
    let open = |ui: &mut Ui, path: std::path::PathBuf| {
        ui.cx.update(|_, cx| {
            window.update(cx, |this, cx| {
                this.open_project_menu(path, Default::default(), cx);
            });
        });
    };
    open(&mut ui, folder.clone());
    let (run, debug) = ui.window.read_with(&ui.cx, |w, _| {
        let menu = w.context_menu.as_ref().unwrap();
        (
            menu.text_of(&ActionId::new("RunClass")),
            menu.text_of(&ActionId::new("DebugClass")),
        )
    });
    assert_eq!(run.as_deref(), Some("Run 'tests'"));
    assert_eq!(debug.as_deref(), Some("Debug 'tests'"));
    ui.cx.update(|w, cx| {
        window.update(cx, |this, cx| {
            this.perform_context(&ActionId::new("RunClass"), w, cx);
        });
    });
    wait_run(&mut ui, "the run", |_| runner_args_written(&dir));
    let args = runner_args(&dir);
    assert!(
        args.contains("--teamcity") && args.contains("tests"),
        "{args}"
    );
    assert!(!args.contains("--filter"), "the whole folder: {args}");
    wait_run(&mut ui, "its end", |ui| !run_running(ui));
    std::fs::remove_file(dir.join("args.txt")).unwrap();
    open(&mut ui, folder);
    ui.cx.update(|w, cx| {
        window.update(cx, |this, cx| {
            this.perform_context(&ActionId::new("DebugClass"), w, cx);
        });
    });
    wait_run(&mut ui, "the debug run", |_| runner_args_written(&dir));
    assert!(runner_args(&dir).contains("-dxdebug.mode=debug"));
    // A file that is not a test has no `Run` entry.
    wait_run(&mut ui, "its end", |ui| !run_running(ui));
    std::fs::write(dir.join("helper.php"), "<?php").unwrap();
    open(&mut ui, dir.join("helper.php"));
    let unavailable = ui.window.read_with(&ui.cx, |w, _| {
        w.context_menu
            .as_ref()
            .unwrap()
            .unavailable
            .contains(&ActionId::new("RunClass"))
    });
    assert!(unavailable);
    let _ = std::fs::remove_dir_all(&dir);
}

#[gpui_kit::test]
fn the_form_of_a_test_configuration_scrolls_to_the_field_that_tab_reaches(cx: &mut TestAppContext) {
    use phpr_settings::RunKind;

    let (settings, dir) = test_project("tests-config-scroll");
    let mut ui = Ui::start(
        cx,
        "tests-config-scroll",
        "<?php
",
        settings,
        true,
    );
    let window = ui.window.clone();
    ui.cx
        .update(|w, cx| window.update(cx, |this, cx| this.open_run_config_dialog(w, cx)));
    ui.cx.update(|_, cx| {
        window.update(cx, |w, _| {
            let dialog = w.run_dialog.as_mut().unwrap();
            dialog.add(false);
            dialog.set_kind(RunKind::PhpUnit);
        });
    });
    // A frame is drawn on a resize.
    ui.cx
        .simulate_resize(size(px(1000.0), px(crate::metrics::WINDOW_MIN_SIZE.1)));
    ui.cx.run_until_parked();
    let scrolled = |ui: &Ui| {
        ui.window
            .read_with(&ui.cx, |w, _| w.run_dialog.as_ref().unwrap().is_scrolled())
    };
    assert!(!scrolled(&ui), "the top of the form is shown first");
    // `Tab` to the last field (`Environment variables`) brings it into view.
    ui.keys("tab tab tab tab tab tab");
    ui.cx
        .simulate_resize(size(px(1001.0), px(crate::metrics::WINDOW_MIN_SIZE.1)));
    ui.cx.run_until_parked();
    assert!(scrolled(&ui), "the form scrolled to the last field");
    let _ = std::fs::remove_dir_all(&dir);
}

#[gpui_kit::test]
fn the_edit_configurations_dialog_makes_a_phpunit_configuration(cx: &mut TestAppContext) {
    use phpr_settings::RunKind;

    use super::run_config_dialog::{CONFIG, FILTER};

    let (settings, dir) = test_project("tests-config-dialog");
    let mut ui = Ui::start(cx, "tests-config-dialog", "<?php\n", settings, true);
    std::fs::write(dir.join("phpunit.ci.xml"), "<phpunit/>").unwrap();
    let window = ui.window.clone();
    ui.cx
        .update(|w, cx| window.update(cx, |this, cx| this.open_run_config_dialog(w, cx)));
    let key = dir.to_string_lossy().into_owned();
    ui.cx.update(|_, cx| {
        window.update(cx, |w, _| {
            let dialog = w.run_dialog.as_mut().unwrap();
            dialog.add(false);
            dialog.set_kind(RunKind::PhpUnit);
            dialog.type_into(0, "Unit");
            dialog.type_into(1, "tests");
            dialog.type_into(FILTER, "testAdds");
            dialog.type_into(CONFIG, "phpunit.ci.xml");
        });
    });
    ui.keys("enter");
    assert!(ui.window.read_with(&ui.cx, |w, _| w.run_dialog.is_none()));
    let saved = ui
        .window
        .read_with(&ui.cx, |w, _| w.session.run_configurations(&key));
    let config = &saved.configurations[0];
    assert_eq!(
        (config.kind, config.script.as_str(), config.filter.as_str()),
        (RunKind::PhpUnit, "tests", "testAdds")
    );
    assert_eq!(config.config_file, "phpunit.ci.xml");
    // A configuration file that is not there is refused.
    ui.cx
        .update(|w, cx| window.update(cx, |this, cx| this.open_run_config_dialog(w, cx)));
    ui.cx.update(|_, cx| {
        window.update(cx, |w, _| {
            w.run_dialog
                .as_mut()
                .unwrap()
                .type_into(CONFIG, "missing.xml");
        });
    });
    ui.keys("enter");
    let problem = ui.window.read_with(&ui.cx, |w, _| {
        w.run_dialog
            .as_ref()
            .and_then(|d| d.problem().map(str::to_owned))
    });
    assert!(problem.unwrap_or_default().contains("configuration file"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[gpui_kit::test]
fn the_test_tree_hides_ignored_tests_searches_collapses_and_shows_the_difference(
    cx: &mut TestAppContext,
) {
    let (settings, dir) = test_project("tests-tree-tools");
    let mut ui = Ui::start(
        cx,
        "tests-tree-tools",
        "<?php
",
        settings,
        true,
    );
    std::fs::write(
        dir.join("output.txt"),
        "PHPUnit 10.5.2 by Sebastian Bergmann and contributors.
##teamcity[testSuiteStarted name='CartTest' flowId='1']
##teamcity[testStarted name='testAdds' flowId='1']
##teamcity[testFinished name='testAdds' duration='4' flowId='1']
##teamcity[testStarted name='testTotal' flowId='1']
##teamcity[testFailed name='testTotal' message='Failed asserting that two strings are identical.' details=' x' type='comparisonFailure' actual='x|ny' expected='x|nz' duration='2' flowId='1']
##teamcity[testFinished name='testTotal' duration='2' flowId='1']
##teamcity[testStarted name='testLater' flowId='1']
##teamcity[testIgnored name='testLater' message='later' duration='0' flowId='1']
##teamcity[testFinished name='testLater' duration='0' flowId='1']
##teamcity[testSuiteFinished name='CartTest' flowId='1']
##teamcity[testSuiteStarted name='OrderTest' flowId='1']
##teamcity[testStarted name='testPlaces' flowId='1']
##teamcity[testFinished name='testPlaces' duration='1' flowId='1']
##teamcity[testSuiteFinished name='OrderTest' flowId='1']
",
    )
    .unwrap();
    open_cart_test(&mut ui, &dir);
    ui.keys("ctrl-shift-f10");
    wait_run(&mut ui, "the end of the run", |ui| {
        run_texts(ui)
            .iter()
            .any(|line| line.starts_with("Process finished"))
    });
    let window = ui.window.clone();
    let rows = |ui: &Ui| {
        ui.window
            .read_with(&ui.cx, |w, cx| w.run_view.read(cx).test_rows())
    };
    let view = |ui: &mut Ui,
                change: &dyn Fn(
        &mut crate::run_view::RunView,
        &mut gpui::Context<crate::run_view::RunView>,
    )| {
        let run_view = window.read_with(&ui.cx, |w, _| w.run_view.clone());
        ui.cx
            .update(|_, cx| run_view.update(cx, |view, cx| change(view, cx)));
    };
    let all = [
        "CartTest",
        "  testAdds",
        "  testTotal",
        "  testLater",
        "OrderTest",
        "  testPlaces",
    ];
    assert_eq!(rows(&ui), all);
    // `Show Ignored` off: the skipped test is gone.
    view(&mut ui, &|v, cx| v.toggle_ignored_for_test(cx));
    assert_eq!(
        rows(&ui),
        [
            "CartTest",
            "  testAdds",
            "  testTotal",
            "OrderTest",
            "  testPlaces"
        ]
    );
    view(&mut ui, &|v, cx| v.toggle_ignored_for_test(cx));
    // The failed comparison shows what only the expected and what only the actual value has.
    view(&mut ui, &|v, cx| v.choose_test("testTotal", cx));
    let detail = ui
        .window
        .read_with(&ui.cx, |w, cx| w.run_view.read(cx).detail_texts());
    assert!(
        detail.contains(&"Expected (-) and actual (+):".to_owned()),
        "{detail:?}"
    );
    assert!(detail.contains(&"- z".to_owned()), "{detail:?}");
    assert!(detail.contains(&"+ y".to_owned()), "{detail:?}");
    assert!(detail.contains(&"  x".to_owned()), "{detail:?}");
    // The search keeps the tests with the name and their suites; `Escape` clears it.
    view(&mut ui, &|v, cx| v.type_search("PLACES", cx));
    assert_eq!(rows(&ui), ["OrderTest", "  testPlaces"]);
    view(&mut ui, &|v, cx| v.type_search("x", cx));
    assert!(rows(&ui).is_empty());
    view(&mut ui, &|v, cx| v.press("backspace", cx));
    assert_eq!(rows(&ui), ["OrderTest", "  testPlaces"]);
    // A suite with the name shows all its tests.
    view(&mut ui, &|v, cx| {
        v.press("escape", cx);
        v.type_search("carttest", cx);
    });
    assert_eq!(
        rows(&ui),
        ["CartTest", "  testAdds", "  testTotal", "  testLater"]
    );
    view(&mut ui, &|v, cx| v.press("escape", cx));
    assert_eq!(rows(&ui), all);
    // `Collapse All` closes the suites, `Expand All` opens them.
    view(&mut ui, &|v, cx| v.collapse_all_for_test(cx));
    assert_eq!(rows(&ui), ["CartTest", "OrderTest"]);
    view(&mut ui, &|v, cx| v.expand_all_for_test(cx));
    assert_eq!(rows(&ui), all);
    let _ = std::fs::remove_dir_all(&dir);
}

#[gpui_kit::test]
fn the_root_of_the_test_tree_shows_the_whole_result_again(cx: &mut TestAppContext) {
    let (settings, dir) = test_project("tests-root");
    let mut ui = Ui::start(
        cx,
        "tests-root",
        "<?php
",
        settings,
        true,
    );
    open_cart_test(&mut ui, &dir);
    ui.keys("ctrl-shift-f10");
    wait_run(&mut ui, "the end of the run", |ui| {
        run_texts(ui)
            .iter()
            .any(|line| line.starts_with("Process finished"))
    });
    let window = ui.window.clone();
    let run_view = window.read_with(&ui.cx, |w, _| w.run_view.clone());
    let overall = |ui: &Ui| {
        run_view.read_with(&ui.cx, |view, _| {
            (view.shows_overall(), view.detail_texts())
        })
    };
    // The first failure is chosen by itself: the pane shows that test.
    let (shown, detail) = overall(&ui);
    assert!(!shown, "a failed test is chosen first");
    assert!(
        detail.iter().any(|line| line.starts_with("testTotal")),
        "{detail:?}"
    );
    // The root `Test Results` goes back to the whole result: the output of the runner.
    ui.cx
        .update(|_, cx| run_view.update(cx, |view, cx| view.choose_overall(cx)));
    let (shown, detail) = overall(&ui);
    assert!(shown);
    assert!(
        detail.iter().any(|line| line.starts_with("PHPUnit 10")),
        "{detail:?}"
    );
    // The rows of the tests are the same, and a test can be chosen again.
    assert_eq!(
        run_view.read_with(&ui.cx, |view, _| view.test_rows()).len(),
        4
    );
    ui.cx.update(|_, cx| {
        run_view.update(cx, |view, cx| view.choose_test("testAdds", cx));
    });
    assert!(!overall(&ui).0);
    let _ = std::fs::remove_dir_all(&dir);
}

fn test_counts(ui: &Ui) -> Option<phpr_project::testing::Counts> {
    ui.window
        .read_with(&ui.cx, |w, cx| w.run_view.read(cx).test_counts())
}

fn runner_args(dir: &std::path::Path) -> String {
    std::fs::read_to_string(dir.join("args.txt")).unwrap_or_default()
}

/// Whether the stand-in runner has written its arguments completely. The file exists as soon as
/// the shell opens it for the redirection, and is empty until the line is written: reading it
/// at that moment gave no arguments.
fn runner_args_written(dir: &std::path::Path) -> bool {
    runner_args(dir).ends_with('\n')
}

/// A PNG file that has only a header: enough for its size, not for drawing.
fn png_header(width: u32, height: u32) -> Vec<u8> {
    let mut bytes = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13];
    bytes.extend(b"IHDR");
    bytes.extend(width.to_be_bytes());
    bytes.extend(height.to_be_bytes());
    bytes.extend([8, 6, 0, 0, 0]);
    bytes
}

#[gpui_kit::test]
fn an_image_opens_in_the_viewer_and_is_never_written_as_text(cx: &mut TestAppContext) {
    let mut ui = Ui::start(
        cx,
        "image viewer",
        "<?php
",
        Settings::default(),
        true,
    );
    let file = ui.dir.join("pixel.png");
    let bytes = png_header(640, 480);
    std::fs::write(&file, &bytes).unwrap();
    let (window, opened) = (ui.window.clone(), file.clone());
    ui.cx.update(|w, cx| {
        window.update(cx, |this, cx| this.open_file(&opened, w, cx));
    });
    ui.wait("the image tab", |ui| {
        ui.window.read_with(&ui.cx, |w, cx| {
            w.active_editor()
                .is_some_and(|e| e.read(cx).path() == Some(opened.as_path()))
        })
    });
    let editor = ui
        .window
        .read_with(&ui.cx, |w, _| w.active_editor().cloned())
        .unwrap();
    assert!(editor.read_with(&ui.cx, |e, _| e.is_image()));
    assert_eq!(ui.text(), "");
    // The zoom actions of PhpStorm and the keys of the region actions step through the zoom.
    let zoom = |ui: &Ui| editor.read_with(&ui.cx, |e, _| e.image_zoom());
    assert_eq!(zoom(&ui), Some(crate::media::Zoom::Fit));
    ui.cx.update(|_, cx| {
        editor.update(cx, |e, cx| {
            e.perform("Images.Editor.ActualSize", cx);
        });
    });
    assert_eq!(zoom(&ui), Some(crate::media::Zoom::Factor(1.0)));
    ui.cx.update(|_, cx| {
        editor.update(cx, |e, cx| {
            e.perform("ExpandRegion", cx);
        });
    });
    assert_eq!(zoom(&ui), Some(crate::media::Zoom::Factor(1.5)));
    ui.cx.update(|_, cx| {
        editor.update(cx, |e, cx| {
            e.perform("Images.Editor.FitZoomToWindow", cx);
        });
    });
    assert_eq!(zoom(&ui), Some(crate::media::Zoom::Fit));
    // Typing and saving leave the file as it is.
    ui.type_text("x");
    ui.keys("ctrl-s");
    assert_eq!(std::fs::read(&file).unwrap(), bytes);
}

#[gpui_kit::test]
fn a_binary_file_is_not_shown_as_text_and_is_never_written(cx: &mut TestAppContext) {
    let mut ui = Ui::start(
        cx,
        "binary file",
        "<?php
",
        Settings::default(),
        true,
    );
    let file = ui.dir.join("data.bin");
    let bytes = b"MZ\0\0 binary".to_vec();
    std::fs::write(&file, &bytes).unwrap();
    let (window, opened) = (ui.window.clone(), file.clone());
    ui.cx.update(|w, cx| {
        window.update(cx, |this, cx| this.open_file(&opened, w, cx));
    });
    ui.wait("the tab of the binary file", |ui| {
        ui.window.read_with(&ui.cx, |w, cx| {
            w.active_editor()
                .is_some_and(|e| e.read(cx).path() == Some(opened.as_path()))
        })
    });
    assert_eq!(ui.text(), "");
    ui.type_text("x");
    ui.keys("ctrl-s");
    assert_eq!(std::fs::read(&file).unwrap(), bytes);
}

/// Opens the `+` menu of the Database window at `x`, and its submenu `Data Source`.
fn open_data_source_submenu(ui: &mut Ui, x: f32) {
    let window = ui.window.clone();
    ui.cx.update(|_, cx| {
        window.update(cx, |this, cx| {
            this.open_data_source_menu(point(px(x), px(100.0)), cx);
        });
    });
    ui.keys("down right");
    ui.cx.run_until_parked();
    // The popups measure themselves while they are painted, and the next frame puts the submenu
    // on its side; a test has to ask for the frames.
    let size = ui.cx.update(|w, _| w.viewport_size());
    for _ in 0..2 {
        ui.cx.simulate_resize(size);
        ui.cx.run_until_parked();
    }
}

#[gpui_kit::test]
fn a_submenu_at_the_right_edge_opens_to_the_left_and_stays_in_the_window(cx: &mut TestAppContext) {
    let mut ui = Ui::open(
        cx,
        "submenu edge",
        "<?php
",
    );
    ui.cx.simulate_resize(size(px(800.0), px(600.0)));
    ui.cx.run_until_parked();
    open_data_source_submenu(&mut ui, 700.0);
    let parent = ui.cx.debug_bounds("menu-popup-0").expect("the menu");
    let submenu = ui.cx.debug_bounds("menu-popup-1").expect("the submenu");
    assert!(submenu.right() <= px(800.0) + px(1.0), "{submenu:?}");
    assert!(
        submenu.right() <= parent.left() + px(2.0),
        "left of {parent:?}: {submenu:?}"
    );
}

#[gpui_kit::test]
fn a_submenu_with_room_on_the_right_opens_there(cx: &mut TestAppContext) {
    let mut ui = Ui::open(
        cx,
        "submenu room",
        "<?php
",
    );
    ui.cx.simulate_resize(size(px(1000.0), px(600.0)));
    ui.cx.run_until_parked();
    open_data_source_submenu(&mut ui, 100.0);
    let parent = ui.cx.debug_bounds("menu-popup-0").expect("the menu");
    let submenu = ui.cx.debug_bounds("menu-popup-1").expect("the submenu");
    assert!(
        submenu.left() >= parent.right() - px(2.0),
        "{parent:?} {submenu:?}"
    );
}

#[gpui_kit::test]
fn a_click_into_a_field_of_the_data_source_dialog_focuses_it(cx: &mut TestAppContext) {
    let mut ui = Ui::open(
        cx,
        "data source click",
        "<?php
",
    );
    ui.cx.simulate_resize(size(px(1200.0), px(800.0)));
    let window = ui.window.clone();
    ui.cx.update(|w, cx| {
        window.update(cx, |this, cx| {
            this.new_data_source(phpr_db::Kind::MariaDb, w, cx);
        });
    });
    ui.cx.run_until_parked();
    let focused = |ui: &Ui| {
        ui.window.read_with(&ui.cx, |w, _| {
            w.data_source_dialog.as_ref().map(|d| d.focused_field())
        })
    };
    assert_eq!(focused(&ui).as_deref(), Some("Name"));
    // A click moves the focus to the field, and typing goes into it.
    for (selector, field) in [
        ("data-source-field-User", "User"),
        ("data-source-field-Host", "Host"),
        ("data-source-field-Password", "Password"),
    ] {
        let bounds = ui.cx.debug_bounds(selector).expect("the field");
        ui.cx.simulate_click(bounds.center(), Modifiers::default());
        ui.cx.run_until_parked();
        assert_eq!(focused(&ui).as_deref(), Some(field));
    }
    let bounds = ui.cx.debug_bounds("data-source-field-User").unwrap();
    ui.cx.simulate_click(bounds.center(), Modifiers::default());
    ui.cx.run_until_parked();
    ui.type_text("dbadmin");
    let typed = ui.window.read_with(&ui.cx, |w, _| {
        w.data_source_dialog.as_ref().map(|d| d.text_of("user"))
    });
    assert_eq!(typed.as_deref(), Some("dbadmin"));
}

#[gpui_kit::test]
fn a_click_into_a_dialog_field_puts_the_caret_there_and_a_double_click_selects_a_word(
    cx: &mut TestAppContext,
) {
    let mut ui = Ui::open(cx, "data source caret", "<?php\n");
    ui.cx.simulate_resize(size(px(1200.0), px(800.0)));
    let window = ui.window.clone();
    ui.cx.update(|w, cx| {
        window.update(cx, |this, cx| {
            this.new_data_source(phpr_db::Kind::MariaDb, w, cx);
        });
    });
    ui.cx.run_until_parked();
    let bounds = ui
        .cx
        .debug_bounds("data-source-field-User")
        .expect("the field");
    ui.cx.simulate_click(bounds.center(), Modifiers::default());
    ui.cx.run_until_parked();
    ui.type_text("foo bar");
    let user = |ui: &Ui| {
        ui.window.read_with(&ui.cx, |w, _| {
            w.data_source_dialog.as_ref().map(|d| d.text_of("user"))
        })
    };
    assert_eq!(user(&ui).as_deref(), Some("foo bar"));
    // A click at the left end of the text (the field has 8 px of padding) puts the caret in
    // front of it.
    let at = |x: f32| point(bounds.left() + px(x), bounds.center().y);
    ui.cx.simulate_click(at(9.0), Modifiers::default());
    ui.cx.run_until_parked();
    ui.type_text("X");
    assert_eq!(user(&ui).as_deref(), Some("Xfoo bar"));
    // A double click on the first word selects it, and typing replaces it.
    ui.cx.simulate_event(MouseDownEvent {
        position: at(10.0),
        modifiers: Modifiers::default(),
        button: MouseButton::Left,
        click_count: 2,
        first_mouse: false,
    });
    ui.cx.run_until_parked();
    ui.type_text("Z");
    assert_eq!(user(&ui).as_deref(), Some("Z bar"));
}

#[gpui_kit::test]
fn a_test_runs_with_its_runner_as_a_tree_and_failed_tests_run_again(cx: &mut TestAppContext) {
    let (settings, dir) = test_project("tests-run");
    let mut ui = Ui::start(cx, "tests-run", "<?php\n", settings, true);
    let file = dir.join("tests").join("CartTest.php");
    let (window, opened) = (ui.window.clone(), file.clone());
    ui.cx.update(|w, cx| {
        window.update(cx, |this, cx| this.open_file(&opened, w, cx));
    });
    ui.wait("the test file", |ui| {
        ui.window.read_with(&ui.cx, |w, cx| {
            w.active_editor()
                .is_some_and(|e| e.read(cx).path() == Some(opened.as_path()))
        })
    });
    // The caret is in `testTotal`: only that method runs.
    ui.cx.update(|_, cx| {
        window.update(cx, |w, cx| {
            if let Some(editor) = w.active_editor().cloned() {
                editor.update(cx, |editor, cx| editor.goto(13, None, cx));
            }
        });
    });
    ui.keys("ctrl-shift-f10");
    wait_run(&mut ui, "the end of the run", |ui| {
        ui.window
            .read_with(&ui.cx, |w, cx| w.run_view.read(cx).is_test_run())
            && run_texts(ui)
                .iter()
                .any(|line| line.starts_with("Process finished"))
    });
    let args = runner_args(&dir);
    assert!(args.contains("--teamcity"), "{args}");
    assert!(args.contains("--filter"), "{args}");
    assert!(args.contains("testTotal"), "{args}");
    assert!(args.contains("CartTest.php"), "{args}");
    let counts = test_counts(&ui).unwrap();
    assert_eq!((counts.passed, counts.failed, counts.skipped), (1, 1, 1));
    // The service messages are not shown as text; the rest of the output is.
    let texts = run_texts(&ui);
    assert!(
        texts.iter().all(|line| !line.contains("##teamcity")),
        "{texts:?}"
    );
    assert!(
        texts.iter().any(|line| line.starts_with("PHPUnit 10")),
        "{texts:?}"
    );
    // `Rerun Failed Tests` runs the failed method only.
    std::fs::remove_file(dir.join("args.txt")).unwrap();
    ui.cx
        .update(|w, cx| window.update(cx, |this, cx| this.rerun_failed_tests(w, cx)));
    wait_run(&mut ui, "the second run", |_| runner_args_written(&dir));
    let again = runner_args(&dir);
    assert!(
        again.contains("--filter") && again.contains("testTotal"),
        "{again}"
    );
    assert!(!again.contains("CartTest.php"), "the filter alone: {again}");
    // `Run All Tests` has neither a filter nor a file.
    wait_run(&mut ui, "its end", |ui| !run_running(ui));
    std::fs::remove_file(dir.join("args.txt")).unwrap();
    ui.cx
        .update(|w, cx| window.update(cx, |this, cx| this.run_all_tests(w, cx)));
    wait_run(&mut ui, "the third run", |_| runner_args_written(&dir));
    let all = runner_args(&dir);
    assert!(
        all.contains("--teamcity") && !all.contains("--filter"),
        "{all}"
    );
    wait_run(&mut ui, "its end", |ui| !run_running(ui));
    // A double click on a test opens its method.
    ui.cx.update(|_, cx| {
        window.update(cx, |w, cx| {
            w.run_view.update(cx, |_, cx| {
                cx.emit(crate::run_view::RunViewEvent::OpenTest {
                    path: file.clone(),
                    method: "testLater".to_owned(),
                });
            });
        });
    });
    ui.wait("the caret at testLater", |ui| {
        ui.window.read_with(&ui.cx, |w, cx| {
            w.active_editor()
                .is_some_and(|e| e.read(cx).caret_position().line == 15)
        })
    });
}

#[gpui_kit::test]
fn tests_do_not_run_without_a_runner(cx: &mut TestAppContext) {
    let (settings, dir) = test_project("tests-norunner");
    std::fs::remove_file(dir.join("vendor").join("bin").join("phpunit")).unwrap();
    let mut ui = Ui::start(cx, "tests-norunner", "<?php\n", settings, true);
    let window = ui.window.clone();
    ui.cx
        .update(|w, cx| window.update(cx, |this, cx| this.run_all_tests(w, cx)));
    let message = ui.window.read_with(&ui.cx, |w, _| {
        w.message.as_ref().map(|(_, text)| text.clone())
    });
    assert!(message.unwrap_or_default().contains("No PHPUnit or Pest"));
    assert!(!run_running(&ui));
}

#[gpui_kit::test]
fn find_action_starts_on_the_actions(cx: &mut TestAppContext) {
    let mut ui = Ui::open(
        cx,
        "find-action",
        "<?php
",
    );
    ui.keys("ctrl-shift-a");
    let titles = popup_titles(&ui).expect("open");
    assert!(titles.iter().any(|t| t == "Delete Line"), "{titles:?}");
    ui.keys("escape");
    assert!(popup_titles(&ui).is_none());
}

#[gpui_kit::test]
fn search_everywhere_opens_files_of_the_project(cx: &mut TestAppContext) {
    let mut ui = Ui::start(
        cx,
        "everywhere-files",
        "<?php
",
        Settings::default(),
        true,
    );
    ui.wait("the file index", |ui| {
        ui.window.read_with(&ui.cx, |w, _| {
            w.file_index.as_ref().is_some_and(|index| index.is_ready())
        })
    });
    double_shift(&mut ui);
    ui.type_text("test.php:1");
    ui.wait("Go to File to list test.php", |ui| {
        popup_titles(ui).is_some_and(|t| t.iter().any(|t| t == "test.php"))
    });
    ui.keys("enter");
    ui.wait("the chosen file to open", |ui| {
        ui.window
            .read_with(&ui.cx, |w, _| w.active_editor().is_some())
    });
}

#[gpui_kit::test]
fn shift_clicks_are_not_a_double_shift(cx: &mut TestAppContext) {
    let mut ui = Ui::open(
        cx,
        "shift-clicks",
        "<?php
aaaa
bbbb
",
    );
    // Shift+Click twice in a row extends the selection twice.
    for offset in [8, 13] {
        let at = ui.point_of(offset);
        ui.cx.simulate_modifiers_change(Modifiers::shift());
        ui.cx.simulate_click(at, Modifiers::shift());
        ui.cx.simulate_modifiers_change(Modifiers::default());
    }
    ui.cx.run_until_parked();
    assert!(popup_titles(&ui).is_none(), "the popup opened");
    assert_eq!(ui.selections(), [(0, 13)]);
}

/// Opens `View` and the submenu `Active Editor`; returns its row.
fn open_active_editor_menu(ui: &mut Ui) -> usize {
    let window = ui.window.clone();
    let row = ui.cx.update(|_, cx| {
        window.update(cx, |w, cx| {
            let view = w
                .main_menu
                .menus
                .iter()
                .position(|m| m.text == "View")
                .unwrap();
            let row = w.main_menu.menus[view]
                .items
                .iter()
                .position(|item| {
                    matches!(item, phpr_keymap::MenuItem::Submenu(m) if m.text == "Active Editor")
                })
                .unwrap();
            w.navigator.click_menu(view, &w.main_menu);
            w.hover_menu_item(0, row, cx);
            row
        })
    });
    assert_eq!(menu_levels(ui), 2, "the submenu is open");
    row
}

fn hover(ui: &mut Ui, level: usize, index: usize) {
    let window = ui.window.clone();
    ui.cx.update(|_, cx| {
        window.update(cx, |w, cx| w.hover_menu_item(level, index, cx));
    });
}

fn menu_levels(ui: &Ui) -> usize {
    ui.window
        .read_with(&ui.cx, |w, _| w.navigator.visible_levels())
}

#[gpui_kit::test]
fn a_submenu_survives_the_way_across_other_rows(cx: &mut TestAppContext) {
    let mut ui = Ui::open(
        cx,
        "submenu-path",
        "<?php
",
    );
    let row = open_active_editor_menu(&mut ui);
    // The mouse brushes the rows below on its way into the submenu.
    hover(&mut ui, 0, row + 2);
    ui.cx.executor().advance_clock(Duration::from_millis(100));
    hover(&mut ui, 0, row + 3);
    ui.cx.executor().advance_clock(Duration::from_millis(100));
    assert_eq!(menu_levels(&ui), 2, "closed on the way");
    hover(&mut ui, 1, 0);
    ui.cx.executor().advance_clock(Duration::from_secs(2));
    ui.cx.run_until_parked();
    assert_eq!(menu_levels(&ui), 2, "closed after arriving");
}

#[gpui_kit::test]
fn resting_on_another_row_closes_the_submenu(cx: &mut TestAppContext) {
    let mut ui = Ui::open(
        cx,
        "submenu-rest",
        "<?php
",
    );
    let row = open_active_editor_menu(&mut ui);
    hover(&mut ui, 0, row + 2);
    ui.cx.executor().advance_clock(Duration::from_secs(1));
    ui.cx.run_until_parked();
    assert_eq!(menu_levels(&ui), 1);
}

/// The terminal shows the output of a real shell.
fn terminal_text(ui: &Ui) -> String {
    ui.window.read_with(&ui.cx, |w, cx| {
        w.terminals
            .active()
            .map_or_else(String::new, |tab| tab.view.read(cx).text().join(""))
    })
}

/// Settings for the terminal tests: `sh` without the user's startup files where there is one,
/// whatever `SHELL` is. (PowerShell on Windows reads its profile.)
fn terminal_settings() -> Settings {
    let mut settings = Settings::default();
    settings.terminal.shell_path = cfg!(unix).then(|| "/bin/sh".to_owned());
    settings
}

/// Waits until the shell of the shown terminal answers a command. That does not depend on how
/// its prompt looks (zsh shows `%`, a prompt can be anything).
fn wait_for_shell(ui: &mut Ui) {
    ui.wait("the shell to start", |ui| {
        ui.window.read_with(&ui.cx, |w, cx| {
            w.terminals
                .active()
                .is_some_and(|tab| tab.view.read(cx).has_session())
        })
    });
    let end = Instant::now() + Duration::from_secs(30);
    loop {
        // The shell builds the word, so that the typed command does not contain it. Input typed
        // before a line editor has started can be lost: ask again until it answers.
        ui.type_text(if cfg!(windows) {
            "echo ('re'+'ady')"
        } else {
            "echo re\"\"ady"
        });
        ui.keys("enter");
        let ask_again = Instant::now() + Duration::from_millis(1500);
        while Instant::now() < ask_again {
            ui.cx.run_until_parked();
            if terminal_text(ui).contains("ready") {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(Instant::now() < end, "the shell did not answer");
    }
}

/// Waits until the terminal shows no new output for a moment.
fn settle_terminal(ui: &mut Ui) {
    let mut last = terminal_text(ui);
    for _ in 0..100 {
        std::thread::sleep(Duration::from_millis(300));
        ui.cx.run_until_parked();
        let now = terminal_text(ui);
        if now == last {
            return;
        }
        last = now;
    }
    panic!("the terminal does not stop writing");
}

#[gpui_kit::test]
fn the_terminal_starts_in_the_project_and_gets_the_keys(cx: &mut TestAppContext) {
    let mut ui = Ui::start(cx, "terminal dir", "<?php\n", terminal_settings(), true);
    ui.keys("alt-f12");
    wait_for_shell(&mut ui);
    let directory = terminal_directory(&ui);
    let root = ui
        .window
        .read_with(&ui.cx, |w, cx| w.project_view.read(cx).project_root());
    assert_eq!(directory, root);

    // Typed text and Enter reach the shell, which writes into its directory.
    ui.type_text("echo made > marker.txt");
    ui.keys("enter");
    let marker = ui.dir.join("marker.txt");
    ui.wait("the shell to create the marker file", |_| marker.is_file());
    // The file can exist before the terminal has processed the echo of the typed command.
    ui.wait("the terminal to show the typed command", |ui| {
        terminal_text(ui).contains("marker.txt")
    });

    // Ctrl+W and the like are the shell's, Alt+F12 stays the IDE's.
    ui.keys("ctrl-w alt-f12");
    let visible = ui
        .window
        .read_with(&ui.cx, |w, _| w.tool_windows.is_visible("Terminal"));
    assert!(!visible);
    // Hiding keeps the shell and what it showed.
    assert!(terminal_text(&ui).contains("marker.txt"));
}

#[gpui_kit::test]
fn the_terminal_closes_when_the_shell_exits(cx: &mut TestAppContext) {
    let mut ui = Ui::start(cx, "terminal exit", "<?php\n", terminal_settings(), true);
    ui.keys("alt-f12");
    wait_for_shell(&mut ui);
    ui.type_text("exit");
    ui.keys("enter");
    ui.wait("the Terminal tool window to close", |ui| {
        ui.cx.executor().advance_clock(Duration::from_millis(20));
        ui.window
            .read_with(&ui.cx, |w, _| !w.tool_windows.is_visible("Terminal"))
    });
    assert_eq!(terminal_text(&ui), "");
}

// Fonts are measured differently from platform to platform, and system fonts can be large: the
// buttons must stay in the window even where the menus do not fit.
#[gpui_kit::test]
fn the_window_buttons_stay_visible_when_the_menus_do_not_fit(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "narrow-window", "<?php\n");
    ui.window.update(&mut ui.cx, |w, cx| {
        w.client_decorations_for_test = true;
        cx.notify();
    });
    let width = px(400.0);
    ui.cx
        .simulate_resize(size(width, px(crate::metrics::WINDOW_MIN_SIZE.1)));
    ui.cx.run_until_parked();
    for button in ["window-minimize", "window-maximize", "window-close"] {
        let bounds = ui.cx.debug_bounds(button).unwrap();
        assert!(
            bounds.right() <= width,
            "{button} ends at {:?}",
            bounds.right()
        );
    }
}

#[gpui_kit::test]
fn the_header_shows_the_project_widget_between_menus_and_buttons(cx: &mut TestAppContext) {
    let mut ui = Ui::start(cx, "header-project", "<?php\n", Settings::default(), true);
    ui.window.update(&mut ui.cx, |w, cx| {
        w.client_decorations_for_test = true;
        cx.notify();
    });
    ui.cx.simulate_resize(size(px(1400.0), px(800.0)));
    ui.cx.run_until_parked();
    let widget = ui.cx.debug_bounds("project-widget").unwrap();
    let close = ui.cx.debug_bounds("window-close").unwrap();
    assert!(widget.right() <= close.left());
}

#[gpui_kit::test]
fn the_project_widget_lists_recent_projects_and_the_actions(cx: &mut TestAppContext) {
    let base = std::env::temp_dir().join(format!("phpr-widget-{}", std::process::id()));
    let shop = base.join("shop");
    std::fs::create_dir_all(&shop).unwrap();
    let mut ui = Ui::start(
        cx,
        "header-popup",
        "<?php
",
        recent(&[&shop]),
        true,
    );
    ui.cx.simulate_resize(size(px(1400.0), px(800.0)));
    ui.cx.run_until_parked();
    let widget = ui.cx.debug_bounds("project-widget").unwrap();
    ui.cx.simulate_click(widget.center(), Modifiers::default());
    ui.cx.run_until_parked();
    let titles = popup_titles(&ui).unwrap();
    assert_eq!(
        titles[titles.len() - 3..],
        ["Open...", "New Project...", "Clone Repository..."]
    );
    assert!(titles.contains(&"shop".to_owned()), "{titles:?}");
    // The actions reuse the existing dialogs.
    ui.type_text("clone");
    ui.keys("enter");
    ui.cx.run_until_parked();
    assert!(ui.window.read_with(&ui.cx, |w, _| w.clone_dialog.is_some()));
    let _ = std::fs::remove_dir_all(&base);
}

// On Windows the system, not PHPR, handles the click.
#[cfg(not(target_os = "windows"))]
#[gpui_kit::test]
fn the_close_button_saves_and_closes_the_window(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "close-button", "<?php\n");
    ui.window.update(&mut ui.cx, |w, cx| {
        w.client_decorations_for_test = true;
        cx.notify();
    });
    ui.type_text("// kept\n");
    let close = ui.cx.debug_bounds("window-close").unwrap();
    ui.cx.simulate_click(close.center(), Modifiers::default());
    ui.cx.run_until_parked();
    assert!(ui.cx.cx.windows().is_empty());
    let saved = std::fs::read_to_string(ui.dir.join("test.php")).unwrap();
    assert_eq!(saved, "// kept\n<?php\n");
}

fn terminal_tabs(ui: &Ui) -> (Vec<String>, usize) {
    ui.window.read_with(&ui.cx, |w, _| w.terminals.names())
}

fn terminal_directory(ui: &Ui) -> Option<std::path::PathBuf> {
    ui.window.read_with(&ui.cx, |w, cx| {
        let tab = w.terminals.active()?;
        tab.view.read(cx).directory().map(std::path::Path::to_owned)
    })
}

#[gpui_kit::test]
fn terminal_tabs_open_switch_and_close(cx: &mut TestAppContext) {
    let mut ui = Ui::start(cx, "terminal tabs", "<?php\n", terminal_settings(), true);
    let names = |names: &[&str]| names.iter().map(|&n| n.to_owned()).collect::<Vec<_>>();
    ui.keys("alt-f12");
    wait_for_shell(&mut ui);
    let project = terminal_directory(&ui);

    ui.keys("ctrl-shift-t");
    wait_for_shell(&mut ui);
    assert_eq!(terminal_tabs(&ui), (names(&["Local", "Local (2)"]), 1));
    // Every new tab starts in the project directory.
    assert_eq!(terminal_directory(&ui), project);

    ui.keys("alt-left");
    assert_eq!(terminal_tabs(&ui).1, 0);
    ui.keys("alt-right");
    assert_eq!(terminal_tabs(&ui).1, 1);

    // Closing one keeps the tool window, and its name is free again.
    ui.keys("alt-left ctrl-f4");
    assert_eq!(terminal_tabs(&ui), (names(&["Local (2)"]), 0));
    ui.keys("ctrl-shift-t");
    assert_eq!(terminal_tabs(&ui), (names(&["Local (2)", "Local"]), 1));

    // A shell that exits closes its own tab only.
    wait_for_shell(&mut ui);
    ui.type_text("exit");
    ui.keys("enter");
    ui.wait("the exited tab to close", |ui| {
        ui.cx.executor().advance_clock(Duration::from_millis(20));
        terminal_tabs(ui).0.len() == 1
    });
    ui.keys("ctrl-f4");
    assert_eq!(terminal_tabs(&ui).0.len(), 0);
    let visible = ui
        .window
        .read_with(&ui.cx, |w, _| w.tool_windows.is_visible("Terminal"));
    assert!(!visible);
}

#[gpui_kit::test]
fn open_in_terminal_starts_a_tab_in_that_folder(cx: &mut TestAppContext) {
    let mut ui = Ui::start(cx, "terminal folder", "<?php\n", terminal_settings(), true);
    let folder = ui.dir.join("sub folder");
    std::fs::create_dir_all(&folder).unwrap();
    let window = ui.window.clone();
    ui.cx.update(|_, cx| {
        window.update(cx, |this, cx| {
            this.open_project_menu(folder.clone(), Point::default(), cx);
        });
    });
    // `Open In | Terminal` by keyboard: New, Cut, Copy, Copy Path/Reference, (Paste is greyed out),
    // Find, Replace, Git, Rename, Delete, Bookmarks, Run, Debug, Open In.
    ui.keys("down down down down down down down down down down down down down right down enter");
    wait_for_shell(&mut ui);
    assert_eq!(terminal_directory(&ui), Some(folder));
    assert_eq!(terminal_tabs(&ui).0.len(), 1);
}

#[gpui_kit::test]
fn a_terminal_tab_can_be_renamed(cx: &mut TestAppContext) {
    let mut ui = Ui::start(
        cx,
        "terminal rename",
        "<?php
",
        terminal_settings(),
        true,
    );
    ui.keys("alt-f12");
    wait_for_shell(&mut ui);
    let window = ui.window.clone();
    let rename = |ui: &mut Ui| {
        ui.cx.update(|w, cx| {
            window.update(cx, |this, cx| this.start_rename(0, w, cx));
        });
        ui.cx.run_until_parked();
    };
    // Typing replaces the old name; the keys do not reach the shell.
    rename(&mut ui);
    ui.keys("a->a p->p i->i enter");
    assert_eq!(terminal_tabs(&ui).0, ["api"]);
    assert!(!terminal_text(&ui).contains("api"));
    // Escape keeps the name.
    rename(&mut ui);
    ui.keys("x->x escape");
    assert_eq!(terminal_tabs(&ui).0, ["api"]);
    // Afterwards the shell has the keys again.
    ui.type_text("echo back");
    ui.wait("the echoed text", |ui| {
        terminal_text(ui).contains("echo back")
    });
}

#[gpui_kit::test]
fn a_shell_chosen_in_the_menu_starts_in_the_project(cx: &mut TestAppContext) {
    let mut ui = Ui::start(cx, "shell menu", "<?php\n", terminal_settings(), true);
    ui.keys("alt-f12");
    wait_for_shell(&mut ui);
    let project = terminal_directory(&ui);
    let window = ui.window.clone();
    ui.cx.update(|_, cx| {
        window.update(cx, |this, cx| {
            this.open_shell_menu(Point::default(), cx);
        });
    });
    // The installed shells are looked up on another thread.
    ui.wait("the new-session menu", |ui| {
        ui.window
            .read_with(&ui.cx, |w, _| w.terminals.menu.is_some())
    });
    let choice = ui.window.read_with(&ui.cx, |w, _| {
        let menu = w.terminals.menu.as_ref()?;
        // Every system has at least one shell of its own.
        menu.sections.last()?.choices.first().cloned()
    });
    let choice = choice.unwrap();
    ui.cx.update(|w, cx| {
        window.update(cx, |this, cx| {
            this.open_chosen_shell(choice.clone(), w, cx);
        });
    });
    wait_for_shell(&mut ui);
    assert_eq!(
        terminal_tabs(&ui),
        (vec!["Local".to_owned(), choice.tab], 1)
    );
    assert_eq!(terminal_directory(&ui), project);
    let open = ui
        .window
        .read_with(&ui.cx, |w, _| w.terminals.menu.is_some());
    assert!(!open);
}

#[gpui_kit::test]
fn the_shell_menu_of_a_docker_project_offers_its_container(cx: &mut TestAppContext) {
    use phpr_terminal::Launch;

    let mut ui = Ui::start(
        cx,
        "shell menu docker",
        "<?php
",
        terminal_settings(),
        true,
    );
    let key = phpr_project::project_key(&ui.dir);
    let target = phpr_project::DockerTarget {
        kind: phpr_project::DockerKind::Service,
        name: "php".to_owned(),
        workdir: "/app".to_owned(),
        ..Default::default()
    };
    ui.window.update(&mut ui.cx, |w, _| {
        w.session.set_docker_target(key, Some(target.clone()));
    });
    let window = ui.window.clone();
    ui.cx
        .update(|_, cx| window.update(cx, |this, cx| this.open_shell_menu(Point::default(), cx)));
    ui.wait("the menu", |ui| {
        ui.window
            .read_with(&ui.cx, |w, _| w.terminals.menu.is_some())
    });
    let first = ui.window.read_with(&ui.cx, |w, _| {
        let section = w.terminals.menu.as_ref()?.sections.first()?;
        Some((section.title, section.choices.first()?.clone()))
    });
    let (title, choice) = first.unwrap();
    assert_eq!(title, "Docker");
    assert_eq!(choice.label, "Compose service php");
    assert_eq!(
        choice.launch,
        Launch::Docker {
            target,
            trusted: true
        }
    );
}

/// A stand-in `docker` for runs: `compose ps` says the service runs; `compose exec` writes its
/// arguments to `args.txt` next to it and prints a warning with a path of the container.
fn fake_docker_run(dir: &std::path::Path) -> PathBuf {
    std::fs::create_dir_all(dir).unwrap();
    let (name, script) = if cfg!(windows) {
        (
            "docker.cmd",
            "@echo off\r\nif \"%1\"==\"compose\" if \"%2\"==\"ps\" (echo php& exit /b 0)\r\necho %* > \"%~dp0args.txt\"\r\necho ran in the container\r\necho PHP Warning:  x in /app/test.php on line 2\r\nexit /b 0\r\n".to_owned(),
        )
    } else {
        (
            "docker",
            "#!/bin/sh\nif [ \"$1 $2\" = 'compose ps' ]; then echo php; exit 0; fi\necho \"$*\" > \"$(dirname \"$0\")/args.txt\"\necho ran in the container\necho 'PHP Warning:  x in /app/test.php on line 2'\nexit 0\n".to_owned(),
        )
    };
    let path = dir.join(name);
    std::fs::write(&path, script).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    path
}

/// Makes the project of `ui` a Docker project with a stand-in `docker`.
fn make_docker_project(ui: &mut Ui, docker: &std::path::Path) {
    let key = phpr_project::project_key(&ui.dir);
    let program = docker.to_string_lossy().into_owned();
    ui.window.update(&mut ui.cx, |w, _| {
        w.session.set_docker_target(
            key,
            Some(phpr_project::DockerTarget {
                kind: phpr_project::DockerKind::Service,
                name: "php".to_owned(),
                workdir: "/app".to_owned(),
                ..Default::default()
            }),
        );
        w.docker_program = Some(program);
    });
}

#[gpui_kit::test]
fn a_script_of_a_docker_project_runs_in_the_container_and_its_paths_come_back(
    cx: &mut TestAppContext,
) {
    let mut ui = Ui::start(
        cx,
        "run docker",
        "<?php\necho 1;\n",
        Settings::default(),
        true,
    );
    let scratch = folder_of_test("run-docker-fake");
    let docker = fake_docker_run(&scratch);
    make_docker_project(&mut ui, &docker);
    open_test_file(&mut ui);
    ui.keys("ctrl-shift-f10");
    wait_run(&mut ui, "the output of the container", |ui| {
        run_texts(ui)
            .iter()
            .any(|line| line.starts_with("Process finished"))
    });
    let texts = run_texts(&ui);
    assert!(
        texts.iter().any(|line| line == "ran in the container"),
        "{texts:?}"
    );
    // The path of the container in the output is the file of the project.
    let local = ui.dir.join("test.php").display().to_string();
    assert!(
        texts
            .iter()
            .any(|line| line.contains("PHP Warning") && line.contains(&local)),
        "{texts:?}"
    );
    // The script was given to PHP as the path in the container.
    let args = std::fs::read_to_string(scratch.join("args.txt")).unwrap_or_default();
    assert!(args.contains("exec") && args.contains("-w /app"), "{args}");
    assert!(args.contains("php /app/test.php"), "{args}");
    let _ = std::fs::remove_dir_all(&scratch);
}

#[gpui_kit::test]
fn debugging_in_a_container_connects_to_the_docker_host_and_maps_the_project(
    cx: &mut TestAppContext,
) {
    use super::running::RunMode;

    let mut ui = Ui::start(
        cx,
        "debug docker",
        "<?php\necho 1;\n",
        Settings::default(),
        true,
    );
    let scratch = folder_of_test("debug-docker-fake");
    let docker = fake_docker_run(&scratch);
    make_docker_project(&mut ui, &docker);
    open_test_file(&mut ui);
    ui.window.update_in(&mut ui.cx, |w, _, _| {
        w.debugging.address = Some("127.0.0.1:0".parse().unwrap());
    });
    let window = ui.window.clone();
    ui.cx.update(|w, cx| {
        window.update(cx, |this, cx| this.run_current_file(RunMode::Debug, w, cx));
    });
    wait_run(&mut ui, "the run", |ui| {
        run_texts(ui)
            .iter()
            .any(|line| line.starts_with("Process finished"))
    });
    let args = std::fs::read_to_string(scratch.join("args.txt")).unwrap_or_default();
    assert!(
        args.contains("-dxdebug.client_host=host.docker.internal"),
        "{args}"
    );
    assert!(args.contains("-dxdebug.mode=debug"), "{args}");
    let mappings = ui.window.read_with(&ui.cx, |w, _| {
        w.debugging
            .launch
            .iter()
            .map(|m| (m.server.clone(), m.local.clone()))
            .collect::<Vec<_>>()
    });
    assert_eq!(mappings, [("/app".to_owned(), ui.dir.clone())]);
    let _ = std::fs::remove_dir_all(&scratch);
}

/// A stand-in `docker` that answers the question whether Xdebug is loaded with `answer` and
/// every other call like `fake_docker_run`.
fn fake_docker_xdebug(dir: &std::path::Path, answer: &str) -> PathBuf {
    std::fs::create_dir_all(dir).unwrap();
    let (name, script) = if cfg!(windows) {
        (
            "docker.cmd",
            format!(
                "@echo off\r\nif \"%1\"==\"compose\" if \"%2\"==\"ps\" (echo php& exit /b 0)\r\necho %* | findstr extension_loaded >nul && (echo {answer}& exit /b 0)\r\necho %* > \"%~dp0args.txt\"\r\necho ran in the container\r\nexit /b 0\r\n"
            ),
        )
    } else {
        (
            "docker",
            format!(
                "#!/bin/sh\nif [ \"$1 $2\" = 'compose ps' ]; then echo php; exit 0; fi\ncase \"$*\" in *extension_loaded*) echo {answer}; exit 0;; esac\necho \"$*\" > \"$(dirname \"$0\")/args.txt\"\necho ran in the container\nexit 0\n"
            ),
        )
    };
    let path = dir.join(name);
    std::fs::write(&path, script).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    path
}

#[gpui_kit::test]
fn debugging_in_a_container_without_xdebug_says_so_and_does_not_start_the_script(
    cx: &mut TestAppContext,
) {
    use super::running::RunMode;

    let mut ui = Ui::start(
        cx,
        "debug docker no xdebug",
        "<?php\necho 1;\n",
        Settings::default(),
        true,
    );
    let scratch = folder_of_test("debug-docker-no-xdebug");
    let docker = fake_docker_xdebug(&scratch, "0");
    make_docker_project(&mut ui, &docker);
    open_test_file(&mut ui);
    ui.window.update_in(&mut ui.cx, |w, _, _| {
        w.debugging.address = Some("127.0.0.1:0".parse().unwrap());
    });
    let window = ui.window.clone();
    ui.cx.update(|w, cx| {
        window.update(cx, |this, cx| this.run_current_file(RunMode::Debug, w, cx));
    });
    wait_run(&mut ui, "the message", |ui| {
        run_texts(ui).iter().any(|line| {
            line.starts_with("Xdebug extension is not installed in the compose service php")
        })
    });
    // The script did not run.
    assert!(!scratch.join("args.txt").exists());
    // A plain `Run` does not need Xdebug.
    ui.cx.update(|w, cx| {
        window.update(cx, |this, cx| this.run_current_file(RunMode::Run, w, cx));
    });
    wait_run(&mut ui, "the run", |ui| {
        run_texts(ui)
            .iter()
            .any(|line| line.starts_with("Process finished"))
    });
    let _ = std::fs::remove_dir_all(&scratch);
}

#[gpui_kit::test]
fn a_container_that_does_not_connect_gets_a_hint_after_a_while(cx: &mut TestAppContext) {
    use super::running::RunMode;

    let mut ui = Ui::start(
        cx,
        "debug docker no connection",
        "<?php\necho 1;\n",
        Settings::default(),
        true,
    );
    let scratch = folder_of_test("debug-docker-no-connection");
    let docker = fake_docker_xdebug(&scratch, "1");
    make_docker_project(&mut ui, &docker);
    open_test_file(&mut ui);
    ui.window.update_in(&mut ui.cx, |w, _, _| {
        w.debugging.address = Some("127.0.0.1:0".parse().unwrap());
    });
    let window = ui.window.clone();
    ui.cx.update(|w, cx| {
        window.update(cx, |this, cx| this.run_current_file(RunMode::Debug, w, cx));
    });
    wait_run(&mut ui, "the run", |ui| {
        run_texts(ui)
            .iter()
            .any(|line| line.starts_with("Process finished"))
    });
    // Nothing connected and there is no hint yet.
    assert!(
        !run_texts(&ui)
            .iter()
            .any(|line| line.starts_with("No debug connection"))
    );
    ui.cx
        .executor()
        .advance_clock(super::debugging::NO_CONNECTION_AFTER + Duration::from_secs(1));
    ui.cx.run_until_parked();
    let texts = run_texts(&ui);
    assert!(
        texts
            .iter()
            .any(|line| line.starts_with("No debug connection arrived from the container")),
        "{texts:?}"
    );
    assert!(texts.iter().any(|line| line.contains("xdebug.mode=debug")));
    let _ = std::fs::remove_dir_all(&scratch);
}

#[gpui_kit::test]
fn a_container_that_connects_gets_no_hint(cx: &mut TestAppContext) {
    use super::running::RunMode;

    let mut ui = Ui::start(
        cx,
        "debug docker connected",
        "<?php\necho 1;\n",
        Settings::default(),
        true,
    );
    let scratch = folder_of_test("debug-docker-connected");
    let docker = fake_docker_xdebug(&scratch, "1");
    make_docker_project(&mut ui, &docker);
    open_test_file(&mut ui);
    ui.window.update_in(&mut ui.cx, |w, _, _| {
        w.debugging.address = Some("127.0.0.1:0".parse().unwrap());
    });
    let window = ui.window.clone();
    ui.cx.update(|w, cx| {
        window.update(cx, |this, cx| this.run_current_file(RunMode::Debug, w, cx));
    });
    wait_run(&mut ui, "the run", |ui| {
        run_texts(ui)
            .iter()
            .any(|line| line.starts_with("Process finished"))
    });
    // A connection came in the meantime.
    ui.window
        .update_in(&mut ui.cx, |w, _, _| w.debugging.connected = true);
    ui.cx
        .executor()
        .advance_clock(super::debugging::NO_CONNECTION_AFTER + Duration::from_secs(1));
    ui.cx.run_until_parked();
    assert!(
        !run_texts(&ui)
            .iter()
            .any(|line| line.starts_with("No debug connection"))
    );
    let _ = std::fs::remove_dir_all(&scratch);
}

#[gpui_kit::test]
fn a_missing_docker_is_named_in_the_run_window(cx: &mut TestAppContext) {
    let mut ui = Ui::start(
        cx,
        "run docker missing",
        "<?php\necho 1;\n",
        Settings::default(),
        true,
    );
    make_docker_project(&mut ui, std::path::Path::new("phpr-no-such-docker"));
    open_test_file(&mut ui);
    ui.keys("ctrl-shift-f10");
    wait_run(&mut ui, "the message", |ui| {
        run_texts(ui).iter().any(|line| line.contains("not found"))
    });
}

/// The folder asked about, whether a project is open and the trusted folders.
fn trust_state(ui: &Ui) -> (Option<std::path::PathBuf>, bool, usize) {
    ui.window.read_with(&ui.cx, |w, cx| {
        (
            w.trust_dialog.as_ref().map(|d| d.path().to_owned()),
            w.project_view.read(cx).project_root().is_some(),
            w.session.trusted_folders(),
        )
    })
}

#[gpui_kit::test]
fn untrusted_folders_are_asked_about_and_enter_does_not_grant_trust(cx: &mut TestAppContext) {
    let mut ui = Ui::start(cx, "untrusted safe", "<?php\n", Settings::default(), true);
    let (asked, open, _) = trust_state(&ui);
    assert!(asked.is_some());
    assert!(!open);
    // The dialog is modal: no shortcut gets through.
    ui.keys("alt-f12");
    assert_eq!(terminal_tabs(&ui).0.len(), 0);
    // The focus starts on safe mode.
    ui.keys("enter");
    assert_eq!(trust_state(&ui), (None, true, 0));
}

#[gpui_kit::test]
fn untrusted_folders_can_be_trusted(cx: &mut TestAppContext) {
    let mut ui = Ui::start(cx, "untrusted trust", "<?php\n", Settings::default(), true);
    let folder = trust_state(&ui).0.unwrap();
    ui.keys("tab enter");
    assert_eq!(trust_state(&ui), (None, true, 1));
    let trusted = ui
        .window
        .read_with(&ui.cx, |w, _| w.session.is_trusted(&folder));
    assert!(trusted);
}

#[gpui_kit::test]
fn untrusted_folders_need_not_be_opened(cx: &mut TestAppContext) {
    let mut ui = Ui::start(cx, "untrusted no", "<?php\n", Settings::default(), true);
    ui.keys("escape");
    assert_eq!(trust_state(&ui), (None, false, 0));
}

fn git(dir: &std::path::Path, args: &[&str]) {
    let output = std::process::Command::new("git")
        // The messages of git are not what the tests read, whatever the locale of the machine.
        .env("LC_ALL", "C")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
        .args(["-c", "commit.gpgsign=false"])
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "git {args:?}: {output:?}");
    if args.first() == Some(&"init") {
        // Git for Windows converts line endings by default (`core.autocrlf=true`, also on the
        // hosted runners); the tests compare exact file contents, so the repositories do not.
        git(dir, &["config", "core.autocrlf", "false"]);
    }
}

/// Merges `branch` into the checked out branch and leaves the merge stopped with a conflict. It
/// asks the repository, not the text of git (which is translated), whether the merge stopped.
fn merge_into_a_conflict(dir: &std::path::Path, branch: &str) {
    let output = std::process::Command::new("git")
        .env("LC_ALL", "C")
        .arg("-C")
        .arg(dir)
        .args(["merge", branch])
        .output()
        .unwrap();
    assert!(
        !output.status.success() && dir.join(".git").join("MERGE_HEAD").is_file(),
        "git merge {branch} did not stop with a conflict: {output:?}"
    );
}

#[gpui_kit::test]
fn the_git_status_and_branch_follow_the_repository(cx: &mut TestAppContext) {
    let mut ui = Ui::start(
        cx,
        "git status",
        "<?php
",
        Settings::default(),
        true,
    );
    let dir = ui.dir.clone();
    git(&dir, &["init", "-q", "-b", "main"]);
    // The repository appears after the project was opened, and later changes show up too.
    let state = |ui: &Ui| {
        ui.window.read_with(&ui.cx, |w, cx| {
            let root = w.project_view.read(cx).project_root();
            let file = root.map(|root| root.join("test.php"));
            let status = file.and_then(|file| w.git.files.get(&file).copied());
            (w.git.branch.clone(), status)
        })
    };
    let wait_for = |ui: &mut Ui, branch: &str, status: Option<FileStatus>| {
        let expected = (Some(branch.to_owned()), status);
        ui.wait("the Git status and branch", |ui| {
            ui.cx.executor().advance_clock(Duration::from_secs(11));
            state(ui) == expected
        });
    };
    wait_for(&mut ui, "main", Some(FileStatus::Untracked));
    git(&dir, &["add", "test.php"]);
    wait_for(&mut ui, "main", Some(FileStatus::Added));
    git(&dir, &["commit", "-qm", "first"]);
    wait_for(&mut ui, "main", None);
    std::fs::write(
        dir.join("test.php"),
        "<?php // changed
",
    )
    .unwrap();
    wait_for(&mut ui, "main", Some(FileStatus::Modified));
    git(&dir, &["switch", "-q", "-c", "feature/x"]);
    wait_for(&mut ui, "feature/x", Some(FileStatus::Modified));
}

/// The lines of the changes the open editor marks.
fn marked(ui: &Ui) -> Vec<(usize, usize)> {
    ui.window.read_with(&ui.cx, |w, cx| {
        w.active_editor().map_or_else(Vec::new, |editor| {
            let hunks = editor.read(cx).hunks();
            hunks.iter().map(|h| (h.lines.start, h.lines.end)).collect()
        })
    })
}

#[gpui_kit::test]
fn changed_lines_are_marked_and_can_be_rolled_back(cx: &mut TestAppContext) {
    let mut ui = Ui::start(
        cx,
        "git markers",
        "one\ntwo\nthree\n",
        Settings::default(),
        true,
    );
    let dir = ui.dir.clone();
    git(&dir, &["init", "-q", "-b", "main"]);
    git(&dir, &["add", "test.php"]);
    git(&dir, &["commit", "-qm", "first"]);
    let window = ui.window.clone();
    ui.cx.update(|w, cx| {
        window.update(cx, |this, cx| this.open_file(&dir.join("test.php"), w, cx));
    });
    ui.wait("the editor of the file", |ui| {
        ui.window
            .read_with(&ui.cx, |w, _| w.active_editor().is_some())
    });
    let wait_for = |ui: &mut Ui, expected: &[(usize, usize)]| {
        ui.wait("the change markers", |ui| {
            ui.cx.executor().advance_clock(Duration::from_secs(11));
            let read = ui.window.read_with(&ui.cx, |w, cx| {
                w.active_editor()
                    .is_some_and(|e| e.read(cx).base_commit().is_some())
            });
            read && marked(ui) == expected
        });
    };
    wait_for(&mut ui, &[]);
    // A new line after the first one.
    ui.keys("end enter");
    ui.type_text("new");
    wait_for(&mut ui, &[(1, 2)]);
    ui.keys("ctrl-alt-z");
    assert_eq!(ui.text(), "one\ntwo\nthree\n");
    wait_for(&mut ui, &[]);
    // Rolling back is one step of undo.
    ui.keys("ctrl-z");
    assert_eq!(ui.text(), "one\nnew\ntwo\nthree\n");
    // After a commit nothing is marked.
    ui.keys("ctrl-s");
    wait_for(&mut ui, &[(1, 2)]);
    ui.wait("the saved file", |_| {
        std::fs::read_to_string(dir.join("test.php")).is_ok_and(|t| t.contains("new"))
    });
    git(&dir, &["commit", "-qam", "second"]);
    wait_for(&mut ui, &[]);
}

#[gpui_kit::test]
fn checked_files_are_committed_with_the_message(cx: &mut TestAppContext) {
    let mut ui = Ui::start(cx, "git commit", "<?php\n", Settings::default(), true);
    let dir = ui.dir.clone();
    git(&dir, &["init", "-q", "-b", "main"]);
    for (key, value) in [("user.name", "t"), ("user.email", "t@example.com")] {
        git(&dir, &["config", key, value]);
    }
    git(&dir, &["config", "commit.gpgsign", "false"]);
    std::fs::write(dir.join("other.txt"), "x").unwrap();
    ui.keys("ctrl-k");
    let window = ui.window.clone();
    let commit = ui.window.read_with(&ui.cx, |w, _| w.commit.clone());
    let listed =
        |ui: &Ui, expected: &[&str]| commit.read_with(&ui.cx, |view, _| view.listed() == expected);
    let wait_for = |ui: &mut Ui, expected: &'static [&'static str]| {
        ui.wait("the files listed in the Commit window", |ui| {
            ui.cx.executor().advance_clock(Duration::from_secs(11));
            listed(ui, expected)
        });
    };
    wait_for(&mut ui, &["other.txt", "test.php"]);
    let problem = |ui: &Ui| commit.read_with(&ui.cx, |v, _| v.problem().map(str::to_owned));
    // Nothing checked, no message: nothing happens.
    ui.keys("ctrl-enter");
    assert_eq!(problem(&ui).as_deref(), Some("Select files to commit"));
    commit.update(&mut ui.cx, |view, cx| view.toggle("test.php", cx));
    ui.keys("ctrl-enter");
    assert_eq!(problem(&ui).as_deref(), Some("Specify a commit message"));
    // Typed text goes into the message.
    ui.type_text("Add the test file");
    assert_eq!(
        commit.read_with(&ui.cx, |view, cx| view.message(cx)),
        "Add the test file"
    );
    ui.keys("ctrl-enter");
    wait_for(&mut ui, &["other.txt"]);
    // The Git window shows what was run.
    let commands = ui.window.read_with(&ui.cx, |w, _| {
        let lines = w.console.lines();
        lines
            .iter()
            .filter(|line| line.kind == phpr_vcs::LineKind::Command)
            .map(|line| line.text.clone())
            .collect::<Vec<_>>()
    });
    assert!(
        commands.iter().any(|c| c.contains(" commit -m ")),
        "{commands:?}"
    );
    ui.keys("alt-9");
    let visible = ui
        .window
        .read_with(&ui.cx, |w, _| w.tool_windows.is_visible("Git"));
    assert!(visible);
    let log = std::process::Command::new("git")
        .arg("-C")
        .arg(&dir)
        .args(["log", "--format=%s", "--name-only"])
        .output()
        .unwrap();
    let log = String::from_utf8_lossy(&log.stdout).replace('\r', "");
    assert_eq!(log, "Add the test file\n\ntest.php\n");
    ui.wait("the message to be cleared after the commit", |ui| {
        commit.read_with(&ui.cx, |v, cx| v.message(cx).is_empty())
    });
    drop(window);
}

#[gpui_kit::test]
fn amend_commit_and_push_only_after_confirming(cx: &mut TestAppContext) {
    let mut ui = Ui::start(cx, "git push", "<?php\n", Settings::default(), true);
    let dir = ui.dir.clone();
    let server = dir.with_extension("server");
    std::fs::create_dir_all(&server).unwrap();
    git(&server, &["init", "-q", "--bare", "-b", "main"]);
    git(&dir, &["init", "-q", "-b", "main"]);
    for (key, value) in [("user.name", "t"), ("user.email", "t@example.com")] {
        git(&dir, &["config", key, value]);
    }
    git(&dir, &["config", "commit.gpgsign", "false"]);
    git(
        &dir,
        &["remote", "add", "origin", &server.to_string_lossy()],
    );
    git(&dir, &["add", "test.php"]);
    git(&dir, &["commit", "-qm", "first"]);
    let pushed = || {
        let log = std::process::Command::new("git")
            .arg("-C")
            .arg(&server)
            .args(["log", "--format=%s", "main"])
            .output()
            .unwrap();
        String::from_utf8_lossy(&log.stdout).trim().to_owned()
    };
    ui.keys("ctrl-k");
    let window = ui.window.clone();
    let commit = ui.window.read_with(&ui.cx, |w, _| w.commit.clone());
    ui.wait("the repository", |ui| {
        ui.cx.executor().advance_clock(Duration::from_secs(11));
        ui.window.read_with(&ui.cx, |w, _| w.repository.is_some())
    });
    // Amend takes the last message.
    ui.cx.update(|w, cx| {
        commit.update(cx, |view, cx| view.toggle_amend(w, cx));
    });
    ui.wait("the last commit message for Amend", |ui| {
        commit.read_with(&ui.cx, |v, cx| v.message(cx) == "first")
    });
    ui.cx.update(|_, cx| {
        commit.update(cx, |view, cx| view.commit(true, cx));
    });
    // The amended commit opens the push window; nothing is sent yet.
    let subjects = |ui: &Ui| {
        ui.window.read_with(&ui.cx, |w, _| {
            let dialog = w.push_dialog.as_ref()?;
            let subjects = dialog.subjects()?;
            Some(subjects.iter().map(|&s| s.to_owned()).collect::<Vec<_>>())
        })
    };
    ui.wait("the commits of the Push dialog", |ui| {
        subjects(ui).is_some()
    });
    assert_eq!(subjects(&ui), Some(vec!["first".to_owned()]));
    assert_eq!(pushed(), "");
    // Escape closes without pushing, Ctrl+Shift+K opens again, Enter pushes.
    ui.keys("escape");
    assert_eq!(subjects(&ui), None);
    assert_eq!(pushed(), "");
    ui.keys("ctrl-shift-k");
    ui.wait("the commits of the reopened Push dialog", |ui| {
        subjects(ui).is_some()
    });
    ui.keys("enter");
    ui.wait("the Push dialog to close", |ui| {
        ui.window.read_with(&ui.cx, |w, _| w.push_dialog.is_none())
    });
    assert_eq!(pushed(), "first");
    drop(window);
    std::fs::remove_dir_all(server).ok();
}

#[gpui_kit::test]
fn changed_files_can_be_compared_with_the_last_commit(cx: &mut TestAppContext) {
    let mut ui = Ui::start(
        cx,
        "git diff",
        "one\ntwo\nthree\n",
        Settings::default(),
        true,
    );
    let dir = ui.dir.clone();
    git(&dir, &["init", "-q", "-b", "main"]);
    git(&dir, &["add", "test.php"]);
    git(&dir, &["commit", "-qm", "first"]);
    std::fs::write(dir.join("test.php"), "ONE\ntwo\nthree\nfour\n").unwrap();
    std::fs::write(dir.join("new.txt"), "x\n").unwrap();
    ui.keys("ctrl-k");
    let window = ui.window.clone();
    let commit = ui.window.read_with(&ui.cx, |w, _| w.commit.clone());
    ui.wait("the files listed in the Commit window", |ui| {
        ui.cx.executor().advance_clock(Duration::from_secs(11));
        commit.read_with(&ui.cx, |view, _| view.listed() == ["new.txt", "test.php"])
    });
    ui.cx.update(|w, cx| {
        window.update(cx, |this, cx| this.show_diff("test.php", w, cx));
    });
    let state = |ui: &Ui| {
        ui.window.read_with(&ui.cx, |w, cx| {
            w.diff.as_ref().map(|diff| {
                let diff = diff.read(cx);
                (
                    diff.name().to_owned(),
                    diff.differences(),
                    diff.difference(),
                )
            })
        })
    };
    let is = |name: &str, count, at| Some((name.to_owned(), count, at));
    ui.wait("the diff of test.php", |ui| {
        state(ui) == is("test.php", 2, 0)
    });
    ui.keys("f7");
    assert_eq!(state(&ui), is("test.php", 2, 1));
    ui.keys("shift-f7");
    assert_eq!(state(&ui), is("test.php", 2, 0));
    // The new file is the next one.
    ui.keys("alt-shift-right");
    ui.wait("the diff of new.txt", |ui| state(ui) == is("new.txt", 1, 0));
    ui.keys("escape");
    assert_eq!(state(&ui), None);
    // Selecting a row does not check it.
    commit.update(&mut ui.cx, |view, cx| view.select("test.php", cx));
    assert!(!commit.read_with(&ui.cx, |view, _| view.is_checked("test.php")));
}

#[gpui_kit::test]
fn the_bottom_tool_window_spans_the_width_and_can_be_nearly_as_high(cx: &mut TestAppContext) {
    let mut ui = Ui::start(cx, "panel size", "<?php\n", Settings::default(), true);
    ui.keys("alt-f12");
    let panel = |ui: &mut Ui, id: &'static str| ui.cx.debug_bounds(id).unwrap();
    let bottom = panel(&mut ui, "panel-Terminal");
    let left = panel(&mut ui, "panel-Project");
    // Below the Project window, from stripe to stripe; the window is 1000 px wide.
    assert_eq!(
        (bottom.left(), bottom.right()),
        (px(40.0), px(960.0)),
        "{bottom:?}"
    );
    assert!(left.bottom() <= bottom.top(), "{left:?} {bottom:?}");
    // Dragging the upper edge far up leaves only a strip of the editor.
    let window = ui.window.clone();
    ui.cx.update(|w, cx| {
        window.update(cx, |this, cx| {
            this.resize_tool_window("Terminal", 5_000.0, w);
            cx.notify();
        });
    });
    ui.cx.run_until_parked();
    let bottom = panel(&mut ui, "panel-Terminal");
    // The window is 700 px high.
    assert!(bottom.size.height > px(480.0), "{bottom:?}");
    assert!(bottom.top() > px(40.0), "{bottom:?}");
}

#[gpui_kit::test]
fn the_project_menu_opens_by_keyboard_and_searches_the_folder(cx: &mut TestAppContext) {
    let mut ui = Ui::start(cx, "project menu", "<?php\n", Settings::default(), true);
    std::fs::create_dir_all(ui.dir.join("src")).unwrap();
    let state = |ui: &Ui| {
        ui.window.read_with(&ui.cx, |w, _| {
            (w.context_menu.is_some(), w.find_dialog.is_some())
        })
    };
    // Focus the Project view, as clicking into it does.
    let window = ui.window.clone();
    ui.cx.update(|w, cx| {
        window.update(cx, |this, cx| {
            this.change_tool_windows(w, cx, |tools| tools.activate("Project"));
        });
    });
    ui.cx.run_until_parked();
    ui.keys("shift-f10");
    assert_eq!(state(&ui), (true, false));
    // Escape closes it again.
    ui.keys("escape");
    assert_eq!(state(&ui), (false, false));
    // `Find in Files` follows `New`, `Cut`, `Copy` and `Copy Path/Reference...` (`Paste` is greyed
    // out without files on the clipboard, and the arrow keys skip it).
    let folder = ui.dir.join("src");
    ui.cx.update(|_, cx| {
        window.update(cx, |this, cx| {
            this.open_project_menu(folder.clone(), Point::default(), cx);
        });
    });
    ui.keys("down down down down down enter");
    assert_eq!(state(&ui), (false, true));
    let mask = ui.window.read_with(&ui.cx, |w, cx| {
        w.find_dialog.as_ref().map(|d| d.read(cx).file_mask())
    });
    assert_eq!(mask.as_deref(), Some("src/**"));
    // A click at the left end of the file mask puts the caret in front of the text.
    let field = ui
        .cx
        .debug_bounds("find-field-2")
        .expect("the file mask field");
    ui.cx.simulate_click(
        point(field.left() + px(9.0), field.center().y),
        Modifiers::default(),
    );
    ui.cx.run_until_parked();
    ui.type_text("X");
    let mask = ui.window.read_with(&ui.cx, |w, cx| {
        w.find_dialog.as_ref().map(|d| d.read(cx).file_mask())
    });
    assert_eq!(mask.as_deref(), Some("Xsrc/**"));
}

#[gpui_kit::test]
fn new_creates_a_class_and_a_folder_and_refuses_existing_names(cx: &mut TestAppContext) {
    let mut ui = Ui::start(cx, "new element", "<?php\n", Settings::default(), true);
    std::fs::write(
        ui.dir.join("composer.json"),
        r#"{"autoload": {"psr-4": {"App\\": ""}}}"#,
    )
    .unwrap();
    let window = ui.window.clone();
    ui.cx.update(|w, cx| {
        window.update(cx, |this, cx| {
            this.change_tool_windows(w, cx, |tools| tools.activate("Project"));
        });
    });
    ui.cx.run_until_parked();
    // `Alt+Insert`, search for the class, name it.
    ui.keys("alt-insert c->c l->l a->a s->s s->s enter");
    ui.keys("U->U s->s e->e r->r enter");
    let class = ui.dir.join("User.php");
    ui.wait("the new class file", |_| class.is_file());
    assert_eq!(
        std::fs::read_to_string(&class).unwrap(),
        "<?php\n\nnamespace App;\n\nclass User\n{\n\n}\n"
    );
    ui.wait("the editor of the new class", |ui| {
        ui.window.read_with(&ui.cx, |w, cx| {
            w.active_editor()
                .is_some_and(|e| e.read(cx).path().is_some_and(|p| p.ends_with("User.php")))
        })
    });
    // An existing name is refused and the popup stays.
    let dir = ui.dir.clone();
    ui.cx.update(|w, cx| {
        window.update(cx, |this, cx| {
            this.choose_template(dir.clone(), phpr_project::Template::File, w, cx);
        });
    });
    ui.keys("t->t e->e s->s t->t .->. p->p h->h p->p enter");
    let problem = ui.window.read_with(&ui.cx, |w, _| {
        w.new_element
            .as_ref()
            .and_then(|p| p.problem().map(str::to_owned))
    });
    assert_eq!(problem.as_deref(), Some("'test.php' already exists"));
    assert_eq!(
        std::fs::read_to_string(dir.join("test.php")).unwrap(),
        "<?php\n"
    );
    ui.keys("escape");
    assert!(ui.window.read_with(&ui.cx, |w, _| w.new_element.is_none()));
}

/// Needs a recycle bin or runs the permanent path; the folder is temporary.
#[gpui_kit::test]
fn delete_asks_first_and_does_not_bring_files_back(cx: &mut TestAppContext) {
    let mut ui = Ui::start(cx, "delete", "<?php\n", Settings::default(), true);
    let dir = ui.dir.clone();
    let file = dir.join("gone.txt");
    std::fs::write(&file, "x").unwrap();
    let window = ui.window.clone();
    ui.cx.update(|w, cx| {
        window.update(cx, |this, cx| this.open_file(&file, w, cx));
    });
    ui.wait("the editor of the file", |ui| {
        ui.window
            .read_with(&ui.cx, |w, _| w.active_editor().is_some())
    });
    ui.type_text("unsaved");
    let ask = |ui: &mut Ui, path: &std::path::Path| {
        let (window, path) = (ui.window.clone(), path.to_owned());
        ui.cx.update(|w, cx| {
            window.update(cx, |this, cx| this.ask_delete(path, w, cx));
        });
        ui.cx.run_until_parked();
    };
    let open = |ui: &Ui| {
        ui.window
            .read_with(&ui.cx, |w, _| w.delete_dialog.is_some())
    };
    // Escape keeps everything.
    ask(&mut ui, &file);
    ui.keys("escape");
    assert!(!open(&ui) && file.is_file());
    // The project folder itself is refused.
    ask(&mut ui, &dir);
    assert!(!open(&ui));

    if std::env::var("PHPR_TEST_RECYCLE_BIN").is_err() {
        return;
    }
    ask(&mut ui, &file);
    let focused = ui.window.read_with(&ui.cx, |w, _| {
        w.delete_dialog.as_ref().map(|d| d.delete_focused())
    });
    assert_eq!(focused, Some(cfg!(windows)));
    ui.keys("enter");
    ui.wait("the tab of the deleted file to close", |ui| !open(ui));
    assert!(!file.exists());
    let tabs = ui.window.read_with(&ui.cx, |w, cx| {
        w.tabs
            .iter()
            .filter(|e| e.read(cx).path() == Some(file.as_path()))
            .count()
    });
    assert_eq!(tabs, 0);
    // Saving everything does not create it again.
    ui.keys("ctrl-s");
    assert!(!file.exists());
}

#[gpui_kit::test]
fn history_and_annotations_follow_the_commits_and_the_edits(cx: &mut TestAppContext) {
    let mut ui = Ui::start(
        cx,
        "git history",
        "one
two
three
",
        Settings::default(),
        true,
    );
    let dir = ui.dir.clone();
    git(&dir, &["init", "-q", "-b", "main"]);
    git(&dir, &["add", "test.php"]);
    git(&dir, &["commit", "-qm", "First version"]);
    std::fs::write(
        dir.join("test.php"),
        "one
TWO
three
",
    )
    .unwrap();
    git(
        &dir,
        &["-c", "user.name=Bob", "commit", "-qam", "Change two"],
    );
    let window = ui.window.clone();
    let file = dir.join("test.php");
    ui.cx.update(|w, cx| {
        window.update(cx, |this, cx| this.open_file(&file, w, cx));
    });
    ui.wait("the repository", |ui| {
        ui.cx.executor().advance_clock(Duration::from_secs(11));
        ui.window.read_with(&ui.cx, |w, _| w.repository.is_some())
    });

    // The history shows both commits and the change of the first one.
    ui.cx.update(|w, cx| {
        window.update(cx, |this, cx| this.show_file_history(&file, w, cx));
    });
    let history = |ui: &Ui| {
        ui.window.read_with(&ui.cx, |w, cx| {
            let tab = w.git_tabs.histories.first()?;
            let view = tab.view.read(cx);
            Some((view.subjects()?, view.has_diff()))
        })
    };
    ui.wait("the file history with its diff", |ui| {
        history(ui).is_some_and(|(_, diff)| diff)
    });
    assert_eq!(
        history(&ui).unwrap().0,
        ["Change two".to_owned(), "First version".to_owned()]
    );
    assert_eq!(ui.window.read_with(&ui.cx, |w, _| w.git_tabs.count()), 1);
    // Asking again does not open a second tab.
    ui.cx.update(|w, cx| {
        window.update(cx, |this, cx| this.show_file_history(&file, w, cx));
    });
    assert_eq!(ui.window.read_with(&ui.cx, |w, _| w.git_tabs.count()), 1);

    // Annotate: who wrote line 2 (index 1), and the lines follow an edit.
    ui.cx.update(|w, cx| {
        window.update(cx, |this, cx| {
            this.change_tool_windows(w, cx, crate::tool_window::ToolWindows::deactivate);
        });
    });
    ui.keys("ctrl-home");
    ui.cx.update(|_, cx| {
        window.update(cx, |this, cx| this.toggle_annotation(cx));
    });
    let blame = |ui: &Ui, line: usize| {
        ui.window.read_with(&ui.cx, |w, cx| {
            w.active_editor()
                .and_then(|e| e.read(cx).blame_of(line))
                .map(|b| b.author)
        })
    };
    ui.wait("the annotation of line 2", |ui| blame(ui, 1).is_some());
    assert_eq!(blame(&ui, 1).as_deref(), Some("Bob"));
    // A line typed at the top is not blamed, the old ones move down.
    ui.type_text(
        "new line
",
    );
    ui.wait("the annotations to follow the typed line", |ui| {
        blame(ui, 0).is_none() && blame(ui, 2).as_deref() == Some("Bob")
    });
    // Annotating again hides the column.
    ui.cx.update(|_, cx| {
        window.update(cx, |this, cx| this.toggle_annotation(cx));
    });
    assert_eq!(blame(&ui, 2), None);
}

#[gpui_kit::test]
fn branches_are_listed_created_and_switched_from_the_popup(cx: &mut TestAppContext) {
    let mut ui = Ui::start(
        cx,
        "branch menu",
        "<?php
",
        Settings::default(),
        true,
    );
    let dir = ui.dir.clone();
    git(&dir, &["init", "-q", "-b", "main"]);
    git(&dir, &["add", "test.php"]);
    git(&dir, &["commit", "-qm", "first"]);
    let window = ui.window.clone();
    ui.wait("the repository", |ui| {
        ui.cx.executor().advance_clock(Duration::from_secs(11));
        ui.window.read_with(&ui.cx, |w, _| w.repository.is_some())
    });
    let open = |ui: &mut Ui| {
        ui.cx.update(|w, cx| {
            window.update(cx, |this, cx| this.open_branch_menu(w, cx));
        });
    };
    let names = |ui: &Ui| {
        ui.window.read_with(&ui.cx, |w, _| {
            w.branch_menu.as_ref().and_then(|m| m.local_names())
        })
    };
    let current = || {
        let out = std::process::Command::new("git")
            .arg("-C")
            .arg(&dir)
            .args(["branch", "--show-current"])
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    };
    open(&mut ui);
    ui.wait("the local branches", |ui| {
        names(ui) == Some(vec!["main".to_owned()])
    });
    // `New Branch...` follows the three actions: type a name.
    ui.keys("down down down enter");
    ui.keys("f->f e->e a->a t->t enter");
    ui.wait("the branch popup to close after New Branch", |ui| {
        ui.window.read_with(&ui.cx, |w, _| w.branch_menu.is_none())
    });
    assert_eq!(current(), "feat");
    // An invalid name stays in the popup and says why.
    open(&mut ui);
    ui.wait("the local branches", |ui| names(ui).is_some());
    ui.keys("down down down enter");
    ui.keys("x->x .->. .->. y->y enter");
    ui.wait("the problem of the invalid branch name", |ui| {
        ui.window.read_with(&ui.cx, |w, _| {
            w.branch_menu
                .as_ref()
                .and_then(|m| m.problem())
                .is_some_and(|p| p.contains("'x..y' is not a valid branch name"))
        })
    });
    assert_eq!(current(), "feat");
    ui.keys("escape escape");
    // Filter the list for `main`: it is selected, `Enter` shows its actions, `Enter` checks it out.
    open(&mut ui);
    ui.wait("the local branches", |ui| names(ui).is_some());
    ui.keys("m->m a->a i->i n->n enter enter");
    ui.wait("the branch popup to close after the checkout", |ui| {
        ui.window.read_with(&ui.cx, |w, _| w.branch_menu.is_none())
    });
    assert_eq!(current(), "main");
}

#[gpui_kit::test]
fn the_branch_popup_lists_recent_branches_favorites_and_the_actions(cx: &mut TestAppContext) {
    let mut ui = Ui::start(
        cx,
        "branch groups",
        "<?php
",
        Settings::default(),
        true,
    );
    let dir = ui.dir.clone();
    git(&dir, &["init", "-q", "-b", "main"]);
    git(&dir, &["add", "test.php"]);
    git(&dir, &["commit", "-qm", "first"]);
    git(&dir, &["switch", "-qc", "topic"]);
    git(&dir, &["switch", "-qc", "zeta"]);
    git(&dir, &["switch", "-q", "main"]);
    let window = ui.window.clone();
    ui.wait("the repository", |ui| {
        ui.cx.executor().advance_clock(Duration::from_secs(11));
        ui.window.read_with(&ui.cx, |w, _| w.repository.is_some())
    });
    ui.cx.update(|w, cx| {
        window.update(cx, |this, cx| this.open_branch_menu(w, cx));
    });
    ui.wait("the branches", |ui| {
        ui.window.read_with(&ui.cx, |w, _| {
            w.branch_menu
                .as_ref()
                .is_some_and(|m| m.local_names().is_some())
        })
    });
    let rows = |ui: &Ui| {
        ui.window
            .read_with(&ui.cx, |w, _| w.branch_menu.as_ref().map(|m| m.rows()))
            .unwrap_or_default()
    };
    // Newest checkout first, the current branch not among them.
    let listed = rows(&ui);
    let recent: Vec<_> = listed.iter().filter(|r| r.starts_with("Recent")).collect();
    assert_eq!(recent, [r#"Recent("zeta")"#, r#"Recent("topic")"#]);
    assert_eq!(listed[3], "New");
    // A favorite comes first among the local branches and is kept with the project.
    ui.cx.update(|_, cx| {
        window.update(cx, |this, cx| this.toggle_favorite("zeta", cx));
    });
    let locals: Vec<_> = rows(&ui)
        .into_iter()
        .filter(|r| r.starts_with("Local"))
        .collect();
    assert_eq!(locals[0], r#"Local("zeta")"#);
    let saved = ui.window.read_with(&ui.cx, |w, cx| {
        let key = w.project_view.read(cx).project_root().unwrap();
        w.session.favorite_branches(&key.to_string_lossy())
    });
    assert_eq!(saved, ["zeta"]);
    // `Commit...` closes the popup and shows the Commit tool window.
    ui.keys("down enter");
    ui.wait("the Commit tool window", |ui| {
        ui.window.read_with(&ui.cx, |w, _| {
            w.branch_menu.is_none() && w.tool_windows.is_visible("Commit")
        })
    });
}

#[gpui_kit::test]
fn pull_asks_for_the_mode_and_reports_what_git_says(cx: &mut TestAppContext) {
    let mut ui = Ui::start(cx, "pull dialog", "<?php\n", Settings::default(), true);
    let dir = ui.dir.clone();
    git(&dir, &["init", "-q", "-b", "main"]);
    git(&dir, &["add", "test.php"]);
    git(&dir, &["commit", "-qm", "first"]);
    let window = ui.window.clone();
    ui.wait("the repository", |ui| {
        ui.cx.executor().advance_clock(Duration::from_secs(11));
        ui.window.read_with(&ui.cx, |w, _| w.repository.is_some())
    });
    ui.cx.update(|w, cx| {
        window.update(cx, |this, cx| this.open_pull_dialog(w, cx));
    });
    let mode = |ui: &Ui| {
        ui.window
            .read_with(&ui.cx, |w, _| w.pull_dialog.as_ref().map(|d| d.mode()))
    };
    assert_eq!(mode(&ui), Some(phpr_vcs::PullMode::Merge));
    ui.keys("down");
    assert_eq!(mode(&ui), Some(phpr_vcs::PullMode::Rebase));
    // The repository has no remote: git's message stays in the dialog.
    ui.keys("enter");
    ui.wait("git's message in the Pull dialog", |ui| {
        ui.window.read_with(&ui.cx, |w, _| {
            w.pull_dialog
                .as_ref()
                .and_then(|d| d.problem())
                .is_some_and(|p| !p.is_empty())
        })
    });
    ui.keys("escape");
    assert_eq!(mode(&ui), None);
}

#[gpui_kit::test]
fn the_history_button_lists_recent_messages_and_inserts_one(cx: &mut TestAppContext) {
    let mut ui = Ui::start(cx, "message history", "<?php\n", Settings::default(), true);
    let dir = ui.dir.clone();
    git(&dir, &["init", "-q", "-b", "main"]);
    git(&dir, &["add", "test.php"]);
    git(&dir, &["commit", "-qm", "Add the cart"]);
    git(
        &dir,
        &["commit", "-q", "--allow-empty", "-m", "Fix the total"],
    );
    ui.keys("ctrl-k");
    let commit = ui.window.read_with(&ui.cx, |w, _| w.commit.clone());
    ui.wait("the repository", |ui| {
        ui.cx.executor().advance_clock(Duration::from_secs(11));
        ui.window.read_with(&ui.cx, |w, _| w.repository.is_some())
    });
    ui.cx
        .update(|w, cx| commit.update(cx, |view, cx| view.toggle_recent(w, cx)));
    ui.wait("the recent commit messages", |ui| {
        commit.read_with(&ui.cx, |v, _| v.recent_shown().len() == 2)
    });
    assert_eq!(
        commit.read_with(&ui.cx, |v, _| v.recent_shown()),
        ["Fix the total", "Add the cart"]
    );
    // Typing filters, Enter inserts the selected message and closes the list.
    ui.keys("c->c a->a r->r t->t");
    assert_eq!(
        commit.read_with(&ui.cx, |v, _| v.recent_shown()),
        ["Add the cart"]
    );
    ui.keys("enter");
    ui.wait("the inserted commit message", |ui| {
        commit.read_with(&ui.cx, |v, cx| v.message(cx) == "Add the cart")
    });
    assert!(commit.read_with(&ui.cx, |v, _| v.recent_shown().is_empty()));
}

#[gpui_kit::test]
fn a_merge_with_conflicts_stops_and_is_aborted_from_the_popup(cx: &mut TestAppContext) {
    let mut ui = Ui::start(cx, "merge popup", "base\n", Settings::default(), true);
    let dir = ui.dir.clone();
    let file = dir.join("test.php");
    git(&dir, &["init", "-q", "-b", "main"]);
    for (key, value) in [("user.name", "t"), ("user.email", "t@example.com")] {
        git(&dir, &["config", key, value]);
    }
    git(&dir, &["add", "test.php"]);
    git(&dir, &["commit", "-qm", "base"]);
    git(&dir, &["switch", "-qc", "topic"]);
    std::fs::write(&file, "topic\n").unwrap();
    git(&dir, &["commit", "-qam", "topic"]);
    git(&dir, &["switch", "-q", "main"]);
    std::fs::write(&file, "main\n").unwrap();
    git(&dir, &["commit", "-qam", "main"]);
    let window = ui.window.clone();
    ui.wait("the repository", |ui| {
        ui.cx.executor().advance_clock(Duration::from_secs(11));
        ui.window.read_with(&ui.cx, |w, _| w.repository.is_some())
    });
    ui.cx.update(|w, cx| {
        window.update(cx, |this, cx| this.open_branch_menu(w, cx));
    });
    ui.wait("the local branches", |ui| {
        ui.window.read_with(&ui.cx, |w, _| {
            w.branch_menu
                .as_ref()
                .and_then(|m| m.local_names())
                .is_some()
        })
    });
    // Filter for `topic`, open its actions and choose `Merge 'topic' into 'main'`.
    ui.keys("t->t o->o p->p i->i c->c enter down down down enter");
    ui.wait("the conflict reported by the merge", |ui| {
        ui.window.read_with(&ui.cx, |w, _| {
            w.branch_menu
                .as_ref()
                .and_then(|m| m.problem())
                .is_some_and(|p| p.contains("Stopped with conflicts in 1 file"))
        })
    });
    // The popup now offers to continue or abort; abort restores the file.
    ui.keys("escape down enter");
    ui.wait("the branch popup to close after the abort", |ui| {
        ui.window.read_with(&ui.cx, |w, _| w.branch_menu.is_none())
    });
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "main\n");
}

#[gpui_kit::test]
fn a_conflict_is_resolved_in_the_merge_tab_and_the_merge_committed(cx: &mut TestAppContext) {
    let mut ui = Ui::start(cx, "merge tab", "base\n", Settings::default(), true);
    let dir = ui.dir.clone();
    let file = dir.join("test.php");
    git(&dir, &["init", "-q", "-b", "main"]);
    for (key, value) in [("user.name", "t"), ("user.email", "t@example.com")] {
        git(&dir, &["config", key, value]);
    }
    git(&dir, &["add", "test.php"]);
    git(&dir, &["commit", "-qm", "base"]);
    git(&dir, &["switch", "-qc", "topic"]);
    std::fs::write(&file, "topic\n").unwrap();
    git(&dir, &["commit", "-qam", "topic"]);
    git(&dir, &["switch", "-q", "main"]);
    std::fs::write(&file, "main\n").unwrap();
    git(&dir, &["commit", "-qam", "main"]);
    // Leaves the merge stopped with a conflict.
    merge_into_a_conflict(&dir, "topic");
    let window = ui.window.clone();
    ui.wait("the repository", |ui| {
        ui.cx.executor().advance_clock(Duration::from_secs(11));
        ui.window.read_with(&ui.cx, |w, _| w.repository.is_some())
    });
    ui.cx.update(|w, cx| {
        window.update(cx, |this, cx| this.show_merge("test.php", w, cx));
    });
    let merge = |ui: &Ui| {
        ui.window.read_with(&ui.cx, |w, _| {
            w.merge_dialog.as_ref().map(|dialog| dialog.view.clone())
        })
    };
    ui.wait("the merge tab with one open conflict", |ui| {
        merge(ui).is_some_and(|view| view.read_with(&ui.cx, |v, _| v.progress() == (0, 1)))
    });
    let view = merge(&ui).unwrap();
    // The base of the conflict is found from the stages of the index.
    assert_eq!(
        view.read_with(&ui.cx, |v, _| v.base_of(0)).as_deref(),
        Some(
            "base
"
        )
    );
    // Applying needs a choice for every conflict.
    ui.cx.update(|_, cx| view.update(cx, |v, cx| v.apply(cx)));
    assert_eq!(
        std::fs::read_to_string(&file).unwrap().lines().next(),
        Some("<<<<<<< HEAD")
    );
    ui.cx.update(|_, cx| {
        view.update(cx, |v, cx| v.take_all(phpr_vcs::Choice::Both, cx));
        view.update(cx, |v, cx| v.apply(cx));
    });
    ui.wait("the merge tab to close after applying", |ui| {
        merge(ui).is_none()
    });
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "main\ntopic\n");
    // The status is read right after the resolution, without the polling timer advancing.
    let commit = ui.window.read_with(&ui.cx, |w, _| w.commit.clone());
    ui.wait("the resolved file in the Commit window", |ui| {
        commit.read_with(&ui.cx, |v, _| v.committable_count() == 1)
    });
    ui.cx.update(|w, cx| {
        commit.update(cx, |v, cx| {
            v.set_message("Merge topic", w, cx);
            v.check_all(cx);
            v.commit(false, cx);
        });
    });
    assert_eq!(
        commit.read_with(&ui.cx, |v, _| v.problem().map(str::to_owned)),
        None
    );
    let merged = || {
        let out = std::process::Command::new("git")
            .arg("-C")
            .arg(&dir)
            .args(["log", "-1", "--format=%P"])
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout)
            .split_whitespace()
            .count()
    };
    ui.wait("the merge commit", |_| merged() == 2);
}

/// A repository with a merge that stops in two conflicts of `test.php`, far enough apart to stay
/// two; the dialog is opened. `ours` and `theirs` replace the lines `two` and `six`.
fn open_merge_with_two_conflicts(ui: &mut Ui) -> Entity<crate::merge_view::MergeView> {
    let dir = ui.dir.clone();
    let file = dir.join("test.php");
    let numbered = |a: &str, b: &str| {
        let mut text = format!(
            "one
{a}
"
        );
        for n in 3..15 {
            text.push_str(&format!(
                "line{n}
"
            ));
        }
        text.push_str(&format!(
            "{b}
end
"
        ));
        text
    };
    std::fs::write(&file, numbered("two", "six")).unwrap();
    git(&dir, &["init", "-q", "-b", "main"]);
    for (key, value) in [("user.name", "t"), ("user.email", "t@example.com")] {
        git(&dir, &["config", key, value]);
    }
    git(&dir, &["add", "test.php"]);
    git(&dir, &["commit", "-qm", "base"]);
    git(&dir, &["switch", "-qc", "topic"]);
    std::fs::write(&file, numbered("topic two", "topic six")).unwrap();
    git(&dir, &["commit", "-qam", "topic"]);
    git(&dir, &["switch", "-q", "main"]);
    std::fs::write(&file, numbered("main two", "main six")).unwrap();
    git(&dir, &["commit", "-qam", "main"]);
    merge_into_a_conflict(&dir, "topic");
    let window = ui.window.clone();
    ui.wait("the repository", |ui| {
        ui.cx.executor().advance_clock(Duration::from_secs(11));
        ui.window.read_with(&ui.cx, |w, _| w.repository.is_some())
    });
    ui.cx.update(|w, cx| {
        window.update(cx, |this, cx| this.show_merge("test.php", w, cx));
    });
    let merge = |ui: &Ui| {
        ui.window.read_with(&ui.cx, |w, _| {
            w.merge_dialog.as_ref().map(|dialog| dialog.view.clone())
        })
    };
    ui.wait("the merge dialog with two open conflicts", |ui| {
        merge(ui).is_some_and(|view| view.read_with(&ui.cx, |v, _| v.progress() == (0, 2)))
    });
    merge(ui).unwrap()
}

#[gpui_kit::test]
fn the_result_of_the_merge_dialog_is_edited_and_the_sides_apply_where_the_text_is_now(
    cx: &mut TestAppContext,
) {
    let mut ui = Ui::start(
        cx,
        "merge edit",
        "base
",
        Settings::default(),
        true,
    );
    let view = open_merge_with_two_conflicts(&mut ui);
    let text = |ui: &Ui| view.read_with(&ui.cx, |v, cx| v.result_text(cx)).unwrap();
    let spans = |ui: &Ui| view.read_with(&ui.cx, |v, _| v.result_spans());
    // The editor of the result is laid out in the dialog.
    let editor = view.read_with(&ui.cx, |v, _| v.editor().cloned()).unwrap();
    ui.wait("the result editor to be laid out", |ui| {
        editor.read_with(&ui.cx, |e, _| e.viewport_height() > 100.0)
    });
    // The result starts with the base of each conflict, and the conflicts are marked.
    assert!(
        text(&ui).starts_with(
            "one
two
line3
"
        ),
        "{}",
        text(&ui)
    );
    assert_eq!(spans(&ui), [1..2, 14..15]);
    // Typing in the result changes it; the conflicts move down with the new line.
    ui.type_text("head");
    ui.keys("enter");
    assert!(
        text(&ui).starts_with(
            "head
one
two
"
        ),
        "{}",
        text(&ui)
    );
    assert_eq!(spans(&ui), [2..3, 15..16]);
    // A side is applied at the new place of its conflict.
    ui.cx
        .update(|_, cx| view.update(cx, |v, cx| v.press(1, false, cx)));
    assert!(
        text(&ui).contains(
            "
topic six
"
        ),
        "{}",
        text(&ui)
    );
    assert_eq!(view.read_with(&ui.cx, |v, _| v.progress()), (1, 2));
    // Undo takes it back, with the typing before it still there.
    ui.keys("ctrl-z");
    assert!(
        text(&ui).contains(
            "
six
"
        ),
        "{}",
        text(&ui)
    );
    assert!(
        text(&ui).starts_with(
            "head
"
        ),
        "{}",
        text(&ui)
    );
    assert_eq!(view.read_with(&ui.cx, |v, _| v.progress()), (0, 2));
    // Both sides of a conflict, then the first one by hand.
    ui.cx.update(|_, cx| {
        view.update(cx, |v, cx| {
            v.press(1, true, cx);
            v.press(1, false, cx);
            v.press(0, false, cx);
        });
    });
    assert!(
        text(&ui).contains(
            "
main six
topic six
"
        ),
        "{}",
        text(&ui)
    );
    assert_eq!(view.read_with(&ui.cx, |v, _| v.progress()), (2, 2));
    // The cross in the result takes a change back.
    ui.cx
        .update(|_, cx| view.update(cx, |v, cx| v.take_back(0, cx)));
    assert!(
        text(&ui).contains(
            "
two
"
        ),
        "{}",
        text(&ui)
    );
    assert_eq!(view.read_with(&ui.cx, |v, _| v.progress()), (1, 2));
    ui.cx
        .update(|_, cx| view.update(cx, |v, cx| v.press(0, true, cx)));
    // What is written is the text of the result, with the line typed at the top.
    ui.cx.update(|_, cx| view.update(cx, |v, cx| v.apply(cx)));
    ui.wait("the dialog to close after applying", |ui| {
        ui.window.read_with(&ui.cx, |w, _| w.merge_dialog.is_none())
    });
    let written = std::fs::read_to_string(ui.dir.join("test.php")).unwrap();
    assert!(
        written.starts_with(
            "head
one
main two
"
        ),
        "{written}"
    );
    assert!(
        written.contains(
            "
main six
topic six
end
"
        ),
        "{written}"
    );
}

#[gpui_kit::test]
fn an_edit_inside_a_conflict_counts_as_its_resolution(cx: &mut TestAppContext) {
    let mut ui = Ui::start(
        cx,
        "merge typing",
        "base
",
        Settings::default(),
        true,
    );
    let view = open_merge_with_two_conflicts(&mut ui);
    let editor = view.read_with(&ui.cx, |v, _| v.editor().cloned()).unwrap();
    // The caret goes to the end of the first conflict's line, and the text there is changed.
    ui.cx
        .update(|_, cx| editor.update(cx, |e, cx| e.goto(2, Some(4), cx)));
    ui.type_text("!");
    assert_eq!(view.read_with(&ui.cx, |v, _| v.progress()), (1, 2));
    assert!(
        view.read_with(&ui.cx, |v, cx| v.result_text(cx))
            .unwrap()
            .contains(
                "
two!
"
            )
    );
    // Taking the side replaces what was typed in the conflict.
    ui.cx
        .update(|_, cx| view.update(cx, |v, cx| v.press(0, true, cx)));
    let text = view.read_with(&ui.cx, |v, cx| v.result_text(cx)).unwrap();
    assert!(
        text.contains(
            "
main two
"
        ) && !text.contains("two!"),
        "{text}"
    );
}

#[gpui_kit::test]
fn rollback_asks_first_restores_the_file_and_reloads_the_editor(cx: &mut TestAppContext) {
    let mut ui = Ui::start(cx, "rollback", "<?php\n", Settings::default(), true);
    let dir = ui.dir.clone();
    let file = dir.join("test.php");
    git(&dir, &["init", "-q", "-b", "main"]);
    git(&dir, &["add", "test.php"]);
    git(&dir, &["commit", "-qm", "first"]);
    std::fs::write(&file, "<?php echo 'changed';\n").unwrap();
    // The file is open in an editor; it shows the changed text.
    let opened = file.clone();
    ui.cx.update(|w, cx| {
        ui.window
            .update(cx, |this, cx| this.open_file(&opened, w, cx))
    });
    ui.wait("the editor of the file", |ui| {
        ui.window
            .read_with(&ui.cx, |w, _| w.active_editor().is_some())
    });
    ui.keys("ctrl-k");
    let window = ui.window.clone();
    let commit = ui.window.read_with(&ui.cx, |w, _| w.commit.clone());
    ui.wait("the changed file in the Commit window", |ui| {
        ui.cx.executor().advance_clock(Duration::from_secs(11));
        commit.read_with(&ui.cx, |v, _| v.changes_count() == 1)
    });
    // Nothing is asked for while no file is checked or selected.
    ui.cx
        .update(|w, cx| window.update(cx, |this, cx| this.open_rollback_dialog(w, cx)));
    assert!(
        ui.window
            .read_with(&ui.cx, |w, _| w.rollback_dialog.is_none())
    );
    ui.cx
        .update(|_, cx| commit.update(cx, |v, cx| v.check_all(cx)));
    // `Ctrl+Alt+Z` in the Commit window is `Rollback...`.
    ui.keys("ctrl-alt-z");
    let count = |ui: &Ui| {
        ui.window
            .read_with(&ui.cx, |w, _| w.rollback_dialog.as_ref().map(|d| d.count()))
    };
    assert_eq!(count(&ui), Some(1));
    // `Cancel` has the focus: Enter changes nothing.
    ui.keys("enter");
    assert_eq!(count(&ui), None);
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "<?php echo 'changed';\n"
    );
    // `Rollback` after moving the focus to it.
    ui.cx
        .update(|w, cx| window.update(cx, |this, cx| this.open_rollback_dialog(w, cx)));
    ui.keys("right enter");
    ui.wait("the Rollback dialog to close", |ui| count(ui).is_none());
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "<?php\n");
    ui.wait("the editor to show the rolled back text", |ui| {
        ui.window.read_with(&ui.cx, |w, cx| {
            w.active_editor()
                .is_some_and(|e| e.read(cx).document().buffer().text() == "<?php\n")
        })
    });
}

#[gpui_kit::test]
fn the_changes_menu_acts_on_the_clicked_file(cx: &mut TestAppContext) {
    let mut ui = Ui::start(
        cx,
        "changes menu",
        "<?php
",
        Settings::default(),
        true,
    );
    let dir = ui.dir.clone();
    git(&dir, &["init", "-q", "-b", "main"]);
    git(&dir, &["add", "test.php"]);
    git(&dir, &["commit", "-qm", "first"]);
    std::fs::write(
        dir.join("test.php"),
        "<?php echo 'changed';
",
    )
    .unwrap();
    std::fs::write(
        dir.join("new.php"),
        "<?php
",
    )
    .unwrap();
    ui.keys("ctrl-k");
    let window = ui.window.clone();
    let commit = ui.window.read_with(&ui.cx, |w, _| w.commit.clone());
    ui.wait("both files in the Commit window", |ui| {
        ui.cx.executor().advance_clock(Duration::from_secs(11));
        commit.read_with(&ui.cx, |v, _| v.changes_count() == 2)
    });
    // Both files are checked, but `Rollback...` of the menu is about the clicked file only.
    ui.cx
        .update(|_, cx| commit.update(cx, |v, cx| v.check_all(cx)));
    let open = |ui: &mut Ui, path: &'static str| {
        ui.cx.update(|_, cx| {
            window.update(cx, |this, cx| {
                this.open_changes_menu(path, Point::default(), cx);
            });
        });
    };
    open(&mut ui, "test.php");
    let off = |ui: &Ui| -> Vec<String> {
        ui.window.read_with(&ui.cx, |w, _| {
            w.context_menu
                .as_ref()
                .map(|menu| {
                    menu.unavailable
                        .iter()
                        .map(|id| id.as_str().to_owned())
                        .collect()
                })
                .unwrap_or_default()
        })
    };
    // A changed file cannot be added; everything else applies.
    assert!(off(&ui).contains(&"ChangesView.AddUnversioned".to_owned()));
    assert!(!off(&ui).contains(&"ChangesView.Revert".to_owned()));
    ui.cx.update(|w, cx| {
        window.update(cx, |this, cx| {
            this.perform_context(&phpr_keymap::ActionId::new("ChangesView.Revert"), w, cx);
        });
    });
    let count = |ui: &Ui| {
        ui.window
            .read_with(&ui.cx, |w, _| w.rollback_dialog.as_ref().map(|d| d.count()))
    };
    assert_eq!(count(&ui), Some(1));
    // `Cancel` has the focus.
    ui.keys("enter");
    assert_eq!(count(&ui), None);

    // `Add to VCS` is for the unversioned file.
    open(&mut ui, "new.php");
    assert!(!off(&ui).contains(&"ChangesView.Revert".to_owned()));
    assert!(!off(&ui).contains(&"ChangesView.AddUnversioned".to_owned()));
    ui.cx.update(|w, cx| {
        window.update(cx, |this, cx| {
            this.perform_context(
                &phpr_keymap::ActionId::new("ChangesView.AddUnversioned"),
                w,
                cx,
            );
        });
    });
    let staged = |dir: &std::path::Path| {
        let output = std::process::Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(["status", "--porcelain"])
            .output()
            .unwrap();
        String::from_utf8_lossy(&output.stdout).contains("A  new.php")
    };
    ui.wait("the file to be added", |ui| {
        ui.cx.executor().advance_clock(Duration::from_secs(1));
        staged(&ui.dir)
    });
}

#[gpui_kit::test]
fn data_sources_are_added_tested_edited_and_removed_and_the_password_goes_to_the_keychain(
    cx: &mut TestAppContext,
) {
    let mut ui = Ui::start(
        cx,
        "data sources",
        "<?php
",
        Settings::default(),
        true,
    );
    let window = ui.window.clone();
    let database = ui.window.read_with(&ui.cx, |w, _| w.database.clone());
    let file = ui.dir.join("app.sqlite");
    rusqlite::Connection::open(&file).unwrap();
    // A new SQLite data source: the connection is tested first.
    ui.cx.update(|w, cx| {
        window.update(cx, |this, cx| {
            this.new_data_source(phpr_db::Kind::Sqlite, w, cx);
            if let Some(dialog) = &mut this.data_source_dialog {
                dialog.set("name", "App");
                dialog.set("database", &file.to_string_lossy());
            }
            this.test_data_source(cx);
        });
    });
    ui.wait("the connection test", |ui| {
        ui.window.read_with(&ui.cx, |w, _| {
            w.data_source_dialog.as_ref().is_some_and(
                |d| matches!(d.tested(), Some(Ok(text)) if text.starts_with("Succeeded: SQLite")),
            )
        })
    });
    ui.cx.update(|w, cx| {
        window.update(cx, |this, cx| this.save_data_source(w, cx));
    });
    assert!(
        ui.window
            .read_with(&ui.cx, |w, _| w.data_source_dialog.is_none())
    );
    assert_eq!(database.read_with(&ui.cx, |v, _| v.names()), ["App"]);

    // A server with a password: wrong settings are refused and shown in the dialog.
    ui.cx.update(|w, cx| {
        window.update(cx, |this, cx| {
            this.new_data_source(phpr_db::Kind::MariaDb, w, cx);
            if let Some(dialog) = &mut this.data_source_dialog {
                dialog.set("port", "abc");
            }
            this.save_data_source(w, cx);
        });
    });
    assert!(ui.window.read_with(&ui.cx, |w, _| {
        w.data_source_dialog
            .as_ref()
            .and_then(|d| d.problem())
            .is_some_and(|text| text.contains("port"))
    }));
    ui.cx.update(|w, cx| {
        window.update(cx, |this, cx| {
            if let Some(dialog) = &mut this.data_source_dialog {
                dialog.set("port", "3307");
                dialog.set("user", "root");
                dialog.set("password", "s3cret");
            }
            this.save_data_source(w, cx);
        });
    });
    // Unnamed: it is named after its host.
    assert_eq!(
        database.read_with(&ui.cx, |v, _| v.names()),
        ["App", "@localhost"]
    );
    let id = database
        .read_with(&ui.cx, |v, _| v.selected().map(str::to_owned))
        .unwrap();
    ui.cx.run_until_parked();
    let passwords = ui.window.read_with(&ui.cx, |w, _| w.passwords.clone());
    assert_eq!(
        passwords
            .load(&id)
            .unwrap()
            .map(|p| p.expose().to_owned())
            .as_deref(),
        Some("s3cret")
    );
    // The settings carry the data source but not the password.
    let saved = ui.window.read_with(&ui.cx, |w, cx| {
        let key = w.data_source_key(cx).unwrap();
        w.session.data_sources(&key)
    });
    assert_eq!(saved.len(), 2);
    assert_eq!(saved[1].port, 3307);

    // `Properties` fills the dialog (and the password from the keychain); Escape keeps everything.
    ui.cx
        .update(|w, cx| window.update(cx, |this, cx| this.edit_data_source(&id, w, cx)));
    ui.cx.run_until_parked();
    assert!(
        ui.window
            .read_with(&ui.cx, |w, _| w.data_source_dialog.is_some())
    );
    ui.keys("escape");
    assert!(
        ui.window
            .read_with(&ui.cx, |w, _| w.data_source_dialog.is_none())
    );

    // Removing forgets the data source and its password.
    ui.cx
        .update(|_, cx| window.update(cx, |this, cx| this.remove_data_source(&id, cx)));
    ui.cx.run_until_parked();
    assert_eq!(database.read_with(&ui.cx, |v, _| v.names()), ["App"]);
    assert!(passwords.load(&id).unwrap().is_none());
}

#[gpui_kit::test]
fn the_database_tree_loads_lazily_down_to_columns_keys_and_indexes(cx: &mut TestAppContext) {
    let mut ui = Ui::start(cx, "schema tree", "<?php\n", Settings::default(), true);
    let window = ui.window.clone();
    let database = ui.window.read_with(&ui.cx, |w, _| w.database.clone());
    let file = ui.dir.join("shop.sqlite");
    rusqlite::Connection::open(&file)
        .unwrap()
        .execute_batch(
            "CREATE TABLE customer (id INTEGER PRIMARY KEY, email TEXT NOT NULL);
             CREATE UNIQUE INDEX customer_email ON customer (email);
             CREATE TABLE orders (id INTEGER PRIMARY KEY,
                 customer_id INTEGER REFERENCES customer (id));
             CREATE VIEW mails AS SELECT email FROM customer;",
        )
        .unwrap();
    ui.cx.update(|w, cx| {
        window.update(cx, |this, cx| {
            this.new_data_source(phpr_db::Kind::Sqlite, w, cx);
            if let Some(dialog) = &mut this.data_source_dialog {
                dialog.set("name", "Shop");
                dialog.set("database", &file.to_string_lossy());
            }
            this.save_data_source(w, cx);
        });
    });
    let visible = |ui: &Ui| database.read_with(&ui.cx, |v, _| v.visible());
    let act = |ui: &mut Ui,
               f: &dyn Fn(
        &mut crate::database_view::DatabaseView,
        &mut ViewContext<crate::database_view::DatabaseView>,
    )| {
        ui.cx.update(|_, cx| database.update(cx, f));
    };
    // Nothing is read before a row is opened.
    assert_eq!(visible(&ui), ["Shop"]);

    act(&mut ui, &|v, cx| v.toggle_selected(cx));
    ui.wait("the schemas", |ui| {
        visible(ui).contains(&"  main".to_owned())
    });
    act(&mut ui, &|v, cx| {
        v.select_label("main", cx);
        v.toggle_selected(cx);
    });
    assert_eq!(visible(&ui), ["Shop", "  main", "    tables"]);
    act(&mut ui, &|v, cx| {
        v.select_label("tables", cx);
        v.toggle_selected(cx);
    });
    ui.wait("the tables", |ui| visible(ui).len() == 6);
    assert_eq!(
        visible(&ui),
        [
            "Shop",
            "  main",
            "    tables",
            "      customer",
            "      mails",
            "      orders"
        ]
    );
    assert_eq!(
        database.read_with(&ui.cx, |v, _| v.detail_of("tables")),
        Some("3".to_owned())
    );

    act(&mut ui, &|v, cx| {
        v.select_label("orders", cx);
        v.toggle_selected(cx);
    });
    ui.wait("the columns", |ui| {
        visible(ui).contains(&"        columns".to_owned())
    });
    assert_eq!(
        visible(&ui)[6..],
        ["        columns", "        keys"],
        "no indexes: the group is left out"
    );
    act(&mut ui, &|v, cx| {
        v.select_label("columns", cx);
        v.toggle_selected(cx);
        v.select_label("keys", cx);
        v.toggle_selected(cx);
    });
    assert_eq!(
        database.read_with(&ui.cx, |v, _| v.detail_of("customer_id")),
        Some("INTEGER  FK".to_owned())
    );
    assert_eq!(
        database.read_with(&ui.cx, |v, _| v.detail_of("id")),
        Some("INTEGER  PK  NOT NULL".to_owned())
    );
    assert_eq!(
        database.read_with(&ui.cx, |v, _| v.detail_of("orders_customer_id_fk")),
        Some("(customer_id) \u{2192} customer (id)".to_owned())
    );

    // Closing a row keeps the selection on it; what was read stays.
    act(&mut ui, &|v, cx| {
        v.select_label("orders", cx);
        v.toggle_selected(cx);
    });
    assert_eq!(visible(&ui).len(), 6);
    assert_eq!(
        database.read_with(&ui.cx, |v, _| v.selected_label()),
        Some("orders".to_owned())
    );

    // `Enter` on a table opens it in the table editor, in place of the editor area.
    act(&mut ui, &|v, cx| {
        v.select_label("orders", cx);
        v.enter_selected(cx);
    });
    assert!(ui.window.read_with(&ui.cx, |w, _| w.table.is_some()));
    ui.cx
        .update(|w, cx| window.update(cx, |this, cx| this.close_table(w, cx)));
    assert!(ui.window.read_with(&ui.cx, |w, _| w.table.is_none()));

    // A refresh reads everything that is open again and shows a table that is new.
    rusqlite::Connection::open(&file)
        .unwrap()
        .execute_batch("CREATE TABLE zebra (id INTEGER)")
        .unwrap();
    let id = database
        .read_with(&ui.cx, |v, _| v.selected().map(str::to_owned))
        .unwrap();
    act(&mut ui, &|v, cx| v.refresh(&id, cx));
    ui.wait("the refreshed tables", |ui| visible(ui).len() == 7);
    assert!(visible(&ui).contains(&"      zebra".to_owned()));

    // A database that cannot be read shows the reason in the tree, in place of the schemas.
    std::fs::remove_file(&file).unwrap();
    act(&mut ui, &|v, cx| v.refresh(&id, cx));
    ui.wait("the failure", |ui| {
        let rows = visible(ui);
        rows.len() == 2 && rows[1].trim() != "Loading\u{2026}"
    });
    assert!(!visible(&ui)[1].contains("main"));
}

#[gpui_kit::test]
fn a_table_opens_pages_sorts_filters_and_writes_its_changes_in_one_transaction(
    cx: &mut TestAppContext,
) {
    use crate::table_view::TableView;
    let mut ui = Ui::start(cx, "table editor", "<?php\n", Settings::default(), true);
    let window = ui.window.clone();
    let database = ui.window.read_with(&ui.cx, |w, _| w.database.clone());
    let file = ui.dir.join("people.sqlite");
    {
        let connection = rusqlite::Connection::open(&file).unwrap();
        connection
            .execute_batch(
                "CREATE TABLE person (id INTEGER PRIMARY KEY, name TEXT NOT NULL, age INTEGER);
                 CREATE TABLE log (msg TEXT);
                 CREATE VIEW names AS SELECT name FROM person;
                 WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 1100)
                 INSERT INTO person SELECT i, printf('Person %04d', i), NULL FROM n;",
            )
            .unwrap();
    }
    ui.cx.update(|w, cx| {
        window.update(cx, |this, cx| {
            this.new_data_source(phpr_db::Kind::Sqlite, w, cx);
            if let Some(dialog) = &mut this.data_source_dialog {
                dialog.set("name", "People");
                dialog.set("database", &file.to_string_lossy());
            }
            this.save_data_source(w, cx);
        });
    });
    let id = database
        .read_with(&ui.cx, |v, _| v.selected().map(str::to_owned))
        .unwrap();
    let open = |ui: &mut Ui, table: &str, is_view: bool| {
        let (id, table) = (id.clone(), table.to_owned());
        ui.cx.update(|w, cx| {
            window.update(cx, |this, cx| {
                this.open_table(&id, "main", &table, is_view, w, cx)
            });
        });
    };
    let editor = |ui: &Ui| -> ViewEntity<TableView> {
        ui.window
            .read_with(&ui.cx, |w, _| w.table.clone())
            .expect("the table editor is open")
    };
    let act = |ui: &mut Ui, action: &str| {
        let view = editor(ui);
        ui.cx
            .update(|_, cx| view.update(cx, |v, cx| v.act(action, cx)));
    };
    let shown = |ui: &Ui, row: usize, column: usize| {
        editor(ui).read_with(&ui.cx, |v, _| v.shown(row, column))
    };
    let ready = |ui: &Ui| editor(ui).read_with(&ui.cx, |v, _| v.is_ready());

    open(&mut ui, "person", false);
    ui.wait("the first page and the count", |ui| {
        ready(ui) && editor(ui).read_with(&ui.cx, |v, _| v.total()) == Some(1100)
    });
    assert!(editor(&ui).read_with(&ui.cx, |v, _| v.is_editable()));
    assert_eq!(
        editor(&ui).read_with(&ui.cx, |v, _| v.column_names()),
        ["id", "name", "age"]
    );
    assert_eq!(editor(&ui).read_with(&ui.cx, |v, _| v.shown_rows()), 500);
    assert_eq!(shown(&ui, 0, 1), "Person 0001");
    assert_eq!(shown(&ui, 0, 2), "NULL");

    // Paging.
    act(&mut ui, "next");
    ui.wait("the next page", |ui| ready(ui) && shown(ui, 0, 0) == "501");
    let view = editor(&ui);
    ui.cx
        .update(|_, cx| view.update(cx, |v, cx| v.go_to_for_test(1000, cx)));
    ui.wait("the last page", |ui| {
        ready(ui) && editor(ui).read_with(&ui.cx, |v, _| v.shown_rows()) == 100
    });
    ui.cx
        .update(|_, cx| view.update(cx, |v, cx| v.go_to_for_test(0, cx)));
    ui.wait("the first page", |ui| ready(ui) && shown(ui, 0, 0) == "1");

    // Sorting: ascending, then descending, then as stored.
    act(&mut ui, "sort:name");
    act(&mut ui, "sort:name");
    ui.wait("the descending order", |ui| {
        ready(ui) && shown(ui, 0, 1) == "Person 1100"
    });
    act(&mut ui, "sort:name");
    ui.wait("the stored order", |ui| {
        ready(ui) && shown(ui, 0, 1) == "Person 0001"
    });

    // The filter changes the rows and the count.
    let view = editor(&ui);
    view.update(&mut ui.cx, |v, _| v.set_filter("id <= 3"));
    act(&mut ui, "apply-filter");
    ui.wait("the filtered rows", |ui| {
        ready(ui)
            && editor(ui).read_with(&ui.cx, |v, _| (v.shown_rows(), v.total())) == (3, Some(3))
    });

    // A filter that is not SQL shows the database's message and keeps the page.
    view.update(&mut ui.cx, |v, _| v.set_filter("id <="));
    act(&mut ui, "apply-filter");
    ui.wait("the filter error", |ui| {
        editor(ui)
            .read_with(&ui.cx, |v, _| v.status_line_text())
            .contains("syntax error")
    });
    assert_eq!(shown(&ui, 0, 0), "1");
    view.update(&mut ui.cx, |v, _| v.set_filter("id <= 3"));
    act(&mut ui, "apply-filter");
    ui.wait("the valid filter", |ui| {
        ready(ui)
            && editor(ui)
                .read_with(&ui.cx, |v, _| v.status_line_text())
                .is_empty()
    });

    // Edit, add and delete, then submit: one transaction.
    let view = editor(&ui);
    ui.cx.update(|_, cx| {
        view.update(cx, |v, cx| {
            v.select_cell(0, 1, cx);
            v.type_into_cell("Edited", cx);
            v.act("add", cx);
            v.select_cell(3, 0, cx);
            v.type_into_cell("5000", cx);
            v.select_cell(3, 1, cx);
            v.type_into_cell("Added", cx);
            v.select_cell(1, 0, cx);
            v.act("delete", cx);
        });
    });
    assert_eq!(shown(&ui, 0, 1), "Edited");
    assert_eq!(shown(&ui, 3, 2), "<default>");
    // Paging, sorting and reloading wait for `Submit` or `Revert`.
    act(&mut ui, "reload");
    assert!(
        editor(&ui)
            .read_with(&ui.cx, |v, _| v.status_text().map(str::to_owned))
            .is_some_and(|text| text.contains("Submit or revert"))
    );
    act(&mut ui, "close");
    assert!(ui.window.read_with(&ui.cx, |w, _| w.table.is_some()));
    act(&mut ui, "submit");
    ui.wait("the written rows", |ui| {
        ready(ui)
            && editor(ui)
                .read_with(&ui.cx, |v, _| v.status_text().map(str::to_owned))
                .is_some_and(|text| text == "3 rows written")
            && editor(ui).read_with(&ui.cx, |v, _| v.total()) == Some(2)
    });
    assert_eq!(shown(&ui, 0, 1), "Edited");
    assert_eq!(shown(&ui, 1, 0), "3");
    let check = rusqlite::Connection::open(&file).unwrap();
    let added: String = check
        .query_row("SELECT name FROM person WHERE id = 5000", [], |r| r.get(0))
        .unwrap();
    assert_eq!(added, "Added");

    // A change the database refuses writes nothing and stays to be corrected.
    ui.cx.update(|_, cx| {
        view.update(cx, |v, cx| {
            v.select_cell(1, 1, cx);
            v.type_into_cell("Fine", cx);
            v.select_cell(0, 1, cx);
            v.act("null", cx);
        });
    });
    act(&mut ui, "submit");
    ui.wait("the refusal", |ui| {
        editor(ui)
            .read_with(&ui.cx, |v, _| v.status_text().map(str::to_owned))
            .is_some_and(|text| text.starts_with("Nothing was written"))
    });
    let name: String = check
        .query_row("SELECT name FROM person WHERE id = 3", [], |r| r.get(0))
        .unwrap();
    assert_eq!(
        name, "Person 0003",
        "the valid change was not written either"
    );
    act(&mut ui, "revert");
    assert_eq!(shown(&ui, 0, 1), "Edited");
    assert_eq!(shown(&ui, 1, 1), "Person 0003");
    act(&mut ui, "close");
    assert!(ui.window.read_with(&ui.cx, |w, _| w.table.is_none()));

    // A table without a primary key and a view are read-only.
    for (table, is_view) in [("log", false), ("names", true)] {
        open(&mut ui, table, is_view);
        ui.wait("the page", |ui| ready(ui));
        ui.cx.run_until_parked();
        assert!(
            !editor(&ui).read_with(&ui.cx, |v, _| v.is_editable()),
            "{table}"
        );
        act(&mut ui, "close");
    }
}

#[gpui_kit::test]
fn the_sql_console_runs_statements_keeps_a_history_and_has_a_manual_transaction_mode(
    cx: &mut TestAppContext,
) {
    use crate::query_console::QueryConsole;
    let mut ui = Ui::start(cx, "sql console", "<?php\n", Settings::default(), true);
    let window = ui.window.clone();
    let database = ui.window.read_with(&ui.cx, |w, _| w.database.clone());
    let file = ui.dir.join("console.sqlite");
    rusqlite::Connection::open(&file)
        .unwrap()
        .execute_batch(
            "CREATE TABLE t (id INTEGER PRIMARY KEY, name TEXT);
             INSERT INTO t (name) VALUES ('one'), ('two');",
        )
        .unwrap();
    ui.cx.update(|w, cx| {
        window.update(cx, |this, cx| {
            this.new_data_source(phpr_db::Kind::Sqlite, w, cx);
            if let Some(dialog) = &mut this.data_source_dialog {
                dialog.set("name", "Lite");
                dialog.set("database", &file.to_string_lossy());
            }
            this.save_data_source(w, cx);
        });
    });
    let id = database
        .read_with(&ui.cx, |v, _| v.selected().map(str::to_owned))
        .unwrap();
    ui.cx.update(|w, cx| {
        window.update(cx, |this, cx| this.open_console(&id, w, cx));
    });
    let console = |ui: &Ui| -> ViewEntity<QueryConsole> {
        ui.window
            .read_with(&ui.cx, |w, _| w.sql_console.clone())
            .expect("the console is open")
    };
    let act = |ui: &mut Ui, f: &dyn Fn(&mut QueryConsole, &mut ViewContext<QueryConsole>)| {
        let view = console(ui);
        ui.cx.update(|_, cx| view.update(cx, f));
    };
    let idle = |ui: &Ui| console(ui).read_with(&ui.cx, |v, _| v.is_ready() && !v.is_running());
    let count = || -> i64 {
        rusqlite::Connection::open(&file)
            .unwrap()
            .query_row("SELECT COUNT(*) FROM t", [], |r| r.get(0))
            .unwrap()
    };
    ui.wait("the connection", |ui| idle(ui));

    // `Execute` runs the statement at the caret and shows its rows in a result tab.
    act(&mut ui, &|v, cx| {
        v.set_text(
            "DELETE FROM t WHERE 0;\n\nSELECT id, name FROM t ORDER BY id;",
            cx,
        );
        v.run_statement(cx);
    });
    ui.wait("the statement", |ui| idle(ui));
    let tabs = console(&ui).read_with(&ui.cx, |v, _| v.result_tabs());
    assert_eq!(tabs.len(), 1);
    assert_eq!(tabs[0].0, "Result 1");
    assert_eq!(tabs[0].1, ["id", "name"]);
    assert_eq!(tabs[0].2.len(), 2);
    let output = console(&ui).read_with(&ui.cx, |v, _| v.output_lines());
    assert!(
        output
            .iter()
            .any(|line| line.starts_with("2 rows retrieved in")),
        "{output:?}"
    );

    // `Execute All` runs everything: a statement that changes data says how many rows.
    act(&mut ui, &|v, cx| {
        v.set_text(
            "INSERT INTO t (name) VALUES ('three');\nSELECT COUNT(*) FROM t;",
            cx,
        );
        v.run_script(cx);
    });
    ui.wait("the script", |ui| idle(ui));
    let output = console(&ui).read_with(&ui.cx, |v, _| v.output_lines());
    assert!(
        output
            .iter()
            .any(|line| line.starts_with("1 row affected in")),
        "{output:?}"
    );
    assert_eq!(count(), 3);

    // The history: newest first, each statement once, and it reaches the settings.
    let history = console(&ui).read_with(&ui.cx, |v, _| v.history().to_vec());
    assert_eq!(history[0], "SELECT COUNT(*) FROM t");
    assert_eq!(history[1], "INSERT INTO t (name) VALUES ('three')");
    assert!(history.contains(&"SELECT id, name FROM t ORDER BY id".to_owned()));
    let saved = ui
        .window
        .read_with(&ui.cx, |w, _| w.session.query_history(&id));
    assert_eq!(saved, history);
    act(&mut ui, &|v, cx| {
        v.set_text("", cx);
        v.use_history_for_test(1, cx);
    });
    assert_eq!(
        console(&ui).read_with(&ui.cx, |v, cx| v.text(cx)),
        "INSERT INTO t (name) VALUES ('three');"
    );

    // An error is shown in the output and writes no result tab.
    act(&mut ui, &|v, cx| {
        v.set_text("SELECT * FROM nowhere", cx);
        v.run_statement(cx);
    });
    ui.wait("the error", |ui| idle(ui));
    let output = console(&ui).read_with(&ui.cx, |v, _| v.output_lines());
    assert!(
        output.last().is_some_and(|line| line.starts_with("! ")),
        "{output:?}"
    );
    assert!(
        console(&ui)
            .read_with(&ui.cx, |v, _| v.result_tabs())
            .is_empty()
    );

    // Manual mode: nothing is written before `Commit`, `Rollback` throws the changes away.
    act(&mut ui, &|v, cx| v.toggle_manual(cx));
    ui.wait("the mode", |ui| idle(ui));
    assert!(console(&ui).read_with(&ui.cx, |v, _| v.is_manual()));
    act(&mut ui, &|v, cx| {
        v.set_text("INSERT INTO t (name) VALUES ('four')", cx);
        v.run_statement(cx);
    });
    ui.wait("the insert", |ui| idle(ui));
    assert_eq!(count(), 3, "not written yet");
    act(&mut ui, &|v, cx| v.commit(cx));
    ui.wait("the commit", |ui| idle(ui));
    assert_eq!(count(), 4);
    act(&mut ui, &|v, cx| {
        v.set_text("DELETE FROM t", cx);
        v.run_statement(cx);
    });
    ui.wait("the delete", |ui| idle(ui));
    act(&mut ui, &|v, cx| v.rollback(cx));
    ui.wait("the rollback", |ui| idle(ui));
    assert_eq!(count(), 4);

    // Closing the console gives the editor area back.
    ui.cx
        .update(|w, cx| window.update(cx, |this, cx| this.close_console(w, cx)));
    assert!(ui.window.read_with(&ui.cx, |w, _| w.sql_console.is_none()));
}

#[gpui_kit::test]
fn found_databases_are_offered_and_fill_the_data_source_dialog_without_connecting(
    cx: &mut TestAppContext,
) {
    use phpr_project::{DatabaseCandidate, DatabaseKind};
    let mut ui = Ui::start(
        cx,
        "found databases",
        "<?php
",
        Settings::default(),
        true,
    );
    let window = ui.window.clone();
    let candidate = |name: &str, port: u16| DatabaseCandidate {
        origin: "Compose service db".to_owned(),
        name: name.to_owned(),
        kind: DatabaseKind::MariaDb,
        host: "localhost".to_owned(),
        port,
        user: "root".to_owned(),
        password: "root".to_owned(),
        database: "app_db".to_owned(),
    };
    ui.cx.update(|_, cx| {
        window.update(cx, |this, _| {
            this.detected_databases = vec![candidate("db", 3307), candidate("other", 3308)];
        });
    });
    let offered = ui.window.read_with(&ui.cx, |w, cx| w.detected_entries(cx));
    assert_eq!(offered.len(), 2);
    // Choosing one opens the dialog with its settings and its password; nothing is saved yet.
    ui.cx.update(|w, cx| {
        window.update(cx, |this, cx| this.new_data_source_from(&offered[0], w, cx));
    });
    ui.window.read_with(&ui.cx, |w, _| {
        let dialog = w.data_source_dialog.as_ref().expect("the dialog is open");
        assert_eq!(dialog.text_of("name"), "db");
        assert_eq!(dialog.text_of("host"), "localhost");
        assert_eq!(dialog.text_of("port"), "3307");
        assert_eq!(dialog.text_of("user"), "root");
        assert_eq!(dialog.text_of("password"), "root");
        assert_eq!(dialog.text_of("database"), "app_db");
    });
    let database = ui.window.read_with(&ui.cx, |w, _| w.database.clone());
    assert!(database.read_with(&ui.cx, |v, _| v.names()).is_empty());
    // After `OK` the data source is there and is not offered again; the other one still is.
    ui.cx
        .update(|w, cx| window.update(cx, |this, cx| this.save_data_source(w, cx)));
    ui.cx.run_until_parked();
    assert_eq!(database.read_with(&ui.cx, |v, _| v.names()), ["db"]);
    let offered = ui.window.read_with(&ui.cx, |w, cx| w.detected_entries(cx));
    assert_eq!(offered.len(), 1);
    assert_eq!(offered[0].name, "other");
}

#[gpui_kit::test]
fn the_schemas_tab_chooses_what_the_tree_shows_and_the_choice_is_kept(cx: &mut TestAppContext) {
    let mut ui = Ui::start(
        cx,
        "schemas",
        "<?php
",
        Settings::default(),
        true,
    );
    let window = ui.window.clone();
    let database = ui.window.read_with(&ui.cx, |w, _| w.database.clone());
    let state = |ui: &Ui| -> Vec<(String, bool)> {
        ui.window.read_with(&ui.cx, |w, _| {
            w.data_source_dialog
                .as_ref()
                .map(|d| d.schema_state())
                .unwrap_or_default()
        })
    };
    let toggle = |ui: &mut Ui, label: &str| {
        ui.cx.update(|_, cx| {
            window.update(cx, |this, _| {
                if let Some(dialog) = &mut this.data_source_dialog {
                    dialog.toggle_schema_labelled(label);
                }
            });
        });
    };
    // A server with a database: by default only that database is chosen.
    ui.cx.update(|w, cx| {
        window.update(cx, |this, cx| {
            this.new_data_source(phpr_db::Kind::MariaDb, w, cx);
            if let Some(dialog) = &mut this.data_source_dialog {
                dialog.set("name", "Srv");
                dialog.set("user", "root");
                dialog.set("database", "shop");
                dialog.use_schema_list(&["information_schema", "shop", "zeta"]);
            }
        });
    });
    let checked = |ui: &Ui| -> Vec<String> {
        state(ui)
            .into_iter()
            .filter(|(_, on)| *on)
            .map(|(label, _)| label)
            .collect()
    };
    assert_eq!(checked(&ui), ["Default schema"]);
    toggle(&mut ui, "zeta");
    toggle(&mut ui, "information_schema");
    assert_eq!(
        checked(&ui),
        ["Default schema", "information_schema", "zeta"]
    );
    // `All schemas` checks everything; unchecking one schema keeps the others.
    toggle(&mut ui, "All schemas");
    assert_eq!(checked(&ui).len(), 5);
    toggle(&mut ui, "shop");
    assert_eq!(
        checked(&ui),
        ["Default schema", "information_schema", "zeta"],
        "`shop` is the default schema, it stays chosen through it"
    );
    toggle(&mut ui, "Default schema");
    assert_eq!(checked(&ui), ["information_schema", "zeta"]);
    toggle(&mut ui, "Default schema");
    ui.cx
        .update(|w, cx| window.update(cx, |this, cx| this.save_data_source(w, cx)));
    ui.cx.run_until_parked();
    let key = ui
        .window
        .read_with(&ui.cx, |w, cx| w.data_source_key(cx))
        .unwrap();
    let saved = ui
        .window
        .read_with(&ui.cx, |w, _| w.session.data_sources(&key));
    assert_eq!(
        saved[0].schemas,
        phpr_db::SchemaSelection {
            all: false,
            default: true,
            names: vec!["information_schema".to_owned(), "zeta".to_owned()],
        }
    );
    // Editing shows the choice again, also for schemas the server has not listed (yet).
    let id = saved[0].id.clone();
    ui.cx
        .update(|w, cx| window.update(cx, |this, cx| this.edit_data_source(&id, w, cx)));
    assert_eq!(
        checked(&ui),
        ["Default schema", "information_schema", "zeta"]
    );
    ui.keys("escape");

    // A data source with only its database shows that schema and the number of schemas: no
    // server has to be asked.
    ui.cx.update(|w, cx| {
        window.update(cx, |this, cx| {
            this.new_data_source(phpr_db::Kind::MariaDb, w, cx);
            if let Some(dialog) = &mut this.data_source_dialog {
                dialog.set("name", "Plain");
                dialog.set("user", "root");
                dialog.set("database", "shop");
            }
            this.save_data_source(w, cx);
        });
    });
    ui.cx.run_until_parked();
    database.update(&mut ui.cx, |v, cx| {
        v.select_label("Plain", cx);
        v.toggle_selected(cx);
    });
    ui.wait("the schemas", |ui| {
        database.read_with(&ui.cx, |v, _| v.visible().contains(&"  shop".to_owned()))
    });
    assert_eq!(
        database.read_with(&ui.cx, |v, _| v.badge_of("Plain")),
        Some("1".to_owned())
    );
}

#[gpui_kit::test]
fn the_ddl_of_a_table_is_shown_in_a_dialog_and_can_be_copied(cx: &mut TestAppContext) {
    let mut ui = Ui::start(
        cx,
        "ddl",
        "<?php
",
        Settings::default(),
        true,
    );
    let window = ui.window.clone();
    let database = ui.window.read_with(&ui.cx, |w, _| w.database.clone());
    let file = ui.dir.join("ddl.sqlite");
    rusqlite::Connection::open(&file)
        .unwrap()
        .execute_batch(
            "CREATE TABLE customer (id INTEGER PRIMARY KEY, email TEXT NOT NULL);
             CREATE UNIQUE INDEX customer_email ON customer (email);",
        )
        .unwrap();
    ui.cx.update(|w, cx| {
        window.update(cx, |this, cx| {
            this.new_data_source(phpr_db::Kind::Sqlite, w, cx);
            if let Some(dialog) = &mut this.data_source_dialog {
                dialog.set("name", "Ddl");
                dialog.set("database", &file.to_string_lossy());
            }
            this.save_data_source(w, cx);
        });
    });
    let id = database
        .read_with(&ui.cx, |v, _| v.selected().map(str::to_owned))
        .unwrap();
    ui.cx.update(|_, cx| {
        window.update(cx, |this, cx| {
            this.show_ddl(&id, "main", "customer", false, false, cx);
        });
    });
    ui.wait("the DDL", |ui| {
        ui.window.read_with(&ui.cx, |w, _| w.ddl_text().is_some())
    });
    let text = ui.window.read_with(&ui.cx, |w, _| w.ddl_text()).unwrap();
    assert!(text.starts_with("CREATE TABLE customer"), "{text}");
    assert!(
        text.contains("CREATE UNIQUE INDEX customer_email"),
        "{text}"
    );
    // The dialog is modal: `Escape` closes it.
    ui.keys("escape");
    assert!(ui.window.read_with(&ui.cx, |w, _| w.ddl_text().is_none()));
    // `Copy DDL to Clipboard` puts the same text on the clipboard.
    ui.cx.update(|_, cx| {
        window.update(cx, |this, cx| {
            this.show_ddl(&id, "main", "customer", false, true, cx);
        });
    });
    ui.cx.run_until_parked();
    let copied = ui
        .cx
        .update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text()));
    assert_eq!(copied.as_deref(), Some(text.as_str()));
}

#[gpui_kit::test]
fn objects_are_renamed_truncated_and_dropped_only_after_a_confirmation(cx: &mut TestAppContext) {
    use phpr_db::Object;
    let mut ui = Ui::start(
        cx,
        "structure",
        "<?php
",
        Settings::default(),
        true,
    );
    let window = ui.window.clone();
    let database = ui.window.read_with(&ui.cx, |w, _| w.database.clone());
    let file = ui.dir.join("structure.sqlite");
    rusqlite::Connection::open(&file)
        .unwrap()
        .execute_batch(
            "CREATE TABLE zeta (id INTEGER PRIMARY KEY, note TEXT);
             INSERT INTO zeta (note) VALUES ('a'), ('b');",
        )
        .unwrap();
    ui.cx.update(|w, cx| {
        window.update(cx, |this, cx| {
            this.new_data_source(phpr_db::Kind::Sqlite, w, cx);
            if let Some(dialog) = &mut this.data_source_dialog {
                dialog.set("name", "Structure");
                dialog.set("database", &file.to_string_lossy());
            }
            this.save_data_source(w, cx);
        });
    });
    let id = database
        .read_with(&ui.cx, |v, _| v.selected().map(str::to_owned))
        .unwrap();
    let tables = || -> Vec<String> {
        let connection = rusqlite::Connection::open(&file).unwrap();
        let mut statement = connection
            .prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite%' ORDER BY name")
            .unwrap();
        statement
            .query_map([], |row| row.get::<_, String>(0))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    };
    let table = |name: &str| Object::Table {
        schema: "main".to_owned(),
        table: name.to_owned(),
    };
    let open = |ui: &mut Ui, action: StructureAction, object: Object| {
        ui.cx.update(|_, cx| {
            window.update(cx, |this, cx| {
                this.open_structure_dialog(&id, action, object, cx);
            });
        });
    };
    let focus = |ui: &Ui| ui.window.read_with(&ui.cx, |w, _| w.structure_focus());
    let is_open = |ui: &Ui| {
        ui.window
            .read_with(&ui.cx, |w, _| w.structure_dialog_open())
    };

    // `Drop` starts on `Cancel`: `Enter` closes the dialog and nothing is dropped.
    open(&mut ui, StructureAction::Drop, table("zeta"));
    assert_eq!(focus(&ui), Some("cancel"));
    assert_eq!(
        ui.window
            .read_with(&ui.cx, |w, _| w.structure_statements_text()),
        Some(vec!["DROP TABLE \"zeta\"".to_owned()])
    );
    ui.keys("enter");
    assert!(!is_open(&ui));
    assert_eq!(tables(), ["zeta"]);

    // `Rename` takes a name and shows the statement; `Enter` runs it.
    open(&mut ui, StructureAction::Rename, table("zeta"));
    assert_eq!(focus(&ui), Some("name"));
    ui.cx.update(|_, cx| {
        window.update(cx, |this, _| this.structure_type_name("omega"));
    });
    assert_eq!(
        ui.window
            .read_with(&ui.cx, |w, _| w.structure_statements_text()),
        Some(vec!["ALTER TABLE \"zeta\" RENAME TO \"omega\"".to_owned()])
    );
    ui.keys("enter");
    ui.wait("the rename", |ui| !is_open(ui));
    assert_eq!(tables(), ["omega"]);

    // `Truncate` removes the rows after the button was pressed.
    open(&mut ui, StructureAction::Truncate, table("omega"));
    ui.cx.update(|w, cx| {
        window.update(cx, |this, cx| this.structure_confirm(w, cx));
    });
    ui.wait("the truncate", |ui| !is_open(ui));
    let rows: i64 = rusqlite::Connection::open(&file)
        .unwrap()
        .query_row("SELECT COUNT(*) FROM omega", [], |row| row.get(0))
        .unwrap();
    assert_eq!(rows, 0);

    // `Drop` after `Tab` to the button and `Enter`; a failing statement keeps the dialog open.
    open(&mut ui, StructureAction::Drop, table("nowhere"));
    ui.cx.update(|w, cx| {
        window.update(cx, |this, cx| this.structure_confirm(w, cx));
    });
    ui.wait("the failure", |ui| {
        ui.window.read_with(&ui.cx, |w, _| {
            w.structure_dialog_open() && !w.structure_running()
        })
    });
    assert!(is_open(&ui));
    ui.keys("escape");
    open(&mut ui, StructureAction::Drop, table("omega"));
    ui.keys("shift-tab");
    assert_eq!(focus(&ui), Some("primary"));
    ui.keys("enter");
    ui.wait("the drop", |ui| !is_open(ui));
    assert!(tables().is_empty());
    // A view cannot be renamed in SQLite, and nothing but a table is truncated.
    open(
        &mut ui,
        StructureAction::Rename,
        Object::View {
            schema: "main".to_owned(),
            view: "v".to_owned(),
        },
    );
    assert!(!is_open(&ui));
}

#[gpui_kit::test]
fn tables_columns_and_indexes_are_created_from_a_dialog_with_a_preview(cx: &mut TestAppContext) {
    use crate::window::NewTarget;
    let mut ui = Ui::start(cx, "create", "<?php\n", Settings::default(), true);
    let window = ui.window.clone();
    let database = ui.window.read_with(&ui.cx, |w, _| w.database.clone());
    let file = ui.dir.join("create.sqlite");
    rusqlite::Connection::open(&file).unwrap();
    ui.cx.update(|w, cx| {
        window.update(cx, |this, cx| {
            this.new_data_source(phpr_db::Kind::Sqlite, w, cx);
            if let Some(dialog) = &mut this.data_source_dialog {
                dialog.set("name", "Create");
                dialog.set("database", &file.to_string_lossy());
            }
            this.save_data_source(w, cx);
        });
    });
    let id = database
        .read_with(&ui.cx, |v, _| v.selected().map(str::to_owned))
        .unwrap();
    let open = |ui: &mut Ui, target: NewTarget| {
        ui.cx.update(|_, cx| {
            window.update(cx, |this, cx| {
                this.open_create_dialog(&id, "main", target, cx);
            });
        });
    };
    let act = |ui: &mut Ui, f: &dyn Fn(&mut MainWindow)| {
        ui.cx.update(|_, cx| window.update(cx, |this, _| f(this)));
    };
    let is_open = |ui: &Ui| ui.window.read_with(&ui.cx, |w, _| w.create_dialog_open());
    let preview = |ui: &Ui| {
        ui.window
            .read_with(&ui.cx, |w, _| w.create_statements_text())
    };
    let confirm = |ui: &mut Ui| {
        ui.cx.update(|w, cx| {
            window.update(cx, |this, cx| this.create_confirm(w, cx));
        });
    };
    let schema = |sql: &str| -> Vec<String> {
        let connection = rusqlite::Connection::open(&file).unwrap();
        let mut statement = connection.prepare(sql).unwrap();
        statement
            .query_map([], |row| row.get::<_, String>(0))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    };

    // A table without a name is not valid: the preview says so and `Enter` keeps the dialog.
    open(&mut ui, NewTarget::Table);
    assert!(matches!(preview(&ui), Some(Err(text)) if text.contains("no name")));
    ui.keys("enter");
    assert!(is_open(&ui));

    // The table starts with an `id` key; a column and the name are typed.
    act(&mut ui, &|w| {
        w.create_type("pets");
        w.create_add_column();
        w.create_type("name");
        w.create_go("1:Type");
        w.create_type("TEXT");
        w.create_go("1:Not null");
        w.create_toggle();
    });
    let Some(Ok(statements)) = preview(&ui) else {
        panic!("a valid definition");
    };
    assert_eq!(
        statements[0],
        "CREATE TABLE \"pets\" (\n  \"id\" INTEGER PRIMARY KEY AUTOINCREMENT,\n  \"name\" TEXT NOT NULL\n)"
    );
    confirm(&mut ui);
    ui.wait("the table", |ui| !is_open(ui));
    assert_eq!(
        schema(
            "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite%' ORDER BY name"
        ),
        ["pets"]
    );

    // A column and an index of that table.
    open(&mut ui, NewTarget::Column("pets".to_owned()));
    act(&mut ui, &|w| {
        w.create_type("age");
        w.create_go("0:Type");
        w.create_type("INT");
    });
    assert_eq!(
        preview(&ui),
        Some(Ok(vec![
            "ALTER TABLE \"pets\" ADD COLUMN \"age\" INT".to_owned()
        ]))
    );
    confirm(&mut ui);
    ui.wait("the column", |ui| !is_open(ui));
    assert_eq!(
        schema("SELECT name FROM pragma_table_info('pets') ORDER BY cid"),
        ["id", "name", "age"]
    );
    open(&mut ui, NewTarget::Index("pets".to_owned()));
    act(&mut ui, &|w| {
        w.create_type("by_name");
        w.create_go("columns");
        w.create_type("name, age");
        w.create_go("unique");
        w.create_toggle();
    });
    confirm(&mut ui);
    ui.wait("the index", |ui| !is_open(ui));
    assert_eq!(
        schema("SELECT sql FROM sqlite_master WHERE name = 'by_name'"),
        ["CREATE UNIQUE INDEX \"by_name\" ON \"pets\" (\"name\", \"age\")"]
    );

    // A refusal of the database stays in the dialog.
    open(&mut ui, NewTarget::Table);
    act(&mut ui, &|w| w.create_type("pets"));
    confirm(&mut ui);
    ui.wait("the refusal", |ui| {
        ui.window
            .read_with(&ui.cx, |w, _| w.create_dialog_open() && !w.create_running())
    });
    assert!(is_open(&ui));
    ui.keys("escape");
    assert!(!is_open(&ui));
}

#[gpui_kit::test]
fn tables_are_imported_and_copied(cx: &mut TestAppContext) {
    use phpr_db::Object;
    let mut ui = Ui::start(cx, "transfer", "<?php\n", Settings::default(), true);
    let window = ui.window.clone();
    let database = ui.window.read_with(&ui.cx, |w, _| w.database.clone());
    let file = ui.dir.join("transfer.sqlite");
    rusqlite::Connection::open(&file)
        .unwrap()
        .execute_batch(
            "CREATE TABLE person (id INTEGER PRIMARY KEY, name TEXT);
             INSERT INTO person (name) VALUES ('Ann'), ('Bob, Jr.');",
        )
        .unwrap();
    ui.cx.update(|w, cx| {
        window.update(cx, |this, cx| {
            this.new_data_source(phpr_db::Kind::Sqlite, w, cx);
            if let Some(dialog) = &mut this.data_source_dialog {
                dialog.set("name", "Transfer");
                dialog.set("database", &file.to_string_lossy());
            }
            this.save_data_source(w, cx);
        });
    });
    let id = database
        .read_with(&ui.cx, |v, _| v.selected().map(str::to_owned))
        .unwrap();
    let count = |table: &str| -> i64 {
        rusqlite::Connection::open(&file)
            .unwrap()
            .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
                row.get(0)
            })
            .unwrap()
    };

    // A CSV file is imported after the dialog showed how its columns match.
    let csv = ui.dir.join("people.csv");
    std::fs::write(&csv, "NAME,id\nCid,10\n\"Dee, Dr.\",11\n,12\n").unwrap();
    ui.cx.update(|_, cx| {
        window.update(cx, |this, cx| {
            this.open_import_dialog(&id, "main", "person", csv.clone(), cx);
        });
    });
    ui.wait("the import dialog", |ui| {
        ui.window.read_with(&ui.cx, |w, _| w.import_dialog_open())
    });
    // The header was recognized: three rows, both columns match.
    assert_eq!(
        ui.window.read_with(&ui.cx, |w, _| w.import_summary()),
        Some((3, 2, true))
    );
    // Without the header every row is data and the columns go by position.
    ui.cx
        .update(|_, cx| window.update(cx, |this, _| this.import_toggle_header()));
    assert_eq!(
        ui.window.read_with(&ui.cx, |w, _| w.import_summary()),
        Some((4, 2, false))
    );
    ui.cx
        .update(|_, cx| window.update(cx, |this, _| this.import_toggle_header()));
    ui.cx
        .update(|w, cx| window.update(cx, |this, cx| this.import_confirm(w, cx)));
    ui.wait("the import", |ui| {
        ui.window.read_with(&ui.cx, |w, _| !w.import_dialog_open())
    });
    assert_eq!(count("person"), 5);
    let empty_name: Option<String> = rusqlite::Connection::open(&file)
        .unwrap()
        .query_row("SELECT name FROM person WHERE id = 12", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(empty_name, None, "an empty field is NULL");

    // A file the table refuses writes nothing and keeps the dialog.
    let bad = ui.dir.join("bad.csv");
    std::fs::write(&bad, "id,name\n20,Eve\n1,Duplicate\n").unwrap();
    ui.cx.update(|_, cx| {
        window.update(cx, |this, cx| {
            this.open_import_dialog(&id, "main", "person", bad.clone(), cx);
        });
    });
    ui.wait("the dialog", |ui| {
        ui.window.read_with(&ui.cx, |w, _| w.import_dialog_open())
    });
    ui.cx
        .update(|w, cx| window.update(cx, |this, cx| this.import_confirm(w, cx)));
    ui.wait("the refusal", |ui| {
        ui.window
            .read_with(&ui.cx, |w, _| w.import_dialog_open() && !w.import_running())
    });
    assert_eq!(count("person"), 5);
    ui.keys("escape");
    assert!(!ui.window.read_with(&ui.cx, |w, _| w.import_dialog_open()));

    // `Copy Table to...` copies the rows under another name.
    ui.cx.update(|_, cx| {
        window.update(cx, |this, cx| {
            this.open_structure_dialog(
                &id,
                StructureAction::Copy,
                Object::Table {
                    schema: "main".to_owned(),
                    table: "person".to_owned(),
                },
                cx,
            );
        });
    });
    assert_eq!(
        ui.window
            .read_with(&ui.cx, |w, _| w.structure_statements_text()),
        Some(vec![
            "CREATE TABLE \"person_copy\" AS SELECT * FROM \"person\"".to_owned()
        ])
    );
    ui.keys("enter");
    ui.wait("the copy", |ui| {
        ui.window
            .read_with(&ui.cx, |w, _| !w.structure_dialog_open())
    });
    assert_eq!(count("person_copy"), 5);

    // `Export Data` chooses the format and its options and copies the result.
    let open_export = |ui: &mut Ui| {
        let id = id.clone();
        ui.cx.update(|_, cx| {
            window.update(cx, |this, cx| {
                let query = phpr_db::TableQuery {
                    schema: "main".to_owned(),
                    table: "person".to_owned(),
                    ..phpr_db::TableQuery::default()
                };
                this.open_export_dialog(&id, query, None, cx);
            });
        });
    };
    open_export(&mut ui);
    assert_eq!(
        ui.window.read_with(&ui.cx, |w, _| w.export_choice()),
        Some((phpr_db::Format::Csv, phpr_db::ExportOptions::default()))
    );
    ui.cx.update(|_, cx| {
        window.update(cx, |this, _| {
            this.export_choose_format(phpr_db::Format::Sql);
            this.export_toggle_create();
        });
    });
    ui.cx
        .update(|w, cx| window.update(cx, |this, cx| this.export_copy(w, cx)));
    ui.wait("the export", |ui| {
        ui.window.read_with(&ui.cx, |w, _| !w.export_dialog_open())
    });
    let copied = ui.cx.read_from_clipboard().and_then(|item| item.text());
    let copied = copied.unwrap_or_default();
    assert!(copied.starts_with("CREATE TABLE person"), "{copied}");
    assert!(
        copied.contains("INSERT INTO \"person\" (\"id\", \"name\") VALUES (1, 'Ann');"),
        "{copied}"
    );
    // The choices are remembered for the data source.
    open_export(&mut ui);
    let (format, options) = ui
        .window
        .read_with(&ui.cx, |w, _| w.export_choice())
        .unwrap();
    assert_eq!(format, phpr_db::Format::Sql);
    assert!(options.sql.create_table && options.sql.inserts);
    // Neither data nor structure is refused and keeps the dialog.
    ui.cx.update(|w, cx| {
        window.update(cx, |this, cx| {
            this.export_toggle_create();
            this.export_toggle_inserts();
            this.export_copy(w, cx);
        });
    });
    assert!(
        ui.window
            .read_with(&ui.cx, |w, _| w.export_dialog_open() && !w.export_running())
    );
    ui.keys("escape");
    assert!(!ui.window.read_with(&ui.cx, |w, _| w.export_dialog_open()));
}

#[gpui_kit::test]
fn the_introspection_level_limits_what_the_tree_reads_and_diagnostics_tell_how_it_went(
    cx: &mut TestAppContext,
) {
    let mut ui = Ui::start(cx, "levels", "<?php\n", Settings::default(), true);
    let window = ui.window.clone();
    let database = ui.window.read_with(&ui.cx, |w, _| w.database.clone());
    let file = ui.dir.join("levels.sqlite");
    rusqlite::Connection::open(&file)
        .unwrap()
        .execute_batch(
            "CREATE TABLE customer (id INTEGER PRIMARY KEY, email TEXT NOT NULL);
             CREATE INDEX customer_email ON customer (email);",
        )
        .unwrap();
    ui.cx.update(|w, cx| {
        window.update(cx, |this, cx| {
            this.new_data_source(phpr_db::Kind::Sqlite, w, cx);
            if let Some(dialog) = &mut this.data_source_dialog {
                dialog.set("name", "Levels");
                dialog.set("database", &file.to_string_lossy());
            }
            this.save_data_source(w, cx);
        });
    });
    let id = database
        .read_with(&ui.cx, |v, _| v.selected().map(str::to_owned))
        .unwrap();
    let visible = |ui: &Ui| database.read_with(&ui.cx, |v, _| v.visible());
    let open = |ui: &mut Ui, label: &str| {
        let label = label.to_owned();
        ui.cx.update(|_, cx| {
            database.update(cx, |v, cx| {
                v.select_label(&label, cx);
                v.toggle_selected(cx);
            });
        });
    };
    open(&mut ui, "Levels");
    ui.wait("the schemas", |ui| {
        visible(ui).contains(&"  main".to_owned())
    });
    open(&mut ui, "main");
    open(&mut ui, "tables");
    ui.wait("the tables", |ui| {
        visible(ui).contains(&"      customer".to_owned())
    });
    open(&mut ui, "customer");
    ui.wait("everything", |ui| {
        visible(ui).contains(&"        indexes".to_owned())
    });
    let all = visible(&ui);
    assert!(
        all.contains(&"        columns".to_owned()) && all.contains(&"        keys".to_owned())
    );
    // How the reads went.
    let statistics = database.read_with(&ui.cx, |v, _| v.statistics(&id));
    assert!(statistics.contains("reads in"), "{statistics}");
    assert!(database.read_with(&ui.cx, |v, _| v.errors(&id)).is_empty());

    // Level 2: the columns, no keys and indexes.
    ui.cx.update(|_, cx| {
        window.update(cx, |this, cx| {
            this.perform_database_setting(&id, "PHPR.DataSource.Level2", cx);
        });
    });
    ui.wait("the columns", |ui| {
        let rows = visible(ui);
        rows.contains(&"        columns".to_owned())
            && !rows.contains(&"        keys".to_owned())
            && !rows.contains(&"        indexes".to_owned())
    });
    // Level 1: a table has nothing below it.
    ui.cx.update(|_, cx| {
        window.update(cx, |this, cx| {
            this.perform_database_setting(&id, "PHPR.DataSource.Level1", cx);
        });
    });
    ui.wait("the names", |ui| {
        let rows = visible(ui);
        rows.contains(&"      customer".to_owned()) && !rows.contains(&"        columns".to_owned())
    });
    // The level is kept with the data source.
    let key = ui
        .window
        .read_with(&ui.cx, |w, cx| w.data_source_key(cx))
        .unwrap();
    let saved = ui
        .window
        .read_with(&ui.cx, |w, _| w.session.data_sources(&key));
    assert_eq!(saved[0].introspection, phpr_db::IntrospectionLevel::Names);
}

#[gpui_kit::test]
fn a_database_is_dumped_with_its_program_and_the_output_is_in_the_run_window(
    cx: &mut TestAppContext,
) {
    let (settings, stand_in_dir) = run_stand_in("dump", false);
    let program = stand_in_dir
        .join(if cfg!(windows) { "php.cmd" } else { "php" })
        .display()
        .to_string();
    let mut ui = Ui::start(cx, "dump", "<?php\n", settings, true);
    let window = ui.window.clone();
    let database = ui.window.read_with(&ui.cx, |w, _| w.database.clone());
    let file = ui.dir.join("dump.sqlite");
    rusqlite::Connection::open(&file).unwrap();
    ui.cx.update(|w, cx| {
        window.update(cx, |this, cx| {
            this.new_data_source(phpr_db::Kind::Sqlite, w, cx);
            if let Some(dialog) = &mut this.data_source_dialog {
                dialog.set("name", "Dump");
                dialog.set("database", &file.to_string_lossy());
            }
            this.save_data_source(w, cx);
        });
    });
    let id = database
        .read_with(&ui.cx, |v, _| v.selected().map(str::to_owned))
        .unwrap();
    ui.cx.update(|_, cx| {
        window.update(cx, |this, cx| {
            this.open_tool_dialog(&id, phpr_db::ToolMode::Dump, None, cx);
        });
    });
    // Without a file there is no command; with one it is shown (without any password).
    assert!(matches!(
        ui.window.read_with(&ui.cx, |w, _| w.tool_preview()),
        Some(Err(text)) if text.contains("file")
    ));
    ui.cx.update(|_, cx| {
        window.update(cx, |this, _| {
            this.tool_type("file", r"C:\backup\dump.sql");
            this.tool_type("program", &program);
        });
    });
    let Some(Ok(preview)) = ui.window.read_with(&ui.cx, |w, _| w.tool_preview()) else {
        panic!("a command");
    };
    assert!(preview.contains(".output C:/backup/dump.sql"), "{preview}");
    assert!(preview.ends_with(" .dump"), "{preview}");
    ui.cx
        .update(|w, cx| window.update(cx, |this, cx| this.tool_run_for_test(w, cx)));
    ui.wait("the dialog to go", |ui| {
        ui.window.read_with(&ui.cx, |w, _| !w.tool_dialog_open())
    });
    wait_run(&mut ui, "the output of the program", |ui| {
        run_texts(ui).iter().any(|line| line.starts_with("args:"))
    });
    let output = run_texts(&ui).join("\n");
    assert!(output.contains(".output C:/backup/dump.sql"), "{output}");
    assert!(output.contains(".dump"), "{output}");
}

#[gpui_kit::test]
fn comparing_schemas_lists_the_choices_and_the_result(cx: &mut TestAppContext) {
    let mut ui = Ui::start(cx, "compare", "<?php\n", Settings::default(), true);
    let window = ui.window.clone();
    let database = ui.window.read_with(&ui.cx, |w, _| w.database.clone());
    let file = ui.dir.join("compare.sqlite");
    rusqlite::Connection::open(&file)
        .unwrap()
        .execute_batch("CREATE TABLE t (id INTEGER PRIMARY KEY)")
        .unwrap();
    ui.cx.update(|w, cx| {
        window.update(cx, |this, cx| {
            this.new_data_source(phpr_db::Kind::Sqlite, w, cx);
            if let Some(dialog) = &mut this.data_source_dialog {
                dialog.set("name", "Compare");
                dialog.set("database", &file.to_string_lossy());
            }
            this.save_data_source(w, cx);
        });
    });
    let id = database
        .read_with(&ui.cx, |v, _| v.selected().map(str::to_owned))
        .unwrap();
    // SQLite has one schema: there is nothing to compare with, and the dialog does not open.
    ui.cx.update(|_, cx| {
        window.update(cx, |this, cx| this.open_compare_dialog(&id, "main", cx));
    });
    assert!(!ui.window.read_with(&ui.cx, |w, _| w.compare_dialog_open()));
    // A server lists schemas; choosing one compares them (here: the same file twice).
    ui.cx.update(|_, cx| {
        window.update(cx, |this, cx| {
            this.compare_offer(&id, "main", &["main"], cx);
        });
    });
    assert_eq!(
        ui.window.read_with(&ui.cx, |w, _| w.compare_choices()),
        Some(vec!["main".to_owned()])
    );
    ui.keys("enter");
    ui.wait("the comparison", |ui| {
        ui.window
            .read_with(&ui.cx, |w, _| w.compare_result().is_some())
    });
    assert_eq!(
        ui.window.read_with(&ui.cx, |w, _| w.compare_result()),
        Some((Vec::new(), String::new()))
    );
    ui.keys("escape");
    assert!(!ui.window.read_with(&ui.cx, |w, _| w.compare_dialog_open()));
}

#[gpui_kit::test]
fn a_schema_is_shown_as_a_diagram_with_its_foreign_keys(cx: &mut TestAppContext) {
    let mut ui = Ui::start(cx, "diagram", "<?php\n", Settings::default(), true);
    let window = ui.window.clone();
    let database = ui.window.read_with(&ui.cx, |w, _| w.database.clone());
    let file = ui.dir.join("diagram.sqlite");
    rusqlite::Connection::open(&file)
        .unwrap()
        .execute_batch(
            "CREATE TABLE customer (id INTEGER PRIMARY KEY, email TEXT);
             CREATE TABLE orders (id INTEGER PRIMARY KEY, customer_id INTEGER REFERENCES customer (id));
             CREATE TABLE unrelated (id INTEGER PRIMARY KEY);",
        )
        .unwrap();
    ui.cx.update(|w, cx| {
        window.update(cx, |this, cx| {
            this.new_data_source(phpr_db::Kind::Sqlite, w, cx);
            if let Some(dialog) = &mut this.data_source_dialog {
                dialog.set("name", "Diagram");
                dialog.set("database", &file.to_string_lossy());
            }
            this.save_data_source(w, cx);
        });
    });
    let id = database
        .read_with(&ui.cx, |v, _| v.selected().map(str::to_owned))
        .unwrap();
    let view = |ui: &Ui| ui.window.read_with(&ui.cx, |w, _| w.diagram_view());
    ui.cx.update(|w, cx| {
        window.update(cx, |this, cx| this.show_diagram(&id, "main", None, w, cx));
    });
    ui.wait("the diagram", |ui| view(ui).is_some());
    let shown = view(&ui).unwrap();
    assert_eq!(
        shown.read_with(&ui.cx, |v, _| v.box_names()),
        ["customer", "orders", "unrelated"]
    );
    assert_eq!(shown.read_with(&ui.cx, |v, _| v.link_count()), 1);
    // Zooming stays within limits.
    ui.cx.update(|_, cx| {
        shown.update(cx, |v, cx| {
            v.zoom_by(true, cx);
            v.zoom_by(true, cx);
        });
    });
    assert!(shown.read_with(&ui.cx, |v, _| v.zoom()) > 1.5);
    ui.cx.update(|_, cx| {
        shown.update(cx, |v, cx| {
            for _ in 0..20 {
                v.zoom_by(false, cx);
            }
        });
    });
    assert!(shown.read_with(&ui.cx, |v, _| v.zoom()) >= 0.4);
    ui.cx
        .update(|w, cx| window.update(cx, |this, cx| this.close_diagram(w, cx)));
    assert!(view(&ui).is_none());

    // One table and the tables it is linked with.
    ui.cx.update(|w, cx| {
        window.update(cx, |this, cx| {
            this.show_diagram(&id, "main", Some("orders".to_owned()), w, cx);
        });
    });
    ui.wait("the focused diagram", |ui| view(ui).is_some());
    assert_eq!(
        view(&ui).unwrap().read_with(&ui.cx, |v, _| v.box_names()),
        ["customer", "orders"]
    );
}

#[gpui_kit::test]
fn the_log_lists_commits_and_an_annotation_click_selects_its_commit(cx: &mut TestAppContext) {
    let mut ui = Ui::start(
        cx,
        "git log",
        "one\ntwo\nthree\n",
        Settings::default(),
        true,
    );
    let dir = ui.dir.clone();
    let file = dir.join("test.php");
    git(&dir, &["init", "-q", "-b", "main"]);
    git(&dir, &["add", "test.php"]);
    git(&dir, &["commit", "-qm", "First version"]);
    std::fs::write(&file, "one\nTWO\nthree\n").unwrap();
    git(
        &dir,
        &["-c", "user.name=Bob", "commit", "-qam", "Change two"],
    );
    std::fs::write(dir.join("other.php"), "x\n").unwrap();
    git(&dir, &["add", "other.php"]);
    git(&dir, &["commit", "-qm", "Add another file"]);
    let window = ui.window.clone();
    ui.cx
        .update(|w, cx| window.update(cx, |this, cx| this.open_file(&file, w, cx)));
    ui.wait("the repository", |ui| {
        ui.cx.executor().advance_clock(Duration::from_secs(11));
        ui.window.read_with(&ui.cx, |w, _| w.repository.is_some())
    });

    ui.cx
        .update(|w, cx| window.update(cx, |this, cx| this.show_log(w, cx)));
    let log = ui
        .window
        .read_with(&ui.cx, |w, _| w.git_tabs.log_view().cloned().unwrap());
    // Newest first; the newest is selected and its file is listed.
    ui.wait("the log with its diff", |ui| {
        log.read_with(&ui.cx, |l, _| l.subjects().len() == 3 && l.has_diff())
    });
    assert_eq!(
        log.read_with(&ui.cx, |l, _| l.subjects()),
        ["Add another file", "Change two", "First version"]
    );
    assert_eq!(
        log.read_with(&ui.cx, |l, _| l.changed_paths()),
        ["other.php"]
    );
    // The search narrows the list.
    ui.cx
        .update(|_, cx| log.update(cx, |l, cx| l.set_search("two", cx)));
    ui.wait("the log filtered by the search", |ui| {
        log.read_with(&ui.cx, |l, _| l.subjects() == ["Change two"])
    });
    ui.cx
        .update(|_, cx| log.update(cx, |l, cx| l.set_search("", cx)));
    ui.wait("the log without the search", |ui| {
        log.read_with(&ui.cx, |l, _| l.subjects().len() == 3)
    });

    // Annotate and click the annotation of line two: the log selects the commit of Bob.
    ui.cx.update(|w, cx| {
        window.update(cx, |this, cx| {
            this.change_tool_windows(w, cx, crate::tool_window::ToolWindows::deactivate);
        });
    });
    ui.keys("ctrl-home");
    ui.cx
        .update(|_, cx| window.update(cx, |this, cx| this.toggle_annotation(cx)));
    ui.wait("the annotation of line 2", |ui| {
        ui.window.read_with(&ui.cx, |w, cx| {
            w.active_editor()
                .is_some_and(|e| e.read(cx).blame_of(1).is_some())
        })
    });
    let expected = ui.window.read_with(&ui.cx, |w, cx| {
        w.active_editor()
            .and_then(|e| e.read(cx).blame_of(1))
            .map(|b| b.commit)
            .unwrap()
    });
    let mut at = ui.point_of(4);
    at.x = px(ui.window.read_with(&ui.cx, |w, cx| {
        w.active_editor()
            .and_then(|e| e.read(cx).annotation_left())
            .unwrap()
    }));
    ui.cx.simulate_click(at, Modifiers::default());
    ui.wait("the log to select the commit of the annotation", |ui| {
        log.read_with(&ui.cx, |l, _| {
            l.selected_id().as_deref() == Some(expected.as_str())
        })
    });
    ui.wait("the changed files of the selected commit", |ui| {
        log.read_with(&ui.cx, |l, _| l.changed_paths() == ["test.php"])
    });
}

#[gpui_kit::test]
fn breakpoints_are_toggled_by_key_and_follow_edits(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "breakpoints", "<?php\n$a;\n$b;\n");
    let on_line = |ui: &Ui, line: usize| {
        ui.window.read_with(&ui.cx, |w, cx| {
            w.active_editor().unwrap().read(cx).has_breakpoint(line)
        })
    };
    ui.keys("down ctrl-f8");
    assert!(on_line(&ui, 1));
    assert_eq!(
        ui.window
            .read_with(&ui.cx, |w, _| w.session.breakpoints().len()),
        1
    );

    // A line inserted above pushes the breakpoint down with its text.
    ui.keys("up home enter");
    assert!(on_line(&ui, 2) && !on_line(&ui, 1));

    ui.keys("down ctrl-f8");
    assert!(!on_line(&ui, 2));
    assert_eq!(
        ui.window
            .read_with(&ui.cx, |w, _| w.session.breakpoints().len()),
        0
    );
}

#[gpui_kit::test]
fn a_click_in_the_gutter_toggles_a_breakpoint(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "gutterclick", "<?php\n$a;\n$b;\n");
    let gutter = ui
        .window
        .read_with(&ui.cx, |w, cx| {
            w.active_editor().unwrap().read(cx).gutter_point_of(7)
        })
        .unwrap();
    ui.cx.simulate_click(gutter, Modifiers::default());
    ui.cx.run_until_parked();
    assert!(ui.window.read_with(&ui.cx, |w, cx| {
        w.active_editor().unwrap().read(cx).has_breakpoint(1)
    }));
    ui.cx.simulate_click(gutter, Modifiers::default());
    ui.cx.run_until_parked();
    assert!(!ui.window.read_with(&ui.cx, |w, cx| {
        w.active_editor().unwrap().read(cx).has_breakpoint(1)
    }));
}

/// Plays Xdebug for a script that stops once on line 2 of `/app/test.php`.
fn fake_xdebug(addr: std::net::SocketAddr) -> std::thread::JoinHandle<Vec<String>> {
    use std::io::{BufRead, BufReader, Write};

    fn packet(xml: &str) -> Vec<u8> {
        let mut bytes = format!("{}\0{xml}", xml.len()).into_bytes();
        bytes.push(0);
        bytes
    }
    std::thread::spawn(move || {
        let stream = std::net::TcpStream::connect(addr).unwrap();
        let mut writer = stream.try_clone().unwrap();
        let mut reader = BufReader::new(stream);
        writer
            .write_all(&packet(r#"<init xmlns="urn:debugger_protocol_v1" fileuri="file:///app/test.php" language="PHP" appid="1"><engine version="3.5.3"><![CDATA[Xdebug]]></engine></init>"#))
            .unwrap();
        let (mut seen, mut runs, mut line) = (Vec::new(), 0, 2);
        loop {
            let mut bytes = Vec::new();
            // PHPR may close the connection, for example when the connection is ignored.
            if !matches!(reader.read_until(0, &mut bytes), Ok(read) if read > 0) {
                return seen;
            }
            bytes.pop();
            let command = String::from_utf8(bytes).unwrap();
            let name = command.split(' ').next().unwrap().to_owned();
            let id = command
                .split(' ')
                .skip_while(|p| *p != "-i")
                .nth(1)
                .unwrap()
                .to_owned();
            seen.push(command.clone());
            let (attributes, body) = match name.as_str() {
                "breakpoint_set" => (r#"id="7""#, String::new()),
                "run" | "step_over" if runs < 2 && (name == "step_over" || runs == 0) => {
                    runs += 1;
                    line = if runs == 1 { 2 } else { 3 };
                    (
                        r#"status="break" reason="ok""#,
                        format!(
                            r#"<xdebug:message xmlns:xdebug="https://xdebug.org/dbgp/xdebug" filename="file:///app/test.php" lineno="{line}"/>"#
                        ),
                    )
                }
                "run" | "step_over" => (r#"status="stopping" reason="ok""#, String::new()),
                "stack_get" => (
                    "",
                    format!(
                        r#"<stack where="{{main}}" level="0" type="file" filename="file:///app/test.php" lineno="{line}"/>"#
                    ),
                ),
                "context_get" if command.contains("-c 1") => (
                    r#"context="1""#,
                    r#"<property name="$_GET" fullname="$_GET" type="array" children="0" numchildren="0"/><property name="$_SERVER" fullname="$_SERVER" type="array" children="1" numchildren="64"/>"#.to_owned(),
                ),
                "property_get" if command.contains("-n $_SESSION") => (
                    "",
                    r#"<property name="$_SESSION" fullname="$_SESSION" type="array" children="1" numchildren="1"><property name="cart" fullname="$_SESSION[&quot;cart&quot;]" type="int"><![CDATA[3]]></property></property>"#.to_owned(),
                ),
                "context_get" => (
                    r#"context="0""#,
                    format!(
                        r#"<property name="$line" fullname="$line" type="int"><![CDATA[{line}]]></property><property name="$cart" fullname="$cart" type="object" classname="App\Cart" children="1" numchildren="1"/>"#
                    ),
                ),
                "eval" if command.ends_with(" -- Ym9vbQ==") => (
                    r#"status="break" reason="ok""#,
                    r#"<error code="206"><message><![CDATA[error evaluating code: boom]]></message></error>"#.to_owned(),
                ),
                "eval" => (
                    "",
                    r#"<property type="int"><![CDATA[42]]></property>"#.to_owned(),
                ),
                "property_get" if command.contains("-n $a ") => (
                    "",
                    r#"<property name="$a" fullname="$a" type="int"><![CDATA[42]]></property>"#.to_owned(),
                ),
                "property_get" => (
                    "",
                    r#"<property name="$cart" fullname="$cart" type="object" classname="App\Cart" children="1" numchildren="1"><property name="limit" fullname="$cart-&gt;limit" type="int"><![CDATA[10]]></property></property>"#.to_owned(),
                ),
                _ => {
                    return seen;
                }
            };
            let xml = format!(
                r#"<response xmlns="urn:debugger_protocol_v1" command="{name}" transaction_id="{id}" {attributes}>{body}</response>"#
            );
            if writer.write_all(&packet(&xml)).is_err() {
                return seen;
            }
        }
    })
}

#[gpui_kit::test]
fn a_debug_session_stops_at_a_breakpoint_and_resumes(cx: &mut TestAppContext) {
    let mut ui = Ui::start(
        cx,
        "debugsession",
        "<?php\n$a;\n$b;\n",
        Settings::default(),
        true,
    );
    let file = ui.dir.join("test.php");
    let mapped = ui.dir.to_string_lossy().into_owned();
    ui.window.update_in(&mut ui.cx, |w, window, cx| {
        w.session.set_breakpoints(vec![phpr_settings::Breakpoint {
            path: file.to_string_lossy().into_owned(),
            line: 1,
        }]);
        w.session.set_path_mappings(
            mapped.clone(),
            vec![phpr_settings::PathMapping {
                server: "/app".to_owned(),
                local: mapped.clone(),
            }],
        );
        w.debugging.address = Some("127.0.0.1:0".parse().unwrap());
        w.toggle_listening(window, cx);
    });
    let addr = ui.window.read_with(&ui.cx, |w, _| {
        w.debugging.listener.as_ref().unwrap().local_addr()
    });
    let xdebug = fake_xdebug(addr);

    // The polling timer needs the test clock to move.
    let tick = |ui: &mut Ui, done: &dyn Fn(&Ui) -> bool| {
        let end = Instant::now() + Duration::from_secs(10);
        while !done(ui) {
            ui.cx.executor().advance_clock(Duration::from_millis(60));
            ui.cx.run_until_parked();
            assert!(Instant::now() < end, "timed out waiting for the debugger");
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    tick(&mut ui, &|ui| {
        ui.window.read_with(&ui.cx, |w, cx| {
            w.active_editor()
                .is_some_and(|e| e.read(cx).execution_line() == Some(1))
        })
    });
    let status = ui.window.read_with(&ui.cx, |w, _| w.debugging.status());
    assert_eq!(status.as_deref(), Some("Debugging: test.php:2"));

    ui.window
        .update_in(&mut ui.cx, |w, _, cx| w.resume_debugging(cx));
    tick(&mut ui, &|ui| {
        ui.window
            .read_with(&ui.cx, |w, _| w.debugging.session.is_none())
    });
    assert!(ui.window.read_with(&ui.cx, |w, cx| {
        w.active_editor()
            .unwrap()
            .read(cx)
            .execution_line()
            .is_none()
    }));
    let seen = xdebug.join().unwrap();
    assert!(
        seen.iter().any(|c| c.starts_with("breakpoint_set")
            && c.contains("-t line -f file:///app/test.php -n 2")),
        "{seen:?}"
    );
}

#[gpui_kit::test]
fn the_debug_window_shows_the_stack_and_variables_and_steps(cx: &mut TestAppContext) {
    let mut ui = Ui::start(
        cx,
        "debugwindow",
        "<?php
$a;
$b;
",
        Settings::default(),
        true,
    );
    let file = ui.dir.join("test.php");
    let mapped = ui.dir.to_string_lossy().into_owned();
    ui.window.update_in(&mut ui.cx, |w, window, cx| {
        w.session.set_breakpoints(vec![phpr_settings::Breakpoint {
            path: file.to_string_lossy().into_owned(),
            line: 1,
        }]);
        w.session.set_path_mappings(
            mapped.clone(),
            vec![phpr_settings::PathMapping {
                server: "/app".to_owned(),
                local: mapped.clone(),
            }],
        );
        w.debugging.address = Some("127.0.0.1:0".parse().unwrap());
        w.toggle_listening(window, cx);
    });
    let addr = ui.window.read_with(&ui.cx, |w, _| {
        w.debugging.listener.as_ref().unwrap().local_addr()
    });
    let xdebug = fake_xdebug(addr);
    let tick = |ui: &mut Ui, done: &dyn Fn(&Ui) -> bool| {
        let end = Instant::now() + Duration::from_secs(10);
        while !done(ui) {
            ui.cx.executor().advance_clock(Duration::from_millis(60));
            ui.cx.run_until_parked();
            assert!(Instant::now() < end, "timed out waiting for the debugger");
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    let view = |ui: &Ui| {
        ui.window
            .read_with(&ui.cx, |w, cx| w.debug_view.read(cx).summary())
    };

    // The window opens with the stack and the variables of the stop.
    tick(&mut ui, &|ui| view(ui).1.len() == 4);
    let (frames, variables) = view(&ui);
    assert_eq!(frames, ["{main} test.php:2"]);
    // The locals, then the superglobals that are not empty; `$_SESSION` is asked for by name.
    assert_eq!(
        variables,
        [
            "$line = {int} 2",
            r"$cart = {App\Cart}",
            "$_SERVER = {array[64]}",
            "$_SESSION = {array[1]}"
        ]
    );
    assert!(
        ui.window
            .read_with(&ui.cx, |w, _| w.tool_windows.is_visible("Debug"))
    );

    // F8 steps to the next line; the execution line and the variables follow.
    ui.keys("f8");
    tick(&mut ui, &|ui| {
        view(ui).1.first().is_some_and(|v| v == "$line = {int} 3")
    });
    assert!(ui.window.read_with(&ui.cx, |w, cx| {
        w.active_editor().unwrap().read(cx).execution_line() == Some(2)
    }));

    // F9 runs to the end.
    ui.keys("f9");
    tick(&mut ui, &|ui| {
        ui.window
            .read_with(&ui.cx, |w, _| w.debugging.session.is_none())
    });
    assert_eq!(view(&ui).0.len(), 0);
    let seen = xdebug.join().unwrap();
    assert!(seen.iter().any(|c| c.starts_with("step_over")), "{seen:?}");
}

#[gpui_kit::test]
fn expressions_are_evaluated_and_watched(cx: &mut TestAppContext) {
    use crate::evaluate_dialog::EvaluateMode;

    let mut ui = Ui::start(
        cx,
        "evaluate",
        "<?php
$a;
$b;
",
        Settings::default(),
        true,
    );
    let file = ui.dir.join("test.php");
    let mapped = ui.dir.to_string_lossy().into_owned();
    ui.window.update_in(&mut ui.cx, |w, window, cx| {
        w.session.set_breakpoints(vec![phpr_settings::Breakpoint {
            path: file.to_string_lossy().into_owned(),
            line: 1,
        }]);
        w.session.set_path_mappings(
            mapped.clone(),
            vec![phpr_settings::PathMapping {
                server: "/app".to_owned(),
                local: mapped.clone(),
            }],
        );
        w.debugging.address = Some("127.0.0.1:0".parse().unwrap());
        w.toggle_listening(window, cx);
    });
    let addr = ui.window.read_with(&ui.cx, |w, _| {
        w.debugging.listener.as_ref().unwrap().local_addr()
    });
    let xdebug = fake_xdebug(addr);
    let tick = |ui: &mut Ui, done: &dyn Fn(&Ui) -> bool| {
        let end = Instant::now() + Duration::from_secs(10);
        while !done(ui) {
            ui.cx.executor().advance_clock(Duration::from_millis(60));
            ui.cx.run_until_parked();
            assert!(Instant::now() < end, "timed out waiting for the debugger");
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    tick(&mut ui, &|ui| {
        ui.window.read_with(&ui.cx, |w, _| w.debugging.paused)
    });
    let dialog_lines = |ui: &Ui| {
        ui.window.read_with(&ui.cx, |w, cx| {
            w.evaluate_dialog
                .as_ref()
                .map(|d| d.read(cx).result_lines())
        })
    };

    // Alt+F8 opens the dialog; Enter runs the expression in the stopped script.
    ui.keys("alt-f8");
    assert!(dialog_lines(&ui).is_some(), "the dialog is open");
    ui.window.update(&mut ui.cx, |w, cx| {
        w.evaluate_dialog
            .as_ref()
            .unwrap()
            .update(cx, |d, _| d.type_text("$line + 40"));
    });
    ui.keys("enter");
    tick(&mut ui, &|ui| {
        dialog_lines(ui).is_some_and(|lines| !lines.is_empty())
    });
    assert_eq!(
        dialog_lines(&ui),
        Some(vec!["$line + 40 = {int} 42".to_owned()])
    );

    // An error of the expression is shown, and the session goes on.
    ui.keys("escape");
    assert!(dialog_lines(&ui).is_none(), "Escape closes the dialog");
    ui.keys("alt-f8");
    ui.window.update(&mut ui.cx, |w, cx| {
        w.evaluate_dialog
            .as_ref()
            .unwrap()
            .update(cx, |d, _| d.type_text("boom"));
    });
    ui.keys("enter");
    tick(&mut ui, &|ui| {
        dialog_lines(ui).is_some_and(|lines| !lines.is_empty())
    });
    assert_eq!(
        dialog_lines(&ui),
        Some(vec!["error evaluating code: boom".to_owned()])
    );
    ui.keys("escape");
    assert!(
        ui.window
            .read_with(&ui.cx, |w, _| w.debugging.session.is_some())
    );

    // A watch is saved with the project and evaluated at the stop.
    ui.window.update_in(&mut ui.cx, |w, window, cx| {
        w.open_evaluate_dialog(EvaluateMode::AddWatch, window, cx);
        w.evaluate_dialog
            .as_ref()
            .unwrap()
            .update(cx, |d, _| d.type_text("$line * 2"));
    });
    ui.keys("enter");
    let summary = |ui: &Ui| {
        ui.window
            .read_with(&ui.cx, |w, cx| w.debug_view.read(cx).watch_summary())
    };
    tick(&mut ui, &|ui| summary(ui) == ["$line * 2 = {int} 42"]);
    let key = ui.dir.to_string_lossy().into_owned();
    assert_eq!(
        ui.window.read_with(&ui.cx, |w, _| w.session.watches(&key)),
        ["$line * 2"]
    );
    assert!(
        dialog_lines(&ui).is_none(),
        "adding a watch closes the dialog"
    );

    ui.window.update(&mut ui.cx, |w, cx| w.remove_watch(0, cx));
    assert!(summary(&ui).is_empty());
    assert!(
        ui.window
            .read_with(&ui.cx, |w, _| w.session.watches(&key).is_empty())
    );

    // The value of a variable shows when the mouse rests on it, and goes when it leaves.
    let popup = |ui: &Ui| {
        ui.window.read_with(&ui.cx, |w, _| {
            w.debugging.value_popup.as_ref().map(|p| p.text())
        })
    };
    let on_variable = ui.point_of(7);
    ui.cx
        .simulate_mouse_move(on_variable, None::<MouseButton>, Modifiers::default());
    tick(&mut ui, &|ui| popup(ui).is_some());
    assert_eq!(popup(&ui), Some(vec!["$a = {int} 42".to_owned()]));
    // Still in the editor, but on no variable.
    let mut on_nothing = ui.point_of(7);
    on_nothing.x += px(300.0);
    ui.cx
        .simulate_mouse_move(on_nothing, None::<MouseButton>, Modifiers::default());
    ui.cx.run_until_parked();
    assert_eq!(popup(&ui), None);
    // Resting on the variable again shows it again; leaving the editor hides it.
    ui.cx
        .simulate_mouse_move(on_variable, None::<MouseButton>, Modifiers::default());
    tick(&mut ui, &|ui| popup(ui).is_some());
    let mut outside = ui.point_of(7);
    outside.x -= px(600.0);
    ui.cx
        .simulate_mouse_move(outside, None::<MouseButton>, Modifiers::default());
    ui.cx.run_until_parked();
    assert_eq!(popup(&ui), None);

    ui.keys("f9");
    tick(&mut ui, &|ui| {
        ui.window
            .read_with(&ui.cx, |w, _| w.debugging.session.is_none())
    });
    xdebug.join().unwrap();
}

/// Runs the window until `done`, moving the clock the polling timers wait for.
fn run_until(ui: &mut Ui, done: &dyn Fn(&Ui) -> bool) {
    let end = Instant::now() + Duration::from_secs(10);
    while !done(ui) {
        ui.cx.executor().advance_clock(Duration::from_millis(60));
        ui.cx.run_until_parked();
        assert!(Instant::now() < end, "timed out waiting for the window");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// A project window that listens on a free port, with a breakpoint on line 2 of `test.php`, and
/// a fake Xdebug that has not connected yet.
fn listening_project(
    cx: &mut TestAppContext,
    name: &str,
    mappings: bool,
) -> (Ui, std::net::SocketAddr) {
    let mut ui = Ui::start(
        cx,
        name,
        "<?php
$a;
$b;
",
        Settings::default(),
        true,
    );
    let file = ui.dir.join("test.php");
    let key = ui.dir.to_string_lossy().into_owned();
    ui.wait("the file index", |ui| {
        ui.window.read_with(&ui.cx, |w, _| {
            w.file_index.as_ref().is_some_and(|i| i.is_ready())
        })
    });
    ui.window.update_in(&mut ui.cx, |w, window, cx| {
        w.session.set_breakpoints(vec![phpr_settings::Breakpoint {
            path: file.to_string_lossy().into_owned(),
            line: 1,
        }]);
        if mappings {
            w.session.set_path_mappings(
                key.clone(),
                vec![phpr_settings::PathMapping {
                    server: "/app".to_owned(),
                    local: key.clone(),
                }],
            );
        }
        w.debugging.address = Some("127.0.0.1:0".parse().unwrap());
        w.toggle_listening(window, cx);
    });
    let addr = ui.window.read_with(&ui.cx, |w, _| {
        w.debugging.listener.as_ref().unwrap().local_addr()
    });
    (ui, addr)
}

fn asking(ui: &Ui) -> bool {
    ui.window
        .read_with(&ui.cx, |w, _| w.incoming_dialog.is_some())
}

#[gpui_kit::test]
fn a_connection_without_a_mapping_is_asked_about_and_accepted(cx: &mut TestAppContext) {
    let (mut ui, addr) = listening_project(cx, "incomingaccept", false);
    let xdebug = fake_xdebug(addr);
    run_until(&mut ui, &asking);

    // The dialog says what connected and offers the project's files of that name.
    let file = ui.dir.join("test.php");
    let (details, candidates) = ui.window.read_with(&ui.cx, |w, cx| {
        let dialog = w.incoming_dialog.as_ref().unwrap().read(cx);
        (dialog.details().clone(), dialog.candidates())
    });
    assert_eq!(details.server_file, "/app/test.php");
    assert_eq!(candidates, [file]);
    assert!(
        ui.window
            .read_with(&ui.cx, |w, _| w.debugging.session.is_none()),
        "nothing runs before the answer"
    );

    // Enter accepts: the mapping is saved and the script stops at the breakpoint.
    ui.keys("enter");
    run_until(&mut ui, &|ui| {
        ui.window.read_with(&ui.cx, |w, _| w.debugging.paused)
    });
    let key = ui.dir.to_string_lossy().into_owned();
    let saved = ui
        .window
        .read_with(&ui.cx, |w, _| w.session.path_mappings(&key));
    assert_eq!(
        saved,
        [phpr_settings::PathMapping {
            server: "/app".to_owned(),
            local: key.clone()
        }]
    );
    assert!(!asking(&ui));
    ui.keys("f9");
    run_until(&mut ui, &|ui| {
        ui.window
            .read_with(&ui.cx, |w, _| w.debugging.session.is_none())
    });
    xdebug.join().unwrap();
}

#[gpui_kit::test]
fn ignoring_a_connection_closes_it_and_remembers_nothing(cx: &mut TestAppContext) {
    let (mut ui, addr) = listening_project(cx, "incomingignore", false);
    let xdebug = fake_xdebug(addr);
    run_until(&mut ui, &asking);
    ui.keys("escape");
    assert!(!asking(&ui));
    assert!(
        ui.window
            .read_with(&ui.cx, |w, _| w.debugging.session.is_none())
    );
    let key = ui.dir.to_string_lossy().into_owned();
    assert!(
        ui.window
            .read_with(&ui.cx, |w, _| w.session.path_mappings(&key).is_empty())
    );
    assert!(
        ui.window.read_with(&ui.cx, |w, _| w.is_listening()),
        "listening goes on"
    );
    let seen = xdebug.join().unwrap();
    assert!(!seen.iter().any(|c| c.starts_with("run")), "{seen:?}");
}

#[gpui_kit::test]
fn disable_debug_listening_closes_the_connection_and_stops_listening(cx: &mut TestAppContext) {
    use crate::incoming_dialog::IncomingDialogEvent;

    let (mut ui, addr) = listening_project(cx, "incomingdisable", false);
    let xdebug = fake_xdebug(addr);
    run_until(&mut ui, &asking);
    ui.window.update(&mut ui.cx, |w, cx| {
        w.incoming_dialog
            .as_ref()
            .unwrap()
            .update(cx, |_, cx| cx.emit(IncomingDialogEvent::DisableListening));
    });
    ui.cx.run_until_parked();
    assert!(!asking(&ui));
    assert!(!ui.window.read_with(&ui.cx, |w, _| w.is_listening()));
    xdebug.join().unwrap();
}

#[gpui_kit::test]
fn the_path_mappings_can_be_looked_at_and_removed(cx: &mut TestAppContext) {
    let (mut ui, _addr) = listening_project(cx, "mappingsdialog", true);
    let key = ui.dir.to_string_lossy().into_owned();
    ui.window.update_in(&mut ui.cx, |w, window, cx| {
        w.open_mappings_dialog(window, cx)
    });
    let shown = |ui: &Ui| {
        ui.window.read_with(&ui.cx, |w, cx| {
            w.mappings_dialog
                .as_ref()
                .map(|d| d.read(cx).mappings().to_vec())
        })
    };
    assert_eq!(shown(&ui), Some(vec![("/app".to_owned(), key.clone())]));
    ui.window.update(&mut ui.cx, |w, cx| {
        w.mappings_dialog
            .as_ref()
            .unwrap()
            .update(cx, |d, cx| d.remove(0, cx));
    });
    ui.cx.run_until_parked();
    assert_eq!(shown(&ui), Some(Vec::new()));
    assert!(
        ui.window
            .read_with(&ui.cx, |w, _| w.session.path_mappings(&key).is_empty())
    );
    ui.keys("escape");
    assert_eq!(shown(&ui), None);
}

#[gpui_kit::test]
fn the_evaluate_bar_evaluates_adds_watches_and_edits_them(cx: &mut TestAppContext) {
    let (mut ui, addr) = listening_project(cx, "evaluatebar", true);
    let xdebug = fake_xdebug(addr);
    run_until(&mut ui, &|ui| {
        ui.window.read_with(&ui.cx, |w, _| w.debugging.paused)
    });
    let key = ui.dir.to_string_lossy().into_owned();
    let result = |ui: &Ui| {
        ui.window
            .read_with(&ui.cx, |w, cx| w.debug_view.read(cx).result_summary())
    };
    let watches = |ui: &Ui| {
        ui.window
            .read_with(&ui.cx, |w, cx| w.debug_view.read(cx).watch_summary())
    };

    // A click into the bar gives the view the keyboard; `Enter` evaluates, the result is the
    // first line of the list.
    let view = ui.window.read_with(&ui.cx, |w, _| w.debug_view.clone());
    ui.cx
        .update(|window, cx| view.update(cx, |v, cx| v.click_bar(window, cx)));
    ui.cx.run_until_parked();
    assert!(
        ui.window
            .read_with(&ui.cx, |w, cx| w.debug_view.read(cx).bar_is_active())
    );
    ui.cx
        .update(|_, cx| view.update(cx, |v, _| v.type_into_bar("$line + 40")));
    ui.keys("enter");
    run_until(&mut ui, &|ui| result(ui).is_some());
    assert_eq!(result(&ui).as_deref(), Some("result = {int} 42"));

    // `Ctrl+Shift+Enter` adds the text as a watch and empties the bar.
    ui.keys("ctrl-shift-enter");
    run_until(&mut ui, &|ui| watches(ui) == ["$line + 40 = {int} 42"]);
    assert_eq!(
        ui.window.read_with(&ui.cx, |w, _| w.session.watches(&key)),
        ["$line + 40"]
    );

    // A watch is edited in place: a double click, new text, `Enter`.
    ui.cx
        .update(|window, cx| view.update(cx, |v, cx| v.click_watch(0, 2, window, cx)));
    ui.window.update(&mut ui.cx, |w, cx| {
        w.debug_view.update(cx, |v, _| v.type_into_bar("$a"));
    });
    ui.keys("enter");
    run_until(&mut ui, &|ui| watches(ui) == ["$a = {int} 42"]);
    assert_eq!(
        ui.window.read_with(&ui.cx, |w, _| w.session.watches(&key)),
        ["$a"]
    );

    // `Delete` removes the chosen watch.
    ui.cx
        .update(|window, cx| view.update(cx, |v, cx| v.click_watch(0, 1, window, cx)));
    ui.cx.run_until_parked();
    ui.keys("delete");
    ui.cx.run_until_parked();
    assert!(watches(&ui).is_empty());
    assert!(
        ui.window
            .read_with(&ui.cx, |w, _| w.session.watches(&key).is_empty())
    );

    // Add to Watches on a variable of the list; Copy Value puts its value on the clipboard.
    ui.cx
        .update(|_, cx| view.update(cx, |v, cx| v.variable_menu(0, true, cx)));
    run_until(&mut ui, &|ui| !watches(ui).is_empty());
    assert_eq!(
        ui.window.read_with(&ui.cx, |w, _| w.session.watches(&key)),
        ["$line"]
    );
    ui.cx
        .update(|_, cx| view.update(cx, |v, cx| v.variable_menu(0, false, cx)));
    let copied = ui.cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(
        copied.as_deref(),
        Some("2"),
        "the value of $line, without its type"
    );

    ui.keys("f9");
    run_until(&mut ui, &|ui| {
        ui.window
            .read_with(&ui.cx, |w, _| w.debugging.session.is_none())
    });
    xdebug.join().unwrap();
}

#[gpui_kit::test]
fn accepting_a_side_lists_the_file_as_committable_at_once(cx: &mut TestAppContext) {
    let mut ui = Ui::start(cx, "accept side", "base\n", Settings::default(), true);
    let dir = ui.dir.clone();
    let file = dir.join("test.php");
    git(&dir, &["init", "-q", "-b", "main"]);
    for (key, value) in [("user.name", "t"), ("user.email", "t@example.com")] {
        git(&dir, &["config", key, value]);
    }
    git(&dir, &["add", "test.php"]);
    git(&dir, &["commit", "-qm", "base"]);
    git(&dir, &["switch", "-qc", "topic"]);
    std::fs::write(&file, "topic\n").unwrap();
    git(&dir, &["commit", "-qam", "topic"]);
    git(&dir, &["switch", "-q", "main"]);
    std::fs::write(&file, "main\n").unwrap();
    git(&dir, &["commit", "-qam", "main"]);
    merge_into_a_conflict(&dir, "topic");
    let window = ui.window.clone();
    ui.wait("the repository", |ui| {
        ui.cx.executor().advance_clock(Duration::from_secs(11));
        ui.window.read_with(&ui.cx, |w, _| w.repository.is_some())
    });
    let commit = ui.window.read_with(&ui.cx, |w, _| w.commit.clone());
    ui.wait("the conflict in the Commit window", |ui| {
        ui.cx.executor().advance_clock(Duration::from_secs(11));
        commit.read_with(&ui.cx, |v, _| v.changes_count() == 1)
    });
    assert_eq!(
        commit.read_with(&ui.cx, |v, _| v.committable_count()),
        0,
        "a conflict cannot be checked"
    );
    ui.cx.update(|_, cx| {
        window.update(cx, |this, cx| {
            this.accept_conflict("test.php".to_owned(), phpr_vcs::Side::Theirs, cx);
        });
    });
    // No clock advance: the status is read right after the resolution.
    ui.wait("the resolved file in the Commit window", |ui| {
        commit.read_with(&ui.cx, |v, _| v.committable_count() == 1)
    });
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "topic\n");
}

/// A right click in the shown terminal.
fn right_click_terminal(ui: &mut Ui) {
    let view = ui
        .window
        .read_with(&ui.cx, |w, _| {
            w.terminals.active().map(|tab| tab.view.clone())
        })
        .unwrap();
    ui.cx.update(|_, cx| {
        view.update(cx, |_, cx| {
            cx.emit(crate::terminal_view::TerminalEvent::ContextMenu(
                Point::default(),
            ));
        });
    });
}

#[gpui_kit::test]
fn a_file_link_of_the_terminal_opens_the_file_at_the_line(cx: &mut TestAppContext) {
    let mut ui = Ui::open(
        cx,
        "terminal-link",
        "<?php
",
    );
    std::fs::write(
        ui.dir.join("other.php"),
        "<?php
a();
b();
",
    )
    .unwrap();
    ui.keys("alt-f12");
    let view = ui
        .window
        .read_with(&ui.cx, |w, _| {
            w.terminals.active().map(|tab| tab.view.clone())
        })
        .unwrap();
    let target = crate::terminal_links::Target::File {
        path: ui.dir.join("other.php"),
        line: 3,
        column: Some(1),
    };
    ui.cx.update(|_, cx| {
        view.update(cx, |_, cx| {
            cx.emit(crate::terminal_view::TerminalEvent::OpenLink(target));
        });
    });
    ui.wait("the file at the line", |ui| {
        ui.window.read_with(&ui.cx, |w, cx| {
            w.active_editor().is_some_and(|e| {
                let e = e.read(cx);
                e.path().is_some_and(|p| p.ends_with("other.php")) && e.caret_position().line == 2
            })
        })
    });
}

/// Chooses an entry of the open context menu.
fn choose_in_context_menu(ui: &mut Ui, action: &str) {
    let window = ui.window.clone();
    ui.cx.update(|w, cx| {
        window.update(cx, |this, cx| {
            this.perform_context(&phpr_keymap::ActionId::new(action), w, cx);
        });
    });
}

/// The ids of the entries of the open context menu and the ones that cannot be chosen.
fn context_menu_entries(ui: &Ui) -> Option<(Vec<String>, Vec<String>)> {
    ui.window.read_with(&ui.cx, |w, _| {
        let context = w.context_menu.as_ref()?;
        let menu = context.menu.menus.first()?;
        let ids = menu
            .items
            .iter()
            .filter_map(|item| match item {
                phpr_keymap::MenuItem::Action(id) => Some(id.as_str().to_owned()),
                _ => None,
            })
            .collect();
        let off = context
            .unavailable
            .iter()
            .map(|id| id.as_str().to_owned())
            .collect();
        Some((ids, off))
    })
}

fn terminal_scrolled(ui: &Ui) -> usize {
    ui.window.read_with(&ui.cx, |w, cx| {
        w.terminals
            .active()
            .map_or(0, |tab| tab.view.read(cx).scrolled())
    })
}

#[gpui_kit::test]
fn a_right_click_in_the_terminal_opens_its_menu_and_copy_needs_a_selection(
    cx: &mut TestAppContext,
) {
    let mut ui = Ui::start(
        cx,
        "terminal menu",
        "<?php
",
        terminal_settings(),
        true,
    );
    ui.keys("alt-f12");
    wait_for_shell(&mut ui);
    ui.type_text("echo copyme");
    ui.keys("enter");
    ui.wait("the output", |ui| {
        terminal_text(ui).matches("copyme").count() >= 2
    });

    right_click_terminal(&mut ui);
    let (entries, off) = context_menu_entries(&ui).expect("the terminal menu");
    assert_eq!(
        entries,
        [
            "Terminal.NewTab",
            "Terminal.CloseTab",
            "Terminal.CopySelectedText",
            "Terminal.Paste",
            "Terminal.SelectAll",
            "Terminal.ClearBuffer",
            "Terminal.PageUp",
            "Terminal.PageDown",
            "Terminal.LineUp",
            "Terminal.LineDown",
        ]
    );
    // Without a selection there is nothing to copy.
    assert_eq!(off, ["Terminal.CopySelectedText"]);
    // `Escape` closes the menu and keeps the terminal.
    ui.keys("escape");
    assert!(context_menu_entries(&ui).is_none());

    // `Select All` selects, then a second right click keeps the selection and allows `Copy`.
    right_click_terminal(&mut ui);
    choose_in_context_menu(&mut ui, "Terminal.SelectAll");
    assert!(context_menu_entries(&ui).is_none());
    right_click_terminal(&mut ui);
    let (_, off) = context_menu_entries(&ui).unwrap();
    assert!(off.is_empty());
    choose_in_context_menu(&mut ui, "Terminal.CopySelectedText");
    let copied = ui.cx.read_from_clipboard().and_then(|item| item.text());
    assert!(copied.is_some_and(|text| text.contains("copyme")));
}

#[gpui_kit::test]
fn the_terminal_menu_clears_scrolls_and_opens_and_closes_tabs(cx: &mut TestAppContext) {
    let mut ui = Ui::start(
        cx,
        "terminal menu 2",
        "<?php
",
        terminal_settings(),
        true,
    );
    let _view = terminal_with_history(&mut ui);
    assert_eq!(terminal_scrolled(&ui), 0);

    // Lines and pages, from the menu and by their shortcuts.
    right_click_terminal(&mut ui);
    choose_in_context_menu(&mut ui, "Terminal.LineUp");
    assert_eq!(terminal_scrolled(&ui), 1);
    ui.keys("ctrl-up");
    assert_eq!(terminal_scrolled(&ui), 2);
    ui.keys("ctrl-down");
    assert_eq!(terminal_scrolled(&ui), 1);
    right_click_terminal(&mut ui);
    choose_in_context_menu(&mut ui, "Terminal.PageUp");
    assert!(terminal_scrolled(&ui) > 10);
    right_click_terminal(&mut ui);
    choose_in_context_menu(&mut ui, "Terminal.PageDown");
    assert_eq!(terminal_scrolled(&ui), 1);

    // `Ctrl+Insert` copies the selection like the menu does.
    right_click_terminal(&mut ui);
    choose_in_context_menu(&mut ui, "Terminal.SelectAll");
    ui.keys("ctrl-insert");
    let copied = ui.cx.read_from_clipboard().and_then(|item| item.text());
    assert!(copied.is_some_and(|text| text.contains("300")));

    // `Clear Terminal` empties the scrollback and the screen.
    right_click_terminal(&mut ui);
    choose_in_context_menu(&mut ui, "Terminal.ClearBuffer");
    ui.wait("the cleared terminal", |ui| {
        let text = terminal_text(ui);
        !text.contains("300") && !text.contains("299")
    });
    assert_eq!(terminal_scrolled(&ui), 0);

    // `New Tab` and `Close Tab` do what `+` and `x` do.
    right_click_terminal(&mut ui);
    choose_in_context_menu(&mut ui, "Terminal.NewTab");
    assert_eq!(
        terminal_tabs(&ui),
        (vec!["Local".to_owned(), "Local (2)".to_owned()], 1)
    );
    right_click_terminal(&mut ui);
    choose_in_context_menu(&mut ui, "Terminal.CloseTab");
    assert_eq!(terminal_tabs(&ui), (vec!["Local".to_owned()], 0));
}

/// The shown terminal after a long output, with its prompt back.
fn terminal_with_history(ui: &mut Ui) -> Entity<crate::terminal_view::TerminalView> {
    ui.keys("alt-f12");
    wait_for_shell(ui);
    ui.type_text(if cfg!(windows) {
        "1..300; echo ('en'+'ded')"
    } else {
        "seq 1 300; echo en\"\"ded"
    });
    ui.keys("enter");
    ui.wait("the end of the long output", |ui| {
        terminal_text(ui).contains("ended")
    });
    // The prompt follows; later lines would move the view.
    settle_terminal(ui);
    ui.window
        .read_with(&ui.cx, |w, _| {
            w.terminals.active().map(|tab| tab.view.clone())
        })
        .unwrap()
}

#[gpui_kit::test]
fn the_terminal_scrollbar_shows_the_position_and_scrolls(cx: &mut TestAppContext) {
    let mut ui = Ui::start(cx, "terminal bar", "<?php\n", Settings::default(), true);
    let view = terminal_with_history(&mut ui);
    let (track, thumb) = view.read_with(&ui.cx, |v, _| (v.track(), v.thumb_geometry()));
    let (track, (top, height)) = (
        track.expect("a drawn terminal"),
        thumb.expect("a scrollback"),
    );
    // At the end of the output the thumb is at the bottom of the track.
    let track_height = f32::from(track.size.height);
    assert!((top + height - track_height).abs() < 0.5, "{top} {height}");
    let point_at = |y: f32| Point {
        x: track.right() - px(4.0),
        y: track.top() + px(y),
    };

    // Dragging the thumb to the top of the track shows the oldest line.
    ui.cx.update(|_, cx| {
        view.update(cx, |v, cx| {
            v.scrollbar_down(point_at(top + height / 2.0), cx);
            v.drag_thumb(point_at(0.0), cx);
            v.pointer_released();
        });
    });
    let (scrolled, top_now) = view.read_with(&ui.cx, |v, _| {
        (v.scrolled(), v.thumb_geometry().map(|(top, _)| top))
    });
    assert!(scrolled > 250, "{scrolled}");
    assert_eq!(top_now, Some(0.0));
    // A click in the track below the thumb scrolls a page down.
    ui.cx.update(|_, cx| {
        view.update(cx, |v, cx| {
            v.scrollbar_down(point_at(track_height - 2.0), cx)
        });
    });
    let after = view.read_with(&ui.cx, |v, _| v.scrolled());
    assert!(
        after < scrolled && scrolled - after > 5,
        "{scrolled} {after}"
    );
    // A drag that was released does not follow the mouse any more.
    ui.cx
        .update(|_, cx| view.update(cx, |v, cx| v.drag_thumb(point_at(0.0), cx)));
    assert_eq!(view.read_with(&ui.cx, |v, _| v.scrolled()), after);
}

use gpui_kit::gpui::{ScrollDelta, ScrollEvent, ScrollSource, TouchPhase};

#[gpui_kit::test]
fn the_wheel_scrolls_whole_lines_and_adds_up_small_movements(cx: &mut TestAppContext) {
    let mut ui = Ui::start(cx, "terminal wheel", "<?php\n", Settings::default(), true);
    let view = terminal_with_history(&mut ui);
    let wheel = |ui: &mut Ui, delta: ScrollDelta| {
        let event = ScrollEvent {
            position: Point::default(),
            delta,
            modifiers: Modifiers::default(),
            touch_phase: TouchPhase::Moved,
            source: ScrollSource::Pointer,
        };
        ui.cx
            .update(|_, cx| view.update(cx, |v, cx| v.wheel(&event, cx)));
    };
    // A notch is three lines.
    wheel(&mut ui, ScrollDelta::Lines(Point { x: 0.0, y: 3.0 }));
    assert_eq!(terminal_scrolled(&ui), 3);
    // A touchpad sends a few pixels at a time; none of them is lost.
    for _ in 0..4 {
        wheel(
            &mut ui,
            ScrollDelta::Pixels(Point {
                x: px(0.0),
                y: px(5.0),
            }),
        );
    }
    assert_eq!(terminal_scrolled(&ui), 4);
    wheel(&mut ui, ScrollDelta::Lines(Point { x: 0.0, y: -3.0 }));
    assert_eq!(terminal_scrolled(&ui), 1);
}

#[gpui_kit::test]
fn a_selection_dragged_above_the_terminal_scrolls_on(cx: &mut TestAppContext) {
    let mut ui = Ui::start(cx, "terminal drag", "<?php\n", Settings::default(), true);
    let view = terminal_with_history(&mut ui);
    let origin = view
        .read_with(&ui.cx, |v, _| v.grid_origin())
        .expect("a drawn grid");
    // Pressed in the last line, then dragged above the first one.
    let inside = Point {
        x: origin.x + px(20.0),
        y: origin.y + px(2.0),
    };
    let above = Point {
        x: origin.x + px(20.0),
        y: origin.y - px(40.0),
    };
    ui.cx.update(|_, cx| {
        view.update(cx, |v, cx| {
            v.mouse_down(
                Point {
                    y: origin.y + px(5000.0),
                    ..inside
                },
                cx,
            );
            v.drag_selection(above, cx);
        });
    });
    assert_eq!(terminal_scrolled(&ui), 0);
    ui.wait("the view to scroll up", |ui| {
        ui.cx.executor().advance_clock(Duration::from_millis(100));
        terminal_scrolled(ui) >= 10
    });
    // The selection grew over the lines that were scrolled through.
    let selected = view.read_with(&ui.cx, |v, _| v.selected()).unwrap();
    assert!(selected.lines().count() > 10, "{selected}");
    // Released, it stops.
    ui.cx
        .update(|_, cx| view.update(cx, |v, _| v.pointer_released()));
    ui.cx.run_until_parked();
    let stopped = terminal_scrolled(&ui);
    ui.cx.executor().advance_clock(Duration::from_millis(500));
    ui.cx.run_until_parked();
    assert_eq!(terminal_scrolled(&ui), stopped);
}

/// Opens the files next to `test.php` and waits for their tabs.
fn open_tabs(ui: &mut Ui, names: &[&str]) {
    for name in names {
        let file = ui.dir.join(name);
        if !file.exists() {
            std::fs::write(file, format!("<?php // {name}\n")).unwrap();
        }
    }
    let before = tab_names(ui).len();
    let window = ui.window.clone();
    let dir = ui.dir.clone();
    // One after the other: files are loaded in the background and could arrive in any order.
    for (opened, name) in names.iter().enumerate() {
        let file = dir.join(name);
        ui.cx.update(|w, cx| {
            window.update(cx, |this, cx| this.open_file(&file, w, cx));
        });
        let expected = before + opened + 1;
        ui.wait("the tab", |ui| tab_names(ui).len() >= expected);
    }
}

fn tab_names(ui: &Ui) -> Vec<String> {
    ui.window.read_with(&ui.cx, |w, cx| {
        w.tabs
            .iter()
            .map(|editor| editor.read(cx).file_name())
            .collect()
    })
}

fn open_tab_menu_of(ui: &mut Ui, index: usize) {
    let window = ui.window.clone();
    ui.cx.update(|_, cx| {
        window.update(cx, |this, cx| {
            this.open_tab_menu(index, Point::default(), cx);
        });
    });
}

#[gpui_kit::test]
fn the_tab_menu_lists_phpstorms_entries_and_words_them_for_the_tab(cx: &mut TestAppContext) {
    let mut ui = Ui::start(
        cx,
        "tab menu",
        "<?php
",
        Settings::default(),
        true,
    );
    // One tab: nothing to close besides itself.
    open_tabs(&mut ui, &["test.php"]);
    open_tab_menu_of(&mut ui, 0);
    let (entries, off) = context_menu_entries(&ui).expect("the tab menu");
    assert_eq!(
        entries,
        [
            "CloseContent",
            "CloseAllEditorsButActive",
            "CloseAllEditors",
            "CloseAllUnmodifiedEditors",
            "SplitVertically",
            "MoveTabRight",
            "SplitHorizontally",
            "MoveTabDown",
            "ChangeSplitOrientation",
            "Unsplit",
            "UnsplitAll",
            "PinActiveEditorTab",
            "KeepTabOpen",
            "RenameFile",
        ]
    );
    // Nothing to close besides itself, no Linux path, and no preview to keep.
    assert_eq!(
        off,
        [
            "CloseAllEditorsButActive",
            "PHPR.CopyWslPath",
            "KeepTabOpen",
            "MoveTabRight",
            "MoveTabDown",
            "ChangeSplitOrientation",
            "Unsplit",
            "UnsplitAll",
        ]
    );
    ui.keys("escape");

    open_tabs(&mut ui, &["a.php", "b.php"]);
    open_tab_menu_of(&mut ui, 1);
    let (_, off) = context_menu_entries(&ui).unwrap();
    // The files are not in a WSL distribution and none of the tabs is a preview.
    // With one group there is no splitter to turn or to remove.
    assert_eq!(
        off,
        [
            "PHPR.CopyWslPath",
            "KeepTabOpen",
            "ChangeSplitOrientation",
            "Unsplit",
            "UnsplitAll"
        ]
    );
    let texts = ui.window.read_with(&ui.cx, |w, _| {
        let menu = w.context_menu.as_ref().unwrap();
        (
            menu.text_of(&phpr_keymap::ActionId::new("CloseContent")),
            menu.text_of(&phpr_keymap::ActionId::new("PinActiveEditorTab")),
        )
    });
    assert_eq!(
        texts,
        (Some("Close".to_owned()), Some("Pin Tab".to_owned()))
    );
    // Pinning is for the tab the menu was opened for. Pinned tabs go to the left, and the menu of
    // that tab then offers `Unpin Tab`.
    choose_in_context_menu(&mut ui, "PinActiveEditorTab");
    assert_eq!(
        tab_names(&ui),
        ["a.php", "test.php", "b.php"].map(str::to_owned)
    );
    assert!(ui.window.read_with(&ui.cx, |w, _| w.tabs.is_pinned(0)));
    open_tab_menu_of(&mut ui, 0);
    let unpin = ui.window.read_with(&ui.cx, |w, _| {
        w.context_menu
            .as_ref()
            .unwrap()
            .text_of(&phpr_keymap::ActionId::new("PinActiveEditorTab"))
    });
    assert_eq!(unpin.as_deref(), Some("Unpin Tab"));
    choose_in_context_menu(&mut ui, "PinActiveEditorTab");
    assert!(!ui.window.read_with(&ui.cx, |w, _| w.tabs.is_pinned(0)));
}

#[gpui_kit::test]
fn the_tab_menu_closes_tabs_around_the_tab_it_was_opened_for(cx: &mut TestAppContext) {
    let mut ui = Ui::start(
        cx,
        "tab close",
        "<?php
",
        Settings::default(),
        true,
    );
    open_tabs(&mut ui, &["test.php", "a.php", "b.php", "c.php"]);
    assert_eq!(
        tab_names(&ui),
        ["test.php", "a.php", "b.php", "c.php"].map(str::to_owned)
    );
    // `Close` closes the tab under the mouse, not the active one (the last).
    open_tab_menu_of(&mut ui, 1);
    choose_in_context_menu(&mut ui, "CloseContent");
    assert_eq!(
        tab_names(&ui),
        ["test.php", "b.php", "c.php"].map(str::to_owned)
    );
    // `Close Other Tabs` keeps that tab, also when another one is active.
    open_tab_menu_of(&mut ui, 0);
    choose_in_context_menu(&mut ui, "CloseAllEditorsButActive");
    assert_eq!(tab_names(&ui), ["test.php".to_owned()]);

    open_tabs(&mut ui, &["a.php", "b.php"]);
    // Pinned tabs stay when the others are closed.
    open_tab_menu_of(&mut ui, 0);
    choose_in_context_menu(&mut ui, "PinActiveEditorTab");
    open_tab_menu_of(&mut ui, 2);
    choose_in_context_menu(&mut ui, "CloseAllEditorsButActive");
    assert_eq!(tab_names(&ui), ["test.php", "b.php"].map(str::to_owned));
    open_tab_menu_of(&mut ui, 1);
    choose_in_context_menu(&mut ui, "CloseAllEditors");
    assert!(tab_names(&ui).is_empty());
}

#[gpui_kit::test]
fn the_tab_menu_closes_the_unmodified_tabs(cx: &mut TestAppContext) {
    let mut ui = Ui::start(
        cx,
        "tab unmodified",
        "<?php
",
        Settings::default(),
        true,
    );
    open_tabs(&mut ui, &["a.php", "b.php"]);
    // The last tab is active: change it.
    ui.type_text("x");
    assert!(ui.window.read_with(&ui.cx, |w, cx| {
        w.active_editor().unwrap().read(cx).is_modified()
    }));
    open_tab_menu_of(&mut ui, 0);
    choose_in_context_menu(&mut ui, "CloseAllUnmodifiedEditors");
    assert_eq!(tab_names(&ui), ["b.php".to_owned()]);
    // Nothing is left to close.
    open_tab_menu_of(&mut ui, 0);
    let (_, off) = context_menu_entries(&ui).unwrap();
    assert!(
        off.contains(&"CloseAllUnmodifiedEditors".to_owned()),
        "{off:?}"
    );
}

#[gpui_kit::test]
fn the_tab_menu_copies_the_path_of_the_file(cx: &mut TestAppContext) {
    let mut ui = Ui::start(
        cx,
        "tab copy",
        "<?php
",
        Settings::default(),
        true,
    );
    open_tabs(&mut ui, &["a.php"]);
    let file = ui.dir.join("a.php");
    let clipboard = |ui: &Ui| ui.cx.read_from_clipboard().and_then(|item| item.text());
    open_tab_menu_of(&mut ui, 0);
    choose_in_context_menu(&mut ui, "CopyAbsolutePath");
    assert_eq!(clipboard(&ui), Some(file.display().to_string()));
    open_tab_menu_of(&mut ui, 0);
    choose_in_context_menu(&mut ui, "CopyFileName");
    assert_eq!(clipboard(&ui).as_deref(), Some("a.php"));
    open_tab_menu_of(&mut ui, 0);
    choose_in_context_menu(&mut ui, "CopyContentRootPath");
    assert_eq!(clipboard(&ui).as_deref(), Some("a.php"));
}

fn ask_rename_of(ui: &mut Ui, path: &std::path::Path) {
    let window = ui.window.clone();
    let path = path.to_owned();
    ui.cx.update(|w, cx| {
        window.update(cx, |this, cx| this.ask_rename(path, w, cx));
    });
}

/// The text, the selection and the problem of the open `Rename`/`Move` dialog.
type FileOpState = (String, Option<(usize, usize)>, Option<String>);

fn file_op_state(ui: &Ui) -> Option<FileOpState> {
    ui.window.read_with(&ui.cx, |w, _| {
        w.file_op_dialog.as_ref().map(|dialog| {
            (
                dialog.field().text(),
                dialog.field().selection(),
                dialog.problem().map(str::to_owned),
            )
        })
    })
}

fn editor_paths(ui: &Ui) -> Vec<PathBuf> {
    ui.window.read_with(&ui.cx, |w, cx| {
        w.tabs
            .iter()
            .filter_map(|editor| editor.read(cx).path().map(std::path::Path::to_owned))
            .collect()
    })
}

#[gpui_kit::test]
fn rename_selects_the_name_without_extension_and_the_tab_follows(cx: &mut TestAppContext) {
    let mut ui = Ui::start(cx, "rename tab", "<?php\n", Settings::default(), true);
    open_tabs(&mut ui, &["test.php", "a.php"]);
    let (old, new) = (ui.dir.join("a.php"), ui.dir.join("z.php"));
    ask_rename_of(&mut ui, &old);
    let (text, selection, problem) = file_op_state(&ui).expect("the dialog");
    assert_eq!(
        (text.as_str(), selection, problem),
        ("a.php", Some((0, 1)), None)
    );
    // Typing replaces `a`, the extension stays.
    ui.type_text("z");
    ui.keys("enter");
    ui.wait("the file to be renamed", |ui| {
        file_op_state(ui).is_none() && new.is_file()
    });
    assert!(!old.exists());
    // The tab shows the new name, at the same place, and edits the new file.
    assert_eq!(tab_names(&ui), ["test.php", "z.php"].map(str::to_owned));
    assert_eq!(editor_paths(&ui), [ui.dir.join("test.php"), new.clone()]);
}

#[gpui_kit::test]
fn an_existing_name_is_refused_and_nothing_is_replaced(cx: &mut TestAppContext) {
    let mut ui = Ui::start(cx, "rename exists", "<?php\n", Settings::default(), true);
    open_tabs(&mut ui, &["test.php", "a.php"]);
    let old = ui.dir.join("a.php");
    let before = std::fs::read_to_string(ui.dir.join("test.php")).unwrap();
    ask_rename_of(&mut ui, &old);
    // `Ctrl+A` clears the field; then the name of the other file is typed.
    ui.keys("ctrl-a");
    ui.type_text("test.php");
    ui.keys("enter");
    ui.wait("the problem", |ui| {
        file_op_state(ui).is_some_and(|(_, _, problem)| problem.is_some())
    });
    let (_, _, problem) = file_op_state(&ui).unwrap();
    assert!(problem.unwrap().contains("already exists"));
    assert!(old.is_file());
    assert_eq!(
        std::fs::read_to_string(ui.dir.join("test.php")).unwrap(),
        before
    );
    // The dialog stays for another try; Escape closes it.
    ui.keys("escape");
    assert!(file_op_state(&ui).is_none());
    assert_eq!(tab_names(&ui), ["test.php", "a.php"].map(str::to_owned));
}

#[gpui_kit::test]
fn a_name_with_a_separator_is_refused_before_anything_happens(cx: &mut TestAppContext) {
    let mut ui = Ui::start(cx, "rename invalid", "<?php\n", Settings::default(), true);
    open_tabs(&mut ui, &["test.php", "a.php"]);
    let old = ui.dir.join("a.php");
    ask_rename_of(&mut ui, &old);
    ui.type_text("x/y");
    ui.keys("enter");
    let (text, _, problem) = file_op_state(&ui).expect("the dialog stays");
    assert_eq!(text, "x/y.php");
    assert!(problem.unwrap().contains("separator"));
    assert!(old.is_file());
}

#[gpui_kit::test]
fn unsaved_changes_and_breakpoints_go_with_a_renamed_file(cx: &mut TestAppContext) {
    let mut ui = Ui::start(cx, "rename state", "<?php\n", Settings::default(), true);
    open_tabs(&mut ui, &["a.php"]);
    let (old, new) = (ui.dir.join("a.php"), ui.dir.join("b.php"));
    ui.window.update(&mut ui.cx, |w, _| {
        w.session.set_breakpoints(vec![phpr_settings::Breakpoint {
            path: old.to_string_lossy().into_owned(),
            line: 0,
        }]);
    });
    // An unsaved change is written to the new file.
    ui.type_text("// kept");
    ask_rename_of(&mut ui, &old);
    ui.type_text("b");
    ui.keys("enter");
    ui.wait("the renamed file", |ui| {
        new.is_file() && file_op_state(ui).is_none()
    });
    assert!(std::fs::read_to_string(&new).unwrap().contains("// kept"));
    let breakpoints = ui
        .window
        .read_with(&ui.cx, |w, _| w.session.breakpoints().to_vec());
    assert_eq!(
        breakpoints
            .iter()
            .map(|b| b.path.clone())
            .collect::<Vec<_>>(),
        [new.to_string_lossy().into_owned()]
    );
}

#[gpui_kit::test]
fn renaming_a_folder_moves_the_tabs_below_it(cx: &mut TestAppContext) {
    let mut ui = Ui::start(cx, "rename folder", "<?php\n", Settings::default(), true);
    let folder = ui.dir.join("sub");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("x.php"), "<?php // x\n").unwrap();
    open_tabs(&mut ui, &["test.php", "sub/x.php"]);
    ask_rename_of(&mut ui, &folder);
    // A folder is selected whole, so typing replaces the name.
    let (_, selection, _) = file_op_state(&ui).unwrap();
    assert_eq!(selection, Some((0, 3)));
    ui.type_text("lib");
    ui.keys("enter");
    let moved = ui.dir.join("lib").join("x.php");
    ui.wait("the folder to be renamed", |ui| {
        moved.is_file() && file_op_state(ui).is_none()
    });
    assert!(!folder.exists());
    assert_eq!(editor_paths(&ui), [ui.dir.join("test.php"), moved]);
}

#[gpui_kit::test]
fn move_puts_a_file_into_another_folder_and_drag_and_drop_opens_it(cx: &mut TestAppContext) {
    let mut ui = Ui::start(cx, "move file", "<?php\n", Settings::default(), true);
    let folder = ui.dir.join("target");
    std::fs::create_dir_all(&folder).unwrap();
    open_tabs(&mut ui, &["test.php", "a.php"]);
    let (old, new) = (ui.dir.join("a.php"), folder.join("a.php"));
    // A drop on a folder asks first, with that folder filled in.
    let view = ui.window.read_with(&ui.cx, |w, _| w.project_view.clone());
    ui.cx.update(|_, cx| {
        view.update(cx, |_, cx| {
            cx.emit(crate::project_view::ProjectViewEvent::MoveInto {
                paths: vec![old.clone()],
                folder: folder.clone(),
            });
        });
    });
    let (text, _, _) = file_op_state(&ui).expect("the dialog");
    assert_eq!(text, folder.display().to_string());
    assert_eq!(
        ui.window.read_with(&ui.cx, |w, _| w
            .file_op_dialog
            .as_ref()
            .map(|d| d.operation())),
        Some(super::rename_dialog::Operation::Move)
    );
    assert!(old.is_file(), "nothing happens before the answer");
    ui.keys("enter");
    ui.wait("the file to be moved", |ui| {
        new.is_file() && file_op_state(ui).is_none()
    });
    assert!(!old.exists());
    assert_eq!(editor_paths(&ui), [ui.dir.join("test.php"), new]);
}

#[gpui_kit::test]
fn move_refuses_a_file_that_is_in_the_way_and_a_folder_that_is_missing(cx: &mut TestAppContext) {
    let mut ui = Ui::start(cx, "move refused", "<?php\n", Settings::default(), true);
    let folder = ui.dir.join("target");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("a.php"), "in the way").unwrap();
    open_tabs(&mut ui, &["a.php"]);
    let old = ui.dir.join("a.php");
    let window = ui.window.clone();
    let (path, to) = (old.clone(), folder.clone());
    ui.cx.update(|w, cx| {
        window.update(cx, |this, cx| this.ask_move(path, Some(to), w, cx));
    });
    ui.keys("enter");
    ui.wait("the problem", |ui| {
        file_op_state(ui).is_some_and(|(_, _, problem)| problem.is_some())
    });
    assert!(
        file_op_state(&ui)
            .unwrap()
            .2
            .unwrap()
            .contains("already exists")
    );
    assert_eq!(
        std::fs::read_to_string(folder.join("a.php")).unwrap(),
        "in the way"
    );
    assert!(old.is_file());
    // A folder that is not there: the text is replaced by another one.
    ui.keys("ctrl-a");
    ui.type_text("missing");
    ui.keys("enter");
    ui.wait("the other problem", |ui| {
        file_op_state(ui)
            .is_some_and(|(_, _, problem)| problem.is_some_and(|p| p.contains("not a folder")))
    });
    assert!(old.is_file());
}

use gpui_kit::gpui::Focusable as _;

#[gpui_kit::test]
fn the_project_view_and_the_menus_open_rename_and_move(cx: &mut TestAppContext) {
    let mut ui = Ui::start(
        cx,
        "rename keys",
        "<?php
",
        Settings::default(),
        true,
    );
    open_tabs(&mut ui, &["test.php", "a.php"]);
    let file = ui.dir.join("a.php");
    let view = ui.window.read_with(&ui.cx, |w, _| w.project_view.clone());
    let dir = ui.dir.clone();
    ui.cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            // The file is new: the tree has to read the folder before it can show it.
            view.reload(&dir, cx);
            view.reveal(&file, cx);
            let focus = view.focus_handle(cx);
            window.focus(&focus, cx);
        });
    });
    // `Shift+F6` renames and `F6` moves what is selected in the tree.
    ui.keys("shift-f6");
    let operation = |ui: &Ui| {
        ui.window.read_with(&ui.cx, |w, _| {
            w.file_op_dialog.as_ref().map(|dialog| dialog.operation())
        })
    };
    assert_eq!(
        operation(&ui),
        Some(super::rename_dialog::Operation::Rename)
    );
    ui.keys("escape");
    assert_eq!(operation(&ui), None);
    ui.cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            let focus = view.focus_handle(cx);
            window.focus(&focus, cx);
        });
    });
    ui.keys("f6");
    assert_eq!(operation(&ui), Some(super::rename_dialog::Operation::Move));
    let (text, _, _) = file_op_state(&ui).unwrap();
    assert_eq!(text, ui.dir.display().to_string(), "the folder it is in");
    ui.keys("escape");

    // `Rename...` in the context menu of the tree, and `Rename File...` in that of a tab.
    let window = ui.window.clone();
    let path = file.clone();
    ui.cx.update(|_, cx| {
        window.update(cx, |this, cx| {
            this.open_project_menu(path, Point::default(), cx);
        });
    });
    let (entries, _) = context_menu_entries(&ui).expect("the project menu");
    assert!(entries.contains(&"RenameElement".to_owned()), "{entries:?}");
    choose_in_context_menu(&mut ui, "RenameElement");
    assert_eq!(
        operation(&ui),
        Some(super::rename_dialog::Operation::Rename)
    );
    ui.keys("escape");
    open_tab_menu_of(&mut ui, 1);
    let (entries, off) = context_menu_entries(&ui).expect("the tab menu");
    assert_eq!(entries.last().map(String::as_str), Some("RenameFile"));
    assert!(!off.contains(&"RenameFile".to_owned()));
    choose_in_context_menu(&mut ui, "RenameFile");
    assert_eq!(
        operation(&ui),
        Some(super::rename_dialog::Operation::Rename)
    );
    assert_eq!(file_op_state(&ui).unwrap().0, "a.php");
}

use gpui_kit::gpui::ClipboardItem;

/// What the tree is asked to do with the clipboard, as its keys do.
fn project_event(ui: &mut Ui, event: crate::project_view::ProjectViewEvent) {
    let view = ui.window.read_with(&ui.cx, |w, _| w.project_view.clone());
    ui.cx
        .update(|_, cx| view.update(cx, |_, cx| cx.emit(event)));
    ui.cx.run_until_parked();
}

/// A project with `a.txt` to `d.txt`, a folder `dir` and the tree showing them.
fn multi_select_project(cx: &mut TestAppContext, name: &str) -> Ui {
    let mut ui = Ui::start(cx, name, "<?php\n", Settings::default(), true);
    for file in ["a.txt", "b.txt", "c.txt", "d.txt"] {
        std::fs::write(ui.dir.join(file), file).unwrap();
    }
    std::fs::create_dir_all(ui.dir.join("dir")).unwrap();
    let view = ui.window.read_with(&ui.cx, |w, _| w.project_view.clone());
    let dir = ui.dir.clone();
    ui.cx
        .update(|_, cx| view.update(cx, |view, cx| view.reload(&dir, cx)));
    ui.cx.simulate_resize(size(px(1400.0), px(800.0)));
    ui.cx.run_until_parked();
    ui
}

/// Clicks the row of `name` in the tree with the modifiers.
fn click_row(ui: &mut Ui, name: &str, modifiers: Modifiers) {
    let view = ui.window.read_with(&ui.cx, |w, _| w.project_view.clone());
    let index = view
        .read_with(&ui.cx, |v, _| v.row_names())
        .iter()
        .position(|row| row == name)
        // The first row, the project folder, is not in the list of names.
        .map(|index| index + 1)
        .unwrap_or_else(|| panic!("no row {name}"));
    let bounds = ui
        .cx
        .debug_bounds(Box::leak(format!("row-{index}").into_boxed_str()))
        .unwrap();
    ui.cx.simulate_click(bounds.center(), modifiers);
    ui.cx.run_until_parked();
}

fn selected_names(ui: &Ui) -> Vec<String> {
    let view = ui.window.read_with(&ui.cx, |w, _| w.project_view.clone());
    view.read_with(&ui.cx, |v, _| {
        v.selected_paths()
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect()
    })
}

#[gpui_kit::test]
fn the_tree_selects_several_rows_with_ctrl_shift_and_the_keyboard(cx: &mut TestAppContext) {
    let mut ui = multi_select_project(cx, "multi select keys");
    let ctrl = Modifiers {
        control: true,
        ..Modifiers::default()
    };
    click_row(&mut ui, "b.txt", Modifiers::default());
    assert_eq!(selected_names(&ui), ["b.txt"]);
    // `Ctrl+Click` adds and removes single rows.
    click_row(&mut ui, "d.txt", ctrl);
    assert_eq!(selected_names(&ui), ["b.txt", "d.txt"]);
    click_row(&mut ui, "b.txt", ctrl);
    assert_eq!(selected_names(&ui), ["d.txt"]);
    // `Shift+Click` selects from the anchor, which `Ctrl+Click` set.
    click_row(&mut ui, "a.txt", Modifiers::default());
    click_row(&mut ui, "c.txt", Modifiers::shift());
    assert_eq!(selected_names(&ui), ["a.txt", "b.txt", "c.txt"]);
    // A plain click selects one row again.
    click_row(&mut ui, "d.txt", Modifiers::default());
    assert_eq!(selected_names(&ui), ["d.txt"]);
    // `Shift+Up` extends from the anchor, `Shift+Down` takes back.
    ui.keys("shift-up shift-up");
    assert_eq!(selected_names(&ui), ["b.txt", "c.txt", "d.txt"]);
    ui.keys("shift-down");
    assert_eq!(selected_names(&ui), ["c.txt", "d.txt"]);
    // A plain arrow ends the multiple selection.
    ui.keys("up");
    assert_eq!(selected_names(&ui).len(), 1);
    // `Ctrl+A` selects the rows in the folder of the lead.
    ui.keys("ctrl-a");
    let all = selected_names(&ui);
    assert!(
        all.contains(&"a.txt".to_owned()) && all.contains(&"dir".to_owned()),
        "{all:?}"
    );
    assert!(!all.contains(&"README".to_owned()));
}

#[gpui_kit::test]
fn delete_asks_once_for_the_whole_selection(cx: &mut TestAppContext) {
    let mut ui = multi_select_project(cx, "multi delete");
    click_row(&mut ui, "a.txt", Modifiers::default());
    click_row(&mut ui, "c.txt", Modifiers::shift());
    ui.keys("delete");
    let asked = ui.window.read_with(&ui.cx, |w, _| {
        w.delete_dialog.as_ref().map(|d| d.question_text())
    });
    assert_eq!(
        asked.as_deref(),
        Some("Delete 3 items and everything inside them?")
    );
    // Nothing is deleted before the answer; Escape keeps everything.
    ui.keys("escape");
    for file in ["a.txt", "b.txt", "c.txt"] {
        assert!(ui.dir.join(file).is_file(), "{file}");
    }
}

#[gpui_kit::test]
fn copy_and_cut_take_the_whole_selection_and_paste_puts_it_into_the_folder(
    cx: &mut TestAppContext,
) {
    let mut ui = multi_select_project(cx, "multi paste");
    let dir = ui.dir.clone();
    click_row(&mut ui, "a.txt", Modifiers::default());
    click_row(&mut ui, "b.txt", Modifiers::shift());
    ui.keys("ctrl-x");
    click_row(&mut ui, "dir", Modifiers::default());
    ui.keys("ctrl-v");
    ui.wait("both files in the folder", |ui| {
        ui.window.read_with(&ui.cx, |w, _| w.paste_job_is_none())
    });
    for file in ["a.txt", "b.txt"] {
        assert!(dir.join("dir").join(file).is_file(), "{file} arrived");
        assert!(!dir.join(file).exists(), "{file} left");
    }
    // Copy keeps the originals.
    click_row(&mut ui, "c.txt", Modifiers::default());
    click_row(&mut ui, "d.txt", Modifiers::shift());
    ui.keys("ctrl-c");
    click_row(&mut ui, "dir", Modifiers::default());
    ui.keys("ctrl-v");
    ui.wait("both copies", |ui| {
        ui.window.read_with(&ui.cx, |w, _| w.paste_job_is_none())
    });
    for file in ["c.txt", "d.txt"] {
        assert!(dir.join("dir").join(file).is_file(), "{file} copied");
        assert!(dir.join(file).is_file(), "{file} stays");
    }
}

#[gpui_kit::test]
fn a_selection_dropped_on_a_folder_moves_all_and_a_failure_does_not_stop_the_rest(
    cx: &mut TestAppContext,
) {
    let mut ui = multi_select_project(cx, "multi drop");
    let dir = ui.dir.clone();
    // The second item is gone (deleted meanwhile): its move fails, the others go on.
    let paths = vec![dir.join("a.txt"), dir.join("gone.txt"), dir.join("c.txt")];
    project_event(
        &mut ui,
        crate::project_view::ProjectViewEvent::MoveInto {
            paths,
            folder: dir.join("dir"),
        },
    );
    ui.wait("the end of the move", |ui| {
        ui.window.read_with(&ui.cx, |w, _| w.paste_job_is_none())
    });
    for file in ["a.txt", "c.txt"] {
        assert!(dir.join("dir").join(file).is_file(), "{file} arrived");
        assert!(!dir.join(file).exists(), "{file} left");
    }
    assert!(dir.join("b.txt").is_file());
}

#[gpui_kit::test]
fn the_menu_of_a_multiple_selection_leaves_out_what_needs_one_item(cx: &mut TestAppContext) {
    let mut ui = multi_select_project(cx, "multi menu");
    click_row(&mut ui, "a.txt", Modifiers::default());
    click_row(&mut ui, "b.txt", Modifiers::shift());
    let view = ui.window.read_with(&ui.cx, |w, _| w.project_view.clone());
    let lead = view.read_with(&ui.cx, |v, _| v.selected_path()).unwrap();
    let window = ui.window.clone();
    ui.cx.update(|_, cx| {
        window.update(cx, |this, cx| {
            this.open_project_menu(lead, Point::default(), cx);
        });
    });
    let (_, off) = context_menu_entries(&ui).expect("the menu");
    assert!(off.contains(&"RenameElement".to_owned()), "{off:?}");
    assert!(!off.contains(&"$Delete".to_owned()), "{off:?}");
    assert!(!off.contains(&"$Copy".to_owned()), "{off:?}");
    // `Copy` of the menu takes both files; the path forms give one line each.
    choose_in_context_menu(&mut ui, "CopyAbsolutePath");
    let text = ui
        .cx
        .read_from_clipboard()
        .and_then(|item| item.text())
        .unwrap();
    assert_eq!(text.lines().count(), 2, "{text}");
}

fn read_file(path: &std::path::Path) -> Option<String> {
    std::fs::read_to_string(path).ok()
}

#[gpui_kit::test]
fn a_copied_file_is_pasted_into_a_folder_and_the_original_stays(cx: &mut TestAppContext) {
    use crate::project_view::ProjectViewEvent::{Copy, Paste};
    let mut ui = Ui::start(cx, "paste copy", "<?php\n", Settings::default(), true);
    let folder = ui.dir.join("dest");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(ui.dir.join("a.php"), "<?php // a\n").unwrap();
    let a = ui.dir.join("a.php");
    project_event(&mut ui, Copy(vec![a]));
    project_event(&mut ui, Paste(folder.clone()));
    ui.wait("the pasted file", |_| folder.join("a.php").is_file());
    assert_eq!(
        read_file(&folder.join("a.php")).as_deref(),
        Some("<?php // a\n")
    );
    assert!(ui.dir.join("a.php").is_file());
    // The copy can be pasted again, and a folder with its content is copied whole.
    std::fs::create_dir_all(ui.dir.join("lib/inner")).unwrap();
    std::fs::write(ui.dir.join("lib/inner/x.php"), "x").unwrap();
    let lib = ui.dir.join("lib");
    project_event(&mut ui, Copy(vec![lib]));
    project_event(&mut ui, Paste(folder.clone()));
    ui.wait("the pasted folder", |_| {
        folder.join("lib/inner/x.php").is_file()
    });
}

#[gpui_kit::test]
fn a_name_that_is_taken_asks_for_a_new_one(cx: &mut TestAppContext) {
    use crate::project_view::ProjectViewEvent::{Copy, Paste};
    let mut ui = Ui::start(cx, "paste conflict", "<?php\n", Settings::default(), true);
    let file = ui.dir.join("a.php");
    std::fs::write(&file, "<?php // a\n").unwrap();
    project_event(&mut ui, Copy(vec![file.clone()]));
    // Pasting onto the file means its folder, which has `a.php` already.
    project_event(&mut ui, Paste(file.clone()));
    let (text, selection, problem) = file_op_state(&ui).expect("the dialog asks");
    assert_eq!(
        (text.as_str(), selection, problem),
        ("a copy.php", Some((0, 6)), None)
    );
    assert!(matches!(
        ui.window.read_with(&ui.cx, |w, _| w
            .file_op_dialog
            .as_ref()
            .map(|d| d.operation())),
        Some(super::rename_dialog::Operation::Paste { cut: false, .. })
    ));
    // The name of another file is refused, the dialog stays.
    std::fs::write(ui.dir.join("b.php"), "b").unwrap();
    ui.keys("ctrl-a");
    ui.type_text("b.php");
    ui.keys("enter");
    ui.wait("the problem", |ui| {
        file_op_state(ui).is_some_and(|(_, _, problem)| problem.is_some())
    });
    assert_eq!(read_file(&ui.dir.join("b.php")).as_deref(), Some("b"));
    // A free one is taken.
    ui.keys("ctrl-a");
    ui.type_text("c.php");
    ui.keys("enter");
    ui.wait("the copy", |ui| {
        ui.dir.join("c.php").is_file() && file_op_state(ui).is_none()
    });
    assert_eq!(
        read_file(&ui.dir.join("c.php")).as_deref(),
        Some("<?php // a\n")
    );
    assert!(file.is_file());
}

#[gpui_kit::test]
fn leaving_the_question_of_a_paste_pastes_nothing(cx: &mut TestAppContext) {
    use crate::project_view::ProjectViewEvent::{Copy, Paste};
    let mut ui = Ui::start(cx, "paste cancel", "<?php\n", Settings::default(), true);
    let file = ui.dir.join("a.php");
    std::fs::write(&file, "a").unwrap();
    project_event(&mut ui, Copy(vec![file.clone()]));
    project_event(&mut ui, Paste(file));
    assert!(file_op_state(&ui).is_some());
    ui.keys("escape");
    assert!(file_op_state(&ui).is_none());
    assert!(ui.window.read_with(&ui.cx, |w, _| w.paste_job_is_none()));
    assert!(!ui.dir.join("a copy.php").exists());
}

#[gpui_kit::test]
fn a_cut_file_moves_and_its_tab_follows(cx: &mut TestAppContext) {
    use crate::project_view::ProjectViewEvent::{Cut, Paste};
    let mut ui = Ui::start(cx, "paste cut", "<?php\n", Settings::default(), true);
    let folder = ui.dir.join("dest");
    std::fs::create_dir_all(&folder).unwrap();
    open_tabs(&mut ui, &["a.php"]);
    let (old, new) = (ui.dir.join("a.php"), folder.join("a.php"));
    project_event(&mut ui, Cut(vec![old.clone()]));
    project_event(&mut ui, Paste(folder.clone()));
    ui.wait("the moved file", |_| new.is_file() && !old.exists());
    ui.wait("the tab to follow", |ui| editor_paths(ui) == [new.clone()]);
    // A cut is used up: pasting again does nothing.
    let root = ui.dir.clone();
    project_event(&mut ui, Paste(root));
    ui.cx.run_until_parked();
    assert!(!ui.dir.join("a.php").exists());
}

#[gpui_kit::test]
fn a_cut_file_pasted_into_its_own_folder_stays_where_it_is(cx: &mut TestAppContext) {
    use crate::project_view::ProjectViewEvent::{Cut, Paste};
    let mut ui = Ui::start(cx, "paste cut same", "<?php\n", Settings::default(), true);
    let file = ui.dir.join("a.php");
    std::fs::write(&file, "a").unwrap();
    project_event(&mut ui, Cut(vec![file.clone()]));
    project_event(&mut ui, Paste(file.clone()));
    assert!(file_op_state(&ui).is_none(), "no question");
    assert_eq!(read_file(&file).as_deref(), Some("a"));
}

#[gpui_kit::test]
fn nothing_is_pasted_when_the_clipboard_holds_no_files(cx: &mut TestAppContext) {
    use crate::project_view::ProjectViewEvent::{Copy, Paste};
    let mut ui = Ui::start(cx, "paste other", "<?php\n", Settings::default(), true);
    let file = ui.dir.join("a.php");
    std::fs::write(&file, "a").unwrap();
    project_event(&mut ui, Copy(vec![file.clone()]));
    // Something else is on the clipboard now.
    ui.cx
        .update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_string("hello".to_owned())));
    project_event(&mut ui, Paste(file));
    assert!(file_op_state(&ui).is_none());
    assert!(!ui.dir.join("a copy.php").exists());
}

#[gpui_kit::test]
fn the_tree_keys_cut_copy_paste_and_copy_the_path(cx: &mut TestAppContext) {
    let mut ui = Ui::start(cx, "paste keys", "<?php\n", Settings::default(), true);
    let file = ui.dir.join("a.php");
    std::fs::write(&file, "a").unwrap();
    let view = ui.window.read_with(&ui.cx, |w, _| w.project_view.clone());
    let dir = ui.dir.clone();
    let focus_tree = |ui: &mut Ui| {
        ui.cx.update(|window, cx| {
            view.update(cx, |view, cx| {
                // The file is new: the tree has to read the folder before it can show it.
                view.reload(&dir, cx);
                view.reveal(&file, cx);
                let focus = view.focus_handle(cx);
                window.focus(&focus, cx);
            });
        });
    };
    focus_tree(&mut ui);
    // `Ctrl+Shift+C` is the absolute path as text.
    ui.keys("ctrl-shift-c");
    let copied = ui.cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(copied, Some(file.display().to_string()));
    // `Ctrl+C`, `Ctrl+V` on the file: the name is taken, so the dialog asks.
    ui.keys("ctrl-c");
    ui.keys("ctrl-v");
    assert_eq!(
        file_op_state(&ui).map(|(text, _, _)| text).as_deref(),
        Some("a copy.php")
    );
    ui.keys("enter");
    ui.wait("the copy", |ui| {
        ui.dir.join("a copy.php").is_file() && file_op_state(ui).is_none()
    });
}

#[gpui_kit::test]
fn the_tree_menu_has_the_clipboard_entries_and_copies_the_path_forms(cx: &mut TestAppContext) {
    let mut ui = Ui::start(cx, "paste menu", "<?php\n", Settings::default(), true);
    std::fs::create_dir_all(ui.dir.join("src")).unwrap();
    let file = ui.dir.join("src/a.php");
    std::fs::write(&file, "a").unwrap();
    let window = ui.window.clone();
    let open = |ui: &mut Ui| {
        let (window, path) = (window.clone(), file.clone());
        ui.cx.update(|_, cx| {
            window.update(cx, |this, cx| {
                this.open_project_menu(path, Point::default(), cx);
            });
        });
    };
    open(&mut ui);
    let (entries, off) = context_menu_entries(&ui).expect("the menu");
    let position = |id: &str| entries.iter().position(|entry| entry == id);
    // PhpStorm's order: Cut, Copy, Copy Path/Reference..., Paste.
    assert!(position("$Cut") < position("$Copy"), "{entries:?}");
    assert!(position("$Copy") < position("$Paste"), "{entries:?}");
    // Nothing to paste yet; no Linux path outside of WSL.
    assert!(off.contains(&"$Paste".to_owned()), "{off:?}");
    assert!(off.contains(&"PHPR.CopyWslPath".to_owned()), "{off:?}");
    choose_in_context_menu(&mut ui, "$Copy");
    open(&mut ui);
    let (_, off) = context_menu_entries(&ui).unwrap();
    assert!(!off.contains(&"$Paste".to_owned()), "{off:?}");
    // The forms of `Copy Path/Reference...`.
    let clipboard = |ui: &Ui| ui.cx.read_from_clipboard().and_then(|item| item.text());
    choose_in_context_menu(&mut ui, "CopyAbsolutePath");
    assert_eq!(clipboard(&ui), Some(file.display().to_string()));
    open(&mut ui);
    choose_in_context_menu(&mut ui, "CopyFileName");
    assert_eq!(clipboard(&ui).as_deref(), Some("a.php"));
    open(&mut ui);
    choose_in_context_menu(&mut ui, "CopyContentRootPath");
    assert_eq!(clipboard(&ui).as_deref(), Some("src/a.php"));
    // The tab menu has the same submenu and the same Linux path entry.
    open_tabs(&mut ui, &["a.php"]);
    open_tab_menu_of(&mut ui, 0);
    let (_, off) = context_menu_entries(&ui).expect("the tab menu");
    assert!(off.contains(&"PHPR.CopyWslPath".to_owned()), "{off:?}");
}

fn click_settings(files: bool, preview: bool) -> Settings {
    let mut settings = Settings::default();
    settings.project_view.open_files_with_single_click = files;
    settings.project_view.preview_tab = preview;
    settings
}

/// A click on a row of the tree.
fn tree_click(ui: &mut Ui, path: &std::path::Path, clicks: usize) {
    let view = ui.window.read_with(&ui.cx, |w, _| w.project_view.clone());
    let dir = ui.dir.clone();
    let path = path.to_owned();
    ui.cx.update(|_, cx| {
        view.update(cx, |view, cx| {
            // The files of the test are new: the tree has to read the folder first.
            view.reload(&dir, cx);
            view.clicked(&path, clicks, cx);
        });
    });
    ui.cx.run_until_parked();
}

fn preview_tabs(ui: &Ui) -> Vec<(String, bool)> {
    ui.window.read_with(&ui.cx, |w, cx| {
        (0..w.tabs.len())
            .filter_map(|index| {
                let name = w.tabs.get(index)?.read(cx).file_name();
                Some((name, w.tabs.is_preview(index)))
            })
            .collect()
    })
}

fn named(entries: &[(&str, bool)]) -> Vec<(String, bool)> {
    entries
        .iter()
        .map(|(name, preview)| ((*name).to_owned(), *preview))
        .collect()
}

#[gpui_kit::test]
fn a_single_click_opens_a_preview_that_the_next_one_replaces_in_place(cx: &mut TestAppContext) {
    let mut ui = Ui::start(
        cx,
        "preview replace",
        "<?php\n",
        click_settings(true, true),
        true,
    );
    for name in ["x.php", "a.php", "b.php"] {
        std::fs::write(ui.dir.join(name), format!("<?php // {name}\n")).unwrap();
    }
    let (x, a, b) = (
        ui.dir.join("x.php"),
        ui.dir.join("a.php"),
        ui.dir.join("b.php"),
    );
    // A file opened for good, then two previews: the second takes the place of the first.
    tree_click(&mut ui, &x, 2);
    ui.wait("x", |ui| tab_names(ui).len() == 1);
    tree_click(&mut ui, &a, 1);
    ui.wait("the preview", |ui| tab_names(ui).len() == 2);
    assert_eq!(
        preview_tabs(&ui),
        named(&[("x.php", false), ("a.php", true)])
    );
    tree_click(&mut ui, &b, 1);
    ui.wait("the next preview", |ui| {
        tab_names(ui) == ["x.php", "b.php"].map(str::to_owned)
    });
    assert_eq!(
        preview_tabs(&ui),
        named(&[("x.php", false), ("b.php", true)])
    );
    // The preview is the active tab.
    assert_eq!(
        ui.window.read_with(&ui.cx, |w, _| w.tabs.active_index()),
        Some(1)
    );
}

#[gpui_kit::test]
fn a_preview_is_kept_when_it_is_edited_opened_for_good_or_kept(cx: &mut TestAppContext) {
    let mut ui = Ui::start(
        cx,
        "preview keep",
        "<?php\n",
        click_settings(true, true),
        true,
    );
    for name in ["a.php", "b.php", "c.php", "d.php"] {
        std::fs::write(ui.dir.join(name), format!("<?php // {name}\n")).unwrap();
    }
    let file = |ui: &Ui, name: &str| ui.dir.join(name);
    // Edited: the next preview does not replace it.
    let a = file(&ui, "a.php");
    tree_click(&mut ui, &a, 1);
    ui.wait("a", |ui| tab_names(ui).len() == 1);
    ui.type_text("x");
    let b = file(&ui, "b.php");
    tree_click(&mut ui, &b, 1);
    ui.wait("b", |ui| tab_names(ui).len() == 2);
    assert_eq!(
        preview_tabs(&ui),
        named(&[("a.php", false), ("b.php", true)])
    );
    // Opened for good (a double click): it stays when another preview comes.
    tree_click(&mut ui, &b, 2);
    assert_eq!(
        preview_tabs(&ui),
        named(&[("a.php", false), ("b.php", false)])
    );
    // `Keep Tab Open` from the menu of the tab.
    let c = file(&ui, "c.php");
    tree_click(&mut ui, &c, 1);
    ui.wait("c", |ui| tab_names(ui).len() == 3);
    open_tab_menu_of(&mut ui, 0);
    let (_, off) = context_menu_entries(&ui).expect("the menu");
    assert!(
        off.contains(&"KeepTabOpen".to_owned()),
        "a regular tab has nothing to keep"
    );
    ui.keys("escape");
    open_tab_menu_of(&mut ui, 2);
    let (_, off) = context_menu_entries(&ui).unwrap();
    assert!(!off.contains(&"KeepTabOpen".to_owned()));
    choose_in_context_menu(&mut ui, "KeepTabOpen");
    assert!(preview_tabs(&ui).iter().all(|(_, preview)| !preview));
    // So the next preview is a new tab.
    let d = file(&ui, "d.php");
    tree_click(&mut ui, &d, 1);
    ui.wait("d", |ui| tab_names(ui).len() == 4);
    assert_eq!(preview_tabs(&ui).last(), Some(&("d.php".to_owned(), true)));
    // Pinning keeps a preview, too.
    open_tab_menu_of(&mut ui, 3);
    choose_in_context_menu(&mut ui, "PinActiveEditorTab");
    assert!(preview_tabs(&ui).iter().all(|(_, preview)| !preview));
}

#[gpui_kit::test]
fn without_the_single_click_options_a_double_click_opens_and_a_folder_needs_two(
    cx: &mut TestAppContext,
) {
    let mut ui = Ui::start(cx, "click defaults", "<?php\n", Settings::default(), true);
    std::fs::create_dir_all(ui.dir.join("sub")).unwrap();
    std::fs::write(ui.dir.join("sub/a.php"), "a").unwrap();
    let (folder, file) = (ui.dir.join("sub"), ui.dir.join("sub/a.php"));
    let view = ui.window.read_with(&ui.cx, |w, _| w.project_view.clone());
    let expanded = |ui: &Ui| view.read_with(&ui.cx, |v, _| v.is_expanded(&folder));
    tree_click(&mut ui, &folder, 1);
    assert!(!expanded(&ui), "one click only selects a folder");
    tree_click(&mut ui, &folder, 2);
    assert!(expanded(&ui));
    tree_click(&mut ui, &file, 1);
    ui.cx.run_until_parked();
    assert!(tab_names(&ui).is_empty(), "one click only selects a file");
    tree_click(&mut ui, &file, 2);
    ui.wait("the file", |ui| tab_names(ui) == ["a.php".to_owned()]);
    assert_eq!(preview_tabs(&ui), named(&[("a.php", false)]));
}

#[gpui_kit::test]
fn a_folder_opens_with_one_click_when_asked_and_a_double_click_does_not_close_it(
    cx: &mut TestAppContext,
) {
    let mut settings = Settings::default();
    settings.project_view.open_directories_with_single_click = true;
    let mut ui = Ui::start(cx, "click folders", "<?php\n", settings, true);
    std::fs::create_dir_all(ui.dir.join("sub")).unwrap();
    let folder = ui.dir.join("sub");
    let view = ui.window.read_with(&ui.cx, |w, _| w.project_view.clone());
    tree_click(&mut ui, &folder, 1);
    assert!(view.read_with(&ui.cx, |v, _| v.is_expanded(&folder)));
    // The second click of a double click must not toggle it back.
    tree_click(&mut ui, &folder, 2);
    assert!(view.read_with(&ui.cx, |v, _| v.is_expanded(&folder)));
}

#[gpui_kit::test]
fn without_the_preview_tab_a_single_click_opens_a_regular_tab(cx: &mut TestAppContext) {
    let mut ui = Ui::start(
        cx,
        "no preview",
        "<?php\n",
        click_settings(true, false),
        true,
    );
    for name in ["a.php", "b.php"] {
        std::fs::write(ui.dir.join(name), "x").unwrap();
    }
    let (a, b) = (ui.dir.join("a.php"), ui.dir.join("b.php"));
    tree_click(&mut ui, &a, 1);
    ui.wait("a", |ui| tab_names(ui).len() == 1);
    tree_click(&mut ui, &b, 1);
    ui.wait("b", |ui| tab_names(ui).len() == 2);
    assert_eq!(
        preview_tabs(&ui),
        named(&[("a.php", false), ("b.php", false)])
    );
}

/// Opens two tabs, one in a folder, and checks whether the tree selects their files.
fn check_the_tree_follows_the_tabs(cx: &mut TestAppContext, follow: bool) {
    let mut settings = Settings::default();
    settings.project_view.always_select_opened_file = follow;
    // One folder per variant: the tests run side by side.
    let name = if follow {
        "select opened follow"
    } else {
        "select opened default"
    };
    let mut ui = Ui::start(
        cx, name, "<?php
", settings, true,
    );
    std::fs::create_dir_all(ui.dir.join("sub")).unwrap();
    std::fs::write(ui.dir.join("sub/a.php"), "a").unwrap();
    std::fs::write(ui.dir.join("b.php"), "b").unwrap();
    let view = ui.window.read_with(&ui.cx, |w, _| w.project_view.clone());
    let dir = ui.dir.clone();
    ui.cx
        .update(|_, cx| view.update(cx, |view, cx| view.reload(&dir, cx)));
    open_tabs(&mut ui, &["sub/a.php", "b.php"]);
    let selected = |ui: &Ui| view.read_with(&ui.cx, |v, _| v.selected_path());
    // The tab opened last is shown; the tree selects its file only if asked to.
    assert_eq!(selected(&ui) == Some(ui.dir.join("b.php")), follow);
    // Switching to the other tab expands the folder and selects the file.
    let window = ui.window.clone();
    ui.cx.update(|w, cx| {
        window.update(cx, |this, cx| this.select_neighbor_tab(false, w, cx));
    });
    ui.cx.run_until_parked();
    assert_eq!(selected(&ui) == Some(ui.dir.join("sub/a.php")), follow);
    assert_eq!(
        view.read_with(&ui.cx, |v, _| v.is_expanded(&ui.dir.join("sub"))),
        follow
    );
}

#[gpui_kit::test]
fn the_tree_does_not_follow_the_tabs_by_default(cx: &mut TestAppContext) {
    check_the_tree_follows_the_tabs(cx, false);
}

#[gpui_kit::test]
fn the_tree_follows_the_tabs_with_always_select_opened_file(cx: &mut TestAppContext) {
    check_the_tree_follows_the_tabs(cx, true);
}

/// Every action in the open context menu, also in its submenus.
fn context_menu_actions(ui: &Ui) -> Vec<String> {
    fn collect(items: &[phpr_keymap::MenuItem], out: &mut Vec<String>) {
        for item in items {
            match item {
                phpr_keymap::MenuItem::Action(id) => out.push(id.as_str().to_owned()),
                phpr_keymap::MenuItem::Submenu(menu) => collect(&menu.items, out),
                phpr_keymap::MenuItem::Separator => {}
            }
        }
    }
    ui.window.read_with(&ui.cx, |w, _| {
        let mut out = Vec::new();
        if let Some(menu) = w.context_menu.as_ref().and_then(|c| c.menu.menus.first()) {
            collect(&menu.items, &mut out);
        }
        out
    })
}

fn open_project_options_menu(ui: &mut Ui) {
    let window = ui.window.clone();
    ui.cx.update(|_, cx| {
        window.update(cx, |this, cx| {
            this.open_project_options(Point::default(), cx);
        });
    });
}

fn is_checked(ui: &Ui, id: &str) -> bool {
    ui.window.read_with(&ui.cx, |w, _| {
        w.shortcuts
            .registry()
            .get(&phpr_keymap::ActionId::new(id))
            .is_some_and(|action| action.toggled == Some(true))
    })
}

fn tree_names(ui: &Ui) -> Vec<String> {
    let view = ui.window.read_with(&ui.cx, |w, _| w.project_view.clone());
    // `External Libraries` is no file of the project; its own test reads it.
    view.read_with(&ui.cx, |v, _| {
        let mut names = v.row_names();
        if names
            .last()
            .is_some_and(|name| name == "External Libraries")
        {
            names.pop();
        }
        names
    })
}

/// Reads the new files into the tree.
fn reload_tree(ui: &mut Ui) {
    let view = ui.window.read_with(&ui.cx, |w, _| w.project_view.clone());
    let dir = ui.dir.clone();
    ui.cx
        .update(|_, cx| view.update(cx, |view, cx| view.reload(&dir, cx)));
}

#[gpui_kit::test]
fn the_options_menu_has_behavior_appearance_sort_by_and_speed_search(cx: &mut TestAppContext) {
    let mut ui = Ui::start(cx, "options menu", "<?php\n", Settings::default(), true);
    open_project_options_menu(&mut ui);
    assert_eq!(
        context_menu_actions(&ui),
        [
            "ProjectView.OpenInPreviewTab",
            "ProjectView.AutoscrollToSource",
            "ProjectView.OpenDirectoriesWithSingleClick",
            "ProjectView.AutoscrollFromSource",
            "ViewInplaceComments",
            "ProjectView.SortByName",
            "ProjectView.SortByType",
            "ProjectView.SortByTimeDescending",
            "ProjectView.SortByTimeAscending",
            "ProjectView.FoldersAlwaysOnTop",
            "SpeedSearch",
        ]
    );
    // The defaults: sorted by name with the folders on top, nothing else checked.
    let checked: Vec<String> = context_menu_actions(&ui)
        .into_iter()
        .filter(|id| is_checked(&ui, id))
        .collect();
    assert_eq!(
        checked,
        ["ProjectView.SortByName", "ProjectView.FoldersAlwaysOnTop"]
    );
    ui.keys("escape");
}

#[gpui_kit::test]
fn choosing_an_option_changes_it_at_once_and_the_menu_shows_it(cx: &mut TestAppContext) {
    let mut ui = Ui::start(cx, "options choose", "<?php\n", Settings::default(), true);
    std::fs::create_dir_all(ui.dir.join("sub")).unwrap();
    std::fs::write(ui.dir.join("a.php"), "a").unwrap();
    reload_tree(&mut ui);
    let file = ui.dir.join("a.php");
    // One click opens nothing yet.
    tree_click(&mut ui, &file, 1);
    assert!(tab_names(&ui).is_empty());
    open_project_options_menu(&mut ui);
    choose_in_context_menu(&mut ui, "ProjectView.AutoscrollToSource");
    let options = ui.window.read_with(&ui.cx, |w, _| w.session.project_view());
    assert!(options.open_files_with_single_click);
    // Now it does, and the menu shows the check.
    tree_click(&mut ui, &file, 1);
    ui.wait("the file", |ui| tab_names(ui) == ["a.php".to_owned()]);
    open_project_options_menu(&mut ui);
    assert!(is_checked(&ui, "ProjectView.AutoscrollToSource"));
    assert!(!is_checked(
        &ui,
        "ProjectView.OpenDirectoriesWithSingleClick"
    ));
    // Choosing it again takes it back.
    choose_in_context_menu(&mut ui, "ProjectView.AutoscrollToSource");
    assert!(!ui.window.read_with(&ui.cx, |w, _| {
        w.session.project_view().open_files_with_single_click
    }));
    // The other options and the file details are kept the same way.
    for id in [
        "ProjectView.OpenInPreviewTab",
        "ProjectView.OpenDirectoriesWithSingleClick",
        "ProjectView.AutoscrollFromSource",
        "ViewInplaceComments",
    ] {
        open_project_options_menu(&mut ui);
        choose_in_context_menu(&mut ui, id);
    }
    let options = ui.window.read_with(&ui.cx, |w, _| w.session.project_view());
    assert!(options.preview_tab && options.open_directories_with_single_click);
    assert!(options.always_select_opened_file && options.show_file_details);
}

#[gpui_kit::test]
fn sort_by_orders_the_tree_and_folders_on_top_can_be_switched_off(cx: &mut TestAppContext) {
    let mut ui = Ui::start(cx, "options sort", "<?php\n", Settings::default(), true);
    std::fs::create_dir_all(ui.dir.join("zdir")).unwrap();
    for (name, seconds) in [("b.txt", 1_000), ("a.php", 3_000), ("c.php", 2_000)] {
        let path = ui.dir.join(name);
        std::fs::write(&path, "x").unwrap();
        let at = std::time::UNIX_EPOCH + Duration::from_secs(seconds);
        std::fs::File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(at)
            .unwrap();
    }
    reload_tree(&mut ui);
    let sort_as = |ui: &mut Ui, id: &str| {
        open_project_options_menu(ui);
        choose_in_context_menu(ui, id);
        tree_names(ui)
    };
    assert_eq!(
        tree_names(&ui),
        ["zdir", "a.php", "b.txt", "c.php", "test.php"]
    );
    assert_eq!(
        sort_as(&mut ui, "ProjectView.SortByType"),
        ["zdir", "a.php", "c.php", "test.php", "b.txt"]
    );
    assert_eq!(
        sort_as(&mut ui, "ProjectView.SortByTimeAscending"),
        ["zdir", "b.txt", "c.php", "a.php", "test.php"]
    );
    assert_eq!(
        sort_as(&mut ui, "ProjectView.SortByTimeDescending"),
        ["zdir", "test.php", "a.php", "c.php", "b.txt"]
    );
    // Without the folders on top the folder goes among the files, by its time.
    sort_as(&mut ui, "ProjectView.SortByTimeAscending");
    assert_eq!(
        sort_as(&mut ui, "ProjectView.FoldersAlwaysOnTop"),
        ["b.txt", "c.php", "a.php", "test.php", "zdir"]
    );
    // The menu keeps the radio mark.
    open_project_options_menu(&mut ui);
    assert!(is_checked(&ui, "ProjectView.SortByTimeAscending"));
    assert!(!is_checked(&ui, "ProjectView.SortByName"));
    assert!(!is_checked(&ui, "ProjectView.FoldersAlwaysOnTop"));
    ui.keys("escape");
}

#[gpui_kit::test]
fn expand_selected_and_collapse_all_open_and_close_the_whole_tree(cx: &mut TestAppContext) {
    let mut ui = Ui::start(cx, "expand all", "<?php\n", Settings::default(), true);
    std::fs::create_dir_all(ui.dir.join("src/a/b")).unwrap();
    std::fs::write(ui.dir.join("src/a/b/c.php"), "c").unwrap();
    std::fs::write(ui.dir.join(".gitignore"), "vendor/\n").unwrap();
    std::fs::create_dir_all(ui.dir.join("vendor/lib")).unwrap();
    reload_tree(&mut ui);
    let view = ui.window.read_with(&ui.cx, |w, _| w.project_view.clone());
    ui.cx
        .update(|_, cx| view.update(cx, |view, cx| view.expand_selected(cx)));
    // Everything is open except what `.gitignore` ignores.
    assert_eq!(
        tree_names(&ui),
        [
            "src",
            "  a",
            "    b",
            "      c.php",
            "vendor",
            ".gitignore",
            "test.php"
        ]
    );
    ui.cx
        .update(|_, cx| view.update(cx, |view, cx| view.collapse_all(cx)));
    assert_eq!(tree_names(&ui), ["src", "vendor", ".gitignore", "test.php"]);
}

#[gpui_kit::test]
fn typing_in_the_tree_is_a_speed_search_that_jumps_between_matches(cx: &mut TestAppContext) {
    let mut ui = Ui::start(cx, "speed search", "<?php\n", Settings::default(), true);
    for name in ["alpha.php", "server.php", "beta.php", "observer.php"] {
        std::fs::write(ui.dir.join(name), "x").unwrap();
    }
    reload_tree(&mut ui);
    let view = ui.window.read_with(&ui.cx, |w, _| w.project_view.clone());
    ui.cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            let focus = view.focus_handle(cx);
            window.focus(&focus, cx);
        });
    });
    let selected = |ui: &Ui| {
        view.read_with(&ui.cx, |v, _| v.selected_path())
            .and_then(|path| path.file_name().map(|n| n.to_string_lossy().into_owned()))
    };
    let text = |ui: &Ui| view.read_with(&ui.cx, |v, _| v.search_text().map(str::to_owned));
    ui.type_text("ver");
    assert_eq!(text(&ui).as_deref(), Some("ver"));
    assert_eq!(selected(&ui).as_deref(), Some("observer.php"));
    // `Up` and `Down` go from match to match, around the ends.
    ui.keys("down");
    assert_eq!(selected(&ui).as_deref(), Some("server.php"));
    ui.keys("up");
    assert_eq!(selected(&ui).as_deref(), Some("observer.php"));
    ui.keys("up");
    assert_eq!(selected(&ui).as_deref(), Some("server.php"));
    // `Backspace` widens it, more text narrows it.
    ui.keys("backspace");
    ui.keys("backspace");
    assert_eq!(text(&ui).as_deref(), Some("v"));
    ui.type_text("er");
    assert_eq!(text(&ui).as_deref(), Some("ver"));
    // `Escape` ends it and keeps the selection.
    ui.keys("escape");
    assert_eq!(text(&ui), None);
    assert!(selected(&ui).is_some_and(|name| name.contains("ver")));
    // `Enter` opens the selected file and ends the search.
    ui.type_text("alp");
    assert_eq!(selected(&ui).as_deref(), Some("alpha.php"));
    ui.keys("enter");
    ui.wait("the file", |ui| tab_names(ui) == ["alpha.php".to_owned()]);
    assert_eq!(text(&ui), None);
}

#[gpui_kit::test]
fn the_speed_search_entry_of_the_menu_starts_an_empty_search(cx: &mut TestAppContext) {
    let mut ui = Ui::start(
        cx,
        "speed search menu",
        "<?php\n",
        Settings::default(),
        true,
    );
    open_project_options_menu(&mut ui);
    choose_in_context_menu(&mut ui, "SpeedSearch");
    let view = ui.window.read_with(&ui.cx, |w, _| w.project_view.clone());
    assert_eq!(
        view.read_with(&ui.cx, |v, _| v.search_text().map(str::to_owned)),
        Some(String::new())
    );
    // The entry shows what PhpStorm shows: any symbol starts the search.
    let shortcut = ui.window.read_with(&ui.cx, |w, _| {
        w.shortcuts
            .shortcut_text(&phpr_keymap::ActionId::new("SpeedSearch"))
    });
    assert_eq!(shortcut.as_deref(), Some("Ctrl+F or any symbol"));
}

/// Settings with these recent projects, newest first.
fn recent(paths: &[&PathBuf]) -> Settings {
    let mut settings = Settings::default();
    for (index, path) in paths.iter().rev().enumerate() {
        settings.add_recent_project(&path.to_string_lossy(), index as u64);
    }
    settings
}

#[gpui_kit::test]
fn the_welcome_screen_shows_while_nothing_is_open(cx: &mut TestAppContext) {
    let ui = Ui::welcome(cx, "welcome shows", Settings::default());
    assert!(ui.window.read_with(&ui.cx, |w, cx| w.welcome_visible(cx)));
    let ui2 = Ui::open(
        cx,
        "welcome hidden",
        "<?php
",
    );
    assert!(!ui2.window.read_with(&ui2.cx, |w, cx| w.welcome_visible(cx)));
}

#[gpui_kit::test]
fn a_missing_file_chooser_is_said_on_the_welcome_screen(cx: &mut TestAppContext) {
    use crate::file_dialog::{ChooserError, Chosen};

    let mut ui = Ui::welcome(cx, "welcome no chooser", Settings::default());
    let window = ui.window.clone();
    let mut answer = |chosen: Chosen| {
        let path = ui
            .cx
            .update(|_, cx| window.update(cx, |this, cx| this.chosen_path(chosen, cx)));
        ui.cx.run_until_parked();
        let message = window.read_with(&ui.cx, |w, _| w.message.as_ref().map(|(_, t)| t.clone()));
        (path, message, ui.cx.debug_bounds("status-bar").is_some())
    };
    // Cancelled: nothing to say, and the screen has no status bar.
    assert_eq!(answer(Ok(None)), (None, None, false));
    let (path, message, shown) = answer(Err(ChooserError::Missing));
    assert_eq!(path, None);
    assert!(message.is_some_and(|text| text.contains("zenity")));
    assert!(shown);
}

#[gpui_kit::test]
fn typing_searches_and_enter_opens_the_selected_recent_project(cx: &mut TestAppContext) {
    let base = std::env::temp_dir().join(format!("phpr-welcome-{}", std::process::id()));
    let shop = base.join("shop");
    let blog = base.join("blog");
    std::fs::create_dir_all(&shop).unwrap();
    std::fs::create_dir_all(&blog).unwrap();
    let mut ui = Ui::welcome(cx, "welcome search", recent(&[&blog, &shop]));
    ui.keys("down");
    assert_eq!(ui.window.read_with(&ui.cx, |w, _| w.welcome.selected()), 1);
    ui.keys("up");
    ui.type_text("sho");
    assert_eq!(ui.window.read_with(&ui.cx, |w, _| w.welcome.query()), "sho");
    ui.keys("escape");
    assert_eq!(ui.window.read_with(&ui.cx, |w, _| w.welcome.query()), "");
    ui.type_text("shop");
    ui.keys("enter");
    ui.wait("the project to open", |ui| {
        ui.window.read_with(&ui.cx, |w, cx| !w.welcome_visible(cx))
    });
    let root = ui
        .window
        .read_with(&ui.cx, |w, cx| w.project_view.read(cx).project_root());
    assert_eq!(root.as_deref().map(|p| p.ends_with("shop")), Some(true));
    let _ = std::fs::remove_dir_all(&base);
}

#[gpui_kit::test]
fn a_recent_project_that_cannot_be_found_stays_in_the_list(cx: &mut TestAppContext) {
    let gone = std::env::temp_dir().join(format!("phpr-gone-{}", std::process::id()));
    let mut ui = Ui::welcome(cx, "welcome gone", recent(&[&gone]));
    ui.keys("enter");
    assert!(ui.window.read_with(&ui.cx, |w, cx| w.welcome_visible(cx)));
    let left = ui
        .window
        .read_with(&ui.cx, |w, _| w.session.recent_projects());
    assert_eq!(left.len(), 1, "{left:?}");
}

#[gpui_kit::test]
fn close_project_shows_the_welcome_screen_and_is_remembered(cx: &mut TestAppContext) {
    let mut ui = Ui::start(
        cx,
        "close project",
        "<?php
",
        Settings::default(),
        true,
    );
    assert!(!ui.window.read_with(&ui.cx, |w, cx| w.welcome_visible(cx)));
    let window = ui.window.clone();
    ui.cx.update(|handle, cx| {
        window.update(cx, |w, cx| {
            w.perform(&phpr_keymap::ActionId::new("CloseProject"), handle, cx);
        });
    });
    ui.cx.run_until_parked();
    let (welcome, root, closed, recent) = ui.window.read_with(&ui.cx, |w, cx| {
        (
            w.welcome_visible(cx),
            w.project_view.read(cx).project_root(),
            w.session.project_closed(),
            w.session.recent_projects(),
        )
    });
    assert_eq!(root, None);
    assert!(welcome);
    assert!(closed);
    // The project stays in the list of recent projects.
    assert_eq!(recent.len(), 1);
}

/// The ids of the entries of the open `File | Recent Projects` group.
fn recent_menu_ids(ui: &Ui) -> Vec<String> {
    ui.window.read_with(&ui.cx, |w, _| {
        let mut ids = Vec::new();
        for menu in &w.main_menu.menus {
            for item in &menu.items {
                if let phpr_keymap::MenuItem::Submenu(sub) = item
                    && sub.id == "$LRU"
                {
                    for entry in &sub.items {
                        match entry {
                            phpr_keymap::MenuItem::Action(id) => ids.push(id.as_str().to_owned()),
                            _ => ids.push("-".to_owned()),
                        }
                    }
                }
            }
        }
        ids
    })
}

fn perform(ui: &mut Ui, action: &str) {
    let window = ui.window.clone();
    let action = phpr_keymap::ActionId::new(action);
    ui.cx.update(|handle, cx| {
        window.update(cx, |w, cx| w.perform(&action, handle, cx));
    });
    ui.cx.run_until_parked();
}

#[gpui_kit::test]
fn recent_projects_are_in_the_file_menu_and_open_from_there(cx: &mut TestAppContext) {
    let base = std::env::temp_dir().join(format!("phpr-lru-{}", std::process::id()));
    let shop = base.join("shop");
    let blog = base.join("blog");
    std::fs::create_dir_all(&shop).unwrap();
    std::fs::create_dir_all(&blog).unwrap();
    let mut ui = Ui::welcome(cx, "recent menu", recent(&[&blog, &shop]));
    let ids = recent_menu_ids(&ui);
    assert_eq!(
        ids[..4],
        [
            "OpenRecentProject0",
            "OpenRecentProject1",
            "ClearRecentProjects",
            "-"
        ]
    );
    // The entries are worded with the paths, newest first.
    let text = ui.window.read_with(&ui.cx, |w, _| {
        let id = phpr_keymap::ActionId::new("OpenRecentProject1");
        w.shortcuts.registry().get(&id).map(|a| a.text.clone())
    });
    assert_eq!(text, Some(shop.to_string_lossy().into_owned()));
    perform(&mut ui, "OpenRecentProject1");
    ui.wait("the project to open", |ui| {
        ui.window.read_with(&ui.cx, |w, cx| !w.welcome_visible(cx))
    });
    let root = ui
        .window
        .read_with(&ui.cx, |w, cx| w.project_view.read(cx).project_root());
    assert_eq!(root.as_deref().map(|p| p.ends_with("shop")), Some(true));
    // The opened project is the first entry now.
    let first = ui
        .window
        .read_with(&ui.cx, |w, _| w.session.recent_projects());
    assert!(first[0].ends_with("shop"), "{first:?}");
    let _ = std::fs::remove_dir_all(&base);
}

#[gpui_kit::test]
fn clear_list_empties_the_recent_projects(cx: &mut TestAppContext) {
    let base = std::env::temp_dir().join(format!("phpr-lru-clear-{}", std::process::id()));
    std::fs::create_dir_all(&base).unwrap();
    let mut ui = Ui::welcome(cx, "recent clear", recent(&[&base]));
    perform(&mut ui, "ClearRecentProjects");
    assert!(
        ui.window
            .read_with(&ui.cx, |w, _| w.session.recent_projects().is_empty())
    );
    assert_eq!(recent_menu_ids(&ui), ["ManageRecentProjects"]);
    let _ = std::fs::remove_dir_all(&base);
}

#[gpui_kit::test]
fn projects_that_cannot_be_found_are_marked_and_the_others_are_not(cx: &mut TestAppContext) {
    let base = std::env::temp_dir().join(format!("phpr-missing-{}", std::process::id()));
    let there = base.join("there");
    let gone = base.join("gone");
    std::fs::create_dir_all(&there).unwrap();
    let mut ui = Ui::welcome(cx, "missing marks", recent(&[&gone, &there]));
    let gone_text = gone.to_string_lossy().into_owned();
    ui.wait("the check of the folders", |ui| {
        ui.window
            .read_with(&ui.cx, |w, _| w.welcome.is_missing(&gone_text))
    });
    let there_text = there.to_string_lossy().into_owned();
    assert!(
        !ui.window
            .read_with(&ui.cx, |w, _| w.welcome.is_missing(&there_text))
    );
    // Both stay in the list.
    let all = ui
        .window
        .read_with(&ui.cx, |w, _| w.session.recent_projects());
    assert_eq!(all.len(), 2);
    let _ = std::fs::remove_dir_all(&base);
}

#[gpui_kit::test]
fn delete_removes_the_selected_project_from_the_list(cx: &mut TestAppContext) {
    let base = std::env::temp_dir().join(format!("phpr-delete-{}", std::process::id()));
    let (a, b) = (base.join("a"), base.join("b"));
    let mut ui = Ui::welcome(cx, "welcome delete", recent(&[&a, &b]));
    ui.keys("down delete");
    let (left, selected, menu) = ui.window.read_with(&ui.cx, |w, _| {
        (
            w.session.recent_projects(),
            w.welcome.selected(),
            recent_menu_ids(&ui),
        )
    });
    assert_eq!(left, [a.to_string_lossy().into_owned()]);
    assert_eq!(selected, 0);
    assert_eq!(menu[0], "OpenRecentProject0");
    assert_ne!(menu[1], "OpenRecentProject1");
}

#[gpui_kit::test]
fn the_menu_of_a_project_opens_removes_and_greys_what_a_missing_folder_cannot(
    cx: &mut TestAppContext,
) {
    let gone = std::env::temp_dir().join(format!("phpr-menu-gone-{}", std::process::id()));
    let mut ui = Ui::welcome(cx, "welcome menu", recent(&[&gone]));
    let path = gone.to_string_lossy().into_owned();
    let window = ui.window.clone();
    let opened = path.clone();
    ui.cx.update(|_, cx| {
        window.update(cx, |w, cx| {
            w.open_recent_project_menu(opened, true, Point::default(), cx);
        });
    });
    let (ids, unavailable) = ui.window.read_with(&ui.cx, |w, _| {
        let menu = w.context_menu.as_ref().unwrap();
        (context_menu_actions(&ui), menu.unavailable.clone())
    });
    assert_eq!(ids, ["PHPR.WelcomeOpen", "PHPR.WelcomeRemove", "RevealIn"]);
    let off: Vec<_> = unavailable.iter().map(|id| id.as_str()).collect();
    assert_eq!(off, ["PHPR.WelcomeOpen", "RevealIn"]);
    perform_in_context_menu(&mut ui, "PHPR.WelcomeRemove");
    let left = ui
        .window
        .read_with(&ui.cx, |w, _| w.session.recent_projects());
    assert!(left.is_empty(), "{left:?}");
}

/// Chooses an entry of the context menu that is open.
fn perform_in_context_menu(ui: &mut Ui, action: &str) {
    let window = ui.window.clone();
    let action = phpr_keymap::ActionId::new(action);
    ui.cx.update(|handle, cx| {
        window.update(cx, |w, cx| w.perform_context(&action, handle, cx));
    });
    ui.cx.run_until_parked();
}

#[gpui_kit::test]
fn the_branch_of_a_project_in_a_repository_is_shown(cx: &mut TestAppContext) {
    let base = std::env::temp_dir().join(format!("phpr-branch-{}", std::process::id()));
    let repo = base.join("repo");
    let plain = base.join("plain");
    std::fs::create_dir_all(repo.join(".git")).unwrap();
    std::fs::write(
        repo.join(".git/HEAD"),
        "ref: refs/heads/topic
",
    )
    .unwrap();
    std::fs::create_dir_all(&plain).unwrap();
    let mut ui = Ui::welcome(cx, "welcome branch", recent(&[&repo, &plain]));
    let repo_text = repo.to_string_lossy().into_owned();
    ui.wait("the branch", |ui| {
        ui.window
            .read_with(&ui.cx, |w, _| w.welcome.branch(&repo_text).is_some())
    });
    let (branch, none) = ui.window.read_with(&ui.cx, |w, _| {
        (
            w.welcome.branch(&repo_text).map(str::to_owned),
            w.welcome
                .branch(&plain.to_string_lossy())
                .map(str::to_owned),
        )
    });
    assert_eq!(branch.as_deref(), Some("topic"));
    assert_eq!(none, None);
    let _ = std::fs::remove_dir_all(&base);
}

/// Opens `Clone Repository` as the button of the Welcome screen does.
fn open_clone_dialog(ui: &mut Ui) {
    let window = ui.window.clone();
    ui.cx.update(|handle, cx| {
        window.update(cx, |w, cx| w.open_clone_dialog(handle, cx));
    });
    ui.cx.run_until_parked();
}

fn clone_state(ui: &Ui) -> Option<(String, String, Option<String>, bool)> {
    ui.window.read_with(&ui.cx, |w, _| {
        w.clone_dialog.as_ref().map(|d| {
            (
                d.url_text(),
                d.directory_text(),
                d.problem().map(str::to_owned),
                d.is_running(),
            )
        })
    })
}

/// A repository with one commit, for cloning.
fn clone_source(base: &std::path::Path) -> PathBuf {
    let source = base.join("source");
    std::fs::create_dir_all(&source).unwrap();
    for args in [
        vec!["init", "-q", "-b", "main"],
        vec!["config", "user.name", "t"],
        vec!["config", "user.email", "t@example.com"],
        vec!["config", "commit.gpgsign", "false"],
    ] {
        let status = std::process::Command::new("git")
            .arg("-C")
            .arg(&source)
            .args(&args)
            .status()
            .unwrap();
        assert!(status.success());
    }
    std::fs::write(source.join("index.php"), "<?php\n").unwrap();
    for args in [vec!["add", "."], vec!["commit", "-q", "-m", "first"]] {
        let status = std::process::Command::new("git")
            .arg("-C")
            .arg(&source)
            .args(&args)
            .status()
            .unwrap();
        assert!(status.success());
    }
    source
}

#[gpui_kit::test]
fn the_clone_dialog_names_the_directory_after_the_url_and_closes_with_escape(
    cx: &mut TestAppContext,
) {
    let mut ui = Ui::welcome(cx, "clone names", Settings::default());
    assert!(clone_state(&ui).is_none());
    open_clone_dialog(&mut ui);
    ui.type_text("https://github.com/team/app.git");
    let (url, directory, _, _) = clone_state(&ui).unwrap();
    assert_eq!(url, "https://github.com/team/app.git");
    assert!(directory.ends_with("app"), "{directory}");
    // A directory typed by the user stays when the URL changes.
    ui.keys("tab ctrl-a");
    ui.type_text("/somewhere/mine");
    ui.keys("tab");
    ui.type_text("x");
    let (_, directory, _, _) = clone_state(&ui).unwrap();
    assert_eq!(directory, "/somewhere/mine");
    ui.keys("escape");
    assert!(clone_state(&ui).is_none());
}

#[gpui_kit::test]
fn scratch_files_are_created_in_scratches_and_consoles_and_opened(cx: &mut TestAppContext) {
    let mut ui = Ui::start(cx, "scratches", "<?php\n", Settings::default(), true);
    let root = ui.dir.join("..").join("phpr-scratches-test");
    let _ = std::fs::remove_dir_all(&root);
    let view = ui.window.read_with(&ui.cx, |w, _| w.project_view.clone());
    let at = root.clone();
    ui.cx
        .update(|_, cx| view.update(cx, |view, cx| view.set_scratch_root(&at, cx)));
    ui.cx.run_until_parked();
    // The node is the last row and starts closed.
    let names = view.read_with(&ui.cx, |v, _| v.row_names());
    assert_eq!(
        names.last().map(String::as_str),
        Some("Scratches and Consoles")
    );
    assert!(!names.iter().any(|name| name.trim() == "Scratches"));
    // `New Scratch File` in PHP creates `scratch.php`, a second one `scratch_1.php`.
    let window = ui.window.clone();
    for _ in 0..2 {
        ui.cx.update(|w, cx| {
            window.update(cx, |this, cx| {
                this.create_scratch(super::scratch::LANGUAGES[0], w, cx);
            });
        });
        ui.cx.run_until_parked();
    }
    let folder = root.join("scratches");
    assert_eq!(
        std::fs::read_to_string(folder.join("scratch.php")).unwrap(),
        "<?php\n\n"
    );
    assert!(folder.join("scratch_1.php").is_file());
    let names = view.read_with(&ui.cx, |v, _| v.row_names());
    assert!(
        names.iter().any(|name| name.trim() == "Scratches"),
        "{names:?}"
    );
    assert!(
        names.iter().any(|name| name.trim() == "scratch_1.php"),
        "{names:?}"
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[gpui_kit::test]
fn external_libraries_lists_the_language_level_and_the_packages_of_vendor(cx: &mut TestAppContext) {
    let mut ui = Ui::start(cx, "libraries", "<?php\n", Settings::default(), true);
    let vendor = ui.dir.join("vendor");
    std::fs::create_dir_all(vendor.join("psr/log")).unwrap();
    std::fs::create_dir_all(vendor.join("symfony/console")).unwrap();
    std::fs::write(
        ui.dir.join("composer.json"),
        r#"{"require": {"php": ">=8.2"}}"#,
    )
    .unwrap();
    let libraries = crate::project_view::libraries_of(&ui.dir);
    let view = ui.window.read_with(&ui.cx, |w, _| w.project_view.clone());
    ui.cx
        .update(|_, cx| view.update(cx, |view, cx| view.set_libraries(libraries, cx)));
    ui.cx.run_until_parked();
    // The node is closed: one row.
    let names = view.read_with(&ui.cx, |v, _| v.row_names());
    assert_eq!(names.last().map(String::as_str), Some("External Libraries"));
    // Two clicks open it.
    ui.cx.update(|_, cx| {
        view.update(cx, |view, cx| {
            view.clicked(std::path::Path::new("External Libraries"), 2, cx);
        });
    });
    ui.cx.run_until_parked();
    let names = view.read_with(&ui.cx, |v, _| v.row_names());
    let tail: Vec<&str> = names.iter().rev().take(4).map(|name| name.trim()).collect();
    assert_eq!(
        tail,
        [
            "symfony/console",
            "psr/log",
            "< PHP >=8.2 >",
            "External Libraries"
        ]
    );
    // A row of the node is no file: no action of the project applies to it.
    let index = names.len() - 1;
    // The selector must live as long as the program; a test may leak it.
    let selector: &'static str = Box::leak(format!("row-{index}").into_boxed_str());
    let bounds = ui.cx.debug_bounds(selector).expect("the row of psr/log");
    ui.cx.simulate_click(bounds.center(), Modifiers::default());
    ui.cx.run_until_parked();
    let selected = view.read_with(&ui.cx, |v, _| v.selected_path());
    assert_eq!(selected, None);
}

#[gpui_kit::test]
fn a_click_into_the_url_of_the_clone_dialog_puts_the_caret_there(cx: &mut TestAppContext) {
    let mut ui = Ui::welcome(cx, "clone caret", Settings::default());
    ui.cx.simulate_resize(size(px(1200.0), px(800.0)));
    open_clone_dialog(&mut ui);
    ui.type_text("abc");
    let bounds = ui
        .cx
        .debug_bounds("clone-field-URL:")
        .expect("the URL field");
    ui.cx.simulate_click(
        point(bounds.left() + px(9.0), bounds.center().y),
        Modifiers::default(),
    );
    ui.cx.run_until_parked();
    ui.type_text("X");
    let (url, _, _, _) = clone_state(&ui).unwrap();
    assert_eq!(url, "Xabc");
}

#[gpui_kit::test]
fn the_clone_dialog_refuses_what_cannot_work_and_stays_open(cx: &mut TestAppContext) {
    let mut ui = Ui::welcome(cx, "clone refuses", Settings::default());
    open_clone_dialog(&mut ui);
    ui.keys("enter");
    let (_, _, problem, running) = clone_state(&ui).unwrap();
    assert_eq!(problem.as_deref(), Some("Enter the URL of the repository"));
    assert!(!running);
    // Typing takes the message away again.
    ui.type_text("-x");
    assert_eq!(clone_state(&ui).unwrap().2, None);
    ui.keys("enter");
    assert_eq!(
        clone_state(&ui).unwrap().2.as_deref(),
        Some("The URL must not start with a dash")
    );
}

#[gpui_kit::test]
fn a_repository_is_cloned_and_opened_as_the_project(cx: &mut TestAppContext) {
    let base = std::env::temp_dir().join(format!("phpr-clone-ui-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    let source = clone_source(&base);
    let target = base.join("clones").join("app");
    let mut ui = Ui::welcome(cx, "clone works", Settings::default());
    open_clone_dialog(&mut ui);
    ui.type_text(&source.to_string_lossy());
    ui.keys("tab ctrl-a");
    ui.type_text(&target.to_string_lossy());
    ui.keys("enter");
    // The window shows the progress on a timer, which the test moves.
    run_until(&mut ui, &|ui| {
        ui.window.read_with(&ui.cx, |w, cx| {
            w.clone_dialog.is_none() && !w.welcome_visible(cx)
        })
    });
    let root = ui
        .window
        .read_with(&ui.cx, |w, cx| w.project_view.read(cx).project_root());
    assert_eq!(
        root.map(|root| root.ends_with("app")),
        Some(true),
        "the clone is the project"
    );
    assert!(target.join("index.php").is_file());
    let _ = std::fs::remove_dir_all(&base);
}

#[gpui_kit::test]
fn a_failed_clone_says_what_git_said_and_the_dialog_stays(cx: &mut TestAppContext) {
    let base = std::env::temp_dir().join(format!("phpr-clone-ui-fail-{}", std::process::id()));
    std::fs::create_dir_all(&base).unwrap();
    let target = base.join("app");
    let mut ui = Ui::welcome(cx, "clone fails", Settings::default());
    open_clone_dialog(&mut ui);
    ui.type_text(&base.join("no such repository").to_string_lossy());
    ui.keys("tab ctrl-a");
    ui.type_text(&target.to_string_lossy());
    ui.keys("enter");
    run_until(&mut ui, &|ui| {
        clone_state(ui).is_some_and(|(_, _, problem, running)| problem.is_some() && !running)
    });
    let problem = clone_state(&ui).unwrap().2.unwrap();
    assert!(problem.contains("fatal"), "{problem}");
    assert!(!target.exists());
    let _ = std::fs::remove_dir_all(&base);
}

/// The target, shown folder, folder names and selected name of the `New Project` dialog.
type NewProjectView = (Target, Option<PathBuf>, Vec<String>, Option<String>);

/// What the `New Project` dialog shows, or `None` while it is closed.
fn new_project_state(ui: &Ui) -> Option<NewProjectView> {
    ui.window.read_with(&ui.cx, |w, _| {
        w.new_project_dialog.as_ref().map(|d| {
            (
                d.target(),
                d.folder().map(std::path::Path::to_path_buf),
                d.names(),
                d.selected_name().map(str::to_owned),
            )
        })
    })
}

/// Opens the dialog as the button of the Welcome screen does and shows `folder` in it.
fn open_new_project_dialog(ui: &mut Ui, folder: &std::path::Path) {
    let window = ui.window.clone();
    ui.cx.update(|handle, cx| {
        window.update(cx, |w, cx| {
            w.open_new_project_dialog(handle, cx);
            w.set_new_project_distributions(Vec::new(), cx);
            w.show_new_project_folder(folder.to_path_buf(), cx);
        });
    });
    run_until(ui, &|ui| {
        new_project_state(ui).is_some_and(|(_, shown, _, _)| shown.as_deref() == Some(folder))
    });
}

#[gpui_kit::test]
fn the_new_project_dialog_browses_the_folders_of_this_system(cx: &mut TestAppContext) {
    let base = std::env::temp_dir().join(format!("phpr-new-project-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    for name in ["beta/inner", "Alpha"] {
        std::fs::create_dir_all(base.join(name)).unwrap();
    }
    std::fs::write(base.join("file.txt"), "x").unwrap();
    let mut ui = Ui::welcome(cx, "new project browse", Settings::default());
    open_new_project_dialog(&mut ui, &base);
    let (target, _, names, selected) = new_project_state(&ui).unwrap();
    assert_eq!(target, Target::Local);
    assert_eq!(names, ["Alpha", "beta"], "only folders, sorted");
    assert_eq!(selected, None);
    // Down selects, Right goes into the folder, Left back out.
    ui.keys("down down right");
    run_until(&mut ui, &|ui| {
        new_project_state(ui).is_some_and(|(_, shown, _, _)| shown == Some(base.join("beta")))
    });
    assert_eq!(new_project_state(&ui).unwrap().2, ["inner"]);
    ui.keys("left");
    run_until(&mut ui, &|ui| {
        new_project_state(ui).is_some_and(|(_, shown, _, _)| shown.as_deref() == Some(&*base))
    });
    ui.keys("escape");
    assert!(new_project_state(&ui).is_none());
    let _ = std::fs::remove_dir_all(&base);
}

#[gpui_kit::test]
fn the_new_project_dialog_opens_the_selected_folder_as_the_project(cx: &mut TestAppContext) {
    let base = std::env::temp_dir().join(format!("phpr-new-project-open-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(base.join("app")).unwrap();
    let mut ui = Ui::welcome(cx, "new project open", Settings::default());
    open_new_project_dialog(&mut ui, &base);
    ui.keys("down enter");
    ui.cx.run_until_parked();
    assert!(new_project_state(&ui).is_none());
    let root = ui
        .window
        .read_with(&ui.cx, |w, cx| w.project_view.read(cx).project_root());
    assert_eq!(root.map(|root| root.ends_with("app")), Some(true));
    let _ = std::fs::remove_dir_all(&base);
}

#[gpui_kit::test]
fn the_new_project_dialog_switches_to_wsl_and_back_with_tab(cx: &mut TestAppContext) {
    let base = std::env::temp_dir().join(format!("phpr-new-project-wsl-{}", std::process::id()));
    std::fs::create_dir_all(base.join("app")).unwrap();
    let mut ui = Ui::welcome(cx, "new project wsl", Settings::default());
    // No running distribution (set by the helper, so that `wsl.exe` is not asked).
    open_new_project_dialog(&mut ui, &base);
    ui.keys("tab");
    let (target, folder, names, _) = new_project_state(&ui).unwrap();
    assert_eq!(target, Target::Wsl);
    assert_eq!((folder, names.len()), (None, 0), "nothing to browse");
    let distros = ui.window.read_with(&ui.cx, |w, _| {
        w.new_project_dialog
            .as_ref()
            .and_then(|d| d.distributions().map(<[String]>::len))
    });
    assert_eq!(distros, Some(0));
    // The third target is Docker, then it starts again.
    ui.keys("tab");
    assert_eq!(new_project_state(&ui).unwrap().0, Target::Docker);
    ui.keys("tab");
    assert_eq!(new_project_state(&ui).unwrap().0, Target::Local);
    ui.keys("escape");
    assert!(new_project_state(&ui).is_none());
    let _ = std::fs::remove_dir_all(&base);
}

/// A stand-in `docker` that knows one Compose service (`php`, with the project folder mounted at
/// `/app` and a volume over `/app/vendor`), one container and one image. Returns its path.
fn fake_docker(dir: &std::path::Path, project: &std::path::Path) -> PathBuf {
    let source = project.to_string_lossy().replace('\\', "\\\\");
    let compose = format!(
        r#"{{"services":{{"php":{{"volumes":[{{"type":"bind","source":"{source}","target":"/app"}},{{"type":"volume","target":"/app/vendor"}}]}}}}}}"#
    );
    std::fs::write(dir.join("compose.json"), compose).unwrap();
    let json = dir.join("compose.json");
    let (name, script) = if cfg!(windows) {
        (
            "docker.cmd",
            format!(
                "@echo off\r\nif \"%1\"==\"compose\" if \"%2\"==\"ps\" (echo php& exit /b 0)\r\nif \"%1\"==\"compose\" if \"%2\"==\"exec\" (echo 8.3.6& echo /usr/local/bin/php& exit /b 0)\r\nif \"%2\"==\"config\" if \"%3\"==\"--services\" (echo php& exit /b 0)\r\nif \"%2\"==\"config\" (type \"{}\"& exit /b 0)\r\nif \"%1\"==\"ps\" (echo a1\tshop-php-1\tphp:8.3-cli\trunning& exit /b 0)\r\necho php:8.3-cli\r\n",
                json.display()
            ),
        )
    } else {
        (
            "docker",
            format!(
                "#!/bin/sh\ncase \"$1 $2 $3\" in\n'compose ps --status') echo php ;;\n'compose exec -T') printf '8.3.6\\n/usr/local/bin/php\\n' ;;\n'compose config --services') echo php ;;\n'compose config --format') cat '{}' ;;\n'ps -a --format') printf 'a1\tshop-php-1\tphp:8.3-cli\trunning\n' ;;\n*) echo php:8.3-cli ;;\nesac\n",
                json.display()
            ),
        )
    };
    let path = dir.join(name);
    std::fs::write(&path, script).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    path
}

/// Opens the dialog on `folder`, with the stand-in `docker`, and switches to the Docker target.
fn open_docker_dialog(ui: &mut Ui, folder: &std::path::Path, docker: &std::path::Path) {
    open_new_project_dialog(ui, folder);
    ui.window.update(&mut ui.cx, |w, _| {
        if let Some(dialog) = &mut w.new_project_dialog {
            dialog.use_docker_program(&docker.to_string_lossy());
        }
    });
    let window = ui.window.clone();
    ui.cx.update(|_, cx| {
        window.update(cx, |w, cx| w.set_new_project_target(Target::Docker, cx));
    });
    run_until(ui, &|ui| {
        let problem = ui.window.read_with(&ui.cx, |w, _| {
            w.new_project_dialog
                .as_ref()
                .and_then(|d| d.problem().map(str::to_owned))
        });
        assert_eq!(problem, None, "Docker's answer");
        docker_sources(ui).is_some()
    });
}

fn docker_sources(ui: &Ui) -> Option<Vec<String>> {
    ui.window.read_with(&ui.cx, |w, _| {
        w.new_project_dialog
            .as_ref()
            .and_then(|d| d.docker_sources())
    })
}

fn docker_mount(ui: &Ui) -> Option<super::new_project_dialog::MountState> {
    ui.window.read_with(&ui.cx, |w, _| {
        w.new_project_dialog
            .as_ref()
            .map(|d| d.docker_mount().clone())
    })
}

fn choose_docker_source(ui: &mut Ui, index: usize) {
    let window = ui.window.clone();
    ui.cx
        .update(|_, cx| window.update(cx, |w, cx| w.choose_docker_source_for_test(index, cx)));
}

#[gpui_kit::test]
fn a_docker_project_is_saved_with_the_folder_the_container_sees(cx: &mut TestAppContext) {
    let base = std::env::temp_dir().join(format!("phpr-new-project-docker-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let project = base.join("shop");
    std::fs::create_dir_all(&project).unwrap();
    let docker = fake_docker(&base, &project);
    let mut ui = Ui::welcome(cx, "new project docker", Settings::default());
    open_docker_dialog(&mut ui, &project, &docker);
    assert_eq!(new_project_state(&ui).unwrap().0, Target::Docker);
    assert_eq!(docker_sources(&ui), Some(vec!["php".to_owned()]));
    // Nothing is chosen yet, so the dialog stays open.
    ui.keys("enter");
    assert!(new_project_state(&ui).is_some());
    choose_docker_source(&mut ui, 0);
    run_until(&mut ui, &|ui| {
        matches!(
            docker_mount(ui),
            Some(super::new_project_dialog::MountState::Mounted(_))
        )
    });
    let Some(super::new_project_dialog::MountState::Mounted(check)) = docker_mount(&ui) else {
        panic!("not mounted");
    };
    assert_eq!(check.workdir.as_deref(), Some("/app"));
    assert_eq!(check.covered, ["/app/vendor"]);
    ui.keys("enter");
    ui.cx.run_until_parked();
    assert!(new_project_state(&ui).is_none());
    let saved = ui.window.read_with(&ui.cx, |w, _| {
        w.session
            .docker_target(&phpr_project::project_key(&project))
    });
    assert_eq!(
        saved,
        Some(phpr_project::DockerTarget {
            kind: phpr_project::DockerKind::Service,
            name: "php".to_owned(),
            workdir: "/app".to_owned(),
            ..Default::default()
        })
    );
    let _ = std::fs::remove_dir_all(&base);
}

#[gpui_kit::test]
fn a_folder_the_container_does_not_mount_is_not_opened(cx: &mut TestAppContext) {
    let base =
        std::env::temp_dir().join(format!("phpr-new-project-nomount-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let project = base.join("shop");
    let other = base.join("other");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::create_dir_all(&other).unwrap();
    let docker = fake_docker(&base, &project);
    let mut ui = Ui::welcome(cx, "new project nomount", Settings::default());
    open_docker_dialog(&mut ui, &other, &docker);
    choose_docker_source(&mut ui, 0);
    run_until(&mut ui, &|ui| {
        docker_mount(ui) == Some(super::new_project_dialog::MountState::NotMounted)
    });
    ui.keys("enter");
    assert!(new_project_state(&ui).is_some(), "the dialog stays open");
    let saved = ui.window.read_with(&ui.cx, |w, _| {
        w.session.docker_target(&phpr_project::project_key(&other))
    });
    assert_eq!(saved, None);
    let _ = std::fs::remove_dir_all(&base);
}

#[gpui_kit::test]
fn the_stash_dialog_stashes_and_the_stash_tab_applies_drops_and_clears(cx: &mut TestAppContext) {
    use crate::stash_view::Operation;

    let mut ui = Ui::start(cx, "git stash", "one\n", Settings::default(), true);
    let dir = ui.dir.clone();
    let file = dir.join("test.php");
    git(&dir, &["init", "-q", "-b", "main"]);
    git(&dir, &["add", "test.php"]);
    git(&dir, &["commit", "-qm", "First version"]);
    let window = ui.window.clone();
    ui.cx
        .update(|w, cx| window.update(cx, |this, cx| this.open_file(&file, w, cx)));
    ui.wait("the repository", |ui| {
        ui.cx.executor().advance_clock(Duration::from_secs(11));
        ui.window.read_with(&ui.cx, |w, _| w.repository.is_some())
    });
    std::fs::write(&file, "two\n").unwrap();

    // `Git | Stash Changes...`: a message, then `Enter`.
    ui.cx
        .update(|w, cx| window.update(cx, |this, cx| this.open_stash_dialog(w, cx)));
    assert!(ui.window.read_with(&ui.cx, |w, _| w.stash_dialog.is_some()));
    ui.type_text("my stash");
    ui.keys("enter");
    ui.wait("the stash", |ui| {
        ui.window.read_with(&ui.cx, |w, _| {
            w.stash_dialog.is_none() && w.git_tabs.stash_view().is_some()
        })
    });
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "one\n");
    let stash = ui
        .window
        .read_with(&ui.cx, |w, _| w.git_tabs.stash_view().cloned().unwrap());
    ui.wait("the stash in the list with its files", |ui| {
        stash.read_with(&ui.cx, |v, _| {
            v.messages() == ["my stash"] && v.file_paths() == ["test.php"]
        })
    });

    // Apply keeps the stash.
    ui.cx
        .update(|_, cx| stash.update(cx, |v, cx| v.run(Operation::Apply, cx)));
    ui.wait("the applied stash", |ui| {
        stash.read_with(&ui.cx, |v, _| {
            v.notice()
                .is_some_and(|(text, failed)| !failed && text.starts_with("Applied"))
        })
    });
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "two\n");
    assert_eq!(stash.read_with(&ui.cx, |v, _| v.messages().len()), 1);

    // Drop removes it; there is nothing to select then.
    ui.cx
        .update(|_, cx| stash.update(cx, |v, cx| v.run(Operation::Drop, cx)));
    ui.wait("the dropped stash", |ui| {
        stash.read_with(&ui.cx, |v, _| {
            v.messages().is_empty() && v.selected_index().is_none()
        })
    });

    // Clear needs a second press.
    git(&dir, &["stash", "push", "-q", "-m", "again"]);
    ui.cx.update(|_, cx| stash.update(cx, |v, cx| v.reload(cx)));
    ui.wait("the new stash", |ui| {
        stash.read_with(&ui.cx, |v, _| v.messages() == ["again"])
    });
    ui.cx
        .update(|_, cx| stash.update(cx, |v, cx| v.run(Operation::Clear, cx)));
    assert!(stash.read_with(&ui.cx, |v, _| v.is_confirming_clear()
        && v.messages().len() == 1));
    ui.cx
        .update(|_, cx| stash.update(cx, |v, cx| v.run(Operation::Clear, cx)));
    ui.wait("the cleared stashes", |ui| {
        stash.read_with(&ui.cx, |v, _| v.messages().is_empty())
    });
}

#[gpui_kit::test]
fn the_stash_dialog_says_when_there_is_nothing_to_stash(cx: &mut TestAppContext) {
    let mut ui = Ui::start(cx, "git stash empty", "one\n", Settings::default(), true);
    let dir = ui.dir.clone();
    let file = dir.join("test.php");
    git(&dir, &["init", "-q", "-b", "main"]);
    git(&dir, &["add", "test.php"]);
    git(&dir, &["commit", "-qm", "First version"]);
    let window = ui.window.clone();
    ui.cx
        .update(|w, cx| window.update(cx, |this, cx| this.open_file(&file, w, cx)));
    ui.wait("the repository", |ui| {
        ui.cx.executor().advance_clock(Duration::from_secs(11));
        ui.window.read_with(&ui.cx, |w, _| w.repository.is_some())
    });
    ui.cx
        .update(|w, cx| window.update(cx, |this, cx| this.open_stash_dialog(w, cx)));
    ui.keys("enter");
    ui.wait("the problem", |ui| {
        ui.window.read_with(&ui.cx, |w, _| {
            w.stash_dialog
                .as_ref()
                .is_some_and(|d| !d.is_running() && d.problem().is_some())
        })
    });
    ui.keys("escape");
    assert!(ui.window.read_with(&ui.cx, |w, _| w.stash_dialog.is_none()));
}

#[gpui_kit::test]
fn blocks_of_a_file_can_be_left_out_of_a_commit(cx: &mut TestAppContext) {
    let numbered = "1\n2\n3\n4\n5\n6\n7\n8\n";
    let mut ui = Ui::start(cx, "git parts", numbered, Settings::default(), true);
    let dir = ui.dir.clone();
    git(&dir, &["init", "-q", "-b", "main"]);
    // The commit of the window runs without the `-c` options of `git`, and CI has no identity.
    for (key, value) in [("user.name", "t"), ("user.email", "t@example.com")] {
        git(&dir, &["config", key, value]);
    }
    git(&dir, &["config", "commit.gpgsign", "false"]);
    git(&dir, &["add", "test.php"]);
    git(&dir, &["commit", "-qm", "first"]);
    std::fs::write(dir.join("test.php"), "one\n2\n3\n4\n5\n6\n7\neight\n").unwrap();
    ui.keys("ctrl-k");
    let window = ui.window.clone();
    let commit = ui.window.read_with(&ui.cx, |w, _| w.commit.clone());
    ui.wait("the changed file in the Commit window", |ui| {
        ui.cx.executor().advance_clock(Duration::from_secs(11));
        commit.read_with(&ui.cx, |view, _| view.listed() == ["test.php"])
    });
    ui.cx.update(|w, cx| {
        window.update(cx, |this, cx| this.show_diff("test.php", w, cx));
    });
    let diff = |ui: &Ui| ui.window.read_with(&ui.cx, |w, _| w.diff.clone().unwrap());
    let view = diff(&ui);
    ui.wait("the diff with its two blocks", |ui| {
        view.read_with(&ui.cx, |v, _| v.differences() == 2)
    });
    assert_eq!(
        view.read_with(&ui.cx, |v, _| v.included().to_vec()),
        [false, false]
    );
    // The file is not checked; its first block goes into the commit, the second one stays out.
    ui.cx
        .update(|_, cx| view.update(cx, |v, cx| v.toggle_block(0, cx)));
    assert_eq!(
        view.read_with(&ui.cx, |v, _| v.included().to_vec()),
        [true, false]
    );
    ui.cx.update(|w, cx| {
        commit.update(cx, |v, cx| {
            v.set_message("first block", w, cx);
            assert_eq!(v.file_state("test.php"), CheckState::Partial);
            v.commit(false, cx);
        });
    });
    let show = |spec: &str| {
        let out = std::process::Command::new("git")
            .arg("-C")
            .arg(&dir)
            .args(["show", spec])
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n")
    };
    ui.wait("the commit", |_| {
        show("HEAD:test.php") == "one\n2\n3\n4\n5\n6\n7\n8\n"
    });
    // The work tree keeps both changes; the second one is still to commit.
    assert_eq!(
        std::fs::read_to_string(dir.join("test.php")).unwrap(),
        "one\n2\n3\n4\n5\n6\n7\neight\n"
    );
    ui.wait("the rest of the file in the Commit window", |ui| {
        ui.cx.executor().advance_clock(Duration::from_secs(11));
        commit.read_with(&ui.cx, |view, _| view.listed() == ["test.php"])
    });
    // The choice is used up: no mark, and a new diff starts with both blocks included.
    ui.cx.update(|_, cx| {
        commit.update(cx, |v, cx| {
            v.check_all(cx);
            assert_eq!(v.file_state("test.php"), CheckState::Checked);
        });
    });
    ui.cx.update(|w, cx| {
        window.update(cx, |this, cx| this.show_diff("test.php", w, cx));
    });
    let view = diff(&ui);
    ui.wait("the diff of the rest", |ui| {
        view.read_with(&ui.cx, |v, _| v.differences() == 1)
    });
    assert_eq!(view.read_with(&ui.cx, |v, _| v.included().to_vec()), [true]);
}

#[gpui_kit::test]
fn a_file_without_included_blocks_is_not_committed(cx: &mut TestAppContext) {
    let mut ui = Ui::start(cx, "git parts none", "1\n", Settings::default(), true);
    let dir = ui.dir.clone();
    git(&dir, &["init", "-q", "-b", "main"]);
    // The commit of the window runs without the `-c` options of `git`, and CI has no identity.
    for (key, value) in [("user.name", "t"), ("user.email", "t@example.com")] {
        git(&dir, &["config", key, value]);
    }
    git(&dir, &["config", "commit.gpgsign", "false"]);
    std::fs::write(dir.join("other.php"), "1\n").unwrap();
    git(&dir, &["add", "test.php", "other.php"]);
    git(&dir, &["commit", "-qm", "first"]);
    std::fs::write(dir.join("test.php"), "one\n").unwrap();
    std::fs::write(dir.join("other.php"), "one\n").unwrap();
    ui.keys("ctrl-k");
    let window = ui.window.clone();
    let commit = ui.window.read_with(&ui.cx, |w, _| w.commit.clone());
    ui.wait("the changed files in the Commit window", |ui| {
        ui.cx.executor().advance_clock(Duration::from_secs(11));
        commit.read_with(&ui.cx, |view, _| view.listed() == ["other.php", "test.php"])
    });
    ui.cx.update(|w, cx| {
        commit.update(cx, |v, cx| v.check_all(cx));
        window.update(cx, |this, cx| this.show_diff("test.php", w, cx));
    });
    let view = ui
        .window
        .read_with(&ui.cx, |w, _| w.diff.clone().expect("the diff"));
    ui.wait("the diff with its block", |ui| {
        view.read_with(&ui.cx, |v, _| v.differences() == 1)
    });
    ui.cx
        .update(|_, cx| view.update(cx, |v, cx| v.toggle_block(0, cx)));
    ui.cx.update(|w, cx| {
        commit.update(cx, |v, cx| {
            v.set_message("only the other", w, cx);
            v.commit(false, cx);
        });
    });
    ui.wait("the message of the commit", |ui| {
        window.read_with(&ui.cx, |w, _| w.message.is_some())
    });
    let message = window.read_with(&ui.cx, |w, _| w.message.as_ref().map(|(_, t)| t.clone()));
    assert_eq!(message.as_deref(), Some("1 file committed"));
    assert_eq!(
        commit.read_with(&ui.cx, |view, _| view.listed().join(" ")),
        "test.php"
    );
    // With nothing else checked there is nothing to commit.
    ui.cx.update(|w, cx| {
        commit.update(cx, |v, cx| {
            v.set_message("nothing", w, cx);
            v.commit(false, cx);
            assert!(v.problem().is_some());
        });
    });
}

#[gpui_kit::test]
fn a_file_with_blocks_left_out_is_marked_in_the_commit_window(cx: &mut TestAppContext) {
    let numbered = "1\n2\n3\n4\n5\n6\n7\n8\n";
    let mut ui = Ui::start(cx, "git parts mark", numbered, Settings::default(), true);
    let dir = ui.dir.clone();
    git(&dir, &["init", "-q", "-b", "main"]);
    std::fs::write(dir.join("other.php"), "1\n").unwrap();
    git(&dir, &["add", "test.php", "other.php"]);
    git(&dir, &["commit", "-qm", "first"]);
    let changed = "one\n2\n3\n4\n5\n6\n7\neight\n";
    std::fs::write(dir.join("test.php"), changed).unwrap();
    std::fs::write(dir.join("other.php"), "one\n").unwrap();
    ui.keys("ctrl-k");
    let window = ui.window.clone();
    let commit = ui.window.read_with(&ui.cx, |w, _| w.commit.clone());
    let wait_for_files = |ui: &mut Ui, files: &[&str]| {
        ui.wait("the changed files in the Commit window", |ui| {
            ui.cx.executor().advance_clock(Duration::from_secs(11));
            commit.read_with(&ui.cx, |view, _| view.listed() == files)
        });
    };
    let show_diff = |ui: &mut Ui, blocks: usize| {
        ui.cx.update(|w, cx| {
            window.update(cx, |this, cx| this.show_diff("test.php", w, cx));
        });
        let view = ui
            .window
            .read_with(&ui.cx, |w, _| w.diff.clone().expect("the diff"));
        ui.wait("the diff with its blocks", |ui| {
            view.read_with(&ui.cx, |v, _| v.differences() == blocks)
        });
        view
    };
    // The boxes of the file and of its group.
    let states = |ui: &Ui| {
        commit.read_with(&ui.cx, |v, _| {
            (v.file_state("test.php"), v.group_state(false))
        })
    };
    let toggle = |ui: &mut Ui, path: &str| {
        ui.cx
            .update(|_, cx| commit.update(cx, |v, cx| v.toggle(path, cx)));
    };
    use CheckState::{Checked, Partial, Unchecked};

    wait_for_files(&mut ui, &["other.php", "test.php"]);
    ui.cx
        .update(|_, cx| commit.update(cx, |v, cx| v.check_all(cx)));
    assert_eq!(states(&ui), (Checked, Checked));
    draw(&mut ui);
    assert!(ui.cx.debug_bounds("partial-check").is_none());

    let view = show_diff(&mut ui, 2);
    let toggle_block = |ui: &mut Ui| {
        ui.cx
            .update(|_, cx| view.update(cx, |v, cx| v.toggle_block(1, cx)));
    };
    toggle_block(&mut ui);
    assert_eq!(states(&ui), (Partial, Partial));
    draw(&mut ui);
    assert!(ui.cx.debug_bounds("partial-check").is_some());

    // The box of the file is the box of all its blocks.
    let blocks = |ui: &Ui| view.read_with(&ui.cx, |v, _| v.included().to_vec());
    assert_eq!(blocks(&ui), [true, false]);
    toggle(&mut ui, "test.php");
    assert_eq!(states(&ui), (Unchecked, Partial));
    assert_eq!(blocks(&ui), [false, false]);
    toggle(&mut ui, "test.php");
    assert_eq!(states(&ui), (Checked, Checked));
    assert_eq!(blocks(&ui), [true, true]);
    // So is the box of the group.
    let toggle_group = |ui: &mut Ui| {
        ui.cx
            .update(|_, cx| commit.update(cx, |v, cx| v.check_all(cx)));
    };
    toggle_group(&mut ui);
    assert_eq!(states(&ui), (Unchecked, Unchecked));
    assert_eq!(blocks(&ui), [false, false]);
    toggle_group(&mut ui);
    assert_eq!(states(&ui), (Checked, Checked));
    assert_eq!(blocks(&ui), [true, true]);

    // Without its last block nothing of the file is committed or rolled back.
    let toggle_first = |ui: &mut Ui| {
        ui.cx
            .update(|_, cx| view.update(cx, |v, cx| v.toggle_block(0, cx)));
    };
    let rolled_back = |ui: &Ui| {
        commit.read_with(&ui.cx, |v, _| {
            let files = v.rollback_candidates();
            files.into_iter().map(|c| c.file.path).collect::<Vec<_>>()
        })
    };
    toggle_block(&mut ui);
    toggle_first(&mut ui);
    assert_eq!(states(&ui), (Unchecked, Partial));
    assert_eq!(rolled_back(&ui), ["other.php"]);
    // A block of an unchecked file checks it in part, the last one whole.
    toggle_first(&mut ui);
    assert_eq!(states(&ui), (Partial, Partial));
    assert_eq!(blocks(&ui), [true, false]);
    toggle_block(&mut ui);
    assert_eq!(states(&ui), (Checked, Checked));

    // The file has other blocks when its diff is opened again: all of them are included.
    toggle_block(&mut ui);
    assert_eq!(states(&ui), (Partial, Partial));
    std::fs::write(dir.join("test.php"), "one\n2\n3\n4\n5\n6\n7\n8\n").unwrap();
    let view = show_diff(&mut ui, 1);
    assert_eq!(view.read_with(&ui.cx, |v, _| v.included().to_vec()), [true]);
    assert_eq!(states(&ui), (Checked, Checked));

    // The file is gone from the changes: a later change of it starts without a mark.
    ui.cx
        .update(|_, cx| view.update(cx, |v, cx| v.toggle_block(0, cx)));
    assert_eq!(states(&ui), (Unchecked, Partial));
    std::fs::write(dir.join("test.php"), numbered).unwrap();
    wait_for_files(&mut ui, &["other.php"]);
    std::fs::write(dir.join("test.php"), changed).unwrap();
    wait_for_files(&mut ui, &["other.php", "test.php"]);
    toggle(&mut ui, "test.php");
    assert_eq!(states(&ui), (Checked, Checked));
}

/// A repository with one commit in the folder of the window, and a linked worktree next to it.
fn repository_with_worktree(ui: &mut Ui) -> (PathBuf, PathBuf) {
    let dir = ui.dir.clone();
    git(&dir, &["init", "-q", "-b", "main"]);
    for (key, value) in [("user.name", "t"), ("user.email", "t@example.com")] {
        git(&dir, &["config", key, value]);
    }
    git(&dir, &["add", "test.php"]);
    git(&dir, &["commit", "-qm", "first"]);
    let linked = dir.with_file_name(format!(
        "{}-linked",
        dir.file_name().unwrap().to_string_lossy()
    ));
    let _ = std::fs::remove_dir_all(&linked);
    git(
        &dir,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "topic",
            &linked.to_string_lossy(),
        ],
    );
    let window = ui.window.clone();
    ui.cx
        .update(|w, cx| window.update(cx, |this, cx| this.open_file(&dir.join("test.php"), w, cx)));
    ui.wait("the repository", |ui| {
        ui.cx.executor().advance_clock(Duration::from_secs(11));
        ui.window.read_with(&ui.cx, |w, _| w.repository.is_some())
    });
    (dir, linked)
}

#[gpui_kit::test]
fn the_worktrees_tab_lists_adds_and_deletes_worktrees(cx: &mut TestAppContext) {
    let mut ui = Ui::start(cx, "git worktrees", "one\n", Settings::default(), true);
    let (dir, linked) = repository_with_worktree(&mut ui);
    let window = ui.window.clone();
    ui.cx
        .update(|w, cx| window.update(cx, |this, cx| this.show_worktrees(w, cx)));
    let view = ui
        .window
        .read_with(&ui.cx, |w, _| w.git_tabs.worktrees_view().cloned().unwrap());
    ui.wait("the two worktrees", |ui| {
        view.read_with(&ui.cx, |v, _| v.paths().len() == 2)
    });
    assert_eq!(
        view.read_with(&ui.cx, |v, _| v.branches()),
        [Some("main".to_owned()), Some("topic".to_owned())]
    );
    assert_eq!(view.read_with(&ui.cx, |v, _| v.current_index()), Some(0));

    // `New Worktree`: the path follows the branch until it is typed; `Enter` creates it.
    ui.cx
        .update(|w, cx| window.update(cx, |this, cx| this.open_new_worktree(w, cx)));
    ui.type_text("feature/x");
    let proposed = ui.window.read_with(&ui.cx, |w, _| {
        w.worktree_dialog.as_ref().and_then(|d| d.path_text())
    });
    let added = dir.with_file_name(format!(
        "{}-feature-x",
        dir.file_name().unwrap().to_string_lossy()
    ));
    let _ = std::fs::remove_dir_all(&added);
    assert_eq!(proposed.map(PathBuf::from), Some(added.clone()));
    ui.keys("enter");
    ui.wait("the new worktree", |ui| {
        ui.window
            .read_with(&ui.cx, |w, _| w.worktree_dialog.is_none())
            && added.join("test.php").is_file()
    });
    ui.wait("the three worktrees", |ui| {
        view.read_with(&ui.cx, |v, _| v.paths().len() == 3)
    });

    // Deleting a worktree with a file git does not know is refused and nothing is lost; the
    // second answer means it.
    std::fs::write(added.join("unknown.php"), "x\n").unwrap();
    ui.cx.update(|w, cx| {
        window.update(cx, |this, cx| {
            this.ask_delete_worktree(added.clone(), w, cx)
        });
    });
    ui.keys("enter");
    ui.wait("the refusal", |ui| {
        ui.window.read_with(&ui.cx, |w, _| {
            w.worktree_dialog
                .as_ref()
                .is_some_and(|d| !d.is_running() && d.problem().is_some() && d.is_force())
        })
    });
    assert!(added.join("unknown.php").is_file());
    ui.keys("enter");
    ui.wait("the deleted worktree", |ui| {
        ui.window
            .read_with(&ui.cx, |w, _| w.worktree_dialog.is_none())
            && !added.exists()
    });
    ui.wait("the two worktrees again", |ui| {
        view.read_with(&ui.cx, |v, _| v.paths().len() == 2)
    });
    std::fs::remove_dir_all(&linked).ok();
}

#[gpui_kit::test]
fn a_worktree_is_locked_and_unlocked_from_its_context_menu(cx: &mut TestAppContext) {
    const TOGGLE: &str = "Git.WorkingTrees.ToggleLock";
    let mut ui = Ui::start(cx, "git worktree lock", "one\n", Settings::default(), true);
    let (_dir, linked) = repository_with_worktree(&mut ui);
    let window = ui.window.clone();
    ui.cx
        .update(|w, cx| window.update(cx, |this, cx| this.show_worktrees(w, cx)));
    let view = ui
        .window
        .read_with(&ui.cx, |w, _| w.git_tabs.worktrees_view().cloned().unwrap());
    ui.wait("the two worktrees", |ui| {
        view.read_with(&ui.cx, |v, _| v.paths().len() == 2)
    });
    draw(&mut ui);
    let right_click = |ui: &mut Ui, selector: &'static str| {
        let at = ui.cx.debug_bounds(selector).expect("the row").center();
        ui.cx
            .simulate_mouse_down(at, MouseButton::Right, Modifiers::default());
        ui.cx
            .simulate_mouse_up(at, MouseButton::Right, Modifiers::default());
        ui.cx.run_until_parked();
    };
    let toggle_text = |ui: &Ui| {
        ui.window.read_with(&ui.cx, |w, _| {
            let id = phpr_keymap::ActionId::new(TOGGLE);
            assert!(
                w.shortcuts.registry().get(&id).is_some(),
                "an action that is not registered is not drawn"
            );
            w.context_menu.as_ref().and_then(|menu| menu.text_of(&id))
        })
    };

    // The main worktree, which is also the open one, can be neither locked nor deleted.
    right_click(&mut ui, "worktree-0");
    let (_, off) = context_menu_entries(&ui).expect("the menu of the main worktree");
    assert_eq!(off, ["Git.WorkingTrees.Open", TOGGLE, "$Delete"]);
    ui.keys("escape");

    right_click(&mut ui, "worktree-1");
    let (entries, off) = context_menu_entries(&ui).expect("the menu of the linked worktree");
    assert_eq!(entries, ["Git.WorkingTrees.Open", TOGGLE, "$Delete"]);
    assert!(off.is_empty());
    assert_eq!(toggle_text(&ui).as_deref(), Some("Lock"));
    choose_in_context_menu(&mut ui, TOGGLE);
    ui.wait("the lock", |ui| {
        view.read_with(&ui.cx, |v, _| v.locked() == [false, true])
    });

    // Deleting it is refused with a hint, and `Delete Anyway` is not offered.
    ui.cx.update(|w, cx| {
        window.update(cx, |this, cx| {
            this.ask_delete_worktree(linked.clone(), w, cx)
        });
    });
    ui.keys("enter");
    ui.wait("the refusal", |ui| {
        ui.window.read_with(&ui.cx, |w, _| {
            w.worktree_dialog.as_ref().is_some_and(|d| {
                !d.is_running()
                    && !d.is_force()
                    && d.problem().is_some_and(|text| text.contains("Unlock it"))
            })
        })
    });
    assert!(linked.join("test.php").is_file());
    ui.keys("escape");

    draw(&mut ui);
    right_click(&mut ui, "worktree-1");
    assert_eq!(toggle_text(&ui).as_deref(), Some("Unlock"));
    choose_in_context_menu(&mut ui, TOGGLE);
    ui.wait("the unlocked worktree", |ui| {
        view.read_with(&ui.cx, |v, _| v.locked() == [false, false])
    });
    std::fs::remove_dir_all(&linked).ok();
}

#[gpui_kit::test]
fn a_new_worktree_starts_at_a_branch_and_copies_the_listed_files(cx: &mut TestAppContext) {
    let mut ui = Ui::start(cx, "git worktree start", "one\n", Settings::default(), true);
    let (dir, linked) = repository_with_worktree(&mut ui);
    // `topic` is one commit ahead of `main`; `.env` is ignored, so only `.worktreeinclude` brings
    // it along.
    std::fs::write(linked.join("topic.php"), "<?php\n").unwrap();
    git(&linked, &["add", "topic.php"]);
    git(&linked, &["commit", "-qm", "topic"]);
    std::fs::write(dir.join(".gitignore"), ".env\n").unwrap();
    std::fs::write(dir.join(".env"), "SECRET=1\n").unwrap();
    std::fs::write(dir.join(".worktreeinclude"), ".env\n").unwrap();

    let window = ui.window.clone();
    ui.cx
        .update(|w, cx| window.update(cx, |this, cx| this.open_new_worktree(w, cx)));
    ui.wait("the branches and the include file", |ui| {
        ui.window.read_with(&ui.cx, |w, _| {
            w.worktree_dialog
                .as_ref()
                .is_some_and(|d| d.offers_include())
        })
    });
    ui.type_text("from-topic");
    // `Tab` goes to the start point, which completes from the branches; `Down` and `Enter` take
    // a suggestion instead of creating.
    ui.keys("tab");
    ui.type_text("top");
    let suggested = ui.window.read_with(&ui.cx, |w, _| {
        w.worktree_dialog.as_ref().map(|d| d.suggested())
    });
    assert_eq!(suggested, Some(vec!["topic".to_owned()]));
    ui.keys("down");
    ui.keys("enter");
    assert_eq!(
        ui.window.read_with(&ui.cx, |w, _| {
            w.worktree_dialog.as_ref().and_then(|d| d.start_text())
        }),
        Some("topic".to_owned())
    );
    assert!(
        ui.window
            .read_with(&ui.cx, |w, _| w.worktree_dialog.is_some())
    );

    let added = dir.with_file_name(format!(
        "{}-from-topic",
        dir.file_name().unwrap().to_string_lossy()
    ));
    let _ = std::fs::remove_dir_all(&added);
    ui.keys("enter");
    ui.wait("the new worktree", |ui| {
        ui.window
            .read_with(&ui.cx, |w, _| w.worktree_dialog.is_none())
            && added.join("test.php").is_file()
    });
    assert!(added.join("topic.php").is_file(), "starts at topic");
    ui.wait("the copied file", |_| added.join(".env").is_file());
    assert_eq!(
        std::fs::read_to_string(added.join(".env")).unwrap(),
        "SECRET=1\n"
    );
    // The list itself is not copied; git does not know it either.
    assert!(!added.join(".worktreeinclude").exists());
    std::fs::remove_dir_all(&added).ok();
    std::fs::remove_dir_all(&linked).ok();
}

#[gpui_kit::test]
fn pruning_removes_the_records_of_missing_worktrees(cx: &mut TestAppContext) {
    let mut ui = Ui::start(
        cx,
        "git worktrees prune",
        "one\n",
        Settings::default(),
        true,
    );
    let (_dir, linked) = repository_with_worktree(&mut ui);
    let window = ui.window.clone();
    ui.cx
        .update(|w, cx| window.update(cx, |this, cx| this.show_worktrees(w, cx)));
    let view = ui
        .window
        .read_with(&ui.cx, |w, _| w.git_tabs.worktrees_view().cloned().unwrap());
    ui.wait("the two worktrees", |ui| {
        view.read_with(&ui.cx, |v, _| v.paths().len() == 2)
    });
    // Nothing to prune yet: a message, no question.
    ui.cx
        .update(|w, cx| window.update(cx, |this, cx| this.ask_prune_worktrees(Vec::new(), w, cx)));
    assert!(
        ui.window
            .read_with(&ui.cx, |w, _| w.worktree_dialog.is_none())
    );

    std::fs::remove_dir_all(&linked).unwrap();
    ui.cx.update(|_, cx| view.update(cx, |v, cx| v.reload(cx)));
    ui.wait("the missing worktree marked", |ui| {
        view.read_with(&ui.cx, |v, _| v.prunable_paths().len() == 1)
    });
    let missing = view.read_with(&ui.cx, |v, _| v.prunable_paths());
    ui.cx.update(|w, cx| {
        window.update(cx, |this, cx| {
            this.ask_prune_worktrees(missing.clone(), w, cx)
        });
    });
    assert!(
        ui.window
            .read_with(&ui.cx, |w, _| w.worktree_dialog.is_some())
    );
    ui.keys("enter");
    ui.wait("the pruned list", |ui| {
        view.read_with(&ui.cx, |v, _| v.paths().len() == 1)
    });
}

#[gpui_kit::test]
fn the_members_after_an_arrow_are_listed_as_phpstorm_does(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "member-order", "<?php\n$model->");
    ui.keys("ctrl-end");
    let item = |label: &str, filter: &str, kind: u32, origin: &str| phpr_lsp::CompletionItem {
        label: label.to_owned(),
        type_text: String::new(),
        origin: origin.to_owned(),
        kind,
        filter_text: filter.to_owned(),
        start: None,
        insert: label.to_owned(),
        caret: label.chars().count(),
        additional: Vec::new(),
    };
    // What `phpantom_lsp` answers after `$model->` for the `Model` of the fixture.
    let answer = vec![
        item("owner", "owner", 10, "Model"),
        item("creator()", "creator", 2, "Model"),
        item("greet()", "greet", 2, "Greets"),
        item("__call($name, $arguments)", "__call", 2, "Model"),
        item("__get($name)", "__get", 2, "Model"),
    ];
    let shown = |ui: &Ui| {
        ui.window.read_with(&ui.cx, |w, cx| {
            w.active_editor()
                .map(|editor| editor.read(cx).completion_labels())
                .unwrap_or_default()
        })
    };
    let window = ui.window.clone();
    let list = answer.clone();
    ui.cx.update(|_, cx| {
        window.update(cx, |w, cx| {
            let editor = w.active_editor().unwrap().clone();
            editor.update(cx, |editor, cx| {
                let asked = phpr_editor::Position { line: 1, column: 8 };
                editor.show_completion(list, false, asked, false, cx);
            });
        });
    });
    assert_eq!(shown(&ui), ["creator()", "owner", "greet()"]);
    // Typing an underscore brings the magic methods.
    ui.type_text("_");
    assert_eq!(shown(&ui), ["__call($name, $arguments)", "__get($name)"]);
    // Another place than an object's members keeps the order of the server.
    ui.keys("escape ctrl-a");
    ui.type_text("<?php\nfoo(");
    ui.cx.update(|_, cx| {
        window.update(cx, |w, cx| {
            let editor = w.active_editor().unwrap().clone();
            editor.update(cx, |editor, cx| {
                let asked = phpr_editor::Position { line: 1, column: 4 };
                editor.show_completion(answer, false, asked, false, cx);
            });
        });
    });
    assert_eq!(shown(&ui)[0], "owner");
}

/// The text of the active tab of each editor group, from left to right and top to bottom.
fn group_texts(ui: &Ui) -> Vec<String> {
    ui.window.read_with(&ui.cx, |w, cx| {
        w.tabs
            .ids()
            .into_iter()
            .filter_map(|id| w.tabs.group(id)?.active())
            .map(|editor| editor.read(cx).document().buffer().text())
            .collect()
    })
}

fn split_active_editor(ui: &mut Ui, vertical: bool) {
    let window = ui.window.clone();
    ui.cx
        .update(|w, cx| window.update(cx, |this, cx| this.split_editor(vertical, w, cx)));
}

#[gpui_kit::test]
fn splitting_opens_the_file_in_a_new_group_and_both_views_follow_each_other(
    cx: &mut TestAppContext,
) {
    let mut ui = Ui::open(cx, "split sync", "<?php\nabc\n");
    split_active_editor(&mut ui, true);
    ui.wait("the second group", |ui| {
        ui.window
            .read_with(&ui.cx, |w, _| w.tabs.group_count() == 2)
    });
    ui.wait("the file in both groups", |ui| {
        group_texts(ui).len() == 2
            && ui
                .window
                .read_with(&ui.cx, |w, _| w.tabs.all().count() == 2)
    });
    // The new group is the active one: typing goes there and shows in the first view as well.
    ui.keys("ctrl-end");
    ui.type_text("XY");
    assert_eq!(group_texts(&ui), ["<?php\nabc\nXY", "<?php\nabc\nXY"]);
    // Editing in the first group works the other way round.
    let first = ui.window.read_with(&ui.cx, |w, _| w.tabs.ids()[0]);
    ui.cx.update(|w, cx| {
        ui.window
            .clone()
            .update(cx, |this, cx| this.focus_group(first, w, cx))
    });
    ui.keys("ctrl-home");
    ui.type_text("1");
    assert_eq!(group_texts(&ui), ["1<?php\nabc\nXY", "1<?php\nabc\nXY"]);
    // The carets stayed where each view had them: the second view's caret is at the end.
    let carets = ui.window.read_with(&ui.cx, |w, cx| {
        w.tabs
            .all()
            .map(|editor| editor.read(cx).caret_position().line)
            .collect::<Vec<_>>()
    });
    assert_eq!(carets, [0, 2]);
    // The view that was not edited is not unsaved; the edited one is, until it is saved.
    let modified = ui.window.read_with(&ui.cx, |w, cx| {
        w.tabs
            .all()
            .map(|editor| editor.read(cx).is_modified())
            .collect::<Vec<_>>()
    });
    assert_eq!(modified, [true, false]);
    ui.keys("ctrl-s");
    ui.wait("the saved file", |ui| {
        std::fs::read_to_string(ui.dir.join("test.php")).is_ok_and(|text| text == "1<?php\nabc\nXY")
    });
}

#[gpui_kit::test]
fn closing_the_last_tab_of_a_group_removes_the_group(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "split close", "<?php\n");
    split_active_editor(&mut ui, false);
    ui.wait("the second group", |ui| {
        ui.window
            .read_with(&ui.cx, |w, _| w.tabs.group_count() == 2)
    });
    ui.wait("the file in both groups", |ui| {
        ui.window
            .read_with(&ui.cx, |w, _| w.tabs.all().count() == 2)
    });
    let window = ui.window.clone();
    ui.cx
        .update(|w, cx| window.update(cx, |this, cx| this.close_tab(0, w, cx)));
    assert_eq!(ui.window.read_with(&ui.cx, |w, _| w.tabs.group_count()), 1);
    assert_eq!(ui.window.read_with(&ui.cx, |w, _| w.tabs.all().count()), 1);
    // The other view is still there and is the active one.
    assert!(
        ui.window
            .read_with(&ui.cx, |w, _| w.active_editor().is_some())
    );
}

#[gpui_kit::test]
fn a_tab_can_be_moved_into_a_new_group_and_a_file_open_elsewhere_is_shown_there(
    cx: &mut TestAppContext,
) {
    let mut ui = Ui::start(cx, "split move", "<?php\n", Settings::default(), true);
    open_tabs(&mut ui, &["a.php", "b.php"]);
    let window = ui.window.clone();
    // The active tab goes to a group of its own, to the right.
    ui.cx
        .update(|w, cx| window.update(cx, |this, cx| this.move_tab_to_split(true, w, cx)));
    let names = |ui: &Ui| {
        ui.window.read_with(&ui.cx, |w, cx| {
            w.tabs
                .ids()
                .into_iter()
                .map(|id| {
                    w.tabs
                        .group(id)
                        .map(|tabs| {
                            tabs.iter()
                                .map(|editor| editor.read(cx).file_name())
                                .collect::<Vec<_>>()
                        })
                        .unwrap_or_default()
                })
                .collect::<Vec<_>>()
        })
    };
    let before = names(&ui);
    assert_eq!(before, [vec!["a.php"], vec!["b.php"]]);
    // Opening a file that is open in the other group activates it there.
    let in_first = before[0][0].clone();
    ui.cx.update(|w, cx| {
        window.update(cx, |this, cx| {
            let path = this
                .project_view
                .read(cx)
                .project_root()
                .unwrap()
                .join(&in_first);
            this.open_file(&path, w, cx);
        });
    });
    assert_eq!(ui.window.read_with(&ui.cx, |w, _| w.tabs.group_count()), 2);
    let active = ui.window.read_with(&ui.cx, |w, cx| {
        w.active_editor().map(|editor| editor.read(cx).file_name())
    });
    assert_eq!(active, Some(in_first));
    assert_eq!(ui.window.read_with(&ui.cx, |w, _| w.tabs.active_id()), 1);
    // Going to the next group wraps around.
    ui.cx
        .update(|w, cx| window.update(cx, |this, cx| this.step_group(true, w, cx)));
    assert_eq!(ui.window.read_with(&ui.cx, |w, _| w.tabs.active_id()), 2);
}

#[gpui_kit::test]
fn the_log_has_a_graph_with_lanes_and_greys_what_is_not_in_the_branch(cx: &mut TestAppContext) {
    let mut ui = Ui::start(cx, "git log graph", "one\n", Settings::default(), true);
    let dir = ui.dir.clone();
    git(&dir, &["init", "-q", "-b", "main"]);
    for (key, value) in [("user.name", "t"), ("user.email", "t@example.com")] {
        git(&dir, &["config", key, value]);
    }
    git(&dir, &["add", "test.php"]);
    git(&dir, &["commit", "-qm", "root"]);
    // A branch that is merged into main, and one that is not.
    git(&dir, &["switch", "-q", "-c", "feature"]);
    std::fs::write(dir.join("f.php"), "f\n").unwrap();
    git(&dir, &["add", "f.php"]);
    git(&dir, &["commit", "-qm", "feature work"]);
    git(&dir, &["switch", "-q", "main"]);
    std::fs::write(dir.join("m.php"), "m\n").unwrap();
    git(&dir, &["add", "m.php"]);
    git(&dir, &["commit", "-qm", "main work"]);
    git(
        &dir,
        &["merge", "-q", "--no-ff", "-m", "merge feature", "feature"],
    );
    git(&dir, &["switch", "-q", "-c", "side", "HEAD~2"]);
    std::fs::write(dir.join("s.php"), "s\n").unwrap();
    git(&dir, &["add", "s.php"]);
    git(&dir, &["commit", "-qm", "side work"]);
    git(&dir, &["switch", "-q", "main"]);
    let window = ui.window.clone();
    ui.cx
        .update(|w, cx| window.update(cx, |this, cx| this.open_file(&dir.join("test.php"), w, cx)));
    ui.wait("the repository", |ui| {
        ui.cx.executor().advance_clock(Duration::from_secs(11));
        ui.window.read_with(&ui.cx, |w, _| w.repository.is_some())
    });
    ui.cx
        .update(|w, cx| window.update(cx, |this, cx| this.show_log(w, cx)));
    let log = ui
        .window
        .read_with(&ui.cx, |w, _| w.git_tabs.log_view().cloned().unwrap());
    ui.wait("the log", |ui| {
        log.read_with(&ui.cx, |l, _| l.subjects().len() == 5)
    });
    let subjects = log.read_with(&ui.cx, |l, _| l.subjects());
    let nodes = log.read_with(&ui.cx, |l, _| l.graph_nodes());
    assert_eq!(nodes.len(), subjects.len(), "{subjects:?}");
    // Only `side work` is not in main, and the history needs more than one lane.
    for (subject, (_, reachable)) in subjects.iter().zip(&nodes) {
        assert_eq!(*reachable, subject != "side work", "{subject}");
    }
    assert!(log.read_with(&ui.cx, |l, _| l.graph_lanes()) >= 2);
    // A search shows commits that are not connected: no graph then.
    ui.cx
        .update(|_, cx| log.update(cx, |l, cx| l.set_search("work", cx)));
    ui.wait("the search", |ui| {
        log.read_with(&ui.cx, |l, _| l.subjects().len() == 3)
    });
    assert!(log.read_with(&ui.cx, |l, _| l.graph_nodes().is_empty()));
    ui.cx
        .update(|_, cx| log.update(cx, |l, cx| l.set_search("", cx)));
    ui.wait("the graph again", |ui| {
        log.read_with(&ui.cx, |l, _| l.graph_nodes().len() == 5)
    });
}

#[gpui_kit::test]
fn the_log_details_take_half_the_width_and_the_divider_moves_them(cx: &mut TestAppContext) {
    let mut ui = Ui::start(cx, "git log divider", "one\n", Settings::default(), true);
    let dir = ui.dir.clone();
    git(&dir, &["init", "-q", "-b", "main"]);
    git(&dir, &["add", "test.php"]);
    git(&dir, &["commit", "-qm", "first"]);
    let window = ui.window.clone();
    ui.cx
        .update(|w, cx| window.update(cx, |this, cx| this.open_file(&dir.join("test.php"), w, cx)));
    ui.wait("the repository", |ui| {
        ui.cx.executor().advance_clock(Duration::from_secs(11));
        ui.window.read_with(&ui.cx, |w, _| w.repository.is_some())
    });
    ui.cx
        .update(|w, cx| window.update(cx, |this, cx| this.show_log(w, cx)));
    let log = ui
        .window
        .read_with(&ui.cx, |w, _| w.git_tabs.log_view().cloned().unwrap());
    // Half of a window 2500 px wide leaves more than 500 px for each column of the diff.
    assert_eq!(log.read_with(&ui.cx, |l, _| l.sizes().details_share), 0.5);
    let area = Bounds::new(point(px(0.0), px(0.0)), size(px(2000.0), px(600.0)));
    ui.cx.update(|_, cx| {
        log.update(cx, |l, cx| {
            l.set_area(area);
            // 1760 px are left beside the tree and the dividers.
            l.drag_divider_to(px(1296.0), cx);
        });
    });
    assert!((log.read_with(&ui.cx, |l, _| l.sizes().details_share) - 0.4).abs() < 0.001);
    // The share stays within bounds, so that neither part can be dragged away.
    ui.cx
        .update(|_, cx| log.update(cx, |l, cx| l.drag_divider_to(px(50.0), cx)));
    assert_eq!(log.read_with(&ui.cx, |l, _| l.sizes().details_share), 0.8);
    ui.cx
        .update(|_, cx| log.update(cx, |l, cx| l.drag_divider_to(px(1990.0), cx)));
    assert_eq!(log.read_with(&ui.cx, |l, _| l.sizes().details_share), 0.2);
}

/// A project with one commit, its `Log` tab open.
fn open_log(cx: &mut TestAppContext, name: &str, settings: Settings) -> Ui {
    let mut ui = Ui::start(cx, name, "one\n", settings, true);
    let dir = ui.dir.clone();
    git(&dir, &["init", "-q", "-b", "main"]);
    git(&dir, &["add", "test.php"]);
    git(&dir, &["commit", "-qm", "first"]);
    let window = ui.window.clone();
    ui.cx
        .update(|w, cx| window.update(cx, |this, cx| this.open_file(&dir.join("test.php"), w, cx)));
    ui.wait("the repository", |ui| {
        ui.cx.executor().advance_clock(Duration::from_secs(11));
        ui.window.read_with(&ui.cx, |w, _| w.repository.is_some())
    });
    show_log_tab(&mut ui);
    ui
}

fn show_log_tab(ui: &mut Ui) {
    let window = ui.window.clone();
    ui.cx
        .update(|w, cx| window.update(cx, |this, cx| this.show_log(w, cx)));
    draw(ui);
}

fn log_sizes(ui: &Ui) -> phpr_settings::GitLogSettings {
    ui.window.read_with(&ui.cx, |w, cx| {
        w.git_tabs.log_view().unwrap().read(cx).sizes()
    })
}

/// Presses the mouse on the divider and moves it by `x` pixels, without releasing the button.
/// Returns where the mouse is.
fn drag_log_divider(ui: &mut Ui, selector: &'static str, x: f32) -> Point<Pixels> {
    let from = ui.cx.debug_bounds(selector).unwrap().center();
    let to = point(from.x + px(x), from.y);
    let none = Modifiers::default();
    ui.cx.simulate_mouse_down(from, MouseButton::Left, none);
    ui.cx.simulate_mouse_move(to, MouseButton::Left, none);
    to
}

#[gpui_kit::test]
fn the_sizes_of_the_log_are_saved_when_a_drag_ends_and_restored(cx: &mut TestAppContext) {
    let mut ui = open_log(cx, "git log sizes", Settings::default());
    let store = phpr_settings::SettingsStore::new(ui.dir.join("settings.json"));
    let session = Session::new(Settings::default(), Some(store.clone()));
    let window = ui.window.clone();
    ui.cx
        .update(|_, cx| window.update(cx, |this, _| this.session = session));
    let none = Modifiers::default();
    let width = |ui: &mut Ui| ui.cx.debug_bounds("log-tree-pane").unwrap().size.width;
    assert_eq!(width(&mut ui), px(230.0));

    let to = drag_log_divider(&mut ui, "log-tree-divider", 40.0);
    let dragged = log_sizes(&ui).tree_width;
    assert!((dragged - 270.0).abs() <= 5.0, "{dragged}");
    // Not on every move of the mouse.
    assert_eq!(store.load().settings.git_log.tree_width, 230.0);
    ui.cx.simulate_mouse_up(to, MouseButton::Left, none);
    assert_eq!(store.load().settings.git_log.tree_width, dragged);
    draw(&mut ui);
    assert_eq!(width(&mut ui), px(dragged));

    // Released outside of the log, the size is kept as well.
    drag_log_divider(&mut ui, "log-divider", -40.0);
    let share = log_sizes(&ui).details_share;
    assert!(share > 0.5, "{share}");
    let outside = point(px(500.0), px(3.0));
    ui.cx.simulate_mouse_up(outside, MouseButton::Left, none);
    assert_eq!(store.load().settings.git_log.details_share, share);

    click_field(&mut ui, "log-hide-tree");
    let saved = store.load().settings.git_log;
    assert_eq!(saved, log_sizes(&ui));
    assert!(!saved.tree_visible);

    // A log that is made anew has the sizes.
    ui.cx
        .update(|_, cx| window.update(cx, |this, _| this.git_tabs.drop_log()));
    show_log_tab(&mut ui);
    assert_eq!(log_sizes(&ui), saved);
}

#[gpui_kit::test]
fn the_log_starts_with_the_saved_sizes_and_the_tree_can_be_shown_again(cx: &mut TestAppContext) {
    use crate::log_filters::Field;

    let settings = Settings {
        git_log: phpr_settings::GitLogSettings {
            tree_visible: false,
            tree_width: 180.0,
            details_share: 0.3,
        },
        ..Settings::default()
    };
    let mut ui = open_log(cx, "git log restored", settings);
    assert!(ui.cx.debug_bounds("log-tree-pane").is_none());
    assert_eq!(log_sizes(&ui).details_share, 0.3);
    let field = |ui: &Ui| {
        ui.window.read_with(&ui.cx, |w, cx| {
            w.git_tabs.log_view().unwrap().read(cx).focused_field()
        })
    };

    click_field(&mut ui, "log-show-tree");
    draw(&mut ui);
    let tree = ui.cx.debug_bounds("log-tree-pane").unwrap();
    assert_eq!(tree.size.width, px(180.0));
    // `Tab` reaches the field of the tree only while it is shown.
    ui.keys("shift-tab");
    assert_eq!(field(&ui), Field::Branch);
    click_field(&mut ui, "log-hide-tree");
    assert_eq!(field(&ui), Field::Search);
    for _ in 0..6 {
        ui.keys("tab");
        assert_ne!(field(&ui), Field::Branch);
    }
}

#[gpui_kit::test]
fn the_tree_of_the_log_stays_within_its_limits_in_a_narrow_window(cx: &mut TestAppContext) {
    let settings = Settings {
        git_log: phpr_settings::GitLogSettings {
            tree_width: 600.0,
            ..phpr_settings::GitLogSettings::default()
        },
        ..Settings::default()
    };
    let mut ui = open_log(cx, "git log narrow", settings);
    let (width, height) = crate::metrics::WINDOW_MIN_SIZE;
    ui.cx.simulate_resize(size(px(width), px(height)));
    ui.cx.run_until_parked();
    let tree = ui.cx.debug_bounds("log-tree-pane").unwrap();
    let details = ui.cx.debug_bounds("log-divider").unwrap();
    // The list has room, and the saved width is not changed by the window.
    assert!(tree.size.width < px(width / 2.0), "{tree:?}");
    assert!(details.left() > tree.right() + px(50.0), "{details:?}");
    assert!(details.right() < px(width));
    assert_eq!(log_sizes(&ui).tree_width, 600.0);

    // Dragged far to both sides.
    let none = Modifiers::default();
    let to = drag_log_divider(&mut ui, "log-tree-divider", 200.0);
    ui.cx.simulate_mouse_up(to, MouseButton::Left, none);
    let widest = log_sizes(&ui).tree_width;
    assert!((widest - f32::from(tree.size.width)).abs() < 1.0);
    let to = drag_log_divider(&mut ui, "log-tree-divider", -widest);
    ui.cx.simulate_mouse_up(to, MouseButton::Left, none);
    assert_eq!(log_sizes(&ui).tree_width, 120.0);
}

#[gpui_kit::test]
fn the_log_is_narrowed_by_the_tree_and_the_filters(cx: &mut TestAppContext) {
    use crate::log_filters::Revision;
    use crate::text_field::TextField;

    let mut ui = Ui::start(cx, "git log filters", "one\n", Settings::default(), true);
    let dir = ui.dir.clone();
    git(&dir, &["init", "-q", "-b", "main"]);
    // The helper commits as `t`.
    git(&dir, &["add", "test.php"]);
    git(&dir, &["commit", "-qm", "first by Ann"]);
    git(&dir, &["tag", "v1"]);
    git(&dir, &["switch", "-q", "-c", "topic"]);
    std::fs::write(dir.join("t.php"), "t\n").unwrap();
    git(&dir, &["add", "t.php"]);
    git(
        &dir,
        &[
            "-c",
            "user.name=Bob Roe",
            "-c",
            "user.email=bob@example.com",
            "commit",
            "-qm",
            "topic by Bob",
        ],
    );
    git(&dir, &["switch", "-q", "main"]);
    std::fs::write(dir.join("m.php"), "m\n").unwrap();
    git(&dir, &["add", "m.php"]);
    git(&dir, &["commit", "-qm", "main by Ann"]);
    let window = ui.window.clone();
    ui.cx
        .update(|w, cx| window.update(cx, |this, cx| this.open_file(&dir.join("test.php"), w, cx)));
    ui.wait("the repository", |ui| {
        ui.cx.executor().advance_clock(Duration::from_secs(11));
        ui.window.read_with(&ui.cx, |w, _| w.repository.is_some())
    });
    ui.cx
        .update(|w, cx| window.update(cx, |this, cx| this.show_log(w, cx)));
    let log = ui
        .window
        .read_with(&ui.cx, |w, _| w.git_tabs.log_view().cloned().unwrap());
    let subjects = |ui: &Ui| log.read_with(&ui.cx, |l, _| l.subjects());
    ui.wait("the log and the tree", |ui| {
        log.read_with(&ui.cx, |l, _| {
            l.subjects().len() == 3 && !l.tree_names().3.is_empty()
        })
    });
    let (local, remote, tags, authors) = log.read_with(&ui.cx, |l, _| l.tree_names());
    assert_eq!(
        (local.len(), remote.len(), tags, authors),
        (
            2,
            0,
            vec!["v1".to_owned()],
            vec!["t".to_owned(), "Bob Roe".to_owned()]
        )
    );

    // A branch of the tree: only its commits, and the graph stays.
    ui.cx.update(|_, cx| {
        log.update(cx, |l, cx| {
            l.apply(
                |f| f.revision = Some(Revision::Branch("topic".to_owned())),
                cx,
            );
        });
    });
    ui.wait("the commits of topic", |ui| {
        subjects(ui) == ["topic by Bob", "first by Ann"]
    });
    assert_eq!(log.read_with(&ui.cx, |l, _| l.graph_nodes().len()), 2);
    // A tag, too.
    ui.cx.update(|_, cx| {
        log.update(cx, |l, cx| {
            l.apply(|f| f.revision = Some(Revision::Tag("v1".to_owned())), cx);
        });
    });
    ui.wait("the commits of v1", |ui| subjects(ui) == ["first by Ann"]);

    // The user narrows the list of all branches; the commits found are not connected.
    ui.cx.update(|_, cx| {
        log.update(cx, |l, cx| {
            l.apply(
                |f| {
                    f.revision = None;
                    f.user = TextField::with_text("Bob");
                },
                cx,
            );
        });
    });
    ui.wait("the commits of Bob", |ui| subjects(ui) == ["topic by Bob"]);
    assert!(log.read_with(&ui.cx, |l, _| l.graph_nodes().is_empty()));
    // The paths and the text together with the user.
    ui.cx.update(|_, cx| {
        log.update(cx, |l, cx| {
            l.apply(
                |f| {
                    f.user = TextField::with_text("");
                    f.paths = TextField::with_text("m.php");
                    f.search = TextField::with_text("MAIN");
                },
                cx,
            );
        });
    });
    ui.wait("the commits in m.php", |ui| subjects(ui) == ["main by Ann"]);
    // The case counts when asked.
    ui.cx
        .update(|_, cx| log.update(cx, |l, cx| l.apply(|f| f.case_sensitive = true, cx)));
    ui.wait("nothing in that case", |ui| subjects(ui).is_empty());

    // A regular expression that is not valid is said, and the list stays.
    ui.cx.update(|_, cx| {
        log.update(cx, |l, cx| {
            l.apply(
                |f| {
                    f.paths = TextField::with_text("");
                    f.case_sensitive = false;
                    f.search = TextField::with_text("by");
                },
                cx,
            );
        });
    });
    ui.wait("the commits with by", |ui| subjects(ui).len() == 3);
    ui.cx.update(|_, cx| {
        log.update(cx, |l, cx| {
            l.apply(
                |f| {
                    f.regex = true;
                    f.search = TextField::with_text("(");
                },
                cx,
            );
        });
    });
    ui.wait("the message about the expression", |ui| {
        log.read_with(&ui.cx, |l, _| l.filter_error().is_some())
    });
    assert_eq!(subjects(&ui).len(), 3, "the list before stays");
    ui.cx.update(|_, cx| {
        log.update(cx, |l, cx| {
            l.apply(|f| f.search = TextField::with_text("^(first|topic)"), cx);
        });
    });
    ui.wait("the commits of the expression", |ui| {
        subjects(ui) == ["topic by Bob", "first by Ann"]
            && log.read_with(&ui.cx, |l, _| l.filter_error().is_none())
    });
}

/// A program that answers `php -r` with a version and a binary, as the stand-in for `php`.
#[cfg(windows)]
fn fake_php(dir: &std::path::Path) -> PathBuf {
    let path = dir.join("fake-php.cmd");
    std::fs::write(
        &path,
        "@echo off
echo 8.9.9
echo fake-binary
",
    )
    .unwrap();
    path
}

/// A program that answers `php -r` with a version and a binary, as the stand-in for `php`.
#[cfg(unix)]
fn fake_php(dir: &std::path::Path) -> PathBuf {
    use std::os::unix::fs::PermissionsExt as _;
    let path = dir.join("fake-php");
    std::fs::write(
        &path,
        "#!/bin/sh
echo 8.9.9
echo fake-binary
",
    )
    .unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

fn open_settings(ui: &mut Ui) {
    let window = ui.window.clone();
    ui.cx
        .update(|w, cx| window.update(cx, |this, cx| this.open_settings_dialog(w, cx)));
}

#[gpui_kit::test]
fn a_file_chosen_with_the_browse_button_is_the_path_of_the_tool(cx: &mut TestAppContext) {
    use crate::session::Tool;

    let mut ui = Ui::start(cx, "settings browse", "one\n", Settings::default(), true);
    let window = ui.window.clone();
    let chosen = std::env::temp_dir().join("php-chosen").join("php");
    open_settings(&mut ui);
    ui.cx.update(|_, cx| {
        window.update(cx, |w, cx| {
            let dialog = w.settings_dialog.as_mut().unwrap();
            dialog.type_path(Tool::Php, true, "");
            w.set_chosen_path(Tool::Php, &chosen, cx);
        });
    });
    let shown = ui.window.read_with(&ui.cx, |w, _| {
        w.settings_dialog.as_ref().unwrap().path_text(Tool::Php)
    });
    assert_eq!(shown, chosen.to_string_lossy());
    // `OK` keeps it for the project, like a typed one.
    ui.keys("enter");
    let key = phpr_project::project_key(&ui.dir);
    let stored = ui
        .window
        .read_with(&ui.cx, |w, _| w.session.executables(Tool::Php));
    assert_eq!(
        stored.projects.get(&key).map(String::as_str),
        Some(chosen.to_string_lossy().as_ref())
    );
}

#[gpui_kit::test]
fn the_settings_dialog_stores_the_paths_per_project_and_everywhere(cx: &mut TestAppContext) {
    use crate::session::Tool;

    let mut ui = Ui::start(cx, "settings paths", "one\n", Settings::default(), true);
    let project = ui.dir.clone();
    let window = ui.window.clone();
    open_settings(&mut ui);
    assert!(
        ui.window
            .read_with(&ui.cx, |w, _| w.settings_dialog.is_some())
    );
    // The path for this project, and the one for all local projects.
    ui.cx.update(|_, cx| {
        window.update(cx, |w, _| {
            let dialog = w.settings_dialog.as_mut().unwrap();
            dialog.type_path(Tool::Php, true, "/p/php");
            dialog.type_path(Tool::Php, false, "/all/php");
            dialog.type_path(Tool::Git, true, "/p/git");
        });
    });
    // `Cancel` writes nothing.
    ui.keys("escape");
    let php = |ui: &Ui, tool| {
        ui.window
            .read_with(&ui.cx, |w, _| w.session.executables(tool))
    };
    assert!(php(&ui, Tool::Php).projects.is_empty() && php(&ui, Tool::Php).local.is_none());
    // `OK` (Enter) does.
    open_settings(&mut ui);
    ui.cx.update(|_, cx| {
        window.update(cx, |w, _| {
            let dialog = w.settings_dialog.as_mut().unwrap();
            dialog.type_path(Tool::Php, true, "/p/php");
            dialog.type_path(Tool::Php, false, "/all/php");
            dialog.type_path(Tool::Git, true, "/p/git");
            dialog.set_reopen(false);
        });
    });
    ui.keys("enter");
    assert!(
        ui.window
            .read_with(&ui.cx, |w, _| w.settings_dialog.is_none())
    );
    let key = phpr_project::project_key(&project);
    let stored = php(&ui, Tool::Php);
    assert_eq!(
        stored.projects.get(&key).map(String::as_str),
        Some("/p/php")
    );
    assert_eq!(stored.local.as_deref(), Some("/all/php"));
    assert_eq!(
        php(&ui, Tool::Git).projects.get(&key).map(String::as_str),
        Some("/p/git")
    );
    assert!(
        !ui.window
            .read_with(&ui.cx, |w, _| w.session.reopen_last_project())
    );
    // The project's own path comes first; opened again, the dialog shows what is stored.
    assert_eq!(stored.choose(&project).program.as_deref(), Some("/p/php"));
    open_settings(&mut ui);
    ui.cx.update(|_, cx| {
        window.update(cx, |w, _| {
            let dialog = w.settings_dialog.as_mut().unwrap();
            dialog.type_path(Tool::Php, true, "");
        });
    });
    // An empty path removes the setting of the project; the general one stays.
    ui.keys("enter");
    let stored = php(&ui, Tool::Php);
    assert!(stored.projects.is_empty());
    assert_eq!(stored.local.as_deref(), Some("/all/php"));
}

#[gpui_kit::test]
fn the_test_button_runs_the_program_that_is_typed(cx: &mut TestAppContext) {
    use crate::session::Tool;

    let mut ui = Ui::start(cx, "settings test", "one\n", Settings::default(), true);
    let window = ui.window.clone();
    let program = fake_php(&ui.dir);
    open_settings(&mut ui);
    // A program that answers like php.
    ui.cx.update(|w, cx| {
        window.update(cx, |this, cx| {
            this.settings_dialog.as_mut().unwrap().type_path(
                Tool::Php,
                true,
                &program.to_string_lossy(),
            );
            this.test_settings_tool(Tool::Php, w, cx);
        });
    });
    let result = |ui: &Ui, tool| {
        ui.window.read_with(&ui.cx, |w, _| {
            w.settings_dialog.as_ref().unwrap().result(tool)
        })
    };
    ui.wait("the answer of php", |ui| result(ui, Tool::Php).is_some());
    assert_eq!(
        result(&ui, Tool::Php),
        Some(Ok("PHP 8.9.9 (fake-binary)".to_owned()))
    );
    // A program that does not exist is said, not mistaken for an answer.
    ui.cx.update(|w, cx| {
        window.update(cx, |this, cx| {
            this.settings_dialog
                .as_mut()
                .unwrap()
                .type_path(Tool::Php, true, "phpr-no-such-php");
            this.test_settings_tool(Tool::Php, w, cx);
        });
    });
    ui.wait("the message", |ui| result(ui, Tool::Php).is_some());
    let failed = result(&ui, Tool::Php).unwrap().unwrap_err();
    assert!(failed.contains("phpr-no-such-php"), "{failed}");
    // Git of the system answers with its version; a path that is wrong is said.
    ui.cx.update(|w, cx| {
        window.update(cx, |this, cx| {
            this.settings_dialog
                .as_mut()
                .unwrap()
                .type_path(Tool::Git, true, "");
            this.test_settings_tool(Tool::Git, w, cx);
        });
    });
    ui.wait("the version of git", |ui| result(ui, Tool::Git).is_some());
    assert!(
        result(&ui, Tool::Git)
            .unwrap()
            .is_ok_and(|text| text.starts_with("git "))
    );
    ui.cx.update(|w, cx| {
        window.update(cx, |this, cx| {
            this.settings_dialog
                .as_mut()
                .unwrap()
                .type_path(Tool::Git, true, "phpr-no-such-git");
            this.test_settings_tool(Tool::Git, w, cx);
        });
    });
    ui.wait("the message of git", |ui| {
        result(ui, Tool::Git).is_some_and(|r| r.is_err())
    });
}

#[gpui_kit::test]
fn the_php_page_finds_the_folder_tests_php_and_saves_the_container(cx: &mut TestAppContext) {
    use phpr_project::{DockerKind, DockerTarget};
    use phpr_settings::PhpInterpreterKind;

    let mut ui = Ui::start(
        cx,
        "settings docker",
        "one
",
        Settings::default(),
        true,
    );
    let window = ui.window.clone();
    let scratch = folder_of_test("settings-docker-fake");
    std::fs::create_dir_all(&scratch).unwrap();
    let docker = fake_docker(&scratch, &ui.dir);
    let project = ui.dir.clone();
    ui.window
        .update(&mut ui.cx, |w, _| w.session.trust(&project));
    open_settings(&mut ui);
    // A Compose service is an interpreter; choosing it makes it the one of the project.
    ui.cx.update(|_, cx| {
        window.update(cx, |this, _| {
            let dialog = this.settings_dialog.as_mut().unwrap();
            dialog.add_interpreter(
                "Docker Compose: php",
                PhpInterpreterKind::Docker {
                    kind: phpr_settings::DockerKind::Service,
                    name: "php".to_owned(),
                    options: Default::default(),
                },
            );
            dialog.choose_interpreter(Some("Docker Compose: php".to_owned()));
            dialog.type_docker("", &docker.to_string_lossy());
        });
    });
    let dialog = |ui: &Ui| {
        ui.window
            .read_with(&ui.cx, |w, _| {
                w.settings_dialog
                    .as_ref()
                    .map(|d| (d.docker_note(), d.docker_workdir()))
            })
            .unwrap()
    };
    // `Detect` reads the folder from the mounts and warns about the volume over `vendor`.
    ui.cx
        .update(|_, cx| window.update(cx, |this, cx| this.detect_settings_docker_folder(cx)));
    ui.wait("the folder", |ui| dialog(ui).0.is_some());
    let (note, workdir) = dialog(&ui);
    assert_eq!(workdir, "/app");
    let (text, failed) = note.unwrap();
    assert!(!failed && text.contains("/app/vendor"), "{text}");
    // `Test` runs PHP in the container.
    ui.cx.update(|w, cx| {
        window.update(cx, |this, cx| this.test_settings_docker(w, cx));
    });
    ui.wait("the version", |ui| {
        dialog(ui)
            .0
            .is_some_and(|(text, _)| text.starts_with("PHP "))
    });
    let (text, failed) = dialog(&ui).0.unwrap();
    assert!(!failed, "{text}");
    assert_eq!(
        text,
        "PHP 8.3.6 (/usr/local/bin/php) in the compose service php"
    );
    // `OK` keeps the container and the choice with the project.
    ui.keys("enter");
    let key = phpr_project::project_key(&ui.dir);
    let saved = ui
        .window
        .read_with(&ui.cx, |w, _| w.session.docker_target(&key));
    assert_eq!(
        saved,
        Some(DockerTarget {
            kind: DockerKind::Service,
            name: "php".to_owned(),
            workdir: "/app".to_owned(),
            ..Default::default()
        })
    );
    assert_eq!(
        ui.window
            .read_with(&ui.cx, |w, _| w.session.chosen_interpreter(&key)),
        Some("Docker Compose: php".to_owned())
    );
    // The dialog shows the choice again after a restart of the dialog.
    open_settings(&mut ui);
    assert_eq!(
        ui.window.read_with(&ui.cx, |w, _| w
            .settings_dialog
            .as_ref()
            .unwrap()
            .chosen_interpreter()),
        Some("Docker Compose: php".to_owned())
    );
    // `Project Default` and `OK` removes the container again.
    ui.cx.update(|_, cx| {
        window.update(cx, |this, _| {
            this.settings_dialog
                .as_mut()
                .unwrap()
                .choose_interpreter(None);
        });
    });
    ui.keys("enter");
    assert_eq!(
        ui.window
            .read_with(&ui.cx, |w, _| w.session.docker_target(&key)),
        None
    );
    assert_eq!(
        ui.window
            .read_with(&ui.cx, |w, _| w.session.chosen_interpreter(&key)),
        None
    );
    // The interpreter itself stays in the list for the next time.
    assert_eq!(
        ui.window
            .read_with(&ui.cx, |w, _| w.session.php_interpreters().len()),
        1
    );
    let _ = std::fs::remove_dir_all(&scratch);
}

#[gpui_kit::test]
fn a_container_saved_before_the_named_interpreters_becomes_one(cx: &mut TestAppContext) {
    use phpr_project::{DockerKind, DockerTarget};

    let mut ui = Ui::start(
        cx,
        "settings legacy docker",
        "one
",
        Settings::default(),
        true,
    );
    let key = phpr_project::project_key(&ui.dir);
    let target = DockerTarget {
        kind: DockerKind::Service,
        name: "web".to_owned(),
        workdir: "/app".to_owned(),
        ..Default::default()
    };
    ui.window.update(&mut ui.cx, |w, _| {
        w.session
            .set_docker_target(key.clone(), Some(target.clone()));
    });
    open_settings(&mut ui);
    let (names, chosen) = ui.window.read_with(&ui.cx, |w, _| {
        let dialog = w.settings_dialog.as_ref().unwrap();
        (dialog.interpreter_names(), dialog.chosen_interpreter())
    });
    assert_eq!(names, ["Docker Compose: web"]);
    assert_eq!(chosen.as_deref(), Some("Docker Compose: web"));
    // `OK` without a change keeps the container and writes the interpreter.
    ui.keys("enter");
    let saved = ui
        .window
        .read_with(&ui.cx, |w, _| w.session.docker_target(&key));
    assert_eq!(saved, Some(target));
    let entries = ui
        .window
        .read_with(&ui.cx, |w, _| w.session.php_interpreters());
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].project.as_deref(), Some(key.as_str()));
}

#[gpui_kit::test]
fn cli_interpreters_adds_a_remote_interpreter_and_cancel_undoes_it(cx: &mut TestAppContext) {
    let mut ui = Ui::start(
        cx,
        "settings cli interpreters",
        "one
",
        Settings::default(),
        true,
    );
    let window = ui.window.clone();
    let scratch = folder_of_test("settings-cli-fake");
    std::fs::create_dir_all(&scratch).unwrap();
    let docker = fake_docker(&scratch, &ui.dir);
    open_settings(&mut ui);
    let names = |ui: &Ui| {
        ui.window.read_with(&ui.cx, |w, _| {
            w.settings_dialog.as_ref().unwrap().interpreter_names()
        })
    };
    // `...` opens the dialog; `+ Remote...` asks Docker for the services.
    ui.cx.update(|_, cx| {
        window.update(cx, |this, cx| {
            this.settings_dialog
                .as_mut()
                .unwrap()
                .type_docker("", "docker");
            this.open_cli_interpreters(cx);
            this.open_remote_interpreter(cx);
            this.settings_dialog
                .as_mut()
                .unwrap()
                .type_remote("php", &docker.to_string_lossy());
            this.load_remote_sources(cx);
        });
    });
    ui.wait("the services", |ui| {
        ui.window.read_with(&ui.cx, |w, _| {
            w.settings_dialog
                .as_ref()
                .unwrap()
                .remote_sources()
                .is_some()
        })
    });
    assert_eq!(
        ui.window.read_with(&ui.cx, |w, _| w
            .settings_dialog
            .as_ref()
            .unwrap()
            .remote_sources()),
        Some(vec!["php".to_owned()])
    );
    // `Enter` is `OK` of the top dialog: the interpreter is added with its default name.
    ui.keys("enter");
    assert_eq!(names(&ui), ["Docker Compose: php"]);
    // `Escape` is `Cancel` of `CLI Interpreters`: the list is as it was.
    ui.keys("escape");
    assert!(names(&ui).is_empty());
    assert!(!ui.window.read_with(&ui.cx, |w, _| {
        w.settings_dialog.as_ref().unwrap().cli_open()
    }));
    // Again, and this time `OK`: the interpreter is kept and the page can choose it.
    ui.cx.update(|_, cx| {
        window.update(cx, |this, cx| {
            this.open_cli_interpreters(cx);
            this.open_remote_interpreter(cx);
            this.settings_dialog
                .as_mut()
                .unwrap()
                .type_remote("php", "docker");
            this.confirm_remote_interpreter(cx);
            this.confirm_cli_interpreters(cx);
        });
    });
    assert_eq!(names(&ui), ["Docker Compose: php"]);
    let _ = std::fs::remove_dir_all(&scratch);
}

#[gpui_kit::test]
fn the_options_of_a_docker_interpreter_are_saved_changed_and_used_to_run_php(
    cx: &mut TestAppContext,
) {
    let mut ui = Ui::start(
        cx,
        "settings docker options",
        "<?php
echo 1;
",
        Settings::default(),
        true,
    );
    let window = ui.window.clone();
    let scratch = folder_of_test("settings-docker-options");
    let docker = fake_docker_run(&scratch);
    let project = ui.dir.clone();
    let program = docker.to_string_lossy().into_owned();
    ui.window.update(&mut ui.cx, |w, _| {
        w.session.trust(&project);
        w.docker_program = Some(program.clone());
    });
    open_settings(&mut ui);
    // `+ Remote...` with the files, the variables and the path of PHP.
    ui.cx.update(|_, cx| {
        window.update(cx, |this, cx| {
            this.open_cli_interpreters(cx);
            this.open_remote_interpreter(cx);
            let dialog = this.settings_dialog.as_mut().unwrap();
            dialog.type_remote("php", &program);
            dialog.type_remote_options(
                "docker-compose.yml;dev.yml",
                "K=v",
                "/usr/local/bin/php8.3",
            );
            this.confirm_remote_interpreter(cx);
            this.confirm_cli_interpreters(cx);
            let dialog = this.settings_dialog.as_mut().unwrap();
            dialog.choose_interpreter(Some("Docker Compose: php".to_owned()));
            dialog.type_docker("/app", &program);
        });
    });
    ui.keys("enter");
    let key = phpr_project::project_key(&ui.dir);
    let saved = ui
        .window
        .read_with(&ui.cx, |w, _| w.session.docker_target(&key))
        .unwrap();
    assert_eq!(saved.config_files, ["docker-compose.yml", "dev.yml"]);
    assert_eq!(saved.environment, [("K".to_owned(), "v".to_owned())]);
    assert_eq!(saved.php_path, "/usr/local/bin/php8.3");
    // Run starts PHP with them.
    open_test_file(&mut ui);
    ui.keys("ctrl-shift-f10");
    wait_run(&mut ui, "the run", |ui| {
        run_texts(ui)
            .iter()
            .any(|line| line.starts_with("Process finished"))
    });
    let args = std::fs::read_to_string(scratch.join("args.txt")).unwrap_or_default();
    assert!(
        args.contains("compose -f docker-compose.yml -f dev.yml"),
        "{args}"
    );
    // `cmd.exe` echoes the argument with quotes.
    assert!(args.contains("-e") && args.contains("K=v"), "{args}");
    assert!(
        args.contains("/usr/local/bin/php8.3 /app/test.php"),
        "{args}"
    );
    // `Configure...` changes the interpreter; the name and the choice stay.
    open_settings(&mut ui);
    ui.cx.update(|_, cx| {
        window.update(cx, |this, cx| {
            this.open_cli_interpreters(cx);
            this.configure_interpreter(cx);
            let dialog = this.settings_dialog.as_mut().unwrap();
            dialog.type_remote_options("", "A=1;B=2", "php");
            this.confirm_remote_interpreter(cx);
            this.confirm_cli_interpreters(cx);
        });
    });
    assert_eq!(
        ui.window.read_with(&ui.cx, |w, _| (
            w.settings_dialog.as_ref().unwrap().interpreter_names(),
            w.settings_dialog.as_ref().unwrap().chosen_interpreter()
        )),
        (
            vec!["Docker Compose: php".to_owned()],
            Some("Docker Compose: php".to_owned())
        )
    );
    ui.keys("enter");
    let saved = ui
        .window
        .read_with(&ui.cx, |w, _| w.session.docker_target(&key))
        .unwrap();
    assert!(saved.config_files.is_empty());
    assert_eq!(
        saved.environment,
        [
            ("A".to_owned(), "1".to_owned()),
            ("B".to_owned(), "2".to_owned())
        ]
    );
    assert_eq!(saved.php_path, "");
    assert_eq!(saved.workdir, "/app");
    let _ = std::fs::remove_dir_all(&scratch);
}

#[gpui_kit::test]
fn the_lifecycle_of_a_compose_interpreter_decides_between_run_and_exec(cx: &mut TestAppContext) {
    use phpr_settings::Lifecycle;

    let mut ui = Ui::start(
        cx,
        "settings docker lifecycle",
        "<?php
echo 1;
",
        Settings::default(),
        true,
    );
    let window = ui.window.clone();
    let scratch = folder_of_test("settings-docker-lifecycle");
    // The stand-in says that the service `php` runs.
    let docker = fake_docker_run(&scratch);
    let project = ui.dir.clone();
    let program = docker.to_string_lossy().into_owned();
    ui.window.update(&mut ui.cx, |w, _| {
        w.session.trust(&project);
        w.docker_program = Some(program.clone());
    });
    open_settings(&mut ui);
    ui.cx.update(|_, cx| {
        window.update(cx, |this, cx| {
            this.open_cli_interpreters(cx);
            this.open_remote_interpreter(cx);
            let dialog = this.settings_dialog.as_mut().unwrap();
            dialog.type_remote("php", &program);
            dialog.type_remote_lifecycle(Lifecycle::Run);
            this.confirm_remote_interpreter(cx);
            this.confirm_cli_interpreters(cx);
            let dialog = this.settings_dialog.as_mut().unwrap();
            dialog.choose_interpreter(Some("Docker Compose: php".to_owned()));
            dialog.type_docker("/app", &program);
        });
    });
    ui.keys("enter");
    let key = phpr_project::project_key(&ui.dir);
    let saved = ui
        .window
        .read_with(&ui.cx, |w, _| w.session.docker_target(&key))
        .unwrap();
    assert_eq!(saved.lifecycle, phpr_project::Lifecycle::Run);
    // The service runs, and the script still goes into a new container.
    open_test_file(&mut ui);
    ui.keys("ctrl-shift-f10");
    wait_run(&mut ui, "the run", |ui| {
        run_texts(ui)
            .iter()
            .any(|line| line.starts_with("Process finished"))
    });
    let args = std::fs::read_to_string(scratch.join("args.txt")).unwrap_or_default();
    assert!(args.contains("run --rm"), "{args}");
    assert!(!args.contains("exec"), "{args}");
    // `Configure...` changes it to `exec`.
    open_settings(&mut ui);
    ui.cx.update(|_, cx| {
        window.update(cx, |this, cx| {
            this.open_cli_interpreters(cx);
            this.configure_interpreter(cx);
            this.settings_dialog
                .as_mut()
                .unwrap()
                .type_remote_lifecycle(Lifecycle::Exec);
            this.confirm_remote_interpreter(cx);
            this.confirm_cli_interpreters(cx);
        });
    });
    ui.keys("enter");
    wait_run(&mut ui, "its end", |ui| !run_running(ui));
    std::fs::remove_file(scratch.join("args.txt")).unwrap();
    ui.keys("ctrl-shift-f10");
    wait_run(&mut ui, "the second run", |_| {
        std::fs::read_to_string(scratch.join("args.txt")).is_ok_and(|text| text.ends_with('\n'))
    });
    let args = std::fs::read_to_string(scratch.join("args.txt")).unwrap_or_default();
    assert!(args.contains("exec"), "{args}");
    assert!(!args.contains("run --rm"), "{args}");
    let _ = std::fs::remove_dir_all(&scratch);
}

#[gpui_kit::test]
fn a_local_interpreter_sets_the_path_of_the_project_and_default_clears_it_again(
    cx: &mut TestAppContext,
) {
    use crate::session::Tool;
    use phpr_settings::PhpInterpreterKind;

    let mut ui = Ui::start(
        cx,
        "settings local interpreter",
        "one
",
        Settings::default(),
        true,
    );
    let window = ui.window.clone();
    let project = ui.dir.clone();
    ui.window.update(&mut ui.cx, |w, _| {
        w.session
            .set_executables(Tool::Php, Some(&project), "/usr/bin/php", "");
    });
    open_settings(&mut ui);
    ui.cx.update(|_, cx| {
        window.update(cx, |this, _| {
            let dialog = this.settings_dialog.as_mut().unwrap();
            dialog.add_interpreter(
                "PHP 8.4",
                PhpInterpreterKind::Local {
                    path: "/usr/bin/php8.4".to_owned(),
                },
            );
            dialog.choose_interpreter(Some("PHP 8.4".to_owned()));
        });
    });
    ui.keys("enter");
    let values = |ui: &Ui| {
        ui.window.read_with(&ui.cx, |w, _| {
            w.session.executable_values(Tool::Php, Some(&ui.dir))
        })
    };
    assert_eq!(values(&ui).0, "/usr/bin/php8.4");
    open_settings(&mut ui);
    ui.cx.update(|_, cx| {
        window.update(cx, |this, _| {
            this.settings_dialog
                .as_mut()
                .unwrap()
                .choose_interpreter(None);
        });
    });
    ui.keys("enter");
    // The path of the project is the one place for both, so `Project Default` is empty again.
    assert_eq!(values(&ui).0, "");
}

/// Draws a frame, so that the fields have their places.
fn draw(ui: &mut Ui) {
    ui.cx
        .simulate_resize(size(px(1000.0), px(crate::metrics::WINDOW_MIN_SIZE.1)));
    ui.cx.run_until_parked();
}

/// A click in the middle of the element that the test selector `selector` marks.
#[track_caller]
fn click_field(ui: &mut Ui, selector: &'static str) {
    let bounds = ui
        .cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("no field {selector}"));
    ui.cx.simulate_click(bounds.center(), Modifiers::default());
    ui.cx.run_until_parked();
}

#[gpui_kit::test]
fn the_fields_of_the_settings_dialog_take_the_keyboard_when_they_are_clicked(
    cx: &mut TestAppContext,
) {
    use crate::session::Tool;

    let mut ui = Ui::start(
        cx,
        "settings click fields",
        "one
",
        Settings::default(),
        true,
    );
    open_settings(&mut ui);
    let window = ui.window.clone();
    // The PHP page: the path has the keyboard first.
    ui.cx.update(|_, cx| {
        window.update(cx, |this, _| {
            this.settings_dialog
                .as_mut()
                .unwrap()
                .type_path(Tool::Php, true, "");
        });
    });
    draw(&mut ui);
    let search = |ui: &Ui| {
        ui.window.read_with(&ui.cx, |w, _| {
            let dialog = w.settings_dialog.as_ref().unwrap();
            (dialog.search_has_keyboard(), dialog.search_text())
        })
    };
    assert!(!search(&ui).0);
    // A click on the search of the tree gives it the keyboard.
    click_field(&mut ui, "settings-field-Search");
    ui.keys("p->p h->h");
    assert_eq!(search(&ui), (true, "ph".to_owned()));
    // A click on the path takes it back: the typing goes there.
    click_field(&mut ui, "settings-field-empty: php as it is found");
    ui.keys("/->/ u->u");
    let (has_search, typed) = search(&ui);
    assert!(!has_search && typed == "ph", "the search keeps what it had");
    assert_eq!(
        ui.window.read_with(&ui.cx, |w, _| w
            .settings_dialog
            .as_ref()
            .unwrap()
            .path_text(Tool::Php)),
        "/u"
    );
}

#[gpui_kit::test]
fn the_fields_of_cli_interpreters_take_the_keyboard_when_they_are_clicked(cx: &mut TestAppContext) {
    let mut ui = Ui::start(
        cx,
        "cli click fields",
        "one
",
        Settings::default(),
        true,
    );
    open_settings(&mut ui);
    let window = ui.window.clone();
    ui.cx.update(|_, cx| {
        window.update(cx, |this, cx| {
            this.open_cli_interpreters(cx);
            this.add_local_interpreter(cx);
        });
    });
    draw(&mut ui);
    let name_has_keyboard = |ui: &Ui| {
        ui.window.read_with(&ui.cx, |w, _| {
            w.settings_dialog.as_ref().unwrap().cli_name_has_keyboard()
        })
    };
    // A new local interpreter starts with the path.
    assert!(!name_has_keyboard(&ui));
    click_field(&mut ui, "settings-field-Interpreter name");
    assert!(name_has_keyboard(&ui));
    click_field(&mut ui, "settings-field-empty: php as it is found");
    assert!(!name_has_keyboard(&ui));
}

#[gpui_kit::test]
fn the_fields_of_new_worktree_take_the_keyboard_when_they_are_clicked(cx: &mut TestAppContext) {
    let mut ui = Ui::start(
        cx,
        "worktree click fields",
        "one
",
        Settings::default(),
        true,
    );
    let (_dir, _linked) = repository_with_worktree(&mut ui);
    let window = ui.window.clone();
    ui.cx
        .update(|w, cx| window.update(cx, |this, cx| this.open_new_worktree(w, cx)));
    draw(&mut ui);
    let focused = |ui: &Ui| {
        ui.window.read_with(&ui.cx, |w, _| {
            w.worktree_dialog.as_ref().unwrap().focused_field()
        })
    };
    assert_eq!(focused(&ui), Some("branch"));
    click_field(&mut ui, "worktree-field-Path:");
    assert_eq!(focused(&ui), Some("path"));
    click_field(&mut ui, "worktree-field-Branch:");
    assert_eq!(focused(&ui), Some("branch"));
}

#[gpui_kit::test]
fn the_docker_test_names_a_docker_that_is_not_installed(cx: &mut TestAppContext) {
    use phpr_settings::PhpInterpreterKind;

    let mut ui = Ui::start(
        cx,
        "settings docker missing",
        "one
",
        Settings::default(),
        true,
    );
    let window = ui.window.clone();
    open_settings(&mut ui);
    let note = |ui: &Ui| {
        ui.window.read_with(&ui.cx, |w, _| {
            w.settings_dialog.as_ref().unwrap().docker_note()
        })
    };
    // A program that does not exist is named.
    ui.cx.update(|w, cx| {
        window.update(cx, |this, cx| {
            let dialog = this.settings_dialog.as_mut().unwrap();
            dialog.add_interpreter(
                "Docker: php:8.3-cli",
                PhpInterpreterKind::Docker {
                    kind: phpr_settings::DockerKind::Image,
                    name: "php:8.3-cli".to_owned(),
                    options: Default::default(),
                },
            );
            dialog.choose_interpreter(Some("Docker: php:8.3-cli".to_owned()));
            dialog.type_docker("/app", "phpr-no-such-docker");
            this.test_settings_docker(w, cx);
        });
    });
    ui.wait("the message", |ui| {
        note(ui).is_some_and(|(t, _)| t.contains("not found"))
    });
}

/// The folder `Ui::start` makes for the test `name`, without taking the name.
fn folder_of_test(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("phpr-ui-{}-{name}", std::process::id()))
}

/// The files of the groups, `(group, file name, pinned, active)`, from left to right.
fn group_files(ui: &Ui) -> Vec<(usize, String, bool, bool)> {
    ui.window.read_with(&ui.cx, |w, cx| {
        let mut files = Vec::new();
        for (at, id) in w.tabs.ids().into_iter().enumerate() {
            let Some(tabs) = w.tabs.group(id) else {
                continue;
            };
            for (index, editor) in tabs.iter().enumerate() {
                files.push((
                    at,
                    editor.read(cx).file_name(),
                    tabs.is_pinned(index),
                    tabs.active_index() == Some(index),
                ));
            }
        }
        files
    })
}

#[gpui_kit::test]
fn the_tabs_and_groups_of_a_project_come_back_and_files_that_are_gone_are_skipped(
    cx: &mut TestAppContext,
) {
    use phpr_settings::{SavedEditors, SavedGroup, SavedLayout, SavedTab};

    let name = "restore tabs";
    let dir = folder_of_test(name);
    std::fs::create_dir_all(&dir).unwrap();
    for file in ["a.php", "b.php", "c.php"] {
        std::fs::write(dir.join(file), "<?php\nabcdef\nxyz\n").unwrap();
    }
    let tab = |file: &str, pinned: bool| SavedTab {
        path: dir.join(file).to_string_lossy().into_owned(),
        pinned,
        line: 1,
        column: 3,
        scroll: 0.0,
    };
    let group = |tabs: Vec<SavedTab>, active: usize| SavedGroup { tabs, active };
    // Three groups: `a` (pinned) and `b` at the left, `c` and a file that is gone at the top
    // right, and a group below whose only file is gone.
    let saved = SavedEditors {
        groups: vec![
            group(vec![tab("a.php", true), tab("b.php", false)], 1),
            group(vec![tab("c.php", false), tab("gone.php", false)], 0),
            group(vec![tab("also-gone.php", false)], 0),
        ],
        layout: SavedLayout::Split {
            vertical: true,
            first: Box::new(SavedLayout::Group { index: 0 }),
            second: Box::new(SavedLayout::Split {
                vertical: false,
                first: Box::new(SavedLayout::Group { index: 1 }),
                second: Box::new(SavedLayout::Group { index: 2 }),
            }),
        },
        active_group: 1,
    };
    let mut settings = Settings::default();
    settings
        .editors
        .insert(phpr_project::project_key(&dir), saved);
    let mut ui = Ui::start(cx, name, "<?php\n", settings, true);
    ui.wait("the restored tabs", |ui| group_files(ui).len() == 3);
    assert_eq!(
        group_files(&ui),
        [
            (0, "a.php".to_owned(), true, false),
            (0, "b.php".to_owned(), false, true),
            (1, "c.php".to_owned(), false, true),
        ]
    );
    // The group of the missing file is gone, and the group that had the focus has it.
    assert_eq!(ui.window.read_with(&ui.cx, |w, _| w.tabs.group_count()), 2);
    let active = ui.window.read_with(&ui.cx, |w, cx| {
        w.active_editor().map(|editor| editor.read(cx).file_name())
    });
    assert_eq!(active.as_deref(), Some("c.php"));
    // The caret is where it was.
    let caret = ui.window.read_with(&ui.cx, |w, cx| {
        let position = w.active_editor().unwrap().read(cx).caret_position();
        (position.line, position.column)
    });
    assert_eq!(caret, (1, 3));
    // What was restored is not written over the saved state while it is restored, and a later
    // change is: both groups are still there.
    let saved = ui.window.read_with(&ui.cx, |w, _| {
        w.session.editors(&phpr_project::project_key(&dir))
    });
    assert_eq!(saved.map(|s| s.groups.len()), Some(3));
}

#[gpui_kit::test]
fn closing_and_opening_a_project_brings_back_its_groups(cx: &mut TestAppContext) {
    let mut ui = Ui::start(cx, "reopen project", "<?php\n", Settings::default(), true);
    let root = ui.dir.clone();
    let window = ui.window.clone();
    open_tabs(&mut ui, &["a.php", "b.php"]);
    // `b` is shown in a second group, and `a` is pinned.
    ui.cx
        .update(|w, cx| window.update(cx, |this, cx| this.split_editor(true, w, cx)));
    ui.wait("the second group", |ui| {
        ui.window
            .read_with(&ui.cx, |w, _| w.tabs.all().count() == 3)
    });
    let first = ui.window.read_with(&ui.cx, |w, _| w.tabs.ids()[0]);
    ui.cx.update(|w, cx| {
        window.update(cx, |this, cx| {
            this.focus_group(first, w, cx);
            this.activate_tab(0, w, cx);
            this.toggle_pin_active_tab(cx);
        });
    });
    let before = group_files(&ui);
    assert_eq!(before.len(), 3);
    // Close the project: the tabs go, the state stays.
    ui.cx.update(|handle, cx| {
        window.update(cx, |w, cx| {
            w.perform(&phpr_keymap::ActionId::new("CloseProject"), handle, cx);
        });
    });
    ui.cx.run_until_parked();
    assert!(group_files(&ui).is_empty());
    let key = phpr_project::project_key(&root);
    let saved = ui
        .window
        .read_with(&ui.cx, |w, _| w.session.editors(&key))
        .expect("the tabs were remembered");
    assert_eq!(saved.groups.len(), 2);
    // Open it again.
    ui.cx
        .update(|w, cx| window.update(cx, |this, cx| this.open_project(&root, w, cx)));
    ui.wait("the tabs again", |ui| group_files(ui).len() == 3);
    assert_eq!(group_files(&ui), before);
}

#[gpui_kit::test]
fn unsplit_gives_the_tabs_to_the_neighbor_and_does_not_open_a_file_twice(cx: &mut TestAppContext) {
    let mut ui = Ui::start(cx, "unsplit", "<?php\n", Settings::default(), true);
    let window = ui.window.clone();
    open_tabs(&mut ui, &["a.php", "b.php"]);
    // `b` is open in a second group as well, and `c` only there.
    ui.cx
        .update(|w, cx| window.update(cx, |this, cx| this.split_editor(true, w, cx)));
    ui.wait("the second group", |ui| {
        ui.window
            .read_with(&ui.cx, |w, _| w.tabs.all().count() == 3)
    });
    open_tabs(&mut ui, &["c.php"]);
    assert_eq!(
        group_files(&ui)
            .into_iter()
            .map(|(group, name, ..)| (group, name))
            .collect::<Vec<_>>(),
        [
            (0, "a.php".to_owned()),
            (0, "b.php".to_owned()),
            (1, "b.php".to_owned()),
            (1, "c.php".to_owned())
        ]
    );
    // `Unsplit` of the group that has the focus: `c` is added, `b` is there already.
    ui.cx
        .update(|w, cx| window.update(cx, |this, cx| this.unsplit(w, cx)));
    assert_eq!(ui.window.read_with(&ui.cx, |w, _| w.tabs.group_count()), 1);
    assert_eq!(
        tab_names(&ui),
        ["a.php", "b.php", "c.php"].map(str::to_owned)
    );
    // The tab that was shown (`c`) is the one that is shown.
    let shown = ui.window.read_with(&ui.cx, |w, cx| {
        w.active_editor().map(|editor| editor.read(cx).file_name())
    });
    assert_eq!(shown.as_deref(), Some("c.php"));
    // The only group stays.
    ui.cx
        .update(|w, cx| window.update(cx, |this, cx| this.unsplit(w, cx)));
    assert_eq!(ui.window.read_with(&ui.cx, |w, _| w.tabs.group_count()), 1);
}

#[gpui_kit::test]
fn unsplit_all_makes_one_group_and_the_orientation_can_be_turned(cx: &mut TestAppContext) {
    use crate::editor_groups::Layout;

    let mut ui = Ui::start(cx, "unsplit all", "<?php\n", Settings::default(), true);
    let window = ui.window.clone();
    open_tabs(&mut ui, &["a.php", "b.php"]);
    for vertical in [true, false] {
        ui.cx
            .update(|w, cx| window.update(cx, |this, cx| this.split_editor(vertical, w, cx)));
        let expected = if vertical { 3 } else { 4 };
        ui.wait("the group", |ui| {
            ui.window
                .read_with(&ui.cx, |w, _| w.tabs.all().count() == expected)
        });
    }
    assert_eq!(ui.window.read_with(&ui.cx, |w, _| w.tabs.group_count()), 3);
    // The innermost split turns, from one above the other to side by side.
    ui.cx
        .update(|_, cx| window.update(cx, |this, cx| this.change_split_orientation(cx)));
    let inner_vertical = ui.window.read_with(&ui.cx, |w, _| match w.tabs.layout() {
        Layout::Split { second, .. } => {
            matches!(**second, Layout::Split { vertical: true, .. })
        }
        Layout::Group(_) => false,
    });
    assert!(inner_vertical);
    // `Unsplit All`: one group, every file once, the first group's tabs first.
    let shown = ui.window.read_with(&ui.cx, |w, cx| {
        w.active_editor().map(|editor| editor.read(cx).file_name())
    });
    ui.cx
        .update(|w, cx| window.update(cx, |this, cx| this.unsplit_all(w, cx)));
    assert_eq!(ui.window.read_with(&ui.cx, |w, _| w.tabs.group_count()), 1);
    assert_eq!(tab_names(&ui), ["a.php", "b.php"].map(str::to_owned));
    let now = ui.window.read_with(&ui.cx, |w, cx| {
        w.active_editor().map(|editor| editor.read(cx).file_name())
    });
    assert_eq!(now, shown);
    // With one group there is no split to turn.
    ui.cx
        .update(|_, cx| window.update(cx, |this, cx| this.change_split_orientation(cx)));
    assert_eq!(ui.window.read_with(&ui.cx, |w, _| w.tabs.group_count()), 1);
}

#[gpui_kit::test]
fn the_search_field_of_the_settings_dialog_is_one_line_high(cx: &mut TestAppContext) {
    let mut ui = Ui::start(
        cx,
        "settings search",
        "<?php
",
        Settings::default(),
        true,
    );
    open_settings(&mut ui);
    // A frame is drawn on a resize.
    ui.cx
        .simulate_resize(size(px(1000.0), px(crate::metrics::WINDOW_MIN_SIZE.1)));
    ui.cx.run_until_parked();
    let field = ui.cx.debug_bounds("settings-field-Search").unwrap();
    assert!(
        field.size.height < px(40.0),
        "the field is {:?} high",
        field.size.height
    );
}

/// Applies the answer of a formatting request that was made for `text`.
fn apply_formatting(ui: &mut Ui, text: &str, new_text: &str) {
    let window = ui.window.clone();
    let text = text.to_owned();
    let edits = vec![phpr_lsp::TextEdit {
        range: phpr_lsp::TextRange {
            line: 0,
            character: 0,
            end_line: u32::try_from(text.matches('\n').count()).unwrap_or(0),
            end_character: 0,
        },
        new_text: new_text.to_owned(),
    }];
    ui.cx.update(|_, cx| {
        window.update(cx, |w, cx| {
            let editor = w.active_editor().cloned().unwrap();
            w.apply_formatting(&editor, &text, &edits, cx);
        });
    });
    ui.cx.run_until_parked();
}

#[gpui_kit::test]
fn reformatting_changes_the_text_in_one_undo_step_and_keeps_the_caret(cx: &mut TestAppContext) {
    let before = "<?php\nclass  Foo{\n}\n";
    let mut ui = Ui::open(cx, "reformat", before);
    // The caret stands at the end of the file, behind the lines that change.
    ui.keys("ctrl-end");
    assert_eq!(ui.selections(), vec![(20, 20)]);
    let formatted = "<?php

class Foo
{
}
";
    apply_formatting(&mut ui, before, formatted);
    assert_eq!(ui.text(), formatted);
    assert_eq!(ui.selections(), vec![(21, 21)]);
    assert_eq!(
        ui.window
            .read_with(&ui.cx, |w, _| w.message.as_ref().map(|(_, t)| t.clone())),
        Some("Code reformatted".to_owned())
    );
    ui.keys("ctrl-z");
    assert_eq!(ui.text(), before);
}

#[gpui_kit::test]
fn an_answer_for_an_older_text_is_not_applied(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "reformat-stale", "<?php\n$a = 1;\n");
    apply_formatting(&mut ui, "<?php\n$a = 2;\n", "<?php\n\n$a = 2;\n");
    assert_eq!(ui.text(), "<?php\n$a = 1;\n");
    assert!(ui.window.read_with(&ui.cx, |w, _| {
        w.message
            .as_ref()
            .is_some_and(|(_, t)| t.contains("changed meanwhile"))
    }));
}

#[gpui_kit::test]
fn reformatting_text_that_is_in_order_says_so(cx: &mut TestAppContext) {
    let text = "<?php\n$a = 1;\n";
    let mut ui = Ui::open(cx, "reformat-nothing", text);
    apply_formatting(&mut ui, text, text);
    assert_eq!(ui.text(), text);
    assert_eq!(
        ui.window
            .read_with(&ui.cx, |w, _| w.message.as_ref().map(|(_, t)| t.clone())),
        Some("No lines changed".to_owned())
    );
}

fn doc_popups(ui: &Ui) -> (bool, bool) {
    ui.window.read_with(&ui.cx, |w, _| {
        (w.quick_doc.is_some(), w.param_hint.is_some())
    })
}

fn show_documentation(ui: &mut Ui) {
    let window = ui.window.clone();
    ui.cx.update(|_, cx| {
        window.update(cx, |w, cx| {
            w.show_documentation_for_test(
                "Greets a person.\n\n**$name** The name\n\n```php\n<?php\nclass Greeter {\n}\n```",
                point(px(100.0), px(100.0)),
                cx,
            );
        });
    });
    ui.cx.run_until_parked();
}

#[gpui_kit::test]
fn the_documentation_popup_closes_with_escape_and_when_typing(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "quick-doc", "<?php\n$a = 1;\n");
    show_documentation(&mut ui);
    assert_eq!(doc_popups(&ui), (true, false));
    assert!(
        ui.window
            .read_with(&ui.cx, |w, _| w.quick_doc_overlay().is_some())
    );
    // Escape closes the popup and leaves the editor alone.
    ui.keys("escape");
    assert_eq!(doc_popups(&ui), (false, false));
    assert_eq!(ui.text(), "<?php\n$a = 1;\n");
    // Typing closes it too.
    show_documentation(&mut ui);
    ui.type_text("x");
    assert_eq!(doc_popups(&ui), (false, false));
}

#[gpui_kit::test]
fn quick_documentation_on_a_declaration_without_a_docblock_shows_the_declaration(
    cx: &mut TestAppContext,
) {
    let text = "<?php
class Plain {
    public function run(int $a): bool { return true; }
}
";
    let mut ui = Ui::open(cx, "quick-doc-declaration", text);
    let window = ui.window.clone();
    ui.cx.update(|_, cx| {
        window.update(cx, |w, cx| {
            w.show_declaration_for_test(2, 22, point(px(100.0), px(100.0)), cx);
        });
    });
    ui.wait("the declaration", |ui| doc_popups(ui).0);
    let shown = ui.window.read_with(&ui.cx, |w, _| w.quick_doc_text());
    assert!(
        shown.contains("public function run(int $a): bool;"),
        "{shown}"
    );
    assert!(shown.contains("class Plain"), "{shown}");
    assert!(shown.contains("test.php:3"), "{shown}");
}

#[gpui_kit::test]
fn quick_documentation_where_nothing_is_known_says_so(cx: &mut TestAppContext) {
    let mut ui = Ui::open(
        cx,
        "quick-doc-nothing",
        "<?php
$a = 1;
",
    );
    let window = ui.window.clone();
    ui.cx.update(|_, cx| {
        window.update(cx, |w, cx| {
            w.show_declaration_for_test(1, 1, point(px(100.0), px(100.0)), cx);
        });
    });
    ui.wait("the message", |ui| {
        ui.window.read_with(&ui.cx, |w, _| {
            w.message
                .as_ref()
                .is_some_and(|(_, text)| text == "No documentation found")
        })
    });
    assert_eq!(doc_popups(&ui), (false, false));
}

#[gpui_kit::test]
fn the_parameter_hint_shows_the_signature_and_closes_with_escape(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "param-hint", "<?php\n$a = 1;\n");
    let help = phpr_lsp::SignatureHelp {
        signatures: vec![phpr_lsp::Signature {
            label: "(int $a, int $b)".to_owned(),
            parameters: vec![
                phpr_lsp::Parameter {
                    label: 1..7,
                    documentation: String::new(),
                },
                phpr_lsp::Parameter {
                    label: 9..15,
                    documentation: String::new(),
                },
            ],
            documentation: String::new(),
        }],
        active_signature: 0,
        active_parameter: Some(1),
    };
    let window = ui.window.clone();
    ui.cx.update(|_, cx| {
        window.update(cx, |w, cx| {
            w.show_hint_for_test(help, point(px(100.0), px(100.0)), cx);
        });
    });
    ui.cx.run_until_parked();
    assert_eq!(doc_popups(&ui), (false, true));
    assert!(
        ui.window
            .read_with(&ui.cx, |w, _| w.param_hint_overlay().is_some())
    );
    ui.keys("escape");
    assert_eq!(doc_popups(&ui), (false, false));
}

#[gpui_kit::test]
fn tools_composer_runs_the_phar_of_the_project_with_its_php_and_shows_the_output(
    cx: &mut TestAppContext,
) {
    let (settings, _) = run_stand_in("composer-run", false);
    let mut ui = Ui::start(
        cx,
        "composer-run",
        "<?php
",
        settings,
        true,
    );
    std::fs::write(ui.dir.join("composer.phar"), "").unwrap();
    perform(&mut ui, "ComposerInstallAction");
    wait_run(&mut ui, "the end of the run", |ui| {
        run_texts(ui)
            .iter()
            .any(|line| line.starts_with("Process finished with exit code 2"))
    });
    let texts = run_texts(&ui);
    assert!(
        texts
            .iter()
            .any(|line| line.starts_with("args:composer.phar install --no-interaction --no-ansi")),
        "{texts:?}"
    );
    assert!(
        ui.window
            .read_with(&ui.cx, |w, _| w.tool_windows.is_visible("Run"))
    );
}

#[gpui_kit::test]
fn the_bar_above_composer_json_offers_install_and_update_until_dismissed(cx: &mut TestAppContext) {
    let (settings, _) = run_stand_in("composer-bar", false);
    let mut ui = Ui::start(
        cx,
        "composer-bar",
        "<?php
",
        settings,
        true,
    );
    let json = ui.dir.join("composer.json");
    std::fs::write(&json, r#"{"require":{"a/b":"^1"}}"#).unwrap();
    let (window, file) = (ui.window.clone(), json.clone());
    ui.cx.update(|w, cx| {
        window.update(cx, |this, cx| this.open_file(&file, w, cx));
    });
    let shown = |ui: &Ui| {
        ui.window
            .read_with(&ui.cx, |w, _| w.composer_bar_is_shown_for(&json))
    };
    wait_run(&mut ui, "the bar", |ui| shown(ui));
    let window = ui.window.clone();
    ui.cx.update(|_, cx| {
        window.update(cx, |w, cx| w.dismiss_composer_bar(cx));
    });
    assert!(!shown(&ui));
}

#[gpui_kit::test]
fn the_quality_tool_pages_keep_their_settings_per_project_and_say_what_is_missing(
    cx: &mut TestAppContext,
) {
    use super::settings_dialog::{QualityControl, QualityTool};

    let mut ui = Ui::start(
        cx,
        "settings quality",
        "one
",
        Settings::default(),
        true,
    );
    let window = ui.window.clone();
    let key = phpr_project::project_key(&ui.dir);
    let stored = |ui: &Ui| {
        ui.window
            .read_with(&ui.cx, |w, _| w.session.quality_tools(&key))
    };
    // Nothing changed: nothing is stored, and without `vendor/bin` the page says so.
    open_settings(&mut ui);
    ui.cx.update(|_, cx| {
        window.update(cx, |w, _| {
            let dialog = w.settings_dialog.as_mut().unwrap();
            dialog.show_quality_page(QualityTool::PhpStan);
            let form = dialog.quality_form().unwrap();
            assert_eq!(
                form.problem_for_test(QualityTool::PhpStan).as_deref(),
                Some("PHPStan path is empty for selected configuration")
            );
        });
    });
    ui.keys("enter");
    assert_eq!(stored(&ui), phpr_settings::QualityTools::default());

    // Typed values, a check box with the keyboard and a drop-down are saved with `OK`.
    open_settings(&mut ui);
    ui.cx.update(|_, cx| {
        window.update(cx, |w, _| {
            let dialog = w.settings_dialog.as_mut().unwrap();
            dialog.show_quality_page(QualityTool::PhpStan);
            let form = dialog.quality_form().unwrap();
            form.type_into(QualityTool::PhpStan, QualityControl::Level, "99");
            form.type_into(QualityTool::PhpStan, QualityControl::MemoryLimit, "1G");
            form.toggle_for_test(QualityTool::PhpStan, QualityControl::Inspection);
            form.toggle_for_test(QualityTool::PhpCs, QualityControl::ShowWarning);
            form.type_into(QualityTool::PhpCs, QualityControl::Standard, "PSR12");
            form.focus_for_test(QualityTool::PhpStan, QualityControl::Path);
        });
    });
    // The keyboard: `Tab` moves from `Path` to `Full project run`, `Space` checks it.
    ui.keys("tab");
    ui.keys("space");
    ui.keys("enter");
    let tools = stored(&ui);
    assert!(tools.phpstan.inspection);
    assert!(tools.phpstan.full_project_run);
    assert_eq!(tools.phpstan.level, 10, "the level is at most 10");
    assert_eq!(tools.phpstan.memory_limit, "1G");
    assert_eq!(tools.phpcs.show_warning_as, None);
    assert_eq!(tools.phpcs.standard, "PSR12");

    // With the program in `vendor/bin` the error line is gone.
    let bin = ui.dir.join("vendor").join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::write(bin.join("phpstan"), "").unwrap();
    open_settings(&mut ui);
    ui.cx.update(|_, cx| {
        window.update(cx, |w, _| {
            let dialog = w.settings_dialog.as_mut().unwrap();
            let form = dialog.quality_form().unwrap();
            assert_eq!(form.problem_for_test(QualityTool::PhpStan), None);
            assert!(form.problem_for_test(QualityTool::PhpCs).is_some());
        });
    });
}

/// A project folder for the quality tools: a stand-in `php` that prints `json` and ends with
/// `code`, and `vendor/bin/phpstan` as a file, unless `installed` is false.
fn quality_project(name: &str, json: &str, code: i32, installed: bool) -> (Settings, PathBuf) {
    // The folder `Ui::start` will use for `name`.
    let dir = std::env::temp_dir().join(format!("phpr-ui-{}-{name}", std::process::id()));
    std::fs::create_dir_all(dir.join("vendor").join("bin")).unwrap();
    if installed {
        std::fs::write(dir.join("vendor").join("bin").join("phpstan"), "").unwrap();
    }
    let (file, text) = if cfg!(windows) {
        (
            "php.cmd",
            format!("@echo off\r\necho {json}\r\nexit /b {code}\r\n"),
        )
    } else {
        (
            "php",
            format!("#!/bin/sh\ncat <<'EOF'\n{json}\nEOF\nexit {code}\n"),
        )
    };
    let program = dir.join(file);
    std::fs::write(&program, text).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let mut settings = Settings::default();
    settings.php.path = Some(program.display().to_string());
    let mut tools = phpr_settings::QualityTools::default();
    tools.phpstan.inspection = true;
    tools.phpstan.run.idle_threshold_ms = 0;
    tools.phpstan.run.minimum_interval_ms = 0;
    settings
        .quality_tools
        .insert(phpr_project::project_key(&dir), tools);
    (settings, dir)
}

fn editor_problems(ui: &Ui) -> Vec<(usize, String)> {
    ui.window.read_with(&ui.cx, |w, cx| {
        w.active_editor()
            .map(|editor| {
                editor
                    .read(cx)
                    .problem_items()
                    .into_iter()
                    .map(|item| (item.line, item.message))
                    .collect()
            })
            .unwrap_or_default()
    })
}

#[gpui_kit::test]
fn phpstan_findings_are_problems_of_the_editor_at_their_line(cx: &mut TestAppContext) {
    let json = r#"{"totals":{"errors":0,"file_errors":1},"files":{"test.php":{"errors":1,"messages":[{"message":"Undefined variable: $x","line":2,"identifier":"variable.undefined"}]}},"errors":[]}"#;
    let (settings, _) = quality_project("quality-stan", json, 1, true);
    let mut ui = Ui::start(cx, "quality-stan", "<?php\necho $x;\n", settings, true);
    open_test_file(&mut ui);
    wait_run(&mut ui, "the findings of PHPStan", |ui| {
        !editor_problems(ui).is_empty()
    });
    let problems = editor_problems(&ui);
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert_eq!(problems[0].0, 2);
    assert_eq!(
        problems[0].1,
        "PHPStan: Undefined variable: $x (variable.undefined)"
    );
}

#[gpui_kit::test]
fn a_missing_phpstan_is_said_and_gives_no_problems(cx: &mut TestAppContext) {
    let (settings, _) = quality_project("quality-missing", "{}", 0, false);
    let mut ui = Ui::start(cx, "quality-missing", "<?php\necho 1;\n", settings, true);
    open_test_file(&mut ui);
    wait_run(&mut ui, "the message", |ui| {
        ui.window.read_with(&ui.cx, |w, _| {
            w.message
                .as_ref()
                .is_some_and(|(_, text)| text.contains("PHPStan is not installed"))
        })
    });
    assert!(editor_problems(&ui).is_empty());
}

#[gpui_kit::test]
fn a_tool_that_fails_is_said_and_keeps_the_problems_of_the_server(cx: &mut TestAppContext) {
    let (settings, _) = quality_project(
        "quality-broken",
        "Invalid configuration: phpstan.neon is not valid",
        255,
        true,
    );
    let mut ui = Ui::start(cx, "quality-broken", "<?php\necho 1;\n", settings, true);
    open_test_file(&mut ui);
    set_problems(
        &mut ui,
        &[problem(0, phpr_lsp::Severity::Warning, "from the server")],
    );
    wait_run(&mut ui, "the message", |ui| {
        ui.window.read_with(&ui.cx, |w, _| {
            w.message
                .as_ref()
                .is_some_and(|(_, text)| text.contains("Invalid configuration"))
        })
    });
    assert_eq!(editor_problems(&ui).len(), 1, "the server's problem stays");
}

#[gpui_kit::test]
fn the_project_errors_tab_lists_what_phpstan_finds_in_the_project(cx: &mut TestAppContext) {
    let json = r#"{"totals":{"errors":0,"file_errors":1},"files":{"src/B.php":{"errors":1,"messages":[{"message":"Class X not found","line":7,"identifier":"class.notFound"}]}},"errors":[]}"#;
    let (settings, dir) = quality_project("quality-project", json, 1, true);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    let mut ui = Ui::start(cx, "quality-project", "<?php\n", settings, true);
    let window = ui.window.clone();
    ui.cx.update(|_, cx| {
        window.update(cx, |w, cx| {
            w.problems_view.update(cx, |view, cx| {
                view.choose_tab(crate::problems_view::ProblemsTab::Project, cx)
            });
            w.refresh_project_problems(cx);
        });
    });
    wait_run(&mut ui, "the project problems", |ui| {
        ui.window.read_with(&ui.cx, |w, cx| {
            w.problems_view
                .read(cx)
                .texts()
                .iter()
                .any(|text| text.contains("Class X not found"))
        })
    });
}

/// A project like `quality_project`, with PHP CS Fixer switched on and PHPStan off.
fn fixer_project(name: &str, json: &str, code: i32) -> Settings {
    let (mut settings, dir) = quality_project(name, json, code, true);
    std::fs::write(dir.join("vendor").join("bin").join("php-cs-fixer"), "").unwrap();
    let tools = settings
        .quality_tools
        .get_mut(&phpr_project::project_key(&dir))
        .unwrap();
    tools.phpstan.inspection = false;
    tools.php_cs_fixer.inspection = true;
    tools.php_cs_fixer.run.idle_threshold_ms = 0;
    tools.php_cs_fixer.run.minimum_interval_ms = 0;
    settings
}

#[gpui_kit::test]
fn php_cs_fixer_findings_are_weak_warnings_at_the_changed_line(cx: &mut TestAppContext) {
    let json = r#"{"files":[{"name":"test.php","appliedFixers":["braces"],"diff":"@@ -2,1 +2,1 @@\n-a\n+b\n"}]}"#;
    let settings = fixer_project("quality-fixer", json, 8);
    let mut ui = Ui::start(cx, "quality-fixer", "<?php\necho 1;\n", settings, true);
    open_test_file(&mut ui);
    wait_run(&mut ui, "the findings of PHP CS Fixer", |ui| {
        !editor_problems(ui).is_empty()
    });
    let problems = editor_problems(&ui);
    assert_eq!(
        problems,
        [(2, "PHP CS Fixer: Should be fixed: braces".to_owned())]
    );
    assert_eq!(
        ui.window.read_with(&ui.cx, |w, cx| w
            .active_editor()
            .map(|editor| editor.read(cx).problem_counts())),
        Some((0, 0)),
        "a weak warning is neither an error nor a warning"
    );
}

#[gpui_kit::test]
fn the_action_fixes_the_whole_file_and_says_so(cx: &mut TestAppContext) {
    let settings = fixer_project("quality-fix-file", "Fixed 1 of 1 files", 0);
    let mut ui = Ui::start(cx, "quality-fix-file", "<?php\necho 1;\n", settings, true);
    open_test_file(&mut ui);
    perform(&mut ui, "PhprCsFixerFixFile");
    wait_run(&mut ui, "the message", |ui| {
        ui.window.read_with(&ui.cx, |w, _| {
            w.message
                .as_ref()
                .is_some_and(|(_, text)| text.contains("the file is fixed"))
        })
    });
}

#[gpui_kit::test]
fn the_action_says_why_it_cannot_fix(cx: &mut TestAppContext) {
    let settings = fixer_project("quality-fix-bad", "The ruleset is invalid", 16);
    let mut ui = Ui::start(cx, "quality-fix-bad", "<?php\necho 1;\n", settings, true);
    open_test_file(&mut ui);
    perform(&mut ui, "PhprCsFixerFixFile");
    wait_run(&mut ui, "the message", |ui| {
        ui.window.read_with(&ui.cx, |w, _| {
            w.message
                .as_ref()
                .is_some_and(|(_, text)| text.contains("The ruleset is invalid"))
        })
    });
}

#[gpui_kit::test]
fn the_php_cs_fixer_page_keeps_its_ruleset_and_risky_rules(cx: &mut TestAppContext) {
    use super::settings_dialog::{QualityControl, QualityTool};

    let mut ui = Ui::start(cx, "settings fixer", "one\n", Settings::default(), true);
    let window = ui.window.clone();
    let key = phpr_project::project_key(&ui.dir);
    open_settings(&mut ui);
    ui.cx.update(|_, cx| {
        window.update(cx, |w, _| {
            let dialog = w.settings_dialog.as_mut().unwrap();
            dialog.show_quality_page(QualityTool::PhpCsFixer);
            let form = dialog.quality_form().unwrap();
            assert_eq!(
                form.problem_for_test(QualityTool::PhpCsFixer).as_deref(),
                Some("PHP CS Fixer path is empty for selected configuration")
            );
            form.type_into(QualityTool::PhpCsFixer, QualityControl::Ruleset, "@Symfony");
            form.toggle_for_test(QualityTool::PhpCsFixer, QualityControl::AllowRisky);
            form.toggle_for_test(QualityTool::PhpCsFixer, QualityControl::Inspection);
        });
    });
    ui.keys("enter");
    let tools = ui
        .window
        .read_with(&ui.cx, |w, _| w.session.quality_tools(&key));
    assert_eq!(tools.php_cs_fixer.ruleset, "@Symfony");
    assert!(tools.php_cs_fixer.allow_risky && tools.php_cs_fixer.inspection);
}

/// What a Composer run printed: the `args:` line of the stand-in `php`.
fn composer_args(ui: &Ui) -> Option<String> {
    run_texts(ui)
        .into_iter()
        .find_map(|line| line.strip_prefix("args:").map(|args| args.replace('"', "")))
}

#[gpui_kit::test]
fn the_composer_page_keeps_its_settings_per_project_and_they_change_what_runs(
    cx: &mut TestAppContext,
) {
    use super::settings_dialog::{ComposerControl, ComposerForm};

    let (settings, _) = run_stand_in("composer-settings", false);
    let mut ui = Ui::start(cx, "composer-settings", "<?php\n", settings, true);
    let window = ui.window.clone();
    let key = phpr_project::project_key(&ui.dir);
    let stored = |ui: &Ui| {
        ui.window
            .read_with(&ui.cx, |w, _| w.session.composer_settings(&key))
    };
    // Nothing changed: nothing is stored.
    open_settings(&mut ui);
    ui.cx.update(|_, cx| {
        window.update(cx, |w, _| {
            w.settings_dialog.as_mut().unwrap().show_composer_page();
        });
    });
    ui.keys("enter");
    assert_eq!(stored(&ui), phpr_settings::ComposerSettings::default());

    // The options and the phar are saved with `OK`; the keyboard moves with `Tab` and `Space`.
    open_settings(&mut ui);
    ui.cx.update(|_, cx| {
        window.update(cx, |w, _| {
            let dialog = w.settings_dialog.as_mut().unwrap();
            dialog.show_composer_page();
            let form: &mut ComposerForm = dialog.composer_form().unwrap();
            form.toggle_for_test(ComposerControl::IgnorePlatformReqs);
            form.toggle_for_test(ComposerControl::NotifyVendor);
            form.step_for_test();
            form.type_into(ComposerControl::Phar, "tools/c.phar");
            form.type_into(ComposerControl::Executable, "  my-composer ");
            // Back at the first control, so that `Tab` and `Space` work from there.
            form.type_into(ComposerControl::ComposerJson, "");
        });
    });
    ui.keys("enter");
    let saved = stored(&ui);
    assert!(saved.ignore_platform_reqs && !saved.notify_vendor);
    assert_eq!(saved.execution, phpr_settings::ComposerExecution::Phar);
    assert_eq!(saved.phar, "tools/c.phar");
    assert_eq!(saved.executable, "my-composer");

    // The phar of the settings runs with the PHP of the project, with the flag.
    perform(&mut ui, "ComposerInstallAction");
    wait_run(&mut ui, "the end of the run", |ui| {
        run_texts(ui)
            .iter()
            .any(|line| line.starts_with("Process finished with exit code 2"))
    });
    assert_eq!(
        composer_args(&ui).as_deref(),
        Some("tools/c.phar install --ignore-platform-reqs --no-interaction --no-ansi")
    );
}

#[gpui_kit::test]
fn the_browse_buttons_of_the_composer_settings_fill_their_fields(cx: &mut TestAppContext) {
    use super::settings_dialog::ComposerControl;

    let (settings, _) = run_stand_in("composer-browse", false);
    let mut ui = Ui::start(
        cx,
        "composer-browse",
        "<?php
",
        settings,
        true,
    );
    let window = ui.window.clone();
    open_settings(&mut ui);
    ui.cx.update(|_, cx| {
        window.update(cx, |w, _| {
            w.settings_dialog.as_mut().unwrap().show_composer_page();
        });
    });
    // The file the chooser returned goes into the field of that path.
    let chosen = ui.dir.join("tools").join("composer.phar");
    ui.cx.update(|_, cx| {
        window.update(cx, |this, cx| {
            this.set_composer_path(ComposerControl::Phar, &chosen, cx);
            this.set_composer_path(
                ComposerControl::ComposerJson,
                &ui_dir_join(&chosen, "composer.json"),
                cx,
            );
        });
    });
    ui.cx.update(|_, cx| {
        window.update(cx, |w, _| {
            let form = w.settings_dialog.as_mut().unwrap().composer_form().unwrap();
            assert_eq!(
                form.text_of(ComposerControl::Phar),
                chosen.to_string_lossy()
            );
            assert!(
                form.text_of(ComposerControl::ComposerJson)
                    .ends_with("composer.json")
            );
            // Only the path that is used by `Execution` can be browsed.
            assert!(form.browse_enabled(ComposerControl::Executable));
            assert!(!form.browse_enabled(ComposerControl::Phar));
            assert!(form.browse_enabled(ComposerControl::ComposerJson));
        });
    });
}

fn ui_dir_join(file: &std::path::Path, name: &str) -> PathBuf {
    file.with_file_name(name)
}

#[gpui_kit::test]
fn the_composer_settings_turn_the_bar_down(cx: &mut TestAppContext) {
    let (settings, _) = run_stand_in("composer-bar-settings", false);
    let mut ui = Ui::start(cx, "composer-bar-settings", "<?php\n", settings, true);
    let json = ui.dir.join("composer.json");
    std::fs::write(&json, r#"{"require":{"a/b":"^1"}}"#).unwrap();
    let key = phpr_project::project_key(&ui.dir);
    // Without a vendor folder the bar is there; `Notify about missing 'vendor' directory` off
    // takes it away, and so does `Show composer.json top panel`.
    let composer = phpr_settings::ComposerSettings {
        notify_vendor: false,
        ..phpr_settings::ComposerSettings::default()
    };
    let (window, file) = (ui.window.clone(), json.clone());
    let project_key = key.clone();
    ui.cx.update(|w, cx| {
        window.update(cx, |this, cx| {
            this.session
                .set_composer_settings(project_key, composer.clone());
            this.open_file(&file, w, cx);
        });
    });
    // Three polls: the bar would be shown by now.
    for _ in 0..3 {
        ui.cx.executor().advance_clock(Duration::from_secs(3));
        ui.cx.run_until_parked();
    }
    assert!(
        !ui.window
            .read_with(&ui.cx, |w, _| w.composer_bar_is_shown_for(&json)),
        "no bar without the notification"
    );
    let set = |ui: &mut Ui, composer: phpr_settings::ComposerSettings| {
        let (window, key) = (ui.window.clone(), key.clone());
        ui.cx.update(|_, cx| {
            window.update(cx, |this, _| {
                this.session.set_composer_settings(key, composer)
            });
        });
    };
    // The top panel off: no bar, whatever the packages are.
    set(
        &mut ui,
        phpr_settings::ComposerSettings {
            top_panel: false,
            ..phpr_settings::ComposerSettings::default()
        },
    );
    for _ in 0..3 {
        ui.cx.executor().advance_clock(Duration::from_secs(3));
        ui.cx.run_until_parked();
    }
    assert!(
        !ui.window
            .read_with(&ui.cx, |w, _| w.composer_bar_is_shown_for(&json)),
        "no bar without the top panel"
    );
    // The defaults bring it back.
    set(&mut ui, phpr_settings::ComposerSettings::default());
    wait_run(&mut ui, "the bar", |ui| {
        ui.window
            .read_with(&ui.cx, |w, _| w.composer_bar_is_shown_for(&json))
    });
}

#[gpui_kit::test]
fn init_composer_asks_for_the_name_and_runs_composer_init(cx: &mut TestAppContext) {
    let (settings, _) = run_stand_in("composer-init", false);
    let mut ui = Ui::start(cx, "composer-init", "<?php\n", settings, true);
    std::fs::write(ui.dir.join("composer.phar"), "").unwrap();
    perform(
        &mut ui,
        "com.jetbrains.php.composer.ComposerInitSupportAction",
    );
    let window = ui.window.clone();
    // The name starts as `vendor/<folder>`; a wrong one stays in the dialog.
    let suggested = ui.window.read_with(&ui.cx, |w, _| {
        w.composer_dialog.as_ref().map(|dialog| dialog.text())
    });
    assert!(suggested.is_some_and(|text| text.starts_with("vendor/")));
    ui.cx.update(|_, cx| {
        window.update(cx, |w, _| {
            w.composer_dialog.as_mut().unwrap().type_text("Not A Name");
        });
    });
    ui.keys("enter");
    ui.window.read_with(&ui.cx, |w, _| {
        let dialog = w.composer_dialog.as_ref().unwrap();
        assert!(
            dialog
                .problem()
                .is_some_and(|text| text.contains("vendor/package"))
        );
    });
    ui.cx.update(|_, cx| {
        window.update(cx, |w, _| {
            w.composer_dialog.as_mut().unwrap().type_text("acme/shop");
        });
    });
    ui.keys("enter");
    assert!(
        ui.window
            .read_with(&ui.cx, |w, _| w.composer_dialog.is_none())
    );
    wait_run(&mut ui, "the end of the run", |ui| {
        run_texts(ui)
            .iter()
            .any(|line| line.starts_with("Process finished"))
    });
    assert_eq!(
        composer_args(&ui).as_deref(),
        Some("composer.phar init --name=acme/shop --no-interaction --no-ansi")
    );

    // A project that has a composer.json has nothing to init.
    std::fs::write(ui.dir.join("composer.json"), r#"{"require":{"a/b":"^1"}}"#).unwrap();
    perform(
        &mut ui,
        "com.jetbrains.php.composer.ComposerInitSupportAction",
    );
    ui.window.read_with(&ui.cx, |w, _| {
        let dialog = w.composer_dialog.as_ref().unwrap();
        assert!(
            dialog
                .problem()
                .is_some_and(|text| text.contains("already"))
        );
    });
}

#[gpui_kit::test]
fn manage_dependencies_requires_and_removes_packages(cx: &mut TestAppContext) {
    let (settings, _) = run_stand_in("composer-manage", false);
    let mut ui = Ui::start(cx, "composer-manage", "<?php\n", settings, true);
    std::fs::write(ui.dir.join("composer.phar"), "").unwrap();
    // Without a composer.json the dialog says what to do.
    perform(&mut ui, "ComposerAddDependencyAction");
    ui.window.read_with(&ui.cx, |w, _| {
        let dialog = w.composer_dialog.as_ref().unwrap();
        assert!(
            dialog
                .problem()
                .is_some_and(|text| text.contains("Init Composer"))
        );
    });
    ui.keys("escape");
    assert!(
        ui.window
            .read_with(&ui.cx, |w, _| w.composer_dialog.is_none())
    );

    std::fs::write(
        ui.dir.join("composer.json"),
        r#"{"require":{"a/b":"^1"},"require-dev":{"c/d":"^2"}}"#,
    )
    .unwrap();
    perform(&mut ui, "ComposerAddDependencyAction");
    let window = ui.window.clone();
    ui.window.read_with(&ui.cx, |w, _| {
        let dialog = w.composer_dialog.as_ref().unwrap();
        let shown = dialog.requirements().join("|");
        assert!(shown.contains("a/b") && shown.contains("c/d"), "{shown}");
    });
    // An empty answer stays; packages with a constraint and `Dev dependency` are required.
    ui.keys("enter");
    assert!(
        ui.window
            .read_with(&ui.cx, |w, _| w.composer_dialog.is_some())
    );
    ui.cx.update(|_, cx| {
        window.update(cx, |w, _| {
            let dialog = w.composer_dialog.as_mut().unwrap();
            dialog.type_text("e/f:^3 g/h");
            dialog.set_options(true, false);
        });
    });
    ui.keys("enter");
    wait_run(&mut ui, "the end of the run", |ui| {
        run_texts(ui)
            .iter()
            .any(|line| line.starts_with("Process finished"))
    });
    assert_eq!(
        composer_args(&ui).as_deref(),
        Some("composer.phar require --dev e/f:^3 g/h --no-interaction --no-ansi")
    );

    perform(&mut ui, "ComposerAddDependencyAction");
    ui.cx.update(|_, cx| {
        window.update(cx, |w, _| {
            let dialog = w.composer_dialog.as_mut().unwrap();
            dialog.type_text("a/b");
            dialog.set_options(false, true);
        });
    });
    ui.keys("enter");
    wait_run(&mut ui, "the second run", |ui| {
        composer_args(ui).is_some_and(|args| args.contains("remove"))
    });
    assert_eq!(
        composer_args(&ui).as_deref(),
        Some("composer.phar remove a/b --no-interaction --no-ansi")
    );
}

#[gpui_kit::test]
fn show_log_shows_the_run_window(cx: &mut TestAppContext) {
    let mut ui = Ui::start(cx, "composer-log", "<?php\n", Settings::default(), true);
    assert!(
        !ui.window
            .read_with(&ui.cx, |w, _| w.tool_windows.is_visible("Run"))
    );
    perform(&mut ui, "ComposerShowLogAction");
    assert!(
        ui.window
            .read_with(&ui.cx, |w, _| w.tool_windows.is_visible("Run"))
    );
}

fn action_with_edit(
    title: &str,
    kind: &str,
    preferred: bool,
    edit: Option<phpr_lsp::WorkspaceEdit>,
) -> phpr_lsp::Intention {
    phpr_lsp::Intention {
        title: title.to_owned(),
        kind: Some(kind.to_owned()),
        preferred,
        edit,
        unresolved: None,
    }
}

fn found_intentions(
    ui: &mut Ui,
    purpose: super::intentions::Purpose,
    actions: Vec<phpr_lsp::Intention>,
) {
    let (window, path) = (ui.window.clone(), ui.dir.join("test.php"));
    ui.cx.update(|handle, cx| {
        window.update(cx, |w, cx| {
            w.intentions_found(purpose, path, actions, handle, cx)
        });
    });
    ui.cx.run_until_parked();
}

#[gpui_kit::test]
fn alt_enter_lists_the_actions_and_a_chosen_one_is_applied_in_one_undo_step(
    cx: &mut TestAppContext,
) {
    use super::intentions::Purpose;

    let mut ui = Ui::open(cx, "intentions", "<?php\nclass Foo {}\nnew Foo();\n");
    let path = ui.dir.join("test.php");
    let fix = phpr_lsp::WorkspaceEdit {
        files: vec![phpr_lsp::FileEdits {
            path: path.clone(),
            edits: [(1, 6, 9), (2, 4, 7)]
                .into_iter()
                .flat_map(|(line, from, to)| rename_edit(&path, line, from, to, "Bar").edits)
                .collect(),
        }],
        unsupported: false,
    };
    found_intentions(
        &mut ui,
        Purpose::List,
        vec![
            action_with_edit("Inline variable", "refactor.inline", false, None),
            action_with_edit("Rename to Bar", "quickfix", true, Some(fix)),
        ],
    );
    // The quick fix comes before the refactoring.
    assert_eq!(
        popup_titles(&ui),
        Some(vec![
            "Rename to Bar".to_owned(),
            "Inline variable".to_owned()
        ])
    );
    // Typing narrows the list.
    ui.type_text("inl");
    assert_eq!(popup_titles(&ui), Some(vec!["Inline variable".to_owned()]));
    ui.keys("backspace backspace backspace");
    assert_eq!(popup_titles(&ui).map(|titles| titles.len()), Some(2));
    ui.keys("enter");
    ui.cx.run_until_parked();
    assert!(popup_titles(&ui).is_none());
    assert_eq!(ui.text(), "<?php\nclass Bar {}\nnew Bar();\n");
    let message = ui
        .window
        .read_with(&ui.cx, |w, _| w.message.as_ref().map(|(_, t)| t.clone()));
    assert_eq!(message.as_deref(), Some("Rename to Bar: changed test.php"));
    // One undo step.
    ui.keys("ctrl-z");
    assert_eq!(ui.text(), "<?php\nclass Foo {}\nnew Foo();\n");
}

#[gpui_kit::test]
fn the_extract_shortcuts_apply_the_matching_action_or_say_there_is_none(cx: &mut TestAppContext) {
    use super::intentions::Purpose;

    let mut ui = Ui::open(cx, "intentions-extract", "<?php\n$a = 1 + 2;\n");
    let path = ui.dir.join("test.php");
    let extract = phpr_lsp::WorkspaceEdit {
        files: vec![rename_edit(&path, 1, 5, 10, "f()")],
        unsupported: false,
    };
    let actions = vec![
        action_with_edit(
            "Convert $a to instance variable",
            "refactor.extract",
            false,
            None,
        ),
        action_with_edit("Extract function", "refactor.extract", false, Some(extract)),
    ];
    // The extract of a variable is not offered: a message, and nothing changes.
    found_intentions(&mut ui, Purpose::ExtractVariable, actions.clone());
    let message = ui
        .window
        .read_with(&ui.cx, |w, _| w.message.as_ref().map(|(_, t)| t.clone()));
    assert_eq!(
        message.as_deref(),
        Some("Cannot introduce a variable for this selection")
    );
    assert_eq!(ui.text(), "<?php\n$a = 1 + 2;\n");
    assert!(popup_titles(&ui).is_none());
    // The extract of a method applies at once, without a list.
    found_intentions(&mut ui, Purpose::ExtractMethod, actions);
    assert_eq!(ui.text(), "<?php\n$a = f();\n");
    assert!(popup_titles(&ui).is_none());
    ui.keys("ctrl-z");
    assert_eq!(ui.text(), "<?php\n$a = 1 + 2;\n");
}

#[gpui_kit::test]
fn alt_enter_without_a_server_and_without_actions_says_so(cx: &mut TestAppContext) {
    use super::intentions::Purpose;

    let mut ui = Ui::open(cx, "intentions-none", "<?php\n");
    found_intentions(&mut ui, Purpose::List, Vec::new());
    let message = ui
        .window
        .read_with(&ui.cx, |w, _| w.message.as_ref().map(|(_, t)| t.clone()));
    assert_eq!(
        message.as_deref(),
        Some("No context actions available at this location")
    );
    assert!(popup_titles(&ui).is_none());
    // The shortcut is bound and reaches the window: no server in the test, so it says that.
    ui.keys("alt-enter");
    ui.cx.run_until_parked();
    let message = ui
        .window
        .read_with(&ui.cx, |w, _| w.message.as_ref().map(|(_, t)| t.clone()));
    assert!(
        message.is_some_and(|text| text.contains("not available") || text.contains("No actions")),
        "the shortcut did nothing"
    );
}

#[gpui_kit::test]
fn the_browse_buttons_of_a_container_project_open_the_container_chooser(cx: &mut TestAppContext) {
    use super::settings_dialog::ComposerControl;

    let (settings, _) = run_stand_in("composer-container", false);
    let mut ui = Ui::start(cx, "composer-container", "<?php\n", settings, true);
    let key = phpr_project::project_key(&ui.dir);
    let target = phpr_project::DockerTarget {
        kind: phpr_project::DockerKind::Service,
        name: "php".to_owned(),
        workdir: "/app".to_owned(),
        ..Default::default()
    };
    let window = ui.window.clone();
    ui.window.update(&mut ui.cx, |w, _| {
        w.session.set_docker_target(key, Some(target));
    });
    open_settings(&mut ui);
    ui.cx.update(|_, cx| {
        window.update(cx, |w, cx| {
            let settings = w.settings_dialog.as_mut().unwrap();
            // `docker` is not there: the chooser says so in the dialog.
            settings.type_docker("/app", "phpr-no-such-docker");
            settings.show_composer_page();
            assert!(w.open_remote_dialog(ComposerControl::Executable, cx));
        });
    });
    ui.wait("the answer of Docker", |ui| {
        ui.window
            .read_with(&ui.cx, |w, _| w.remote_error().is_some())
    });
    let error = ui.window.read_with(&ui.cx, |w, _| w.remote_error());
    assert!(error.unwrap_or_default().contains("Docker was not found"));
    // The listing of a container: a file is chosen, the path goes into the field.
    ui.cx.update(|w, cx| {
        window.update(cx, |this, cx| {
            this.remote_fill_for_test("/usr/bin", vec![("php", false), ("local", true)]);
            let (folder, _, rows) = this.remote_state().unwrap();
            assert_eq!(folder, "/usr/bin");
            assert_eq!(rows, ["..", "php", "local"]);
            this.remote_choose_for_test(1, w, cx);
        });
    });
    ui.cx.update(|_, cx| {
        window.update(cx, |w, _| {
            assert!(!w.remote_dialog_open());
            let form = w.settings_dialog.as_mut().unwrap().composer_form().unwrap();
            assert_eq!(form.text_of(ComposerControl::Executable), "/usr/bin/php");
        });
    });
}

#[gpui_kit::test]
fn the_composer_json_of_a_container_project_is_chosen_on_this_system(cx: &mut TestAppContext) {
    use super::settings_dialog::ComposerControl;

    let (settings, _) = run_stand_in("composer-container-json", false);
    let mut ui = Ui::start(cx, "composer-container-json", "<?php\n", settings, true);
    let key = phpr_project::project_key(&ui.dir);
    let target = phpr_project::DockerTarget {
        kind: phpr_project::DockerKind::Container,
        name: "app".to_owned(),
        workdir: "/app".to_owned(),
        ..Default::default()
    };
    let window = ui.window.clone();
    ui.window.update(&mut ui.cx, |w, _| {
        w.session.set_docker_target(key, Some(target));
    });
    open_settings(&mut ui);
    ui.cx.update(|_, cx| {
        window.update(cx, |w, cx| {
            w.settings_dialog.as_mut().unwrap().show_composer_page();
            // The `composer.json` is read by PHPR: no chooser for the container.
            assert!(!w.open_remote_dialog(ComposerControl::ComposerJson, cx));
            assert!(!w.remote_dialog_open());
        });
    });
}
