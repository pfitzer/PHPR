//! PHPR application entry point.

// Release builds on Windows are GUI processes: no console window next to the main window.
// Debug builds keep the console so that `cargo run` shows the log output.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod cli;
mod log_file;
mod logging;
mod startup;

use std::io::Write as _;

use anyhow::{Context as _, Result};

fn main() -> Result<()> {
    if cli::asks_for_version(std::env::args().skip(1)) {
        writeln!(std::io::stdout(), "phpr {}", env!("CARGO_PKG_VERSION"))?;
        return Ok(());
    }
    let log_dir = logging::init()?;
    let result = run(log_dir);
    // A start that fails must leave a trace in the log file too.
    if let Err(err) = &result {
        tracing::error!("{err:#}");
    }
    result
}

fn run(log_dir: Option<std::path::PathBuf>) -> Result<()> {
    let cli = cli::parse(std::env::args().skip(1), std::env::var(cli::THEME_ENV).ok())
        .context("invalid command line")?;
    let mut options = startup::prepare(cli);
    options.log_dir = log_dir;
    tracing::info!(
        version = env!("CARGO_PKG_VERSION"),
        theme = ?options.theme,
        "PHPR starting"
    );
    phpr_ui::run(options).context("failed to start the UI")
}
