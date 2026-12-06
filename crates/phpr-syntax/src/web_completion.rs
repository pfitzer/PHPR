//! Completion for HTML and CSS from static data (ADR 0006): tags, attributes and their values,
//! CSS properties, values, at-rules and pseudo classes. The data is the names of
//! `@vscode/web-custom-data` (MIT), see `scripts/web-data.py`. The context comes from the text in
//! front of the caret, so it works in half-typed code that no parser can make sense of.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use serde_json::Value;

use crate::Language;

/// What a suggestion is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WebKind {
    /// An HTML tag name.
    Tag,
    /// An HTML attribute name.
    Attribute,
    /// A CSS property name.
    Property,
    /// An attribute or property value.
    Value,
    /// A CSS at-rule (`@media`).
    AtRule,
    /// A pseudo class or element.
    Pseudo,
}

/// One suggestion.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebItem {
    /// The text in the list.
    pub label: String,
    /// What replaces the typed prefix.
    pub insert: String,
    /// Where the caret goes after inserting, in chars from the start of `insert`.
    pub caret: usize,
    /// The kind of suggestion.
    pub kind: WebKind,
}

/// The suggestions at a caret.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebCompletion {
    /// Byte offset where the replaced prefix starts (the caret is its end).
    pub start: usize,
    /// All suggestions of the context, sorted; the editor narrows them by the typed prefix.
    pub items: Vec<WebItem>,
}

struct HtmlData {
    tags: BTreeMap<String, TagData>,
    global: BTreeMap<String, Vec<String>>,
}

struct TagData {
    void: bool,
    attrs: BTreeMap<String, Vec<String>>,
}

struct CssData {
    props: BTreeMap<String, Vec<String>>,
    at: Vec<String>,
    pseudo_classes: Vec<String>,
    pseudo_elements: Vec<String>,
}

