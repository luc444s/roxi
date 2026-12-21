//! Minimal pseudoterminal harness for integration tests.
//!
//! It uses `forkpty(3)` + `execve(2)` directly so the tests need no external
//! crates and no external helper programs. Everything that can allocate is
//! prepared before `fork`; the child only calls `dup2`, `execve` and `_exit`.
#![allow(dead_code)]

use std::collections::BTreeMap;
use std::ffi::{CString, OsString};
use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::raw::{c_char, c_int, c_ulong};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

const TIOCSWINSZ: c_ulong = 0x5414;
const SIGWINCH: c_int = 28;
const SIGKILL: c_int = 9;
const WNOHANG: c_int = 1;
const O_CLOEXEC: c_int = 0o2000000;

#[repr(C)]
#[derive(Clone, Copy)]
struct WinSize {
    ws_row: u16,
    ws_col: u16,
    ws_xpixel: u16,
    ws_ypixel: u16,
}

unsafe extern "C" {
    fn forkpty(
        amaster: *mut c_int,
        name: *mut c_char,
        termp: *const std::ffi::c_void,
        winp: *const WinSize,
    ) -> c_int;
    fn pipe2(fds: *mut c_int, flags: c_int) -> c_int;
    fn dup2(oldfd: c_int, newfd: c_int) -> c_int;
    fn close(fd: c_int) -> c_int;
    fn execve(
        pathname: *const c_char,
        argv: *const *const c_char,
        envp: *const *const c_char,
    ) -> c_int;
    fn _exit(status: c_int) -> !;
    fn waitpid(pid: c_int, status: *mut c_int, options: c_int) -> c_int;
    fn kill(pid: c_int, sig: c_int) -> c_int;
    fn ioctl(fd: c_int, request: c_ulong, ...) -> c_int;
}

/// Absolute path of the freshly built `roxi` binary for this integration test.
pub fn roxi_bin() -> String {
    env!("CARGO_BIN_EXE_roxi").to_owned()
}

/// Helper to build an owned argv vector.
pub fn argv(parts: &[&str]) -> Vec<String> {
    parts.iter().map(|part| (*part).to_owned()).collect()
}

pub struct PtySession {
    master: File,
    /// Parent-side slave handle kept open so the pty master does not report
    /// EIO in the window before roxi opens `/dev/tty`, and so reader threads
    /// can be joined after the child exits.
    slave_guard: Option<File>,
    pid: c_int,
    _stdin_writer: Option<File>,
    stdout_reader: Option<JoinHandle<()>>,
    stderr_reader: Option<JoinHandle<()>>,
    screen_reader: Option<JoinHandle<()>>,
    stdout: Arc<Mutex<Vec<u8>>>,
    stderr: Arc<Mutex<Vec<u8>>>,
    screen: Arc<Mutex<Vec<u8>>>,
    exit_code: Option<i32>,
}

