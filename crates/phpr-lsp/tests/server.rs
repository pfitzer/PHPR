//! Integration tests of the supervised server against an in-process fake server that speaks
//! the protocol over pipes, plus an optional test against a real backend.

#![allow(clippy::unwrap_used, reason = "test code")]

use std::io::{BufRead, BufReader, Write, pipe};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use phpr_editor::TextChange;
use phpr_lsp::{
    LanguageServer, LspError, ServerCommand, ServerHandle, ServerProcess, Severity, SymbolKind,
};
use serde_json::{Value, json};

const WAIT: Duration = Duration::from_secs(10);

fn problem(message: &str, severity: u64) -> Value {
    json!({"range": {"start": {"line": 2, "character": 4}, "end": {"line": 2, "character": 9}},
           "severity": severity, "code": "unknown_class", "message": message})
}

fn read_message(reader: &mut impl BufRead) -> Option<Value> {
    let mut length = 0usize;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).ok()? == 0 {
            return None;
        }
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        if let Some(value) = line.strip_prefix("Content-Length: ") {
            length = value.parse().ok()?;
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).ok()?;
    serde_json::from_slice(&body).ok()
}

fn write_message(writer: &mut impl Write, message: &Value) {
    let body = serde_json::to_vec(message).unwrap();
    write!(writer, "Content-Length: {}\r\n\r\n", body.len()).unwrap();
    writer.write_all(&body).unwrap();
    writer.flush().unwrap();
}

/// What the fake servers received, across restarts.
#[derive(Default)]
struct Log {
    /// `(launch number, method, params)`.
    messages: Mutex<Vec<(usize, String, Value)>>,
}

impl Log {
    fn methods(&self, launch: usize) -> Vec<String> {
        self.messages
            .lock()
            .unwrap()
            .iter()
            .filter(|(l, ..)| *l == launch)
            .map(|(_, method, _)| method.clone())
            .collect()
    }

    fn find(&self, launch: usize, method: &str) -> Vec<Value> {
        self.messages
            .lock()
            .unwrap()
            .iter()
            .filter(|(l, m, _)| *l == launch && m == method)
            .map(|(.., params)| params.clone())
            .collect()
    }
}

