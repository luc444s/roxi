//! Roxi binary entry point. All logic lives in the `roxi` library crate.

use std::io::{self, Write};
use std::process::ExitCode;

use roxi::cli::{Command, ModeKind, USAGE};
use roxi::error::{Error, Result};
use roxi::modes::dmenu::DmenuMode;
use roxi::modes::drun::DrunMode;
use roxi::modes::run::RunMode;
use roxi::{app, cli};

fn main() -> ExitCode {
    match run_cli() {
        Ok(code) => code,
        Err(Error::Cli(message)) => {
            eprintln!("roxi: {message}");
            ExitCode::from(2)
        }
        Err(error) => {
            eprintln!("roxi: {error}");
            ExitCode::from(1)
        }
    }
}

fn run_cli() -> Result<ExitCode> {
    match cli::parse(std::env::args().skip(1))? {
        Command::Help => {
            write_stdout(USAGE.as_bytes())?;
            Ok(ExitCode::SUCCESS)
        }
        Command::Version => {
            write_stdout(format!("roxi {}\n", env!("CARGO_PKG_VERSION")).as_bytes())?;
            Ok(ExitCode::SUCCESS)
        }
        Command::Show(kind) => {
            if let Some(fd) = std::env::var("ROXI_LOCK_FD")
                .ok()
                .and_then(|value| value.parse::<i32>().ok())
            {
                roxi::desktop::mark_lock_close_on_exec(fd);
            }
            run_mode(kind)
        }
        Command::Desktop => {
            roxi::desktop::launch_desktop()?;
            Ok(ExitCode::SUCCESS)
        }
    }
}

fn run_mode(kind: ModeKind) -> Result<ExitCode> {
    let outcome = match kind {
        ModeKind::Drun => {
            let mode = DrunMode::from_env();
            app::run(&mode)?
        }
        ModeKind::Run => {
            let mode = RunMode::from_env();
            app::run(&mode)?
        }
        ModeKind::Dmenu => {
            let mode = DmenuMode::from_stdin()?;
            app::run(&mode)?
        }
    };
    Ok(match outcome {
        app::Outcome::Accepted => ExitCode::SUCCESS,
        app::Outcome::Cancelled => ExitCode::from(1),
    })
}

fn write_stdout(bytes: &[u8]) -> Result<()> {
    let stdout = io::stdout();
    let mut lock = stdout.lock();
    lock.write_all(bytes)?;
    lock.flush()?;
    Ok(())
}
