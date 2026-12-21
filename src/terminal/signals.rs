//! Signal handling through Linux `signalfd(2)` — no signal handlers at all.
//!
//! SIGINT, SIGTERM, SIGHUP and SIGWINCH are blocked in the current thread and
//! delivered as readable events on a file descriptor. This avoids every
//! async-signal-safety hazard: the handler never runs Rust code, allocates, or
//! touches locks. The original signal mask is restored on drop, before Roxi
//! launches or replaces itself with another program.

use std::fs::File;
use std::io::{self, Read};
use std::mem::MaybeUninit;
use std::os::fd::{AsRawFd, FromRawFd, RawFd};
use std::os::raw::c_int;

const SIG_BLOCK: c_int = 0;
const SIG_SETMASK: c_int = 2;

const SIGHUP: c_int = 1;
const SIGINT: c_int = 2;
const SIGTERM: c_int = 15;
const SIGWINCH: c_int = 28;

const SFD_NONBLOCK: c_int = 0o4000;
const SFD_CLOEXEC: c_int = 0o2000000;

/// glibc/musl `sigset_t` on 64-bit Linux is 1024 bits.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
struct SigSet {
    bits: [u64; 16],
}

#[repr(C, align(8))]
struct SignalBuffer([u8; 128]);

unsafe extern "C" {
    fn sigemptyset(set: *mut SigSet) -> c_int;
    fn sigaddset(set: *mut SigSet, signum: c_int) -> c_int;
    fn pthread_sigmask(how: c_int, set: *const SigSet, oldset: *mut SigSet) -> c_int;
    fn signalfd(fd: c_int, mask: *const SigSet, flags: c_int) -> c_int;
}

/// Events decoded from one `read(2)` batch on the signal descriptor.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SignalEvents {
    /// SIGINT, SIGTERM or SIGHUP: leave the UI and restore the terminal.
    pub cancel: bool,
    /// SIGWINCH: re-query the terminal size and repaint.
    pub resize: bool,
}

/// Owning handle for the signal descriptor and the previous signal mask.
#[derive(Debug)]
pub struct SignalFd {
    file: Option<File>,
    old_mask: SigSet,
}

impl SignalFd {
    /// Block the four handled signals and create a non-blocking `signalfd`.
    pub fn setup() -> io::Result<Self> {
        let mut set = MaybeUninit::<SigSet>::uninit();
        let mut old_mask = MaybeUninit::<SigSet>::uninit();

        // SAFETY: both pointers refer to valid, properly aligned storage.
        let rc = unsafe {
            sigemptyset(set.as_mut_ptr());
            sigaddset(set.as_mut_ptr(), SIGHUP);
            sigaddset(set.as_mut_ptr(), SIGINT);
            sigaddset(set.as_mut_ptr(), SIGTERM);
            sigaddset(set.as_mut_ptr(), SIGWINCH);
            pthread_sigmask(SIG_BLOCK, set.as_ptr(), old_mask.as_mut_ptr())
        };
        if rc != 0 {
            return Err(io::Error::from_raw_os_error(rc));
        }
        // SAFETY: pthread_sigmask succeeded and initialised old_mask; the set
        // was initialised by sigemptyset/sigaddset above.
        let (set, old_mask) = unsafe { (set.assume_init(), old_mask.assume_init()) };

        // SAFETY: `set` is a valid signal set for the duration of the call.
        let fd = unsafe { signalfd(-1, &set, SFD_CLOEXEC | SFD_NONBLOCK) };
        if fd < 0 {
            let err = io::Error::last_os_error();
            // SAFETY: restore the mask saved above; no pointers are retained.
            unsafe {
                pthread_sigmask(SIG_SETMASK, &old_mask, std::ptr::null_mut());
            }
            return Err(err);
        }
        // SAFETY: signalfd returned a fresh, owned file descriptor.
        let file = unsafe { File::from_raw_fd(fd) };

        Ok(Self {
            file: Some(file),
            old_mask,
        })
    }

    /// Descriptor to include in `poll(2)`.
    pub fn fd(&self) -> RawFd {
        self.file.as_ref().map_or(-1, AsRawFd::as_raw_fd)
    }

    /// Drain all queued signals without blocking.
    pub fn read_events(&self) -> SignalEvents {
        let mut events = SignalEvents::default();
        let Some(file) = self.file.as_ref() else {
            return events;
        };
        loop {
            let mut buffer = SignalBuffer([0; 128]);
            match (&*file).read(&mut buffer.0) {
                Ok(size) if size >= 4 => {
                    let signo =
                        u32::from_ne_bytes([buffer.0[0], buffer.0[1], buffer.0[2], buffer.0[3]]);
                    match signo as c_int {
                        SIGHUP | SIGINT | SIGTERM => events.cancel = true,
                        SIGWINCH => events.resize = true,
                        _ => {}
                    }
                }
                Ok(_) => break,
                Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => break, // WouldBlock: no more queued signals.
            }
        }
        events
    }
}

impl Drop for SignalFd {
    fn drop(&mut self) {
        // Close signalfd first so pending blocked signals cannot be consumed
        // later, then restore the exact mask that existed before setup().
        drop(self.file.take());
        // SAFETY: `old_mask` was filled by pthread_sigmask in setup().
        unsafe {
            pthread_sigmask(SIG_SETMASK, &self.old_mask, std::ptr::null_mut());
        }
    }
}
