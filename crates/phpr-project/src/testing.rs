//! Running PHPUnit and Pest: finding the runner of a project, the command line for a file, a
//! method or the failed tests, and reading the TeamCity service messages the runners write
//! (`--teamcity`) into a tree of suites and tests while the run goes on.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Which runner a project has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunnerKind {
    /// `vendor/bin/phpunit`.
    PhpUnit,
    /// `vendor/bin/pest`, which is PHPUnit with another syntax and takes the same options.
    Pest,
}

impl RunnerKind {
    /// The name for messages.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            RunnerKind::PhpUnit => "PHPUnit",
            RunnerKind::Pest => "Pest",
        }
    }
}

/// The runner of a project: the script that `php` runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Runner {
    /// Which one.
    pub kind: RunnerKind,
    /// `vendor/bin/phpunit` or `vendor/bin/pest` in the project.
    pub script: PathBuf,
}

impl Runner {
    /// The runner in `vendor/bin` of the project: Pest if there is one, else PHPUnit.
    #[must_use]
    pub fn detect(project: &Path) -> Option<Runner> {
        let bin = project.join("vendor").join("bin");
        [(RunnerKind::Pest, "pest"), (RunnerKind::PhpUnit, "phpunit")]
            .into_iter()
            .map(|(kind, name)| Runner {
                kind,
                script: bin.join(name),
            })
            .find(|runner| runner.script.is_file())
    }

    /// The runner of a kind in `vendor/bin` of the project, if it is there (a run configuration
    /// of the type `PHPUnit` or `Pest` asks for its own).
    #[must_use]
    pub fn of(project: &Path, kind: RunnerKind) -> Option<Runner> {
        let name = match kind {
            RunnerKind::Pest => "pest",
            RunnerKind::PhpUnit => "phpunit",
        };
        let script = project.join("vendor").join("bin").join(name);
        script.is_file().then_some(Runner { kind, script })
    }

    /// The arguments for `php`: the runner with the TeamCity output, then what to run.
    #[must_use]
    pub fn arguments(&self, what: &Selection) -> Vec<String> {
        let mut arguments = vec![
            self.script.to_string_lossy().into_owned(),
            "--teamcity".to_owned(),
        ];
        match what {
            Selection::All => {}
            Selection::Path(path) => arguments.push(path.to_string_lossy().into_owned()),
            Selection::Method { file, name } => {
                arguments.push("--filter".to_owned());
                arguments.push(method_filter(&[name.as_str()]));
                arguments.push(file.to_string_lossy().into_owned());
            }
            Selection::Configured(run) => {
                if !run.config_file.is_empty() {
                    arguments.push("--configuration".to_owned());
                    arguments.push(run.config_file.clone());
                }
                arguments.extend(run.options.iter().cloned());
                if !run.filter.is_empty() {
                    arguments.push("--filter".to_owned());
                    arguments.push(run.filter.clone());
                }
                if let Some(path) = &run.path {
                    arguments.push(path.to_string_lossy().into_owned());
                }
            }
            Selection::Described { file, description } => {
                arguments.push("--filter".to_owned());
                arguments.push(format!("/{}/", escape_regex(description)));
                arguments.push(file.to_string_lossy().into_owned());
            }
            Selection::Failed { tests } => {
                let names: Vec<&str> = tests.iter().map(String::as_str).collect();
                arguments.push("--filter".to_owned());
                arguments.push(method_filter(&names));
            }
        }
        arguments
    }
}

/// What a test run covers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Selection {
    /// Every test of the project.
    All,
    /// A test file or a folder of them.
    Path(PathBuf),
    /// One method of a test file.
    Method {
        /// The test file.
        file: PathBuf,
        /// The name of the method.
        name: String,
    },
    /// A saved run configuration of the type `PHPUnit` or `Pest`.
    Configured(Box<Configured>),
    /// One test of a Pest file, by its description (`it does x`, or `does x` for `test()`).
    Described {
        /// The test file.
        file: PathBuf,
        /// The description as the runner names the test.
        description: String,
    },
    /// The tests that failed in the last run, by method name.
    Failed {
        /// The names.
        tests: Vec<String>,
    },
}

/// What a run configuration of the test types runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Configured {
    /// The folder or file of the tests; none runs everything the configuration file names.
    pub path: Option<PathBuf>,
    /// The `--filter`; empty for none.
    pub filter: String,
    /// The `--configuration` file; empty lets the runner find `phpunit.xml`.
    pub config_file: String,
    /// More options of the runner, already split into arguments.
    pub options: Vec<String>,
}

/// A `--filter` regular expression for methods: `/::(testA|testB)( with data set .*)?$/`. The
/// runners match it against `Class::method with data set "name"`.
#[must_use]
pub fn method_filter(names: &[&str]) -> String {
    let alternatives = names
        .iter()
        .map(|name| escape_regex(name))
        .collect::<Vec<_>>()
        .join("|");
    format!("/::({alternatives})( with data set .*)?$/")
}

