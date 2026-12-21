//! Desktop-app host window: a single-shot, centered, borderless launcher.
//!
//! Roxi itself stays a terminal TUI. When launched from a desktop shortcut or
//! from the application menu (`roxi --desktop`), it starts one `foot` window
//! configured as a fixed-size borderless panel and runs `roxi -show drun`
//! inside it. There is no daemon and no persistent process: when the user
//! launches an application or cancels, the window and the process are gone.
//!
//! The compositor places the new window. GNOME centers new windows when
//! `org.gnome.mutter center-new-windows` is enabled (the default used by the
//! installer); no window-positioning protocol or helper is required.

use std::env;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use crate::config;
use crate::desktop::instance::InstanceLock;
use crate::error::{Error, Result};
use crate::modes::drun::find_in_path;
use crate::process;
use crate::terminal::ThemeKind;

/// Width and height in character cells for the desktop host window.
pub const HOST_WINDOW_CHARS: &str = "88x22";
/// Padding inside the host terminal window.
pub const HOST_PADDING: &str = "14x10";

/// Locate the host terminal emulator.
///
/// `ROXI_DESKTOP_TERMINAL` can point to a `foot`-compatible binary; otherwise
/// `foot` is searched in `PATH`.
fn find_host_terminal(path_env: &OsStr) -> Result<PathBuf> {
    if let Some(configured) = env::var_os("ROXI_DESKTOP_TERMINAL")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
    {
        if configured.components().count() > 1 {
            return Ok(configured);
        }
        if let Some(name) = configured.to_str() {
            if let Some(found) = find_in_path(name, path_env) {
                return Ok(found);
            }
        }
        return Err(Error::msg(format!(
            "desktop terminal '{}' not found in PATH",
            configured.to_string_lossy()
        )));
    }

    find_in_path("foot", path_env).ok_or_else(|| {
        Error::msg("no desktop host terminal found: install foot or set ROXI_DESKTOP_TERMINAL")
    })
}

/// Build the argv that opens the centered host window running `roxi -show
/// drun`. Kept pure so tests can inspect the exact command without spawning
/// anything.
pub fn host_command(exe: &Path, path_env: &OsStr, theme: ThemeKind) -> Result<Vec<String>> {
    let foot = find_host_terminal(path_env)?;
    let background = format!("colors.background={}", theme.background_hex());
    let mut argv = vec![
        foot.to_string_lossy().into_owned(),
        "--app-id=roxi".to_owned(),
        "--title=Roxi".to_owned(),
        format!("--window-size-chars={HOST_WINDOW_CHARS}"),
        "--override=csd.preferred=none".to_owned(),
        "--override=csd.size=0".to_owned(),
        format!("--override=main.pad={HOST_PADDING}"),
        format!("--override={background}"),
    ];
    argv.push(exe.to_string_lossy().into_owned());
    argv.push("-show".to_owned());
    argv.push("drun".to_owned());
    Ok(argv)
}

/// If `WAYLAND_DISPLAY` is not set, check the default Wayland socket in
/// `XDG_RUNTIME_DIR`. GNOME keybindings launch commands without
/// `WAYLAND_DISPLAY`, and foot does not add it for its children, which makes
/// Wayland-only clients such as Firefox fail to start.
fn inferred_wayland_display(
    wayland_display: Option<&OsStr>,
    xdg_runtime_dir: Option<&OsStr>,
) -> Option<&'static str> {
    if wayland_display.is_some_and(|value| !value.is_empty()) {
        return None;
    }
    let runtime_dir = Path::new(xdg_runtime_dir?);
    runtime_dir
        .join("wayland-0")
        .exists()
        .then_some("wayland-0")
}

/// Open the desktop host window and return immediately.
///
/// The new `foot` process is detached in its own session with `/dev/null`
/// standard streams, so the keybinding invocation exits at once and the
/// launcher lives only as long as the window.
pub fn launch_desktop() -> Result<()> {
    let Some(lock) = InstanceLock::acquire()? else {
        // One launcher window per session: a second shortcut press is a no-op.
        return Ok(());
    };
    let exe = env::current_exe()?;
    let path_env = env::var_os("PATH").unwrap_or_default();
    let argv = host_command(&exe, &path_env, config::resolve_theme())?;
    let wayland_display = env::var_os("WAYLAND_DISPLAY");
    let xdg_runtime_dir = env::var_os("XDG_RUNTIME_DIR");
    let inferred = inferred_wayland_display(wayland_display.as_deref(), xdg_runtime_dir.as_deref());
    let lock_fd = lock.raw_fd().to_string();
    let mut extra_env: Vec<(&str, &str)> = Vec::new();
    if let Some(display) = inferred {
        extra_env.push(("WAYLAND_DISPLAY", display));
    }
    extra_env.push(("ROXI_LOCK_FD", &lock_fd));
    process::spawn_detached_with_env(&argv, None, &extra_env)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::sync::atomic::{AtomicU32, Ordering};

    fn temp_dir(tag: &str) -> PathBuf {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let id = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = env::temp_dir().join(format!("roxi-host-test-{}-{tag}-{id}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn make_executable(path: &Path) {
        fs::write(path, b"#!/bin/sh\nexit 0\n").unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[test]
    fn desktop_command_is_borderless_centered_size_and_uses_theme_background() {
        let dir = temp_dir("ok");
        let foot = dir.join("foot");
        make_executable(&foot);
        let path_env = dir.as_os_str();
        let exe = Path::new("/opt/roxi/roxi");

        let argv = host_command(exe, path_env, ThemeKind::NordDark).unwrap();
        assert_eq!(argv[0], foot.to_string_lossy());
        for flag in [
            "--app-id=roxi",
            "--title=Roxi",
            "--window-size-chars=88x22",
            "--override=csd.preferred=none",
            "--override=csd.size=0",
            "--override=main.pad=14x10",
            "--override=colors.background=2e3440",
        ] {
            assert!(argv.iter().any(|arg| arg == flag), "missing {flag}");
        }
        assert_eq!(&argv[argv.len() - 3..], ["/opt/roxi/roxi", "-show", "drun"]);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn wayland_display_is_inferred_when_missing() {
        let dir = temp_dir("wayland");
        fs::write(dir.join("wayland-0"), b"").unwrap();
        assert_eq!(
            inferred_wayland_display(None, Some(dir.as_os_str())),
            Some("wayland-0")
        );
        assert_eq!(
            inferred_wayland_display(Some(OsStr::new("wayland-1")), Some(dir.as_os_str())),
            None
        );
        fs::remove_file(dir.join("wayland-0")).unwrap();
        assert_eq!(inferred_wayland_display(None, Some(dir.as_os_str())), None);
        assert_eq!(inferred_wayland_display(None, None), None);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn desktop_command_requires_foot() {
        let dir = temp_dir("missing");
        let err =
            host_command(Path::new("/bin/roxi"), dir.as_os_str(), ThemeKind::Mono).unwrap_err();
        assert!(err.to_string().contains("no desktop host terminal"));
        fs::remove_dir_all(dir).unwrap();
    }
}
