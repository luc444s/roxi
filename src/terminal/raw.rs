//! Minimal, audited `unsafe` FFI for termios, terminal size and `poll(2)`.
//!
//! Everything unsafe in this module is a thin wrapper around libc calls whose
//! pointers come from valid Rust-owned storage for the duration of the call.

use std::fs::{File, OpenOptions};
use std::io;
use std::mem::MaybeUninit;
use std::os::fd::{AsRawFd, RawFd};
use std::os::raw::{c_int, c_ulong};

// Linux termios layout (glibc, x86_64 and aarch64).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
struct Termios {
    c_iflag: u32,
    c_oflag: u32,
    c_cflag: u32,
    c_lflag: u32,
    c_line: u8,
    c_cc: [u8; 32],
    c_ispeed: u32,
    c_ospeed: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct WinSize {
    ws_row: u16,
    ws_col: u16,
    ws_xpixel: u16,
    ws_ypixel: u16,
}

// Linux `struct pollfd`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct PollFd {
    pub fd: RawFd,
    pub events: i16,
    pub revents: i16,
}

pub const POLLIN: i16 = 0x001;
pub const POLLERR: i16 = 0x008;
pub const POLLHUP: i16 = 0x010;
pub const POLLNVAL: i16 = 0x020;

const IGNBRK: u32 = 0o000001;
const BRKINT: u32 = 0o000002;
const PARMRK: u32 = 0o000010;
const ISTRIP: u32 = 0o000040;
const INLCR: u32 = 0o000100;
const IGNCR: u32 = 0o000200;
const ICRNL: u32 = 0o000400;
const IXON: u32 = 0o002000;
const IXOFF: u32 = 0o010000;

const OPOST: u32 = 0o000001;

const CSIZE: u32 = 0o000060;
const CS8: u32 = 0o000060;
const PARENB: u32 = 0o000400;

const ISIG: u32 = 0o000001;
const ICANON: u32 = 0o000002;
const ECHO: u32 = 0o000010;
const ECHONL: u32 = 0o000100;
const IEXTEN: u32 = 0o100000;

const VTIME: usize = 5;
const VMIN: usize = 6;

const TCSAFLUSH: c_int = 2;
const TIOCGWINSZ: c_ulong = 0x5413;

unsafe extern "C" {
    fn tcgetattr(fd: c_int, termios: *mut Termios) -> c_int;
    fn tcsetattr(fd: c_int, optional_actions: c_int, termios: *const Termios) -> c_int;
    fn ioctl(fd: c_int, request: c_ulong, ...) -> c_int;
    fn poll(fds: *mut PollFd, nfds: c_ulong, timeout: c_int) -> c_int;
}

/// `poll(2)` wrapper used by the event loop.
///
/// `Err(Interrupted)` is returned unchanged so the caller can retry.
pub fn poll_fds(fds: &mut [PollFd], timeout_ms: i32) -> io::Result<usize> {
    // SAFETY: `fds` is a valid mutable slice of `pollfd` for the duration of
    // the call; the kernel only reads/writes `fds.len()` entries.
    let rc = unsafe { poll(fds.as_mut_ptr(), fds.len() as c_ulong, timeout_ms) };
    if rc < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(rc as usize)
    }
}

/// Owns `/dev/tty` in raw mode and restores the original termios settings on
/// drop, including when unwinding from a panic.
#[derive(Debug)]
pub struct RawMode {
    tty: File,
    original: Termios,
    active: bool,
}

impl RawMode {
    /// Open `/dev/tty`, save its state and switch it to raw mode.
    pub fn enter() -> io::Result<Self> {
        let tty = OpenOptions::new().read(true).write(true).open("/dev/tty")?;
        let fd = tty.as_raw_fd();

        let mut original = MaybeUninit::<Termios>::uninit();
        // SAFETY: `fd` is an open terminal descriptor and `original` points to
        // writable, correctly sized storage.
        if unsafe { tcgetattr(fd, original.as_mut_ptr()) } != 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: tcgetattr succeeded, therefore it initialised the struct.
        let original = unsafe { original.assume_init() };

        let mut raw = original;
        raw.c_iflag &= !(IGNBRK | BRKINT | PARMRK | ISTRIP | INLCR | IGNCR | ICRNL | IXON | IXOFF);
        raw.c_oflag &= !OPOST;
        raw.c_cflag &= !(CSIZE | PARENB);
        raw.c_cflag |= CS8;
        raw.c_lflag &= !(ECHO | ECHONL | ICANON | ISIG | IEXTEN);
        // VMIN = 1, VTIME = 0: blocking reads return as soon as one byte is
        // available, so the event loop sleeps in poll() when idle.
        raw.c_cc[VMIN] = 1;
        raw.c_cc[VTIME] = 0;

        // SAFETY: `fd` is open and `raw` is a fully initialised termios value.
        if unsafe { tcsetattr(fd, TCSAFLUSH, &raw) } != 0 {
            return Err(io::Error::last_os_error());
        }

        Ok(Self {
            tty,
            original,
            active: true,
        })
    }

    /// The controlling terminal file, usable for reads and writes.
    pub fn tty(&self) -> &File {
        &self.tty
    }

    /// Duplicate the terminal descriptor (used by the renderer for writes).
    pub fn try_clone_tty(&self) -> io::Result<File> {
        self.tty.try_clone()
    }

    /// Current terminal size as `(columns, rows)`, without clamping.
    pub fn size(&self) -> io::Result<(usize, usize)> {
        terminal_size(self.tty.as_raw_fd())
    }

    /// Restore the saved termios state immediately. Idempotent.
    pub fn restore(&mut self) {
        if !self.active {
            return;
        }
        self.active = false;
        // SAFETY: `self.tty` is still open and `self.original` was produced by
        // tcgetattr on the same descriptor.
        let _ = unsafe { tcsetattr(self.tty.as_raw_fd(), TCSAFLUSH, &self.original) };
    }
}

impl Drop for RawMode {
    fn drop(&mut self) {
        self.restore();
    }
}

/// Query `TIOCGWINSZ` for an open terminal descriptor.
pub fn terminal_size(fd: RawFd) -> io::Result<(usize, usize)> {
    let mut size = WinSize::default();
    // SAFETY: `fd` is an open descriptor and `size` is valid writable storage
    // for the `winsize` structure requested by TIOCGWINSZ.
    if unsafe { ioctl(fd, TIOCGWINSZ, &mut size as *mut WinSize) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok((usize::from(size.ws_col), usize::from(size.ws_row)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn termios_layout_matches_glibc_sizes() {
        // 4*4 + 1 + 32 + padding(3) + 4 + 4 = 60 bytes on 64-bit glibc Linux.
        assert_eq!(std::mem::size_of::<Termios>(), 60);
        assert_eq!(std::mem::size_of::<WinSize>(), 8);
        assert_eq!(std::mem::size_of::<PollFd>(), 8);
    }
}