fn escape_regex(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for c in text.chars() {
        if "\\.+*?()|[]{}^$/#".contains(c) {
            escaped.push('\\');
        }
        escaped.push(c);
    }
    escaped
}

/// Whether a file looks like a test of PHPUnit or Pest: its name ends in `Test.php` (or `.test.php`
/// of Pest projects), or it lies in a folder called `tests` and is a PHP file.
#[must_use]
pub fn is_test_file(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    if !name.ends_with(".php") {
        return false;
    }
    name.ends_with("Test.php")
        || name.ends_with("test.php")
        || path.components().any(|part| {
            part.as_os_str()
                .to_str()
                .is_some_and(|part| part.eq_ignore_ascii_case("tests"))
        })
}

/// A test method at a line of a PHP file: the name of the method whose `test` prefix, `@test`
/// annotation or `#[Test]` attribute makes it a test, and whose body or header holds the line.
/// `lines` are the lines of the file; `line` counts from 0.
#[must_use]
pub fn test_method_at(lines: &[&str], line: usize) -> Option<String> {
    let last = line.min(lines.len().saturating_sub(1));
    // The header of the method that holds the line: the nearest `function` above it at the
    // indentation of a method (a method of a class is indented, a closure is deeper or inline).
    let header = (0..=last)
        .rev()
        .find(|&index| is_member_header(lines, index))?;
    test_method_named_at(lines, header)
}

/// Whether the line is the header of a member of a class: a `function` at the indentation of a
/// method.
fn is_member_header(lines: &[&str], index: usize) -> bool {
    let text = lines[index].trim_start();
    let indent = lines[index].len() - text.len();
    indent > 0 && indent <= 4 + 4 && is_method_header(text)
}

/// The name of the test method whose header is at `header`: a `test` prefix, an `@test`
/// annotation or a `#[Test]` attribute makes a method a test.
fn test_method_named_at(lines: &[&str], header: usize) -> Option<String> {
    let name = method_name(lines[header])?;
    // The docblock and the attributes right above the header, up to the end of the member before.
    let mut annotated = false;
    for above in (0..header).rev() {
        let text = lines[above].trim();
        if text.is_empty() || text == "{" || text == "}" || text.ends_with(';') {
            break;
        }
        if text.contains("@test") || text.contains("#[Test") || text.contains("#[test") {
            annotated = true;
        }
    }
    (name.starts_with("test") || annotated).then_some(name)
}

/// What a run icon in the gutter runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TestMarkKind {
    /// A test class, by its name: its tests are the file.
    Class(String),
    /// A test method of a class, by its name.
    Method(String),
    /// A test of Pest, by its description (`it does x`, or `does x` for `test()`).
    Pest(String),
}

/// A run icon of the gutter: a test class, test method or Pest test.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestMark {
    /// Zero-based line of the declaration.
    pub line: usize,
    /// What it runs.
    pub kind: TestMarkKind,
}

/// The run icons of a test file: a class with at least one test method, each test method, and
/// each `it()` / `test()` of Pest. `lines` are the lines of the file.
#[must_use]
pub fn test_marks(lines: &[&str]) -> Vec<TestMark> {
    let mut marks: Vec<TestMark> = Vec::new();
    // The class that is open and the position of its mark, once it has a test.
    let mut class: Option<(usize, String, bool)> = None;
    for (index, text) in lines.iter().enumerate() {
        if let Some(declared) = type_declared(text) {
            // An abstract class, interface, trait or enum has no run icon, and its methods are not
            // those of the class before it.
            class = declared.map(|name| (index, name, false));
            continue;
        }
        if let Some(description) = pest_description(text) {
            marks.push(TestMark {
                line: index,
                kind: TestMarkKind::Pest(description),
            });
            continue;
        }
        if class.is_some()
            && is_member_header(lines, index)
            && let Some(name) = test_method_named_at(lines, index)
        {
            if let Some((line, class_name, marked)) = &mut class
                && !*marked
            {
                *marked = true;
                marks.push(TestMark {
                    line: *line,
                    kind: TestMarkKind::Class(class_name.clone()),
                });
            }
            marks.push(TestMark {
                line: index,
                kind: TestMarkKind::Method(name),
            });
        }
    }
    marks.sort_by_key(|mark| mark.line);
    marks
}

/// What a line declares if it declares a type: `Some(Some(name))` for a class that can be a test,
/// `Some(None)` for an abstract class, interface, trait or enum, `None` for any other line.
fn type_declared(text: &str) -> Option<Option<String>> {
    let mut words = text.split_whitespace();
    let mut first = words.next()?;
    // `final` and `readonly` may come before `class`.
    while matches!(first, "final" | "readonly") {
        first = words.next()?;
    }
    let concrete = match first {
        "class" => true,
        "abstract" | "interface" | "trait" | "enum" => false,
        _ => return None,
    };
    // `abstract class Name`: the name follows the second keyword.
    let name_word = if first == "abstract" {
        let _ = words.next();
        words.next()
    } else {
        words.next()
    };
    let name: String = name_word?
        .chars()
        .take_while(|c| c.is_alphanumeric() || *c == '_')
        .collect();
    if name.is_empty() {
        return None;
    }
    Some(concrete.then_some(name))
}

