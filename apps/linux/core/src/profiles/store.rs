//! The persisted profiles (port of macOS `ProfileStore`): `profiles.json` beside `accounts.json`,
//! holding the list, the selected profile, the placed accounts, the declined folders and the
//! vault keys the app has written. Rules: `contract/profiles.md`.
//!
//! On the first launch it creates Default from the stored accounts and the global Auto Switch
//! keys of `settings.json`. Those keys stay, and Default's settings are written back to them on
//! every change, so an older build keeps running with current values.
//!
//! ```text
//! let store = ProfileStore::open();
//! let p = store.add("Pipeline", "~/.claude-pipeline")?;
//! store.add_accounts(&[account_id], &p.id);
//! ```

use std::collections::{BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::Value;

use super::model::{Profile, ProfileAutoSwitchSettings, DEFAULT_PROFILE_ID};
use super::vault::parse_vault_key;
use crate::config_dir::{canonical, same_path, ClaudeEnv};
use crate::settings;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProfileStoreError {
    InvalidPath,
    DuplicatePath,
    ReservedPath,
    EmptyName,
    CannotDeleteDefault,
}

impl ProfileStoreError {
    /// Inline text under the Add Profile fields.
    pub fn message(self) -> &'static str {
        match self {
            ProfileStoreError::DuplicatePath => "A profile already uses this folder.",
            ProfileStoreError::ReservedPath => "~/.claude is the Default profile.",
            ProfileStoreError::InvalidPath => "Enter a folder path.",
            ProfileStoreError::EmptyName => "Enter a name.",
            ProfileStoreError::CannotDeleteDefault => "The Default profile cannot be deleted.",
        }
    }
}

/// The files the store reads and writes.
#[derive(Debug, Clone)]
pub struct ProfilePaths {
    pub profiles: PathBuf,
    /// Migrated from once, then mirrored to (the global Auto Switch keys).
    pub settings: PathBuf,
    /// Read once at migration; its folder is watched for quarantined copies.
    pub accounts: PathBuf,
}

impl ProfilePaths {
    /// `%APPDATA%\claude-dashboard`.
    pub fn live() -> Self {
        let accounts = crate::store::accounts_path();
        ProfilePaths { profiles: accounts.with_file_name("profiles.json"), settings: settings::settings_path(), accounts }
    }
}

#[derive(Debug, Clone, PartialEq)]
struct State {
    /// Default first, then creation order.
    profiles: Vec<Profile>,
    selected_id: String,
    /// The accounts reconcile has already seen; `None` until the first trusted reconcile.
    placed: Option<BTreeSet<String>>,
    declined: BTreeSet<String>,
    vault_keys: BTreeSet<String>,
    folders_offered: bool,
    /// `accounts.json.unreadable.*` files an earlier launch already handled.
    seen_quarantines: Option<BTreeSet<String>>,
}

pub struct ProfileStore {
    env: ClaudeEnv,
    /// `None`: in memory only (dev runs).
    paths: Option<ProfilePaths>,
    state: Mutex<State>,
    /// Held by a change until its file is written; `state` is not, so readers never wait for the
    /// disk.
    writing: Mutex<()>,
    recovered: bool,
    quarantined: AtomicBool,
}

impl ProfileStore {
    /// The user's store.
    pub fn open() -> Self {
        Self::open_at(ProfilePaths::live(), ClaudeEnv::from_env())
    }

    pub fn open_at(paths: ProfilePaths, env: ClaudeEnv) -> Self {
        let loaded = load(&paths.profiles);
        let mut state = State {
            profiles: Vec::new(),
            selected_id: DEFAULT_PROFILE_ID.into(),
            placed: None,
            declined: BTreeSet::new(),
            vault_keys: BTreeSet::new(),
            folders_offered: false,
            seen_quarantines: None,
        };
        let mut recovered = false;
        let mut writable = true;
        match &loaded {
            Loaded::Missing => {}
            Loaded::Readable(root) => read_into(&mut state, root),
            Loaded::Unreadable(root) => {
                recovered = true;
                // Keep the bytes, then start over with Default only.
                let kept = PathBuf::from(format!("{}.unreadable.{}", paths.profiles.display(), unix_now()));
                writable = std::fs::copy(&paths.profiles, &kept).is_ok();
                eprintln!("[profiles] profiles.json is unreadable; kept as {}", kept.display());
                if let Some(root) = root {
                    read_into(&mut state, root);
                }
            }
            Loaded::Locked => {
                recovered = true;
                writable = false;
                eprintln!("[profiles] profiles.json could not be read; nothing is saved this launch");
            }
        }
        match state.profiles.iter().position(Profile::is_default) {
            Some(i) => state.profiles[..=i].rotate_right(1),
            None => state.profiles.insert(0, migrated_default(&paths)),
        }
        if !state.profiles.iter().any(|p| p.id == state.selected_id) {
            state.selected_id = DEFAULT_PROFILE_ID.into();
        }
        let store = ProfileStore {
            env,
            paths: writable.then_some(paths),
            state: Mutex::new(state),
            writing: Mutex::new(()),
            recovered,
            quarantined: AtomicBool::new(false),
        };
        store.scan_quarantines();
        let state = store.lock().clone();
        if !matches!(&loaded, Loaded::Readable(root) if *root == to_json(&state)) {
            store.persist(&state);
        }
        store
    }

