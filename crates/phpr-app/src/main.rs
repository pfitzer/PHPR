//! PHPR application entry point.

mod cli;
mod logging;

use anyhow::{Context as _, Result};

fn main() -> Result<()> {
    logging::init()?;
    let options = cli::parse(std::env::args().skip(1), std::env::var(cli::THEME_ENV).ok())
        .context("invalid command line")?;
    tracing::info!(
        version = env!("CARGO_PKG_VERSION"),
        theme = ?options.theme,
        "PHPR starting"
    );
    phpr_ui::run(options).context("failed to start the UI")
}
