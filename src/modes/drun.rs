//! `drun`: discover and launch freedesktop applications.

use std::collections::HashSet;
use std::env;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use crate::desktop::exec::ExecContext;
use crate::desktop::parser::{
    DesktopEntry, locale_keys_from_env, locale_keys_from_values, parse_desktop,
};
use crate::desktop::{ExecError, expand_exec, lex_command_line};
use crate::error::{Error, Result};
use crate::modes::{Item, Mode};
use crate::process;
use crate::search::fuzzy::FuzzyMatcher;

/// Field weights make every name match outrank generic-name matches, and
/// every generic-name match outrank keyword-only matches. Within one field,
/// the fuzzy score is used unchanged.
const FIELD_NAME_BONUS: i64 = 2_000_000;
const FIELD_GENERIC_BONUS: i64 = 1_000_000;
const FIELD_KEYWORD_BONUS: i64 = 0;

/// Terminal emulators tried, in order, when neither `ROXI_TERMINAL` nor
/// `TERMINAL` is set.
const FALLBACK_TERMINALS: &[&str] = &[
    "xdg-terminal-exec",
    "foot",
    "kitty",
    "alacritty",
    "wezterm",
    "konsole",
    "gnome-terminal",
    "xfce4-terminal",
    "x-terminal-emulator",
    "xterm",
];

/// A discovered application and the file it came from.
#[derive(Debug, Clone)]
pub struct App {
    /// Desktop file ID: path relative to `applications/`, with `/` -> `-`.
    pub id: String,
    pub path: PathBuf,
    pub entry: DesktopEntry,
}

/// Inputs that determine desktop discovery. Kept explicit so tests never need
/// to mutate process-wide environment variables.
#[derive(Debug, Clone)]
pub struct DiscoveryConfig {
    pub data_home: Option<PathBuf>,
    pub data_dirs: Vec<PathBuf>,
    pub current_desktops: Vec<String>,
    pub path_env: OsString,
    pub locale_keys: Vec<String>,
}

impl DiscoveryConfig {
    /// Build the configuration from the XDG environment.
    pub fn from_env() -> Self {
        let data_home = env::var_os("XDG_DATA_HOME")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .or_else(|| {
                env::var_os("HOME")
                    .filter(|value| !value.is_empty())
                    .map(|home| PathBuf::from(home).join(".local/share"))
            });

        let data_dirs = match env::var_os("XDG_DATA_DIRS") {
            Some(value) if !value.is_empty() => env::split_paths(&value)
                .filter(|path| path.is_absolute())
                .collect(),
            _ => vec![
                PathBuf::from("/usr/local/share"),
                PathBuf::from("/usr/share"),
            ],
        };

        let current_desktops = env::var("XDG_CURRENT_DESKTOP")
            .unwrap_or_default()
            .split(':')
            .filter(|name| !name.is_empty())
            .map(str::to_owned)
            .collect();

        Self {
            data_home,
            data_dirs,
            current_desktops,
            path_env: env::var_os("PATH").unwrap_or_default(),
            locale_keys: locale_keys_from_env(),
        }
    }
}

/// Discover applications from the configured XDG data directories.
///
/// Directories are scanned in precedence order (`XDG_DATA_HOME`, then
/// `XDG_DATA_DIRS` left to right). The first file claiming a desktop file ID
/// wins; if it is `Hidden=true`, invalid, or otherwise filtered, it still
/// prevents lower-precedence files with the same ID from appearing.
pub fn discover(config: &DiscoveryConfig) -> Vec<App> {
    let mut seen: HashSet<String> = HashSet::new();
    let mut apps: Vec<App> = Vec::new();

    if let Some(home) = &config.data_home {
        scan_base(&home.join("applications"), config, &mut seen, &mut apps);
    }
    for data_dir in &config.data_dirs {
        scan_base(&data_dir.join("applications"), config, &mut seen, &mut apps);
    }

    // Deterministic display order for the empty query and equal scores.
    apps.sort_by_cached_key(|app| (app.entry.name.to_lowercase(), app.id.clone()));
    apps
}