    /// A store that reads and writes no file (dev runs, tests): Default holds `account_ids`.
    pub fn in_memory(env: ClaudeEnv, account_ids: Vec<String>) -> Self {
        let default = Profile {
            id: DEFAULT_PROFILE_ID.into(),
            name: "Default".into(),
            config_dir: None,
            account_ids,
            auto_switch: ProfileAutoSwitchSettings::default(),
        };
        let state = State {
            profiles: vec![default],
            selected_id: DEFAULT_PROFILE_ID.into(),
            placed: None,
            declined: BTreeSet::new(),
            vault_keys: BTreeSet::new(),
            folders_offered: false,
            seen_quarantines: None,
        };
        ProfileStore { env, paths: None, state: Mutex::new(state), writing: Mutex::new(()), recovered: false, quarantined: AtomicBool::new(false) }
    }

    pub fn env(&self) -> &ClaudeEnv {
        &self.env
    }

    /// This launch found `profiles.json` unreadable, kept its bytes beside it and started over with
    /// Default only. The other profiles' vault copies must survive this launch.
    pub fn recovered_from_unreadable(&self) -> bool {
        self.recovered
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The only way state changes: saves when `f` changed something, and mirrors Default's
    /// settings to the global keys when they changed. `f` must not call back into the store.
    fn change<R>(&self, f: impl FnOnce(&mut State) -> R) -> R {
        let _writing = self.writing.lock().unwrap_or_else(|e| e.into_inner());
        let (before, state, result) = {
            let mut state = self.lock();
            let before = state.clone();
            let result = f(&mut state);
            for p in &mut state.profiles {
                p.auto_switch.normalize();
            }
            (before, state.clone(), result)
        };
        if state == before {
            return result;
        }
        self.persist(&state);
        let default = &state.profiles[0].auto_switch;
        if let Some(paths) = self.paths.as_ref().filter(|_| before.profiles[0].auto_switch != *default) {
            if let Err(e) = settings::update_at(&paths.settings, |s| default.write_legacy(s)) {
                eprintln!("[profiles] could not mirror Default's settings: {e}");
            }
        }
        result
    }

    fn persist(&self, state: &State) {
        let Some(paths) = &self.paths else { return };
        let written = serde_json::to_vec_pretty(&to_json(state))
            .map_err(|e| e.to_string())
            .and_then(|json| settings::write_atomic(&paths.profiles, &json));
        if let Err(e) = written {
            eprintln!("[profiles] could not save profiles.json: {e}");
        }
    }

    // ---- Queries ----

    /// Default first, then creation order.
    pub fn profiles(&self) -> Vec<Profile> {
        self.lock().profiles.clone()
    }

    pub fn profile(&self, id: &str) -> Option<Profile> {
        self.lock().profiles.iter().find(|p| p.id == id).cloned()
    }

    pub fn selected_id(&self) -> String {
        self.lock().selected_id.clone()
    }

    /// The profile the tray icon follows.
    pub fn selected(&self) -> Profile {
        let s = self.lock();
        s.profiles.iter().find(|p| p.id == s.selected_id).unwrap_or(&s.profiles[0]).clone()
    }

    pub fn profiles_containing(&self, account_id: &str) -> Vec<Profile> {
        self.lock().profiles.iter().filter(|p| p.contains(account_id)).cloned().collect()
    }

    /// Every profile folder in use (Default has none), for `scanner::candidates`.
    pub fn config_dirs(&self) -> Vec<String> {
        self.lock().profiles.iter().filter_map(|p| p.config_dir.clone()).collect()
    }

    // ---- CRUD ----

    /// The error `add` would return, without adding anything.
    pub fn validate(&self, name: &str, raw_path: &str) -> Option<ProfileStoreError> {
        self.checked(&self.lock(), name, raw_path).err()
    }

    fn checked(&self, state: &State, name: &str, raw_path: &str) -> Result<(String, String), ProfileStoreError> {
        let name = name.trim();
        if name.is_empty() {
            return Err(ProfileStoreError::EmptyName);
        }
        let path = canonical(raw_path, &self.env.home).ok_or(ProfileStoreError::InvalidPath)?;
        if self.env.is_reserved(&path) {
            return Err(ProfileStoreError::ReservedPath);
        }
        if state.profiles.iter().any(|p| p.config_dir.as_deref().is_some_and(|d| same_path(d, &path))) {
            return Err(ProfileStoreError::DuplicatePath);
        }
        Ok((name.to_string(), path))
    }

    /// Name trimmed, path made canonical. A new profile has no accounts.
    pub fn add(&self, name: &str, raw_path: &str) -> Result<Profile, ProfileStoreError> {
        self.change(|s| {
            let (name, path) = self.checked(s, name, raw_path)?;
            let profile = Profile {
                id: new_id(),
                name,
                config_dir: Some(path),
                account_ids: Vec::new(),
                auto_switch: ProfileAutoSwitchSettings::default(),
            };
            s.profiles.push(profile.clone());
            Ok(profile)
        })
    }

    pub fn rename(&self, id: &str, name: &str) -> Result<(), ProfileStoreError> {
        let name = name.trim();
        if name.is_empty() {
            return Err(ProfileStoreError::EmptyName);
        }
        self.mutate(id, |p| p.name = name.to_string());
        Ok(())
    }

    /// Removes the profile only (`ProfileCoordinator::delete_profile` also drops its vault copies).
    /// Its folder is never touched. The selection falls back to Default.
    pub fn delete(&self, id: &str) -> Result<(), ProfileStoreError> {
        self.change(|s| {
            if s.profiles[0].id == id {
                return Err(ProfileStoreError::CannotDeleteDefault);
            }
            s.profiles.retain(|p| p.id != id);
            if s.selected_id == id {
                s.selected_id = DEFAULT_PROFILE_ID.into();
            }
            Ok(())
        })
    }

    /// Ignored for an unknown profile.
    pub fn select(&self, id: &str) {
        self.change(|s| {
            if s.profiles.iter().any(|p| p.id == id) {
                s.selected_id = id.to_string();
            }
        });
    }

    // ---- Membership and settings ----

    fn mutate(&self, id: &str, f: impl FnOnce(&mut Profile)) {
        self.change(|s| {
            if let Some(p) = s.profiles.iter_mut().find(|p| p.id == id) {
                f(p);
            }
        });
    }

    /// Appends the ids not already in the profile, keeping the given order.
    pub fn add_accounts(&self, ids: &[String], profile_id: &str) {
        self.mutate(profile_id, |p| {
            for id in ids {
                if !p.contains(id) {
                    p.account_ids.push(id.clone());
                }
            }
        });
    }

    /// Also drops the account from the profile's excluded set and home tick.
    pub(crate) fn remove_account(&self, id: &str, profile_id: &str) {
        self.mutate(profile_id, |p| {
            p.account_ids.retain(|a| a != id);
            p.prune();
        });
    }

    /// Ignored for an unknown profile. An out-of-range threshold is stored as its default.
    pub fn update_auto_switch(&self, profile_id: &str, f: impl FnOnce(&mut ProfileAutoSwitchSettings)) {
        self.mutate(profile_id, |p| f(&mut p.auto_switch));
    }

    // ---- Reconcile ----

    /// Destructive: only with a trusted account list (`is_trusted`). Drops unknown account ids
    /// everywhere, adds new accounts that no profile names to Default, marks every current
    /// account placed and prunes the settings about non-members. Returns the recorded vault keys
    /// that no longer belong anywhere; the caller deletes them, then calls `forget_vault_key`.
    pub(crate) fn reconcile(&self, existing: &[String]) -> Vec<String> {
        self.change(|s| {
            let known: HashSet<&str> = existing.iter().map(String::as_str).collect();
            for p in &mut s.profiles {
                p.account_ids.retain(|a| known.contains(a.as_str()));
            }
            place_new(s, existing);
            s.profiles.iter_mut().for_each(Profile::prune);
            s.placed = Some(existing.iter().cloned().collect());
            s.vault_keys
                .iter()
                .filter(|key| {
                    let Some((profile_id, account_id)) = parse_vault_key(key) else { return false };
                    !s.profiles.iter().any(|p| p.id == profile_id && p.contains(account_id))
                })
                .cloned()
                .collect()
        })
    }

    /// The safe half of `reconcile` for an untrusted list: removes and marks nothing.
    pub(crate) fn place_unplaced(&self, existing: &[String]) {
        self.change(|s| place_new(s, existing));
    }

    /// Whether `account_ids` can be treated as every account that exists. Not when `accounts.json`
    /// was quarantined since the last launch (by this app or the bridge), nor when the list is
    /// empty while some profile still names accounts.
    pub fn is_trusted(&self, account_ids: &[String]) -> bool {
        self.scan_quarantines();
        !self.quarantined.load(Ordering::SeqCst)
            && !(account_ids.is_empty() && self.lock().profiles.iter().any(|p| !p.account_ids.is_empty()))
    }

    /// A quarantined copy no earlier launch has seen makes this launch's account list untrusted.
    fn scan_quarantines(&self) {
        let Some(paths) = &self.paths else { return };
        let found = quarantined_copies(&paths.accounts);
        let seen = self.lock().seen_quarantines.clone();
        if seen.as_ref() == Some(&found) {
            return;
        }
        // The first run of this build cannot date the copies it finds: count them as handled.
        if seen.is_some_and(|seen| found.difference(&seen).next().is_some()) {
            self.quarantined.store(true, Ordering::SeqCst);
        }
        self.change(|s| s.seen_quarantines = Some(found));
    }

    // ---- Vault keys the app has written ----

    pub fn record_vault_key(&self, key: &str) {
        self.record_vault_keys([key.to_string()]);
    }

    pub(crate) fn record_vault_keys(&self, keys: impl IntoIterator<Item = String>) {
        self.change(|s| s.vault_keys.extend(keys));
    }

    pub(crate) fn forget_vault_key(&self, key: &str) {
        self.change(|s| s.vault_keys.remove(key));
    }

    #[cfg(test)]
    pub(crate) fn vault_keys(&self) -> Vec<String> {
        self.lock().vault_keys.iter().cloned().collect()
    }

    // ---- Found folders ----

    pub fn declined_folders(&self) -> Vec<String> {
        self.lock().declined.iter().cloned().collect()
    }

    /// "Not now": stops the automatic offer; Settings still lists the folder.
    pub fn decline_folder(&self, path: &str) {
        self.change(|s| s.declined.insert(path.to_string()));
    }

    /// The one-time offer check: whether Settings > Profiles should open by itself now. True at
    /// most once, on the first call, and only when folders were found.
    pub fn evaluate_folder_offer(&self, has_candidates: bool) -> bool {
        self.change(|s| !std::mem::replace(&mut s.folders_offered, true) && has_candidates)
    }
}

/// Adds to Default each account that is new (not placed) and in no profile. Until the placed set
/// exists every account counts as new.
fn place_new(s: &mut State, ids: &[String]) {
    for id in ids {
        let is_placed = s.placed.as_ref().is_some_and(|p| p.contains(id));
        if !is_placed && !s.profiles.iter().any(|p| p.contains(id)) {
            s.profiles[0].account_ids.push(id.clone());
        }
    }
}

fn migrated_default(paths: &ProfilePaths) -> Profile {
    let account_ids = std::fs::read_to_string(&paths.accounts)
        .ok()
        .and_then(|t| crate::model::Account::from_json(&t).ok())
        .map(|list| list.into_iter().map(|a| a.id).collect())
        .unwrap_or_default();
    Profile {
        id: DEFAULT_PROFILE_ID.into(),
        name: "Default".into(),
        config_dir: None,
        account_ids,
        auto_switch: ProfileAutoSwitchSettings::from_legacy(&settings::load_from(&paths.settings)),
    }
}

/// Names of the `accounts.json.unreadable.<time>` copies beside `accounts`.
fn quarantined_copies(accounts: &Path) -> BTreeSet<String> {
    let prefix = format!("{}.unreadable.", accounts.file_name().unwrap_or_default().to_string_lossy());
    let Some(entries) = accounts.parent().and_then(|d| std::fs::read_dir(d).ok()) else { return BTreeSet::new() };
    entries
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with(&prefix))
        .collect()
}

