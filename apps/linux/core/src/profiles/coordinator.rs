//! Owns one `ProfileRuntime` per profile and keeps them, the profile list and the vault copies in
//! step (port of macOS `ProfileCoordinator` and the switching half of
//! `DashboardViewModel+Profiles`). Rules: `contract/profiles.md`.
//!
//! Every method may do file I/O, and a switch blocks up to 30 s: call them from worker threads,
//! except the ones that only read the last refresh (`runtime`, `is_active`, `active_profiles` and
//! the views in `profiles::view`).
//!
//! The destructive part of a reconcile (dropping members, pruning settings, deleting vault copies)
//! never runs on an untrusted account list (`ProfileStore::is_trusted`, or a store that could not
//! be read). After an unreadable profile list was kept aside, only Default's copies are deleted
//! that launch.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use chrono::TimeZone;

use super::runtime::{ProfileRuntime, SwitchClaim};
use super::scanner;
use super::store::{ProfileStore, ProfileStoreError};
use super::vault::{vault_key, ChainIndex, ProfileVaults, RecordingVault};
use super::{Profile, DEFAULT_PROFILE_ID};
use crate::auto_switch::{self as planner, Account as PlannerAccount, LogPoint, ReplacementTarget};
use crate::auto_switch_controller::{planner_account, should_fast_poll, update_home_baseline};
use crate::auto_switch_log::LogRow;
use crate::cc_switch::files::{FileConfig, FileSlot};
use crate::cc_switch::model::VaultEntry;
use crate::cc_switch::switcher::{Availability, SwitchAccount, SwitchError, Switcher};
use crate::critical::CriticalParameters;
use crate::model::Account;
use crate::rows::DisplayRow;

/// What the coordinator needs from the app.
pub struct CoordinatorConfig {
    /// `None` (dev runs): no switcher, and no vault file is read, written or deleted.
    pub vaults: Option<ProfileVaults>,
    /// The stored accounts as they are now; `None` when they could not be read.
    pub load_accounts: Box<dyn Fn() -> Option<Vec<Account>> + Send + Sync>,
    /// Receives the Switch Log rows (`AutoSwitchLogStore::insert_with_ids`).
    pub log: Box<dyn Fn(LogRow) + Send + Sync>,
    pub now_ms: Arc<dyn Fn() -> i64 + Send + Sync>,
    pub sleep: Arc<dyn Fn(Duration) + Send + Sync>,
}

impl CoordinatorConfig {
    /// The user's accounts, the DPAPI vault files and the real clock.
    #[cfg(windows)]
    pub fn live(log: Box<dyn Fn(LogRow) + Send + Sync>) -> Self {
        CoordinatorConfig {
            vaults: Some(ProfileVaults::live()),
            ..Self::without_switching(Box::new(|| crate::store::load_accounts().ok()), log)
        }
    }

    /// Reads Claude Code's active account but never its login, and never switches (dev runs).
    pub fn without_switching(
        load_accounts: Box<dyn Fn() -> Option<Vec<Account>> + Send + Sync>,
        log: Box<dyn Fn(LogRow) + Send + Sync>,
    ) -> Self {
        CoordinatorConfig {
            vaults: None,
            load_accounts,
            log,
            now_ms: Arc::new(|| {
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis() as i64)
                    .unwrap_or(0)
            }),
            sleep: Arc::new(std::thread::sleep),
        }
    }
}

pub struct ProfileCoordinator {
    store: Arc<ProfileStore>,
    config: CoordinatorConfig,
    chains: Option<Arc<ChainIndex>>,
    runtimes: Mutex<HashMap<String, Arc<ProfileRuntime>>>,
    accounts: Mutex<Arc<Vec<Account>>>,
    /// Serializes reading the account list and reconciling against it, so an older list never
    /// drops an account a newer one added.
    reconciling: Mutex<()>,
    /// Evaluations are serial: a later one reads the state the earlier one's switches left.
    evaluating: Mutex<()>,
    /// One manual Switch or sign-in at a time, whatever the profile.
    manual: AtomicBool,
}