fn strings(value: &Value) -> Vec<String> {
    value
        .as_array()
        .map(|list| {
            list.iter()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

fn string_map(value: &Value) -> BTreeMap<String, Vec<String>> {
    value
        .as_object()
        .map(|map| map.iter().map(|(k, v)| (k.clone(), strings(v))).collect())
        .unwrap_or_default()
}

fn html_data() -> &'static HtmlData {
    static DATA: OnceLock<HtmlData> = OnceLock::new();
    DATA.get_or_init(|| {
        let json: Value =
            serde_json::from_str(include_str!("../data/html.json")).unwrap_or_default();
        let tags = json["tags"]
            .as_object()
            .map(|tags| {
                tags.iter()
                    .map(|(name, tag)| {
                        let data = TagData {
                            void: tag["void"].as_bool() == Some(true),
                            attrs: string_map(&tag["attrs"]),
                        };
                        (name.clone(), data)
                    })
                    .collect()
            })
            .unwrap_or_default();
        HtmlData {
            tags,
            global: string_map(&json["global"]),
        }
    })
}

fn css_data() -> &'static CssData {
    static DATA: OnceLock<CssData> = OnceLock::new();
    DATA.get_or_init(|| {
        let json: Value =
            serde_json::from_str(include_str!("../data/css.json")).unwrap_or_default();
        CssData {
            props: string_map(&json["props"]),
            at: strings(&json["at"]),
            pseudo_classes: strings(&json["pseudoClasses"]),
            pseudo_elements: strings(&json["pseudoElements"]),
        }
    })
}

/// The named colors of CSS, offered for properties that take a color (the data lists a color
/// only as a syntax, not as values).
const CSS_COLORS: [&str; 150] = [
    "aliceblue",
    "antiquewhite",
    "aqua",
    "aquamarine",
    "azure",
    "beige",
    "bisque",
    "black",
    "blanchedalmond",
    "blue",
    "blueviolet",
    "brown",
    "burlywood",
    "cadetblue",
    "chartreuse",
    "chocolate",
    "coral",
    "cornflowerblue",
    "cornsilk",
    "crimson",
    "cyan",
    "darkblue",
    "darkcyan",
    "darkgoldenrod",
    "darkgray",
    "darkgreen",
    "darkgrey",
    "darkkhaki",
    "darkmagenta",
    "darkolivegreen",
    "darkorange",
    "darkorchid",
    "darkred",
    "darksalmon",
    "darkseagreen",
    "darkslateblue",
    "darkslategray",
    "darkslategrey",
    "darkturquoise",
    "darkviolet",
    "deeppink",
    "deepskyblue",
    "dimgray",
    "dimgrey",
    "dodgerblue",
    "firebrick",
    "floralwhite",
    "forestgreen",
    "fuchsia",
    "gainsboro",
    "ghostwhite",
    "gold",
    "goldenrod",
    "gray",
    "green",
    "greenyellow",
    "grey",
    "honeydew",
    "hotpink",
    "indianred",
    "indigo",
    "ivory",
    "khaki",
    "lavender",
    "lavenderblush",
    "lawngreen",
    "lemonchiffon",
    "lightblue",
    "lightcoral",
    "lightcyan",
    "lightgoldenrodyellow",
    "lightgray",
    "lightgreen",
    "lightgrey",
    "lightpink",
    "lightsalmon",
    "lightseagreen",
    "lightskyblue",
    "lightslategray",
    "lightslategrey",
    "lightsteelblue",
    "lightyellow",
    "lime",
    "limegreen",
    "linen",
    "magenta",
    "maroon",
    "mediumaquamarine",
    "mediumblue",
    "mediumorchid",
    "mediumpurple",
    "mediumseagreen",
    "mediumslateblue",
    "mediumspringgreen",
    "mediumturquoise",
    "mediumvioletred",
    "midnightblue",
    "mintcream",
    "mistyrose",
    "moccasin",
    "navajowhite",
    "navy",
    "oldlace",
    "olive",
    "olivedrab",
    "orange",
    "orangered",
    "orchid",
    "palegoldenrod",
    "palegreen",
    "paleturquoise",
    "palevioletred",
    "papayawhip",
    "peachpuff",
    "peru",
    "pink",
    "plum",
    "powderblue",
    "purple",
    "rebeccapurple",
    "red",
    "rosybrown",
    "royalblue",
    "saddlebrown",
    "salmon",
    "sandybrown",
    "seagreen",
    "seashell",
    "sienna",
    "silver",
    "skyblue",
    "slateblue",
    "slategray",
    "slategrey",
    "snow",
    "springgreen",
    "steelblue",
    "tan",
    "teal",
    "thistle",
    "tomato",
    "turquoise",
    "violet",
    "wheat",
    "white",
    "whitesmoke",
    "yellow",
    "yellowgreen",
    "currentcolor",
    "transparent",
];

/// Whether a CSS property takes a color.
fn takes_color(property: &str) -> bool {
    property.ends_with("color")
        || matches!(
            property,
            "fill" | "stroke" | "background" | "border" | "outline" | "box-shadow" | "text-shadow"
        )
}

/// Values every CSS property accepts.
const CSS_GLOBAL_VALUES: [&str; 4] = ["inherit", "initial", "revert", "unset"];

/// Suggestions at byte `offset` of `text` for an HTML or CSS file; `None` for other languages and
/// where there is nothing to suggest (text content, comments, strings, scripts).
#[must_use]
pub fn complete_web(language: Language, text: &str, offset: usize) -> Option<WebCompletion> {
    if !text.is_char_boundary(offset) {
        return None;
    }
    let before = &text[..offset];
    let after = &text[offset..];
    match language {
        Language::Css => css_complete(before, after, false),
        Language::Html => html_complete(before, after),
        _ => None,
    }
}

fn is_name_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ':' | '.' | '@')
}

