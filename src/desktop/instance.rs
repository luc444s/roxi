//! Per-session single-instance lock for the desktop launcher.
//!
//! `roxi --desktop` acquires an exclusive, non-blocking `flock(2)` in
//! `$XDG_RUNTIME_DIR` before opening the host window. The lock file descriptor
//! is inherited by the `foot` window and by the hosted `roxi -show drun`, so
//! pressing the shortcut again while the launcher is open simply exits without
//! creating a second window. The descriptor is marked close-on-exec inside the
//! hosted Roxi so launched applications never keep the launcher locked after
//! the window closes.

use std::ffi::{CString, c_char, c_int};
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use crate::error::{Error, Result};

const O_RDWR: c_int = 2;
const O_CREAT: c_int = 0o100;
const LOCK_EX: c_int = 2;
const LOCK_NB: c_int = 4;
const F_GETFD: c_int = 1;
const F_SETFD: c_int = 2;
const FD_CLOEXEC: c_int = 1;
const EAGAIN: i32 = 11;

unsafe extern "C" {
    fn open(path: *const c_char, flags: c_int, ...) -> c_int;
    fn flock(fd: c_int, operation: c_int) -> c_int;
    fn close(fd: c_int) -> c_int;
    fn fcntl(fd: c_int, cmd: c_int, ...) -> c_int;
    fn getuid() -> u32;
}

/// An acquired single-instance lock; releasing it closes the descriptor.
#[derive(Debug)]
pub struct InstanceLock {
    fd: c_int,
}

impl InstanceLock {
    /// Acquire the session lock. Returns `Ok(None)` when another Roxi desktop
    /// window is already open in this session.
    pub fn acquire() -> Result<Option<Self>> {
        Self::acquire_at(&lock_path())
    }

    fn acquire_at(path: &Path) -> Result<Option<Self>> {
        let c_path = CString::new(path.as_os_str().as_bytes())
            .map_err(|_| Error::msg("invalid lock file path"))?;
        // SAFETY: `c_path` is a valid NUL-terminated string for the duration of
        // the call; `open` is variadic and receives the mode required by
        // `O_CREAT`.
        let fd = unsafe { open(c_path.as_ptr(), O_RDWR | O_CREAT, 0o600 as c_int) };
        if fd < 0 {
            return Err(Error::msg(format!(
                "failed to open lock file '{}': {}",
                path.display(),
                io::Error::last_os_error()
            )));
        }
        // SAFETY: `fd` is a valid descriptor returned by `open`.
        if unsafe { flock(fd, LOCK_EX | LOCK_NB) } != 0 {
            let error = io::Error::last_os_error();
            // SAFETY: `fd` is a valid descriptor owned by this function.
            unsafe {
                close(fd);
            }
            if error.raw_os_error() == Some(EAGAIN) {
                return Ok(None);
            }
            return Err(Error::msg(format!(
                "failed to lock '{}': {error}",
                path.display()
            )));
        }
        Ok(Some(Self { fd }))
    }

    pub const fn raw_fd(&self) -> c_int {
        self.fd
    }
}

impl Drop for InstanceLock {
    fn drop(&mut self) {
        // SAFETY: `fd` is owned by this guard and is closed exactly once.
        unsafe {
            close(self.fd);
        }
    }
}

/// Mark the inherited lock descriptor close-on-exec in the hosted Roxi.
///
/// `foot` keeps its own copy until the window closes, while applications
/// launched by Roxi do not inherit the descriptor.
pub fn mark_lock_close_on_exec(fd: i32) {
    // SAFETY: `fcntl` only inspects/updates flags on the given descriptor; an
    // invalid descriptor is ignored.
    unsafe {
        let flags = fcntl(fd, F_GETFD);
        if flags >= 0 {
            fcntl(fd, F_SETFD, flags | FD_CLOEXEC);
        }
    }
}

fn lock_path() -> PathBuf {
    if let Some(dir) = std::env::var_os("XDG_RUNTIME_DIR").filter(|value| !value.is_empty()) {
        let dir = PathBuf::from(dir);
        if dir.is_dir() {
            return dir.join("roxi-desktop.lock");
        }
    }
    // SAFETY: `getuid` has no preconditions.
    let uid = unsafe { getuid() };
    std::env::temp_dir().join(format!("roxi-desktop-{uid}.lock"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::atomic::{AtomicU32, Ordering};

    fn temp_file(tag: &str) -> PathBuf {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let id = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir =
            std::env::temp_dir().join(format!("roxi-lock-test-{}-{tag}-{id}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir.join("roxi-desktop.lock")
    }

    #[test]
    fn second_acquire_fails_until_first_is_dropped() {
        let path = temp_file("exclusive");
        let first = InstanceLock::acquire_at(&path).unwrap().unwrap();
        assert!(InstanceLock::acquire_at(&path).unwrap().is_none());
        drop(first);
        let second = InstanceLock::acquire_at(&path).unwrap().unwrap();
        drop(second);
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn close_on_exec_flag_is_applied() {
        let path = temp_file("cloexec");
        let lock = InstanceLock::acquire_at(&path).unwrap().unwrap();
        mark_lock_close_on_exec(lock.raw_fd());
        // SAFETY: `lock.raw_fd()` is a valid descriptor owned by `lock`.
        let flags = unsafe { fcntl(lock.raw_fd(), F_GETFD) };
        assert!(flags >= 0);
        assert_ne!(flags & FD_CLOEXEC, 0);
        drop(lock);
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }
}
