//! Text search and replace across files ("Find in Files").
//!
//! The search runs on several threads, streams its results through a channel and stops when its
//! handle is dropped or cancelled. Files are read with encoding detection; binary files and files
//! above [`MAX_FILE_BYTES`] are skipped.

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::JoinHandle;

use ignore::overrides::{Override, OverrideBuilder};
use regex::{Regex, RegexBuilder};

use crate::FileError;
use crate::file::{decode, write_file};

/// Files larger than this are not searched.
pub(crate) const MAX_FILE_BYTES: u64 = 20 * 1024 * 1024;

/// The search stops after this many matches.
pub const MAX_MATCHES: usize = 10_000;

/// Longest line preview kept for a match, in chars.
const MAX_PREVIEW_CHARS: usize = 300;

/// Bytes at the start of a file that are checked for NUL (binary detection).
const BINARY_PROBE: usize = 8000;

/// Failure to build a search.
#[derive(Debug, thiserror::Error)]
pub enum SearchError {
    /// The pattern is not a valid regular expression.
    #[error("invalid pattern: {0}")]
    Pattern(String),
    /// The file mask is not valid.
    #[error("invalid file mask: {0}")]
    Mask(String),
}

/// What to search for.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SearchQuery {
    /// The text, or the regular expression with [`SearchQuery::regex`].
    pub text: String,
    /// Match the case exactly.
    pub case_sensitive: bool,
    /// Match whole words only.
    pub whole_word: bool,
    /// Treat the text as a regular expression.
    pub regex: bool,
    /// Comma-separated globs (`*.php, src/**`); empty searches all files.
    pub file_mask: String,
}

/// A query ready to run.
pub struct CompiledQuery {
    regex: Regex,
    mask: Option<Override>,
    literal: bool,
}

impl SearchQuery {
    /// Compiles the query.
    ///
    /// # Errors
    /// Returns an error for an invalid pattern or file mask.
    pub fn compile(&self, root: &Path) -> Result<CompiledQuery, SearchError> {
        let mut pattern = if self.regex {
            self.text.clone()
        } else {
            regex::escape(&self.text)
        };
        if self.whole_word {
            // `\b` needs a word character on one side, so in literal mode it is only placed at an
            // edge that is a word character (`$name` is bounded at `n`, not at `$`).
            let is_word = |c: Option<char>| c.is_none_or(|c| c.is_alphanumeric() || c == '_');
            let (start, end) = if self.regex {
                (true, true)
            } else {
                (
                    is_word(self.text.chars().next()),
                    is_word(self.text.chars().next_back()),
                )
            };
            pattern = format!(
                "{}(?:{pattern}){}",
                if start { r"\b" } else { "" },
                if end { r"\b" } else { "" }
            );
        }
        let regex = RegexBuilder::new(&pattern)
            .case_insensitive(!self.case_sensitive)
            .multi_line(true)
            .build()
            .map_err(|err| SearchError::Pattern(err.to_string()))?;
        let globs: Vec<&str> = self
            .file_mask
            .split(',')
            .map(str::trim)
            .filter(|glob| !glob.is_empty())
            .collect();
        let mask = if globs.is_empty() {
            None
        } else {
            let mut builder = OverrideBuilder::new(root);
            for glob in globs {
                builder
                    .add(glob)
                    .map_err(|err| SearchError::Mask(err.to_string()))?;
            }
            Some(
                builder
                    .build()
                    .map_err(|err| SearchError::Mask(err.to_string()))?,
            )
        };
        Ok(CompiledQuery {
            regex,
            mask,
            literal: !self.regex,
        })
    }
}

impl CompiledQuery {
    /// Whether a file passes the file mask.
    pub fn accepts(&self, path: &Path) -> bool {
        self.mask
            .as_ref()
            .is_none_or(|mask| !mask.matched(path, false).is_ignore())
    }