/// Discover using the current process environment.
pub fn discover_from_env() -> Vec<App> {
    discover(&DiscoveryConfig::from_env())
}

fn scan_base(
    applications_dir: &Path,
    config: &DiscoveryConfig,
    seen: &mut HashSet<String>,
    apps: &mut Vec<App>,
) {
    if !applications_dir.is_dir() {
        return;
    }
    let mut files = Vec::new();
    collect_desktop_files(applications_dir, applications_dir, &mut files);
    files.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));

    for (id, path) in files {
        if !seen.insert(id.clone()) {
            continue;
        }
        let Ok(content) = fs::read_to_string(&path) else {
            continue;
        };
        let Ok(entry) = parse_desktop(&content, &config.locale_keys) else {
            continue;
        };
        if entry.hidden || entry.no_display {
            continue;
        }
        if !show_in_current_desktop(&entry, &config.current_desktops) {
            continue;
        }
        if let Some(try_exec) = &entry.try_exec {
            if find_in_path(try_exec, &config.path_env).is_none() {
                continue;
            }
        }
        apps.push(App { id, path, entry });
    }
}

fn collect_desktop_files(root: &Path, dir: &Path, out: &mut Vec<(String, PathBuf)>) {
    let Ok(read_dir) = fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = read_dir.flatten().collect();
    entries.sort_by_key(|entry| entry.file_name());

    for entry in entries {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        let path = entry.path();
        if file_type.is_dir() {
            collect_desktop_files(root, &path, out);
        } else if file_type.is_file() || file_type.is_symlink() {
            if path.extension() != Some(OsStr::new("desktop")) || !path.is_file() {
                continue;
            }
            let Ok(relative) = path.strip_prefix(root) else {
                continue;
            };
            let mut id = String::new();
            for (index, component) in relative.components().enumerate() {
                if index > 0 {
                    id.push('-');
                }
                id.push_str(&component.as_os_str().to_string_lossy());
            }
            out.push((id, path));
        }
    }
}

fn show_in_current_desktop(entry: &DesktopEntry, current: &[String]) -> bool {
    if !entry.only_show_in.is_empty()
        && !entry
            .only_show_in
            .iter()
            .any(|desktop| current.iter().any(|active| active == desktop))
    {
        return false;
    }
    !entry
        .not_show_in
        .iter()
        .any(|desktop| current.iter().any(|active| active == desktop))
}

/// Whether `path` is a regular file with at least one execute bit.
pub fn is_executable_file(path: &Path) -> bool {
    fs::metadata(path)
        .is_ok_and(|metadata| metadata.is_file() && metadata.permissions().mode() & 0o111 != 0)
}

/// Find `name` in a `PATH`-formatted value, or check it directly when it
/// contains a slash. Empty PATH components mean the current directory.
pub fn find_in_path(name: &str, path_env: &OsStr) -> Option<PathBuf> {
    if name.is_empty() {
        return None;
    }
    if name.contains('/') {
        let path = PathBuf::from(name);
        return is_executable_file(&path).then_some(path);
    }
    for dir in env::split_paths(path_env) {
        let dir = if dir.as_os_str().is_empty() {
            PathBuf::from(".")
        } else {
            dir
        };
        let candidate = dir.join(name);
        if is_executable_file(&candidate) {
            return Some(candidate);
        }
    }
    None
}

