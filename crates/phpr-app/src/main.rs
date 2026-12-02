//! PHPR application entry point.

mod logging;

use anyhow::Result;

fn main() -> Result<()> {
    logging::init()?;
    tracing::info!(
        version = env!("CARGO_PKG_VERSION"),
        crates = ?[phpr_editor::CRATE_NAME, phpr_syntax::CRATE_NAME, phpr_project::CRATE_NAME],
        "PHPR starting"
    );
    Ok(())
}
