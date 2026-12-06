//! The languages that can be highlighted and their grammars.

use std::sync::{Arc, Mutex, PoisonError};

use tree_sitter::Query;

use crate::{HighlightGroup, SyntaxError};

/// A language with a tree-sitter grammar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Language {
    /// PHP, with the HTML around the `<?php` tags.
    Php,
    /// JavaScript and JSX.
    JavaScript,
    /// TypeScript.
    TypeScript,
    /// TypeScript with JSX.
    Tsx,
    /// HTML, with `<script>` and `<style>` blocks in their own language.
    Html,
    /// CSS.
    Css,
    /// SCSS.
    Scss,
    /// Less.
    Less,
    /// YAML.
    Yaml,
    /// Twig templates, with HTML around the Twig syntax.
    Twig,
}

/// Mapping keys of YAML; they come before the generic scalar patterns, which would win otherwise.
const YAML_KEYS: &str = r#"
(block_mapping_pair key: (flow_node [(double_quote_scalar) (single_quote_scalar)] @property))
(block_mapping_pair key: (flow_node (plain_scalar (string_scalar) @property)))
(flow_mapping (_ key: (flow_node [(double_quote_scalar) (single_quote_scalar)] @property)))
(flow_mapping (_ key: (flow_node (plain_scalar (string_scalar) @property))))
"#;