// ---- File shape ----

enum Loaded {
    Missing,
    Readable(Value),
    /// Not JSON (`None`), or JSON whose `profiles` this build cannot read.
    Unreadable(Option<Value>),
    /// The file is there but reading it failed: never write over it.
    Locked,
}

fn load(path: &Path) -> Loaded {
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Loaded::Missing,
        Err(_) => return Loaded::Locked,
    };
    let Ok(root) = serde_json::from_slice::<Value>(&bytes) else { return Loaded::Unreadable(None) };
    match (root.is_object(), profiles_of(&root)) {
        (true, Some(_)) => Loaded::Readable(root),
        (true, None) => Loaded::Unreadable(Some(root)),
        (false, _) => Loaded::Unreadable(None),
    }
}

/// `None` when the list cannot be read. An id becomes a vault folder name, so an odd one counts
/// as unreadable. A missing key is an empty list: the store migrates.
fn profiles_of(root: &Value) -> Option<Vec<Profile>> {
    let Some(list) = root.get("profiles") else { return Some(Vec::new()) };
    let list: Vec<Profile> = serde_json::from_value(list.clone()).ok()?;
    list.iter().all(|p| parse_vault_key(&format!("{}:x", p.id)).is_some()).then_some(list)
}

fn read_into(state: &mut State, root: &Value) {
    let strings = |key: &str| -> Option<BTreeSet<String>> {
        Some(root.get(key)?.as_array()?.iter().filter_map(|v| v.as_str().map(String::from)).collect())
    };
    state.profiles = profiles_of(root).unwrap_or_default();
    state.profiles.iter_mut().for_each(|p| p.auto_switch.normalize());
    if let Some(id) = root.get("selectedProfileId").and_then(Value::as_str) {
        state.selected_id = id.to_string();
    }
    state.placed = strings("placedAccountIds");
    state.declined = strings("declinedProfileFolders").unwrap_or_default();
    state.vault_keys = strings("profileVaultKeys").unwrap_or_default();
    state.folders_offered = root.get("profileFoldersOffered").and_then(Value::as_bool).unwrap_or(false);
    state.seen_quarantines = strings("seenAccountQuarantines");
}

