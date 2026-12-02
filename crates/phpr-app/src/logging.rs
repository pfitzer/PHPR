//! Logging setup based on `tracing`.

use anyhow::{Result, anyhow};
use tracing_subscriber::EnvFilter;

/// Environment variable that controls the log filter (same syntax as `RUST_LOG`).
pub(crate) const LOG_ENV: &str = "PHPR_LOG";

/// Default log filter used when [`LOG_ENV`] is unset.
pub(crate) const DEFAULT_FILTER: &str = "info";

/// Builds the log filter from the given directive, falling back to [`DEFAULT_FILTER`].
pub(crate) fn build_filter(directive: Option<&str>) -> Result<EnvFilter> {
    EnvFilter::try_new(directive.unwrap_or(DEFAULT_FILTER))
        .map_err(|err| anyhow!("invalid log filter: {err}"))
}

/// Installs the global `tracing` subscriber. Call once at startup.
pub(crate) fn init() -> Result<()> {
    let directive = std::env::var(LOG_ENV).ok();
    let filter = build_filter(directive.as_deref())?;
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(true)
        .try_init()
        .map_err(|err| anyhow!("failed to install log subscriber: {err}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_filter_is_valid() {
        assert!(build_filter(None).is_ok());
    }

    #[test]
    fn custom_filter_is_accepted() {
        assert!(build_filter(Some("phpr_app=debug,warn")).is_ok());
    }

    #[test]
    fn invalid_filter_is_rejected() {
        assert!(build_filter(Some("phpr_app=notalevel")).is_err());
    }
}