impl ProfileCoordinator {
    pub fn new(store: Arc<ProfileStore>, config: CoordinatorConfig) -> Self {
        let chains = config.vaults.clone().map(|v| Arc::new(ChainIndex::new(v)));
        let c = ProfileCoordinator {
            store,
            config,
            chains,
            runtimes: Mutex::default(),
            accounts: Mutex::default(),
            reconciling: Mutex::new(()),
            evaluating: Mutex::new(()),
            manual: AtomicBool::new(false),
        };
        // Builds from before profiles saved Default copies without recording them.
        if c.config.vaults.is_some() {
            let accounts = (c.config.load_accounts)().unwrap_or_default();
            c.store.record_vault_keys(accounts.iter().map(|a| vault_key(DEFAULT_PROFILE_ID, &a.id)));
        }
        c.accounts_changed();
        c
    }

    pub fn store(&self) -> &Arc<ProfileStore> {
        &self.store
    }

    fn now(&self) -> f64 {
        (self.config.now_ms)() as f64 / 1000.0
    }

    // ---- Accounts and runtimes ----

    /// The account list as of the last `accounts_changed`.
    pub fn accounts(&self) -> Arc<Vec<Account>> {
        lock(&self.accounts).clone()
    }

    fn account(&self, id: &str) -> Option<Account> {
        self.accounts().iter().find(|a| a.id == id).cloned()
    }

    /// Call after every change to `accounts.json` or to the profile list: re-reads the accounts,
    /// reconciles, and builds or drops runtimes. `refresh_switch_state` includes it.
    pub fn accounts_changed(&self) {
        let guard = lock(&self.reconciling);
        self.reload_accounts();
        drop(guard);
        self.sync_runtimes();
    }

    /// Reads the stored accounts and reconciles against them. A failed read changes nothing.
    fn reload_accounts(&self) {
        let Some(accounts) = (self.config.load_accounts)() else { return };
        let ids: Vec<String> = accounts.iter().map(|a| a.id.clone()).collect();
        *lock(&self.accounts) = Arc::new(accounts);
        if !self.store.is_trusted(&ids) {
            self.store.place_unplaced(&ids);
            return;
        }
        let mut stale = self.store.reconcile(&ids);
        if self.store.recovered_from_unreadable() {
            stale.retain(|key| !key.contains(':'));
        }
        self.delete_copies(&stale);
    }

    /// Adds new accounts and their memberships as one step. `save` writes them to
    /// `accounts.json` and returns their ids; the ticked `profile_ids` get them (unknown ids are
    /// ignored), and with none ticked they join Default.
    ///
    /// ```text
    /// c.add_accounts(&ticked, || save_new_accounts(&found))?;
    /// ```
    pub fn add_accounts<E>(
        &self,
        profile_ids: &[String],
        save: impl FnOnce() -> Result<Vec<String>, E>,
    ) -> Result<Vec<String>, E> {
        let guard = lock(&self.reconciling);
        let ids = save()?;
        for profile_id in profile_ids {
            self.store.add_accounts(&ids, profile_id);
        }
        self.reload_accounts();
        drop(guard);
        Ok(ids)
    }

    /// Builds runtimes for new profiles and drops those of deleted ones; the rest are kept, so
    /// their lock, hold and cooldowns survive.
    fn sync_runtimes(&self) {
        let profiles = self.store.profiles();
        if let Some(chains) = &self.chains {
            chains.set_profile_ids(profiles.iter().map(|p| p.id.clone()).collect());
        }
        let mut runtimes = lock(&self.runtimes);
        runtimes.retain(|id, _| profiles.iter().any(|p| p.id == *id));
        for p in &profiles {
            if !runtimes.contains_key(&p.id) {
                let switcher = self.make_switcher(p);
                let runtime = ProfileRuntime::new(p, self.store.env().clone(), switcher, self.chains.clone());
                runtimes.insert(p.id.clone(), Arc::new(runtime));
            }
        }
    }

