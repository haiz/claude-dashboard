//! Each profile's own copies of Claude Code logins (port of macOS `ProfileCredentialVault` and
//! `ProfileChainIndex`): one account holds an independent refresh-token chain per profile.
//!
//! Files, sealed with DPAPI, under `%LOCALAPPDATA%\claude-dashboard\cc-vault`:
//! - Default: `<account id>.bin` (where they were before profiles);
//! - any other profile: `<profile id>\<account id>.bin`.
//!
//! The key recorded for each file is the macOS one: `<account id>` or `<profile id>:<account id>`.

use std::path::PathBuf;
use std::sync::Mutex;

use super::DEFAULT_PROFILE_ID;
use crate::cc_switch::files::{FileVault, Vault};
use crate::cc_switch::model::VaultEntry;

/// The key recorded for a (profile, account) copy.
pub fn vault_key(profile_id: &str, account_id: &str) -> String {
    if profile_id == DEFAULT_PROFILE_ID {
        account_id.to_string()
    } else {
        format!("{profile_id}:{account_id}")
    }
}

/// `(profile id, account id)` of a recorded key; `None` when it is not one. Ids become file
/// names, so anything but letters, digits, `-` and `_` is refused.
pub fn parse_vault_key(key: &str) -> Option<(&str, &str)> {
    let (profile, account) = key.split_once(':').unwrap_or((DEFAULT_PROFILE_ID, key));
    let is_id = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    (is_id(profile) && is_id(account)).then_some((profile, account))
}

/// Every profile's vault files.
#[derive(Clone)]
pub struct ProfileVaults {
    root: PathBuf,
    seal: fn(&[u8]) -> Option<Vec<u8>>,
    open: fn(&[u8]) -> Option<Vec<u8>>,
}

impl ProfileVaults {
    pub fn new(root: PathBuf, seal: fn(&[u8]) -> Option<Vec<u8>>, open: fn(&[u8]) -> Option<Vec<u8>>) -> Self {
        ProfileVaults { root, seal, open }
    }

    /// `%LOCALAPPDATA%\claude-dashboard\cc-vault`, sealed with DPAPI.
    #[cfg(windows)]
    pub fn live() -> Self {
        let root = crate::store::usage_log_path().with_file_name("cc-vault");
        ProfileVaults::new(root, crate::userprotect::protect, crate::userprotect::unprotect)
    }

    /// The profile's vault, keyed by account id.
    pub fn vault(&self, profile_id: &str) -> FileVault {
        FileVault { dir: self.dir(profile_id), seal: self.seal, open: self.open }
    }

    fn dir(&self, profile_id: &str) -> PathBuf {
        if profile_id == DEFAULT_PROFILE_ID {
            self.root.clone()
        } else {
            self.root.join(profile_id)
        }
    }

    /// Deletes the copy a recorded key names; a missing file is not an error. The profile's
    /// folder goes with its last copy.
    pub fn delete(&self, key: &str) -> Result<(), String> {
        let (profile_id, account_id) = parse_vault_key(key).ok_or("not a vault key")?;
        let dir = self.dir(profile_id);
        match std::fs::remove_file(dir.join(format!("{account_id}.bin"))) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.to_string()),
            _ => {}
        }
        if profile_id != DEFAULT_PROFILE_ID {
            let _ = std::fs::remove_dir(&dir); // fails while it still holds a copy
        }
        Ok(())
    }
}

/// A profile's vault that reports the key of every successful save, so the app can delete the
/// copy later (`ProfileStore::record_vault_key`).
pub(crate) struct RecordingVault {
    pub inner: FileVault,
    pub profile_id: String,
    pub on_save: Box<dyn Fn(&str) + Send + Sync>,
}

impl Vault for RecordingVault {
    fn load(&self, id: &str) -> Option<VaultEntry> {
        self.inner.load(id)
    }

    fn save(&self, id: &str, e: &VaultEntry) -> Result<(), String> {
        self.inner.save(id, e)?;
        (self.on_save)(&vault_key(&self.profile_id, id));
        Ok(())
    }

    fn delete(&self, id: &str) {
        self.inner.delete(id);
    }
}

/// Finds an account's refresh-token chain in another profile's vault copy: the copied-chain
/// guard. The coordinator keeps `profile_ids` current.
pub struct ChainIndex {
    vaults: ProfileVaults,
    profile_ids: Mutex<Vec<String>>,
}

impl ChainIndex {
    pub fn new(vaults: ProfileVaults) -> Self {
        ChainIndex { vaults, profile_ids: Mutex::new(Vec::new()) }
    }

    pub fn set_profile_ids(&self, ids: Vec<String>) {
        *self.profile_ids.lock().unwrap_or_else(|e| e.into_inner()) = ids;
    }