    /// The byte ranges of the matches in `text`, each with its replacement. In regex mode `$1`
    /// style groups in `replacement` are expanded; otherwise it is inserted as written.
    pub fn replacements(&self, text: &str, replacement: &str) -> Vec<(Range<usize>, String)> {
        let mut out = Vec::new();
        for captures in self.regex.captures_iter(text) {
            let Some(whole) = captures.get(0) else {
                continue;
            };
            if whole.range().is_empty() {
                continue;
            }
            let replaced = if self.literal {
                replacement.to_owned()
            } else {
                let mut expanded = String::new();
                captures.expand(replacement, &mut expanded);
                expanded
            };
            out.push((whole.range(), replaced));
        }
        out
    }

    /// `text` with every match replaced, and the number of replacements.
    pub fn replace_all(&self, text: &str, replacement: &str) -> (String, usize) {
        let replacements = self.replacements(text, replacement);
        let mut result = String::with_capacity(text.len());
        let mut last = 0;
        for (range, replaced) in &replacements {
            result.push_str(&text[last..range.start]);
            result.push_str(replaced);
            last = range.end;
        }
        result.push_str(&text[last..]);
        (result, replacements.len())
    }

    /// The matches in `text` grouped by line.
    pub fn find(&self, text: &str) -> Vec<LineMatch> {
        let mut result: Vec<LineMatch> = Vec::new();
        let mut line = 1usize;
        let mut line_start = 0usize;
        for found in self.regex.find_iter(text) {
            if found.range().is_empty() {
                continue;
            }
            // Advance to the line of the match.
            let (new_line, new_start) = advance(text, line, line_start, found.start());
            line = new_line;
            line_start = new_start;
            let line_end = text[line_start..]
                .find(['\n', '\r'])
                .map_or(text.len(), |offset| line_start + offset);
            // A match can start at the LF of a CRLF pair, behind the line end.
            let start = found.start().min(line_end);
            let end = found.end().min(line_end).max(start);
            let column_chars = text[line_start..start].chars().count();
            let match_chars = text[start..end].chars().count();
            if let Some(last) = result.last_mut()
                && last.line == line
            {
                last.ranges.push(column_chars..column_chars + match_chars);
                continue;
            }
            let full: &str = &text[line_start..line_end];
            // The preview is the line, cut at the preview limit.
            let preview: String = full.chars().take(MAX_PREVIEW_CHARS).collect();
            #[allow(
                clippy::single_range_in_vec_init,
                reason = "one range: the first match of the line"
            )]
            result.push(LineMatch {
                line,
                column: column_chars + 1,
                text: preview,
                ranges: vec![column_chars..column_chars + match_chars],
            });
        }
        for line_match in &mut result {
            let limit = line_match.text.chars().count();
            line_match.ranges.retain(|range| range.start < limit);
            for range in &mut line_match.ranges {
                range.end = range.end.min(limit);
            }
        }
        result
    }
}

/// Moves a (line, line start) pair forward to the line that contains `offset`.
fn advance(text: &str, mut line: usize, mut line_start: usize, offset: usize) -> (usize, usize) {
    let bytes = text.as_bytes();
    let mut index = line_start;
    while index < offset {
        match bytes[index] {
            b'\n' => {
                line += 1;
                line_start = index + 1;
            }
            b'\r' => {
                if bytes.get(index + 1) == Some(&b'\n') {
                    if index + 1 == offset {
                        // The offset is the LF of this CRLF: still on the same line.
                        break;
                    }
                    index += 1;
                }
                line += 1;
                line_start = index + 1;
            }
            _ => {}
        }
        index += 1;
    }
    (line, line_start.min(text.len()))
}

/// The matches of one line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineMatch {
    /// The 1-based line.
    pub line: usize,
    /// The 1-based column (in chars) of the first match in the line.
    pub column: usize,
    /// The text of the line (cut at 300 chars).
    pub text: String,
    /// The matched char ranges in `text`.
    pub ranges: Vec<Range<usize>>,
}

