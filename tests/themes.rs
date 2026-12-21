//! End-to-end tests for the `/themes` picker and config persistence.

mod common;

use std::fs;
use std::time::Duration;

use common::{TempDir, argv, roxi_bin, spawn};

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle)
}

#[test]
fn themes_command_selects_applies_and_persists_theme() {
    let dir = TempDir::new("theme-select");
    let config_home = dir.join("xdg");
    let env = [
        ("XDG_CONFIG_HOME", config_home.display().to_string()),
        ("HOME", dir.join("home").display().to_string()),
        ("COLORTERM", "truecolor".to_owned()),
    ];

    let mut session = spawn(
        &argv(&[&roxi_bin(), "-dmenu"]),
        &env,
        &["ROXI_THEME"],
        Some(b"alpha\nbeta\n"),
        80,
        20,
    );
    session.wait_for_screen("alpha", Duration::from_secs(5));
    assert!(
        contains(&session.screen_bytes(), b"48;2;30;30;46"),
        "default Catppuccin background was not painted"
    );
    session.send(b"/themes");
    session.wait_for_screen("Catppuccin Mocha", Duration::from_secs(5));
    session.wait_for_screen("Nord Dark", Duration::from_secs(5));
    session.wait_for_screen("Blanco y negro", Duration::from_secs(5));

    // First entry is Catppuccin Mocha; Down selects Nord Dark.
    session.send(b"\x1b[B");
    session.send(b"\r");
    session.wait_for_screen("Theme saved: Nord Dark", Duration::from_secs(5));
    // The theme is applied immediately in the current session.
    assert!(contains(&session.screen_bytes(), b"38;2;136;192;208"));
    session.send(&[0x03]);
    assert_eq!(session.wait(), 1);
    assert_eq!(session.stdout(), b"");

    let config_path = config_home.join("roxi").join("config");
    let saved = fs::read_to_string(&config_path).expect("theme config was not written");
    assert!(saved.contains("theme = nord-dark"), "config was: {saved:?}");

    // A new process starts with the saved theme without needing ROXI_THEME.
    let mut next = spawn(
        &argv(&[&roxi_bin(), "-dmenu"]),
        &env,
        &["ROXI_THEME"],
        Some(b"alpha\nbeta\n"),
        80,
        20,
    );
    next.wait_for_screen("alpha", Duration::from_secs(5));
    let screen = next.screen_bytes();
    assert!(
        contains(&screen, b"38;2;136;192;208"),
        "saved Nord palette was not loaded on startup"
    );
    assert!(
        contains(&screen, b"48;2;46;52;64"),
        "saved Nord background was not painted on startup"
    );
    next.send(&[0x03]);
    assert_eq!(next.wait(), 1);
}

#[test]
fn env_theme_overrides_saved_config() {
    let dir = TempDir::new("theme-env");
    let config_home = dir.join("xdg");
    let config_dir = config_home.join("roxi");
    fs::create_dir_all(&config_dir).unwrap();
    fs::write(config_dir.join("config"), "theme = nord-dark\n").unwrap();

    let mut session = spawn(
        &argv(&[&roxi_bin(), "-dmenu"]),
        &[
            ("XDG_CONFIG_HOME", config_home.display().to_string()),
            ("ROXI_THEME", "mono".to_owned()),
            ("COLORTERM", "truecolor".to_owned()),
        ],
        &[],
        Some(b"alpha\nbeta\n"),
        80,
        20,
    );
    session.wait_for_screen("alpha", Duration::from_secs(5));
    let screen = session.screen_bytes();
    assert!(
        contains(&screen, b"48;2;0;0;0"),
        "mono black background missing"
    );
    assert!(
        contains(&screen, b"38;2;255;255;255"),
        "mono white foreground missing"
    );
    assert!(
        !contains(&screen, b"136;192;208"),
        "ROXI_THEME=mono must override the saved Nord theme"
    );
    session.send(&[0x03]);
    assert_eq!(session.wait(), 1);
}
