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
    /// JSON, with comments (JSONC).
    Json,
    /// XML.
    Xml,
    /// SQL (one grammar for the dialects of MariaDB, MySQL, SQLite and others).
    Sql,
}

/// What XML is colored with: the tag names, the brackets around them and the prolog in the tag
/// color, attribute names and values as in HTML. Written for the node names of
/// `tree-sitter-xml`, which ships a query for another editor's captions.
const XML_QUERY: &str = r#"
(Comment) @comment
(STag (Name) @tag)
(ETag (Name) @tag)
(EmptyElemTag (Name) @tag)
(Attribute (Name) @attribute)
(Attribute (AttValue) @string)
(PseudoAtt (Name) @attribute)
(PseudoAtt (PseudoAttValue) @string)
(PI (PITarget) @tag)
(doctypedecl "DOCTYPE" @tag)
(XMLDecl "xml" @tag)
(XMLDecl ["version" "encoding" "standalone"] @attribute)
(XMLDecl (VersionNum) @string)
(XMLDecl (EncName) @string)
(XMLDecl ["\"" "'"] @string)
["<" ">" "</" "/>" "<?" "?>" "<!"] @tag
"#;

/// What SQL adds to the grammar's query: numbers (it colors every literal as a string) and the
/// names of called functions (it colors them as types, like table names) come first, so that they
/// win.
const SQL_EXTRA: &str = r#"
(invocation
  (object_reference
    name: (identifier) @function.call))
((literal) @number
  (#match? @number "^[-+]?[0-9]*[.]?[0-9]+([eE][-+]?[0-9]+)?$"))
"#;

/// What JSON is colored with. Keys come first: they are strings as well and would be colored as
/// such otherwise.
const JSON_QUERY: &str = r#"
(pair key: (string) @property)
(string) @string
(number) @number
[(true) (false) (null)] @constant.builtin
(comment) @comment
"#;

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
            "json" | "jsonc" | "geojson" | "webmanifest" => Self::Json,
            "sql" | "mysql" | "ddl" => Self::Sql,
            "xml" | "xsd" | "xsl" | "xslt" | "svg" | "plist" | "xliff" | "wsdl" | "csproj" => {
                Self::Xml
            }
            _ => return None,
        })
    }

    /// The language of a file by its name: the extension, where `.dist` (`phpunit.xml.dist`) is
    /// looked through to the extension before it.
    #[must_use]
    pub fn from_path(path: &std::path::Path) -> Option<Self> {
        let extension = path.extension()?.to_str()?;
        if extension.eq_ignore_ascii_case("dist") {
            let stem = std::path::Path::new(path.file_stem()?);
            return Self::from_extension(stem.extension()?.to_str()?);
        }
        Self::from_extension(extension)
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
            Self::Json => tree_sitter_json::LANGUAGE.into(),
            Self::Xml => tree_sitter_xml::LANGUAGE_XML.into(),
            Self::Sql => tree_sitter_sequel::LANGUAGE.into(),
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
            Self::Json => JSON_QUERY.to_owned(),
            Self::Xml => XML_QUERY.to_owned(),
            Self::Sql => format!(
                "{SQL_EXTRA}
{}",
                tree_sitter_sequel::HIGHLIGHTS_QUERY
            ),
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
            Self::Json => Some(match capture {
                "property" => G::Property,
                "string" => G::String,
                "number" => G::Number,
                "constant.builtin" => G::Keyword,
                "comment" => G::Comment,
                _ => return None,
            }),
            Self::Xml => Some(match capture {
                "tag" => G::Tag,
                "attribute" => G::Attribute,
                "string" => G::AttributeValue,
                "comment" => G::Comment,
                _ => return None,
            }),
            Self::Sql => Some(match capture {
                "keyword" | "keyword.operator" | "conditional" | "storageclass" | "attribute"
                | "boolean" => G::Keyword,
                "string" => G::String,
                "number" | "float" => G::Number,
                "comment" => G::Comment,
                "function.call" => G::Function,
                "type" | "type.builtin" | "type.qualifier" => G::Type,
                "field" => G::Property,
                "parameter" => G::Variable,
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
        assert_eq!(Language::from_extension("JSON"), Some(Language::Json));
        assert_eq!(Language::from_extension("svg"), Some(Language::Xml));
    }

    #[test]
    fn dist_files_have_the_language_of_the_extension_before() {
        use std::path::Path;
        assert_eq!(
            Language::from_path(Path::new("/p/phpunit.xml.dist")),
            Some(Language::Xml)
        );
        assert_eq!(
            Language::from_path(Path::new("composer.JSON.dist")),
            Some(Language::Json)
        );
        assert_eq!(
            Language::from_path(Path::new("a/b/index.php")),
            Some(Language::Php)
        );
        // Nothing to look through to.
        assert_eq!(Language::from_path(Path::new(".env.dist")), None);
        assert_eq!(Language::from_path(Path::new("x.dist")), None);
        assert_eq!(Language::from_path(Path::new("Makefile")), None);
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