/// A launcher whose servers answer `initialize` and `test/echo`. The server of launch number
/// `crash_on` (1-based) exits when it receives `test/crash`.
fn fake_launcher(log: Arc<Log>, sync_kind: u64) -> phpr_lsp::Launcher {
    let launches = Arc::new(AtomicUsize::new(0));
    Box::new(move || {
        let launch = launches.fetch_add(1, Ordering::SeqCst) + 1;
        let (client_in, mut server_out) = pipe().unwrap();
        let (server_in, client_out) = pipe().unwrap();
        let log = Arc::clone(&log);
        std::thread::spawn(move || {
            let mut input = BufReader::new(server_in);
            while let Some(message) = read_message(&mut input) {
                let method = message["method"].as_str().unwrap_or_default().to_owned();
                log.messages.lock().unwrap().push((
                    launch,
                    method.clone(),
                    message["params"].clone(),
                ));
                match method.as_str() {
                    "initialize" => write_message(
                        &mut server_out,
                        &json!({"jsonrpc": "2.0", "id": message["id"], "result": {
                        "capabilities": {
                            "textDocumentSync": {"openClose": true, "change": sync_kind},
                            "definitionProvider": true,
                            "renameProvider": {"prepareProvider": true},
                            "documentHighlightProvider": true,
                            "diagnosticProvider": {"workspaceDiagnostics": true},
                            "workspaceSymbolProvider": true,
                            "documentFormattingProvider": true,
                            "codeActionProvider": true,
                            "hoverProvider": true,
                            "signatureHelpProvider": {"triggerCharacters": ["("]},
                        }}}),
                    ),
                    "test/echo" => write_message(
                        &mut server_out,
                        &json!({"jsonrpc": "2.0", "id": message["id"],
                            "result": {"launch": launch, "echo": message["params"]}}),
                    ),
                    // Line 99 is a question that the server never answers (indexing).
                    "textDocument/definition" if message["params"]["position"]["line"] == 99 => {}
                    "textDocument/definition" => write_message(
                        &mut server_out,
                        &json!({"jsonrpc": "2.0", "id": message["id"], "result": [{
                            "uri": "file:///project/Target.php",
                            "range": {"start": message["params"]["position"],
                                      "end": message["params"]["position"]}}]}),
                    ),
                    "textDocument/diagnostic" => write_message(
                        &mut server_out,
                        &json!({"jsonrpc": "2.0", "id": message["id"], "result": {
                            "kind": "full", "items": [problem("Class X not found", 1)]}}),
                    ),
                    "workspace/diagnostic" => write_message(
                        &mut server_out,
                        &json!({"jsonrpc": "2.0", "id": message["id"], "result": {"items": [
                            {"uri": "file:///project/A.php", "kind": "full",
                             "items": [problem("a", 2)]},
                            {"uri": "file:///project/B.php", "kind": "full", "items": []}]}}),
                    ),
                    // The query `slow` is a question that is never answered.
                    "workspace/symbol" if message["params"]["query"] == "slow" => {}
                    "workspace/symbol" => write_message(
                        &mut server_out,
                        &json!({"jsonrpc": "2.0", "id": message["id"], "result": [{
                            "name": message["params"]["query"],
                            "kind": 5,
                            "containerName": "App",
                            "location": {"uri": "file:///project/Foo.php",
                                "range": {"start": {"line": 4, "character": 6},
                                          "end": {"line": 4, "character": 9}}}}]}),
                    ),
                    "textDocument/documentHighlight" => write_message(
                        &mut server_out,
                        &json!({"jsonrpc": "2.0", "id": message["id"], "result": [
                            {"range": {"start": message["params"]["position"],
                                       "end": message["params"]["position"]}, "kind": 1},
                            {"range": {"start": {"line": 9, "character": 2},
                                       "end": {"line": 9, "character": 5}}, "kind": 2}]}),
                    ),
                    "textDocument/prepareRename" if message["params"]["position"]["line"] == 0 => {
                        write_message(
                            &mut server_out,
                            &json!({"jsonrpc": "2.0", "id": message["id"], "result": null}),
                        );
                    }
                    "textDocument/prepareRename" => write_message(
                        &mut server_out,
                        &json!({"jsonrpc": "2.0", "id": message["id"], "result": {
                            "range": {"start": {"line": 1, "character": 6},
                                      "end": {"line": 1, "character": 9}},
                            "placeholder": "Foo"}}),
                    ),
                    "textDocument/rename" if message["params"]["newName"] == "1bad" => {
                        write_message(
                            &mut server_out,
                            &json!({"jsonrpc": "2.0", "id": message["id"],
                                "error": {"code": -32602, "message": "Invalid name"}}),
                        );
                    }
                    "textDocument/rename" => write_message(
                        &mut server_out,
                        &json!({"jsonrpc": "2.0", "id": message["id"], "result": {"changes": {
                            "file:///project/A.php": [{"newText": message["params"]["newName"],
                                "range": {"start": {"line": 1, "character": 6},
                                          "end": {"line": 1, "character": 9}}}],
                            "file:///project/B.php": [{"newText": message["params"]["newName"],
                                "range": {"start": {"line": 2, "character": 9},
                                          "end": {"line": 2, "character": 12}}}]}}}),
                    ),
                    "textDocument/formatting" => write_message(
                        &mut server_out,
                        &json!({"jsonrpc": "2.0", "id": message["id"], "result": [{
                            "newText": format!("tab={}", message["params"]["options"]["tabSize"]),
                            "range": {"start": {"line": 0, "character": 0},
                                      "end": {"line": 1, "character": 0}}}]}),
                    ),
                    "textDocument/codeAction" => write_message(
                        &mut server_out,
                        &json!({"jsonrpc": "2.0", "id": message["id"], "result": [
                            {"title": "Sort use statements", "kind": message["params"]["context"]["only"][0],
                             "edit": {"changes": {"file:///project/A.php": [{"newText": "",
                                "range": {"start": {"line": 2, "character": 0},
                                          "end": {"line": 3, "character": 0}}}]}}},
                            {"title": "A command", "command": {"title": "x", "command": "y"}},
                            {"title": "Needs resolve", "kind": "quickfix", "data": {"id": 7}}]}),
                    ),
                    "codeAction/resolve" => write_message(
                        &mut server_out,
                        &json!({"jsonrpc": "2.0", "id": message["id"], "result": {
                            "title": message["params"]["title"],
                            "edit": {"changes": {"file:///project/A.php": [{
                                "newText": format!("id={}", message["params"]["data"]["id"]),
                                "range": {"start": {"line": 0, "character": 0},
                                          "end": {"line": 0, "character": 0}}}]}}}}),
                    ),
                    "textDocument/hover" => write_message(
                        &mut server_out,
                        &json!({"jsonrpc": "2.0", "id": message["id"], "result": {
                            "contents": {"kind": "markdown", "value": "Docs"}}}),
                    ),
                    "textDocument/signatureHelp" => write_message(
                        &mut server_out,
                        &json!({"jsonrpc": "2.0", "id": message["id"], "result": {
                            "signatures": [{"label": "(int $a, int $b)", "parameters": [
                                {"label": [1, 7]}, {"label": [9, 15]}]}],
                            "activeParameter": 1}}),
                    ),
                    "test/crash" => return,
                    "shutdown" => write_message(
                        &mut server_out,
                        &json!({"jsonrpc": "2.0", "id": message["id"], "result": null}),
                    ),
                    "exit" => return,
                    _ => {}
                }
            }
        });
        ServerProcess::from_streams(client_in, client_out)
    })
}

fn server(log: &Arc<Log>, sync_kind: u64) -> LanguageServer {
    LanguageServer::with_launcher(
        fake_launcher(Arc::clone(log), sync_kind),
        Path::new("/project"),
    )
}

fn echo(server: &mut LanguageServer) -> Result<Value, LspError> {
    server.request("test/echo", json!(1))?.wait(WAIT)
}

#[test]
fn starts_lazily_and_answers_requests() {
    let log = Arc::new(Log::default());
    let mut server = server(&log, 2);
    assert!(!server.is_running());
    let answer = echo(&mut server).unwrap();
    assert_eq!(answer["launch"], 1);
    assert!(server.is_running());
    assert!(server.capabilities().unwrap().definition);
    let init = &log.find(1, "initialize")[0];
    assert_eq!(init["rootUri"], "file:///project");
    assert_eq!(
        init["capabilities"]["general"]["positionEncodings"],
        json!(["utf-16"])
    );
    assert_eq!(log.methods(1)[1], "initialized");
    server.shutdown();
    assert!(!server.is_running());
}

