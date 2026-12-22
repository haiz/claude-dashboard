//! Pure rules for a Claude Code config directory (`CLAUDE_CONFIG_DIR`): canonical path, file
//! locations, folder-name slug and launch line (port of macOS `ConfigDirectory`). Rules and
//! fixture: `contract/profiles.md`, `contract/cases/profile-keychain-service.json`.
//!
//! A `None` config dir always means the Default profile.
//!
//! ```text
//! canonical("~/.claude-work/", r"C:\Users\me")        // Some(r"C:\Users\me\.claude-work")
//! launch_line(Some(r"C:\Users\me\.claude-work"))     // $env:CLAUDE_CONFIG_DIR = 'C:\Users\me\.claude-work'; claude
//! ```

use std::path::PathBuf;

use sha2::{Digest, Sha256};

/// Claude Code's Keychain service when `CLAUDE_CONFIG_DIR` is unset (macOS only).
pub const DEFAULT_SERVICE: &str = "Claude Code-credentials";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathStyle {
    Posix,
    Windows,
}

impl PathStyle {
    /// The style of the machine this build runs on.
    pub const NATIVE: PathStyle = if cfg!(windows) { PathStyle::Windows } else { PathStyle::Posix };

    fn is_separator(self, c: char) -> bool {
        c == '/' || (self == PathStyle::Windows && c == '\\')
    }
}

/// `canonical_in` for this machine.
pub fn canonical(raw: &str, home: &str) -> Option<String> {
    canonical_in(PathStyle::NATIVE, raw, home)
}

/// Trims whitespace, expands a leading `~`, removes trailing separators. Symlinks and `..` are
/// left alone. `None` for an empty string or a relative path that is not under `~`.
///
/// Windows also turns `/` into `\` and collapses repeated separators (they name one folder and
/// nothing hashes the string there), keeps the `\` of a drive root, and rejects the
/// drive-relative `C:x` and root-relative `\x`.
pub fn canonical_in(style: PathStyle, raw: &str, home: &str) -> Option<String> {
    let raw = raw.trim();
    let home = home.trim_end_matches(|c| style.is_separator(c));
    let path = match raw.strip_prefix('~') {
        Some("") => home.to_string(),
        Some(rest) if rest.starts_with(|c| style.is_separator(c)) => format!("{home}{rest}"),
        _ => raw.to_string(),
    };
    match style {
        PathStyle::Posix => {
            if !path.starts_with('/') {
                return None;
            }
            let stripped = path.trim_end_matches('/');
            Some(if stripped.is_empty() { "/".into() } else { stripped.into() })
        }
        PathStyle::Windows => canonical_windows(&path),
    }
}

fn canonical_windows(path: &str) -> Option<String> {
    let path = path.replace('/', "\\");
    let (root, rest) = if let Some(share) = path.strip_prefix("\\\\") {
        ("\\\\".to_string(), share)
    } else {
        let bytes = path.as_bytes();
        let is_drive = bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && &bytes[1..3] == b":\\";
        if !is_drive {
            return None;
        }
        (path[..3].to_string(), &path[3..])
    };
    let parts: Vec<&str> = rest.split('\\').filter(|p| !p.is_empty()).collect();
    if root == "\\\\" && parts.len() < 2 {
        return None; // a server without a share is not a folder
    }
    Some(root + &parts.join("\\"))
}

/// Whether two canonical paths name one profile folder: exact on macOS and Linux (Claude Code
/// hashes the literal string), case-insensitive on Windows.
pub fn same_path(a: &str, b: &str) -> bool {
    same_path_in(PathStyle::NATIVE, a, b)
}

pub fn same_path_in(style: PathStyle, a: &str, b: &str) -> bool {
    a == b || (style == PathStyle::Windows && a.to_lowercase() == b.to_lowercase())
}

/// The macOS Keychain service Claude Code uses for a config dir: the bare default for `None`,
/// else `-` and the first 8 lowercase hex of SHA-256 over the literal string. Windows has no
/// Keychain entry (see `ClaudeEnv::credentials_path`); kept for contract parity.
pub fn keychain_service(config_dir: Option<&str>) -> String {
    let Some(dir) = config_dir else { return DEFAULT_SERVICE.into() };
    let hex: String = Sha256::digest(dir.as_bytes()).iter().take(4).map(|b| format!("{b:02x}")).collect();
    format!("{DEFAULT_SERVICE}-{hex}")
}

/// Lowercases; whitespace and `/` become `-`; every other character outside `[a-z0-9-]` is
/// dropped; repeated `-` collapse; leading and trailing `-` are trimmed. `"Café/Ops!"` -> `"caf-ops"`.
pub fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.to_lowercase().chars() {
        if c.is_whitespace() || c == '/' || c == '-' {
            if !out.ends_with('-') {
                out.push('-');
            }
        } else if c.is_ascii_alphanumeric() {
            out.push(c);
        }
    }
    out.trim_matches('-').to_string()
}

