//! The file watcher PHPR runs inside a WSL distribution; see `phpr_project::watch_helper`.

use std::io::Write as _;

fn main() -> std::io::Result<()> {
    if std::env::args().nth(1).as_deref() == Some("--version") {
        return writeln!(
            std::io::stdout(),
            "phpr-wsl-watch {}",
            env!("CARGO_PKG_VERSION")
        );
    }
    phpr_project::watch_helper::serve(std::io::stdin(), std::io::stdout().lock())
}