/// The description of the Pest test a line starts: `it('does x')` is `it does x`, `test('does x')`
/// is `does x`.
fn pest_description(text: &str) -> Option<String> {
    let trimmed = text.trim_start();
    let (prefix, rest) = match trimmed.strip_prefix("it(") {
        Some(rest) => ("it ", rest),
        None => ("", trimmed.strip_prefix("test(")?),
    };
    let rest = rest.trim_start();
    let quote = rest.chars().next().filter(|c| *c == '\'' || *c == '"')?;
    let mut description = String::new();
    let mut chars = rest[1..].chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => description.push(chars.next()?),
            c if c == quote => return Some(format!("{prefix}{description}")),
            c => description.push(c),
        }
    }
    None
}

fn is_method_header(text: &str) -> bool {
    let words = text.split_whitespace().collect::<Vec<_>>();
    words.iter().take(4).any(|word| *word == "function")
        && !text.starts_with("fn ")
        && !text.starts_with("//")
        && !text.starts_with('*')
}

fn method_name(header: &str) -> Option<String> {
    let after = header.split("function").nth(1)?.trim_start();
    let name: String = after
        .chars()
        .take_while(|c| c.is_alphanumeric() || *c == '_')
        .collect();
    (!name.is_empty()).then_some(name)
}

/// One service message of TeamCity: `##teamcity[name 'key'='value' ...]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceMessage {
    /// What happened (`testStarted`, `testFailed`, ...).
    pub name: String,
    /// The attributes.
    pub attributes: HashMap<String, String>,
}

impl ServiceMessage {
    /// An attribute, empty if the message has none.
    #[must_use]
    pub fn get(&self, key: &str) -> &str {
        self.attributes.get(key).map_or("", String::as_str)
    }
}

/// The text of an attribute with the escapes of TeamCity undone: `|'`, `|n`, `|r`, `||`, `|[`,
/// `|]` and `|0xXXXX`.
fn unescape(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut result = String::with_capacity(text.len());
    let mut index = 0;
    while index < chars.len() {
        if chars[index] != '|' || index + 1 >= chars.len() {
            result.push(chars[index]);
            index += 1;
            continue;
        }
        match chars[index + 1] {
            'n' => result.push('\n'),
            'r' => result.push('\r'),
            't' => result.push('\t'),
            '\'' | '|' | '[' | ']' => result.push(chars[index + 1]),
            '0' if chars.get(index + 2) == Some(&'x') && index + 6 < chars.len() => {
                let hex: String = chars[index + 3..index + 7].iter().collect();
                if let Some(c) = u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32) {
                    result.push(c);
                    index += 7;
                    continue;
                }
                result.push('|');
                index += 1;
                continue;
            }
            other => {
                result.push('|');
                result.push(other);
            }
        }
        index += 2;
    }
    result
}

/// The service message in a line, `None` for any other output.
#[must_use]
pub fn parse_service_message(line: &str) -> Option<ServiceMessage> {
    let body = line.trim_start().strip_prefix("##teamcity[")?;
    // The closing bracket is the last char; escaped brackets inside are `|]`.
    let body = body.trim_end().strip_suffix(']')?;
    let (name, mut rest) = match body.split_once(' ') {
        Some((name, rest)) => (name, rest),
        None => (body, ""),
    };
    let mut attributes = HashMap::new();
    while let Some(equals) = rest.find("='") {
        let key = rest[..equals].trim();
        let mut value_end = None;
        let chars: Vec<(usize, char)> = rest[equals + 2..].char_indices().collect();
        let mut at = 0;
        while at < chars.len() {
            let (offset, c) = chars[at];
            if c == '|' {
                // An escape: the next char belongs to it.
                at += 2;
                continue;
            }
            if c == '\'' {
                value_end = Some(equals + 2 + offset);
                break;
            }
            at += 1;
        }
        let end = value_end?;
        attributes.insert(key.to_owned(), unescape(&rest[equals + 2..end]));
        rest = rest[end + 1..].trim_start();
    }
    Some(ServiceMessage {
        name: name.to_owned(),
        attributes,
    })
}

/// How a test ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// It has not ended.
    Running,
    /// It passed.
    Passed,
    /// An assertion failed, or an error was thrown.
    Failed,
    /// It was skipped or marked incomplete.
    Skipped,
}

/// A suite (a class, a folder, a data set group) or a test.
#[derive(Debug, Clone, PartialEq)]
pub struct TestNode {
    /// The name as the runner gives it.
    pub name: String,
    /// A suite has children, a test has not.
    pub is_suite: bool,
    /// How it ended; for a suite the worst of its tests.
    pub status: Status,
    /// How long it took, in milliseconds.
    pub millis: Option<u64>,
    /// The message of a failure or of a skip.
    pub message: String,
    /// The details of a failure: the stack trace.
    pub details: String,
    /// What the test wrote.
    pub output: String,
    /// The file and the name of the method that the runner gave as the location.
    pub location: Option<(PathBuf, String)>,
    /// What a failed `assertSame` / `assertEquals` expected and what it got, if the runner said.
    pub comparison: Option<Comparison>,
    /// The nodes below this one.
    pub children: Vec<TestNode>,
}

