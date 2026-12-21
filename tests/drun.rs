//! End-to-end tests for `roxi` / `roxi -show drun`: XDG discovery and
//! launching of graphical and Terminal=true desktop entries.

mod common;

use std::time::Duration;

use common::{TempDir, argv, roxi_bin, spawn};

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

fn xdg_env(tree: &TempDir) -> Vec<(&'static str, String)> {
    vec![
        ("XDG_DATA_HOME", tree.join("user").display().to_string()),
        ("XDG_DATA_DIRS", tree.join("system").display().to_string()),
        ("HOME", tree.join("home").display().to_string()),
        ("PATH", "/usr/bin:/bin".to_owned()),
        ("XDG_CURRENT_DESKTOP", "GNOME".to_owned()),
    ]
}

#[test]
fn drun_discovers_filters_and_launches_graphical_application() {
    let tree = TempDir::new("drun-graphical");
    let out = tree.join("args.txt");
    let wrapper = tree.script(
        "bin/record-gui",
        r#"#!/bin/sh
{
  for arg in "$@"; do printf '%s\n' "$arg"; done
  printf 'END\n'
} > "$ROXI_TEST_OUT"
"#,
    );

    // User entry overrides the system entry with the same desktop file ID.
    tree.write(
        "user/applications/demo.desktop",
        format!(
            "[Desktop Entry]\nType=Application\nName=User Demo\nGenericName=Demo Tool\nComment=x\nExec={} alpha \"beta gamma\" %U\n",
            wrapper.display()
        )
        .as_bytes(),
    );
    tree.write(
        "system/applications/demo.desktop",
        b"[Desktop Entry]\nType=Application\nName=Shadowed Demo\nExec=/bin/false\n",
    );
    tree.write(
        "user/applications/hidden.desktop",
        b"[Desktop Entry]\nType=Application\nName=Hidden Entry\nExec=/bin/false\nNoDisplay=true\n",
    );
    tree.write(
        "system/applications/other.desktop",
        b"[Desktop Entry]\nType=Application\nName=Other Desktop\nExec=/bin/false\nOnlyShowIn=KDE;\n",
    );

    let mut session = spawn(
        &argv(&[&roxi_bin()]),
        &{
            let mut env = xdg_env(&tree);
            env.push(("ROXI_TEST_OUT", out.display().to_string()));
            env
        },
        &[],
        None,
        80,
        20,
    );
    session.wait_for_screen("User Demo", Duration::from_secs(5));
    let screen = session.screen_text();
    assert!(screen.contains("Demo Tool"), "generic name shown as detail");
    assert!(!screen.contains("Shadowed Demo"));
    assert!(!screen.contains("Hidden Entry"));
    assert!(!screen.contains("Other Desktop"));

    session.type_line("demo");
    assert_eq!(session.wait(), 0);

    let args = wait_contains(&out, "END", Duration::from_secs(5));
    assert_eq!(args, "alpha\nbeta gamma\nEND\n");
}

#[test]
fn drun_terminal_apps_use_roxi_terminal_with_placeholders() {
    let tree = TempDir::new("drun-terminal");
    let out = tree.join("term.txt");
    let recorder = tree.script(
        "bin/fake-term",
        r#"#!/bin/sh
{
  printf 'TERM\n'
  for arg in "$@"; do printf '%s\n' "$arg"; done
  printf 'END\n'
} > "$ROXI_TEST_OUT"
"#,
    );
    tree.write(
        "user/applications/console.desktop",
        b"[Desktop Entry]\nType=Application\nName=Console App\nExec=/bin/echo hello \"two words\"\nTerminal=true\n",
    );

    let mut session = spawn(
        &argv(&[&roxi_bin(), "-show", "drun"]),
        &{
            let mut env = xdg_env(&tree);
            env.push(("ROXI_TEST_OUT", out.display().to_string()));
            env.push((
                "ROXI_TERMINAL",
                format!("{} --flag {{cmd}} {{args}}", recorder.display()),
            ));
            env
        },
        &[],
        None,
        80,
        20,
    );
    session.wait_for_screen("Console App", Duration::from_secs(5));
    session.type_line("console");
    assert_eq!(session.wait(), 0);

    let recorded = wait_contains(&out, "END", Duration::from_secs(5));
    assert_eq!(recorded, "TERM\n--flag\n/bin/echo\nhello\ntwo words\nEND\n");
}

#[test]
fn drun_try_exec_and_desktop_filters_are_enforced_end_to_end() {
    let tree = TempDir::new("drun-tryexec");
    tree.write(
        "system/applications/available.desktop",
        b"[Desktop Entry]\nType=Application\nName=Available App\nExec=/bin/true\nTryExec=true\n",
    );
    tree.write(
        "system/applications/missing.desktop",
        b"[Desktop Entry]\nType=Application\nName=Missing Binary\nExec=/bin/true\nTryExec=roxi-missing-tryexec\n",
    );
    tree.write(
        "system/applications/kde.desktop",
        b"[Desktop Entry]\nType=Application\nName=KDE App\nExec=/bin/true\nOnlyShowIn=KDE;\n",
    );
    tree.write(
        "system/applications/blocked.desktop",
        b"[Desktop Entry]\nType=Application\nName=Blocked App\nExec=/bin/true\nNotShowIn=GNOME;\n",
    );

    let mut session = spawn(
        &argv(&[&roxi_bin(), "-show", "drun"]),
        &xdg_env(&tree),
        &[],
        None,
        80,
        20,
    );
    session.wait_for_screen("Available App", Duration::from_secs(5));
    let screen = session.screen_text();
    assert!(!screen.contains("Missing Binary"));
    assert!(!screen.contains("KDE App"));
    assert!(!screen.contains("Blocked App"));
    session.send(&[0x03]);
    assert_eq!(session.wait(), 1);
}
