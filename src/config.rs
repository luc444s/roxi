//! Persistent user configuration.
//!
//! The file lives at `$XDG_CONFIG_HOME/roxi/config` (falling back to
//! `$HOME/.config/roxi/config`) and uses a minimal `key = value` format:
//!
//! ```text
//! theme = nord-dark
//! ```

use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::terminal::ThemeKind;

/// Parsed contents of the Roxi configuration file.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Config {
    pub theme: Option<ThemeKind>,
}

impl Config {
    /// Load the configuration from the default XDG location.
    pub fn load() -> Self {
        match config_path() {
            Some(path) => Self::load_from(&path),
            None => Self::default(),
        }
    }

    /// Load a configuration file, ignoring missing or invalid entries.
    pub fn load_from(path: &Path) -> Self {
        let Ok(contents) = fs::read_to_string(path) else {
            return Self::default();
        };
        Self::parse(&contents)
    }

    /// Parse the `key = value` configuration format.
    pub fn parse(contents: &str) -> Self {
        let mut config = Self::default();
        for line in contents.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            if key.trim().eq_ignore_ascii_case("theme") {
                config.theme = ThemeKind::parse(value);
            }
        }
        config
    }
}

/// Resolve the active theme.
///
/// Precedence: a valid `ROXI_THEME` environment variable, then the saved
/// configuration, then Catppuccin Mocha.
pub fn resolve_theme() -> ThemeKind {
    let env_value = env::var("ROXI_THEME").ok();
    let saved = Config::load().theme;
    resolve_with(env_value.as_deref(), saved)
}

fn resolve_with(env_value: Option<&str>, saved: Option<ThemeKind>) -> ThemeKind {
    env_value
        .and_then(ThemeKind::parse)
        .or(saved)
        .unwrap_or_default()
}

/// Directory of the Roxi configuration file, following the XDG base directory
/// specification. Relative or empty values are ignored.
pub fn config_dir() -> Option<PathBuf> {
    config_dir_from(env::var_os("XDG_CONFIG_HOME"), env::var_os("HOME"))
}

fn config_dir_from(
    xdg_config_home: Option<std::ffi::OsString>,
    home: Option<std::ffi::OsString>,
) -> Option<PathBuf> {
    if let Some(value) = xdg_config_home {
        let path = PathBuf::from(value);
        if path.is_absolute() {
            return Some(path.join("roxi"));
        }
    }
    let home = home?;
    if home.is_empty() {
        return None;
    }
    Some(PathBuf::from(home).join(".config").join("roxi"))
}

/// Full path of the configuration file.
pub fn config_path() -> Option<PathBuf> {
    config_dir().map(|dir| dir.join("config"))
}

/// Persist `theme` to the default configuration location.
pub fn save_theme(theme: ThemeKind) -> io::Result<()> {
    let path = config_path().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            "neither XDG_CONFIG_HOME nor HOME is usable",
        )
    })?;
    save_theme_at(&path, theme)
}

/// Write the configuration file atomically by renaming a sibling temporary
/// file over the destination.
pub fn save_theme_at(path: &Path, theme: ThemeKind) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let contents = format!("# Roxi configuration\ntheme = {}\n", theme.name());
    let temp = path.with_extension(format!("tmp.{}", std::process::id()));
    fs::write(&temp, contents)?;
    match fs::rename(&temp, path) {
        Ok(()) => Ok(()),
        Err(err) => {
            let _ = fs::remove_file(&temp);
            Err(err)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    fn temp_file(label: &str) -> PathBuf {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!(
            "roxi-config-test-{}-{id}-{label}",
            std::process::id()
        ))
    }

    #[test]
    fn parses_comments_whitespace_and_unknown_values() {
        let config =
            Config::parse("# comment\n\n theme = Nord-Dark \ntheme = desconocido\nother = 1\n");
        assert_eq!(config.theme, None);

        let config = Config::parse("theme = nord\n");
        assert_eq!(config.theme, Some(ThemeKind::NordDark));

        let config = Config::parse("theme = blanco_y_negro\n");
        assert_eq!(config.theme, Some(ThemeKind::Mono));
    }

    #[test]
    fn saves_and_reloads_theme() {
        let path = temp_file("save");
        save_theme_at(&path, ThemeKind::NordDark).unwrap();
        let contents = fs::read_to_string(&path).unwrap();
        assert!(contents.contains("theme = nord-dark\n"));
        assert_eq!(Config::load_from(&path).theme, Some(ThemeKind::NordDark));

        save_theme_at(&path, ThemeKind::Mono).unwrap();
        assert_eq!(Config::load_from(&path).theme, Some(ThemeKind::Mono));

        let missing = temp_file("missing");
        assert_eq!(Config::load_from(&missing).theme, None);
        let _ = fs::remove_file(&path);
    }

    #[test]
    fn theme_precedence_is_env_then_saved_then_default() {
        assert_eq!(
            resolve_with(Some("mono"), Some(ThemeKind::NordDark)),
            ThemeKind::Mono
        );
        assert_eq!(
            resolve_with(Some("bogus"), Some(ThemeKind::NordDark)),
            ThemeKind::NordDark
        );
        assert_eq!(
            resolve_with(None, Some(ThemeKind::NordDark)),
            ThemeKind::NordDark
        );
        assert_eq!(resolve_with(None, None), ThemeKind::CatppuccinMocha);
    }

    #[test]
    fn follows_xdg_config_home_and_home_fallback() {
        let os = |value: &str| Some(std::ffi::OsString::from(value));
        assert_eq!(
            config_dir_from(os("relative/path"), os("/home/user")),
            Some(PathBuf::from("/home/user/.config/roxi"))
        );
        assert_eq!(
            config_dir_from(os("/tmp/xdg"), os("/home/user")),
            Some(PathBuf::from("/tmp/xdg/roxi"))
        );
        assert_eq!(
            config_dir_from(None, os("/home/user")),
            Some(PathBuf::from("/home/user/.config/roxi"))
        );
        assert_eq!(config_dir_from(os(""), os("")), None);
        assert_eq!(config_dir_from(None, None), None);
    }
}
