//! Lexing, parsing and syntax highlighting for PHP, JavaScript, TypeScript, HTML, CSS, YAML and
//! the languages embedded in them.
//!
//! This crate is UI-independent. Offsets are **UTF-8 byte offsets** into the text; converting
//! to and from the `char` offsets of `phpr-editor` is the job of the integration layer.
//!
//! - [`Syntax`] holds a text and its incrementally updated tree-sitter parse tree and answers
//!   highlight queries for a byte range.
//! - [`SyntaxWorker`] runs a [`Syntax`] on a background thread so that parsing never blocks
//!   the UI thread.
//! - [`SyntaxTheme`] maps [`HighlightGroup`]s to colors and font styles of PhpStorm's color
//!   schemes (see `docs/parity/php-highlighting.md`).

mod analysis;
mod declaration;
mod error;
mod folding;
mod group;
mod language;
mod phpdoc;
mod statement;
mod syntax;
mod theme;
mod web_completion;
mod worker;

/// Name of this crate, used in diagnostics and log targets.
pub const CRATE_NAME: &str = env!("CARGO_PKG_NAME");

pub use analysis::{Analysis, analyze, analyze_as};
pub use declaration::{Declaration, declaration_at};
pub use error::SyntaxError;
pub use group::{HighlightGroup, HighlightSpan};
pub use language::Language;
pub use phpdoc::phpdoc_tags;
pub use statement::{StatementMove, statement_move};
pub use syntax::{Syntax, TextEdit};
pub use theme::{Rgb, SyntaxTheme, TextStyle};
pub use web_completion::{WebCompletion, WebItem, WebKind, complete_web};
pub use worker::{HighlightResponse, SyntaxWorker};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crate_name_matches_package() {
        assert_eq!(CRATE_NAME, "phpr-syntax");
    }
}