    fn make_switcher(&self, p: &Profile) -> Option<Switcher> {
        let (vaults, chains) = (self.config.vaults.as_ref()?, self.chains.clone()?);
        let (env, dir) = (self.store.env(), p.config_dir.as_deref());
        let (store, id) = (self.store.clone(), p.id.clone());
        let vault = RecordingVault {
            inner: vaults.vault(&p.id),
            profile_id: p.id.clone(),
            on_save: Box::new(move |key| store.record_vault_key(key)),
        };
        let (now_ms, sleep) = (self.config.now_ms.clone(), self.config.sleep.clone());
        let switcher = Switcher::new(
            Box::new(FileSlot { path: env.credentials_path(dir) }),
            Box::new(vault),
            Box::new(FileConfig { path: env.claude_json_path(dir) }),
            Box::new(move || now_ms()),
            Box::new(move |d| sleep(d)),
        );
        Some(switcher.with_copied_chain(Box::new(move |account_id, oauth| {
            chains.owner(account_id, &oauth.refresh_token, &id).is_some()
        })))
    }

    /// The profile's live state; `None` for an unknown profile.
    pub fn runtime(&self, profile_id: &str) -> Option<Arc<ProfileRuntime>> {
        lock(&self.runtimes).get(profile_id).cloned()
    }

    fn members(&self, profile: &Profile) -> Vec<SwitchAccount> {
        self.accounts().iter().filter(|a| profile.contains(&a.id)).map(switch_account).collect()
    }

    fn all_switch_accounts(&self) -> Vec<SwitchAccount> {
        self.accounts().iter().map(switch_account).collect()
    }

    // ---- Refresh ----

    /// Per profile: reads its `.claude.json`, captures its active login (members only) and
    /// recomputes availability. Run it after every usage refresh, before `evaluate_all`.
    pub fn refresh_switch_state(&self) {
        self.accounts_changed();
        for profile in self.store.profiles() {
            self.refresh_profile(&profile.id);
        }
    }

    fn refresh_profile(&self, profile_id: &str) {
        if let (Some(runtime), Some(profile)) = (self.runtime(profile_id), self.store.profile(profile_id)) {
            runtime.refresh(&self.members(&profile));
        }
    }

    /// Adopts an existing config folder as a profile named after it. The account its
    /// `.claude.json` names becomes a member when it is in the account list; then a refresh
    /// captures the folder's login through the copied-chain guard.
    pub fn import_folder(&self, path: &str) -> Result<Profile, ProfileStoreError> {
        let profile = self.store.add(&scanner::profile_name(path), path)?;
        self.sync_runtimes();
        if let Some(runtime) = self.runtime(&profile.id) {
            runtime.reload_active_email();
        }
        if let Some(id) = self.active_account_id(&profile.id) {
            self.store.add_accounts(&[id], &profile.id);
        }
        self.refresh_switch_state();
        Ok(self.store.profile(&profile.id).unwrap_or(profile))
    }

    // ---- Auto switch ----

    /// The profile's candidates for `evaluate_all`: its members among `rows`, with that profile's
    /// active account and availability. `five_hour_logs`: `log_points` of each account in
    /// `active_account_ids`, for the near-reset rule.
    pub fn planner_accounts(
        &self,
        profile: &Profile,
        rows: &[DisplayRow],
        params: &CriticalParameters,
        now: f64,
        five_hour_logs: &HashMap<String, Vec<LogPoint>>,
    ) -> Vec<PlannerAccount> {
        let state = self.runtime(&profile.id).map(|r| r.state()).unwrap_or_default();
        rows.iter()
            .filter(|r| profile.contains(&r.account_id))
            .map(|r| {
                let is_active = self.is_active(&r.account_id, &profile.id);
                let mut a = planner_account(r, state.availability.get(&r.account_id).copied(), is_active, params, now);
                if is_active {
                    a.five_hour_log = five_hour_logs.get(&r.account_id).cloned().unwrap_or_default();
                }
                a
            })
            .collect()
    }

