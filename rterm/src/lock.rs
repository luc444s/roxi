//! Per-session single-instance lock for the desktop host window.
//!
//! Uses a non-blocking `flock(2)` on `$XDG_RUNTIME_DIR/roxi-desktop.lock`
//! (shared with `roxi --desktop`). The descriptor is `O_CLOEXEC`, so the
//! hosted command and applications never inherit the lock while the host
//! process itself keeps it until exit.

use std::ffi::CString;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

pub struct InstanceLock {
    fd: libc::c_int,
}

impl InstanceLock {
    /// Acquire the lock. `Ok(None)` means another launcher window is open in
    /// this session and the caller should exit silently.
    pub fn acquire() -> Result<Option<Self>, String> {
        let path = lock_path();
        let c_path = CString::new(path.as_os_str().as_bytes())
            .map_err(|_| "invalid lock file path".to_string())?;
        // SAFETY: `c_path` is a valid NUL-terminated path and the mode is used
        // because O_CREAT is set.
        let fd = unsafe {
            libc::open(
                c_path.as_ptr(),
                libc::O_RDWR | libc::O_CREAT | libc::O_CLOEXEC,
                0o600 as libc::mode_t,
            )
        };
        if fd < 0 {
            return Err(format!(
                "failed to open lock file '{}': {}",
                path.display(),
                io::Error::last_os_error()
            ));
        }
        // SAFETY: `fd` is an open, owned descriptor.
        if unsafe { libc::flock(fd, libc::LOCK_EX | libc::LOCK_NB) } != 0 {
            let error = io::Error::last_os_error();
            // SAFETY: `fd` is closed exactly once here on the failure path.
            unsafe { libc::close(fd) };
            if error.kind() == io::ErrorKind::WouldBlock {
                return Ok(None);
            }
            return Err(format!("failed to lock '{}': {error}", path.display()));
        }
        Ok(Some(Self { fd }))
    }
}

impl Drop for InstanceLock {
    fn drop(&mut self) {
        // SAFETY: `fd` is owned by this guard and closed exactly once.
        unsafe { libc::close(self.fd) };
    }
}

fn lock_path() -> PathBuf {
    if let Some(dir) = std::env::var_os("XDG_RUNTIME_DIR").filter(|value| !value.is_empty()) {
        let dir = PathBuf::from(dir);
        if dir.is_dir() {
            return dir.join("roxi-desktop.lock");
        }
    }
    // SAFETY: getuid has no preconditions.
    let uid = unsafe { libc::getuid() };
    Path::new("/tmp").join(format!("roxi-desktop-{uid}.lock"))
}
