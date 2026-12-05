//! Property-based tests for the buffer and the document.

use phpr_editor::{
    Buffer, CommentLanguage, Document, EditError, Folds, GridPoint, IndentStyle, Movement, Rows,
    Selection, Selections,
};
use proptest::prelude::*;

/// Text over a small alphabet that exercises multi-byte chars and all line break kinds.
fn text() -> impl Strategy<Value = String> {
    proptest::collection::vec(
        prop_oneof![
            Just('a'),
            Just('b'),
            Just(' '),
            Just('\n'),
            Just('\r'),
            Just('ä'),
            Just('😀'),
        ],
        0..60,
    )
    .prop_map(|chars| chars.into_iter().collect())
}

/// A replacement expressed as relative positions, so it is valid for any buffer length.
#[derive(Debug, Clone)]
struct Replacement {
    start: usize,
    len: usize,
    text: String,
}

fn replacement() -> impl Strategy<Value = Replacement> {
    (0usize..100, 0usize..20, text()).prop_map(|(start, len, text)| Replacement {
        start,
        len,
        text,
    })
}

proptest! {
    /// The rope-backed buffer behaves like a `Vec<char>` model under arbitrary replacements.
    #[test]
    fn buffer_matches_char_vector_model(initial in text(), ops in proptest::collection::vec(replacement(), 0..20)) {
        let mut buffer = Buffer::from_text(&initial);
        let mut model: Vec<char> = initial.chars().collect();
        for op in ops {
            let start = op.start.min(model.len());
            let end = (start + op.len).min(model.len());
            buffer.replace(start..end, &op.text).unwrap();
            model.splice(start..end, op.text.chars());
            prop_assert_eq!(buffer.text(), model.iter().collect::<String>());
            prop_assert_eq!(buffer.len_chars(), model.len());
        }
    }

    /// Line ranges tile the text: every line starts after the previous line's break, and no
    /// range contains a line break.
    #[test]
    fn line_ranges_never_contain_breaks(initial in text()) {
        let buffer = Buffer::from_text(&initial);
        let mut previous_end = 0;
        for line in 0..buffer.len_lines() {
            let range = buffer.line_range(line).unwrap();
            prop_assert!(range.start >= previous_end);
            let content = buffer.slice(range.clone()).unwrap();
            prop_assert!(!content.contains(['\n', '\r']));
            previous_end = range.end;
        }
    }

    /// Offsets and positions round-trip for offsets that are not inside a `\r\n` pair.
    #[test]
    fn position_round_trip(initial in text()) {
        let buffer = Buffer::from_text(&initial);
        let chars: Vec<char> = initial.chars().collect();
        for offset in 0..=buffer.len_chars() {
            let inside_crlf = offset > 0 && offset < chars.len() && chars[offset - 1] == '\r' && chars[offset] == '\n';
            if inside_crlf {
                continue;
            }
            let position = buffer.offset_to_position(offset).unwrap();
            prop_assert_eq!(buffer.position_to_offset(position).unwrap(), offset);
        }
    }
}

#[derive(Debug, Clone)]
enum Op {
    Insert(String),
    Newline,
    Backspace,
    Delete,
    Caret(Vec<usize>),
    Select(usize, usize),
    Replace(Vec<Replacement>),
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        text().prop_map(Op::Insert),
        Just(Op::Newline),
        Just(Op::Backspace),
        Just(Op::Delete),
        proptest::collection::vec(0usize..80, 1..4).prop_map(Op::Caret),
        (0usize..80, 0usize..80).prop_map(|(a, b)| Op::Select(a, b)),
        proptest::collection::vec(replacement(), 1..3).prop_map(Op::Replace),
    ]
}

fn apply(doc: &mut Document, op: &Op) -> Result<(), EditError> {
    match op {
        Op::Insert(text) => doc.insert_text(text),
        Op::Newline => doc.insert_newline(),
        Op::Backspace => doc.delete_backward(),
        Op::Delete => doc.delete_forward(),
        Op::Caret(offsets) => {
            doc.set_selections(Selections::carets(offsets.iter().copied()));
            Ok(())
        }
        Op::Select(a, b) => {
            doc.set_selections(Selections::single(Selection::new(*a, *b)));
            Ok(())
        }
        Op::Replace(replacements) => {
            // Build non-overlapping ranges by walking forward through the text.
            let len = doc.buffer().len_chars();
            let mut cursor = 0;
            let mut edits = Vec::new();
            for r in replacements {
                let start = (cursor + r.start % 8).min(len);
                let end = (start + r.len % 4).min(len);
                edits.push((start..end, r.text.clone()));
                cursor = end;
            }
            doc.replace_ranges(edits)
        }
    }
}

