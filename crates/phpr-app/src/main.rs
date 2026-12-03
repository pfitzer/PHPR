//! PHPR application entry point.

mod cli;
mod logging;
mod startup;

use anyhow::{Context as _, Result};

fn main() -> Result<()> {
    logging::init()?;
    let cli = cli::parse(std::env::args().skip(1), std::env::var(cli::THEME_ENV).ok())
        .context("invalid command line")?;
    let options = startup::prepare(cli);
    tracing::info!(
        version = env!("CARGO_PKG_VERSION"),
        theme = ?options.theme,
        "PHPR starting"
    );
    phpr_ui::run(options).context("failed to start the UI")
}
