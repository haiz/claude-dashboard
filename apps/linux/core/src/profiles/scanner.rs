//! Finds Claude Code config folders the user made by hand (`~/.claude-*`) that the app can offer
//! as profiles (port of macOS `ExistingFolderScanner`).
//!
//! ```text
//! candidates(&env, &store.config_dirs(), &store.declined_folders())   // [r"C:\Users\me\.claude-backend"]
//! profile_name(r"C:\Users\me\.claude-backend")                       // "backend"
//! ```

use std::path::Path;

use crate::config_dir::{same_path, ClaudeEnv};

const FOLDER_PREFIX: &str = ".claude-";

/// A folder Settings > Profiles lists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderCandidate {
    pub path: String,
    /// "Not now" was pressed for it: shown dimmed, last.
    pub declined: bool,
}

/// Direct children of home named `.claude-*` that are directories holding a `.claude.json`, minus
/// `known`, `declined` and Default's own folder. Sorted. Empty when home cannot be listed.
pub fn candidates(env: &ClaudeEnv, known: &[String], declined: &[String]) -> Vec<String> {
    let Some(home) = crate::config_dir::canonical("~", &env.home) else { return Vec::new() };
    let Ok(entries) = std::fs::read_dir(&home) else { return Vec::new() };
    let mut found: Vec<String> = entries
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with(FOLDER_PREFIX))
        .filter(|e| e.path().is_dir() && e.path().join(".claude.json").exists())
        .filter_map(|e| e.path().to_str().map(String::from))
        .filter(|p| !known.iter().chain(declined).any(|k| same_path(k, p)) && !env.is_reserved(p))
        .collect();
    found.sort();
    found
}

/// Settings > Profiles' "Find existing folders": declining stops only the automatic offer.
pub fn settings_candidates(env: &ClaudeEnv, known: &[String], declined: &[String]) -> Vec<FolderCandidate> {
    let mut all: Vec<FolderCandidate> = candidates(env, known, &[])
        .into_iter()
        .map(|path| FolderCandidate { declined: declined.iter().any(|d| same_path(d, &path)), path })
        .collect();
    all.sort_by_key(|c| c.declined); // stable: path order inside each group
    all
}

/// The folder name without the leading `.claude-`; the whole folder name when nothing is left.
pub fn profile_name(path: &str) -> String {
    let folder = Path::new(path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.to_string());
    match folder.strip_prefix(FOLDER_PREFIX) {
        Some(name) if !name.is_empty() => name.to_string(),
        _ => folder,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    struct Home(tempfile::TempDir);

    impl Home {
        fn new(folders: &[&str]) -> Self {
            let h = Home(tempfile::tempdir().unwrap());
            for f in folders {
                std::fs::create_dir_all(h.dir(f)).unwrap();
                std::fs::write(h.dir(f).join(".claude.json"), "{}").unwrap();
            }
            h
        }
        fn dir(&self, name: &str) -> PathBuf {
            self.0.path().join(name)
        }
        fn path(&self, name: &str) -> String {
            self.dir(name).to_str().unwrap().into()
        }
        fn env(&self) -> ClaudeEnv {
            ClaudeEnv::new(self.0.path().to_str().unwrap())
        }
    }

    #[test]
    fn finds_folders_with_a_claude_json_sorted() {
        let h = Home::new(&[".claude-b", ".claude-a", ".claude", ".claudex", "claude-c"]);
        std::fs::create_dir(h.dir(".claude-empty")).unwrap();
        std::fs::write(h.dir(".claude-file"), "x").unwrap();
        assert_eq!(candidates(&h.env(), &[], &[]), [h.path(".claude-a"), h.path(".claude-b")]);
    }

    #[test]
    fn leaves_out_known_declined_and_the_default_folder() {
        let h = Home::new(&[".claude-a", ".claude-b", ".claude-c", ".claude-d"]);
        let env = ClaudeEnv { default_dir: Some(h.path(".claude-d")), ..h.env() };
        assert_eq!(candidates(&env, &[h.path(".claude-a")], &[h.path(".claude-b")]), [h.path(".claude-c")]);
        #[cfg(windows)]
        assert!(!candidates(&env, &[h.path(".claude-a").to_uppercase()], &[]).contains(&h.path(".claude-a")));
    }

    #[test]
    fn settings_list_keeps_declined_folders_last() {
        let h = Home::new(&[".claude-a", ".claude-b", ".claude-c"]);
        let list = settings_candidates(&h.env(), &[h.path(".claude-c")], &[h.path(".claude-a")]);
        assert_eq!(
            list,
            [
                FolderCandidate { path: h.path(".claude-b"), declined: false },
                FolderCandidate { path: h.path(".claude-a"), declined: true },
            ]
        );
    }

    #[test]
    fn missing_home_gives_nothing() {
        let h = Home::new(&[]);
        assert!(candidates(&ClaudeEnv::new(&h.path("gone")), &[], &[]).is_empty());
        assert!(candidates(&ClaudeEnv::new(""), &[], &[]).is_empty());
    }

    #[test]
    fn profile_names() {
        let h = Home::new(&[]);
        assert_eq!(profile_name(&h.path(".claude-backend")), "backend");
        assert_eq!(profile_name(&h.path(".claude-")), ".claude-");
        assert_eq!(profile_name(&h.path("work")), "work");
    }
}
