//! The Markdown of the language server's documentation reduced to what the popups show:
//! paragraphs with bold, code and links, lists, and code blocks.

use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};

/// How a piece of text looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct SpanStyle {
    /// Bold text.
    pub(crate) bold: bool,
    /// Italic text.
    pub(crate) italic: bool,
    /// Code, in the editor font.
    pub(crate) code: bool,
    /// A link.
    pub(crate) link: bool,
}

/// A piece of text of one style.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Span {
    /// The text.
    pub(crate) text: String,
    /// Its style.
    pub(crate) style: SpanStyle,
}

/// A part of the text below each other.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Block {
    /// Running text; a list item starts with a bullet.
    Paragraph(Vec<Span>),
    /// Code in the editor font.
    Code(String),
    /// A line that separates.
    Rule,
}

/// Code of the server starts with the PHP tag so that it is a complete file; the popup shows the
/// declaration only.
fn clean_code(code: &str) -> String {
    let code = code.strip_prefix("<?php").unwrap_or(code);
    code.trim_matches(['\r', '\n']).trim_end().to_owned()
}

/// The blocks of `markdown`.
pub(crate) fn parse(markdown: &str) -> Vec<Block> {
    let mut blocks: Vec<Block> = Vec::new();
    let mut spans: Vec<Span> = Vec::new();
    let mut style = SpanStyle::default();
    let mut code: Option<String> = None;
    let flush = |spans: &mut Vec<Span>, blocks: &mut Vec<Block>| {
        if !spans.is_empty() {
            blocks.push(Block::Paragraph(std::mem::take(spans)));
        }
    };
    for event in Parser::new_ext(markdown, Options::empty()) {
        match event {
            Event::Start(Tag::CodeBlock(_)) => {
                flush(&mut spans, &mut blocks);
                code = Some(String::new());
            }
            Event::End(TagEnd::CodeBlock) => {
                if let Some(text) = code.take() {
                    let text = clean_code(&text);
                    if !text.is_empty() {
                        blocks.push(Block::Code(text));
                    }
                }
            }
            Event::Start(Tag::Strong | Tag::Heading { .. }) => style.bold = true,
            Event::End(TagEnd::Strong) => style.bold = false,
            Event::Start(Tag::Emphasis) => style.italic = true,
            Event::End(TagEnd::Emphasis) => style.italic = false,
            Event::Start(Tag::Link { .. }) => style.link = true,
            Event::End(TagEnd::Link) => style.link = false,
            Event::Start(Tag::Item) => {
                flush(&mut spans, &mut blocks);
                spans.push(Span {
                    text: "\u{2022} ".to_owned(),
                    style: SpanStyle::default(),
                });
            }
            Event::End(TagEnd::Paragraph | TagEnd::Item) => flush(&mut spans, &mut blocks),
            Event::End(TagEnd::Heading(_)) => {
                style.bold = false;
                flush(&mut spans, &mut blocks);
            }
            Event::Text(text) => match &mut code {
                Some(code) => code.push_str(&text),
                None => spans.push(Span {
                    text: text.into_string(),
                    style,
                }),
            },
            Event::Code(text) => spans.push(Span {
                text: text.into_string(),
                style: SpanStyle {
                    code: true,
                    ..style
                },
            }),
            Event::SoftBreak | Event::HardBreak => spans.push(Span {
                text: " ".to_owned(),
                style,
            }),
            Event::Rule => {
                flush(&mut spans, &mut blocks);
                blocks.push(Block::Rule);
            }
            _ => {}
        }
    }
    flush(&mut spans, &mut blocks);
    blocks
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(blocks: &[Block]) -> Vec<String> {
        blocks
            .iter()
            .map(|block| match block {
                Block::Paragraph(spans) => spans.iter().map(|s| s.text.as_str()).collect(),
                Block::Code(code) => format!("`{code}`"),
                Block::Rule => "---".to_owned(),
            })
            .collect()
    }

    #[test]
    fn the_documentation_of_the_server_becomes_blocks() {
        let blocks = parse(
            "Greets a person.\n\n**$name** The name\n\n**return** The greeting\n\n```php\n<?php\nclass Greeter {\n    public function greet(): string;\n}\n```",
        );
        assert_eq!(
            text(&blocks),
            [
                "Greets a person.",
                "$name The name",
                "return The greeting",
                "`class Greeter {\n    public function greet(): string;\n}`",
            ]
        );
        let Block::Paragraph(spans) = &blocks[1] else {
            unreachable!("a paragraph");
        };
        assert!(spans[0].style.bold && !spans[1].style.bold);
    }

    #[test]
    fn inline_code_links_and_lists_are_kept() {
        let blocks = parse("Uses `Foo` and [docs](https://x.y).\n\n- one\n- two");
        assert_eq!(
            text(&blocks),
            ["Uses Foo and docs.", "\u{2022} one", "\u{2022} two"]
        );
        let Block::Paragraph(spans) = &blocks[0] else {
            unreachable!("a paragraph");
        };
        assert!(spans[1].style.code);
        assert!(spans[3].style.link);
    }

    #[test]
    fn nothing_gives_no_blocks() {
        assert!(parse("").is_empty());
        assert!(parse("```php\n<?php\n```").is_empty());
    }
}