    /// Runs every profile's auto switch once, Default first, then creation order. Skips a profile
    /// whose folder is missing or whose switch is running. Each sees as busy the active accounts
    /// of the other profiles in use, updated by the decisions before it. `accounts` gives a
    /// profile's candidates (`planner_accounts`), `perform` switches (profile id, account id):
    /// `perform_auto_switch`, plus the Claude Desktop look-ahead after Default's.
    ///
    /// Serial: a call made while one runs waits, then evaluates against the state it left.
    pub fn evaluate_all(
        &self,
        accounts: &dyn Fn(&Profile) -> Vec<PlannerAccount>,
        pick_index: &mut dyn FnMut(usize) -> usize,
        perform: &dyn Fn(&str, &str) -> Result<(), SwitchError>,
    ) {
        if self.config.vaults.is_none() {
            return; // nothing can switch
        }
        let _turn = lock(&self.evaluating);
        // A switch since the last refresh moved a login: read every `.claude.json` again.
        let runtimes: Vec<_> = lock(&self.runtimes).values().cloned().collect();
        runtimes.iter().for_each(|r| r.reload_active_email());
        let now = self.now();
        let mut busy = self.busy_accounts();
        for Profile { id, .. } in self.store.profiles() {
            let Some(runtime) = self.runtime(&id) else { continue };
            if runtime.state().folder_missing || runtime.is_switching() {
                continue;
            }
            let Some(profile) = self.store.profile(&id) else { continue };
            let list = accounts(&profile);
            self.store.update_auto_switch(&id, |s| update_home_baseline(s, &list, now));
            let settings = self.store.profile(&id).map(|p| p.auto_switch).unwrap_or_default();
            let elsewhere: HashSet<String> =
                busy.iter().filter(|(p, _)| **p != id).map(|(_, account)| account.clone()).collect();
            let mut rows = Vec::new();
            let pending =
                runtime.controller().begin(&settings, &list, &elsewhere, now, &mut *pick_index, &mut |r| rows.push(r));
            if let Some(pending) = pending {
                let target = pending.account_id.clone();
                let result = perform(&id, &target);
                if result.is_ok() {
                    busy.insert(id.clone(), target);
                }
                runtime.controller().finish(pending, result, &settings, &mut |r| rows.push(r));
            }
            rows.into_iter().for_each(|r| (self.config.log)(r));
        }
    }

    /// Profile id -> the active account of each profile in use (folder present, a transcript in
    /// the last 30 minutes). Alone, Default has no other profile to avoid: no transcript scans.
    fn busy_accounts(&self) -> HashMap<String, String> {
        let profiles = self.store.profiles();
        if profiles.len() < 2 {
            return HashMap::new();
        }
        let now = self.now();
        profiles
            .into_iter()
            .filter(|p| self.runtime(&p.id).is_some_and(|r| !r.state().folder_missing && r.is_in_use(now)))
            .filter_map(|p| self.active_account_id(&p.id).map(|a| (p.id, a)))
            .collect()
    }

    /// The accounts active in the profiles in use other than `profile_id`.
    pub fn busy_elsewhere(&self, profile_id: &str) -> HashSet<String> {
        self.busy_accounts().into_iter().filter(|(p, _)| p != profile_id).map(|(_, a)| a).collect()
    }

    /// The accounts to fetch every 60 s: each profile's active account while its auto switch is on
    /// and that account is in the warning zone.
    pub fn auto_switch_poll_ids(&self, accounts: &dyn Fn(&Profile) -> Vec<PlannerAccount>) -> HashSet<String> {
        let mut ids = HashSet::new();
        for p in self.store.profiles() {
            if self.runtime(&p.id).is_none_or(|r| r.state().folder_missing) {
                continue;
            }
            let list = accounts(&p);
            if should_fast_poll(&p.auto_switch, &list) {
                ids.extend(list.into_iter().find(|a| a.is_active).map(|a| a.id));
            }
        }
        ids
    }