/// The matches in one file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileMatches {
    /// The full path.
    pub path: PathBuf,
    /// The path shown in the results (relative to the project).
    pub display: String,
    /// The lines with matches, in file order.
    pub lines: Vec<LineMatch>,
}

impl FileMatches {
    /// The number of matches in the file.
    pub fn count(&self) -> usize {
        self.lines.iter().map(|line| line.ranges.len()).sum()
    }
}

/// What a running search reports.
#[derive(Debug)]
pub enum SearchEvent {
    /// A file with matches.
    Matches(FileMatches),
    /// The search ended.
    Done {
        /// Files that were searched.
        files: usize,
        /// Whether the match limit stopped the search.
        truncated: bool,
        /// Whether it was cancelled.
        cancelled: bool,
    },
}

/// A running search. Dropping it cancels the search.
pub struct SearchHandle {
    /// The results as they are found.
    pub events: Receiver<SearchEvent>,
    cancel: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl SearchHandle {
    /// Stops the search as soon as possible.
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Release);
    }
}

impl Drop for SearchHandle {
    fn drop(&mut self) {
        self.cancel();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// A file to search with the path to show for it.
#[derive(Debug, Clone)]
pub struct SearchFile {
    /// The full path.
    pub path: PathBuf,
    /// The path shown in the results.
    pub display: String,
}

/// Starts a search over `files` on background threads.
///
/// # Errors
/// Returns an error for an invalid pattern or file mask.
pub fn start_search(
    root: &Path,
    files: Vec<SearchFile>,
    query: &SearchQuery,
) -> Result<SearchHandle, SearchError> {
    if query.text.is_empty() {
        return Err(SearchError::Pattern("the text is empty".to_owned()));
    }
    let compiled = Arc::new(query.compile(root)?);
    let (sender, events) = channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let worker_cancel = Arc::clone(&cancel);
    let files = Arc::new(files);
    let thread = std::thread::Builder::new()
        .name("phpr-search".to_owned())
        .spawn(move || coordinate(&compiled, &files, &sender, &worker_cancel))
        .map_err(|err| SearchError::Pattern(err.to_string()))?;
    Ok(SearchHandle {
        events,
        cancel,
        thread: Some(thread),
    })
}

fn coordinate(
    query: &CompiledQuery,
    files: &[SearchFile],
    sender: &Sender<SearchEvent>,
    cancel: &AtomicBool,
) {
    let threads = std::thread::available_parallelism().map_or(2, |n| n.get().min(8));
    let next = AtomicUsize::new(0);
    let searched = AtomicUsize::new(0);
    let matches = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                loop {
                    if cancel.load(Ordering::Acquire)
                        || matches.load(Ordering::Acquire) >= MAX_MATCHES
                    {
                        return;
                    }
                    let index = next.fetch_add(1, Ordering::AcqRel);
                    let Some(file) = files.get(index) else {
                        return;
                    };
                    if !query.accepts(&file.path) {
                        continue;
                    }
                    searched.fetch_add(1, Ordering::AcqRel);
                    let Some(text) = read_searchable(&file.path) else {
                        continue;
                    };
                    let lines = query.find(&text);
                    if lines.is_empty() {
                        continue;
                    }
                    let found = FileMatches {
                        path: file.path.clone(),
                        display: file.display.clone(),
                        lines,
                    };
                    matches.fetch_add(found.count(), Ordering::AcqRel);
                    if sender.send(SearchEvent::Matches(found)).is_err() {
                        return;
                    }
                }
            });
        }
    });
    let _ = sender.send(SearchEvent::Done {
        files: searched.load(Ordering::Acquire),
        truncated: matches.load(Ordering::Acquire) >= MAX_MATCHES,
        cancelled: cancel.load(Ordering::Acquire),
    });
}