/// The trailing run of CSS identifier chars of `text`.
fn css_trailing(text: &str) -> &str {
    let start = text
        .char_indices()
        .rev()
        .take_while(|&(_, c)| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        .last()
        .map_or(text.len(), |(i, _)| i);
    &text[start..]
}

/// The trailing run of name chars of `text`.
fn trailing_name(text: &str) -> &str {
    let start = text
        .char_indices()
        .rev()
        .take_while(|&(_, c)| is_name_char(c))
        .last()
        .map_or(text.len(), |(i, _)| i);
    &text[start..]
}

fn item(label: &str, insert: String, caret: usize, kind: WebKind) -> WebItem {
    WebItem {
        label: label.to_owned(),
        insert,
        caret,
        kind,
    }
}

fn plain(names: impl IntoIterator<Item = impl AsRef<str>>, kind: WebKind) -> Vec<WebItem> {
    names
        .into_iter()
        .map(|name| {
            let name = name.as_ref();
            item(name, name.to_owned(), name.chars().count(), kind)
        })
        .collect()
}

fn finish(before: &str, prefix: &str, mut items: Vec<WebItem>) -> Option<WebCompletion> {
    items.sort_by(|a, b| a.label.cmp(&b.label));
    items.dedup_by(|a, b| a.label == b.label);
    (!items.is_empty()).then(|| WebCompletion {
        start: before.len() - prefix.len(),
        items,
    })
}

/// The region of `before` that is the content of an open `<tag>` element (`style`), as the text
/// after its start tag; `None` if the caret is not inside such an element.
fn open_element<'a>(before: &'a str, tag: &str) -> Option<&'a str> {
    let lower = before.to_ascii_lowercase();
    let open = lower.rfind(&format!("<{tag}")).filter(|&i| {
        // `<style` and not `<styled`.
        lower[i + 1 + tag.len()..]
            .chars()
            .next()
            .is_some_and(|c| c == '>' || c.is_whitespace() || c == '/')
    })?;
    if lower
        .rfind(&format!("</{tag}"))
        .is_some_and(|close| close > open)
    {
        return None;
    }
    let end = before[open..].find('>')? + open + 1;
    Some(&before[end..])
}

fn html_complete(before: &str, after: &str) -> Option<WebCompletion> {
    if open_element(before, "script").is_some() {
        return None;
    }
    if let Some(css) = open_element(before, "style") {
        return css_complete(css, after, false).map(|mut found| {
            found.start += before.len() - css.len();
            found
        });
    }
    if before.rfind("<!--") > before.rfind("-->") && before.contains("<!--") {
        return None;
    }
    let lt = before.rfind('<')?;
    if before.rfind('>').is_some_and(|gt| gt > lt) {
        return None;
    }
    let inside = &before[lt + 1..];
    if inside.starts_with(['!', '?', '%']) {
        return None;
    }
    let data = html_data();
    let name_end = inside.find(char::is_whitespace);
    let Some(name_end) = name_end else {
        // The tag name.
        let closing = inside.starts_with('/');
        let prefix = if closing { &inside[1..] } else { inside };
        let items = data
            .tags
            .iter()
            .filter(|(_, tag)| !(closing && tag.void))
            .map(|(name, _)| item(name, name.clone(), name.chars().count(), WebKind::Tag))
            .collect();
        return finish(before, prefix, items);
    };
    let tag = inside[..name_end].to_ascii_lowercase();
    let attrs = &inside[name_end..];
    let known = data.tags.get(&tag);
    let values_of = |attribute: &str| -> Vec<String> {
        known
            .and_then(|tag| tag.attrs.get(attribute))
            .or_else(|| data.global.get(attribute))
            .cloned()
            .unwrap_or_default()
    };
    match attribute_state(attrs) {
        AttrState::Name(prefix) => {
            let mut items = Vec::new();
            let names = known
                .into_iter()
                .flat_map(|tag| tag.attrs.keys())
                .chain(data.global.keys());
            let has_equals = after.starts_with('=');
            for name in names {
                let (insert, caret) = if has_equals {
                    (name.clone(), name.chars().count())
                } else {
                    (format!("{name}=\"\""), name.chars().count() + 2)
                };
                items.push(item(name, insert, caret, WebKind::Attribute));
            }
            finish(before, prefix, items)
        }
        AttrState::Value { attribute, prefix } => {
            if attribute.eq_ignore_ascii_case("style") {
                let value = &before[before.len() - value_len(attrs)..];
                return css_complete(value, after, true).map(|mut found| {
                    found.start += before.len() - value.len();
                    found
                });
            }
            finish(before, prefix, plain(values_of(&attribute), WebKind::Value))
        }
    }
}

