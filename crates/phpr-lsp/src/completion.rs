//! `textDocument/completion`: the items of an answer, ready to be listed and inserted.
//!
//! `phpantom_lsp` sends snippets (`name($1)$0`) although the client says it does not support
//! them, so snippet syntax is turned into plain text and a caret position here.

use serde_json::Value;

/// A position as the protocol has it: zero-based line and UTF-16 column.
pub type ProtocolPosition = (u32, u32);

/// A replacement the server asks for in addition to the inserted text (an import).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdditionalEdit {
    /// Start of the replaced range.
    pub start: ProtocolPosition,
    /// End of the replaced range.
    pub end: ProtocolPosition,
    /// The new text.
    pub text: String,
}

/// One suggestion.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompletionItem {
    /// The text shown in the list.
    pub label: String,
    /// The type or return type, shown after the label.
    pub type_text: String,
    /// Where it comes from (namespace or class).
    pub origin: String,
    /// The protocol's `CompletionItemKind`, 0 if the server gave none.
    pub kind: u32,
    /// The text that typed characters are matched against.
    pub filter_text: String,
    /// Where the replaced text starts, if the server says so; otherwise the typed word is
    /// replaced.
    pub start: Option<ProtocolPosition>,
    /// The text to insert, without snippet syntax.
    pub insert: String,
    /// Where the caret goes, in chars from the start of `insert`.
    pub caret: usize,
    /// Other edits that come with the item.
    pub additional: Vec<AdditionalEdit>,
}

/// An answer to `textDocument/completion`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CompletionList {
    /// The suggestions, best first.
    pub items: Vec<CompletionItem>,
    /// The list was cut off: typing more asks the server again.
    pub incomplete: bool,
}

/// Reads an answer (`CompletionList`, a plain array or `null`). The items are in the order of the
/// server's `sortText` (the label where it is missing).
#[must_use]
pub fn parse_completion(result: &Value) -> CompletionList {
    let incomplete = result.get("isIncomplete").and_then(Value::as_bool) == Some(true);
    let items = result.get("items").unwrap_or(result);
    let Some(items) = items.as_array() else {
        return CompletionList::default();
    };
    let mut parsed: Vec<(String, CompletionItem)> = items.iter().filter_map(parse_item).collect();
    parsed.sort_by(|a, b| a.0.cmp(&b.0));
    CompletionList {
        items: parsed.into_iter().map(|(_, item)| item).collect(),
        incomplete,
    }
}

fn text_of<'a>(value: &'a Value, name: &str) -> Option<&'a str> {
    value.get(name).and_then(Value::as_str)
}

fn position(value: &Value) -> Option<ProtocolPosition> {
    let number = |name: &str| {
        value
            .get(name)
            .and_then(Value::as_u64)
            .and_then(|number| u32::try_from(number).ok())
    };
    Some((number("line")?, number("character")?))
}

fn parse_item(item: &Value) -> Option<(String, CompletionItem)> {
    let label = text_of(item, "label")?.to_owned();
    let edit = item.get("textEdit");
    let raw = edit
        .and_then(|edit| text_of(edit, "newText"))
        .or_else(|| text_of(item, "insertText"))
        .unwrap_or(&label);
    let (insert, caret) = if item.get("insertTextFormat").and_then(Value::as_u64) == Some(2) {
        plain_snippet(raw)
    } else {
        (raw.to_owned(), raw.chars().count())
    };
    // `InsertReplaceEdit` has `insert` and `replace` ranges instead of `range`.
    let start = edit
        .and_then(|edit| edit.get("range").or_else(|| edit.get("insert")))
        .and_then(|range| range.get("start"))
        .and_then(position);
    let additional = item
        .get("additionalTextEdits")
        .and_then(Value::as_array)
        .map(|edits| edits.iter().filter_map(parse_additional).collect())
        .unwrap_or_default();
    let details = item.get("labelDetails");
    let type_text = text_of(item, "detail").unwrap_or_default().to_owned();
    let origin = details
        .and_then(|details| text_of(details, "description"))
        .unwrap_or_default()
        .to_owned();
    let sort = text_of(item, "sortText").unwrap_or(&label).to_owned();
    let filter_text = text_of(item, "filterText").unwrap_or(&label).to_owned();
    let kind = item
        .get("kind")
        .and_then(Value::as_u64)
        .and_then(|kind| u32::try_from(kind).ok())
        .unwrap_or(0);
    Some((
        sort,
        CompletionItem {
            label,
            type_text,
            origin,
            kind,
            filter_text,
            start,
            insert,
            caret,
            additional,
        },
    ))
}

