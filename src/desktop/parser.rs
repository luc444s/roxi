//! Parser for freedesktop.org desktop entry files.
//!
//! Only the `[Desktop Entry]` group is interpreted; `[Desktop Action ...]`
//! groups are deliberately ignored in Phase 1.0. The parser is pure: it does
//! not touch the filesystem, environment or locale, which makes it trivial to
//! test and reuse.

use std::fmt;

/// A parsed `[Desktop Entry]` of `Type=Application`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesktopEntry {
    /// Localized application name (`Name`).
    pub name: String,
    /// Localized generic name (`GenericName`), if any.
    pub generic_name: Option<String>,
    /// Localized search keywords (`Keywords`).
    pub keywords: Vec<String>,
    /// Raw, unexpanded `Exec` value.
    pub exec: String,
    /// Icon name or absolute path (`Icon`), used by the `%i` field code.
    pub icon: Option<String>,
    /// Whether the application needs a terminal emulator (`Terminal`).
    pub terminal: bool,
    /// Optional executable that must exist for the entry to be shown.
    pub try_exec: Option<String>,
    /// Working directory (`Path`), if declared.
    pub working_dir: Option<String>,
    /// Hidden entries are treated as deleted and shadow lower-precedence files.
    pub hidden: bool,
    /// Entries that should not be shown in menus.
    pub no_display: bool,
    /// Show only in these desktop environments (`OnlyShowIn`).
    pub only_show_in: Vec<String>,
    /// Never show in these desktop environments (`NotShowIn`).
    pub not_show_in: Vec<String>,
}

/// Reasons why a desktop file is not a usable application entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParseError {
    MissingGroup,
    NotApplication(String),
    MissingKey(&'static str),
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingGroup => write!(f, "missing [Desktop Entry] group"),
            Self::NotApplication(kind) => write!(f, "unsupported Type={kind}"),
            Self::MissingKey(key) => write!(f, "missing required key {key}"),
        }
    }
}

impl std::error::Error for ParseError {}

/// Parse a desktop file using an ordered list of locale candidates such as
/// `["es_MX", "es"]`. The unlocalized key is always the final fallback.
pub fn parse_desktop(content: &str, locale_keys: &[String]) -> Result<DesktopEntry, ParseError> {
    let mut entries: Vec<(String, String)> = Vec::new();
    let mut saw_group = false;
    let mut in_main_group = false;

    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            in_main_group = line == "[Desktop Entry]";
            if in_main_group {
                saw_group = true;
            }
            continue;
        }
        if !in_main_group {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        if key.is_empty() {
            continue;
        }
        entries.push((key.to_owned(), value.trim().to_owned()));
    }

    if !saw_group {
        return Err(ParseError::MissingGroup);
    }

    let get = |key: &str| lookup(&entries, key, locale_keys);
    let get_string = |key: &str| get(key).map(unescape).filter(|v| !v.is_empty());
    let get_bool = |key: &str| {
        get(key)
            .map(unescape)
            .is_some_and(|value| value.eq_ignore_ascii_case("true"))
    };
    let get_list = |key: &str| get(key).map(parse_list).unwrap_or_default();

    match get("Type") {
        Some("Application") => {}
        Some(kind) => return Err(ParseError::NotApplication(unescape(kind))),
        None => return Err(ParseError::MissingKey("Type")),
    }

    let name = get_string("Name").ok_or(ParseError::MissingKey("Name"))?;
    let exec = get_string("Exec").ok_or(ParseError::MissingKey("Exec"))?;

    Ok(DesktopEntry {
        name,
        generic_name: get_string("GenericName"),
        keywords: get_list("Keywords"),
        exec,
        icon: get_string("Icon"),
        terminal: get_bool("Terminal"),
        try_exec: get_string("TryExec"),
        working_dir: get_string("Path"),
        hidden: get_bool("Hidden"),
        no_display: get_bool("NoDisplay"),
        only_show_in: get_list("OnlyShowIn"),
        not_show_in: get_list("NotShowIn"),
    })
}