/// The length of the open attribute value at the end of `attrs` (the text after the quote).
fn value_len(attrs: &str) -> usize {
    attrs
        .rfind(['"', '\''])
        .map_or(0, |quote| attrs.len() - quote - 1)
}

enum AttrState<'a> {
    /// An attribute name is being typed (maybe empty).
    Name(&'a str),
    /// A value is being typed.
    Value { attribute: String, prefix: &'a str },
}

/// What is being typed in the attribute list `attrs` (the text after the tag name).
fn attribute_state(attrs: &str) -> AttrState<'_> {
    let mut quote: Option<char> = None;
    let mut name = String::new();
    let mut after_equals = false;
    let mut value_start = 0;
    let mut token_start = 0;
    for (i, c) in attrs.char_indices() {
        if let Some(q) = quote {
            if c == q {
                quote = None;
                after_equals = false;
                token_start = i + 1;
            }
            continue;
        }
        match c {
            '"' | '\'' => {
                quote = Some(c);
                value_start = i + 1;
            }
            '=' => {
                name = attrs[token_start..i].trim().to_ascii_lowercase();
                after_equals = true;
                value_start = i + 1;
            }
            c if c.is_whitespace() => {
                if !after_equals {
                    token_start = i + 1;
                } else if i > value_start {
                    // An unquoted value ended.
                    after_equals = false;
                    token_start = i + 1;
                } else {
                    value_start = i + 1;
                }
            }
            _ => {}
        }
    }
    if quote.is_some() {
        let value = &attrs[value_start..];
        let prefix = value.rsplit(char::is_whitespace).next().unwrap_or_default();
        return AttrState::Value {
            attribute: name,
            prefix,
        };
    }
    if after_equals {
        return AttrState::Value {
            attribute: name,
            prefix: &attrs[value_start..],
        };
    }
    AttrState::Name(trailing_name(&attrs[token_start..]))
}

/// The nesting of the CSS in front of the caret.
struct CssScan {
    /// For each open `{`: whether it holds declarations (a rule) or more rules (`@media`).
    blocks: Vec<bool>,
    /// The text since the last `;`, `{` or `}`.
    statement_start: usize,
}

/// Reads `css` up to its end; `None` if it ends inside a comment or a string.
fn scan_css(css: &str, in_block: bool) -> Option<CssScan> {
    let mut blocks = if in_block { vec![true] } else { Vec::new() };
    let mut statement_start = 0;
    let mut chars = css.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        match c {
            '/' if chars.peek().is_some_and(|&(_, n)| n == '*') => {
                chars.next();
                let mut closed = false;
                let mut previous = ' ';
                for (_, n) in chars.by_ref() {
                    if previous == '*' && n == '/' {
                        closed = true;
                        break;
                    }
                    previous = n;
                }
                if !closed {
                    return None;
                }
            }
            '"' | '\'' => {
                let mut closed = false;
                let mut escaped = false;
                for (_, n) in chars.by_ref() {
                    if escaped {
                        escaped = false;
                    } else if n == '\\' {
                        escaped = true;
                    } else if n == c {
                        closed = true;
                        break;
                    }
                }
                if !closed {
                    return None;
                }
            }
            '{' => {
                let header = css[statement_start..i].trim_start();
                let declarations = !header.starts_with('@')
                    || [
                        "@font-face",
                        "@page",
                        "@property",
                        "@counter-style",
                        "@viewport",
                    ]
                    .iter()
                    .any(|name| header.starts_with(name));
                blocks.push(declarations);
                statement_start = i + 1;
            }
            '}' => {
                blocks.pop();
                statement_start = i + 1;
            }
            ';' => statement_start = i + 1,
            _ => {}
        }
    }
    Some(CssScan {
        blocks,
        statement_start,
    })
}

