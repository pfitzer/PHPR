//! Fuzzy matching of file names, in the spirit of PhpStorm's "Go to File".
//!
//! A query matches a file name when its characters occur in the name in order (case-insensitive).
//! Matches that start at the beginning of the name or of a word (after `_`, `-`, `.`, a space or at
//! a camel hump or digit) and matches of consecutive characters score higher. A query with
//! separators (`app/models/User`) matches the last part against the file name and the other parts
//! against directory names in order. `:12` or `:12:5` at the end is a line and column, not part of
//! the match.

/// Scores that make up a match; only their relation matters.
const START_OF_NAME: i32 = 18;
const WORD_START: i32 = 12;
const CONSECUTIVE: i32 = 9;
const SAME_CASE: i32 = 1;
const GAP_PENALTY: i32 = 1;
const MAX_GAP_PENALTY: i32 = 6;
const EXACT_NAME: i32 = 120;
const NAME_PREFIX: i32 = 40;
const DIRECTORY_PART: i32 = 6;

/// Names longer than this are matched greedily instead of optimally.
const MAX_OPTIMAL_NAME: usize = 96;

/// A parsed query.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pattern {
    name: Vec<char>,
    name_lower: Vec<char>,
    directories: Vec<Vec<char>>,
    /// The line from a `:line` suffix (1-based as typed).
    pub line: Option<usize>,
    /// The column from a `:line:column` suffix (1-based as typed).
    pub column: Option<usize>,
}

/// The result of matching a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Match {
    /// Higher is better.
    pub score: i32,
    /// Char positions in the file name that the query matched (for highlighting).
    pub positions: Vec<usize>,
}

impl Pattern {
    /// Parses a query: an optional `:line[:column]` suffix, directory parts separated by `/` or
    /// `\`, and the name part. Whitespace around the query is ignored.
    pub fn parse(query: &str) -> Pattern {
        let query = query.trim();
        let (text, line, column) = split_position(query);
        let mut parts: Vec<&str> = text.split(['/', '\\']).collect();
        let name = parts.pop().unwrap_or("");
        let directories = parts
            .into_iter()
            .filter(|part| !part.is_empty())
            .map(|part| part.chars().collect())
            .collect();
        Pattern {
            name_lower: name.chars().flat_map(char::to_lowercase).collect(),
            name: name.chars().collect(),
            directories,
            line,
            column,
        }
    }

    /// The part of the query that is matched against the name (without directories and
    /// position).
    pub fn name_text(&self) -> String {
        self.name.iter().collect()
    }

    /// Whether the query has nothing to match (empty, or only a position).
    pub fn is_empty(&self) -> bool {
        self.name.is_empty() && self.directories.is_empty()
    }

    /// Matches a file given its directory (relative to the project, `/`-separated, may be empty)
    /// and its name. Returns `None` if the file does not match.
    pub fn matches(&self, directory: &str, name: &str) -> Option<Match> {
        let directory_score = self.match_directories(directory)?;
        if self.name.is_empty() {
            return Some(Match {
                score: directory_score,
                positions: Vec::new(),
            });
        }
        // Rule out most files without allocating.
        if !is_subsequence_of(&self.name_lower, name.chars().flat_map(char::to_lowercase)) {
            return None;
        }
        let text: Vec<char> = name.chars().collect();
        let lower: Vec<char> = name.chars().flat_map(char::to_lowercase).collect();
        if lower.len() != text.len() {
            // Characters whose lowercase has another length: compare as written.
            return self.match_name(&text, &text, directory_score);
        }
        self.match_name(&text, &lower, directory_score)
    }

    fn match_directories(&self, directory: &str) -> Option<i32> {
        if self.directories.is_empty() {
            return Some(0);
        }
        let mut components = directory.split('/').filter(|c| !c.is_empty());
        let mut score = 0;
        for fragment in &self.directories {
            let fragment_lower: Vec<char> =
                fragment.iter().flat_map(|c| c.to_lowercase()).collect();
            let found = components.by_ref().any(|component| {
                is_subsequence_of(
                    &fragment_lower,
                    component.chars().flat_map(char::to_lowercase),
                )
            });
            if !found {
                return None;
            }
            score += DIRECTORY_PART;
        }
        Some(score)
    }

    fn match_name(&self, text: &[char], lower: &[char], base: i32) -> Option<Match> {
        let (mut score, positions) = if text.len() <= MAX_OPTIMAL_NAME {
            best_alignment(&self.name, &self.name_lower, text, lower)?
        } else {
            greedy_alignment(&self.name, &self.name_lower, text, lower)?
        };
        if lower == self.name_lower.as_slice() {
            score += EXACT_NAME;
        } else if lower.starts_with(&self.name_lower) {
            score += NAME_PREFIX;
        }
        // Among equal matches the shorter name is the closer one.
        score -= i32::try_from(text.len() / 4).unwrap_or(0);
        Some(Match {
            score: score + base,
            positions,
        })
    }
}

