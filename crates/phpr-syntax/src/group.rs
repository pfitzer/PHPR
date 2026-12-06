//! Highlight groups: the semantic token classes the editor colors.

use std::ops::Range;

/// A class of source tokens that a color scheme assigns a style to.
///
/// The groups correspond to PhpStorm's color scheme entries (language defaults such as
/// `DEFAULT_KEYWORD`, and PHP entries such as `PHP_VAR`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HighlightGroup {
    /// Reserved words and modifiers (`function`, `class`, `public`, ...).
    Keyword,
    /// String literals, heredoc and nowdoc bodies.
    String,
    /// Integer and float literals.
    Number,
    /// `//`, `#` and `/* */` comments.
    Comment,
    /// `/** */` documentation comments.
    DocComment,
    /// Variables (`$name`).
    Variable,
    /// User constants (`FOO`, `const X`).
    Constant,
    /// Built-in constants (`true`, `false`, `null`, `__LINE__`).
    BuiltinConstant,
    /// Class, interface, trait and enum names, builtin types and namespaces.
    Type,
    /// Function and method names.
    Function,
    /// Property names.
    Property,
    /// PHP open/close tags (`<?php`, `?>`) and Twig delimiters (`{{`, `{%`, `{#`).
    PhpTag,
    /// HTML and CSS tag names, JSX elements.
    Tag,
    /// HTML and CSS attribute names.
    Attribute,
    /// HTML attribute values.
    AttributeValue,
    /// YAML mapping keys.
    Key,
}

impl HighlightGroup {
    /// Maps a capture name of the PHP highlight query to a group.
    pub(crate) fn from_capture(name: &str) -> Option<Self> {
        Some(match name {
            "keyword" => Self::Keyword,
            "string" => Self::String,
            "number" => Self::Number,
            "comment" => Self::Comment,
            "variable" | "variable.builtin" => Self::Variable,
            "constant" => Self::Constant,
            "constant.builtin" => Self::BuiltinConstant,
            "type" | "type.builtin" | "module" | "module.builtin" | "constructor" => Self::Type,
            "function" | "function.method" | "function.builtin" => Self::Function,
            "property" => Self::Property,
            "tag" => Self::PhpTag,
            _ => return None,
        })
    }
}

/// A highlighted byte range. Spans returned by the highlighter are sorted and never overlap.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HighlightSpan {
    /// UTF-8 byte range in the text.
    pub range: Range<usize>,
    /// The token class.
    pub group: HighlightGroup,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_known_captures() {
        assert_eq!(
            HighlightGroup::from_capture("keyword"),
            Some(HighlightGroup::Keyword)
        );
        assert_eq!(
            HighlightGroup::from_capture("variable.builtin"),
            Some(HighlightGroup::Variable)
        );
        assert_eq!(
            HighlightGroup::from_capture("function.method"),
            Some(HighlightGroup::Function)
        );
        assert_eq!(HighlightGroup::from_capture("operator"), None);
    }
}
