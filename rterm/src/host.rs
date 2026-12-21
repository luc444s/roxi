//! Host event loop wiring PTY, terminal parser and Wayland backend.

use crate::cli::Options;
use crate::input::encode_key_with_mods;
use crate::mouse::{MouseButton, MouseEvent, MouseEventKind, encode_mouse};
use crate::pty::Pty;
use crate::vt::{MouseMode, Terminal};
use crate::wayland::{Backend, InputEvent};
use std::io;
use std::mem::MaybeUninit;
use std::time::Duration;

pub fn run(options: &Options) -> Result<(), String> {
    configure_child_env(options.cols, options.rows);
    let argv: Vec<&str> = options.command.iter().map(String::as_str).collect();
    let mut pty = Pty::spawn(&argv, options.cols, options.rows)
        .map_err(|err| format!("failed to spawn command: {err}"))?;

    let signals = match Signals::new() {
        Ok(signals) => signals,
        Err(err) => {
            terminate_child(&mut pty);
            return Err(format!("failed to set up signal handling: {err}"));
        }
    };

    let mut backend = match Backend::connect(
        options.font.as_deref(),
        options.scale,
        options.cols as usize,
        options.rows as usize,
        options.format,
    ) {
        Ok(backend) => backend,
        Err(err) => {
            terminate_child(&mut pty);
            return Err(err);
        }
    };

    let mut terminal = Terminal::new(options.cols as usize, options.rows as usize);
    let mut dirty = true;
    let mut input_events = Vec::with_capacity(16);
    let result = event_loop(
        &mut pty,
        &mut terminal,
        &mut backend,
        &mut dirty,
        &signals,
        &mut input_events,
    );
    terminate_child(&mut pty);
    result
}

fn event_loop(
    pty: &mut Pty,
    terminal: &mut Terminal,
    backend: &mut Backend,
    dirty: &mut bool,
    signals: &Signals,
    input_events: &mut Vec<InputEvent>,
) -> Result<(), String> {
    loop {
        backend.dispatch_pending()?;
        if backend.should_close() {
            return Ok(());
        }
        forward_input(backend, terminal, pty, input_events);

        if let Some(status) = pty
            .try_wait()
            .map_err(|err| format!("failed to query child: {err}"))?
        {
            let _ = status;
            return Ok(());
        }

        if *dirty || backend.take_redraw() {
            if backend.is_configured() {
                if backend.present(terminal.grid(), terminal.cursor_visible())? {
                    *dirty = false;
                } else {
                    backend.request_redraw();
                }
            } else {
                backend.request_redraw();
            }
        }

        backend.flush()?;

        let mut fds = [
            libc::pollfd {
                fd: pty.master_fd(),
                events: libc::POLLIN,
                revents: 0,
            },
            libc::pollfd {
                fd: backend.poll_fd(),
                events: libc::POLLIN,
                revents: 0,
            },
            libc::pollfd {
                fd: signals.fd(),
                events: libc::POLLIN,
                revents: 0,
            },
        ];

        let rc = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, -1) };
        if rc < 0 {
            let err = io::Error::last_os_error();
            if err.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err(format!("poll failed: {err}"));
        }

        if fds[2].revents & libc::POLLIN != 0 {
            let _ = signals.drain();
            return Ok(());
        }

        if fds[1].revents != 0 {
            backend.read_events()?;
        }

        if fds[0].revents & (libc::POLLIN | libc::POLLHUP | libc::POLLERR) != 0 {
            let mut buf = [0u8; 8192];
            match pty.read(&mut buf) {
                Ok(0) => return Ok(()),
                Ok(n) => {
                    terminal.feed(&buf[..n]);
                    *dirty = true;
                }
                Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                Err(err) => return Err(format!("PTY read failed: {err}")),
            }
        }
    }
}

fn forward_input(
    backend: &mut Backend,
    terminal: &Terminal,
    pty: &mut Pty,
    events: &mut Vec<InputEvent>,
) {
    backend.drain_input_into(events);
    for &event in events.iter() {
        match event {
            InputEvent::Key { key, mods } => {
                let bytes = encode_key_with_mods(key, mods, terminal.app_cursor_keys());
                let _ = pty.write_all(&bytes);
            }
            InputEvent::Mouse { kind, button, x, y } => {
                let mode = terminal.mouse_mode();
                if mode == MouseMode::Off {
                    continue;
                }
                let send = match kind {
                    MouseEventKind::Move => match mode {
                        MouseMode::Motion => true,
                        MouseMode::Drag => button != MouseButton::None,
                        _ => false,
                    },
                    _ => true,
                };
                if !send {
                    continue;
                }
                let mouse = MouseEvent::new(kind, button, x, y);
                let bytes = encode_mouse(&mouse);
                let _ = pty.write_all(&bytes);
            }
        }
    }
}

fn configure_child_env(cols: u16, rows: u16) {
    // SAFETY: called once before the PTY is forked and before any threads exist.
    unsafe {
        std::env::set_var("TERM", "xterm-256color");
        std::env::set_var("COLORTERM", "truecolor");
        std::env::set_var("COLUMNS", cols.to_string());
        std::env::set_var("LINES", rows.to_string());
    }
}

fn terminate_child(pty: &mut Pty) {
    if let Ok(Some(_)) = pty.try_wait() {
        return;
    }
    let _ = pty.kill(libc::SIGTERM);
    for _ in 0..20 {
        if let Ok(Some(_)) = pty.try_wait() {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let _ = pty.kill(libc::SIGKILL);
    let _ = pty.wait();
}

struct Signals {
    fd: libc::c_int,
}

impl Signals {
    fn new() -> io::Result<Self> {
        let mut set = MaybeUninit::<libc::sigset_t>::uninit();
        let fd = unsafe {
            libc::sigemptyset(set.as_mut_ptr());
            let mut set = set.assume_init();
            libc::sigaddset(&mut set, libc::SIGINT);
            libc::sigaddset(&mut set, libc::SIGTERM);
            if libc::sigprocmask(libc::SIG_BLOCK, &set, std::ptr::null_mut()) < 0 {
                return Err(io::Error::last_os_error());
            }
            libc::signalfd(-1, &set, libc::SFD_CLOEXEC | libc::SFD_NONBLOCK)
        };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self { fd })
    }

    fn fd(&self) -> libc::c_int {
        self.fd
    }

    fn drain(&self) -> bool {
        let mut info = MaybeUninit::<libc::signalfd_siginfo>::zeroed();
        let n = unsafe {
            libc::read(
                self.fd,
                info.as_mut_ptr().cast(),
                std::mem::size_of::<libc::signalfd_siginfo>(),
            )
        };
        n > 0
    }
}

impl Drop for Signals {
    fn drop(&mut self) {
        unsafe {
            libc::close(self.fd);
        }
    }
}