proptest! {
    /// Undoing every step restores the initial text, redoing every step restores the final text,
    /// and the selections always stay valid.
    #[test]
    fn undo_redo_round_trip(initial in text(), ops in proptest::collection::vec(op(), 0..25)) {
        let mut doc = Document::from_text(&initial);
        let mut states = vec![doc.buffer().text()];
        for op in &ops {
            apply(&mut doc, op).unwrap();
            let len = doc.buffer().len_chars();
            for s in doc.selections().iter() {
                prop_assert!(s.anchor <= len && s.head <= len);
            }
            let sels = doc.selections().as_slice();
            for pair in sels.windows(2) {
                prop_assert!(pair[0].end() <= pair[1].start(), "selections sorted and disjoint");
            }
            if states.last() != Some(&doc.buffer().text()) {
                states.push(doc.buffer().text());
            }
        }
        let final_text = doc.buffer().text();

        while doc.undo().unwrap() {}
        prop_assert_eq!(doc.buffer().text(), initial);
        while doc.redo().unwrap() {}
        prop_assert_eq!(doc.buffer().text(), final_text);
    }

    /// Every single undo step moves to an earlier text state that actually occurred.
    #[test]
    fn each_undo_step_returns_to_a_previous_state(initial in text(), ops in proptest::collection::vec(op(), 0..25)) {
        let mut doc = Document::from_text(&initial);
        let mut seen = vec![doc.buffer().text()];
        for op in &ops {
            apply(&mut doc, op).unwrap();
            seen.push(doc.buffer().text());
        }
        while doc.undo().unwrap() {
            prop_assert!(seen.contains(&doc.buffer().text()));
        }
    }
}

proptest! {
    /// Replaying the recorded byte changes on a copy of the text reproduces the document text, for
    /// typing, replacing, undo and redo with multi-byte chars. This is how the syntax worker stays
    /// in sync with the editor.
    #[test]
    fn recorded_changes_replay_to_the_document_text(
        initial in text(),
        ops in proptest::collection::vec((replacement(), 0u8..4), 0..15),
    ) {
        let mut doc = Document::from_text(&initial);
        doc.track_changes();
        let mut mirror = initial.clone();
        for (op, kind) in ops {
            let len = doc.buffer().len_chars();
            let start = op.start.min(len);
            let end = (start + op.len).min(len);
            match kind {
                0 => { doc.replace_ranges(vec![(start..end, op.text.clone())]).unwrap(); }
                1 => { doc.set_selections(Selections::caret(start)); doc.insert_text(&op.text).unwrap(); }
                2 => { doc.undo().unwrap(); }
                _ => { doc.redo().unwrap(); }
            }
            for change in doc.take_changes() {
                match change {
                    phpr_editor::TextChange::Replace { start, end, text, .. } => {
                        mirror.replace_range(start..end, &text);
                    }
                    phpr_editor::TextChange::Reset => mirror = doc.buffer().text(),
                }
            }
            prop_assert_eq!(&mirror, &doc.buffer().text());
        }
    }
}

proptest! {
    /// Every movement ends inside the document, moves in its direction and never splits a CRLF;
    /// extending a selection grows it until the document is selected.
    #[test]
    fn movements_and_extensions_stay_consistent(initial in text(), at in 0usize..80) {
        let mut doc = Document::from_text(&initial);
        let len = doc.buffer().len_chars();
        let start = at.min(len);
        let splits_crlf = |doc: &Document, offset: usize| {
            offset > 0
                && doc.buffer().char_at(offset - 1) == Some('\r')
                && doc.buffer().char_at(offset) == Some('\n')
        };
        prop_assume!(!splits_crlf(&doc, start));
        for (movement, forward) in [
            (Movement::Left, false),
            (Movement::Right, true),
            (Movement::WordLeft, false),
            (Movement::WordRight, true),
        ] {
            doc.set_selections(Selections::caret(start));
            doc.move_selections(movement, false, &mut None).unwrap();
            let head = doc.selections().primary().head;
            prop_assert!(head <= len);
            prop_assert!(!splits_crlf(&doc, head), "{movement:?} split a CRLF at {head}");
            if (forward && start < len) || (!forward && start > 0) {
                prop_assert!(if forward { head > start } else { head < start }, "{movement:?}");
            }
        }
        let mut selection = Selection::caret(start);
        let mut steps = 0;
        while let Some(next) = doc.extended(selection).unwrap() {
            prop_assert!(next.start() <= selection.start() && next.end() >= selection.end());
            prop_assert!(next.end() - next.start() > selection.end() - selection.start());
            selection = next;
            steps += 1;
            prop_assert!(steps <= len + 4);
        }
        prop_assert_eq!(selection.end() - selection.start(), len);
    }
}

