//! Command-line parsing for Roxi.
//!
//! Only the documented Phase 1.0 interface is accepted. Parsing is manual so
//! that Roxi keeps zero Cargo dependencies and never interprets arguments as a
//! shell would.

use crate::error::{Error, Result};

/// The three functional launcher modes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModeKind {
    Drun,
    Run,
    Dmenu,
}

impl ModeKind {
    /// Canonical name used in the interface.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Drun => "drun",
            Self::Run => "run",
            Self::Dmenu => "dmenu",
        }
    }
}

/// What the process should do after parsing its arguments.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Show(ModeKind),
    /// Launch the `drun` launcher inside a centered, borderless host window.
    Desktop,
    Help,
    Version,
}

/// Short usage text printed for `--help`.
pub const USAGE: &str = "\
ROXI — launch anything. Waste nothing.

USAGE:
    roxi                  Launch the application menu (same as -show drun)
    roxi -show drun       Browse and launch .desktop applications
    roxi -show run        Search executables in $PATH and run them with arguments
    roxi -dmenu           Pick one line from stdin (fuzzy filter)
    roxi --desktop        Open drun in a centered, borderless desktop window
    roxi --help           Show this help
    roxi --version        Show the version

KEYS:
    Up/Down, Ctrl+J/K, Ctrl+N/P  Navigate
    PageUp/PageDown              Move by one page
    Enter                        Launch / select / apply theme
    Esc, Ctrl+C                  Cancel (exit status 1)
    Left/Right, Home/End         Move the text cursor
    Backspace, Ctrl+U, Ctrl+W    Edit the query
    Mouse hover                  Select the row under the pointer
    Mouse left click             Select and launch/apply the clicked row
    Mouse wheel                  Scroll the result list by three rows

COMMAND:
    /themes [filtro]   Pick a theme and save it as the new default.
                       Options: catppuccin-mocha, nord-dark, mono.

CONFIG:
    $XDG_CONFIG_HOME/roxi/config (or ~/.config/roxi/config)

ENVIRONMENT:
    ROXI_TERMINAL   Terminal emulator command for Terminal=true apps.
                    May contain the standalone placeholders {cmd} and {args}.
    ROXI_THEME      Override saved theme: catppuccin-mocha, nord-dark or mono.
    COLORTERM       Set to truecolor or 24bit to enable 24-bit colours.

In -dmenu mode stdin is the item list, stdout receives only the selection,
and /dev/tty is used for keyboard input and rendering.
";

/// Parse arguments *without* the program name (`argv[0]`).
pub fn parse<I, S>(args: I) -> Result<Command>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let args: Vec<String> = args
        .into_iter()
        .map(|arg| arg.as_ref().to_owned())
        .collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();

    match args.as_slice() {
        [] => Ok(Command::Show(ModeKind::Drun)),
        ["--help"] | ["-h"] => Ok(Command::Help),
        ["--version"] | ["-V"] => Ok(Command::Version),
        ["--desktop"] | ["--app"] => Ok(Command::Desktop),
        ["-dmenu"] => Ok(Command::Show(ModeKind::Dmenu)),
        ["-show", mode] => parse_show(mode),
        [arg] if arg.starts_with("-show=") => parse_show(&arg[6..]),
        ["-show"] => Err(Error::cli("option -show requires a mode: drun or run")),
        _ => Err(Error::cli(format!(
            "invalid arguments: {}\nTry 'roxi --help'.",
            args.join(" ")
        ))),
    }
}

fn parse_show(mode: &str) -> Result<Command> {
    match mode {
        "drun" => Ok(Command::Show(ModeKind::Drun)),
        "run" => Ok(Command::Show(ModeKind::Run)),
        other => Err(Error::cli(format!(
            "unsupported -show mode '{other}' (expected drun or run)"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_is_drun() {
        assert_eq!(
            parse(Vec::<&str>::new()).unwrap(),
            Command::Show(ModeKind::Drun)
        );
    }

    #[test]
    fn parses_documented_commands() {
        assert_eq!(
            parse(["-show", "drun"]).unwrap(),
            Command::Show(ModeKind::Drun)
        );
        assert_eq!(
            parse(["-show", "run"]).unwrap(),
            Command::Show(ModeKind::Run)
        );
        assert_eq!(parse(["-show=run"]).unwrap(), Command::Show(ModeKind::Run));
        assert_eq!(parse(["-dmenu"]).unwrap(), Command::Show(ModeKind::Dmenu));
        assert_eq!(parse(["--desktop"]).unwrap(), Command::Desktop);
        assert_eq!(parse(["--app"]).unwrap(), Command::Desktop);
        assert_eq!(parse(["--help"]).unwrap(), Command::Help);
        assert_eq!(parse(["--version"]).unwrap(), Command::Version);
    }

    #[test]
    fn rejects_unknown_arguments() {
        for args in [
            vec!["-show"],
            vec!["-show", "dmenu"],
            vec!["-show", "window"],
            vec!["-dmenu", "extra"],
            vec!["--bogus"],
        ] {
            let err = parse(args).unwrap_err();
            assert!(matches!(err, Error::Cli(_)));
        }
    }
}