#[test]
fn restarts_after_a_crash_and_reopens_documents() {
    let log = Arc::new(Log::default());
    let mut server = server(&log, 2);
    let file = PathBuf::from("/project/a.php");
    server.open_document(&file, "<?php\n").unwrap();
    let edit = TextChange::Replace {
        start: 5,
        end: 5,
        text: " //".into(),
        start_at: (0, 5),
        end_at: (0, 5),
    };
    server
        .document_changed(&file, &[edit], || unreachable!())
        .unwrap();
    // A round trip proves that the fake server processed everything sent before.
    echo(&mut server).unwrap();
    assert_eq!(log.find(1, "textDocument/didChange").len(), 1);
    // Crash the server.
    let _ = server.request("test/crash", Value::Null);
    std::thread::sleep(Duration::from_millis(300));
    assert!(!server.is_running());
    // The next request starts launch 2, which gets the document with the edited text.
    assert_eq!(echo(&mut server).unwrap()["launch"], 2);
    let reopened = log.find(2, "textDocument/didOpen");
    assert_eq!(reopened.len(), 1);
    assert_eq!(reopened[0]["textDocument"]["text"], "<?php //\n");
    assert_eq!(reopened[0]["textDocument"]["version"], 2);
}

#[test]
fn a_change_that_triggers_a_restart_is_not_sent_twice() {
    let log = Arc::new(Log::default());
    let mut server = server(&log, 2);
    let file = PathBuf::from("/project/a.php");
    server.open_document(&file, "abc").unwrap();
    let _ = server.request("test/crash", Value::Null);
    std::thread::sleep(Duration::from_millis(300));
    let edit = TextChange::Replace {
        start: 0,
        end: 0,
        text: "x".into(),
        start_at: (0, 0),
        end_at: (0, 0),
    };
    server
        .document_changed(&file, &[edit], || unreachable!())
        .unwrap();
    echo(&mut server).unwrap();
    assert!(log.find(2, "textDocument/didChange").is_empty());
    assert_eq!(
        log.find(2, "textDocument/didOpen")[0]["textDocument"]["text"],
        "xabc"
    );
}

#[test]
fn stops_restarting_a_server_that_keeps_crashing() {
    let log = Arc::new(Log::default());
    let mut server = server(&log, 2);
    let mut result = Ok(Value::Null);
    for _ in 0..8 {
        result = echo(&mut server);
        if result.is_err() {
            break;
        }
        let _ = server.request("test/crash", Value::Null);
        std::thread::sleep(Duration::from_millis(200));
    }
    assert!(
        matches!(result, Err(LspError::RestartLimit(_))),
        "{result:?}"
    );
}

#[test]
fn full_sync_sends_the_whole_text() {
    let log = Arc::new(Log::default());
    let mut server = server(&log, 1);
    let file = PathBuf::from("/project/a.php");
    server.open_document(&file, "abc").unwrap();
    let edit = TextChange::Replace {
        start: 0,
        end: 0,
        text: "x".into(),
        start_at: (0, 0),
        end_at: (0, 0),
    };
    server
        .document_changed(&file, &[edit], || "xabc".to_owned())
        .unwrap();
    server.document_saved(&file).unwrap();
    server.close_document(&file).unwrap();
    // Drain the server by round-tripping a request, then inspect.
    echo(&mut server).unwrap();
    let change = &log.find(1, "textDocument/didChange")[0];
    assert_eq!(change["contentChanges"], json!([{"text": "xabc"}]));
    assert_eq!(log.find(1, "textDocument/didSave").len(), 1);
    assert_eq!(log.find(1, "textDocument/didClose").len(), 1);
}

#[test]
fn definition_returns_the_locations_of_the_server() {
    let log = Arc::new(Log::default());
    let mut server = server(&log, 2);
    let found = server
        .definition(Path::new("/project/a.php"), 4, 7, WAIT, || true)
        .unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].path, PathBuf::from("/project/Target.php"));
    assert_eq!((found[0].line, found[0].character), (4, 7));
    let sent = &log.find(1, "textDocument/definition")[0];
    assert_eq!(sent["textDocument"]["uri"], "file:///project/a.php");
}

#[test]
fn diagnostics_of_a_document_and_of_the_project() {
    let log = Arc::new(Log::default());
    let mut server = server(&log, 2);
    let found = server
        .diagnostics(Path::new("/project/A.php"), WAIT, || true)
        .unwrap()
        .unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].message, "Class X not found");
    assert_eq!(found[0].severity, Severity::Error);
    assert_eq!((found[0].line, found[0].character), (2, 4));
    let project = server.workspace_diagnostics(WAIT, || true).unwrap();
    assert_eq!(project.len(), 1);
    assert_eq!(project[0].path, PathBuf::from("/project/A.php"));
    assert_eq!(project[0].items[0].severity, Severity::Warning);
    server.shutdown();
}

