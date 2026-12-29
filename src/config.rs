//! User configuration: a small TOML file plus the command-line parsing that
//! locates it.
//!
//! The file lives at `~/.hawkshaw/config.toml` by default and may be pointed
//! elsewhere with `--config <path>`. It selects the colour [`Theme`], the
//! view [`ViewPref`], and the bookmark shape; every key is optional and falls back
//! to the original defaults. Parsing and loading live in the library (not the coverage-excluded
//! binary) so they are unit-testable.

use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use serde::Deserialize;

use crate::model::ViewPref;
use crate::theme::Theme;

/// The deserialised config file. Missing keys take their type default
/// (`theme = "default"`, `view = "auto"`, `powerline = false`); unknown keys are rejected so a
/// typo such as `screen = …` fails loudly rather than being silently ignored.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Config {
    /// Active colour scheme.
    pub theme: Theme,
    /// View preference: `auto` (pick from terminal width), `split`, or `inline`.
    pub view: ViewPref,
    /// Whether the terminal's font has the Powerline symbols.
    pub powerline: bool,
}

/// `<home>/.hawkshaw/config.toml`.
fn config_path_in(home: &Path) -> PathBuf {
    home.join(".hawkshaw").join("config.toml")
}

/// The default config location, `~/.hawkshaw/config.toml`. `None` when the home
/// directory cannot be determined.
pub fn default_path() -> Option<PathBuf> {
    dirs::home_dir().map(|home| config_path_in(&home))
}

/// Load configuration. With an explicit `path` (from `--config`) the file must
/// exist and parse. With no path the default location is used, and a *missing*
/// file is not an error — the built-in defaults apply. A present-but-malformed
/// file always errors, so typos surface before the alternate screen opens.
pub fn load(path: Option<&Path>) -> Result<Config> {
    // Resolve `$HOME` here (untestable glue) and delegate the real work to
    // `load_with_home`, which the tests drive with an injected home directory —
    // mirroring `git::excludes`, so config tests never mutate shared `HOME`.
    load_with_home(path, dirs::home_dir().as_deref())
}

/// The testable core of [`load`]: the default location is derived from `home`
/// rather than the process environment.
fn load_with_home(path: Option<&Path>, home: Option<&Path>) -> Result<Config> {
    let (path, required) = match path {
        Some(p) => (p.to_path_buf(), true),
        None => (
            config_path_in(home.context("could not determine the home directory")?),
            false,
        ),
    };
    match std::fs::read_to_string(&path) {
        Ok(text) => {
            toml::from_str(&text).with_context(|| format!("invalid config at {}", path.display()))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound && !required => Ok(Config::default()),
        Err(e) => Err(e).with_context(|| format!("could not read config at {}", path.display())),
    }
}

/// The parsed command line. The binary acts on `version`/`help` first; otherwise
/// it loads the config at `config_path` (or the default location when `None`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Args {
    pub config_path: Option<PathBuf>,
    pub help: bool,
    pub version: bool,
}