fn css_complete(before: &str, after: &str, in_block: bool) -> Option<WebCompletion> {
    let scan = scan_css(before, in_block)?;
    let statement = before[scan.statement_start..].trim_start();
    let data = css_data();
    let declarations = scan.blocks.last().copied().unwrap_or(false);
    if let Some(rest) = statement.strip_prefix('@') {
        if rest.contains(char::is_whitespace) {
            return None;
        }
        let items = plain(data.at.iter().map(String::as_str), WebKind::AtRule);
        return finish(before, statement, items);
    }
    if !declarations {
        // A selector: tag names, and pseudo classes and elements after a colon.
        let prefix = css_trailing(statement);
        let head = &statement[..statement.len() - prefix.len()];
        if head.ends_with("::") {
            return finish(
                before,
                prefix,
                plain(
                    data.pseudo_elements
                        .iter()
                        .map(|n| n.trim_start_matches(':')),
                    WebKind::Pseudo,
                ),
            );
        }
        if head.ends_with(':') {
            return finish(
                before,
                prefix,
                plain(
                    data.pseudo_classes
                        .iter()
                        .map(|n| n.trim_start_matches(':')),
                    WebKind::Pseudo,
                ),
            );
        }
        if head.ends_with(['.', '#', '[', '(']) {
            return None;
        }
        let tags = html_data().tags.keys();
        return finish(before, prefix, plain(tags, WebKind::Tag));
    }
    if let Some((property, value)) = statement.split_once(':') {
        let unbalanced = value.matches('(').count() > value.matches(')').count();
        if unbalanced {
            return None;
        }
        let prefix = css_trailing(value);
        let mut values: Vec<&str> = data
            .props
            .get(property.trim().to_ascii_lowercase().as_str())
            .map(|values| values.iter().map(String::as_str).collect())
            .unwrap_or_default();
        values.extend(CSS_GLOBAL_VALUES);
        if takes_color(&property.trim().to_ascii_lowercase()) {
            values.extend(CSS_COLORS);
        }
        return finish(before, prefix, plain(values, WebKind::Value));
    }
    let prefix = css_trailing(statement);
    let has_colon = after.trim_start().starts_with(':');
    let items = data
        .props
        .keys()
        .map(|name| {
            let (insert, caret) = if has_colon {
                (name.clone(), name.chars().count())
            } else {
                (format!("{name}: ;"), name.chars().count() + 2)
            };
            item(name, insert, caret, WebKind::Property)
        })
        .collect();
    finish(before, prefix, items)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Completes at the `|` of `marked`.
    fn at(language: Language, marked: &str) -> Option<WebCompletion> {
        let offset = marked.find('|').unwrap();
        let text = marked.replacen('|', "", 1);
        complete_web(language, &text, offset)
    }

    fn labels(found: &WebCompletion) -> Vec<&str> {
        found.items.iter().map(|i| i.label.as_str()).collect()
    }

    fn has(found: &Option<WebCompletion>, label: &str) -> bool {
        found
            .as_ref()
            .is_some_and(|f| f.items.iter().any(|i| i.label == label))
    }

    #[test]
    fn completes_tag_names_after_an_angle_bracket() {
        let found = at(Language::Html, "<body>\n<di|").unwrap();
        assert!(labels(&found).contains(&"div"));
        assert_eq!(found.start, "<body>\n<".len());
        assert!(!at(Language::Html, "<p>text| here").is_some());
    }

    #[test]
    fn closing_tags_leave_out_void_elements() {
        let found = at(Language::Html, "<div></|").unwrap();
        assert!(labels(&found).contains(&"div"));
        assert!(!labels(&found).contains(&"br"));
        assert_eq!(found.start, "<div></".len());
    }

    #[test]
    fn completes_attributes_of_the_tag() {
        let found = at(Language::Html, "<a hr|").unwrap();
        let href = found.items.iter().find(|i| i.label == "href").unwrap();
        assert_eq!(href.insert, "href=\"\"");
        assert_eq!(href.caret, 6);
        assert!(has(&Some(found.clone()), "class"), "global attributes");
        assert_eq!(found.start, "<a ".len());
        // After an existing attribute.
        assert!(has(&at(Language::Html, "<a href=\"x\" tar|"), "target"));
        // An `=` that is already there is not doubled.
        let found = at(Language::Html, "<a hr|=\"x\"").unwrap();
        let href = found.items.iter().find(|i| i.label == "href").unwrap();
        assert_eq!(href.insert, "href");
    }

    #[test]
    fn completes_attribute_values() {
        let found = at(Language::Html, "<input type=\"te|").unwrap();
        assert!(labels(&found).contains(&"text"));
        assert_eq!(found.start, "<input type=\"".len());
        assert!(has(&at(Language::Html, "<input type=|"), "checkbox"));
        // Free text has no suggestions.
        assert!(at(Language::Html, "<div class=\"a b|").is_none());
    }

    #[test]
    fn no_completion_in_text_comments_and_scripts() {
        assert!(at(Language::Html, "<p>hello|</p>").is_none());
        assert!(at(Language::Html, "<!-- <di| -->").is_none());
        assert!(at(Language::Html, "<script>\nlet a = <di|").is_none());
        assert!(at(Language::Html, "<!DOCTYPE ht|").is_none());
    }

    #[test]
    fn completes_css_in_style_blocks_and_attributes() {
        let found = at(Language::Html, "<style>\na { col|").unwrap();
        assert!(labels(&found).contains(&"color"));
        assert_eq!(found.start, "<style>\na { ".len());
        assert!(has(&at(Language::Html, "<style>a { color: re|"), "red"));
        assert!(at(Language::Html, "<style>a {} </style><p>x| ").is_none());
        let found = at(Language::Html, "<div style=\"back|").unwrap();
        assert!(labels(&found).contains(&"background-color"));
        assert_eq!(found.start, "<div style=\"".len());
        assert!(has(
            &at(Language::Html, "<div style=\"display: fl|"),
            "flex"
        ));
    }

    #[test]
    fn completes_css_properties_with_a_colon() {
        let found = at(Language::Css, "a {\n  back|").unwrap();
        let property = found
            .items
            .iter()
            .find(|i| i.label == "background-color")
            .unwrap();
        assert_eq!(property.insert, "background-color: ;");
        assert_eq!(property.caret, "background-color: ".len());
        assert_eq!(found.start, "a {\n  ".len());
        let found = at(Language::Css, "a { colo|: red }").unwrap();
        let color = found.items.iter().find(|i| i.label == "color").unwrap();
        assert_eq!(color.insert, "color");
        // After a finished declaration.
        assert!(has(&at(Language::Css, "a { color: red; mar|"), "margin"));
    }

    #[test]
    fn completes_css_values_of_the_property() {
        let found = at(Language::Css, "a { display: fl|").unwrap();
        assert!(labels(&found).contains(&"flex"));
        assert!(labels(&found).contains(&"inherit"));
        assert!(!labels(&found).contains(&"red"));
        assert_eq!(found.start, "a { display: ".len());
        assert!(has(
            &at(Language::Css, "a { color: var(--x); position: ab|"),
            "absolute"
        ));
        // Inside a function call there is nothing to offer.
        assert!(at(Language::Css, "a { width: calc(1px + |").is_none());
    }

    #[test]
    fn completes_selectors_and_at_rules() {
        assert!(has(&at(Language::Css, "bo|"), "body"));
        assert!(has(&at(Language::Css, "a:ho|"), "hover"));
        assert!(
            has(&at(Language::Css, "a::bef|"), "::before")
                || has(&at(Language::Css, "a::bef|"), "before")
        );
        let found = at(Language::Css, "@me|").unwrap();
        assert!(labels(&found).contains(&"@media"));
        assert_eq!(found.start, 0);
        // Rules inside @media are selectors again.
        assert!(has(&at(Language::Css, "@media print {\n  bod|"), "body"));
        // Class and id names are not known.
        assert!(at(Language::Css, ".foo|").is_none());
        assert!(at(Language::Css, "#fo|").is_none());
    }

    #[test]
    fn no_completion_in_css_comments_and_strings() {
        assert!(at(Language::Css, "a { /* col| ").is_none());
        assert!(at(Language::Css, "a { content: \"col| ").is_none());
        // A comment that ended does not count.
        assert!(has(&at(Language::Css, "a { /* x */ col|"), "color"));
    }

    #[test]
    fn other_languages_have_no_web_completion() {
        assert!(complete_web(Language::Php, "<?php ", 6).is_none());
        assert!(complete_web(Language::Yaml, "a: ", 3).is_none());
        // An offset inside a multi-byte char.
        assert!(complete_web(Language::Css, "ä", 1).is_none());
    }
}