/// With a real backend (see above): an undefined function and an unknown class are reported for
/// the document and for the project.
#[test]
fn real_backend_reports_problems() {
    let Some(program) = std::env::var_os("PHPR_TEST_LSP_BACKEND") else {
        return;
    };
    let root = std::env::temp_dir().join(format!("phpr-lsp-problems-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let file = root.join("A.php");
    let text = "<?php
undefined_fn();
$x = new Missing();
";
    std::fs::write(&file, text).unwrap();
    let mut server = LanguageServer::new(ServerCommand::new(program), &root);
    server.open_document(&file, text).unwrap();
    let document = server
        .diagnostics(&file, WAIT, || true)
        .unwrap()
        .unwrap_or_default();
    let project = server.workspace_diagnostics(WAIT, || true).unwrap();
    server.shutdown();
    std::fs::remove_dir_all(&root).unwrap();
    let messages: Vec<_> = document.iter().map(|d| d.message.as_str()).collect();
    assert_eq!(document.len(), 2, "{messages:?}");
    assert_eq!(document[0].severity, Severity::Error);
    assert_eq!(document[0].line, 1);
    assert!(messages[1].contains("Missing"), "{messages:?}");
    assert_eq!(project.len(), 1);
    assert_eq!(project[0].items.len(), 2);
}

#[test]
fn workspace_symbols_come_with_their_container_and_position() {
    let log = Arc::new(Log::default());
    let mut server = server(&log, 2);
    let symbols = server.workspace_symbols("Foo", WAIT, || true).unwrap();
    assert_eq!(symbols.len(), 1);
    assert_eq!(symbols[0].name, "Foo");
    assert_eq!(symbols[0].container, "App");
    assert_eq!(symbols[0].path, PathBuf::from("/project/Foo.php"));
    assert_eq!((symbols[0].line, symbols[0].character), (4, 6));
    assert_eq!(log.find(1, "workspace/symbol")[0], json!({"query": "Foo"}));
    server.shutdown();
}

#[test]
fn a_newer_symbol_query_drops_the_answer_of_an_older_one() {
    let log = Arc::new(Log::default());
    let handle = ServerHandle::spawn(server(&log, 2)).unwrap();
    // The first query is never answered by the server; the second one overtakes it.
    let stale = handle.workspace_symbols("slow".to_owned());
    let current = handle.workspace_symbols("Bar".to_owned());
    let started = Instant::now();
    assert!(stale.recv_timeout(WAIT).unwrap().unwrap().is_empty());
    let symbols = current.recv_timeout(WAIT).unwrap().unwrap();
    assert_eq!(symbols[0].name, "Bar");
    assert!(started.elapsed() < Duration::from_secs(5));
}

#[test]
fn the_handle_asks_for_the_highlights_of_a_symbol() {
    let log = Arc::new(Log::default());
    let handle = ServerHandle::spawn(server(&log, 2)).unwrap();
    let found = handle
        .document_highlights(PathBuf::from("/project/a.php"), 3, 7)
        .recv_timeout(WAIT)
        .unwrap()
        .unwrap();
    assert_eq!(found.len(), 2);
    assert_eq!((found[0].line, found[0].character), (3, 7));
    assert_eq!((found[1].line, found[1].end_character), (9, 5));
}

/// With a real backend (see above): the occurrences of a class in one file.
#[test]
fn real_backend_highlights_the_usages_of_a_class_in_a_file() {
    let Some(program) = std::env::var_os("PHPR_TEST_LSP_BACKEND") else {
        return;
    };
    let root = std::env::temp_dir().join(format!("phpr-lsp-highlight-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let file = root.join("A.php");
    let text = "<?php
class Foo {}
$a = new Foo();
$b = new Foo();
";
    std::fs::write(&file, text).unwrap();
    let mut server = LanguageServer::new(ServerCommand::new(program), &root);
    server.open_document(&file, text).unwrap();
    let mut found = Vec::new();
    for _ in 0..40 {
        found = server
            .document_highlights(&file, 1, 7, WAIT, || true)
            .unwrap_or_default();
        if found.len() >= 3 {
            break;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    server.shutdown();
    std::fs::remove_dir_all(&root).unwrap();
    let lines: Vec<u32> = found.iter().map(|h| h.line).collect();
    assert_eq!(lines, [1, 2, 3], "{found:?}");
}

#[test]
fn rename_asks_first_and_returns_the_changes_of_all_files() {
    let log = Arc::new(Log::default());
    let mut server = server(&log, 2);
    let file = Path::new("/project/A.php");
    // Nothing to rename on line 0.
    assert!(
        server
            .prepare_rename(file, 0, 1, WAIT, || true)
            .unwrap()
            .is_none()
    );
    let prepared = server
        .prepare_rename(file, 1, 7, WAIT, || true)
        .unwrap()
        .unwrap();
    assert_eq!(prepared.placeholder.as_deref(), Some("Foo"));
    let edit = server.rename(file, 1, 7, "Bar", WAIT, || true).unwrap();
    assert_eq!(edit.files.len(), 2);
    assert_eq!(edit.count(), 2);
    assert_eq!(edit.files[0].edits[0].new_text, "Bar");
    // The server's refusal comes with its message.
    let err = server
        .rename(file, 1, 7, "1bad", WAIT, || true)
        .unwrap_err();
    assert!(err.to_string().contains("Invalid name"), "{err}");
    server.shutdown();
}

#[test]
fn hover_and_signature_help_are_asked_for() {
    let log = Arc::new(Log::default());
    let mut server = server(&log, 2);
    let file = Path::new("/project/A.php");
    let hover = server.hover(file, 1, 2, WAIT, || true).unwrap().unwrap();
    assert_eq!(hover.markdown, "Docs");
    let help = server
        .signature_help(file, 1, 2, WAIT, || true)
        .unwrap()
        .unwrap();
    assert_eq!(help.active_parameter, Some(1));
    assert_eq!(help.active().parameters.len(), 2);
    server.shutdown();
}

/// With a real backend (see above): the documentation of a method with `@param` and `@return`,
/// and the signature of a call with three arguments.
#[test]
fn real_backend_documents_a_method_and_its_parameters() {
    let Some(program) = std::env::var_os("PHPR_TEST_LSP_BACKEND") else {
        return;
    };
    let root = std::env::temp_dir().join(format!("phpr-lsp-doc-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let file = root.join("A.php");
    let text = "<?php
class Greeter {
    /**
     * Greets a person.
     *
     * @param string $name The name
     * @param int $times How often
     * @param bool $loud Shout
     * @return string The greeting
     */
    public function greet(string $name, int $times = 1, bool $loud = false): string { return ''; }
}
$g = new Greeter();
$g->greet('a', 2, true);
";
    std::fs::write(&file, text).unwrap();
    let mut server = LanguageServer::new(ServerCommand::new(program), &root);
    server.open_document(&file, text).unwrap();
    let mut hover = None;
    for _ in 0..40 {
        hover = server.hover(&file, 13, 6, WAIT, || true).unwrap();
        if hover
            .as_ref()
            .is_some_and(|h| h.markdown.contains("Greets"))
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    let help = server.signature_help(&file, 13, 17, WAIT, || true).unwrap();
    server.shutdown();
    std::fs::remove_dir_all(&root).unwrap();
    let hover = hover.expect("no documentation");
    assert!(hover.markdown.contains("Greets a person"), "{hover:?}");
    assert!(hover.markdown.contains("The greeting"), "{hover:?}");
    let help = help.expect("no signature");
    assert_eq!(help.active().parameters.len(), 3);
    assert_eq!(help.active_parameter, Some(2));
}

#[test]
fn formatting_and_code_actions_are_asked_for() {
    let log = Arc::new(Log::default());
    let mut server = server(&log, 2);
    let file = Path::new("/project/A.php");
    let options = phpr_lsp::FormatOptions {
        tab_size: 2,
        insert_spaces: true,
    };
    let edits = server.format(file, None, options, WAIT, || true).unwrap();
    assert_eq!(edits.len(), 1);
    assert_eq!(edits[0].new_text, "tab=2");
    // The fake server has no range formatting.
    let range = phpr_lsp::TextRange {
        line: 0,
        character: 0,
        end_line: 5,
        end_character: 0,
    };
    let edits = server
        .format(file, Some(range), options, WAIT, || true)
        .unwrap();
    assert!(edits.is_empty());
    let actions = server
        .code_actions(file, range, phpr_lsp::ORGANIZE_IMPORTS, WAIT, || true)
        .unwrap();
    // The action without changes is resolved; the command without changes is left out.
    assert_eq!(actions.len(), 2);
    assert_eq!(actions[1].title, "Needs resolve");
    assert_eq!(actions[1].edit.files[0].edits[0].new_text, "id=7");
    assert_eq!(
        actions[0].edit.files[0].path,
        PathBuf::from("/project/A.php")
    );
    server.shutdown();
}

#[test]
fn context_actions_come_with_their_changes_or_are_resolved() {
    let log = Arc::new(Log::default());
    let mut server = server(&log, 2);
    let file = Path::new("/project/A.php");
    let range = phpr_lsp::TextRange {
        line: 0,
        character: 0,
        end_line: 0,
        end_character: 0,
    };
    let actions = server.intentions(file, range, WAIT, || true).unwrap();
    // The command without changes is left out; the one with `data` waits to be resolved.
    let titles: Vec<&str> = actions.iter().map(|a| a.title.as_str()).collect();
    assert_eq!(titles, ["Sort use statements", "Needs resolve"]);
    assert!(actions[0].edit.is_some());
    let pending = actions[1].unresolved.clone().unwrap();
    let edit = server
        .resolve_intention(&pending, WAIT, || true)
        .unwrap()
        .unwrap();
    assert_eq!(edit.files[0].edits[0].new_text, "id=7");
    server.shutdown();
}

/// With a real backend (see above): a badly formatted file is formatted, as a whole and in a
/// range, and its imports are organized in two steps (unused ones removed, then sorted).
#[test]
fn real_backend_formats_and_organizes_imports() {
    let Some(program) = std::env::var_os("PHPR_TEST_LSP_BACKEND") else {
        return;
    };
    let root = std::env::temp_dir().join(format!("phpr-lsp-format-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let file = root.join("A.php");
    let text = "<?php\nnamespace App;\nuse Zed\\B;\nuse Alpha\\A;\nuse Unused\\U;\nclass  Foo{\nfunction bar( $a,$b ){ return new A( $a );}\n}\n";
    std::fs::write(&file, text).unwrap();
    let mut server = LanguageServer::new(ServerCommand::new(program), &root);
    server.open_document(&file, text).unwrap();
    let options = phpr_lsp::FormatOptions {
        tab_size: 4,
        insert_spaces: true,
    };
    let edits = server.format(&file, None, options, WAIT, || true).unwrap();
    let formatted = phpr_lsp::apply_edits(text, &edits).unwrap();
    assert!(
        formatted.contains(
            "class Foo
{"
        ),
        "{formatted}"
    );
    assert!(formatted.contains("function bar($a, $b)"), "{formatted}");
    let whole = phpr_lsp::TextRange {
        line: 0,
        character: 0,
        end_line: 8,
        end_character: 0,
    };
    let actions = server
        .code_actions(&file, whole, phpr_lsp::ORGANIZE_IMPORTS, WAIT, || true)
        .unwrap();
    server.shutdown();
    std::fs::remove_dir_all(&root).unwrap();
    let titles: Vec<&str> = actions.iter().map(|a| a.title.as_str()).collect();
    assert!(titles.iter().any(|t| t.contains("unused")), "{titles:?}");
}

/// With a real backend (see above): renaming a class changes its declaration and its usages in
/// another file; a method and a variable are renamed too.
#[test]
fn real_backend_renames_a_class_a_method_and_a_variable() {
    let Some(program) = std::env::var_os("PHPR_TEST_LSP_BACKEND") else {
        return;
    };
    let root = std::env::temp_dir().join(format!("phpr-lsp-rename-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let a = root.join("A.php");
    let b = root.join("B.php");
    let text_a = "<?php
class Foo { public function bar(): void {} }
";
    let text_b = "<?php
require_once 'A.php';
$x = new Foo();
$x->bar();
$v = 1; echo $v;
";
    std::fs::write(&a, text_a).unwrap();
    std::fs::write(&b, text_b).unwrap();
    let mut server = LanguageServer::new(ServerCommand::new(program), &root);
    server.open_document(&a, text_a).unwrap();
    server.open_document(&b, text_b).unwrap();
    let ask = |server: &mut LanguageServer, file: &Path, line, character, name: &str| {
        let mut edit = phpr_lsp::WorkspaceEdit::default();
        for _ in 0..40 {
            edit = server
                .rename(file, line, character, name, WAIT, || true)
                .unwrap();
            if edit.count() > 0 {
                break;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        edit
    };
    let class = ask(&mut server, &a, 1, 7, "Renamed");
    let method = ask(&mut server, &b, 3, 5, "renamed");
    let variable = ask(&mut server, &b, 4, 1, "w");
    let prepared = server.prepare_rename(&b, 4, 1, WAIT, || true).unwrap();
    server.shutdown();
    std::fs::remove_dir_all(&root).unwrap();
    assert_eq!(class.files.len(), 2, "{class:?}");
    assert_eq!(class.count(), 2);
    assert_eq!(method.files.len(), 2, "{method:?}");
    assert_eq!(variable.files.len(), 1, "{variable:?}");
    assert_eq!(variable.count(), 2);
    assert!(prepared.is_some());
}

#[test]
fn the_handle_orders_changes_before_requests() {
    let log = Arc::new(Log::default());
    let handle = ServerHandle::spawn(server(&log, 2)).unwrap();
    let file = PathBuf::from("/project/a.php");
    handle.open(file.clone(), "abc".to_owned());
    handle.change(
        file.clone(),
        vec![TextChange::Replace {
            start: 0,
            end: 0,
            text: "x".into(),
            start_at: (0, 0),
            end_at: (0, 0),
        }],
        None,
    );
    let answer = handle.definition(file.clone(), 0, 1);
    let found = answer.recv_timeout(WAIT).unwrap().unwrap();
    assert_eq!(found[0].path, PathBuf::from("/project/Target.php"));
    let methods = log.methods(1);
    let position = |name: &str| methods.iter().position(|m| m == name).unwrap();
    assert!(position("textDocument/didOpen") < position("textDocument/didChange"));
    assert!(position("textDocument/didChange") < position("textDocument/definition"));
    handle.close(file);
    drop(handle);
    // Dropping the handle shut the server down.
    assert!(log.methods(1).contains(&"shutdown".to_owned()));
}

#[test]
fn dropping_the_handle_gives_up_a_pending_request() {
    let log = Arc::new(Log::default());
    let handle = ServerHandle::spawn(server(&log, 2)).unwrap();
    let answer = handle.definition(PathBuf::from("/project/a.php"), 99, 0);
    let started = Instant::now();
    while log.find(1, "textDocument/definition").is_empty() {
        assert!(started.elapsed() < WAIT, "the request never arrived");
        std::thread::sleep(Duration::from_millis(10));
    }
    let dropped = Instant::now();
    drop(handle);
    assert!(
        dropped.elapsed() < Duration::from_secs(5),
        "shutdown waited for the request"
    );
    assert!(matches!(
        answer.recv_timeout(WAIT).unwrap(),
        Err(LspError::Cancelled)
    ));
}

#[test]
fn dropping_the_handle_gives_up_a_start_that_hangs() {
    // A server that reads everything and never answers.
    let (client_in, server_out) = pipe().unwrap();
    let (server_in, client_out) = pipe().unwrap();
    let (asked, initialize) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _keep_open = server_out;
        let mut input = BufReader::new(server_in);
        while read_message(&mut input).is_some() {
            let _ = asked.send(());
        }
    });
    let mut streams = Some((client_in, client_out));
    let launcher: phpr_lsp::Launcher = Box::new(move || match streams.take() {
        Some((reader, writer)) => ServerProcess::from_streams(reader, writer),
        None => Err(LspError::Closed),
    });
    let handle =
        ServerHandle::spawn(LanguageServer::with_launcher(launcher, Path::new("."))).unwrap();
    handle.start();
    initialize.recv_timeout(WAIT).unwrap();
    let before = Instant::now();
    drop(handle);
    assert!(
        before.elapsed() < Duration::from_secs(2),
        "{:?}",
        before.elapsed()
    );
}

#[test]
fn a_missing_program_is_reported() {
    let mut server = LanguageServer::new(
        ServerCommand::new("phpr-no-such-server-binary"),
        Path::new("/project"),
    );
    assert!(matches!(server.start(), Err(LspError::Spawn { .. })));
}

/// Runs against a real backend when `PHPR_TEST_LSP_BACKEND` names its executable (for example
/// the `phpantom_lsp` binary): go to definition of a class in a tiny project.
#[test]
fn real_backend_resolves_a_class() {
    let Some(program) = std::env::var_os("PHPR_TEST_LSP_BACKEND") else {
        return;
    };
    let root = std::env::temp_dir().join(format!("phpr-lsp-real-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let target = root.join("Foo.php");
    std::fs::write(
        &target,
        "<?php\nclass Foo { public function bar(): void {} }\n",
    )
    .unwrap();
    let user = root.join("User.php");
    let text = "<?php\nrequire_once 'Foo.php';\n$x = new Foo();\n";
    std::fs::write(&user, text).unwrap();

    let mut server = LanguageServer::new(ServerCommand::new(program), &root);
    server
        .open_document(
            &target,
            "<?php\nclass Foo { public function bar(): void {} }\n",
        )
        .unwrap();
    server.open_document(&user, text).unwrap();
    let params = json!({
        "textDocument": {"uri": phpr_lsp::path_to_uri(&user)},
        "position": {"line": 2, "character": 11},
    });
    let mut found = false;
    for _ in 0..40 {
        let answer = server
            .request("textDocument/definition", params.clone())
            .unwrap()
            .wait(WAIT)
            .unwrap();
        if answer.to_string().contains("Foo.php") {
            found = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    server.shutdown();
    std::fs::remove_dir_all(&root).unwrap();
    assert!(found, "the backend did not resolve `Foo`");
}

/// With a real backend (see above): the usages of a class in two files, without its declaration.
#[test]
fn real_backend_finds_the_usages_of_a_class() {
    let Some(program) = std::env::var_os("PHPR_TEST_LSP_BACKEND") else {
        return;
    };
    let root = std::env::temp_dir().join(format!("phpr-lsp-usages-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let foo = root.join("Foo.php");
    let foo_text = "<?php
class Foo { public function bar(): void {} }
";
    std::fs::write(&foo, foo_text).unwrap();
    let first = root.join("A.php");
    let first_text = "<?php
require_once 'Foo.php';
$a = new Foo();
";
    std::fs::write(&first, first_text).unwrap();
    let second = root.join("B.php");
    let second_text = "<?php
require_once 'Foo.php';
function make(): Foo { return new Foo(); }
";
    std::fs::write(&second, second_text).unwrap();

    let mut server = LanguageServer::new(ServerCommand::new(program), &root);
    server.open_document(&foo, foo_text).unwrap();
    server.open_document(&first, first_text).unwrap();
    server.open_document(&second, second_text).unwrap();
    let mut usages = Vec::new();
    for _ in 0..40 {
        // The position of the name in `class Foo`.
        usages = server
            .references(&foo, 1, 7, WAIT, || true)
            .unwrap_or_default();
        if usages.len() >= 3 {
            break;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    server.shutdown();
    std::fs::remove_dir_all(&root).unwrap();
    let files: Vec<_> = usages
        .iter()
        .filter_map(|usage| usage.path.file_name()?.to_str().map(str::to_owned))
        .collect();
    assert_eq!(usages.len(), 3, "{usages:?}");
    assert!(files.iter().all(|name| name != "Foo.php"), "{files:?}");
    assert!(files.contains(&"A.php".to_owned()) && files.contains(&"B.php".to_owned()));
}

/// With a real backend (see above): a class, a method and a constant are found as workspace
/// symbols by a part of their name.
#[test]
fn real_backend_finds_workspace_symbols() {
    let Some(program) = std::env::var_os("PHPR_TEST_LSP_BACKEND") else {
        return;
    };
    let root = std::env::temp_dir().join(format!("phpr-lsp-symbols-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let file = root.join("Shop.php");
    let text = "<?php
namespace App;
class ShopOrder {
    const MAX_ITEMS = 10;
    public function placeOrder(): void {}
}
function make_order(): void {}
";
    std::fs::write(&file, text).unwrap();
    let mut server = LanguageServer::new(ServerCommand::new(program), &root);
    server.open_document(&file, text).unwrap();
    let ask = |server: &mut LanguageServer, query: &str| {
        let mut symbols = Vec::new();
        for _ in 0..40 {
            symbols = server
                .workspace_symbols(query, WAIT, || true)
                .unwrap_or_default();
            if !symbols.is_empty() {
                break;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        symbols
    };
    let class = ask(&mut server, "shoporder");
    assert_eq!(class.len(), 1, "{class:?}");
    assert_eq!(class[0].name, "ShopOrder");
    assert_eq!(class[0].kind, SymbolKind::Class);
    assert_eq!(class[0].container, "App");
    assert_eq!(class[0].line, 2);
    let method = ask(&mut server, "placeOrd");
    assert_eq!(method.len(), 1, "{method:?}");
    assert_eq!(method[0].name, "placeOrder");
    assert_eq!(method[0].kind, SymbolKind::Method);
    assert_eq!(method[0].container, "App\\ShopOrder");
    let constant = ask(&mut server, "MAX");
    assert_eq!(constant.len(), 1, "{constant:?}");
    assert_eq!(constant[0].kind, SymbolKind::Constant);
    server.shutdown();
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn a_server_set_routes_documents_and_requests_by_language() {
    let php_log = Arc::new(Log::default());
    let ts_log = Arc::new(Log::default());
    let mut set = phpr_lsp::ServerSet::new();
    set.insert(
        phpr_lsp::ServerKind::Php,
        ServerHandle::spawn(server(&php_log, 2)).unwrap(),
    );
    set.insert(
        phpr_lsp::ServerKind::TypeScript,
        ServerHandle::spawn(server(&ts_log, 2)).unwrap(),
    );

    set.open(PathBuf::from("/project/a.php"), "<?php".to_owned());
    set.open(PathBuf::from("/project/b.ts"), "let b;".to_owned());
    set.open(PathBuf::from("/project/c.css"), "a {}".to_owned());

    let php = set
        .definition(PathBuf::from("/project/a.php"), 0, 1)
        .unwrap();
    let ts = set
        .definition(PathBuf::from("/project/b.ts"), 0, 2)
        .unwrap();
    assert_eq!(php.recv_timeout(WAIT).unwrap().unwrap().len(), 1);
    assert_eq!(ts.recv_timeout(WAIT).unwrap().unwrap().len(), 1);
    // No server handles CSS.
    assert!(
        set.definition(PathBuf::from("/project/c.css"), 0, 0)
            .is_none()
    );

    let opened = |log: &Log| -> Vec<String> {
        log.find(1, "textDocument/didOpen")
            .iter()
            .filter_map(|params| params["textDocument"]["uri"].as_str().map(str::to_owned))
            .collect()
    };
    let requested = |log: &Log| -> Vec<String> {
        log.find(1, "textDocument/definition")
            .iter()
            .map(|params| params["position"]["character"].to_string())
            .collect()
    };
    let php_opened = opened(&php_log);
    let ts_opened = opened(&ts_log);
    assert_eq!(php_opened.len(), 1, "{php_opened:?}");
    assert!(php_opened[0].ends_with("a.php"), "{php_opened:?}");
    assert_eq!(ts_opened.len(), 1, "{ts_opened:?}");
    assert!(ts_opened[0].ends_with("b.ts"), "{ts_opened:?}");
    assert_eq!(requested(&php_log), ["1"]);
    assert_eq!(requested(&ts_log), ["2"]);

    // Closing reaches only the server of the document.
    set.close(PathBuf::from("/project/b.ts"));
    drop(set);
    assert!(php_log.find(1, "textDocument/didClose").is_empty());
    assert_eq!(ts_log.find(1, "textDocument/didClose").len(), 1);
}

/// Runs against the native TypeScript server when `PHPR_TEST_TYPESCRIPT` names its `tsc`
/// executable (see `scripts/typescript.sh`): Go to Declaration of an import and a completion
/// in a tiny project.
#[test]
fn real_typescript_server_resolves_an_import_and_completes() {
    let Some(program) = std::env::var_os("PHPR_TEST_TYPESCRIPT") else {
        return;
    };
    let root = std::env::temp_dir().join(format!("phpr-ts-real-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(
        root.join("tsconfig.json"),
        r#"{"compilerOptions":{"strict":true}}"#,
    )
    .unwrap();
    let util = root.join("util.ts");
    let util_text = "export function greetEveryone(name: string): string { return name; }\n";
    std::fs::write(&util, util_text).unwrap();
    let main = root.join("main.ts");
    let main_text = "import { greetEveryone } from \"./util\";\ngreetEveryone(\"a\");\ngre";
    std::fs::write(&main, main_text).unwrap();

    let mut command = ServerCommand::new(program);
    command.args = vec!["--lsp".to_owned(), "--stdio".to_owned()];
    let mut server = LanguageServer::new(command, &root);
    server.open_document(&util, util_text).unwrap();
    server.open_document(&main, main_text).unwrap();

    let definition = server.definition(&main, 1, 3, WAIT, || true).unwrap();
    assert!(
        definition.iter().any(|l| l.path.ends_with("util.ts")),
        "{definition:?}"
    );
    let completion = server.completion(&main, 2, 3, WAIT, || true).unwrap();
    assert!(
        completion.items.iter().any(|i| i.label == "greetEveryone"),
        "{} items",
        completion.items.len()
    );
    server.shutdown();
    std::fs::remove_dir_all(&root).unwrap();
}

/// With a real backend (see above): a quick fix is resolved and removes the unused import, and a
/// selected statement can be extracted into a function.
#[test]
fn real_backend_offers_a_quick_fix_and_an_extract() {
    let Some(program) = std::env::var_os("PHPR_TEST_LSP_BACKEND") else {
        return;
    };
    let root = std::env::temp_dir().join(format!("phpr-lsp-intentions-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let file = root.join("A.php");
    let text = "<?php\nnamespace App;\n\nuse Foo\\Unused;\n\nclass A {\n    public function run(int $x): int {\n        $y = $x * 2 + 1;\n        return $y;\n    }\n}\n";
    std::fs::write(&file, text).unwrap();
    let mut server = LanguageServer::new(ServerCommand::new(program), &root);
    server.open_document(&file, text).unwrap();
    let at = |line, from, to| phpr_lsp::TextRange {
        line,
        character: from,
        end_line: line,
        end_character: to,
    };
    let resolve = |server: &mut LanguageServer, action: &phpr_lsp::Intention| match &action.edit {
        Some(edit) => edit.clone(),
        None => server
            .resolve_intention(action.unresolved.as_ref().unwrap(), WAIT, || true)
            .unwrap()
            .unwrap(),
    };
    let fixes = server
        .intentions(&file, at(3, 4, 16), WAIT, || true)
        .unwrap();
    let remove = fixes
        .iter()
        .find(|action| action.is_quick_fix() && action.title.starts_with("Remove unused import"))
        .expect("a quick fix for the unused import");
    let edit = resolve(&mut server, remove);
    let fixed = phpr_lsp::apply_edits(text, &edit.files[0].edits).unwrap();
    assert!(!fixed.contains("Unused"), "{fixed}");

    let extracts = server
        .intentions(&file, at(7, 8, 24), WAIT, || true)
        .unwrap();
    let extract = extracts
        .iter()
        .find(|action| action.title == "Extract function")
        .expect("Extract function for a statement");
    assert!(extract.kind_is("refactor.extract"));
    let edit = resolve(&mut server, extract);
    let extracted = phpr_lsp::apply_edits(text, &edit.files[0].edits).unwrap();
    assert!(extracted.contains("$this->"), "{extracted}");
    server.shutdown();
    std::fs::remove_dir_all(&root).unwrap_or_default();
}

/// With a real backend (see above): a use of a symbol without a docblock gets its declaration,
/// the name in the declaration itself gets nothing (PHPR reads that declaration from the text).
#[test]
fn real_backend_declares_uses_but_not_declarations_without_a_docblock() {
    let Some(program) = std::env::var_os("PHPR_TEST_LSP_BACKEND") else {
        return;
    };
    let root = std::env::temp_dir().join(format!("phpr-lsp-nodoc-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let file = root.join("A.php");
    let text = "<?php
namespace App;
class Plain {
    public function run(string $a, int $b = 2): bool { return true; }
}
$p = new Plain();
$p->run('a');
";
    std::fs::write(&file, text).unwrap();
    let mut server = LanguageServer::new(ServerCommand::new(program), &root);
    server.open_document(&file, text).unwrap();
    let mut usage = None;
    for _ in 0..40 {
        usage = server.hover(&file, 6, 6, WAIT, || true).unwrap();
        if usage.is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    let declaration = server.hover(&file, 2, 8, WAIT, || true).unwrap();
    server.shutdown();
    std::fs::remove_dir_all(&root).unwrap();
    let usage = usage.expect("no declaration for a use");
    assert!(
        usage
            .markdown
            .contains("function run(string $a, int $b = 2): bool")
    );
    assert_eq!(declaration, None);
}
