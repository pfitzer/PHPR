//! Project model, virtual file system, file watching and ignore rules. UI-independent.

/// Name of this crate, used in diagnostics and log targets.
pub const CRATE_NAME: &str = env!("CARGO_PKG_NAME");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crate_name_matches_package() {
        assert_eq!(CRATE_NAME, "phpr-project");
    }
}
