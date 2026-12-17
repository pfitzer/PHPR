//! Quick documentation and parameter info: the answers of `textDocument/hover` and
//! `textDocument/signatureHelp`.

use serde_json::Value;

use crate::rename::{TextRange, parse_range};

/// What `textDocument/hover` says about the symbol at a position.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hover {
    /// The documentation as Markdown.
    pub markdown: String,
    /// The range of the symbol, if the server says.
    pub range: Option<TextRange>,
}

/// One entry of the `contents` of a hover as Markdown: a string, a `MarkupContent` or a
/// `MarkedString` (a language and code).
fn markdown_of(content: &Value) -> Option<String> {
    match content {
        Value::String(text) => Some(text.clone()),
        Value::Object(object) => {
            let value = object.get("value")?.as_str()?;
            match object.get("language").and_then(Value::as_str) {
                Some(language) => Some(format!("```{language}\n{value}\n```")),
                None => Some(value.to_owned()),
            }
        }
        _ => None,
    }
}

/// The answer to `textDocument/hover`; `None` if there is nothing to show (`null` or empty).
#[must_use]
pub fn parse_hover(result: &Value) -> Option<Hover> {
    let contents = result.get("contents")?;
    let markdown = match contents {
        Value::Array(items) => items
            .iter()
            .filter_map(markdown_of)
            .collect::<Vec<_>>()
            .join("\n\n"),
        other => markdown_of(other)?,
    };
    if markdown.trim().is_empty() {
        return None;
    }
    Some(Hover {
        markdown,
        range: result.get("range").and_then(parse_range),
    })
}

/// A parameter of a signature.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Parameter {
    /// The chars of the signature label that show the parameter (a range of char indexes).
    pub label: std::ops::Range<usize>,
    /// What the parameter is for, as Markdown; empty if the server says nothing.
    pub documentation: String,
}

/// A way to call a function.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Signature {
    /// The text of the signature.
    pub label: String,
    /// The parameters, in order.
    pub parameters: Vec<Parameter>,
    /// What the function does, as Markdown; empty if the server says nothing.
    pub documentation: String,
}

/// The answer to `textDocument/signatureHelp`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignatureHelp {
    /// The ways to call the function, never empty.
    pub signatures: Vec<Signature>,
    /// The signature that fits the call best.
    pub active_signature: usize,
    /// The parameter of that signature the caret is in; `None` if the caret is past the last one.
    pub active_parameter: Option<usize>,
}

impl SignatureHelp {
    /// The signature to show.
    #[must_use]
    pub fn active(&self) -> &Signature {
        &self.signatures[self.active_signature.min(self.signatures.len() - 1)]
    }
}

fn documentation_of(value: Option<&Value>) -> String {
    value.and_then(markdown_of).unwrap_or_default()
}

/// The char index for an offset of `label` counted in UTF-16 units.
fn char_index(label: &str, units: usize) -> usize {
    let mut seen = 0;
    for (index, c) in label.chars().enumerate() {
        if seen >= units {
            return index;
        }
        seen += c.len_utf16();
    }
    label.chars().count()
}

fn parse_parameter(label: &str, parameter: &Value) -> Option<Parameter> {
    let range = match parameter.get("label")? {
        Value::Array(bounds) => {
            let start = usize::try_from(bounds.first()?.as_u64()?).ok()?;
            let end = usize::try_from(bounds.get(1)?.as_u64()?).ok()?;
            char_index(label, start)..char_index(label, end)
        }
        Value::String(text) => {
            let start = label.find(text.as_str())?;
            let from = label[..start].chars().count();
            from..from + text.chars().count()
        }
        _ => return None,
    };
    Some(Parameter {
        label: range,
        documentation: documentation_of(parameter.get("documentation")),
    })
}

/// The answer to `textDocument/signatureHelp`; `None` if there is no signature (`null`).
#[must_use]
pub fn parse_signature_help(result: &Value) -> Option<SignatureHelp> {
    let signatures: Vec<Signature> = result
        .get("signatures")?
        .as_array()?
        .iter()
        .filter_map(|signature| {
            let label = signature.get("label")?.as_str()?.to_owned();
            let parameters = signature
                .get("parameters")
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(|item| parse_parameter(&label, item))
                        .collect()
                })
                .unwrap_or_default();
            Some(Signature {
                documentation: documentation_of(signature.get("documentation")),
                label,
                parameters,
            })
        })
        .collect();
    if signatures.is_empty() {
        return None;
    }
    let number = |field: &str| {
        result
            .get(field)
            .and_then(Value::as_u64)
            .and_then(|n| usize::try_from(n).ok())
    };
    let active_signature = number("activeSignature").unwrap_or(0);
    let active = &signatures[active_signature.min(signatures.len() - 1)];
    let active_parameter = number("activeParameter").filter(|&n| n < active.parameters.len());
    Some(SignatureHelp {
        signatures,
        active_signature,
        active_parameter,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn hover_contents_come_in_several_forms() {
        let markup = json!({"contents": {"kind": "markdown", "value": "Text"},
            "range": {"start": {"line": 1, "character": 2}, "end": {"line": 1, "character": 5}}});
        let hover = parse_hover(&markup).unwrap_or_else(|| unreachable!());
        assert_eq!(hover.markdown, "Text");
        assert_eq!(hover.range.map(|r| r.end_character), Some(5));
        let plain = parse_hover(&json!({"contents": "Plain"}));
        assert_eq!(plain.map(|h| h.markdown), Some("Plain".to_owned()));
        let marked = parse_hover(&json!({"contents": [
            "One", {"language": "php", "value": "function f()"}]}));
        assert_eq!(
            marked.map(|h| h.markdown),
            Some("One\n\n```php\nfunction f()\n```".to_owned())
        );
        assert_eq!(parse_hover(&Value::Null), None);
        assert_eq!(parse_hover(&json!({"contents": "  "})), None);
    }

    #[test]
    fn signature_help_reads_the_parameters_in_utf16_units() {
        let result = json!({"signatures": [{
            "label": "(string $name, int $times = 1): string",
            "documentation": "Greets.",
            "parameters": [
                {"label": [1, 13], "documentation": {"kind": "markdown", "value": "The name"}},
                {"label": [15, 29]},
            ]}], "activeSignature": 0, "activeParameter": 1});
        let help = parse_signature_help(&result).unwrap_or_else(|| unreachable!());
        assert_eq!(help.active_parameter, Some(1));
        let signature = help.active();
        let shown: Vec<String> = signature
            .parameters
            .iter()
            .map(|p| {
                signature
                    .label
                    .chars()
                    .skip(p.label.start)
                    .take(p.label.len())
                    .collect()
            })
            .collect();
        assert_eq!(shown, ["string $name", "int $times = 1"]);
        assert_eq!(signature.parameters[0].documentation, "The name");
        assert_eq!(signature.documentation, "Greets.");
    }

    #[test]
    fn a_parameter_may_be_named_by_a_substring_and_the_caret_may_be_past_the_last() {
        let result = json!({"signatures": [{"label": "f(é $a, $b)",
            "parameters": [{"label": "$b"}]}], "activeParameter": 3});
        let help = parse_signature_help(&result).unwrap_or_else(|| unreachable!());
        assert_eq!(help.active_parameter, None);
        assert_eq!(help.active().parameters[0].label, 8..10);
        assert_eq!(parse_signature_help(&json!({"signatures": []})), None);
        assert_eq!(parse_signature_help(&Value::Null), None);
    }
}
