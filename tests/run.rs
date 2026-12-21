//! End-to-end tests for `roxi -show run`: PATH indexing, literal argument
//! handling, terminal restoration and exec replacement.

mod common;

use std::time::Duration;

use common::{TempDir, argv, roxi_bin, spawn, wait_for_file};

const ALT_LEAVE: &[u8] = b"\x1b[?1049l";
const CURSOR_SHOW: &[u8] = b"\x1b[?25h";

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle)
}

fn wait_contains(path: &std::path::Path, needle: &str, timeout: Duration) -> String {
    let deadline = std::time::Instant::now() + timeout;
    loop {
        if let Ok(contents) = std::fs::read_to_string(path) {
            if contents.contains(needle) {
                return contents;
            }
        }
        assert!(
            std::time::Instant::now() < deadline,
            "timed out waiting for {needle:?} in {}",
            path.display()
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn run_executes_path_binary_without_shell_expansion_and_restores_terminal() {
    let tree = TempDir::new("run-args");
    let out = tree.join("out.txt");
    let stty = tree.join("stty.txt");

    let script = tree.script(
        "bin/demo",
        r#"#!/bin/sh
{
  printf '%s\n' "$@"
  printf 'END\n'
} > "$ROXI_TEST_OUT"
stty -a < /dev/tty > "$ROXI_TEST_STTY" 2>&1 || true
exit 7
"#,
    );
    assert!(script.is_file());

    let path = format!("{}:/usr/bin:/bin", tree.join("bin").display());
    let mut session = spawn(
        &argv(&[&roxi_bin(), "-show", "run"]),
        &[
            ("PATH", path),
            ("ROXI_TEST_OUT", out.display().to_string()),
            ("ROXI_TEST_STTY", stty.display().to_string()),
        ],
        &[],
        None,
        80,
        20,
    );
    session.wait_for_screen("ROXI", Duration::from_secs(5));

    let input = "demo alpha \"beta gamma\" '$HOME' $(id) *.rs";
    session.type_line(input);
    assert_eq!(session.wait(), 7);

    let args = wait_contains(&out, "END", Duration::from_secs(5));
    assert_eq!(
        args, "alpha\nbeta gamma\n$HOME\n$(id)\n*.rs\nEND\n",
        "arguments must be tokenised literally with no shell expansion"
    );

    let flags = wait_for_file(&stty, Duration::from_secs(5));
    let tokens: Vec<&str> = flags.split_whitespace().collect();
    assert!(
        tokens.contains(&"icanon"),
        "terminal should be restored to canonical mode before exec:\n{flags}"
    );
    assert!(!tokens.contains(&"-icanon"));

    let screen = session.screen_bytes();
    assert!(contains(&screen, ALT_LEAVE), "left alternate screen");
    assert!(contains(&screen, CURSOR_SHOW), "cursor visible before exec");
}

#[test]
fn run_honours_path_precedence_and_deduplicates_names() {
    let tree = TempDir::new("run-path");
    let marker = tree.join("marker.txt");
    tree.script(
        "first/tool",
        &format!("#!/bin/sh\nprintf 'first\\n' > {}\n", marker.display()),
    );
    tree.script(
        "second/tool",
        &format!("#!/bin/sh\nprintf 'second\\n' > {}\n", marker.display()),
    );
    tree.script(
        "second/unique-tool",
        &format!("#!/bin/sh\nprintf 'unique\\n' > {}\n", marker.display()),
    );
    // A non-executable file in the first directory must not shadow a real
    // executable in the second directory.
    let shadow = tree.join("first/shadowed");
    std::fs::write(&shadow, "not executable").unwrap();
    tree.script(
        "second/shadowed",
        &format!("#!/bin/sh\nprintf 'shadowed\\n' > {}\n", marker.display()),
    );

    let path = format!(
        "{}:{}:/usr/bin:/bin",
        tree.join("first").display(),
        tree.join("second").display()
    );
    let mut session = spawn(
        &argv(&[&roxi_bin(), "-show=run"]),
        &[("PATH", path.clone())],
        &[],
        None,
        80,
        20,
    );
    session.wait_for_screen("ROXI", Duration::from_secs(5));
    // Filtering uses only the program word; duplicate displayed entries come
    // from PATH precedence.
    session.type_line("tool");
    assert_eq!(session.wait(), 0);
    assert_eq!(
        wait_contains(&marker, "first", Duration::from_secs(5)).trim(),
        "first"
    );

    let mut session = spawn(
        &argv(&[&roxi_bin(), "-show", "run"]),
        &[("PATH", path)],
        &[],
        None,
        80,
        20,
    );
    session.wait_for_screen("ROXI", Duration::from_secs(5));
    session.type_line("shadowed");
    assert_eq!(session.wait(), 0);
    assert_eq!(
        wait_contains(&marker, "shadowed", Duration::from_secs(5)).trim(),
        "shadowed"
    );
}

#[test]
fn run_shows_only_program_matches_while_arguments_are_ignored() {
    let mut session = spawn(
        &argv(&[&roxi_bin(), "-show", "run"]),
        &[("PATH", "/usr/bin:/bin".to_owned())],
        &[],
        None,
        80,
        20,
    );
    session.wait_for_screen("ROXI", Duration::from_secs(5));
    // `true` exists in /usr/bin or /bin; the argument must not hide it.
    session.send(b"true --version\r");
    assert_eq!(session.wait(), 0);
}