/// The two values of a failed comparison (`type='comparisonFailure'`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Comparison {
    /// What was expected.
    pub expected: String,
    /// What the test got.
    pub actual: String,
}

/// How a line of a comparison stands in the difference.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffKind {
    /// In both.
    Same,
    /// Only in the expected value.
    Removed,
    /// Only in the actual value.
    Added,
}

/// A line of the difference between the expected and the actual value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffLine {
    /// Where it is.
    pub kind: DiffKind,
    /// The text, without its line break.
    pub text: String,
}

impl Comparison {
    /// The lines of the difference: what is only expected, what is only actual, and what both
    /// have.
    #[must_use]
    pub fn diff(&self) -> Vec<DiffLine> {
        use similar::{ChangeTag, TextDiff};

        TextDiff::from_lines(self.expected.as_str(), self.actual.as_str())
            .iter_all_changes()
            .map(|change| DiffLine {
                kind: match change.tag() {
                    ChangeTag::Equal => DiffKind::Same,
                    ChangeTag::Delete => DiffKind::Removed,
                    ChangeTag::Insert => DiffKind::Added,
                },
                text: change.value().trim_end_matches(['\r', '\n']).to_owned(),
            })
            .collect()
    }
}

impl TestNode {
    fn new(name: &str, is_suite: bool, location: Option<(PathBuf, String)>) -> TestNode {
        TestNode {
            name: name.to_owned(),
            is_suite,
            status: Status::Running,
            millis: None,
            message: String::new(),
            details: String::new(),
            output: String::new(),
            location,
            comparison: None,
            children: Vec::new(),
        }
    }
}

/// The location of a node from `locationHint='php_qn:///path/File.php::\Class::method'`.
fn location_of(hint: &str) -> Option<(PathBuf, String)> {
    let rest = hint.strip_prefix("php_qn://")?;
    let parts: Vec<&str> = rest.split("::").collect();
    let file = parts.first()?;
    // A data set is part of the name, not of the method.
    // The last part is a method, or, for a class, the class itself (it starts with a backslash).
    let last = parts.last().copied().unwrap_or_default();
    let method = if parts.len() > 1 && !last.starts_with('\\') {
        last.split(" with data set").next().unwrap_or_default()
    } else {
        ""
    };
    Some((PathBuf::from(file), method.to_owned()))
}

/// The tree of a run, built from the messages as they arrive.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TestTree {
    /// The top level suites.
    pub roots: Vec<TestNode>,
    /// The way from the top to the suite that is open now.
    open: Vec<usize>,
    /// Where the running test is, by the same kind of way.
    current: Option<Vec<usize>>,
}

/// How many tests there were and how they ended.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    /// Passed.
    pub passed: usize,
    /// Failed.
    pub failed: usize,
    /// Skipped.
    pub skipped: usize,
    /// Not ended yet.
    pub running: usize,
}

impl TestTree {
    fn node_at(&mut self, path: &[usize]) -> Option<&mut TestNode> {
        let (first, rest) = path.split_first()?;
        let mut node = self.roots.get_mut(*first)?;
        for index in rest {
            node = node.children.get_mut(*index)?;
        }
        Some(node)
    }

    /// The nodes below the one at `path`; the top level for an empty path or one that no longer
    /// leads anywhere.
    fn children_at(&mut self, path: &[usize]) -> &mut Vec<TestNode> {
        let mut nodes = &mut self.roots;
        for &index in path {
            if index >= nodes.len() {
                break;
            }
            nodes = &mut nodes[index].children;
        }
        nodes
    }

    /// Takes a message into the tree. Messages that do not belong to the tree are ignored.
    pub fn apply(&mut self, message: &ServiceMessage) {
        match message.name.as_str() {
            "testSuiteStarted" => {
                let node = TestNode::new(
                    message.get("name"),
                    true,
                    location_of(message.get("locationHint")),
                );
                let depth = self.open.clone();
                let siblings = self.children_at(&depth);
                siblings.push(node);
                let index = siblings.len() - 1;
                self.open = depth;
                self.open.push(index);
            }
            "testSuiteFinished" => {
                let path = self.open.clone();
                if let Some(node) = self.node_at(&path) {
                    node.status = worst(&node.children);
                }
                self.open.pop();
            }
            "testStarted" => {
                let node = TestNode::new(
                    message.get("name"),
                    false,
                    location_of(message.get("locationHint")),
                );
                let depth = self.open.clone();
                let siblings = self.children_at(&depth);
                siblings.push(node);
                let index = siblings.len() - 1;
                let mut path = depth;
                path.push(index);
                self.current = Some(path);
            }
            "testFailed" | "testIgnored" | "testFinished" | "testStdOut" => {
                let name = message.get("name");
                let path = self.find_running(name);
                let Some(node) = path.and_then(|path| self.node_at(&path)) else {
                    return;
                };
                match message.name.as_str() {
                    "testFailed" => {
                        node.status = Status::Failed;
                        node.message = message.get("message").to_owned();
                        node.details = message.get("details").to_owned();
                        node.millis = message.get("duration").parse().ok();
                        // The values of `assertSame`, `assertEquals` and the like. A value may be
                        // empty (an empty string is a value), so the type decides.
                        if message.get("type") == "comparisonFailure"
                            || message.attributes.contains_key("expected")
                                && message.attributes.contains_key("actual")
                        {
                            node.comparison = Some(Comparison {
                                expected: message.get("expected").to_owned(),
                                actual: message.get("actual").to_owned(),
                            });
                        }
                    }
                    "testIgnored" => {
                        node.status = Status::Skipped;
                        node.message = message.get("message").to_owned();
                        node.millis = message.get("duration").parse().ok();
                    }
                    "testStdOut" => node.output.push_str(message.get("out")),
                    _ => {
                        if node.status == Status::Running {
                            node.status = Status::Passed;
                        }
                        node.millis = node.millis.or_else(|| message.get("duration").parse().ok());
                    }
                }
            }
            _ => {}
        }
    }