fn to_json(s: &State) -> Value {
    let mut root = serde_json::json!({
        "profiles": s.profiles,
        "selectedProfileId": s.selected_id,
        "declinedProfileFolders": s.declined,
        "profileVaultKeys": s.vault_keys,
        "profileFoldersOffered": s.folders_offered,
    });
    if let Some(placed) = &s.placed {
        root["placedAccountIds"] = serde_json::json!(placed);
    }
    if let Some(seen) = &s.seen_quarantines {
        root["seenAccountQuarantines"] = serde_json::json!(seen);
    }
    root
}

fn unix_now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// A random (v4) UUID, uppercase like the account ids.
fn new_id() -> String {
    let mut b = [0u8; 16];
    getrandom::getrandom(&mut b).expect("OS random source");
    b[6] = (b[6] & 0x0F) | 0x40;
    b[8] = (b[8] & 0x3F) | 0x80;
    let hex: String = b.iter().map(|x| format!("{x:02X}")).collect();
    format!("{}-{}-{}-{}-{}", &hex[..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..])
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::auto_switch::Priority;

    pub(crate) struct Dir(pub tempfile::TempDir);

    impl Dir {
        pub(crate) fn new() -> Self {
            Dir(tempfile::tempdir().unwrap())
        }
        pub(crate) fn path(&self, name: &str) -> String {
            self.0.path().join(name).to_str().unwrap().into()
        }
        pub(crate) fn paths(&self) -> ProfilePaths {
            let p = |n: &str| self.0.path().join("data").join(n);
            ProfilePaths { profiles: p("profiles.json"), settings: p("settings.json"), accounts: p("accounts.json") }
        }
        pub(crate) fn open(&self) -> ProfileStore {
            ProfileStore::open_at(self.paths(), ClaudeEnv::new(&self.path("")))
        }
        pub(crate) fn put(&self, name: &str, text: &str) {
            let p = self.0.path().join("data").join(name);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        }
        fn accounts(&self, ids: &[&str]) {
            let list: Vec<String> = ids
                .iter()
                .map(|id| format!(r#"{{"id":"{id}","name":"{id}","chromeProfilePath":"","plan":"Pro","status":"active"}}"#))
                .collect();
            self.put("accounts.json", &format!("[{}]", list.join(",")));
        }
        fn files(&self, prefix: &str) -> usize {
            let dir = std::fs::read_dir(self.0.path().join("data")).unwrap();
            dir.flatten().filter(|e| e.file_name().to_string_lossy().starts_with(prefix)).count()
        }
    }

    pub(crate) fn ids(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn first_launch_migrates_the_global_settings_and_every_account() {
        let d = Dir::new();
        d.accounts(&["A", "B"]);
        d.put(
            "settings.json",
            r#"{"autoSwitchEnabled":false,"autoSwitchFiveHourThreshold":80,"autoSwitchSevenDayThreshold":200,
                "autoSwitchShowWidgetToggle":false,"autoSwitchPriorityAccountId":"A","autoSwitchPriorityBaseline":42.5,
                "autoSwitchExcludedAccountIds":["B"],"autoRefreshMinutes":12}"#,
        );
        let s = d.open();
        let p = s.profiles();
        assert_eq!((p.len(), p[0].id.as_str(), p[0].name.as_str()), (1, DEFAULT_PROFILE_ID, "Default"));
        assert_eq!(p[0].account_ids, ["A", "B"]);
        let a = &p[0].auto_switch;
        assert_eq!((a.is_enabled, a.five_hour_threshold, a.seven_day_threshold, a.show_widget_toggle), (false, 80, 99, false));
        assert_eq!(a.priority(), Some(Priority { account_id: "A".into(), baseline: Some(42.5) }));
        assert_eq!(a.excluded, ["B".to_string()].into());
        assert_eq!(s.selected_id(), DEFAULT_PROFILE_ID);
        assert!(!s.recovered_from_unreadable());
        // The second launch reads its own file, not the global keys an older build changed since.
        d.put("settings.json", r#"{"autoSwitchFiveHourThreshold":60}"#);
        assert_eq!(d.open().profiles(), p);
    }

    #[test]
    fn migration_with_nothing_stored_gives_defaults() {
        let d = Dir::new();
        let p = d.open().selected();
        assert!(p.account_ids.is_empty() && p.is_default());
        assert_eq!(p.auto_switch, ProfileAutoSwitchSettings::default());
        assert!(!Path::new(&d.paths().settings).exists(), "migration writes no settings back");
    }

    #[test]
    fn default_changes_are_mirrored_to_the_global_keys_and_others_are_not() {
        let d = Dir::new();
        d.put("settings.json", r#"{"autoRefreshMinutes":12}"#);
        let s = d.open();
        let p = s.add("P", &d.path(".claude-p")).unwrap();
        s.update_auto_switch(&p.id, |a| a.five_hour_threshold = 60);
        assert_eq!(settings::load_from(&d.paths().settings).auto_switch_five_hour, 95);
        s.update_auto_switch(DEFAULT_PROFILE_ID, |a| {
            a.is_enabled = false;
            a.set_priority(Some(Priority { account_id: "A".into(), baseline: Some(7.0) }));
            a.set_excluded("B", true);
        });
        let g = settings::load_from(&d.paths().settings);
        assert_eq!((g.auto_switch_enabled, g.auto_switch_priority_id.as_deref(), g.auto_switch_priority_baseline), (false, Some("A"), Some(7.0)));
        assert_eq!((g.auto_switch_excluded_ids, g.auto_refresh_minutes), (vec!["B".to_string()], 12));
        s.update_auto_switch(DEFAULT_PROFILE_ID, |a| a.set_priority(None));
        let g = settings::load_from(&d.paths().settings);
        assert_eq!((g.auto_switch_priority_id, g.auto_switch_priority_baseline), (None, None));
    }

    #[test]
    fn an_out_of_range_threshold_reads_as_its_default() {
        let d = Dir::new();
        let s = d.open();
        s.update_auto_switch(DEFAULT_PROFILE_ID, |a| (a.five_hour_threshold, a.seven_day_threshold) = (100, 100));
        let a = s.selected().auto_switch;
        assert_eq!((a.five_hour_threshold, a.seven_day_threshold), (95, 100));
    }

    #[test]
    fn add_validates_in_order_and_persists() {
        let d = Dir::new();
        let s = d.open();
        for (name, path, error) in [
            (" ", "", ProfileStoreError::EmptyName),
            ("n", "", ProfileStoreError::InvalidPath),
            ("n", "relative", ProfileStoreError::InvalidPath),
            ("n", "~/.claude/", ProfileStoreError::ReservedPath),
        ] {
            assert_eq!(s.validate(name, path), Some(error));
            assert_eq!(s.add(name, path), Err(error));
        }
        let p = s.add("  Work ", "~/.claude-work/").unwrap();
        assert_eq!((p.name.as_str(), p.config_dir.clone()), ("Work", Some(d.path(".claude-work"))));
        assert!(p.account_ids.is_empty() && !p.is_default());
        assert_eq!(s.add("x", &d.path(".claude-work")), Err(ProfileStoreError::DuplicatePath));
        #[cfg(windows)]
        assert_eq!(s.validate("x", &d.path(".CLAUDE-Work")), Some(ProfileStoreError::DuplicatePath));
        assert_eq!(p.id.len(), 36);
        assert_eq!(p.id.as_bytes()[14], b'4');
        assert_eq!(d.open().profiles(), s.profiles());
    }

    #[test]
    fn rename_select_and_delete() {
        let d = Dir::new();
        let s = d.open();
        let p = s.add("P", "~/.claude-p").unwrap();
        s.rename(DEFAULT_PROFILE_ID, " Main ").unwrap();
        assert_eq!(s.rename(&p.id, "  "), Err(ProfileStoreError::EmptyName));
        s.select("nope");
        assert_eq!(s.selected_id(), DEFAULT_PROFILE_ID);
        s.select(&p.id);
        assert_eq!(d.open().selected().id, p.id);
        assert_eq!(s.delete(DEFAULT_PROFILE_ID), Err(ProfileStoreError::CannotDeleteDefault));
        s.delete(&p.id).unwrap();
        assert_eq!((s.selected_id().as_str(), s.selected().name.as_str()), (DEFAULT_PROFILE_ID, "Main"));
        assert_eq!(d.open().profiles().len(), 1);
    }

    #[test]
    fn membership_dedupes_and_removal_prunes_settings() {
        let d = Dir::new();
        let s = d.open();
        let p = s.add("P", "~/.claude-p").unwrap();
        s.add_accounts(&ids(&["B", "A", "B"]), &p.id);
        s.add_accounts(&ids(&["A", "C"]), &p.id);
        assert_eq!(s.profile(&p.id).unwrap().account_ids, ["B", "A", "C"]);
        s.update_auto_switch(&p.id, |a| {
            a.set_priority(Some(Priority { account_id: "A".into(), baseline: Some(1.0) }));
            a.set_excluded("B", true);
        });
        s.remove_account("A", &p.id);
        s.remove_account("B", &p.id);
        let now = s.profile(&p.id).unwrap();
        assert_eq!(now.account_ids, ["C"]);
        assert_eq!(now.auto_switch, ProfileAutoSwitchSettings::default());
        assert_eq!(s.profiles_containing("C").len(), 1);
    }

    #[test]
    fn reconcile_places_new_accounts_once() {
        let d = Dir::new();
        let s = d.open();
        let p = s.add("P", "~/.claude-p").unwrap();
        s.add_accounts(&ids(&["B"]), &p.id);
        assert!(s.reconcile(&ids(&["A", "B"])).is_empty());
        assert_eq!(s.profiles()[0].account_ids, ["A"], "B is already in P");
        // Removed from every profile: stays in none, across launches too.
        s.remove_account("A", DEFAULT_PROFILE_ID);
        s.reconcile(&ids(&["A", "B"]));
        let s = d.open();
        s.reconcile(&ids(&["A", "B", "N"]));
        assert_eq!(s.profiles()[0].account_ids, ["N"]);
        // Gone, then added again: new once more.
        s.reconcile(&ids(&["B"]));
        assert!(s.profiles()[0].account_ids.is_empty());
        s.reconcile(&ids(&["A", "B"]));
        assert_eq!(s.profiles()[0].account_ids, ["A"]);
    }

    #[test]
    fn without_a_placed_set_every_account_counts_as_new() {
        let d = Dir::new();
        d.put(
            "profiles.json",
            &format!(r#"{{"profiles":[{{"id":"{DEFAULT_PROFILE_ID}","name":"Default","configDir":null,"accountIds":[]}}]}}"#),
        );
        let s = d.open();
        s.reconcile(&ids(&["A"]));
        assert_eq!(s.profiles()[0].account_ids, ["A"]);
    }

    #[test]
    fn reconcile_drops_gone_accounts_and_reports_stale_keys_until_forgotten() {
        let d = Dir::new();
        let s = d.open();
        let p = s.add("P", "~/.claude-p").unwrap();
        s.add_accounts(&ids(&["A", "B"]), DEFAULT_PROFILE_ID);
        s.add_accounts(&ids(&["B"]), &p.id);
        s.update_auto_switch(DEFAULT_PROFILE_ID, |a| a.set_excluded("A", true));
        let (pa, pb) = (format!("{}:A", p.id), format!("{}:B", p.id));
        for key in ["A", "B", &pa, &pb, "GONE:B", "not:a:key"] {
            s.record_vault_key(key);
        }
        let mut stale = vec!["A".to_string(), "GONE:B".into(), pa];
        stale.sort();
        assert_eq!(s.reconcile(&ids(&["B"])), stale, "gone account, gone profile, not a member");
        assert!(s.profiles()[0].auto_switch.excluded.is_empty());
        assert!(settings::load_from(&d.paths().settings).auto_switch_excluded_ids.is_empty());
        s.forget_vault_key("A");
        assert_eq!(d.open().reconcile(&ids(&["B"])).len(), 2, "still recorded, still reported");
    }

    #[test]
    fn place_unplaced_removes_and_marks_nothing() {
        let d = Dir::new();
        let s = d.open();
        s.add_accounts(&ids(&["OLD"]), DEFAULT_PROFILE_ID);
        s.place_unplaced(&ids(&["N"]));
        assert_eq!(s.profiles()[0].account_ids, ["OLD", "N"]);
        assert_eq!(s.lock().placed, None);
    }

    #[test]
    fn unreadable_list_is_kept_aside_and_starts_over() {
        for text in ["{ torn", "[]", r#"{"profiles":[{"id":1}]}"#, r#"{"profiles":[{"id":"../x","name":"n","accountIds":[]}]}"#] {
            let d = Dir::new();
            d.accounts(&["A"]);
            d.put("profiles.json", text);
            let s = d.open();
            assert!(s.recovered_from_unreadable(), "{text}");
            assert_eq!((s.profiles().len(), s.profiles()[0].account_ids.clone()), (1, ids(&["A"])));
            assert_eq!(d.files("profiles.json.unreadable."), 1);
            assert!(!d.open().recovered_from_unreadable(), "only that launch");
        }
    }

    #[test]
    fn a_bad_list_keeps_the_other_keys() {
        let d = Dir::new();
        d.put("profiles.json", r#"{"profiles":"x","declinedProfileFolders":["/f"],"profileVaultKeys":["P:A"],"placedAccountIds":["A"]}"#);
        let s = d.open();
        assert_eq!((s.declined_folders(), s.vault_keys()), (ids(&["/f"]), ids(&["P:A"])));
    }

    /// The file is there but cannot be read (here a directory): it is never written over.
    #[test]
    fn a_file_that_cannot_be_read_is_left_alone() {
        let d = Dir::new();
        std::fs::create_dir_all(&d.paths().profiles).unwrap();
        let s = d.open();
        assert!(s.recovered_from_unreadable());
        s.add("P", "~/.claude-p").unwrap();
        assert_eq!(s.profiles().len(), 2, "works in memory");
        assert!(d.paths().profiles.is_dir());
    }

    #[test]
    fn default_is_moved_first_and_a_stale_selection_reads_as_default() {
        let d = Dir::new();
        d.put(
            "profiles.json",
            &format!(
                r#"{{"selectedProfileId":"GONE","profiles":[{{"id":"P","name":"P","configDir":"/p","accountIds":[]}},
                    {{"id":"Q","name":"Q","configDir":"/q","accountIds":[]}},
                    {{"id":"{DEFAULT_PROFILE_ID}","name":"D","accountIds":["A"]}}]}}"#
            ),
        );
        let s = d.open();
        assert_eq!(s.profiles().iter().map(|p| p.name.clone()).collect::<Vec<_>>(), ["D", "P", "Q"]);
        assert_eq!(s.selected_id(), DEFAULT_PROFILE_ID);
    }

    #[test]
    fn trust_rules() {
        let d = Dir::new();
        d.accounts(&["A"]);
        d.put("accounts.json.unreadable.100", "old");
        let s = d.open();
        assert!(s.is_trusted(&ids(&["A"])), "a copy from before profiles is not news");
        assert!(!s.is_trusted(&[]), "empty while Default names A");
        // The bridge quarantines the store while the app runs: untrusted until the next launch.
        d.put("accounts.json.unreadable.200", "x");
        assert!(!s.is_trusted(&ids(&["N"])));
        assert!(!s.is_trusted(&ids(&["N"])));
        let s = d.open();
        assert!(s.is_trusted(&ids(&["N"])));
        // Or while the app was closed: that launch is untrusted.
        d.put("accounts.json.unreadable.300", "x");
        assert!(!d.open().is_trusted(&ids(&["N"])));
        assert!(d.open().is_trusted(&ids(&["N"])));
        assert!(ProfileStore::in_memory(ClaudeEnv::new("h"), vec![]).is_trusted(&[]));
    }

    #[test]
    fn folder_offer_opens_at_most_once() {
        let d = Dir::new();
        assert!(d.open().evaluate_folder_offer(true));
        assert!(!d.open().evaluate_folder_offer(true));
        let d = Dir::new();
        assert!(!d.open().evaluate_folder_offer(false), "nothing found on the first run");
        assert!(!d.open().evaluate_folder_offer(true), "a folder made later never reopens the pane");
        let s = d.open();
        s.decline_folder("/x");
        assert_eq!(d.open().declined_folders(), ["/x"]);
    }

    #[test]
    fn in_memory_store_writes_nothing() {
        let s = ProfileStore::in_memory(ClaudeEnv::new(if cfg!(windows) { r"C:\h" } else { "/h" }), ids(&["A"]));
        s.add("P", "~/.claude-p").unwrap();
        s.update_auto_switch(DEFAULT_PROFILE_ID, |a| a.is_enabled = false);
        assert_eq!(s.profiles().len(), 2);
    }
}
