//! Text buffer, selections, undo/redo and the editor model. UI-independent.

/// Name of this crate, used in diagnostics and log targets.
pub const CRATE_NAME: &str = env!("CARGO_PKG_NAME");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crate_name_matches_package() {
        assert_eq!(CRATE_NAME, "phpr-editor");
    }
}