fn lookup<'a>(
    entries: &'a [(String, String)],
    key: &str,
    locale_keys: &[String],
) -> Option<&'a str> {
    for locale in locale_keys {
        let expected = format!("{key}[{locale}]");
        if let Some((_, value)) = entries.iter().rev().find(|(k, _)| k == &expected) {
            return Some(value);
        }
    }
    entries
        .iter()
        .rev()
        .find(|(k, _)| k == key)
        .map(|(_, value)| value.as_str())
}

/// Apply the escape sequences defined by the desktop entry specification.
pub fn unescape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            if let Some(next) = chars.next() {
                out.push(unescape_char(next));
            }
        } else {
            out.push(ch);
        }
    }
    out
}

fn unescape_char(ch: char) -> char {
    match ch {
        's' => ' ',
        'n' => '\n',
        't' => '\t',
        'r' => '\r',
        '\\' => '\\',
        ';' => ';',
        other => other,
    }
}

/// Parse a semicolon-separated list, honouring `\;` as a literal semicolon.
fn parse_list(value: &str) -> Vec<String> {
    let mut result = Vec::new();
    let mut current = String::new();
    let mut chars = value.chars();
    while let Some(ch) = chars.next() {
        match ch {
            '\\' => {
                if let Some(next) = chars.next() {
                    current.push(unescape_char(next));
                }
            }
            ';' => {
                if !current.is_empty() {
                    result.push(std::mem::take(&mut current));
                }
            }
            _ => current.push(ch),
        }
    }
    if !current.is_empty() {
        result.push(current);
    }
    result
}

/// Build locale candidates from raw environment values in priority order.
///
/// `LANGUAGE` may contain a colon-separated list. Encoding suffixes (`.UTF-8`)
/// and modifiers (`@euro`) are stripped; a language-only fallback is added
/// (`es_MX` -> `es`). The `C` and `POSIX` locales produce no candidates.
pub fn locale_keys_from_values(values: &[&str]) -> Vec<String> {
    let mut keys = Vec::new();
    for value in values {
        for part in value.split(':') {
            let normalized = normalize_locale(part);
            let Some(normalized) = normalized else {
                continue;
            };
            if !keys.contains(&normalized) {
                keys.push(normalized.clone());
            }
            if let Some((language, _)) = normalized.split_once('_') {
                let language = language.to_owned();
                if !keys.contains(&language) {
                    keys.push(language);
                }
            }
        }
    }
    keys
}

fn normalize_locale(raw: &str) -> Option<String> {
    let raw = raw.trim();
    if raw.is_empty() || raw == "C" || raw == "POSIX" {
        return None;
    }
    let without_modifier = raw.split('@').next().unwrap_or(raw);
    let without_encoding = without_modifier
        .split('.')
        .next()
        .unwrap_or(without_modifier);
    let normalized = without_encoding.replace('-', "_");
    if normalized.is_empty() || normalized == "C" || normalized == "POSIX" {
        None
    } else {
        Some(normalized)
    }
}