/// `<home>\.claude-<slug(name)>`.
pub fn suggested_path(name: &str, home: &str) -> String {
    suggested_path_in(PathStyle::NATIVE, name, home)
}

pub fn suggested_path_in(style: PathStyle, name: &str, home: &str) -> String {
    let separator = if style == PathStyle::Windows { '\\' } else { '/' };
    format!("{}{separator}.claude-{}", home.trim_end_matches(|c| style.is_separator(c)), slug(name))
}

/// The line that starts Claude Code in this folder, for this machine's shell.
pub fn launch_line(config_dir: Option<&str>) -> String {
    launch_line_in(PathStyle::NATIVE, config_dir)
}

/// `claude` for Default. Windows (PowerShell): `$env:CLAUDE_CONFIG_DIR = '<path>'; claude`, always
/// quoted. Posix: `CLAUDE_CONFIG_DIR=<path> claude`, quoted only when needed.
pub fn launch_line_in(style: PathStyle, config_dir: Option<&str>) -> String {
    let Some(dir) = config_dir else { return "claude".into() };
    match style {
        PathStyle::Windows => format!("$env:CLAUDE_CONFIG_DIR = {}; claude", powershell_quoted(dir)),
        PathStyle::Posix => format!("CLAUDE_CONFIG_DIR={} claude", shell_quoted(dir)),
    }
}

/// PowerShell reads the curly quotes as single quotes too, so each is doubled like `'`.
fn powershell_quoted(s: &str) -> String {
    let mut out = String::from("'");
    for c in s.chars() {
        out.push(c);
        if matches!(c, '\'' | '\u{2018}' | '\u{2019}' | '\u{201A}' | '\u{201B}') {
            out.push(c);
        }
    }
    out.push('\'');
    out
}

fn shell_quoted(s: &str) -> String {
    let is_safe = |c: char| c.is_ascii_alphanumeric() || "_/.,:@%+=-".contains(c);
    if !s.is_empty() && s.chars().all(is_safe) {
        return s.to_string();
    }
    format!("'{}'", s.replace('\'', r"'\''"))
}

/// Where this user's Claude Code folders are: the home directory, and `CLAUDE_CONFIG_DIR` when it
/// is set for the whole user (Default then lives there, as Claude Code itself resolves it).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClaudeEnv {
    pub home: String,
    pub default_dir: Option<String>,
}

impl ClaudeEnv {
    pub fn new(home: &str) -> Self {
        ClaudeEnv { home: home.to_string(), default_dir: None }
    }

    /// `%USERPROFILE%` (`HOME` elsewhere) and `CLAUDE_CONFIG_DIR`.
    pub fn from_env() -> Self {
        let home = std::env::var(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).unwrap_or_default();
        let default_dir = std::env::var("CLAUDE_CONFIG_DIR").ok().filter(|d| !d.is_empty());
        ClaudeEnv { home, default_dir }
    }

    fn paths(&self, config_dir: Option<&str>) -> (PathBuf, PathBuf) {
        crate::cc_switch::files::paths_from(config_dir.or(self.default_dir.as_deref()), Some(&self.home))
    }

    /// Claude Code's login: `<config dir>\.credentials.json`, `<home>\.claude\.credentials.json` for Default.
    pub fn credentials_path(&self, config_dir: Option<&str>) -> PathBuf {
        self.paths(config_dir).0
    }

    /// Claude Code's identity: `<config dir>\.claude.json`, `<home>\.claude.json` for Default.
    pub fn claude_json_path(&self, config_dir: Option<&str>) -> PathBuf {
        self.paths(config_dir).1
    }

    /// Claude Code's transcripts: `<config dir>\projects`, `<home>\.claude\projects` for Default.
    pub fn projects_dir(&self, config_dir: Option<&str>) -> PathBuf {
        self.credentials_path(config_dir).with_file_name("projects")
    }

