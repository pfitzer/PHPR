//! Command line and environment parsing.

use anyhow::{Result, anyhow, bail};
use phpr_ui::{AppOptions, ThemeKind};

/// Environment variable that selects the theme (`darcula` or `light`).
pub(crate) const THEME_ENV: &str = "PHPR_THEME";

/// Parses `--theme <name>` / `--theme=<name>`; the environment value is the fallback.
pub(crate) fn parse(
    args: impl IntoIterator<Item = String>,
    env_theme: Option<String>,
) -> Result<AppOptions> {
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
    let theme = match theme {
        Some(name) => name.parse::<ThemeKind>()?,
        None => ThemeKind::default(),
    };
    Ok(AppOptions { theme })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_args(args: &[&str], env: Option<&str>) -> Result<AppOptions> {
        parse(args.iter().map(|a| (*a).to_owned()), env.map(str::to_owned))
    }

    #[test]
    fn defaults_to_darcula() {
        assert_eq!(parse_args(&[], None).unwrap().theme, ThemeKind::Darcula);
    }

    #[test]
    fn reads_theme_from_flag_and_environment() {
        assert_eq!(
            parse_args(&["--theme", "light"], None).unwrap().theme,
            ThemeKind::Light
        );
        assert_eq!(
            parse_args(&["--theme=light"], None).unwrap().theme,
            ThemeKind::Light
        );
        assert_eq!(
            parse_args(&[], Some("light")).unwrap().theme,
            ThemeKind::Light
        );
    }

    #[test]
    fn flag_overrides_environment() {
        let options = parse_args(&["--theme=darcula"], Some("light")).unwrap();
        assert_eq!(options.theme, ThemeKind::Darcula);
    }

    #[test]
    fn rejects_unknown_input() {
        assert!(parse_args(&["--bogus"], None).is_err());
        assert!(parse_args(&["--theme"], None).is_err());
        assert!(parse_args(&["--theme", "solarized"], None).is_err());
    }
}
