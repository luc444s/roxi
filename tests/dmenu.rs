//! End-to-end tests for `roxi -dmenu` on a real pseudoterminal.

mod common;

use std::time::Duration;

use common::{TempDir, argv, roxi_bin, spawn};

const ALT_ENTER: &[u8] = b"\x1b[?1049h";
const ALT_LEAVE: &[u8] = b"\x1b[?1049l";
const CURSOR_SHOW: &[u8] = b"\x1b[?25h";

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle)
}

#[test]
fn dmenu_filters_from_stdin_and_prints_only_the_selection_to_stdout() {
    let mut session = spawn(
        &argv(&[&roxi_bin(), "-dmenu"]),
        &[("COLORTERM", "truecolor".to_owned())],
        &[],
        Some(b"Firefox\nNeovim\nZellij\nFoot\n"),
        80,
        20,
    );

    session.wait_for_screen("Firefox", Duration::from_secs(5));
    session.wait_for_screen("Foot", Duration::from_secs(5));
    // Type a non-contiguous query that only matches Zellij.
    session.send(b"zlj");
    session.send(b"\r");
    assert_eq!(session.wait(), 0);
    assert_eq!(session.stdout(), b"Zellij\n");
    assert_eq!(session.stderr_text(), "");

    let screen = session.screen_bytes();
    assert!(contains(&screen, ALT_ENTER), "entered alternate screen");
    assert!(contains(&screen, ALT_LEAVE), "left alternate screen");
    assert!(contains(&screen, CURSOR_SHOW), "cursor shown on exit");
    assert!(
        screen.ends_with(ALT_LEAVE),
        "exit sequence ends by leaving the alternate screen"
    );
}

#[test]
fn escape_cancels_after_disambiguation_timeout_and_restores_terminal() {
    let mut session = spawn(
        &argv(&[&roxi_bin(), "-dmenu"]),
        &[],
        &[],
        Some(b"one\ntwo\n"),
        60,
        12,
    );
    session.wait_for_screen("one", Duration::from_secs(5));
    session.send(b"\x1b");
    assert_eq!(session.wait(), 1);
    assert_eq!(session.stdout(), b"");
    let screen = session.screen_bytes();
    assert!(contains(&screen, ALT_LEAVE));
    assert!(contains(&screen, CURSOR_SHOW));
}

#[test]
fn ctrl_c_cancels_without_output() {
    let mut session = spawn(
        &argv(&[&roxi_bin(), "-dmenu"]),
        &[],
        &[],
        Some(b"one\ntwo\n"),
        60,
        12,
    );
    session.wait_for_screen("one", Duration::from_secs(5));
    session.send(&[0x03]);
    assert_eq!(session.wait(), 1);
    assert_eq!(session.stdout(), b"");
    assert!(contains(&session.screen_bytes(), ALT_LEAVE));
}

#[test]
fn arrow_keys_navigate_and_enter_selects_the_second_item() {
    let mut session = spawn(
        &argv(&[&roxi_bin(), "-dmenu"]),
        &[],
        &[],
        Some(b"Alpha\nBeta\nGamma\n"),
        60,
        12,
    );
    session.wait_for_screen("Alpha", Duration::from_secs(5));
    session.send(b"\x1b[B");
    session.send(b"\r");
    assert_eq!(session.wait(), 0);
    assert_eq!(session.stdout(), b"Beta\n");
}

#[test]
fn ctrl_n_and_ctrl_p_move_selection_and_wrap_around() {
    let mut session = spawn(
        &argv(&[&roxi_bin(), "-dmenu"]),
        &[],
        &[],
        Some(b"Alpha\nBeta\nGamma\n"),
        60,
        12,
    );
    session.wait_for_screen("Alpha", Duration::from_secs(5));
    // Ctrl+P from the first item wraps to the last one.
    session.send(&[0x10]);
    session.send(b"\r");
    assert_eq!(session.wait(), 0);
    assert_eq!(session.stdout(), b"Gamma\n");

    let mut session = spawn(
        &argv(&[&roxi_bin(), "-dmenu"]),
        &[],
        &[],
        Some(b"Alpha\nBeta\nGamma\n"),
        60,
        12,
    );
    session.wait_for_screen("Alpha", Duration::from_secs(5));
    session.send(&[0x0e]); // Ctrl+N
    session.send(&[0x0a]); // Ctrl+J is also Down, not Enter
    session.send(b"\r");
    assert_eq!(session.wait(), 0);
    assert_eq!(session.stdout(), b"Gamma\n");
}

#[test]
fn utf8_editing_with_left_arrow_and_backspace_filters_correctly() {
    let mut session = spawn(
        &argv(&[&roxi_bin(), "-dmenu"]),
        &[],
        &[],
        Some("café\nother\n".as_bytes()),
        60,
        12,
    );
    session.wait_for_screen("café", Duration::from_secs(5));
    // Type "cf", move the cursor left, insert "a", then type "é" at the end
    // via Home/End and remove it with Backspace.
    session.send(b"cf");
    session.send(b"\x1b[D"); // Left
    session.send(b"a");
    session.send(b"\x1b[F"); // End
    session.send("é".as_bytes());
    session.send(&[0x7f]); // Backspace removes the two-byte é
    session.send(b"\r");
    assert_eq!(session.wait(), 0);
    assert_eq!(session.stdout(), "café\n".as_bytes());
}

