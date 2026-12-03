//! The action system and the PhpStorm default keymap.
//!
//! Everything the user can trigger goes through a named [`Action`] (same IDs as PhpStorm). A
//! [`Keymap`] maps [`Shortcut`]s to action IDs and a [`KeymapResolver`] turns keystrokes into
//! actions. The crate is UI-independent; `phpr-ui` bridges the toolkit's key events to it.

mod action;
mod error;
mod key;
mod keymap;
mod menu;
mod navigator;
mod resolver;
mod shortcut;

pub use action::{
    Action, ActionEvent, ActionId, ActionRegistry, Context, ContextFlag, DispatchOutcome, Handler,
    Predicate,
};
pub use error::{DispatchError, LoadError, ParseError};
pub use key::{Key, Keystroke, Modifier, Modifiers, NamedKey};
pub use keymap::{Binding, Conflict, Keymap, Platform};
pub use menu::{MainMenu, Menu, MenuItem};
pub use navigator::{MenuHost, MenuNavigator, RegistryHost, is_item_available};
pub use resolver::{DoubleModifierDetector, KeymapResolver, Resolution};
pub use shortcut::Shortcut;