    /// Default's own folder, which no other profile may use: `<home>\.claude`, and
    /// `CLAUDE_CONFIG_DIR` when set. `path` is canonical.
    pub fn is_reserved(&self, path: &str) -> bool {
        ["~/.claude", self.default_dir.as_deref().unwrap_or("~/.claude")]
            .iter()
            .filter_map(|p| canonical(p, &self.home))
            .any(|p| same_path(&p, path))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn win(raw: &str) -> Option<String> {
        canonical_in(PathStyle::Windows, raw, r"C:\Users\me\")
    }

    #[test]
    fn windows_canonical_paths() {
        for (raw, expected) in [
            (r"  C:\Users\me\.claude-work\\ ", r"C:\Users\me\.claude-work"),
            ("C:/Users/me/.claude-work/", r"C:\Users\me\.claude-work"),
            (r"C:\a\\b", r"C:\a\b"),
            ("~", r"C:\Users\me"),
            ("~/.claude-x", r"C:\Users\me\.claude-x"),
            (r"~\.claude-x\", r"C:\Users\me\.claude-x"),
            (r"D:\", r"D:\"),
            (r"\\server\share\cc\", r"\\server\share\cc"),
            (r"C:\a\..\b", r"C:\a\..\b"),
        ] {
            assert_eq!(win(raw).as_deref(), Some(expected), "{raw:?}");
        }
        for raw in ["", "   ", "relative", r"rel\dir", r"C:rel", "C:", r"\rooted", "/rooted", "~other", r"\\server", r"\\", "é:\\x"] {
            assert_eq!(win(raw), None, "{raw:?}");
        }
        assert_eq!(canonical_in(PathStyle::Windows, "~/x", ""), None, "no home");
    }

    #[test]
    fn canonical_is_a_fixed_point() {
        for raw in [r"D:\", r"\\s\h\", "c:/x//y/"] {
            let once = win(raw).unwrap();
            assert_eq!(win(&once), Some(once.clone()));
        }
    }

    #[test]
    fn posix_keeps_the_root_and_the_spelling() {
        let posix = |raw| canonical_in(PathStyle::Posix, raw, "/Users/me/");
        assert_eq!(posix("///").as_deref(), Some("/"));
        assert_eq!(posix("/a//b/../c/").as_deref(), Some("/a//b/../c"));
        assert_eq!(posix("~").as_deref(), Some("/Users/me"));
        assert_eq!(posix(r"C:\x"), None);
    }

    #[test]
    fn path_comparison_ignores_case_on_windows_only() {
        assert!(same_path_in(PathStyle::Windows, r"C:\Users\Me\.claude-A", r"c:\users\me\.claude-a"));
        assert!(!same_path_in(PathStyle::Posix, "/a/B", "/a/b"));
    }

    #[test]
    fn powershell_launch_line() {
        let line = |p| launch_line_in(PathStyle::Windows, p);
        assert_eq!(line(None), "claude");
        assert_eq!(line(Some(r"C:\Users\me\.claude-work")), r"$env:CLAUDE_CONFIG_DIR = 'C:\Users\me\.claude-work'; claude");
        assert_eq!(line(Some(r"C:\My $x; `Work")), r"$env:CLAUDE_CONFIG_DIR = 'C:\My $x; `Work'; claude");
        assert_eq!(line(Some(r"C:\O'Brien")), r"$env:CLAUDE_CONFIG_DIR = 'C:\O''Brien'; claude");
        assert_eq!(line(Some("C:\\O\u{2019}Brien")), "$env:CLAUDE_CONFIG_DIR = 'C:\\O\u{2019}\u{2019}Brien'; claude");
    }

    #[test]
    fn posix_launch_line() {
        let line = |p| launch_line_in(PathStyle::Posix, p);
        assert_eq!(line(None), "claude");
        assert_eq!(line(Some("/Users/me/.claude-work")), "CLAUDE_CONFIG_DIR=/Users/me/.claude-work claude");
        assert_eq!(line(Some("/Users/me/My Work")), "CLAUDE_CONFIG_DIR='/Users/me/My Work' claude");
        assert_eq!(line(Some("/Users/me/it's")), r"CLAUDE_CONFIG_DIR='/Users/me/it'\''s' claude");
    }

    #[test]
    fn suggested_folder() {
        assert_eq!(suggested_path_in(PathStyle::Windows, "My Work 2", r"C:\Users\me\"), r"C:\Users\me\.claude-my-work-2");
        assert_eq!(suggested_path_in(PathStyle::Posix, "Pipeline", "/Users/me"), "/Users/me/.claude-pipeline");
    }

    #[test]
    fn default_and_profile_file_locations() {
        let env = ClaudeEnv::new("h");
        let home = Path::new("h");
        assert_eq!(env.credentials_path(None), home.join(".claude").join(".credentials.json"));
        assert_eq!(env.claude_json_path(None), home.join(".claude.json"));
        assert_eq!(env.projects_dir(None), home.join(".claude").join("projects"));
        let dir = Path::new("p");
        assert_eq!(env.credentials_path(Some("p")), dir.join(".credentials.json"));
        assert_eq!(env.claude_json_path(Some("p")), dir.join(".claude.json"));
        assert_eq!(env.projects_dir(Some("p")), dir.join("projects"));
    }

    #[test]
    fn claude_config_dir_moves_default_only_and_is_reserved() {
        let (home, other) = if cfg!(windows) { (r"C:\h", r"D:\cc") } else { ("/h", "/cc") };
        let env = ClaudeEnv { home: home.into(), default_dir: Some(other.into()) };
        assert_eq!(env.claude_json_path(None), Path::new(other).join(".claude.json"));
        assert_eq!(env.projects_dir(None), Path::new(other).join("projects"));
        assert_eq!(env.claude_json_path(Some("p")), Path::new("p").join(".claude.json"));
        assert!(env.is_reserved(other));
        assert!(env.is_reserved(&canonical("~/.claude", home).unwrap()));
        assert!(!env.is_reserved(&canonical("~/.claude-x", home).unwrap()));
    }
}