    /// Auto switch's path: swaps in the target's captured login, then refreshes the profile. Never
    /// opens a browser. `NotCaptured` without a switcher or while another switch runs in it.
    pub fn perform_auto_switch(&self, profile_id: &str, account_id: &str) -> Result<(), SwitchError> {
        let (Some(runtime), Some(target)) = (self.runtime(profile_id), self.account(account_id)) else {
            return Err(SwitchError::NotCaptured);
        };
        let Some(switcher) = runtime.switcher() else { return Err(SwitchError::NotCaptured) };
        let Some(_claim) = runtime.begin_switch() else { return Err(SwitchError::NotCaptured) };
        switcher.switch_to(&switch_account(&target), &self.all_switch_accounts())?;
        self.refresh_profile(profile_id);
        Ok(())
    }

    // ---- Manual switch ----

    /// Claims the profile for a Switch press. `before`: the profile's `planner_accounts`, for the
    /// log row. `None` (nothing happens): unknown ids, no switcher, or another switch is running.
    ///
    /// ```text
    /// let Some(s) = c.begin_manual_switch(&profile_id, &account_id, before) else { return };
    /// if s.needs_sign_in() {
    ///     match sign_in_in_browser(&account) { // cc_oauth flow, email verified
    ///         Ok(entry) => s.store_login(&entry)?,
    ///         Err(message) => return show(s.fail(message)),   // or drop `s` when the user cancelled
    ///     }
    /// }
    /// show(s.switch());
    /// ```
    pub fn begin_manual_switch(
        &self,
        profile_id: &str,
        account_id: &str,
        before: Vec<PlannerAccount>,
    ) -> Option<ManualSwitch<'_>> {
        let sign_in = self.claim(profile_id, account_id)?;
        Some(ManualSwitch { claim: sign_in, before })
    }

    /// Renew Login / Sign In: claims the profile to save a fresh login for `account_id` without
    /// switching. `Err`: the message to show, `None` when it was refused silently (as above).
    pub fn begin_login_renewal(&self, profile_id: &str, account_id: &str) -> Result<LoginRenewal<'_>, Option<String>> {
        // Fresh read: a switch since the last refresh leaves the state stale.
        if let Some(runtime) = self.runtime(profile_id) {
            runtime.reload_active_email();
        }
        if self.is_active(account_id, profile_id) {
            return Err(self.account(account_id).map(|a| renew_active_message(&a)));
        }
        self.claim(profile_id, account_id).map(LoginRenewal).ok_or(None)
    }

    fn claim(&self, profile_id: &str, account_id: &str) -> Option<ManualClaim<'_>> {
        let runtime = self.runtime(profile_id)?;
        runtime.switcher()?;
        let target = self.account(account_id)?;
        self.manual.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst).ok()?;
        // Built before the profile claim, so a refusal frees `manual` again.
        let mut claim =
            ManualClaim { coordinator: self, runtime, profile_id: profile_id.to_string(), target, switch: None };
        claim.switch = Some(claim.runtime.begin_switch()?);
        Some(claim)
    }

    // ---- Queries (the last refresh; no I/O) ----

    /// The profiles whose Claude Code uses the account now, in profile order.
    pub fn active_profiles(&self, account_id: &str) -> Vec<Profile> {
        self.store.profiles().into_iter().filter(|p| self.is_active(account_id, &p.id)).collect()
    }

    /// The profile's `.claude.json` names the account's email, matched case-insensitively against
    /// every account: a non-member signed in there is active too.
    pub fn is_active(&self, account_id: &str, profile_id: &str) -> bool {
        let Some(active) = self.runtime(profile_id).and_then(|r| r.state().active_email) else { return false };
        self.account(account_id).and_then(|a| a.email).is_some_and(|e| e.eq_ignore_ascii_case(&active))
    }

    fn active_account_id(&self, profile_id: &str) -> Option<String> {
        self.accounts().iter().find(|a| self.is_active(&a.id, profile_id)).map(|a| a.id.clone())
    }

    /// Every account active in some profile: the ones whose 5h log `planner_accounts` wants.
    pub fn active_account_ids(&self) -> Vec<String> {
        self.accounts().iter().filter(|a| !self.active_profiles(&a.id).is_empty()).map(|a| a.id.clone()).collect()
    }

    /// What Switch can do for the account in the profile; `None`: no button.
    pub fn availability(&self, account_id: &str, profile_id: &str) -> Option<Availability> {
        self.runtime(profile_id)?.state().availability.get(account_id).copied()
    }

    // ---- Removal ----

    /// The user deleted the account from the app: deletes its vault copy in every profile. Call
    /// it before `accounts_changed`, which would keep the copies when the last account goes (an
    /// empty list is untrusted).
    pub fn forget_account(&self, account_id: &str) {
        let keys: Vec<String> = self.store.profiles().iter().map(|p| vault_key(&p.id, account_id)).collect();
        self.delete_copies(&keys);
    }

    /// Takes the account out of one profile and deletes only that profile's vault copy. Always
    /// allowed; ask `removal_prompt` first.
    pub fn remove_account(&self, account_id: &str, profile_id: &str) {
        self.delete_copies(&[vault_key(profile_id, account_id)]);
        self.store.remove_account(account_id, profile_id);
    }

    /// Deletes the profile and its vault copies. Never touches its folder, its `.claude.json` or
    /// its credentials file.
    pub fn delete_profile(&self, profile_id: &str) -> Result<(), ProfileStoreError> {
        let Some(profile) = self.store.profile(profile_id) else { return Ok(()) };
        self.store.delete(profile_id)?;
        let keys: Vec<String> = profile.account_ids.iter().map(|a| vault_key(profile_id, a)).collect();
        self.delete_copies(&keys);
        // Also deletes the recorded copies of former members.
        self.accounts_changed();
        Ok(())
    }

    /// A key whose delete fails stays recorded, so a later reconcile retries it.
    fn delete_copies(&self, keys: &[String]) {
        let Some(vaults) = &self.config.vaults else { return };
        for key in keys {
            match vaults.delete(key) {
                Ok(()) => self.store.forget_vault_key(key),
                Err(e) => {
                    self.store.record_vault_key(key);
                    eprintln!("[profiles] vault delete failed: {e}");
                }
            }
        }
    }

    /// What to ask before `remove_account`: `None` means remove at once (not the profile's active
    /// account). As of the last refresh; `accounts` as for `evaluate_all`.
    pub fn removal_prompt(
        &self,
        account_id: &str,
        profile_id: &str,
        accounts: &dyn Fn(&Profile) -> Vec<PlannerAccount>,
    ) -> Option<RemovalPrompt> {
        if !self.is_active(account_id, profile_id) {
            return None;
        }
        let profile = self.store.profile(profile_id)?;
        let title = format!("Remove {} from {}?", shown_name(&self.account(account_id)?), profile.name);
        let replacement = planner::replacement_target(
            account_id,
            &accounts(&profile),
            &profile.auto_switch.excluded.iter().cloned().collect(),
            &self.busy_elsewhere(profile_id),
            self.now(),
        );
        let target = replacement.and_then(|r| self.account(&r.id).map(|a| (r, shown_name(&a))));
        Some(match target {
            None => RemovalPrompt {
                title,
                message: "No other account can take over: the others are excluded or need a sign-in. \
                          Claude Code in this folder stays signed in to this account and the profile page will warn."
                    .into(),
                confirm_title: "Remove",
                replacement_id: None,
            },
            Some((r, name)) => RemovalPrompt {
                title,
                message: replacement_message(&r, &name, self.now(), &chrono::Local),
                confirm_title: "Switch and Remove",
                replacement_id: Some(r.id),
            },
        })
    }

    /// Runs the removal the user confirmed in `prompt`. The replacement is computed again: a named
    /// target that changed or vanished removes nothing; a no-replacement prompt still removes
    /// without switching. A named target is switched to first, and the account goes only if that
    /// worked.
    pub fn confirm_removal(
        &self,
        account_id: &str,
        profile_id: &str,
        prompt: &RemovalPrompt,
        accounts: &dyn Fn(&Profile) -> Vec<PlannerAccount>,
    ) -> Removal {
        let Some(profile) = self.store.profile(profile_id) else { return Removal::Removed(None) };
        let mut message = None;
        if let Some(seen) = &prompt.replacement_id {
            if let Some(fresh) = self.removal_prompt(account_id, profile_id, accounts) {
                if fresh.replacement_id.as_ref() != Some(seen) {
                    return Removal::Stopped(REPLACEMENT_GONE_MESSAGE.into());
                }
                let refused = || format!("Could not switch Claude Code in {}. The account was not removed.", profile.name);
                let switched = match self.begin_manual_switch(profile_id, seen, accounts(&profile)) {
                    Some(s) => s.switch(),
                    None => Err(refused()),
                };
                match switched {
                    Ok(m) => message = Some(m),
                    Err(m) => return Removal::Stopped(m),
                }
            }
        }
        self.remove_account(account_id, profile_id);
        Removal::Removed(message)
    }
}