    /// The first profile other than `excluding` whose copy of `account_id` holds
    /// `refresh_token`. A blank token matches nothing.
    pub fn owner(&self, account_id: &str, refresh_token: &str, excluding: &str) -> Option<String> {
        if refresh_token.is_empty() {
            return None;
        }
        let ids = self.profile_ids.lock().unwrap_or_else(|e| e.into_inner()).clone();
        ids.into_iter().find(|id| {
            id != excluding
                && self.vaults.vault(id).load(account_id).is_some_and(|e| e.oauth.refresh_token == refresh_token)
        })
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::cc_switch::model::OAuthCredential;
    use serde_json::json;
    use std::path::Path;

    pub(crate) fn plain(root: &Path) -> ProfileVaults {
        fn id(b: &[u8]) -> Option<Vec<u8>> {
            Some(b.to_vec())
        }
        ProfileVaults::new(root.to_path_buf(), id, id)
    }

    fn entry(token: &str) -> VaultEntry {
        VaultEntry {
            oauth: OAuthCredential::from_value(&json!({"refreshToken": token})).unwrap(),
            oauth_account: r#"{"emailAddress":"a@x.com"}"#.into(),
        }
    }

    #[test]
    fn keys_and_files() {
        assert_eq!(vault_key(DEFAULT_PROFILE_ID, "A"), "A");
        assert_eq!(vault_key("P", "A"), "P:A");
        let d = tempfile::tempdir().unwrap();
        let v = plain(d.path());
        v.vault(DEFAULT_PROFILE_ID).save("A", &entry("d")).unwrap();
        v.vault("P").save("A", &entry("p")).unwrap();
        assert!(d.path().join("A.bin").is_file(), "Default keeps the pre-profiles file");
        assert!(d.path().join("P").join("A.bin").is_file());
        assert_eq!(v.vault(DEFAULT_PROFILE_ID).load("A").unwrap().oauth.refresh_token, "d");
        assert_eq!(v.vault("P").load("A").unwrap().oauth.refresh_token, "p");
    }

    #[test]
    fn only_plain_ids_parse_as_keys() {
        assert_eq!(parse_vault_key("A-1"), Some((DEFAULT_PROFILE_ID, "A-1")));
        assert_eq!(parse_vault_key("P:A"), Some(("P", "A")));
        for bad in ["", ":", "P:", ":A", "P:A:B", r"..\x", "P:../x", "a/b", "a.b", "C:\\x"] {
            assert_eq!(parse_vault_key(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn delete_touches_one_copy_and_drops_an_emptied_folder() {
        let d = tempfile::tempdir().unwrap();
        let v = plain(d.path());
        for (p, a) in [(DEFAULT_PROFILE_ID, "A"), ("P", "A"), ("P", "B")] {
            v.vault(p).save(a, &entry("t")).unwrap();
        }
        v.delete("P:A").unwrap();
        v.delete("P:A").unwrap();
        assert!(v.vault(DEFAULT_PROFILE_ID).load("A").is_some() && v.vault("P").load("B").is_some());
        v.delete("P:B").unwrap();
        assert!(!d.path().join("P").exists());
        assert!(v.delete(r"..\A").is_err());
        // A file that cannot be deleted is an error, so its key stays recorded.
        std::fs::create_dir(d.path().join("C.bin")).unwrap();
        assert!(v.delete("C").is_err());
    }

    #[test]
    fn a_save_reports_its_key() {
        let d = tempfile::tempdir().unwrap();
        let seen = std::sync::Arc::new(Mutex::new(Vec::new()));
        let sink = seen.clone();
        let v = RecordingVault {
            inner: plain(d.path()).vault("P"),
            profile_id: "P".into(),
            on_save: Box::new(move |k| sink.lock().unwrap().push(k.to_string())),
        };
        v.save("A", &entry("t")).unwrap();
        assert_eq!(*seen.lock().unwrap(), ["P:A"]);
        assert_eq!(v.load("A"), Some(entry("t")));
        v.delete("A");
        assert_eq!(v.load("A"), None);
    }

    #[test]
    fn chain_owner_is_another_profiles_same_token() {
        let d = tempfile::tempdir().unwrap();
        let v = plain(d.path());
        v.vault("P").save("A", &entry("chain")).unwrap();
        v.vault("P").save("B", &entry("")).unwrap();
        let index = ChainIndex::new(v);
        assert_eq!(index.owner("A", "chain", "Q"), None, "unknown profiles are not searched");
        index.set_profile_ids(vec![DEFAULT_PROFILE_ID.into(), "P".into()]);
        assert_eq!(index.owner("A", "chain", DEFAULT_PROFILE_ID).as_deref(), Some("P"));
        assert_eq!(index.owner("A", "chain", "P"), None, "its own copy is not a copied chain");
        assert_eq!(index.owner("A", "other", DEFAULT_PROFILE_ID), None);
        assert_eq!(index.owner("B", "", DEFAULT_PROFILE_ID), None, "a blank token matches nothing");
    }

    #[cfg(windows)]
    #[test]
    fn dpapi_seals_a_profile_copy() {
        let d = tempfile::tempdir().unwrap();
        let v = ProfileVaults::new(d.path().into(), crate::userprotect::protect, crate::userprotect::unprotect);
        v.vault("P").save("A", &entry("rt-secret-xyz")).unwrap();
        let raw = std::fs::read(d.path().join("P").join("A.bin")).unwrap();
        assert!(!String::from_utf8_lossy(&raw).contains("rt-secret-xyz"));
        assert_eq!(v.vault("P").load("A"), Some(entry("rt-secret-xyz")));
    }
}