fn parse_additional(edit: &Value) -> Option<AdditionalEdit> {
    let range = edit.get("range")?;
    Some(AdditionalEdit {
        start: position(range.get("start")?)?,
        end: position(range.get("end")?)?,
        text: text_of(edit, "newText")?.to_owned(),
    })
}

/// Removes snippet syntax. Placeholders are left empty (PhpStorm does not fill in arguments); the
/// caret goes to the first tab stop, or to `$0`, or to the end.
fn plain_snippet(snippet: &str) -> (String, usize) {
    let chars: Vec<char> = snippet.chars().collect();
    let mut text = String::new();
    // (tab stop order, char position in `text`); `$0` is the last stop.
    let mut stops: Vec<(u32, usize)> = Vec::new();
    let mut index = 0;
    while let Some(&c) = chars.get(index) {
        match c {
            '\\' if matches!(chars.get(index + 1), Some('$' | '\\' | '}')) => {
                text.extend(chars.get(index + 1));
                index += 2;
            }
            '$' => {
                let braced = chars.get(index + 1) == Some(&'{');
                let first = index + 1 + usize::from(braced);
                let digits: String = chars
                    .iter()
                    .skip(first)
                    .take_while(|c| c.is_ascii_digit())
                    .collect();
                let Ok(number) = digits.parse::<u32>() else {
                    text.push(c);
                    index += 1;
                    continue;
                };
                let order = if number == 0 { u32::MAX } else { number };
                stops.push((order, text.chars().count()));
                index = first + digits.len();
                if braced {
                    // Skip the default value up to the matching brace.
                    let mut depth = 1;
                    while let Some(&c) = chars.get(index) {
                        index += 1;
                        match c {
                            '\\' => index += 1,
                            '{' => depth += 1,
                            '}' => depth -= 1,
                            _ => {}
                        }
                        if depth == 0 {
                            break;
                        }
                    }
                }
            }
            _ => {
                text.push(c);
                index += 1;
            }
        }
    }
    let caret = stops
        .iter()
        .min()
        .map_or_else(|| text.chars().count(), |&(_, at)| at);
    (text, caret)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn turns_snippets_into_text_and_a_caret() {
        assert_eq!(plain_snippet("make()$0"), ("make()".to_owned(), 6));
        assert_eq!(
            plain_snippet(r"hashIt(${1:\$a})$0"),
            ("hashIt()".to_owned(), 7)
        );
        assert_eq!(plain_snippet("f($1, $2)$0"), ("f(, )".to_owned(), 2));
        assert_eq!(plain_snippet(r"\$x"), ("$x".to_owned(), 2));
        assert_eq!(plain_snippet("$value"), ("$value".to_owned(), 6));
        assert_eq!(plain_snippet("a${1:{b}}c"), ("ac".to_owned(), 1));
    }

    #[test]
    fn reads_items_in_server_order() {
        let list = parse_completion(&json!({"isIncomplete": true, "items": [
            {"label": "b", "sortText": "2"},
            {"label": "make()", "sortText": "1", "kind": 2, "detail": "self",
             "labelDetails": {"description": "Foo"}, "filterText": "make",
             "insertText": "make()$0", "insertTextFormat": 2},
        ]}));
        assert!(list.incomplete);
        let items = list.items;
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].filter_text, "make");
        assert_eq!(items[0].insert, "make()");
        assert_eq!(items[0].caret, 6);
        assert_eq!((items[0].origin.as_str(), items[0].kind), ("Foo", 2));
        assert_eq!(items[1].insert, "b");
        assert!(items[1].start.is_none());
    }

    #[test]
    fn reads_edits_and_imports() {
        let items = parse_completion(&json!([{
            "label": "$value",
            "textEdit": {"range": {"start": {"line": 2, "character": 0},
                                   "end": {"line": 2, "character": 3}},
                         "newText": "$value"},
            "additionalTextEdits": [{"range": {"start": {"line": 1, "character": 0},
                                               "end": {"line": 1, "character": 0}},
                                     "newText": "use A\\B;\n"}],
        }]))
        .items;
        assert_eq!(items[0].start, Some((2, 0)));
        assert_eq!(items[0].insert, "$value");
        assert_eq!(items[0].additional[0].start, (1, 0));
        assert_eq!(items[0].additional[0].text, "use A\\B;\n");
        assert!(parse_completion(&Value::Null).items.is_empty());
    }
}