/// What SCSS adds to CSS (the grammar of `tree-sitter-scss` ships a query that colors every plain
/// value as a string, which is not what an editor wants). Comes first, so it wins ties.
const SCSS_EXTRA: &str = r#"
(js_comment) @comment
(variable) @variable
(mixin_statement name: (identifier) @function)
(function_statement name: (identifier) @function)
(include_statement (identifier) @function)
((property_name) @variable (#match? @variable "^\$"))
[
  "@at-root" "@debug" "@error" "@extend" "@forward" "@mixin" "@use" "@warn" "@function"
  "@return" "@include" "@while" "@each" "@for" "from" "through" "in"
] @keyword
"#;

/// What Less adds to CSS.
const LESS_EXTRA: &str = r#"
(js_comment) @comment
(variable) @variable
(mixin_definition (class_name) @function)
(mixin_statement (function_name) @function)
((property_name) @variable (#match? @variable "^@"))
["@import" "@namespace" "@charset"] @keyword
"#;

impl Language {
    /// The language of a file extension (case-insensitive), `None` if it is not highlighted.
    #[must_use]
    pub fn from_extension(extension: &str) -> Option<Self> {
        Some(match extension.to_ascii_lowercase().as_str() {
            "php" | "phtml" | "inc" | "php3" | "php4" | "php5" | "php7" | "phps" => Self::Php,
            "js" | "jsx" | "mjs" | "cjs" => Self::JavaScript,
            "ts" | "mts" | "cts" => Self::TypeScript,
            "tsx" => Self::Tsx,
            "html" | "htm" | "xhtml" => Self::Html,
            "css" => Self::Css,
            "scss" => Self::Scss,
            "less" => Self::Less,
            "yml" | "yaml" => Self::Yaml,
            "twig" => Self::Twig,
            _ => return None,
        })
    }

    fn grammar(self) -> tree_sitter::Language {
        match self {
            Self::Php => tree_sitter_php::LANGUAGE_PHP.into(),
            Self::JavaScript => tree_sitter_javascript::LANGUAGE.into(),
            Self::TypeScript => tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
            Self::Tsx => tree_sitter_typescript::LANGUAGE_TSX.into(),
            Self::Html => tree_sitter_html::LANGUAGE.into(),
            Self::Css => tree_sitter_css::LANGUAGE.into(),
            Self::Scss => tree_sitter_scss::language(),
            Self::Less => tree_sitter_less::language(),
            Self::Yaml => tree_sitter_yaml::LANGUAGE.into(),
            Self::Twig => tree_sitter_jinja_dialects::LANGUAGE.into(),
        }
    }

    /// The highlight query. TypeScript's query only adds to the JavaScript one. Where two patterns
    /// match the same node the earlier one wins, so more specific patterns come first.
    fn query_source(self) -> String {
        use tree_sitter_javascript::{HIGHLIGHT_QUERY, JSX_HIGHLIGHT_QUERY};
        match self {
            Self::Php => tree_sitter_php::HIGHLIGHTS_QUERY.to_owned(),
            Self::JavaScript => format!("{JSX_HIGHLIGHT_QUERY}\n{HIGHLIGHT_QUERY}"),
            Self::TypeScript => format!(
                "{HIGHLIGHT_QUERY}\n{}",
                tree_sitter_typescript::HIGHLIGHTS_QUERY
            ),
            Self::Tsx => format!(
                "{JSX_HIGHLIGHT_QUERY}\n{HIGHLIGHT_QUERY}\n{}",
                tree_sitter_typescript::HIGHLIGHTS_QUERY
            ),
            Self::Html => format!(
                "(quoted_attribute_value) @string
{}",
                tree_sitter_html::HIGHLIGHTS_QUERY
            ),
            Self::Css => tree_sitter_css::HIGHLIGHTS_QUERY.to_owned(),
            Self::Scss => format!(
                "{SCSS_EXTRA}
{}",
                tree_sitter_css::HIGHLIGHTS_QUERY
            ),
            Self::Less => format!(
                "{LESS_EXTRA}
{}",
                tree_sitter_css::HIGHLIGHTS_QUERY
            ),
            Self::Yaml => format!(
                "{YAML_KEYS}
{}",
                tree_sitter_yaml::HIGHLIGHTS_QUERY
            ),
            // The delimiters of a comment belong to the comment, not to the tag color.
            Self::Twig => tree_sitter_jinja_dialects::HIGHLIGHTS_QUERY
                .replace("\"{#\" \"{#-\" \"{#~\" \"#}\" \"-#}\" \"~#}\"", ""),
        }
    }

    /// Maps a capture name of the highlight query to a group; `None` leaves the text plain.
    pub(crate) fn group(self, capture: &str) -> Option<HighlightGroup> {
        use HighlightGroup as G;
        match self {
            Self::Php => G::from_capture(capture),
            Self::JavaScript | Self::TypeScript | Self::Tsx => Some(match capture {
                "keyword" | "constant.builtin" | "variable.builtin" => G::Keyword,
                "string" | "string.special" => G::String,
                "number" => G::Number,
                "comment" => G::Comment,
                "constant" => G::Constant,
                "type" | "type.builtin" | "constructor" => G::Type,
                "function" | "function.method" | "function.builtin" => G::Function,
                "property" => G::Property,
                "tag" => G::Tag,
                "attribute" => G::Attribute,
                _ => return None,
            }),
            Self::Html => Some(match capture {
                "tag" | "tag.error" | "constant" => G::Tag,
                "attribute" => G::Attribute,
                "string" => G::AttributeValue,
                "comment" => G::Comment,
                _ => return None,
            }),
            Self::Css | Self::Scss | Self::Less => Some(match capture {
                "comment" => G::Comment,
                "tag" => G::Tag,
                "attribute" => G::Attribute,
                "property" => G::Property,
                "variable" => G::Variable,
                "function" => G::Function,
                "keyword" => G::Keyword,
                "string" => G::String,
                "number" | "string.special" | "type" => G::Number,
                _ => return None,
            }),
            Self::Twig => Some(match capture {
                "keyword" | "boolean" | "constant.builtin" => G::Keyword,
                "string" => G::String,
                "number" => G::Number,
                "comment" => G::Comment,
                "function" | "function.builtin" => G::Function,
                "property" => G::Property,
                // `{{`, `{%`, `{#` and their closing counterparts.
                "punctuation.special" => G::PhpTag,
                _ => return None,
            }),
            Self::Yaml => Some(match capture {
                "property" => G::Key,
                "string" => G::String,
                "number" => G::Number,
                "boolean" | "constant.builtin" | "attribute" => G::Keyword,
                "comment" => G::Comment,
                "label" => G::Variable,
                "type" => G::Type,
                _ => return None,
            }),
        }
    }
}

/// A grammar with its compiled highlight query, shared by all texts of the language.
pub(crate) struct Grammar {
    pub(crate) language: tree_sitter::Language,
    pub(crate) query: Query,
    /// Highlight group per capture index of `query`.
    pub(crate) groups: Vec<Option<HighlightGroup>>,
    /// Capture index of `variable.builtin`, which needs the text to be told apart.
    pub(crate) builtin_variable: Option<u32>,
}

/// Loads (once per process) the grammar of `language`.
///
/// # Errors
/// Returns an error if the grammar or the query cannot be loaded.
pub(crate) fn grammar(language: Language) -> Result<Arc<Grammar>, SyntaxError> {
    static CACHE: Mutex<Vec<(Language, Arc<Grammar>)>> = Mutex::new(Vec::new());
    let mut cache = CACHE.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((_, found)) = cache.iter().find(|(l, _)| *l == language) {
        return Ok(Arc::clone(found));
    }
    let grammar_language = language.grammar();
    let query = Query::new(&grammar_language, &language.query_source())?;
    let names = query.capture_names();
    let groups = names.iter().map(|name| language.group(name)).collect();
    let builtin_variable = names
        .iter()
        .position(|name| *name == "variable.builtin")
        .and_then(|i| u32::try_from(i).ok());
    let built = Arc::new(Grammar {
        language: grammar_language,
        query,
        groups,
        builtin_variable,
    });
    cache.push((language, Arc::clone(&built)));
    Ok(built)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_extensions() {
        assert_eq!(Language::from_extension("PHP"), Some(Language::Php));
        assert_eq!(Language::from_extension("jsx"), Some(Language::JavaScript));
        assert_eq!(Language::from_extension("tsx"), Some(Language::Tsx));
        assert_eq!(Language::from_extension("yml"), Some(Language::Yaml));
        assert_eq!(Language::from_extension("txt"), None);
    }

    #[test]
    fn every_query_compiles() {
        for language in [
            Language::Php,
            Language::JavaScript,
            Language::TypeScript,
            Language::Tsx,
            Language::Html,
            Language::Css,
            Language::Scss,
            Language::Less,
            Language::Yaml,
            Language::Twig,
        ] {
            assert!(grammar(language).is_ok(), "{language:?}");
        }
    }
}
