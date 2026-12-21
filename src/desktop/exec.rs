//! Safe tokenisation of command lines and freedesktop `Exec` field codes.
//!
//! Roxi never hands an `Exec` string to `sh -c`. The string is split into an
//! argument vector in Rust and passed directly to `execvp`-style process
//! creation. Quoting and backslash escapes are honoured, but no variable,
//! command, glob, tilde or arithmetic expansion is ever performed.

use std::fmt;
use std::path::Path;

/// Errors produced while lexing a strict desktop `Exec` value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExecError {
    UnterminatedQuote,
    DanglingEscape,
}

impl fmt::Display for ExecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnterminatedQuote => write!(f, "unterminated quote in command line"),
            Self::DanglingEscape => write!(f, "dangling backslash in command line"),
        }
    }
}

impl std::error::Error for ExecError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Quote {
    None,
    Double,
    Single,
}

/// Split a command line into arguments without invoking a shell.
///
/// * Unquoted whitespace separates arguments.
/// * Single quotes preserve every character literally until the next `'`.
/// * Double quotes group text; `\"`, `\\`, `\$` and `` \` `` are unescaped.
/// * A backslash outside quotes escapes the following character.
/// * Empty quoted arguments (`""`) are preserved.
///
/// Strict mode (used for `.desktop` files) rejects unterminated quotes and a
/// trailing backslash. Lossy mode (used for interactive input) treats the end
/// of input as closing any open quote.
pub fn lex_command_line(input: &str, strict: bool) -> Result<Vec<String>, ExecError> {
    let mut args = Vec::new();
    let mut current = String::new();
    let mut started = false;
    let mut quote = Quote::None;
    let mut chars = input.chars();

    while let Some(ch) = chars.next() {
        match quote {
            Quote::None => match ch {
                c if c.is_whitespace() => {
                    if started {
                        args.push(std::mem::take(&mut current));
                        started = false;
                    }
                }
                '"' => {
                    started = true;
                    quote = Quote::Double;
                }
                '\'' => {
                    started = true;
                    quote = Quote::Single;
                }
                '\\' => {
                    started = true;
                    match chars.next() {
                        Some(next) => current.push(next),
                        None if strict => return Err(ExecError::DanglingEscape),
                        None => current.push('\\'),
                    }
                }
                other => {
                    started = true;
                    current.push(other);
                }
            },
            Quote::Double => match ch {
                '"' => quote = Quote::None,
                '\\' => match chars.next() {
                    Some(next) if matches!(next, '"' | '\\' | '$' | '`') => current.push(next),
                    Some(next) => {
                        current.push('\\');
                        current.push(next);
                    }
                    None if strict => return Err(ExecError::DanglingEscape),
                    None => current.push('\\'),
                },
                other => current.push(other),
            },
            Quote::Single => match ch {
                '\'' => quote = Quote::None,
                other => current.push(other),
            },
        }
    }

    if strict && quote != Quote::None {
        return Err(ExecError::UnterminatedQuote);
    }
    if started {
        args.push(current);
    }
    Ok(args)
}

/// Convenience wrapper for interactive command lines.
pub fn lex_command_line_lossy(input: &str) -> Vec<String> {
    lex_command_line(input, false).unwrap_or_default()
}

/// Values substituted into an `Exec` template.
#[derive(Debug, Clone, Copy)]
pub struct ExecContext<'a> {
    pub icon: Option<&'a str>,
    pub name: &'a str,
    pub desktop_path: Option<&'a Path>,
    pub files: &'a [String],
    pub urls: &'a [String],
}

impl<'a> ExecContext<'a> {
    /// Context for launching an application without file or URL arguments.
    pub fn application(name: &'a str, icon: Option<&'a str>, desktop_path: &'a Path) -> Self {
        Self {
            icon,
            name,
            desktop_path: Some(desktop_path),
            files: &[],
            urls: &[],
        }
    }
}

/// Tokenise an `Exec` value and expand its field codes.
///
/// Supported codes: `%f`, `%F`, `%u`, `%U`, `%i`, `%c`, `%k`, `%%`.
/// Deprecated codes (`%d`, `%D`, `%n`, `%N`, `%v`, `%m`) and unknown codes are
/// removed, as required by the specification. Arguments that become empty
/// solely because a field code expanded to nothing are dropped.
pub fn expand_exec(exec: &str, context: &ExecContext<'_>) -> Result<Vec<String>, ExecError> {
    let tokens = lex_command_line(exec, true)?;
    let mut argv = Vec::with_capacity(tokens.len());
    let desktop_path = context
        .desktop_path
        .map(|path| path.to_string_lossy().into_owned());

    for token in tokens {
        match token.as_str() {
            "%f" => {
                if let Some(file) = context.files.first() {
                    argv.push(file.clone());
                }
            }
            "%F" => argv.extend(context.files.iter().cloned()),
            "%u" => {
                if let Some(url) = context.urls.first() {
                    argv.push(url.clone());
                }
            }
            "%U" => argv.extend(context.urls.iter().cloned()),
            "%i" => {
                if let Some(icon) = context.icon.filter(|icon| !icon.is_empty()) {
                    argv.push("--icon".to_owned());
                    argv.push(icon.to_owned());
                }
            }
            _ => {
                if let Some(expanded) = expand_token(&token, context, desktop_path.as_deref()) {
                    argv.push(expanded);
                }
            }
        }
    }
    Ok(argv)
}