pub const REPLACEMENT_GONE_MESSAGE: &str = "The account to switch to is no longer available. Try again.";

/// The confirmation for removing a profile's active account. `replacement_id`: the member Claude
/// Code there switches to first; `None` leaves it signed in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemovalPrompt {
    pub title: String,
    pub message: String,
    pub confirm_title: &'static str,
    pub replacement_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Removal {
    /// With the switch's message when Claude Code was switched away first.
    Removed(Option<String>),
    /// Nothing was removed; why.
    Stopped(String),
}

fn replacement_message<Tz: TimeZone>(r: &ReplacementTarget, name: &str, now: f64, tz: &Tz) -> String
where
    Tz::Offset: std::fmt::Display,
{
    let mut message = format!("Claude Code in this folder will switch to {name} first.");
    if r.is_used_up {
        message += &match r.resets_at {
            Some(at) => format!(" {name} is used up until {}.", reset_stamp(at, now, tz)),
            None => format!(" {name} is used up or its usage is unknown."),
        };
    }
    message
}

/// "14:02" when the reset is on the day of `now`, else "7 Nov 14:02".
pub fn reset_stamp<Tz: TimeZone>(at: f64, now: f64, tz: &Tz) -> String
where
    Tz::Offset: std::fmt::Display,
{
    let local = |t: f64| tz.timestamp_opt(t as i64, 0).single();
    let Some(date) = local(at) else { return "an unknown time".into() };
    let is_today = local(now).is_some_and(|n| n.date_naive() == date.date_naive());
    date.format(if is_today { "%H:%M" } else { "%-d %b %H:%M" }).to_string()
}

