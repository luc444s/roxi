//! `run`: index executables in `$PATH` and execute them with argument parsing
//! that never invokes a shell.

use std::borrow::Cow;
use std::collections::HashSet;
use std::env;
use std::ffi::OsStr;
use std::fs;
use std::path::PathBuf;

use crate::desktop::lex_command_line_lossy;
use crate::error::{Error, Result};
use crate::modes::drun::is_executable_file;
use crate::modes::{Item, Mode};
use crate::process;
use crate::search::fuzzy::FuzzyMatcher;

/// An executable discovered in one of the `$PATH` directories.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandEntry {
    /// File name as typed on the command line.
    pub name: String,
    /// First matching executable in `$PATH` precedence order.
    pub path: PathBuf,
}

/// Index executable regular files from a `PATH`-formatted value.
///
/// Directories are visited left to right. The first executable with a given
/// name wins; later duplicates are ignored. Non-executable files, directories
/// and non-UTF-8 names are skipped. The final list is sorted by name so that
/// the empty-query view is deterministic.
pub fn index_from_path(path_env: &OsStr) -> Vec<CommandEntry> {
    let mut seen: HashSet<String> = HashSet::new();
    let mut entries = Vec::new();

    for dir in env::split_paths(path_env) {
        let dir = if dir.as_os_str().is_empty() {
            PathBuf::from(".")
        } else {
            dir
        };
        let Ok(read_dir) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in read_dir.flatten() {
            let name_os = entry.file_name();
            let Some(name) = name_os.to_str() else {
                continue;
            };
            if name.is_empty() {
                continue;
            }
            let path = entry.path();
            if !is_executable_file(&path) {
                continue;
            }
            if seen.insert(name.to_owned()) {
                entries.push(CommandEntry {
                    name: name.to_owned(),
                    path,
                });
            }
        }
    }

    entries.sort_by(|a, b| a.name.cmp(&b.name));
    entries
}

/// Index executables from the current `$PATH`.
pub fn index_from_env() -> Vec<CommandEntry> {
    index_from_path(&env::var_os("PATH").unwrap_or_default())
}

/// Extract the first shell-like word of `input` for fuzzy matching against
/// executable names. Arguments following that word are ignored while
/// filtering but are passed to the program on launch.
pub fn program_query(input: &str) -> String {
    lex_command_line_lossy(input)
        .into_iter()
        .next()
        .unwrap_or_default()
}

/// The `run` launcher mode.
#[derive(Debug)]
pub struct RunMode {
    entries: Vec<CommandEntry>,
    items: Vec<Item>,
}

impl RunMode {
    pub fn from_env() -> Self {
        Self::from_entries(index_from_env())
    }

    pub fn from_entries(entries: Vec<CommandEntry>) -> Self {
        let items = entries
            .iter()
            .map(|entry| Item::new(entry.name.clone()))
            .collect();
        Self { entries, items }
    }

    pub fn entries(&self) -> &[CommandEntry] {
        &self.entries
    }
}

impl Mode for RunMode {
    fn name(&self) -> &'static str {
        "run"
    }

    fn action_label(&self) -> &'static str {
        "Run"
    }

    fn items(&self) -> &[Item] {
        &self.items
    }

    fn query<'a>(&self, input: &'a str) -> Cow<'a, str> {
        Cow::Owned(program_query(input))
    }

    fn score(&self, matcher: &mut FuzzyMatcher, index: usize) -> Option<i64> {
        let entry = self.entries.get(index)?;
        if matcher.is_empty() {
            return Some(0);
        }
        matcher.score(&entry.name)
    }

    fn accept(&self, input: &str, selected: usize) -> Result<()> {
        let entry = self
            .entries
            .get(selected)
            .ok_or_else(|| Error::msg("no command selected"))?;
        let mut tokens = lex_command_line_lossy(input);
        if tokens.is_empty() {
            return Err(Error::msg("cannot run an empty command"));
        }
        // First token is the typed program name; everything else is passed
        // verbatim as arguments. The selected PATH entry supplies the binary.
        let args = tokens.split_off(1);
        process::exec_replace(&entry.path, &args)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use std::sync::atomic::{AtomicU64, Ordering};

    struct TempTree(PathBuf);

    impl TempTree {
        fn new(label: &str) -> Self {
            static COUNTER: AtomicU64 = AtomicU64::new(0);
            let id = COUNTER.fetch_add(1, Ordering::Relaxed);
            let dir =
                env::temp_dir().join(format!("roxi-run-test-{}-{id}-{label}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn executable(&self, relative: &str, mode: u32) -> PathBuf {
            let path = self.0.join(relative);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, "#!/bin/sh\nexit 0\n").unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(mode)).unwrap();
            path
        }
    }

    impl Drop for TempTree {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn indexes_executables_and_respects_path_precedence() {
        let tree = TempTree::new("index");
        let first = tree.0.join("first");
        let second = tree.0.join("second");
        let first_tool = tree.executable("first/tool", 0o755);
        let second_tool = tree.executable("second/tool", 0o755);
        tree.executable("second/only-second", 0o755);
        tree.executable("first/not-exec", 0o644);
        fs::create_dir_all(first.join("a-directory")).unwrap();
        // An executable in the second directory with the same name as a
        // non-executable in the first directory must still be indexed.
        tree.executable("second/upgrade", 0o755);
        tree.executable("first/upgrade", 0o644);

        let path_env = env::join_paths([&first, &second]).unwrap();
        let entries = index_from_path(&path_env);
        let names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["only-second", "tool", "upgrade"]);
        assert_eq!(
            entries.iter().find(|e| e.name == "tool").unwrap().path,
            first_tool
        );
        assert_ne!(second_tool, first_tool);
    }

    #[test]
    fn empty_path_component_means_current_directory() {
        // Indexing "." would depend on the test runner's cwd, so instead test
        // the split semantics documented by std::env::split_paths.
        let parts: Vec<PathBuf> = env::split_paths(OsStr::new(":/bin:")).collect();
        assert_eq!(
            parts,
            [PathBuf::new(), PathBuf::from("/bin"), PathBuf::new()]
        );
    }

    #[test]
    fn extracts_program_query_and_keeps_arguments_out_of_the_filter() {
        assert_eq!(
            program_query("firefox --new-window \"Profile Two\""),
            "firefox"
        );
        assert_eq!(program_query("  foot  -e top"), "foot");
        assert_eq!(program_query("\"my tool\" --flag"), "my tool");
        assert_eq!(program_query(""), "");
        assert_eq!(program_query("   "), "");
    }

    #[test]
    fn scores_names_only() {
        let mode = RunMode::from_entries(vec![
            CommandEntry {
                name: "git".to_owned(),
                path: PathBuf::from("/usr/bin/git"),
            },
            CommandEntry {
                name: "gimp".to_owned(),
                path: PathBuf::from("/usr/bin/gimp"),
            },
        ]);
        let mut matcher = FuzzyMatcher::new();
        matcher.set_query("gi");
        assert!(mode.score(&mut matcher, 0).is_some());
        matcher.set_query("zz");
        assert!(mode.score(&mut matcher, 0).is_none());
        matcher.set_query("");
        assert_eq!(mode.score(&mut matcher, 1), Some(0));
    }

    #[test]
    fn arguments_are_tokenised_without_shell_expansion() {
        let input = "demo alpha \"beta gamma\" '$HOME' $(id) *.rs";
        let tokens = lex_command_line_lossy(input);
        assert_eq!(
            &tokens[1..],
            ["alpha", "beta gamma", "$HOME", "$(id)", "*.rs"]
        );
    }
}