/// Read locale candidates from the process environment.
pub fn locale_keys_from_env() -> Vec<String> {
    let values: Vec<String> = ["LANGUAGE", "LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .filter_map(|name| std::env::var(name).ok())
        .collect();
    let refs: Vec<&str> = values.iter().map(String::as_str).collect();
    locale_keys_from_values(&refs)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"
# A comment
[Desktop Entry]
Type=Application
Name=Firefox ESR
Name[es]=Navegador Firefox
GenericName=Web Browser
GenericName[es]=Navegador web
Comment=Browse the Web
Exec=firefox-esr %u
Icon=firefox-esr
Terminal=false
Keywords=Internet;WWW;Browser;Web;Explorer;
Keywords[es]=Internet;Navegador;
OnlyShowIn=GNOME;KDE;
NotShowIn=sway;
Path=/tmp
TryExec=firefox-esr
NoDisplay=false
Hidden=false

[Desktop Action new-window]
Name=New Window
Exec=firefox-esr --new-window
"#;

    #[test]
    fn parses_all_supported_keys() {
        let entry = parse_desktop(SAMPLE, &[]).unwrap();
        assert_eq!(entry.name, "Firefox ESR");
        assert_eq!(entry.generic_name.as_deref(), Some("Web Browser"));
        assert_eq!(
            entry.keywords,
            ["Internet", "WWW", "Browser", "Web", "Explorer"]
        );
        assert_eq!(entry.exec, "firefox-esr %u");
        assert_eq!(entry.icon.as_deref(), Some("firefox-esr"));
        assert!(!entry.terminal);
        assert_eq!(entry.try_exec.as_deref(), Some("firefox-esr"));
        assert_eq!(entry.working_dir.as_deref(), Some("/tmp"));
        assert!(!entry.hidden);
        assert!(!entry.no_display);
        assert_eq!(entry.only_show_in, ["GNOME", "KDE"]);
        assert_eq!(entry.not_show_in, ["sway"]);
    }

    #[test]
    fn selects_localized_values_with_fallback() {
        let es_mx = vec!["es_MX".to_owned(), "es".to_owned()];
        let entry = parse_desktop(SAMPLE, &es_mx).unwrap();
        assert_eq!(entry.name, "Navegador Firefox");
        assert_eq!(entry.generic_name.as_deref(), Some("Navegador web"));
        assert_eq!(entry.keywords, ["Internet", "Navegador"]);

        let fr = vec!["fr".to_owned()];
        let fallback = parse_desktop(SAMPLE, &fr).unwrap();
        assert_eq!(fallback.name, "Firefox ESR");
    }

    #[test]
    fn ignores_desktop_action_groups() {
        let entry = parse_desktop(SAMPLE, &[]).unwrap();
        // If [Desktop Action] leaked into the main entry, Name would be
        // overwritten by "New Window".
        assert_eq!(entry.name, "Firefox ESR");
    }

    #[test]
    fn unescapes_strings_and_lists() {
        let content = "[Desktop Entry]\nType=Application\nName=A\\sB\\nC\\\\D\nExec=app\nKeywords=one\\;two;three;\nGenericName=\\tTabbed\n";
        let entry = parse_desktop(content, &[]).unwrap();
        assert_eq!(entry.name, "A B\nC\\D");
        assert_eq!(entry.keywords, ["one;two", "three"]);
        assert_eq!(entry.generic_name.as_deref(), Some("\tTabbed"));
    }

    #[test]
    fn booleans_are_case_insensitive_true_only() {
        let content = "[Desktop Entry]\nType=Application\nName=App\nExec=app\nTerminal=TRUE\nHidden=True\nNoDisplay=1\n";
        let entry = parse_desktop(content, &[]).unwrap();
        assert!(entry.terminal);
        assert!(entry.hidden);
        assert!(!entry.no_display);
    }

    #[test]
    fn rejects_non_application_and_incomplete_entries() {
        assert_eq!(
            parse_desktop("Name=x\n", &[]).unwrap_err(),
            ParseError::MissingGroup
        );
        assert_eq!(
            parse_desktop("[Desktop Entry]\nType=Link\nName=x\nExec=y\n", &[]).unwrap_err(),
            ParseError::NotApplication("Link".to_owned())
        );
        assert_eq!(
            parse_desktop("[Desktop Entry]\nType=Application\nExec=y\n", &[]).unwrap_err(),
            ParseError::MissingKey("Name")
        );
        assert_eq!(
            parse_desktop("[Desktop Entry]\nType=Application\nName=x\n", &[]).unwrap_err(),
            ParseError::MissingKey("Exec")
        );
    }

    #[test]
    fn crashes_on_no_input_are_impossible() {
        assert_eq!(
            parse_desktop("", &[]).unwrap_err(),
            ParseError::MissingGroup
        );
        assert_eq!(
            parse_desktop("[Desktop Entry]\n", &[]).unwrap_err(),
            ParseError::MissingKey("Type")
        );
    }

    #[test]
    fn builds_locale_candidates() {
        assert_eq!(
            locale_keys_from_values(&["es_MX.UTF-8", "de_DE@euro", "C"]),
            ["es_MX", "es", "de_DE", "de"]
        );
        assert_eq!(
            locale_keys_from_values(&["fr_FR:fr_CA"]),
            ["fr_FR", "fr", "fr_CA"]
        );
        assert!(locale_keys_from_values(&["", "C", "POSIX"]).is_empty());
    }
}