/// One manual action's claims: the profile's switch flag and the app-wide manual one.
struct ManualClaim<'a> {
    coordinator: &'a ProfileCoordinator,
    runtime: Arc<ProfileRuntime>,
    profile_id: String,
    target: Account,
    switch: Option<SwitchClaim>,
}

impl Drop for ManualClaim<'_> {
    fn drop(&mut self) {
        self.switch = None;
        self.coordinator.manual.store(false, Ordering::SeqCst);
    }
}

/// A claimed Switch press (`begin_manual_switch`). Dropping it cancels: nothing is logged.
pub struct ManualSwitch<'a> {
    claim: ManualClaim<'a>,
    before: Vec<PlannerAccount>,
}

impl ManualSwitch<'_> {
    fn availability(&self) -> Option<Availability> {
        self.claim.runtime.state().availability.get(&self.claim.target.id).copied()
    }

    /// No usable vault copy: sign the account in in its browser profile, then `store_login`.
    pub fn needs_sign_in(&self) -> bool {
        matches!(self.availability(), Some(Availability::NotCaptured | Availability::LoginExpired))
    }

    /// Saves the login the browser flow returned as this profile's copy.
    pub fn store_login(&self, entry: &VaultEntry) -> Result<(), String> {
        let c = &self.claim;
        let switcher = c.runtime.switcher().ok_or_else(|| not_saved_message(&c.target))?;
        switcher.store(&c.target.id, entry).map_err(|_| not_saved_message(&c.target))
    }

    /// The sign-in failed: logs a failed manual switch and gives `message` back.
    pub fn fail(self, message: String) -> String {
        self.log(Some(&message));
        message
    }

    fn log(&self, error: Option<&str>) {
        let c = self.claim.coordinator;
        let find = |f: &dyn Fn(&&PlannerAccount) -> bool| self.before.iter().find(f);
        let row = self.claim.runtime.controller().manual_row(
            find(&|a| a.is_active),
            find(&|a| a.id == self.claim.target.id),
            error,
            c.now(),
        );
        (c.config.log)(row);
    }

    /// Switches, holds Claude Code there until the account's 5h reset, logs it and refreshes the
    /// profile. The message to show, either way.
    pub fn switch(self) -> Result<String, String> {
        let (c, target) = (self.claim.coordinator, &self.claim.target);
        let name = shown_name(target);
        // Active, but Claude Code blanked the credential: only /login restores the slot.
        if self.availability() == Some(Availability::NeedsLogin) {
            return Err(self.fail(format!("Claude Code lost the login for {name}. Run /login once with it.")));
        }
        let result = match self.claim.runtime.switcher() {
            Some(s) => s.switch_to(&switch_account(target), &c.all_switch_accounts()),
            None => Err(SwitchError::NotCaptured),
        };
        let result = match result {
            Ok(_) => {
                let usage = self.before.iter().find(|a| a.id == target.id).and_then(|a| a.usage);
                self.claim.runtime.controller().note_manual_switch(&target.id, usage, c.now());
                self.log(None);
                Ok(format!("Claude Code now uses {name}. Running sessions pick it up within about 30 seconds."))
            }
            Err(e) => {
                let message = e.message(&name);
                self.log(Some(&message));
                Err(message)
            }
        };
        c.refresh_profile(&self.claim.profile_id);
        result
    }
}

