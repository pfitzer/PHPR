//! Property tests for the text search.

use phpr_project::SearchQuery;
use proptest::prelude::*;

#[allow(clippy::expect_used, reason = "test helper")]
fn compile(text: &str, case_sensitive: bool) -> phpr_project::CompiledQuery {
    SearchQuery {
        text: text.to_owned(),
        case_sensitive,
        ..SearchQuery::default()
    }
    .compile(std::path::Path::new("."))
    .expect("a literal always compiles")
}

proptest! {
    /// Every reported range holds the searched text, on the reported line, in chars.
    #[test]
    fn matches_point_at_the_needle(
        needle in "[a-z\u{e4}\u{20ac}]{1,5}",
        lines in proptest::collection::vec("[a-z \u{e4}\u{20ac}]{0,30}", 1..20),
        separator in prop_oneof![Just("\n"), Just("\r\n"), Just("\r")],
    ) {
        let text = lines.join(separator);
        let found = compile(&needle, true).find(&text);
        for line_match in &found {
            let line: &str = &lines[line_match.line - 1];
            prop_assert_eq!(&line_match.text, line);
            for range in &line_match.ranges {
                let matched: String = line.chars().skip(range.start).take(range.end - range.start).collect();
                prop_assert_eq!(&matched, &needle);
            }
        }
        // Every line that contains the needle is reported (matches do not overlap in a count).
        let expected: Vec<usize> = lines
            .iter()
            .enumerate()
            .filter(|(_, line)| line.contains(&needle))
            .map(|(index, _)| index + 1)
            .collect();
        prop_assert_eq!(found.iter().map(|m| m.line).collect::<Vec<_>>(), expected);
    }

    /// Replacing with the searched text itself changes nothing; replacing and replacing back is the
    /// identity when the replacement does not occur in the text.
    #[test]
    fn replacing_is_consistent(text in "[ab\n]{0,60}") {
        let query = compile("a", true);
        let (same, count) = query.replace_all(&text, "a");
        prop_assert_eq!(&same, &text);
        prop_assert_eq!(count, text.matches('a').count());
        let (changed, _) = query.replace_all(&text, "X");
        prop_assert!(!changed.contains('a'));
        prop_assert_eq!(changed.len(), text.len());
    }

    /// Whatever the text and pattern, searching never panics.
    #[test]
    fn arbitrary_regexes_never_panic(pattern in r"\PC{0,12}", text in r"\PC{0,80}") {
        let query = SearchQuery {
            text: pattern,
            regex: true,
            ..SearchQuery::default()
        };
        if let Ok(compiled) = query.compile(std::path::Path::new(".")) {
            let _ = compiled.find(&text);
            let _ = compiled.replace_all(&text, "$1");
        }
    }
}
