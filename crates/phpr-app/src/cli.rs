//! Command line and environment parsing.

use anyhow::{Result, anyhow, bail};
use phpr_ui::ThemeKind;

/// Environment variable that selects the theme (`darcula` or `light`).
pub(crate) const THEME_ENV: &str = "PHPR_THEME";

/// What the command line and the environment ask for. `None` means "not specified": the saved
/// settings and then the default decide.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct CliOptions {
    /// The requested theme.
    pub(crate) theme: Option<ThemeKind>,
}

/// Parses `--theme <name>` / `--theme=<name>`; the environment value is the fallback.
pub(crate) fn parse(
    args: impl IntoIterator<Item = String>,
    env_theme: Option<String>,
) -> Result<CliOptions> {
    let mut theme = env_theme;
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        if let Some(value) = arg.strip_prefix("--theme=") {
            theme = Some(value.to_owned());
        } else if arg == "--theme" {
            theme = Some(
                args.next()
                    .ok_or_else(|| anyhow!("--theme needs a value"))?,
            );
        } else {
            bail!("unknown argument {arg:?}; supported: --theme <darcula|light>");
        }
    }
    let theme = theme.map(|name| name.parse::<ThemeKind>()).transpose()?;
    Ok(CliOptions { theme })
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
    fn rejects_unknown_input() {
        assert!(parse_args(&["--bogus"], None).is_err());
        assert!(parse_args(&["--theme"], None).is_err());
        assert!(parse_args(&["--theme", "solarized"], None).is_err());
    }
}