/// A claimed Renew Login (`begin_login_renewal`). Dropping it cancels.
pub struct LoginRenewal<'a>(ManualClaim<'a>);

impl LoginRenewal<'_> {
    /// Saves the login the browser flow returned, unless Claude Code moved to the account
    /// meanwhile. The message to show, either way.
    pub fn store_login(self, entry: &VaultEntry) -> Result<String, String> {
        let c = &self.0;
        let switcher = c.runtime.switcher().ok_or_else(|| not_saved_message(&c.target))?;
        match switcher.store_if_inactive(&switch_account(&c.target), entry) {
            Ok(true) => {
                c.coordinator.refresh_profile(&c.profile_id);
                let name = shown_name(&c.target);
                Ok(format!("Saved a new Claude Code login for {name}. Claude Code was not switched."))
            }
            Ok(false) => Err(renew_active_message(&c.target)),
            Err(_) => Err(not_saved_message(&c.target)),
        }
    }
}

fn renew_active_message(a: &Account) -> String {
    format!(
        "{} is the account Claude Code uses now. Run /login in Claude Code with it to renew its login.",
        shown_name(a)
    )
}

fn not_saved_message(a: &Account) -> String {
    format!("Could not save the new Claude Code login for {}.", shown_name(a))
}

fn shown_name(a: &Account) -> String {
    a.email.clone().unwrap_or_else(|| a.name.clone())
}

fn switch_account(a: &Account) -> SwitchAccount {
    SwitchAccount { id: a.id.clone(), email: a.email.clone() }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
#[path = "coordinator_tests.rs"]
mod tests;