/// Compose the final argv for launching `app_argv` inside a terminal emulator.
///
/// Resolution order:
/// 1. `ROXI_TERMINAL` (highest priority, may use `{cmd}` / `{args}` tokens),
/// 2. `TERMINAL`,
/// 3. the first emulator from [`FALLBACK_TERMINALS`] found in `PATH`.
///
/// Without placeholders the launcher style is inferred from the program name:
/// most terminals receive `-e command args...`, `gnome-terminal`/`kgx`/`ptyxis`
/// receive `-- command args...`, `wezterm` receives `start -- ...`, and
/// `xdg-terminal-exec` receives the command directly. No shell is involved.
pub fn terminal_command(app_argv: &[String], path_env: &OsStr) -> Result<Vec<String>> {
    if app_argv.is_empty() {
        return Err(Error::msg("cannot start a terminal for an empty command"));
    }

    let configured = ["ROXI_TERMINAL", "TERMINAL"]
        .iter()
        .find_map(|key| env::var(key).ok().filter(|value| !value.trim().is_empty()));

    let tokens = match configured {
        Some(value) => lex_command_line(&value, false)
            .map_err(|err| Error::msg(format!("invalid terminal command '{value}': {err}")))?,
        None => {
            let terminal = FALLBACK_TERMINALS
                .iter()
                .find_map(|name| find_in_path(name, path_env))
                .ok_or_else(|| {
                    Error::msg(
                        "no terminal emulator found; set ROXI_TERMINAL to the terminal to use",
                    )
                })?;
            vec![terminal.to_string_lossy().into_owned()]
        }
    };

    if tokens.is_empty() {
        return Err(Error::msg("terminal command is empty"));
    }
    Ok(compose_terminal(tokens, app_argv))
}

/// Apply a terminal template (or infer `-e`, `--`, etc.) for `app_argv`.
fn compose_terminal(tokens: Vec<String>, app_argv: &[String]) -> Vec<String> {
    if app_argv.is_empty() {
        return tokens;
    }

    if tokens
        .iter()
        .any(|token| token.contains("{cmd}") || token.contains("{args}"))
    {
        let Some((program, args)) = app_argv.split_first() else {
            return tokens;
        };
        let mut expanded = Vec::with_capacity(tokens.len() + args.len());
        let joined_args = args.join(" ");
        for token in tokens {
            match token.as_str() {
                "{cmd}" => expanded.push(program.clone()),
                "{args}" => expanded.extend(args.iter().cloned()),
                _ => {
                    let mut value = token.replace("{cmd}", program);
                    if value.contains("{args}") {
                        value = value.replace("{args}", &joined_args);
                    }
                    expanded.push(value);
                }
            }
        }
        return expanded;
    }

    let mut tokens = tokens;
    let basename = Path::new(&tokens[0])
        .file_name()
        .and_then(OsStr::to_str)
        .unwrap_or("");
    match basename {
        "xdg-terminal-exec" => tokens.extend(app_argv.iter().cloned()),
        "gnome-terminal" | "kgx" | "ptyxis" => {
            tokens.push("--".to_owned());
            tokens.extend(app_argv.iter().cloned());
        }
        "wezterm" => {
            tokens.push("start".to_owned());
            tokens.push("--".to_owned());
            tokens.extend(app_argv.iter().cloned());
        }
        _ => {
            tokens.push("-e".to_owned());
            tokens.extend(app_argv.iter().cloned());
        }
    }
    tokens
}

/// Expand and launch a `.desktop` application. The process is always detached
/// from Roxi's terminal; `Terminal=true` entries are wrapped in an emulator.
pub fn launch_app(app: &App) -> Result<()> {
    let context = ExecContext::application(&app.entry.name, app.entry.icon.as_deref(), &app.path);
    let mut argv = expand_exec(&app.entry.exec, &context)?;
    if argv.is_empty() {
        return Err(Error::msg(format!(
            "application '{}' has an empty Exec command",
            app.entry.name
        )));
    }
    if app.entry.terminal {
        let path_env = env::var_os("PATH").unwrap_or_default();
        argv = terminal_command(&argv, &path_env)?;
    }
    let working_dir = app.entry.working_dir.as_deref().map(Path::new);
    process::spawn_detached(&argv, working_dir)
}