/// Splits `text:12:5` into the text and the position.
fn split_position(query: &str) -> (&str, Option<usize>, Option<usize>) {
    let number = |s: &str| {
        (!s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
            .then(|| s.parse().ok())
            .flatten()
    };
    if let Some((rest, last)) = query.rsplit_once(':') {
        if let Some((text, middle)) = rest.rsplit_once(':')
            && let (Some(line), Some(column)) = (number(middle), number(last))
        {
            return (text, Some(line), Some(column));
        }
        if let Some(line) = number(last) {
            return (rest, Some(line), None);
        }
        if last.is_empty() {
            // "name:" while the number is still being typed.
            return (rest, None, None);
        }
    }
    (query, None, None)
}

fn is_subsequence_of(pattern: &[char], text: impl Iterator<Item = char>) -> bool {
    let mut wanted = pattern.iter();
    let mut current = wanted.next();
    for c in text {
        match current {
            Some(w) if *w == c => current = wanted.next(),
            Some(_) => {}
            None => break,
        }
    }
    current.is_none()
}

/// Whether the char at `index` starts a word: the first char, after a separator, a capital after a
/// lowercase letter (camel hump), or a digit after a letter.
fn is_word_start(text: &[char], index: usize) -> bool {
    if index == 0 {
        return true;
    }
    let previous = text[index - 1];
    let current = text[index];
    !previous.is_alphanumeric()
        || (previous.is_lowercase() && current.is_uppercase())
        || (previous.is_alphabetic() && current.is_ascii_digit())
}

/// The bonus for matching text char `j` as pattern char `i`.
fn char_score(pattern: &[char], text: &[char], i: usize, j: usize) -> i32 {
    let mut score = 1;
    if j == 0 {
        score += START_OF_NAME;
    } else if is_word_start(text, j) {
        score += WORD_START;
    }
    if pattern[i] == text[j] {
        score += SAME_CASE;
    }
    score
}

/// The best way to place the pattern chars in the text: dynamic programming over (pattern char,
/// text position), O(pattern * text^2) for names up to [`MAX_OPTIMAL_NAME`] chars.
fn best_alignment(
    pattern: &[char],
    pattern_lower: &[char],
    text: &[char],
    lower: &[char],
) -> Option<(i32, Vec<usize>)> {
    let m = pattern_lower.len();
    let n = lower.len();
    if m > n {
        return None;
    }
    const NONE: i32 = i32::MIN;
    // best[i][j]: the best score with pattern char i matched at text position j.
    let mut best = vec![vec![NONE; n]; m];
    let mut from = vec![vec![usize::MAX; n]; m];
    for j in 0..n {
        if lower[j] == pattern_lower[0] {
            best[0][j] = char_score(pattern, text, 0, j) - gap(j);
        }
    }
    for i in 1..m {
        for j in i..n {
            if lower[j] != pattern_lower[i] {
                continue;
            }
            let here = char_score(pattern, text, i, j);
            for k in (i - 1)..j {
                if best[i - 1][k] == NONE {
                    continue;
                }
                let step = if k + 1 == j {
                    CONSECUTIVE
                } else {
                    -gap(j - k - 1)
                };
                let total = best[i - 1][k] + here + step;
                if total > best[i][j] {
                    best[i][j] = total;
                    from[i][j] = k;
                }
            }
        }
    }
    let (end, score) = (0..n)
        .filter(|&j| best[m - 1][j] != NONE)
        .map(|j| (j, best[m - 1][j]))
        .max_by_key(|&(j, score)| (score, std::cmp::Reverse(j)))?;
    let mut positions = vec![0; m];
    let mut j = end;
    for i in (0..m).rev() {
        positions[i] = j;
        j = from[i][j];
    }
    Some((score, positions))
}

fn gap(skipped: usize) -> i32 {
    (i32::try_from(skipped).unwrap_or(i32::MAX) * GAP_PENALTY).min(MAX_GAP_PENALTY)
}

/// A fast, not always optimal placement for very long names: each pattern char takes the next
/// occurrence, preferring a word start within the next few chars.
fn greedy_alignment(
    pattern: &[char],
    pattern_lower: &[char],
    text: &[char],
    lower: &[char],
) -> Option<(i32, Vec<usize>)> {
    let mut positions = Vec::with_capacity(pattern_lower.len());
    let mut score = 0;
    let mut next = 0;
    for (i, wanted) in pattern_lower.iter().enumerate() {
        let first = (next..lower.len()).find(|&j| lower[j] == *wanted)?;
        let j = (first..lower.len().min(first + 8))
            .find(|&j| lower[j] == *wanted && is_word_start(text, j))
            .unwrap_or(first);
        score += char_score(pattern, text, i, j);
        if let Some(&previous) = positions.last() {
            score += if j == previous + 1 {
                CONSECUTIVE
            } else {
                -gap(j - previous - 1)
            };
        }
        positions.push(j);
        next = j + 1;
    }
    Some((score, positions))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn score(query: &str, directory: &str, name: &str) -> Option<i32> {
        Pattern::parse(query)
            .matches(directory, name)
            .map(|m| m.score)
    }

    fn better(query: &str, a: &str, b: &str) -> bool {
        match (score(query, "", a), score(query, "", b)) {
            (Some(a), Some(b)) => a > b,
            (Some(_), None) => true,
            _ => false,
        }
    }

    #[test]
    fn subsequences_match_case_insensitively() {
        assert!(score("usrctl", "", "UserController.php").is_some());
        assert!(score("USRCTL", "", "usercontroller.php").is_some());
        assert!(score("uc", "", "UserController.php").is_some());
        assert!(score("xyz", "", "UserController.php").is_none());
        assert!(
            score("conu", "", "UserController.php").is_none(),
            "order matters"
        );
        assert!(Pattern::parse("").is_empty());
    }

    #[test]
    fn word_starts_beat_scattered_matches() {
        // Camel humps.
        assert!(better("uc", "UserController.php", "unicode.php"));
        assert!(better("fb", "FooBar.php", "fab.php"));
        // Separators.
        assert!(better("ab", "alpha_beta.php", "cabal.php"));
        // The start of the name beats the middle.
        assert!(better("ind", "index.php", "reindex.php"));
    }

    #[test]
    fn exact_and_prefix_matches_come_first() {
        assert!(better("user", "User.php", "UserController.php"));
        assert!(better("user", "UserController.php", "SuperUser.php"));
        assert!(better("user.php", "User.php", "UserTest.php"));
    }

    #[test]
    fn consecutive_chars_beat_gaps() {
        assert!(better("abc", "abc.txt", "a_b_c.txt"));
        assert!(better("test", "test_file.php", "t_e_s_t.php"));
    }

    #[test]
    fn matching_positions_are_reported_for_highlighting() {
        let m = Pattern::parse("uc")
            .matches("", "UserController.php")
            .expect("match");
        assert_eq!(m.positions, vec![0, 4]);
        let m = Pattern::parse("index")
            .matches("", "reindex.php")
            .expect("match");
        assert_eq!(m.positions, vec![2, 3, 4, 5, 6]);
    }

    #[test]
    fn directory_parts_must_match_in_order() {
        assert!(score("app/models/user", "app/models", "User.php").is_some());
        assert!(score("a/m/user", "app/models", "User.php").is_some());
        assert!(score("models/app/user", "app/models", "User.php").is_none());
        assert!(score("src/user", "app/models", "User.php").is_none());
        assert!(score("models/", "app/models", "User.php").is_some());
        assert!(score("app\\models\\user", "app/models", "User.php").is_some());
    }

    #[test]
    fn line_and_column_are_not_part_of_the_match() {
        let p = Pattern::parse("user:42");
        assert_eq!((p.line, p.column), (Some(42), None));
        assert!(p.matches("", "User.php").is_some());
        let p = Pattern::parse("user:42:7");
        assert_eq!((p.line, p.column), (Some(42), Some(7)));
        let p = Pattern::parse("user:");
        assert_eq!((p.line, p.column), (None, None));
        assert!(p.matches("", "User.php").is_some());
        let p = Pattern::parse("a:b");
        assert_eq!(p.line, None);
        assert!(Pattern::parse(":12").is_empty());
    }

    #[test]
    fn multibyte_names_are_handled() {
        assert!(score("\u{fc}b", "", "\u{dc}berblick.php").is_some());
        assert!(score("ber", "", "\u{dc}berblick.php").is_some());
    }

    #[test]
    fn very_long_names_use_the_greedy_path() {
        let name = format!("{}target.php", "x".repeat(200));
        let m = Pattern::parse("tgt").matches("", &name).expect("match");
        assert_eq!(m.positions.len(), 3);
        assert!(Pattern::parse("zzz").matches("", &name).is_none());
    }

    #[test]
    fn shorter_names_win_ties() {
        assert!(better("a", "a.php", "abcdefghijklmnop.php"));
    }
}
