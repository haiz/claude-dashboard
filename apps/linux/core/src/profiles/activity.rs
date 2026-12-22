//! Whether a Claude Code config directory is in use right now (port of macOS
//! `ProfileActivityProbe`): Claude Code writes `projects\<project>\<session>.jsonl` on every turn,
//! so a recently modified one means a live session (or one that just ended).

use std::path::Path;
use std::time::{Duration, UNIX_EPOCH};

/// A transcript modified within this many seconds counts as in use (30 minutes).
pub const WINDOW_S: f64 = 1800.0;

/// Modification dates only, exactly two levels deep. `projects` from `ClaudeEnv::projects_dir`.
pub fn is_in_use(projects: &Path, now: f64) -> bool {
    let cutoff = UNIX_EPOCH + Duration::from_secs_f64((now - WINDOW_S).max(0.0));
    let Ok(folders) = std::fs::read_dir(projects) else { return false };
    folders.flatten().filter_map(|p| std::fs::read_dir(p.path()).ok()).flat_map(|files| files.flatten()).any(|f| {
        f.path().extension().is_some_and(|x| x == "jsonl")
            && f.metadata().and_then(|m| m.modified()).is_ok_and(|t| t >= cutoff)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::SystemTime;

    fn now() -> f64 {
        SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs_f64()
    }

    fn write(root: &Path, rel: &str, age_s: f64) {
        let p = root.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, "{}").unwrap();
        let at = SystemTime::now() - Duration::from_secs_f64(age_s);
        std::fs::File::options().write(true).open(&p).unwrap().set_modified(at).unwrap();
    }

    #[test]
    fn a_recent_transcript_is_in_use() {
        let d = tempfile::tempdir().unwrap();
        write(d.path(), "p1/old.jsonl", 7200.0);
        assert!(!is_in_use(d.path(), now()));
        write(d.path(), "p2/new.jsonl", 1700.0);
        assert!(is_in_use(d.path(), now()));
        assert!(!is_in_use(d.path(), now() + 200.0), "31 minutes later");
    }

    #[test]
    fn other_files_and_depths_do_not_count() {
        let d = tempfile::tempdir().unwrap();
        write(d.path(), "p/notes.txt", 0.0);
        write(d.path(), "top.jsonl", 0.0);
        write(d.path(), "p/sub/deep.jsonl", 0.0);
        assert!(!is_in_use(d.path(), now()));
        assert!(!is_in_use(&d.path().join("gone"), now()));
    }
}