/// The `drun` launcher mode.
#[derive(Debug)]
pub struct DrunMode {
    apps: Vec<App>,
    items: Vec<Item>,
}

impl DrunMode {
    /// Discover applications from the environment.
    pub fn from_env() -> Self {
        Self::from_apps(discover_from_env())
    }

    /// Build the mode from an already discovered application list.
    pub fn from_apps(apps: Vec<App>) -> Self {
        let items = apps
            .iter()
            .map(|app| {
                let detail = app
                    .entry
                    .generic_name
                    .as_ref()
                    .filter(|generic| !generic.eq_ignore_ascii_case(&app.entry.name))
                    .cloned();
                Item::with_detail(app.entry.name.clone(), detail)
            })
            .collect();
        Self { apps, items }
    }

    pub fn apps(&self) -> &[App] {
        &self.apps
    }
}

impl Mode for DrunMode {
    fn name(&self) -> &'static str {
        "drun"
    }

    fn action_label(&self) -> &'static str {
        "Launch"
    }

    fn items(&self) -> &[Item] {
        &self.items
    }

    fn score(&self, matcher: &mut FuzzyMatcher, index: usize) -> Option<i64> {
        let app = self.apps.get(index)?;
        if matcher.is_empty() {
            return Some(0);
        }

        let mut best: Option<i64> = None;
        let consider = |score: Option<i64>, bonus: i64, best: &mut Option<i64>| {
            if let Some(score) = score {
                let weighted = bonus + score;
                *best = Some(best.map_or(weighted, |current: i64| current.max(weighted)));
            }
        };

        consider(matcher.score(&app.entry.name), FIELD_NAME_BONUS, &mut best);
        if let Some(generic) = &app.entry.generic_name {
            consider(matcher.score(generic), FIELD_GENERIC_BONUS, &mut best);
        }
        for keyword in &app.entry.keywords {
            consider(matcher.score(keyword), FIELD_KEYWORD_BONUS, &mut best);
        }
        best
    }

    fn accept(&self, _input: &str, selected: usize) -> Result<()> {
        let app = self
            .apps
            .get(selected)
            .ok_or_else(|| Error::msg("no application selected"))?;
        launch_app(app)
    }
}

impl From<ExecError> for Error {
    fn from(value: ExecError) -> Self {
        Error::msg(value.to_string())
    }
}