/// Parse the program arguments (already excluding argv[0]). Accepts
/// `--version`/`-V`, `--help`/`-h`, and `--config <path>` (or `--config=<path>`);
/// any other argument is an error. Takes a concrete slice rather than a generic
/// iterator so it has a single monomorphisation.
pub fn parse_args(args: &[String]) -> Result<Args> {
    let mut parsed = Args::default();
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--version" | "-V" => parsed.version = true,
            "--help" | "-h" => parsed.help = true,
            "--config" => {
                let p = it.next().context("--config requires a path argument")?;
                parsed.config_path = Some(PathBuf::from(p));
            }
            other if other.starts_with("--config=") => {
                parsed.config_path = Some(PathBuf::from(&other["--config=".len()..]));
            }
            other => bail!("unknown argument: {other}"),
        }
    }
    Ok(parsed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn write_config(body: &str) -> tempfile::NamedTempFile {
        let mut f = tempfile::NamedTempFile::new().unwrap();
        f.write_all(body.as_bytes()).unwrap();
        f
    }

    #[test]
    fn full_config_parses_every_key() {
        let f = write_config("theme = \"noir\"\nview = \"inline\"\npowerline = true\n");
        let cfg = load(Some(f.path())).unwrap();
        assert_eq!(cfg.theme, Theme::Noir);
        assert_eq!(cfg.view, ViewPref::Inline);
        assert!(cfg.powerline);
    }

    #[test]
    fn missing_keys_fall_back_to_defaults() {
        let f = write_config("theme = \"minimal\"\n");
        let cfg = load(Some(f.path())).unwrap();
        assert_eq!(cfg.theme, Theme::Minimal);
        assert_eq!(cfg.view, ViewPref::Auto); // defaulted
    }

    #[test]
    fn high_contrast_is_accepted_as_an_alias_of_default() {
        // The old `high-contrast` theme became the default; the name still
        // deserialises (to Default) so existing configs keep working.
        let f = write_config("theme = \"high-contrast\"\n");
        assert_eq!(load(Some(f.path())).unwrap().theme, Theme::Default);
    }

    #[test]
    fn empty_file_is_all_defaults() {
        let f = write_config("");
        assert_eq!(load(Some(f.path())).unwrap(), Config::default());
    }

    #[test]
    fn unknown_theme_value_is_an_error() {
        let f = write_config("theme = \"solarized\"\n");
        assert!(load(Some(f.path())).is_err());
    }

    #[test]
    fn unknown_key_is_rejected() {
        // `screen` is the kind of plausible typo deny_unknown_fields guards.
        let f = write_config("screen = \"inline\"\n");
        assert!(load(Some(f.path())).is_err());
    }

    #[test]
    fn malformed_toml_is_an_error() {
        let f = write_config("theme = = nonsense");
        assert!(load(Some(f.path())).is_err());
    }

    #[test]
    fn explicit_missing_path_errors() {
        let err = load(Some(Path::new("/no/such/hawkshaw.toml"))).is_err();
        assert!(err);
    }

    #[test]
    fn default_location_missing_is_not_an_error() {
        // No explicit path + a home with no config file → built-in defaults,
        // exercised via an injected home so the real `$HOME` is untouched.
        let home = tempfile::tempdir().unwrap();
        assert_eq!(
            load_with_home(None, Some(home.path())).unwrap(),
            Config::default()
        );
    }

    #[test]
    fn default_location_is_read_when_present() {
        let home = tempfile::tempdir().unwrap();
        let cfg_path = config_path_in(home.path());
        std::fs::create_dir_all(cfg_path.parent().unwrap()).unwrap();
        std::fs::write(&cfg_path, "theme = \"noir\"\n").unwrap();
        let cfg = load_with_home(None, Some(home.path())).unwrap();
        assert_eq!(cfg.theme, Theme::Noir);
    }

    #[test]
    fn unknown_home_directory_is_an_error() {
        assert!(load_with_home(None, None).is_err());
    }

    #[test]
    fn default_path_ends_with_expected_location() {
        let p = default_path().expect("home dir available in the test env");
        assert!(p.ends_with(".hawkshaw/config.toml"));
    }

    fn argv(parts: &[&str]) -> Vec<String> {
        parts.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn parse_args_reads_version_and_help() {
        assert!(parse_args(&argv(&["--version"])).unwrap().version);
        assert!(parse_args(&argv(&["-V"])).unwrap().version);
        assert!(parse_args(&argv(&["--help"])).unwrap().help);
        assert!(parse_args(&argv(&["-h"])).unwrap().help);
    }

    #[test]
    fn parse_args_reads_config_in_both_forms() {
        let a = parse_args(&argv(&["--config", "/tmp/a.toml"])).unwrap();
        assert_eq!(a.config_path, Some(PathBuf::from("/tmp/a.toml")));
        let b = parse_args(&argv(&["--config=/tmp/b.toml"])).unwrap();
        assert_eq!(b.config_path, Some(PathBuf::from("/tmp/b.toml")));
    }

    #[test]
    fn parse_args_defaults_are_empty() {
        assert_eq!(parse_args(&argv(&[])).unwrap(), Args::default());
    }

    #[test]
    fn parse_args_config_without_value_errors() {
        assert!(parse_args(&argv(&["--config"])).is_err());
    }

    #[test]
    fn parse_args_rejects_unknown_argument() {
        assert!(parse_args(&argv(&["--frobnicate"])).is_err());
    }
}
