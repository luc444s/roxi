//! End-to-end tests for mouse support in the TUI.

mod common;

use std::fs;
use std::time::Duration;

use common::{TempDir, argv, roxi_bin, spawn};

const MOUSE_ON: &[u8] = b"\x1b[?1003h\x1b[?1006h";
const MOUSE_OFF: &[u8] = b"\x1b[?1006l\x1b[?1003l";

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle)
}

#[test]
fn mouse_tracking_is_enabled_and_click_activates_row() {
    let mut session = spawn(
        &argv(&[&roxi_bin(), "-dmenu"]),
        &[],
        &[],
        Some(b"Alpha\nBeta\nGamma\n"),
        80,
        20,
    );
    session.wait_for_screen("Alpha", Duration::from_secs(5));

    // Height 20: results start at 0-based row 4. Beta is result slot 1,
    // therefore 0-based row 5 == 1-based terminal row 6.
    session.send(b"\x1b[<0;10;6M");
    assert_eq!(session.wait(), 0);
    assert_eq!(session.stdout(), b"Beta\n");

    let screen = session.screen_bytes();
    assert!(
        contains(&screen, MOUSE_ON),
        "mouse tracking was not enabled on entry"
    );
    assert!(
        contains(&screen, MOUSE_OFF),
        "mouse tracking was not disabled on exit"
    );
}

#[test]
fn wheel_scrolls_selection_up_and_down() {
    let input: String = (0..12).map(|i| format!("item{i:03}\n")).collect();
    let mut session = spawn(
        &argv(&[&roxi_bin(), "-dmenu"]),
        &[],
        &[],
        Some(input.as_bytes()),
        60,
        10,
    );
    session.wait_for_screen("item000", Duration::from_secs(5));

    // Wheel down (button 65) moves three rows: 0 -> 3 -> 6.
    session.send(b"\x1b[<65;10;5M");
    session.wait_for_screen("item003", Duration::from_secs(5));
    session.send(b"\x1b[<65;10;5M");
    session.wait_for_screen("item006", Duration::from_secs(5));
    // Wheel up (button 64) moves back: 6 -> 3.
    session.send(b"\x1b[<64;10;5M");
    session.send(b"\r");
    assert_eq!(session.wait(), 0);
    assert_eq!(session.stdout(), b"item003\n");
}

#[test]
fn click_in_theme_picker_applies_and_saves_theme() {
    let dir = TempDir::new("mouse-theme");
    let config_home = dir.join("xdg");
    let mut session = spawn(
        &argv(&[&roxi_bin(), "-dmenu"]),
        &[
            ("XDG_CONFIG_HOME", config_home.display().to_string()),
            ("HOME", dir.join("home").display().to_string()),
            ("COLORTERM", "truecolor".to_owned()),
        ],
        &["ROXI_THEME"],
        Some(b"alpha\nbeta\n"),
        80,
        20,
    );
    session.wait_for_screen("alpha", Duration::from_secs(5));
    session.send(b"/themes");
    session.wait_for_screen("Nord Dark", Duration::from_secs(5));

    // Nord Dark is slot 1 of the theme picker: 1-based row 6.
    session.send(b"\x1b[<0;10;6M");
    session.wait_for_screen("Theme saved: Nord Dark", Duration::from_secs(5));
    assert!(contains(&session.screen_bytes(), b"48;2;46;52;64"));
    session.send(&[0x03]);
    assert_eq!(session.wait(), 1);

    let saved = fs::read_to_string(config_home.join("roxi").join("config")).unwrap();
    assert!(saved.contains("theme = nord-dark"), "config was: {saved:?}");
}

#[test]
fn hover_motion_selects_row_without_activating() {
    let mut session = spawn(
        &argv(&[&roxi_bin(), "-dmenu"]),
        &[],
        &[],
        Some(b"Alpha\nBeta\nGamma\n"),
        80,
        20,
    );
    session.wait_for_screen("Alpha", Duration::from_secs(5));

    // Pure hover motion (button 35 = motion + no button) over the header
    // leaves the selection untouched.
    session.send(b"\x1b[<35;10;1M");
    // Hover over Beta (1-based row 6) only changes the selection; it must not
    // accept the item until Enter or a click.
    session.send(b"\x1b[<35;10;6M");
    std::thread::sleep(Duration::from_millis(80));
    assert_eq!(session.exit_code(), None, "hover must not activate the row");
    session.send(b"\r");
    assert_eq!(session.wait(), 0);
    assert_eq!(session.stdout(), b"Beta\n");
}
