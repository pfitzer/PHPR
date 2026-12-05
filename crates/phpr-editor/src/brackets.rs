//! The bracket that belongs to the one at the caret.

use crate::Document;
use crate::comment::{CommentLanguage, scan};

const PAIRS: [(char, char); 3] = [('(', ')'), ('[', ']'), ('{', '}')];

/// The offset of the partner of the bracket at `at`, if it is one in code and has one.
fn partner(chars: &[char], is_code: impl Fn(usize) -> bool, at: usize) -> Option<usize> {
    let c = *chars.get(at)?;
    let (open, close) = PAIRS.into_iter().find(|p| p.0 == c || p.1 == c)?;
    if !is_code(at) {
        return None;
    }
    let forward = c == open;
    let indices: Box<dyn Iterator<Item = usize>> = if forward {
        Box::new(at + 1..chars.len())
    } else {
        Box::new((0..at).rev())
    };
    let mut depth = 0usize;
    for index in indices {
        let other = chars[index];
        if (other != open && other != close) || !is_code(index) {
            continue;
        }
        if other == c {
            depth += 1;
        } else if depth == 0 {
            return Some(index);
        } else {
            depth -= 1;
        }
    }
    None
}

impl Document {
    /// The offsets of the bracket pair next to the primary caret: the bracket in front of the
    /// caret if it closes one, else the one behind it. `None` with a selection.
    #[must_use]
    pub fn matching_brackets(&self, language: CommentLanguage) -> Option<(usize, usize)> {
        let selection = self.selections().primary();
        if !selection.is_empty() {
            return None;
        }
        let at = selection.head;
        let buffer = self.buffer();
        let before = at.checked_sub(1);
        // Scan only next to a bracket.
        let near = [Some(at), before].into_iter().flatten().any(|i| {
            buffer
                .char_at(i)
                .is_some_and(|c| PAIRS.iter().any(|p| p.0 == c || p.1 == c))
        });
        if !near {
            return None;
        }
        let chars: Vec<char> = buffer.text().chars().collect();
        let found = scan(&chars, language);
        let closes = |i: &usize| PAIRS.iter().any(|p| Some(p.1) == chars.get(*i).copied());
        [before.filter(closes), Some(at), before]
            .into_iter()
            .flatten()
            .find_map(|i| {
                let other = partner(&chars, |index| found.is_code(index), i)?;
                Some((i.min(other), i.max(other)))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lines::tests::doc;

    fn pair(marked: &str) -> Option<(usize, usize)> {
        doc(marked).matching_brackets(CommentLanguage::CStyle)
    }

    #[test]
    fn finds_the_partner_next_to_the_caret() {
        assert_eq!(pair("|(a[1])"), Some((0, 5)));
        assert_eq!(pair("(a[1])|"), Some((0, 5)));
        assert_eq!(pair("(a[|1])"), Some((2, 4)));
        assert_eq!(pair("{ ')' |}"), Some((0, 6)));
        assert_eq!(pair("(|"), None);
        assert_eq!(pair("a|b"), None);
        assert_eq!(pair("// (|)"), None);
        assert_eq!(pair("«()»"), None);
    }
}