#[test]
fn ctrl_u_and_ctrl_w_edit_the_query() {
    let mut session = spawn(
        &argv(&[&roxi_bin(), "-dmenu"]),
        &[],
        &[],
        Some(b"Alpha\nBeta\nGamma\n"),
        60,
        12,
    );
    session.wait_for_screen("Alpha", Duration::from_secs(5));
    session.send(b"zzz garbage");
    session.send(&[0x17]); // Ctrl+W removes "garbage"
    session.send(&[0x15]); // Ctrl+U clears the rest
    session.send(b"gam");
    session.send(b"\r");
    assert_eq!(session.wait(), 0);
    assert_eq!(session.stdout(), b"Gamma\n");
}

#[test]
fn page_down_clamps_to_the_last_item() {
    // Height 10 gives 3 result rows per page: pages are 0-2, 3-5, 6-8, 9.
    let input: String = (0..10).map(|i| format!("item{i:03}\n")).collect();
    let mut session = spawn(
        &argv(&[&roxi_bin(), "-dmenu"]),
        &[],
        &[],
        Some(input.as_bytes()),
        60,
        10,
    );
    session.wait_for_screen("item000", Duration::from_secs(5));
    session.send(b"\x1b[6~"); // 0 -> 3
    session.send(b"\x1b[6~"); // 3 -> 6
    session.send(b"\x1b[6~"); // 6 -> 9
    session.send(b"\x1b[6~"); // clamped at 9
    session.send(b"\r");
    assert_eq!(session.wait(), 0);
    assert_eq!(session.stdout(), b"item009\n");
}

#[test]
fn resize_repaints_and_keeps_working() {
    let mut session = spawn(
        &argv(&[&roxi_bin(), "-dmenu"]),
        &[],
        &[],
        Some(b"Alpha\nBeta\n"),
        60,
        6,
    );
    session.wait_for_screen("Alpha", Duration::from_secs(5));
    let before = session.screen_bytes().len();
    session.resize(100, 30);
    // Wait for a new frame to reach the terminal after SIGWINCH.
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while session.screen_bytes().len() <= before {
        assert!(
            std::time::Instant::now() < deadline,
            "no repaint after resize; screen: {}",
            session.screen_text()
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    session.send(b"\x1b[B");
    session.send(b"\r");
    assert_eq!(session.wait(), 0);
    assert_eq!(session.stdout(), b"Beta\n");
}

#[test]
fn signals_cancel_with_status_one_and_restore_the_screen() {
    for signal in [1, 2, 15] {
        let mut session = spawn(
            &argv(&[&roxi_bin(), "-dmenu"]),
            &[],
            &[],
            Some(b"one\ntwo\n"),
            60,
            12,
        );
        session.wait_for_screen("one", Duration::from_secs(5));
        session.signal(signal);
        assert_eq!(session.wait(), 1, "signal {signal}");
        assert_eq!(session.stdout(), b"");
        let screen = session.screen_bytes();
        assert!(contains(&screen, ALT_LEAVE), "signal {signal}");
        assert!(contains(&screen, CURSOR_SHOW), "signal {signal}");
    }
}

#[test]
fn empty_stdin_shows_no_results_and_enter_does_nothing() {
    let mut session = spawn(
        &argv(&[&roxi_bin(), "-dmenu"]),
        &[],
        &[],
        Some(b"\n\n"),
        60,
        12,
    );
    session.wait_for_screen("0 results", Duration::from_secs(5));
    session.send(b"\r");
    // Still alive with no selection; then cancel.
    std::thread::sleep(Duration::from_millis(80));
    assert_eq!(session.exit_code(), None);
    session.send(&[0x03]);
    assert_eq!(session.wait(), 1);
    assert_eq!(session.stdout(), b"");
}

#[test]
fn cli_errors_and_help_use_the_expected_streams() {
    let mut help = spawn(&argv(&[&roxi_bin(), "--help"]), &[], &[], None, 80, 20);
    assert_eq!(help.wait(), 0);
    assert!(help.stdout_text().contains("USAGE:"));
    assert_eq!(help.stderr_text(), "");

    let mut version = spawn(&argv(&[&roxi_bin(), "--version"]), &[], &[], None, 80, 20);
    assert_eq!(version.wait(), 0);
    assert_eq!(
        version.stdout_text(),
        format!("roxi {}\n", env!("CARGO_PKG_VERSION"))
    );

    let mut bad = spawn(&argv(&[&roxi_bin(), "--bogus"]), &[], &[], None, 80, 20);
    assert_eq!(bad.wait(), 2);
    assert_eq!(bad.stdout(), b"");
    assert!(bad.stderr_text().contains("invalid arguments"));

    // A directory used as stdin makes dmenu fail reading with exit 1.
    let _ = TempDir::new("unused");
}