fn expand_token(
    token: &str,
    context: &ExecContext<'_>,
    desktop_path: Option<&str>,
) -> Option<String> {
    let mut out = String::with_capacity(token.len());
    let mut had_field = false;
    let mut chars = token.chars().peekable();

    while let Some(ch) = chars.next() {
        if ch != '%' {
            out.push(ch);
            continue;
        }
        match chars.next() {
            None => out.push('%'),
            Some('%') => out.push('%'),
            Some('f') => {
                had_field = true;
                if let Some(file) = context.files.first() {
                    out.push_str(file);
                }
            }
            Some('F') => {
                had_field = true;
                if let Some(file) = context.files.first() {
                    out.push_str(file);
                }
            }
            Some('u') => {
                had_field = true;
                if let Some(url) = context.urls.first() {
                    out.push_str(url);
                }
            }
            Some('U') => {
                had_field = true;
                if let Some(url) = context.urls.first() {
                    out.push_str(url);
                }
            }
            Some('i') => {
                had_field = true;
                if let Some(icon) = context.icon.filter(|icon| !icon.is_empty()) {
                    out.push_str(icon);
                }
            }
            Some('c') => {
                had_field = true;
                out.push_str(context.name);
            }
            Some('k') => {
                had_field = true;
                if let Some(path) = desktop_path {
                    out.push_str(path);
                }
            }
            // Deprecated (%d %D %n %N %v %m) and unknown field codes vanish.
            Some(_) => had_field = true,
        }
    }

    if out.is_empty() && had_field {
        None
    } else {
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lex(input: &str) -> Vec<String> {
        lex_command_line(input, true).unwrap()
    }

    fn expand(exec: &str, icon: Option<&str>) -> Vec<String> {
        let path = Path::new("/usr/share/applications/demo.desktop");
        let context = ExecContext::application("Demo App", icon, path);
        expand_exec(exec, &context).unwrap()
    }

    #[test]
    fn lexes_quotes_and_backslashes() {
        assert_eq!(
            lex(r#"app --name "Hello world" 'single quoted' plain\ arg"#),
            ["app", "--name", "Hello world", "single quoted", "plain arg"]
        );
        assert_eq!(
            lex(r#"app "" "a\"b" "c\\d" "e\$f""#),
            ["app", "", "a\"b", "c\\d", "e$f"]
        );
        assert_eq!(lex(r#"app "back\slash""#), ["app", "back\\slash"]);
        assert_eq!(lex("app   spaced\t\nargs"), ["app", "spaced", "args"]);
        assert_eq!(lex(""), Vec::<String>::new());
    }

    #[test]
    fn strict_mode_rejects_malformed_input_but_lossy_mode_does_not() {
        assert_eq!(
            lex_command_line("app \"oops", true).unwrap_err(),
            ExecError::UnterminatedQuote
        );
        assert_eq!(
            lex_command_line("app 'oops", true).unwrap_err(),
            ExecError::UnterminatedQuote
        );
        assert_eq!(
            lex_command_line("app trailing\\", true).unwrap_err(),
            ExecError::DanglingEscape
        );
        assert_eq!(lex_command_line_lossy("app \"oops"), ["app", "oops"]);
        assert_eq!(
            lex_command_line_lossy("app trailing\\"),
            ["app", "trailing\\"]
        );
    }

    #[test]
    fn no_shell_expansion_happens() {
        assert_eq!(
            lex(r#"echo $HOME $(id) `id` * ~ {a,b}"#),
            ["echo", "$HOME", "$(id)", "`id`", "*", "~", "{a,b}"]
        );
        assert_eq!(lex(r#"echo "$HOME" '$PATH'"#), ["echo", "$HOME", "$PATH"]);
    }

    #[test]
    fn expands_icon_name_and_desktop_path() {
        assert_eq!(
            expand("demo --name=%c %i %k %%", Some("demo-icon")),
            [
                "demo",
                "--name=Demo App",
                "--icon",
                "demo-icon",
                "/usr/share/applications/demo.desktop",
                "%"
            ]
        );
        // Without an icon, the whole %i argument disappears.
        assert_eq!(expand("demo %i --run", None), ["demo", "--run"]);
    }

    #[test]
    fn file_and_url_codes_are_removed_when_launching_without_arguments() {
        assert_eq!(
            expand("viewer %f %F %u %U --flag=%f", None),
            ["viewer", "--flag="]
        );
        assert_eq!(expand("viewer %U", None), ["viewer"]);
    }

    #[test]
    fn file_url_and_deprecated_codes_with_values() {
        let files = vec!["/tmp/a b.txt".to_owned(), "/tmp/c.txt".to_owned()];
        let urls = vec!["https://example.org/x".to_owned()];
        let context = ExecContext {
            icon: None,
            name: "Viewer",
            desktop_path: None,
            files: &files,
            urls: &urls,
        };
        let argv = expand_exec(
            "viewer %f %F %u %U %d %D %n %N %v %m %z --title=%c",
            &context,
        )
        .unwrap();
        assert_eq!(
            argv,
            [
                "viewer",
                "/tmp/a b.txt",
                "/tmp/a b.txt",
                "/tmp/c.txt",
                "https://example.org/x",
                "https://example.org/x",
                "--title=Viewer"
            ]
        );
    }

    #[test]
    fn percent_escape_is_not_a_field_code() {
        assert_eq!(expand("demo 100%% %f %%f", None), ["demo", "100%", "%f"]);
        // A token that is only an unknown field code is removed.
        assert_eq!(expand("demo %z --ok", None), ["demo", "--ok"]);
    }

    #[test]
    fn malformed_desktop_exec_is_an_error() {
        let path = Path::new("/tmp/demo.desktop");
        let context = ExecContext::application("Demo", None, path);
        assert_eq!(
            expand_exec("demo \"unterminated", &context).unwrap_err(),
            ExecError::UnterminatedQuote
        );
    }
}
