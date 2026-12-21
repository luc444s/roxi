//! Process launching without an intermediate shell.
//!
//! * [`spawn_detached`] starts graphical or terminal-emulator applications in
//!   a new session with `/dev/null` as stdin/stdout/stderr, decoupling them
//!   from Roxi and from the terminal Roxi used.
//! * [`exec_replace`] replaces the Roxi process with an interactive command
//!   after the caller has restored the terminal. The shell that started Roxi
//!   waits for the command exactly as if it had been invoked directly.

use std::io;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};

use crate::error::{Error, Result};

unsafe extern "C" {
    fn setsid() -> i32;
}

/// Start `argv` detached from Roxi's session and standard streams.
///
/// The child becomes a session leader (`setsid(2)`), so it has no controlling
/// terminal, and its stdin/stdout/stderr are `/dev/null`. Roxi does not wait;
/// it exits immediately after accepting a selection.
pub fn spawn_detached(argv: &[String], working_dir: Option<&Path>) -> Result<()> {
    spawn_detached_with_env(argv, working_dir, &[])
}

/// Like [`spawn_detached`], adding environment variables to the child.
///
/// Used by the desktop host to pass `WAYLAND_DISPLAY` explicitly when the
/// session launcher started Roxi without it (some clients, notably Firefox,
/// refuse to start without either Wayland or X11 display variables).
pub fn spawn_detached_with_env(
    argv: &[String],
    working_dir: Option<&Path>,
    env: &[(&str, &str)],
) -> Result<()> {
    let Some((program, args)) = argv.split_first() else {
        return Err(Error::msg("cannot launch an empty command"));
    };

    let mut command = Command::new(program);
    command.args(args);
    for (key, value) in env {
        command.env(key, value);
    }
    if let Some(dir) = working_dir {
        command.current_dir(dir);
    }
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());

    // SAFETY: `pre_exec` runs in the forked child between fork and exec. The
    // closure only calls the async-signal-safe `setsid(2)` and constructs an
    // `io::Error` from errno if it fails; it does not allocate or lock.
    unsafe {
        command.pre_exec(|| {
            if setsid() == -1 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        });
    }

    command
        .spawn()
        .map(|_| ())
        .map_err(|err| Error::msg(format!("failed to launch '{program}': {err}")))
}

/// Replace the current process with `program` and `args`.
///
/// Standard streams and the signal mask are inherited as-is; callers must drop
/// the terminal guards first so the interactive program starts on a restored
/// terminal. On success this function never returns.
pub fn exec_replace(program: &Path, args: &[String]) -> Result<()> {
    let mut command = Command::new(program);
    command.args(args);
    let err = command.exec();
    Err(Error::msg(format!(
        "failed to run '{}': {err}",
        program.display()
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_argv_is_rejected() {
        let err = spawn_detached(&[], None).unwrap_err();
        assert!(err.to_string().contains("empty command"));
    }

    #[test]
    fn detached_spawn_applies_extra_environment() {
        let dir = std::env::temp_dir().join(format!("roxi-detached-env-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let out = dir.join("env.txt");
        let argv = vec![
            "/bin/sh".to_owned(),
            "-c".to_owned(),
            format!("printf '%s' \"$ROXI_TEST_VALUE\" > '{}'", out.display()),
        ];
        spawn_detached_with_env(&argv, None, &[("ROXI_TEST_VALUE", "present")]).unwrap();
        let mut contents = String::new();
        for _ in 0..100 {
            if let Ok(read) = std::fs::read_to_string(&out) {
                contents = read;
                if !contents.is_empty() {
                    break;
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(contents, "present");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn detached_spawn_reports_missing_program() {
        let argv = vec!["/definitely/not/a/roxi/test/program".to_owned()];
        let err = spawn_detached(&argv, None).unwrap_err();
        assert!(err.to_string().contains("failed to launch"));
    }

    #[test]
    fn exec_replace_reports_missing_program_without_replacing_test_process() {
        let err = exec_replace(
            Path::new("/definitely/not/a/roxi/test/program"),
            &["argument".to_owned()],
        )
        .unwrap_err();
        assert!(err.to_string().contains("failed to run"));
    }
}
