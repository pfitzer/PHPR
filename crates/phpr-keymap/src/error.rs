//! Error types of the action system and the keymap.

/// A keystroke or shortcut written in PhpStorm's keymap syntax could not be parsed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ParseError {
    /// The text is empty.
    #[error("empty keystroke")]
    Empty,
    /// A token before the last one is not a modifier.
    #[error("unknown modifier `{0}`")]
    UnknownModifier(String),
    /// The last token is not a known key.
    #[error("unknown key `{0}`")]
    UnknownKey(String),
    /// A shortcut has more than two strokes.
    #[error("a shortcut has at most two keystrokes, found {0}")]
    TooManyStrokes(usize),
    /// A double-modifier shortcut names something that is not a modifier.
    #[error("`{0}` is not a modifier that can be pressed twice")]
    NotAModifier(String),
}

/// Errors returned when loading the action catalog or a keymap.
#[derive(Debug, thiserror::Error)]
pub enum LoadError {
    /// The data is not valid JSON or does not match the schema.
    #[error("invalid keymap data: {0}")]
    Json(#[from] serde_json::Error),
    /// A shortcut could not be parsed.
    #[error("action `{action}`: invalid shortcut `{shortcut}`: {source}")]
    Shortcut {
        /// The action the shortcut belongs to.
        action: String,
        /// The offending text.
        shortcut: String,
        /// Why parsing failed.
        source: ParseError,
    },
    /// A context requirement names an unknown context flag.
    #[error("action `{action}`: unknown context flag `{flag}`")]
    UnknownContext {
        /// The action with the requirement.
        action: String,
        /// The unknown flag.
        flag: String,
    },
    /// Two actions in the catalog share an id.
    #[error("duplicate action id `{0}`")]
    DuplicateAction(String),
}

/// Errors returned when dispatching an action.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DispatchError {
    /// No action with this id is registered.
    #[error("unknown action `{0}`")]
    Unknown(String),
}