    /// The way to the running test of that name: the current one, else the last of the open suite.
    fn find_running(&self, name: &str) -> Option<Vec<usize>> {
        let current = self.current.clone()?;
        let mut node = self.roots.get(*current.first()?)?;
        for index in &current[1..] {
            node = node.children.get(*index)?;
        }
        (node.name == name).then_some(current)
    }

    /// How the tests ended: suites are not counted.
    #[must_use]
    pub fn counts(&self) -> Counts {
        fn walk(nodes: &[TestNode], counts: &mut Counts) {
            for node in nodes {
                if node.is_suite {
                    walk(&node.children, counts);
                    continue;
                }
                match node.status {
                    Status::Passed => counts.passed += 1,
                    Status::Failed => counts.failed += 1,
                    Status::Skipped => counts.skipped += 1,
                    Status::Running => counts.running += 1,
                }
            }
        }
        let mut counts = Counts::default();
        walk(&self.roots, &mut counts);
        counts
    }

    /// The names of the methods that failed, for `Rerun Failed Tests`: the part of the name before
    /// ` with data set` (a failed data set reruns the whole method).
    #[must_use]
    pub fn failed_methods(&self) -> Vec<String> {
        fn walk(nodes: &[TestNode], names: &mut Vec<String>) {
            for node in nodes {
                if node.is_suite {
                    walk(&node.children, names);
                } else if node.status == Status::Failed {
                    let name = node
                        .name
                        .split(" with data set")
                        .next()
                        .unwrap_or(&node.name);
                    let name = name.rsplit("::").next().unwrap_or(name).trim().to_owned();
                    if !names.contains(&name) {
                        names.push(name);
                    }
                }
            }
        }
        let mut names = Vec::new();
        walk(&self.roots, &mut names);
        names
    }
}