proptest! {
    /// Line and comment actions work with any carets and each is undone in one step.
    #[test]
    fn line_actions_are_one_undo_step(
        initial in text(),
        carets in proptest::collection::vec((0usize..60, 0usize..60), 1..4),
        action in 0usize..11,
    ) {
        let mut document = Document::from_text(&initial);
        // Half of them are plain carets.
        let items = carets
            .iter()
            .map(|&(a, b)| Selection::new(if a % 2 == 0 { b } else { a }, b))
            .collect();
        document.set_selections(Selections::new(items, 0));
        match action {
            0 => document.duplicate(),
            1 => document.delete_lines(),
            2 => document.move_lines(false),
            3 => document.move_lines(true),
            4 => document.join_lines(),
            5 => document.split_line(),
            6 => document.start_new_line("    "),
            7 => document.toggle_case(),
            8 => document.toggle_line_comment(CommentLanguage::Php),
            9 => document.toggle_line_comment(CommentLanguage::Html),
            _ => document.toggle_block_comment(CommentLanguage::Php),
        }
        .unwrap();
        let len = document.buffer().len_chars();
        prop_assert!(document.selections().iter().all(|s| s.end() <= len));
        if document.history().can_undo() {
            document.undo().unwrap();
            prop_assert!(!document.history().can_undo());
        }
        prop_assert_eq!(document.buffer().text(), initial);
    }

    /// Moving a line down and up again restores the text.
    #[test]
    fn moving_down_and_up_is_the_identity(initial in "[ab
]{0,30}", at in 0usize..30) {
        let mut document = Document::from_text(&initial);
        document.set_selections(Selections::caret(at));
        let line = document.primary_lines().unwrap().first;
        if line + 1 < document.buffer().len_lines() {
            document.move_lines(true).unwrap();
            document.move_lines(false).unwrap();
            prop_assert_eq!(document.buffer().text(), initial);
        }
    }
}

proptest! {
    /// Any sequence of keys keeps the selections inside the text and can be undone completely.
    #[test]
    fn smart_typing_can_always_be_undone(
        initial in text(),
        carets in proptest::collection::vec((0usize..60, 0usize..60), 1..4),
        keys in proptest::collection::vec(0usize..14, 1..12),
    ) {
        let mut document = Document::from_text(&initial);
        let items = carets
            .iter()
            .map(|&(a, b)| Selection::new(if a % 2 == 0 { b } else { a }, b))
            .collect();
        document.set_selections(Selections::new(items, 0));
        let (language, style) = (CommentLanguage::CStyle, IndentStyle::default());
        for key in keys {
            match key {
                0 => document.smart_enter(language, style),
                1 => document.smart_backspace(language, style),
                2 => document.tab(style),
                3 => document.unindent_lines(style),
                _ => {
                    let typed = ['(', ')', '{', '}', '[', ']', '\'', '"', 'a', ' '];
                    document.type_char(typed[key - 4], language)
                }
            }
            .unwrap();
            let len = document.buffer().len_chars();
            prop_assert!(document.selections().iter().all(|s| s.end() <= len));
        }
        while document.undo().unwrap() {}
        prop_assert_eq!(document.buffer().text(), initial);
    }
}

proptest! {
    /// Caret actions and pasting keep the selections valid and sorted.
    #[test]
    fn caret_actions_keep_selections_valid(
        initial in text(),
        ops in proptest::collection::vec((0usize..7, 0usize..20, 0usize..20), 1..12),
    ) {
        let mut document = Document::from_text(&initial);
        for (op, a, b) in ops {
            let len = document.buffer().len_chars();
            match op {
                0 => document.toggle_caret_at(a.min(len)),
                1 => document
                    .select_column(
                        GridPoint { line: a, column: b },
                        GridPoint { line: b, column: a },
                        None,
                    )
                    .unwrap(),
                2 => document.add_carets_to_line_ends().unwrap(),
                3 => document.select_next_occurrence().unwrap(),
                4 => document.unselect_occurrence(),
                5 => document.select_all_occurrences().unwrap(),
                _ => document.paste("x
y").unwrap(),
            }
            let len = document.buffer().len_chars();
            let items = document.selections().as_slice();
            prop_assert!(items.iter().all(|s| s.end() <= len));
            prop_assert!(items.windows(2).all(|w| w[0].end() <= w[1].start()));
        }
        while document.undo().unwrap() {}
        prop_assert_eq!(document.buffer().text(), initial);
    }
}

proptest! {
    /// Every char of a wrapped document is in exactly the row that `row_of` names.
    #[test]
    fn wrapped_rows_cover_every_char(initial in text(), width in 1usize..12) {
        let buffer = Buffer::from_text(&initial);
        let rows = Rows::new(&buffer, &Folds::default(), Some(width), 4);
        let mut expected = (0, 0);
        for row in 0..rows.len() {
            let span = rows.span(&buffer, row);
            prop_assert_eq!((span.line, span.start), expected);
            prop_assert!(span.end >= span.start);
            prop_assert_eq!(rows.row_of(span.line, span.start), row);
            expected = if span.last {
                prop_assert_eq!(span.end, buffer.line_len(span.line).unwrap());
                (span.line + 1, 0)
            } else {
                (span.line, span.end)
            };
        }
        prop_assert_eq!(expected, (buffer.len_lines(), 0));
    }
}
