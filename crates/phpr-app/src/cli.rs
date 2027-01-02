//! Command line and environment parsing.

use std::path::PathBuf;

use anyhow::{Result, anyhow, bail};
use phpr_ui::ThemeKind;

/// Environment variable that selects the theme (`darcula` or `light`).
pub(crate) const THEME_ENV: &str = "PHPR_THEME";

/// What the command line and the environment ask for. `None` means "not specified": the saved
/// settings and then the default decide.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct CliOptions {
    /// The requested theme.
    pub(crate) theme: Option<ThemeKind>,
    /// The file to open.
    pub(crate) file: Option<PathBuf>,
}

/// Whether the only argument is `--version`, which prints the version instead of starting.
pub(crate) fn asks_for_version(args: impl IntoIterator<Item = String>) -> bool {
    args.into_iter().eq(["--version"])
}

/// Parses `--theme <name>` / `--theme=<name>` (the environment value is the fallback) and an
/// optional file to open.
pub(crate) fn parse(
    args: impl IntoIterator<Item = String>,
    env_theme: Option<String>,
) -> Result<CliOptions> {
    let mut theme = env_theme;
    let mut file = None;
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        if let Some(value) = arg.strip_prefix("--theme=") {
            theme = Some(value.to_owned());
        } else if arg == "--theme" {
            theme = Some(
                args.next()
                    .ok_or_else(|| anyhow!("--theme needs a value"))?,
            );
        } else if arg.starts_with('-') {
            bail!("unknown argument {arg:?}; supported: --version, --theme <darcula|light> [file]");
        } else if file.replace(PathBuf::from(&arg)).is_some() {
            bail!("only one file can be opened; got another: {arg:?}");
        }
    }
    let theme = theme.map(|name| name.parse::<ThemeKind>()).transpose()?;
    Ok(CliOptions { theme, file })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_args(args: &[&str], env: Option<&str>) -> Result<CliOptions> {
        parse(args.iter().map(|a| (*a).to_owned()), env.map(str::to_owned))
    }

    #[test]
    fn theme_is_unspecified_by_default() {
        assert_eq!(parse_args(&[], None).unwrap().theme, None);
    }

    #[test]
    fn reads_theme_from_flag_and_environment() {
        assert_eq!(
            parse_args(&["--theme", "light"], None).unwrap().theme,
            Some(ThemeKind::Light)
        );
        assert_eq!(
            parse_args(&["--theme=light"], None).unwrap().theme,
            Some(ThemeKind::Light)
        );
        assert_eq!(
            parse_args(&[], Some("light")).unwrap().theme,
            Some(ThemeKind::Light)
        );
    }

    #[test]
    fn flag_overrides_environment() {
        let options = parse_args(&["--theme=darcula"], Some("light")).unwrap();
        assert_eq!(options.theme, Some(ThemeKind::Darcula));
    }

    #[test]
    fn reads_the_file_to_open() {
        let options = parse_args(&["--theme=light", "src/index.php"], None).unwrap();
        assert_eq!(options.file, Some(PathBuf::from("src/index.php")));
        assert_eq!(parse_args(&[], None).unwrap().file, None);
        assert!(parse_args(&["a.php", "b.php"], None).is_err());
    }

    #[test]
    fn the_version_is_asked_for_alone() {
        let asks = |args: &[&str]| asks_for_version(args.iter().map(|a| (*a).to_owned()));
        assert!(asks(&["--version"]));
        assert!(!asks(&[]));
        assert!(!asks(&["--version", "a.php"]));
        assert!(!asks(&["a.php"]));
    }

    #[test]
    fn rejects_unknown_input() {
        assert!(parse_args(&["--bogus"], None).is_err());
        assert!(parse_args(&["--theme"], None).is_err());
        assert!(parse_args(&["--theme", "solarized"], None).is_err());
    }
}