fn worst(children: &[TestNode]) -> Status {
    let mut status = Status::Passed;
    for child in children {
        match child.status {
            Status::Failed => return Status::Failed,
            Status::Running => status = Status::Running,
            Status::Skipped if status == Status::Passed => status = Status::Skipped,
            _ => {}
        }
    }
    status
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_test_class_and_its_test_methods_get_run_icons() {
        let text = "<?php
final class CartTest extends TestCase
{
    public function setUp(): void {}

    public function testAdd(): void
    {
    }

    /** @test */
    public function it_removes(): void {}

    #[Test]
    public function other(): void {}

    private function helper(): void {}
}
";
        let lines: Vec<&str> = text.lines().collect();
        let marks = test_marks(&lines);
        let summary: Vec<(usize, TestMarkKind)> = marks
            .into_iter()
            .map(|mark| (mark.line, mark.kind))
            .collect();
        assert_eq!(
            summary,
            [
                (1, TestMarkKind::Class("CartTest".to_owned())),
                (5, TestMarkKind::Method("testAdd".to_owned())),
                (10, TestMarkKind::Method("it_removes".to_owned())),
                (13, TestMarkKind::Method("other".to_owned())),
            ]
        );
    }

    #[test]
    fn an_abstract_class_and_a_class_without_tests_get_no_icon() {
        let text = "<?php
abstract class Base
{
    public function testShared(): void {}
}
class Helper
{
    public function run(): void {}
}
interface Contract
{
    public function testNot(): void;
}
";
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(test_marks(&lines), []);
    }

    #[test]
    fn pest_tests_are_found_by_their_description() {
        let text = "<?php

it('adds an item', function () {
});

test(\"it's a cart\", function () {});

$this->test('x');
it(foo());
";
        let lines: Vec<&str> = text.lines().collect();
        let marks = test_marks(&lines);
        assert_eq!(
            marks,
            [
                TestMark {
                    line: 2,
                    kind: TestMarkKind::Pest("it adds an item".to_owned())
                },
                TestMark {
                    line: 5,
                    kind: TestMarkKind::Pest("it's a cart".to_owned())
                },
            ]
        );
    }

    #[test]
    fn a_configuration_makes_the_command_line_of_its_fields() {
        let runner = Runner {
            kind: RunnerKind::PhpUnit,
            script: PathBuf::from("vendor/bin/phpunit"),
        };
        let configured = |path: Option<&str>, filter: &str, config_file: &str, options: &[&str]| {
            runner.arguments(&Selection::Configured(Box::new(Configured {
                path: path.map(PathBuf::from),
                filter: filter.to_owned(),
                config_file: config_file.to_owned(),
                options: options.iter().map(|option| (*option).to_owned()).collect(),
            })))
        };
        assert_eq!(
            configured(None, "", "", &[]),
            ["vendor/bin/phpunit", "--teamcity"]
        );
        assert_eq!(
            configured(
                Some("tests/Unit"),
                "/testAdd/",
                "phpunit.ci.xml",
                &["--stop-on-failure"]
            ),
            [
                "vendor/bin/phpunit",
                "--teamcity",
                "--configuration",
                "phpunit.ci.xml",
                "--stop-on-failure",
                "--filter",
                "/testAdd/",
                "tests/Unit"
            ]
        );
    }

    #[test]
    fn the_runner_of_a_kind_is_that_one_or_none() {
        let dir = std::env::temp_dir().join(format!("phpr-runner-of-{}", std::process::id()));
        let bin = dir.join("vendor").join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::write(bin.join("phpunit"), "<?php").unwrap();
        assert!(Runner::of(&dir, RunnerKind::PhpUnit).is_some());
        assert_eq!(Runner::of(&dir, RunnerKind::Pest), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_failed_comparison_keeps_its_values_and_shows_the_difference() {
        let mut tree = TestTree::default();
        for line in [
            "##teamcity[testSuiteStarted name='CartTest' flowId='1']",
            "##teamcity[testStarted name='testTotal' flowId='1']",
            "##teamcity[testFailed name='testTotal' message='Failed asserting that two strings are identical.' details=' x' type='comparisonFailure' actual='a|nb|nd' expected='a|nc|nd' duration='2' flowId='1']",
            "##teamcity[testFinished name='testTotal' duration='2' flowId='1']",
            "##teamcity[testStarted name='testOther' flowId='1']",
            "##teamcity[testFailed name='testOther' message='boom' details=' x' duration='1' flowId='1']",
            "##teamcity[testFinished name='testOther' duration='1' flowId='1']",
            "##teamcity[testSuiteFinished name='CartTest' flowId='1']",
        ] {
            tree.apply(&parse_service_message(line).unwrap());
        }
        let suite = &tree.roots[0];
        let comparison = suite.children[0].comparison.as_ref().unwrap();
        assert_eq!(
            comparison.expected,
            "a
c
d"
        );
        assert_eq!(
            comparison.actual,
            "a
b
d"
        );
        let lines = comparison.diff();
        let diff: Vec<(DiffKind, &str)> = lines
            .iter()
            .map(|line| (line.kind, line.text.as_str()))
            .collect();
        assert_eq!(diff.len(), 4);
        assert!(diff.contains(&(DiffKind::Removed, "c")));
        assert!(diff.contains(&(DiffKind::Added, "b")));
        assert_eq!(diff.iter().filter(|(k, _)| *k == DiffKind::Same).count(), 2);
        // A failure that is no comparison has no values.
        assert_eq!(suite.children[1].comparison, None);
    }

    #[test]
    fn a_pest_test_runs_with_a_filter_on_its_description() {
        let runner = Runner {
            kind: RunnerKind::Pest,
            script: PathBuf::from("vendor/bin/pest"),
        };
        let arguments = runner.arguments(&Selection::Described {
            file: PathBuf::from("tests/CartTest.php"),
            description: "it adds (an) item".to_owned(),
        });
        assert_eq!(
            arguments,
            [
                "vendor/bin/pest",
                "--teamcity",
                "--filter",
                r"/it adds \(an\) item/",
                "tests/CartTest.php"
            ]
        );
    }

    use super::*;

    fn feed(lines: &[&str]) -> TestTree {
        let mut tree = TestTree::default();
        for line in lines {
            if let Some(message) = parse_service_message(line) {
                tree.apply(&message);
            }
        }
        tree
    }

    const RUN: [&str; 14] = [
        "PHPUnit 10.5.2 by Sebastian Bergmann and contributors.",
        "##teamcity[testSuiteStarted name='Tests\\CartTest' locationHint='php_qn:///p/tests/CartTest.php::\\Tests\\CartTest' flowId='1']",
        "##teamcity[testStarted name='testAdds' locationHint='php_qn:///p/tests/CartTest.php::\\Tests\\CartTest::testAdds' flowId='1']",
        "##teamcity[testFinished name='testAdds' duration='4' flowId='1']",
        "##teamcity[testStarted name='testTotal' locationHint='php_qn:///p/tests/CartTest.php::\\Tests\\CartTest::testTotal' flowId='1']",
        "##teamcity[testFailed name='testTotal' message='Failed asserting that 3 matches expected 4.' details=' /p/tests/CartTest.php:21|n /p/src/Cart.php:9|n' duration='2' flowId='1']",
        "##teamcity[testFinished name='testTotal' duration='2' flowId='1']",
        "##teamcity[testStarted name='testLater' locationHint='php_qn:///p/tests/CartTest.php::\\Tests\\CartTest::testLater' flowId='1']",
        "##teamcity[testIgnored name='testLater' message='Not yet|nreally' duration='0' flowId='1']",
        "##teamcity[testFinished name='testLater' duration='0' flowId='1']",
        "##teamcity[testSuiteFinished name='Tests\\CartTest' flowId='1']",
        "",
        "Time: 00:00.021, Memory: 8.00 MB",
        "##teamcity[testStarted name='orphan' flowId='1']",
    ];

    #[test]
    fn service_messages_are_read_with_their_escapes() {
        let message = parse_service_message(
            "##teamcity[testFailed name='a|'b' message='x |[y|] ||z|nw|0x00e4' details='']",
        )
        .unwrap_or_else(|| ServiceMessage {
            name: String::new(),
            attributes: HashMap::new(),
        });
        assert_eq!(message.name, "testFailed");
        assert_eq!(message.get("name"), "a'b");
        assert_eq!(message.get("message"), "x [y] |z\nw\u{e4}");
        assert_eq!(message.get("details"), "");
        assert_eq!(message.get("missing"), "");
        assert!(parse_service_message("PHPUnit 10").is_none());
        assert!(parse_service_message("##teamcity[broken").is_none());
        let bare = parse_service_message("##teamcity[testingStarted]");
        assert_eq!(bare.map(|m| m.name), Some("testingStarted".to_owned()));
    }

    #[test]
    fn the_tree_follows_the_messages_and_counts_the_results() {
        let tree = feed(&RUN);
        // The suite, and the test that was started and never ended.
        assert_eq!(tree.roots.len(), 2);
        assert_eq!(tree.roots[1].status, Status::Running);
        let suite = &tree.roots[0];
        assert_eq!(suite.name, "Tests\\CartTest");
        assert!(suite.is_suite);
        assert_eq!(suite.status, Status::Failed);
        let names: Vec<_> = suite.children.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["testAdds", "testTotal", "testLater"]);
        assert_eq!(suite.children[0].status, Status::Passed);
        assert_eq!(suite.children[0].millis, Some(4));
        assert_eq!(suite.children[1].status, Status::Failed);
        assert!(suite.children[1].message.contains("expected 4"));
        assert!(suite.children[1].details.contains("Cart.php:9\n"));
        assert_eq!(suite.children[2].status, Status::Skipped);
        assert_eq!(suite.children[2].message, "Not yet\nreally");
        assert_eq!(
            suite.children[1].location,
            Some((
                PathBuf::from("/p/tests/CartTest.php"),
                "testTotal".to_owned()
            ))
        );
        let counts = tree.counts();
        assert_eq!(
            counts,
            Counts {
                passed: 1,
                failed: 1,
                skipped: 1,
                // The test that was started and never ended (the run was stopped).
                running: 1,
            }
        );
        assert_eq!(tree.failed_methods(), ["testTotal"]);
    }

    /// What PHPUnit 13.5 wrote for the tests of the project of the maintainer's machine (run with
    /// `--teamcity`, the folder renamed): Windows paths, a suite for a data provider, an exception
    /// with escapes in its message, and a line the test itself wrote.
    #[test]
    fn the_output_of_a_real_phpunit_is_read() {
        let real = include_str!("../tests/fixtures/phpunit-13-teamcity.txt");
        let lines: Vec<&str> = real.lines().collect();
        let tree = feed(&lines);
        let counts = tree.counts();
        assert_eq!(
            (counts.passed, counts.failed, counts.skipped, counts.running),
            (3, 3, 1, 0)
        );
        // The wrapper `CLI Arguments` holds the class.
        let wrapper = &tree.roots[0];
        assert_eq!(wrapper.name, "CLI Arguments");
        let class = &wrapper.children[0];
        assert_eq!(class.name, "CartTest");
        assert_eq!(class.status, Status::Failed);
        assert_eq!(
            class.location,
            Some((PathBuf::from(r"C:\proj\tests\CartTest.php"), String::new()))
        );
        let names: Vec<_> = class.children.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "testAdds",
                "testTotal",
                "testLater",
                "testSum",
                "testThrows",
                "testPrints"
            ]
        );
        // The data provider is a suite of its own with one test per data set.
        let sum = &class.children[3];
        assert!(sum.is_suite);
        assert_eq!(sum.children.len(), 2);
        assert_eq!(sum.children[1].name, "testSum with data set \"two\"");
        assert_eq!(sum.children[1].status, Status::Failed);
        assert_eq!(
            sum.children[1]
                .location
                .as_ref()
                .map(|(_, method)| method.as_str()),
            Some("testSum")
        );
        // The escapes of the message are undone, and the stack trace has the Windows path.
        let thrown = &class.children[4];
        assert_eq!(thrown.message, "RuntimeException: boom: it's [bad]");
        assert!(
            thrown.details.contains("CartTest.php:35\n"),
            "{}",
            thrown.details
        );
        assert_eq!(
            tree.failed_methods(),
            ["testTotal", "testSum", "testThrows"]
        );
    }

    #[test]
    fn data_sets_and_nested_suites_are_kept() {
        let tree = feed(&[
            "##teamcity[testSuiteStarted name='All']",
            "##teamcity[testSuiteStarted name='Tests\\MathTest']",
            "##teamcity[testSuiteStarted name='Tests\\MathTest::testSum']",
            "##teamcity[testStarted name='testSum with data set #0']",
            "##teamcity[testFinished name='testSum with data set #0' duration='1']",
            "##teamcity[testStarted name='testSum with data set #1']",
            "##teamcity[testFailed name='testSum with data set #1' message='no' details='']",
            "##teamcity[testFinished name='testSum with data set #1' duration='1']",
            "##teamcity[testSuiteFinished name='Tests\\MathTest::testSum']",
            "##teamcity[testSuiteFinished name='Tests\\MathTest']",
            "##teamcity[testSuiteFinished name='All']",
        ]);
        let all = &tree.roots[0];
        let class = &all.children[0];
        let method = &class.children[0];
        assert_eq!(method.children.len(), 2);
        assert_eq!(all.status, Status::Failed);
        assert_eq!(tree.failed_methods(), ["testSum"]);
        assert_eq!(tree.counts().passed, 1);
    }

    #[test]
    fn the_command_line_selects_a_file_a_method_or_the_failed_tests() {
        let runner = Runner {
            kind: RunnerKind::PhpUnit,
            script: PathBuf::from("/p/vendor/bin/phpunit"),
        };
        assert_eq!(
            runner.arguments(&Selection::All),
            ["/p/vendor/bin/phpunit", "--teamcity"]
        );
        let file = PathBuf::from("/p/tests/CartTest.php");
        assert_eq!(
            runner
                .arguments(&Selection::Path(file.clone()))
                .last()
                .map(String::as_str),
            Some("/p/tests/CartTest.php")
        );
        let method = runner.arguments(&Selection::Method {
            file,
            name: "testTotal".to_owned(),
        });
        assert_eq!(method[2], "--filter");
        assert_eq!(method[3], "/::(testTotal)( with data set .*)?$/");
        let failed = runner.arguments(&Selection::Failed {
            tests: vec!["testA".to_owned(), "testB".to_owned()],
        });
        assert_eq!(failed[3], "/::(testA|testB)( with data set .*)?$/");
        assert_eq!(
            method_filter(&["test.a$"]),
            "/::(test\\.a\\$)( with data set .*)?$/"
        );
    }

    #[test]
    fn test_files_and_the_method_at_a_line_are_told_from_the_text() {
        for yes in [
            "/p/tests/CartTest.php",
            "/p/Tests/Unit/a.php",
            "C:/p/src/FooTest.php",
            "/p/tests/x.test.php",
        ] {
            assert!(is_test_file(Path::new(yes)), "{yes}");
        }
        for no in [
            "/p/src/Cart.php",
            "/p/tests/readme.md",
            "/p/public/index.php",
        ] {
            assert!(!is_test_file(Path::new(no)), "{no}");
        }
        let source = "<?php\nclass CartTest extends TestCase\n{\n    public function testAdds(): void\n    {\n        $this->assertTrue(true);\n    }\n\n    /** @test */\n    public function it_totals(): void\n    {\n        foo(function () { return 1; });\n    }\n\n    public function helper(): void\n    {\n    }\n}\n";
        let lines: Vec<&str> = source.lines().collect();
        assert_eq!(test_method_at(&lines, 5).as_deref(), Some("testAdds"));
        assert_eq!(test_method_at(&lines, 3).as_deref(), Some("testAdds"));
        assert_eq!(test_method_at(&lines, 11).as_deref(), Some("it_totals"));
        assert_eq!(test_method_at(&lines, 15), None);
        assert_eq!(test_method_at(&lines, 1), None);
    }

    #[test]
    fn the_runner_of_a_project_is_found_in_vendor_bin() {
        let dir = std::env::temp_dir().join(format!("phpr-runner-{}", std::process::id()));
        let bin = dir.join("vendor").join("bin");
        std::fs::create_dir_all(&bin).unwrap_or_default();
        assert_eq!(Runner::detect(&dir), None);
        std::fs::write(bin.join("phpunit"), "").unwrap_or_default();
        assert_eq!(
            Runner::detect(&dir).map(|r| r.kind),
            Some(RunnerKind::PhpUnit)
        );
        std::fs::write(bin.join("pest"), "").unwrap_or_default();
        assert_eq!(Runner::detect(&dir).map(|r| r.kind), Some(RunnerKind::Pest));
        std::fs::remove_dir_all(&dir).unwrap_or_default();
    }
}