/// Exposed for tests that build locale candidates without touching env vars.
pub fn test_locale_keys(values: &[&str]) -> Vec<String> {
    locale_keys_from_values(values)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    struct TempTree(PathBuf);

    impl TempTree {
        fn new(label: &str) -> Self {
            static COUNTER: AtomicU64 = AtomicU64::new(0);
            let id = COUNTER.fetch_add(1, Ordering::Relaxed);
            let dir = env::temp_dir().join(format!(
                "roxi-drun-test-{}-{id}-{label}",
                std::process::id()
            ));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn file(&self, relative: &str, content: &str) -> PathBuf {
            let path = self.0.join(relative);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, content).unwrap();
            path
        }
    }

    impl Drop for TempTree {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn desktop(name: &str, exec: &str, extra: &str) -> String {
        format!("[Desktop Entry]\nType=Application\nName={name}\nExec={exec}\n{extra}\n")
    }

    fn config(user: &Path, system: &[&Path]) -> DiscoveryConfig {
        DiscoveryConfig {
            data_home: Some(user.to_path_buf()),
            data_dirs: system.iter().map(|p| p.to_path_buf()).collect(),
            current_desktops: vec!["GNOME".to_owned()],
            path_env: OsString::from("/nonexistent-roxi-test-path"),
            locale_keys: Vec::new(),
        }
    }

    #[test]
    fn user_apps_override_system_apps_by_desktop_id() {
        let tree = TempTree::new("precedence");
        let user = tree.0.join("user");
        let sys1 = tree.0.join("sys1");
        let sys2 = tree.0.join("sys2");
        tree.file(
            "user/applications/editor.desktop",
            &desktop("User Editor", "user-editor", ""),
        );
        tree.file(
            "sys1/applications/editor.desktop",
            &desktop("System Editor", "system-editor", ""),
        );
        tree.file(
            "sys1/applications/only-sys1.desktop",
            &desktop("Only Sys1", "sys1", ""),
        );
        tree.file(
            "sys2/applications/only-sys2.desktop",
            &desktop("Only Sys2", "sys2", ""),
        );
        tree.file(
            "sys2/applications/only-sys1.desktop",
            &desktop("Shadowed Copy", "sys2", ""),
        );
        // Nested IDs use '-' in place of '/'.
        tree.file(
            "user/applications/kde/nested.desktop",
            &desktop("Nested", "nested", ""),
        );
        tree.file(
            "sys1/applications/kde-nested.desktop",
            &desktop("System Nested", "sys-nested", ""),
        );

        let apps = discover(&config(&user, &[&sys1, &sys2]));
        let names: Vec<&str> = apps.iter().map(|app| app.entry.name.as_str()).collect();
        assert_eq!(names, ["Nested", "Only Sys1", "Only Sys2", "User Editor"]);
        let nested = apps.iter().find(|a| a.id == "kde-nested.desktop").unwrap();
        assert_eq!(nested.entry.exec, "nested");
    }

    #[test]
    fn hidden_shadows_lower_precedence_but_nodisplay_and_filters_do_not_leak() {
        let tree = TempTree::new("filters");
        let user = tree.0.join("user");
        let sys = tree.0.join("sys");
        tree.file(
            "user/applications/removed.desktop",
            &desktop("Removed", "removed", "Hidden=true"),
        );
        tree.file(
            "sys/applications/removed.desktop",
            &desktop("Should Not Appear", "removed", ""),
        );
        tree.file(
            "user/applications/nodisplay.desktop",
            &desktop("No Display", "nd", "NoDisplay=true"),
        );
        tree.file(
            "user/applications/gnome-only.desktop",
            &desktop("GNOME Only", "g", "OnlyShowIn=GNOME;"),
        );
        tree.file(
            "user/applications/kde-only.desktop",
            &desktop("KDE Only", "k", "OnlyShowIn=KDE;"),
        );
        tree.file(
            "user/applications/not-gnome.desktop",
            &desktop("Not GNOME", "n", "NotShowIn=GNOME;"),
        );
        tree.file(
            "user/applications/missing-tryexec.desktop",
            &desktop("Missing TryExec", "m", "TryExec=roxi-no-such-binary"),
        );

        let apps = discover(&config(&user, &[&sys]));
        let names: Vec<&str> = apps.iter().map(|app| app.entry.name.as_str()).collect();
        assert_eq!(names, ["GNOME Only"]);
    }

    #[test]
    fn try_exec_accepts_existing_absolute_executable() {
        let tree = TempTree::new("tryexec");
        let user = tree.0.join("user");
        let bin = tree.file("bin/demo", "#!/bin/sh\n");
        fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).unwrap();
        tree.file(
            "user/applications/demo.desktop",
            &desktop("Demo", "demo", &format!("TryExec={}", bin.display())),
        );
        let apps = discover(&config(&user, &[]));
        assert_eq!(apps.len(), 1);
        assert_eq!(apps[0].entry.name, "Demo");
    }

    #[test]
    fn only_show_in_without_a_current_desktop_hides_entry() {
        let entry = parse_desktop(&desktop("App", "app", "OnlyShowIn=GNOME;"), &[]).unwrap();
        assert!(!show_in_current_desktop(&entry, &[]));
        assert!(show_in_current_desktop(&entry, &["GNOME".to_owned()]));
        let entry = parse_desktop(&desktop("App", "app", "NotShowIn=GNOME;"), &[]).unwrap();
        assert!(show_in_current_desktop(&entry, &[]));
    }

    #[test]
    fn find_in_path_honours_order_and_executable_bit() {
        let tree = TempTree::new("path");
        let first = tree.0.join("first");
        let second = tree.0.join("second");
        fs::create_dir_all(&first).unwrap();
        fs::create_dir_all(&second).unwrap();
        let non_exec = first.join("tool");
        fs::write(&non_exec, "x").unwrap();
        fs::set_permissions(&non_exec, fs::Permissions::from_mode(0o644)).unwrap();
        let real = second.join("tool");
        fs::write(&real, "x").unwrap();
        fs::set_permissions(&real, fs::Permissions::from_mode(0o755)).unwrap();
        let path_env = env::join_paths([&first, &second]).unwrap();
        assert_eq!(find_in_path("tool", &path_env), Some(real));
        assert_eq!(find_in_path("missing", &path_env), None);
    }

    #[test]
    fn score_ranks_name_over_generic_over_keyword() {
        let make = |name: &str, generic: &str, keywords: &str| App {
            id: format!("{name}.desktop"),
            path: PathBuf::from("/tmp/x.desktop"),
            entry: DesktopEntry {
                name: name.to_owned(),
                generic_name: Some(generic.to_owned()),
                keywords: keywords.split(';').map(str::to_owned).collect(),
                exec: "x".to_owned(),
                icon: None,
                terminal: false,
                try_exec: None,
                working_dir: None,
                hidden: false,
                no_display: false,
                only_show_in: Vec::new(),
                not_show_in: Vec::new(),
            },
        };
        let mode = DrunMode::from_apps(vec![
            make("Zed", "Terminal Emulator", "browser;"),
            make("Alpha", "Something", "browser;"),
            make("Browser", "Web", ""),
        ]);
        let mut matcher = FuzzyMatcher::new();
        matcher.set_query("browser");
        let scores: Vec<i64> = (0..3)
            .map(|index| mode.score(&mut matcher, index).unwrap())
            .collect();
        assert!(scores[2] > scores[0], "name match beats keyword match");
        assert_eq!(scores[0], scores[1], "same field tier keeps fuzzy score");
        assert!(scores[0] > 0);
    }

    #[test]
    fn terminal_command_uses_placeholders_and_default_styles() {
        let app = ["/bin/app".to_owned(), "--x".to_owned(), "a b".to_owned()];

        // Explicit placeholders: {cmd} and {args} expand to real argv entries,
        // so an argument containing a space stays a single argument.
        let tokens = lex_command_line("myterm --flag {cmd} {args}", false).unwrap();
        assert_eq!(
            compose_terminal(tokens, &app),
            ["myterm", "--flag", "/bin/app", "--x", "a b"]
        );

        let tokens = vec!["myterm".to_owned(), "--cmd={cmd}".to_owned()];
        assert_eq!(compose_terminal(tokens, &app), ["myterm", "--cmd=/bin/app"]);

        // Default styles are inferred from the program basename.
        let expected: [(&str, &[&str]); 4] = [
            ("/usr/bin/foot", &["-e"]),
            ("/usr/bin/gnome-terminal", &["--"]),
            ("/usr/bin/wezterm", &["start", "--"]),
            ("/usr/bin/xdg-terminal-exec", &[]),
        ];
        for (program, prefix) in expected {
            let out = compose_terminal(vec![program.to_owned()], &app);
            let mut expected_argv: Vec<String> = vec![program.to_owned()];
            expected_argv.extend(prefix.iter().map(|s| (*s).to_owned()));
            expected_argv.extend(app.iter().cloned());
            assert_eq!(out, expected_argv, "program {program}");
        }
    }

    #[test]
    fn test_locale_helper_is_exposed() {
        assert_eq!(test_locale_keys(&["es_ES.UTF-8"]), ["es_ES", "es"]);
    }
}
