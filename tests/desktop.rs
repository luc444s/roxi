//! End-to-end tests for the single-shot desktop host launcher.

mod common;

use std::time::Duration;

use common::{TempDir, argv, roxi_bin, spawn, wait_for_file};

#[test]
fn desktop_flag_spawns_borderless_centered_host_running_drun() {
    let dir = TempDir::new("desktop-ok");
    let out = dir.join("args.txt");
    let fake_foot = dir.script(
        "foot",
        "#!/bin/sh\nprintf '%s\\n' \"$@\" > \"$ROXI_FAKE_OUT\"\nprintf '%s' \"$WAYLAND_DISPLAY\" > \"$ROXI_FAKE_OUT.wayland\"\n",
    );
    let config_home = dir.join("xdg");
    let runtime = dir.join("runtime");
    std::fs::create_dir_all(&runtime).unwrap();

    let mut session = spawn(
        &argv(&[&roxi_bin(), "--desktop"]),
        &[
            ("ROXI_DESKTOP_TERMINAL", fake_foot.display().to_string()),
            ("ROXI_FAKE_OUT", out.display().to_string()),
            ("XDG_RUNTIME_DIR", runtime.display().to_string()),
            ("XDG_CONFIG_HOME", config_home.display().to_string()),
            ("HOME", dir.join("home").display().to_string()),
        ],
        &["ROXI_THEME", "COLORTERM"],
        None,
        80,
        20,
    );
    assert_eq!(session.wait(), 0);
    assert_eq!(session.stderr_text(), "");

    let text = wait_for_file(&out, Duration::from_secs(5));
    let args: Vec<&str> = text.lines().collect();
    for expected in [
        "--app-id=roxi",
        "--title=Roxi",
        "--window-size-chars=88x22",
        "--override=csd.preferred=none",
        "--override=csd.size=0",
        "--override=main.pad=14x10",
        "--override=colors.background=1e1e2e",
    ] {
        assert!(args.contains(&expected), "missing {expected}: {args:?}");
    }
    let tail = &args[args.len() - 3..];
    assert!(tail[0].ends_with("/roxi"), "tail was {tail:?}");
    assert_eq!(&tail[1..], ["-show", "drun"]);
}

#[test]
fn desktop_flag_passes_wayland_display_to_host_window() {
    let dir = TempDir::new("desktop-wayland");
    let out = dir.join("args.txt");
    let display_out = dir.join("display.txt");
    let fake_foot = dir.script(
        "foot",
        "#!/bin/sh\nprintf '%s' \"$WAYLAND_DISPLAY\" > \"$ROXI_FAKE_OUT\"\n",
    );
    let runtime = dir.join("runtime");
    std::fs::create_dir_all(&runtime).unwrap();
    std::fs::write(runtime.join("wayland-0"), b"").unwrap();

    let mut session = spawn(
        &argv(&[&roxi_bin(), "--desktop"]),
        &[
            ("ROXI_DESKTOP_TERMINAL", fake_foot.display().to_string()),
            ("ROXI_FAKE_OUT", display_out.display().to_string()),
            ("XDG_RUNTIME_DIR", runtime.display().to_string()),
            ("HOME", dir.join("home").display().to_string()),
            ("XDG_CONFIG_HOME", dir.join("xdg").display().to_string()),
        ],
        &["ROXI_THEME", "WAYLAND_DISPLAY", "DISPLAY"],
        None,
        80,
        20,
    );
    assert_eq!(session.wait(), 0);
    let text = wait_for_file(&display_out, Duration::from_secs(5));
    assert_eq!(text, "wayland-0");
    let _ = out;
}

#[test]
fn second_desktop_launch_does_not_open_another_window_until_first_exits() {
    let dir = TempDir::new("desktop-single-instance");
    let count = dir.join("count.txt");
    let release = dir.join("release");
    let finished = dir.join("finished");
    let runtime = dir.join("runtime");
    std::fs::create_dir_all(&runtime).unwrap();
    let fake_foot = dir.script(
        "foot",
        "#!/bin/sh\nprintf 'x\\n' >> \"$ROXI_FAKE_COUNT\"\nwhile [ ! -f \"$ROXI_FAKE_RELEASE\" ]; do sleep 0.05; done\nprintf 'done' > \"$ROXI_FAKE_FINISHED\"\n",
    );
    let env = vec![
        ("ROXI_DESKTOP_TERMINAL", fake_foot.display().to_string()),
        ("ROXI_FAKE_COUNT", count.display().to_string()),
        ("ROXI_FAKE_RELEASE", release.display().to_string()),
        ("ROXI_FAKE_FINISHED", finished.display().to_string()),
        ("XDG_RUNTIME_DIR", runtime.display().to_string()),
        ("HOME", dir.join("home").display().to_string()),
        ("XDG_CONFIG_HOME", dir.join("xdg").display().to_string()),
    ];
    let clean = ["ROXI_THEME", "WAYLAND_DISPLAY", "DISPLAY"];
    let launch = |env: &[(&str, String)]| {
        let mut session = spawn(
            &argv(&[&roxi_bin(), "--desktop"]),
            env,
            &clean,
            None,
            80,
            20,
        );
        session.wait()
    };

    assert_eq!(launch(&env), 0);
    let first = wait_for_file(&count, Duration::from_secs(5));
    assert_eq!(first.lines().count(), 1);

    assert_eq!(launch(&env), 0);
    std::thread::sleep(Duration::from_millis(150));
    assert_eq!(
        std::fs::read_to_string(&count).unwrap().lines().count(),
        1,
        "second Super+D must not open another window"
    );

    std::fs::write(&release, b"go").unwrap();
    wait_for_file(&finished, Duration::from_secs(5));
    std::thread::sleep(Duration::from_millis(150));
    assert_eq!(launch(&env), 0);
    let again = wait_for_file(&count, Duration::from_secs(5));
    for _ in 0..50 {
        let text = std::fs::read_to_string(&count).unwrap();
        if text.lines().count() >= 2 {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("launcher did not reopen after previous window closed: {again:?}");
}

#[test]
fn desktop_flag_reports_missing_host_terminal() {
    let dir = TempDir::new("desktop-missing");
    let runtime = dir.join("runtime");
    std::fs::create_dir_all(&runtime).unwrap();
    let mut session = spawn(
        &argv(&[&roxi_bin(), "--desktop"]),
        &[
            ("PATH", "/definitely/not/a/path".to_owned()),
            ("XDG_RUNTIME_DIR", runtime.display().to_string()),
            ("HOME", dir.join("home").display().to_string()),
            ("XDG_CONFIG_HOME", dir.join("xdg").display().to_string()),
        ],
        &["ROXI_THEME", "ROXI_DESKTOP_TERMINAL"],
        None,
        80,
        20,
    );
    assert_eq!(session.wait(), 1);
    assert!(
        session
            .stderr_text()
            .contains("no desktop host terminal found"),
        "stderr was {:?}",
        session.stderr_text()
    );
}
