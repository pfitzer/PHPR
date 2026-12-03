//! Property tests for the file name matcher.

use phpr_project::Pattern;
use proptest::prelude::*;

fn name() -> impl Strategy<Value = String> {
    proptest::collection::vec(
        prop_oneof![
            proptest::char::range('a', 'z'),
            proptest::char::range('A', 'Z'),
            Just('_'),
            Just('.'),
            Just('0'),
            Just('\u{fc}'),
        ],
        1..40,
    )
    .prop_map(|chars| chars.into_iter().collect())
}

proptest! {
    /// Every subsequence of a name matches it, and the reported positions are increasing and point
    /// at the matched chars.
    #[test]
    fn subsequences_match_with_valid_positions(name in name(), mask in proptest::collection::vec(any::<bool>(), 1..40)) {
        let chars: Vec<char> = name.chars().collect();
        let query: String = chars
            .iter()
            .zip(mask.iter().cycle())
            .filter(|(_, keep)| **keep)
            .map(|(c, _)| *c)
            .collect();
        prop_assume!(!query.is_empty());
        let matched = Pattern::parse(&query).matches("", &name).expect("a subsequence matches");
        prop_assert_eq!(matched.positions.len(), query.chars().count());
        prop_assert!(matched.positions.windows(2).all(|w| w[0] < w[1]));
        for (position, wanted) in matched.positions.iter().zip(query.chars()) {
            let found = chars[*position];
            prop_assert!(found.to_lowercase().eq(wanted.to_lowercase()), "{found} vs {wanted}");
        }
    }

    /// The matcher never panics, whatever the query and the name.
    #[test]
    fn arbitrary_input_never_panics(query in r"\PC{0,30}", directory in r"\PC{0,30}", name in r"\PC{0,60}") {
        let _ = Pattern::parse(&query).matches(&directory, &name);
    }

    /// A query that contains a char the name lacks does not match.
    #[test]
    fn missing_chars_do_not_match(name in "[a-y]{1,30}") {
        prop_assert!(Pattern::parse("z").matches("", &name).is_none());
    }
}