/// Spawn `argv[0]` on a new pseudoterminal with `cols` x `rows`.
///
/// * `stdin` is a pipe (closed immediately after writing `stdin_data`), so
///   tests can verify that the TUI reads the list from stdin and keys from
///   `/dev/tty` without mixing them.
/// * stdout and stderr are pipes, kept separate from the terminal screen.
/// * `env` overrides or adds variables; `remove_env` removes inherited ones.
pub fn spawn(
    argv: &[String],
    env: &[(&str, String)],
    remove_env: &[&str],
    stdin_data: Option<&[u8]>,
    cols: u16,
    rows: u16,
) -> PtySession {
    assert!(!argv.is_empty(), "argv must not be empty");

    // Environment is prepared before fork.
    let mut environment: BTreeMap<OsString, OsString> = std::env::vars_os().collect();
    for key in remove_env {
        environment.remove(&OsString::from(key));
    }
    for (key, value) in env {
        environment.insert(OsString::from(key), OsString::from(value));
    }
    environment
        .entry(OsString::from("TERM"))
        .or_insert_with(|| OsString::from("xterm-256color"));

    let path = CString::new(argv[0].as_bytes()).expect("binary path contains NUL");
    let c_args: Vec<CString> = argv
        .iter()
        .map(|arg| CString::new(arg.as_bytes()).expect("argument contains NUL"))
        .collect();
    let mut arg_ptrs: Vec<*const c_char> = c_args.iter().map(|arg| arg.as_ptr()).collect();
    arg_ptrs.push(std::ptr::null());

    let c_env: Vec<CString> = environment
        .iter()
        .map(|(key, value)| {
            let mut bytes = key.as_bytes().to_vec();
            bytes.push(b'=');
            bytes.extend_from_slice(value.as_bytes());
            CString::new(bytes).expect("environment entry contains NUL")
        })
        .collect();
    let mut env_ptrs: Vec<*const c_char> = c_env.iter().map(|entry| entry.as_ptr()).collect();
    env_ptrs.push(std::ptr::null());

    // Three CLOEXEC pipes: stdin, stdout, stderr.
    let mut stdin_pipe = [-1 as c_int; 2];
    let mut stdout_pipe = [-1 as c_int; 2];
    let mut stderr_pipe = [-1 as c_int; 2];
    for pipe in [&mut stdin_pipe, &mut stdout_pipe, &mut stderr_pipe] {
        // SAFETY: `pipe` points to two valid integers; pipe2 fills them.
        let rc = unsafe { pipe2(pipe.as_mut_ptr(), O_CLOEXEC) };
        assert_eq!(rc, 0, "pipe2 failed: {}", std::io::Error::last_os_error());
    }

    let size = WinSize {
        ws_row: rows,
        ws_col: cols,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    let mut master_fd: c_int = -1;
    let mut slave_name = [0 as c_char; 128];

    // SAFETY: forkpty is called with valid pointers. The child branch only
    // performs async-signal-safe syscalls (dup2/execve/_exit) using buffers
    // prepared before fork. The parent branch closes child-side pipe ends.
    let pid = unsafe {
        forkpty(
            &mut master_fd,
            slave_name.as_mut_ptr(),
            std::ptr::null(),
            &size,
        )
    };
    assert!(
        pid >= 0,
        "forkpty failed: {}",
        std::io::Error::last_os_error()
    );

    if pid == 0 {
        // Child: stdin <- pipe read end, stdout/stderr <- pipe write ends.
        let ok = unsafe {
            dup2(stdin_pipe[0], 0) >= 0
                && dup2(stdout_pipe[1], 1) >= 0
                && dup2(stderr_pipe[1], 2) >= 0
        };
        if ok {
            unsafe {
                execve(path.as_ptr(), arg_ptrs.as_ptr(), env_ptrs.as_ptr());
            }
        }
        unsafe { _exit(127) };
    }

    // Parent.
    // SAFETY: name is NUL-terminated by forkpty and points into our buffer.
    let slave_path = unsafe { std::ffi::CStr::from_ptr(slave_name.as_ptr()) };
    let slave_guard = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(0o400) // O_NOCTTY: do not make the test process acquire it.
        .open(std::ffi::OsStr::from_bytes(slave_path.to_bytes()))
        .expect("failed to open pty slave guard");
    unsafe {
        close(stdin_pipe[0]);
        close(stdout_pipe[1]);
        close(stderr_pipe[1]);
    }
    // SAFETY: the three remaining descriptors are fresh and owned here.
    let mut stdin_writer = unsafe { File::from_raw_fd(stdin_pipe[1]) };
    let mut stdout_file = unsafe { File::from_raw_fd(stdout_pipe[0]) };
    let mut stderr_file = unsafe { File::from_raw_fd(stderr_pipe[0]) };
    // SAFETY: master_fd was returned by forkpty and is not owned elsewhere.
    let master = unsafe { File::from_raw_fd(master_fd) };

    if let Some(data) = stdin_data {
        stdin_writer
            .write_all(data)
            .expect("failed to write test stdin");
    }
    drop(stdin_writer);

    let stdout = Arc::new(Mutex::new(Vec::new()));
    let stderr = Arc::new(Mutex::new(Vec::new()));
    let screen = Arc::new(Mutex::new(Vec::new()));

    let stdout_shared = Arc::clone(&stdout);
    let stdout_reader = thread::spawn(move || {
        let mut buffer = [0u8; 4096];
        loop {
            match stdout_file.read(&mut buffer) {
                Ok(0) => break,
                Ok(size) => stdout_shared
                    .lock()
                    .unwrap()
                    .extend_from_slice(&buffer[..size]),
                Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
        }
    });

    let stderr_shared = Arc::clone(&stderr);
    let stderr_reader = thread::spawn(move || {
        let mut buffer = [0u8; 4096];
        loop {
            match stderr_file.read(&mut buffer) {
                Ok(0) => break,
                Ok(size) => stderr_shared
                    .lock()
                    .unwrap()
                    .extend_from_slice(&buffer[..size]),
                Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
        }
    });

    let mut screen_file = master.try_clone().expect("failed to clone pty master");
    let screen_shared = Arc::clone(&screen);
    let screen_reader = thread::spawn(move || {
        let mut buffer = [0u8; 4096];
        loop {
            match screen_file.read(&mut buffer) {
                Ok(0) => break,
                Ok(size) => screen_shared
                    .lock()
                    .unwrap()
                    .extend_from_slice(&buffer[..size]),
                Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => break, // EIO once the slave side is closed.
            }
        }
    });

    PtySession {
        master,
        slave_guard: Some(slave_guard),
        pid,
        _stdin_writer: None,
        stdout_reader: Some(stdout_reader),
        stderr_reader: Some(stderr_reader),
        screen_reader: Some(screen_reader),
        stdout,
        stderr,
        screen,
        exit_code: None,
    }
}

impl PtySession {
    /// Send raw bytes to the terminal as if typed on the keyboard.
    pub fn send(&mut self, bytes: &[u8]) {
        self.master.write_all(bytes).expect("pty write failed");
        self.master.flush().expect("pty flush failed");
    }

    /// Send text followed by Enter (CR).
    pub fn type_line(&mut self, text: &str) {
        self.send(text.as_bytes());
        self.send(b"\r");
    }

    /// Resize the pty and deliver SIGWINCH, as a real terminal emulator would.
    pub fn resize(&mut self, cols: u16, rows: u16) {
        let size = WinSize {
            ws_row: rows,
            ws_col: cols,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        // SAFETY: master is an open pty descriptor and `size` is valid.
        let rc = unsafe { ioctl(self.master.as_raw_fd(), TIOCSWINSZ, &size as *const WinSize) };
        assert_eq!(
            rc,
            0,
            "TIOCSWINSZ failed: {}",
            std::io::Error::last_os_error()
        );
        self.signal(SIGWINCH);
    }

    pub fn signal(&self, signal: c_int) {
        // SAFETY: kill(2) with a valid pid and signal number.
        unsafe {
            kill(self.pid, signal);
        }
    }

    /// Wait up to `timeout` for the child to exit and reap it.
    pub fn wait_timeout(&mut self, timeout: Duration) -> Option<i32> {
        if let Some(code) = self.exit_code {
            return Some(code);
        }
        let deadline = Instant::now() + timeout;
        let mut status: c_int = 0;
        loop {
            // SAFETY: `status` is valid writable storage; WNOHANG never blocks.
            let rc = unsafe { waitpid(self.pid, &mut status, WNOHANG) };
            if rc == self.pid {
                let code = decode_status(status);
                self.finish(code);
                return Some(code);
            }
            if rc < 0 {
                let err = std::io::Error::last_os_error();
                if err.kind() == std::io::ErrorKind::Interrupted {
                    continue;
                }
                self.finish(-1);
                return Some(-1);
            }
            if Instant::now() >= deadline {
                return None;
            }
            thread::sleep(Duration::from_millis(5));
        }
    }

    /// Wait without an explicit timeout (still bounded to 10 seconds).
    pub fn wait(&mut self) -> i32 {
        self.wait_timeout(Duration::from_secs(10))
            .unwrap_or_else(|| panic!("roxi did not exit in time\n{}", self.screen_text()))
    }

    fn finish(&mut self, code: i32) {
        self.exit_code = Some(code);
        // Release the parent-side slave handle so the master reader sees the
        // terminal hang up once all child-side descriptors are closed.
        self.slave_guard.take();
        for handle in [
            self.stdout_reader.take(),
            self.stderr_reader.take(),
            self.screen_reader.take(),
        ]
        .into_iter()
        .flatten()
        {
            let _ = handle.join();
        }
    }

    pub fn exit_code(&self) -> Option<i32> {
        self.exit_code
    }

    pub fn stdout(&self) -> Vec<u8> {
        self.stdout.lock().unwrap().clone()
    }

    pub fn stdout_text(&self) -> String {
        String::from_utf8_lossy(&self.stdout.lock().unwrap()).into_owned()
    }

    pub fn stderr_text(&self) -> String {
        String::from_utf8_lossy(&self.stderr.lock().unwrap()).into_owned()
    }

    /// Everything written to the terminal (escape sequences included).
    pub fn screen_bytes(&self) -> Vec<u8> {
        self.screen.lock().unwrap().clone()
    }

    pub fn screen_text(&self) -> String {
        String::from_utf8_lossy(&self.screen.lock().unwrap()).into_owned()
    }

    /// Wait until the rendered screen contains `needle`, or panic with context.
    pub fn wait_for_screen(&self, needle: &str, timeout: Duration) {
        let deadline = Instant::now() + timeout;
        loop {
            if self.screen_text().contains(needle) {
                return;
            }
            if Instant::now() >= deadline {
                panic!(
                    "timed out waiting for {needle:?} on the pty.\n--- screen ---\n{}\n--- stderr ---\n{}",
                    self.screen_text(),
                    self.stderr_text()
                );
            }
            thread::sleep(Duration::from_millis(5));
        }
    }
}

impl Drop for PtySession {
    fn drop(&mut self) {
        if self.exit_code.is_none() {
            // SAFETY: best-effort cleanup of a live test child.
            unsafe {
                kill(self.pid, SIGKILL);
            }
            let mut status: c_int = 0;
            loop {
                // SAFETY: valid pid and status pointer.
                let rc = unsafe { waitpid(self.pid, &mut status, 0) };
                if rc >= 0 {
                    break;
                }
                if std::io::Error::last_os_error().kind() != std::io::ErrorKind::Interrupted {
                    break;
                }
            }
            self.exit_code = Some(-1);
        }
        self.slave_guard.take();
        for handle in [
            self.stdout_reader.take(),
            self.stderr_reader.take(),
            self.screen_reader.take(),
        ]
        .into_iter()
        .flatten()
        {
            let _ = handle.join();
        }
    }
}

fn decode_status(status: c_int) -> i32 {
    let signal = status & 0x7f;
    if signal == 0 {
        (status >> 8) & 0xff
    } else {
        128 + signal
    }
}

/// Unique temporary directory with recursive cleanup on drop.
pub struct TempDir {
    path: PathBuf,
}

impl TempDir {
    pub fn new(label: &str) -> Self {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("roxi-it-{}-{id}-{label}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("failed to create temp dir");
        Self { path }
    }

    pub fn path(&self) -> &std::path::Path {
        &self.path
    }

    pub fn join(&self, relative: &str) -> PathBuf {
        self.path.join(relative)
    }

    /// Write a file, creating parent directories.
    pub fn write(&self, relative: &str, bytes: &[u8]) -> PathBuf {
        let path = self.join(relative);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("failed to create parent dir");
        }
        std::fs::write(&path, bytes).expect("failed to write temp file");
        path
    }

    /// Write an executable shell script (mode 0o755).
    pub fn script(&self, relative: &str, body: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let path = self.write(relative, body.as_bytes());
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))
            .expect("failed to chmod script");
        path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// Wait until `path` exists and return its contents.
pub fn wait_for_file(path: &std::path::Path, timeout: Duration) -> String {
    let deadline = Instant::now() + timeout;
    loop {
        if let Ok(contents) = std::fs::read_to_string(path) {
            return contents;
        }
        if Instant::now() >= deadline {
            panic!("timed out waiting for file {}", path.display());
        }
        thread::sleep(Duration::from_millis(10));
    }
}

/// Create a `File` from an `OwnedFd` helper for tests that need raw descriptors.
pub fn into_file(fd: OwnedFd) -> File {
    File::from(fd)
}