/// The text of a file, or `None` for binary, oversized and unreadable files.
fn read_searchable(path: &Path) -> Option<String> {
    let metadata = std::fs::metadata(path).ok()?;
    if metadata.len() > MAX_FILE_BYTES {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    if bytes[..bytes.len().min(BINARY_PROBE)].contains(&0)
        && !bytes.starts_with(&[0xFF, 0xFE])
        && !bytes.starts_with(&[0xFE, 0xFF])
    {
        return None;
    }
    match String::from_utf8(bytes) {
        Ok(text) => Some(text),
        Err(err) => Some(decode(err.as_bytes()).0),
    }
}

/// Replaces every match in a file on disk (in the file's encoding, atomically). Returns the
/// number of replacements; a file without matches is not written.
///
/// # Errors
/// Returns an error if the file cannot be read or written.
pub fn replace_in_file(
    path: &Path,
    query: &CompiledQuery,
    replacement: &str,
) -> Result<usize, FileError> {
    let loaded = crate::file::read_file(path)?;
    let (text, count) = query.replace_all(&loaded.text, replacement);
    if count > 0 {
        write_file(path, &text, loaded.encoding)?;
    }
    Ok(count)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::time::Duration;

    use super::*;

    fn compile(text: &str) -> CompiledQuery {
        SearchQuery {
            text: text.to_owned(),
            ..SearchQuery::default()
        }
        .compile(Path::new("."))
        .expect("compiles")
    }

    fn query(text: &str, case_sensitive: bool, whole_word: bool, regex: bool) -> CompiledQuery {
        SearchQuery {
            text: text.to_owned(),
            case_sensitive,
            whole_word,
            regex,
            file_mask: String::new(),
        }
        .compile(Path::new("."))
        .expect("compiles")
    }

    #[test]
    fn regex_match_at_the_lf_of_a_crlf_does_not_panic() {
        let found = query("\\n", true, false, true).find("a\r\nb\r\n");
        let lines: Vec<usize> = found.iter().map(|m| m.line).collect();
        assert_eq!(lines, vec![1, 2]);
        assert_eq!(found[0].text, "a");
    }

    #[test]
    fn whole_word_bounds_only_word_character_edges() {
        let count = |needle: &str, text: &str, regex: bool| {
            query(needle, true, true, regex).find(text).len()
        };
        assert_eq!(count("$name", "echo $name;", false), 1);
        assert_eq!(count("$name", "echo ($name)", false), 1);
        assert_eq!(count("$name", "echo $names;", false), 0);
        assert_eq!(count("->name", "$a->name;", false), 1);
        assert_eq!(count("->name", "$a->names;", false), 0);
        assert_eq!(count("name", "a name b", false), 1);
        assert_eq!(count("name", "$names", false), 0);
        assert_eq!(count("na.e", "a name", true), 1);
    }

    #[test]
    fn finds_lines_columns_and_ranges() {
        let text = "<?php\nfoo bar foo\n\n  Foo\n";
        let found = compile("foo").find(text);
        assert_eq!(found.len(), 2);
        assert_eq!((found[0].line, found[0].column), (2, 1));
        assert_eq!(found[0].text, "foo bar foo");
        assert_eq!(found[0].ranges, vec![0..3, 8..11]);
        assert_eq!((found[1].line, found[1].column), (4, 3));
        assert_eq!(found[1].ranges, vec![2..5]);
    }

    #[test]
    fn options_change_what_matches() {
        let text = "Foo foobar foo";
        assert_eq!(
            query("foo", false, false, false).find(text)[0].ranges.len(),
            3
        );
        assert_eq!(
            query("foo", true, false, false).find(text)[0].ranges,
            vec![4..7, 11..14]
        );
        assert_eq!(
            query("foo", false, true, false).find(text)[0].ranges,
            vec![0..3, 11..14]
        );
        assert_eq!(
            query("f.o", false, false, true).find(text)[0].ranges.len(),
            3
        );
        // Without the regex option the text is literal.
        assert!(query("f.o", false, false, false).find(text).is_empty());
    }

    #[test]
    fn line_numbers_handle_all_line_break_kinds() {
        let text = "a\r\nneedle\rb\nneedle";
        let found = compile("needle").find(text);
        assert_eq!(found.iter().map(|m| m.line).collect::<Vec<_>>(), vec![2, 4]);
    }

    #[test]
    fn columns_count_chars_not_bytes() {
        let found = compile("x").find("\u{e9}\u{20ac}x");
        assert_eq!(found[0].column, 3);
        assert_eq!(found[0].ranges, vec![2..3]);
    }

    #[test]
    fn long_lines_are_cut_for_the_preview() {
        let text = format!("{}needle{}", "a".repeat(400), "b".repeat(50));
        let found = compile("needle").find(&text);
        assert_eq!(found[0].text.chars().count(), 300);
        assert!(found[0].ranges.is_empty() || found[0].ranges[0].start < 300);
        let text = format!("needle{}", "b".repeat(500));
        assert_eq!(compile("needle").find(&text)[0].ranges, vec![0..6]);
    }

    #[test]
    fn anchors_work_per_line() {
        let found = query("^use ", true, false, true).find("<?php\nuse A;\nuse B;\nx use C;\n");
        assert_eq!(found.iter().map(|m| m.line).collect::<Vec<_>>(), vec![2, 3]);
    }

    #[test]
    fn replacing_is_literal_or_expands_groups() {
        let (text, count) = compile("a.c").replace_all("a.c abc", "[$0]");
        assert_eq!((text.as_str(), count), ("[$0] abc", 1));
        let regex = query(r"(\w+)@(\w+)", true, false, true);
        let (text, count) = regex.replace_all("me@home you@work", "$2:$1");
        assert_eq!((text.as_str(), count), ("home:me work:you", 2));
        let (text, count) = compile("zzz").replace_all("abc", "x");
        assert_eq!((text.as_str(), count), ("abc", 0));
    }

    #[test]
    fn invalid_patterns_and_masks_are_reported() {
        let bad = SearchQuery {
            text: "(".to_owned(),
            regex: true,
            ..SearchQuery::default()
        };
        assert!(matches!(
            bad.compile(Path::new(".")),
            Err(SearchError::Pattern(_))
        ));
        let bad_mask = SearchQuery {
            text: "x".to_owned(),
            file_mask: "[".to_owned(),
            ..SearchQuery::default()
        };
        assert!(matches!(
            bad_mask.compile(Path::new(".")),
            Err(SearchError::Mask(_))
        ));
    }

    #[test]
    fn file_masks_select_files() {
        let compiled = SearchQuery {
            text: "x".to_owned(),
            file_mask: "*.php, *.js".to_owned(),
            ..SearchQuery::default()
        }
        .compile(Path::new("/p"))
        .expect("compiles");
        assert!(compiled.accepts(Path::new("/p/src/a.php")));
        assert!(compiled.accepts(Path::new("/p/b.js")));
        assert!(!compiled.accepts(Path::new("/p/c.txt")));
        assert!(compile("x").accepts(Path::new("/p/anything")));
    }

    #[test]
    fn a_mask_of_only_exclusions_searches_the_other_files() {
        let compiled = |mask: &str| {
            SearchQuery {
                text: "x".to_owned(),
                file_mask: mask.to_owned(),
                ..SearchQuery::default()
            }
            .compile(Path::new("/p"))
            .expect("compiles")
        };
        let only = compiled("!*.min.js");
        assert!(only.accepts(Path::new("/p/a.php")));
        assert!(!only.accepts(Path::new("/p/a.min.js")));
        let mixed = compiled("*.php, !vendor/**");
        assert!(mixed.accepts(Path::new("/p/src/a.php")));
        assert!(!mixed.accepts(Path::new("/p/vendor/x/a.php")));
        assert!(!mixed.accepts(Path::new("/p/a.js")));
    }

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> TempDir {
            let dir =
                std::env::temp_dir().join(format!("phpr-search-{tag}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).expect("create temp dir");
            TempDir(dir)
        }

        fn file(&self, name: &str, content: &[u8]) -> SearchFile {
            let path = self.0.join(name);
            fs::write(&path, content).expect("write");
            SearchFile {
                path,
                display: name.to_owned(),
            }
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn run(
        dir: &TempDir,
        files: Vec<SearchFile>,
        query: &SearchQuery,
    ) -> (Vec<FileMatches>, usize) {
        let handle = start_search(&dir.0, files, query).expect("starts");
        let mut found = Vec::new();
        loop {
            match handle
                .events
                .recv_timeout(Duration::from_secs(30))
                .expect("event")
            {
                SearchEvent::Matches(file) => found.push(file),
                SearchEvent::Done { files, .. } => {
                    found.sort_by(|a, b| a.display.cmp(&b.display));
                    return (found, files);
                }
            }
        }
    }

    #[test]
    fn searches_files_in_parallel_and_skips_binary_ones() {
        let dir = TempDir::new("run");
        let files = vec![
            dir.file("a.php", b"<?php\n// needle\n"),
            dir.file("b.php", b"nothing here"),
            dir.file("c.txt", b"needle needle\nneedle"),
            dir.file("bin.dat", b"needle\0\0binary"),
            dir.file("latin.txt", b"caf\xe9 needle \xfc"),
        ];
        let query = SearchQuery {
            text: "needle".to_owned(),
            ..SearchQuery::default()
        };
        let (found, searched) = run(&dir, files.clone(), &query);
        let names: Vec<&str> = found.iter().map(|f| f.display.as_str()).collect();
        assert_eq!(names, ["a.php", "c.txt", "latin.txt"]);
        assert_eq!(searched, 5);
        assert_eq!(found[1].count(), 3);
        // The file mask keeps the other files out.
        let masked = SearchQuery {
            file_mask: "*.php".to_owned(),
            ..query
        };
        let (found, searched) = run(&dir, files, &masked);
        assert_eq!(found.len(), 1);
        assert_eq!(searched, 2);
    }

    #[test]
    fn the_match_limit_stops_the_search() {
        let dir = TempDir::new("limit");
        let content = "x\n".repeat(MAX_MATCHES + 500);
        let files: Vec<SearchFile> = (0..20)
            .map(|i| dir.file(&format!("f{i}.txt"), content.as_bytes()))
            .collect();
        let query = SearchQuery {
            text: "x".to_owned(),
            ..SearchQuery::default()
        };
        let handle = start_search(&dir.0, files, &query).expect("starts");
        let mut total = 0;
        let mut truncated = false;
        while let Ok(event) = handle.events.recv_timeout(Duration::from_secs(30)) {
            match event {
                SearchEvent::Matches(file) => total += file.count(),
                SearchEvent::Done { truncated: t, .. } => {
                    truncated = t;
                    break;
                }
            }
        }
        assert!(truncated);
        assert!(total >= MAX_MATCHES);
        assert!(total < 20 * (MAX_MATCHES + 500), "the search stopped early");
    }

    #[test]
    fn dropping_the_handle_cancels() {
        let dir = TempDir::new("cancel");
        let content = "x\n".repeat(1000);
        let files: Vec<SearchFile> = (0..200)
            .map(|i| dir.file(&format!("f{i}.txt"), content.as_bytes()))
            .collect();
        let query = SearchQuery {
            text: "y".to_owned(),
            ..SearchQuery::default()
        };
        let handle = start_search(&dir.0, files, &query).expect("starts");
        drop(handle);
    }

    #[test]
    fn replacing_in_a_file_keeps_encoding_and_line_endings() {
        let dir = TempDir::new("replace");
        let file = dir.file("a.txt", b"caf\xe9 old\r\nold\r\n");
        let compiled = compile("old");
        assert_eq!(
            replace_in_file(&file.path, &compiled, "new").expect("replace"),
            2
        );
        assert_eq!(
            fs::read(&file.path).expect("read"),
            b"caf\xe9 new\r\nnew\r\n"
        );
        // No matches: the file is not touched.
        assert_eq!(
            replace_in_file(&file.path, &compile("zzz"), "x").expect("replace"),
            0
        );
    }
}
