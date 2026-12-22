//! One profile's live Claude Code state (port of macOS `ProfileRuntime`): its switcher, its auto
//! switch controller, and what the last refresh found. `ProfileCoordinator` builds one per profile.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use super::vault::ChainIndex;
use super::{activity, Profile};
use crate::auto_switch_controller::AutoSwitchController;
use crate::cc_switch::files::{CredentialSlot, FileSlot};
use crate::cc_switch::switcher::{Availability, Capture, SwitchAccount, Switcher};
use crate::config_dir::ClaudeEnv;

/// What the last refresh found.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RuntimeState {
    /// The email the profile's `.claude.json` names; `None` when the folder is missing.
    pub active_email: Option<String>,
    /// Member accounts only; empty while the folder is missing or there is no switcher.
    pub availability: HashMap<String, Availability>,
    /// Members' login deadlines, Unix seconds (`login_expiry`).
    pub login_deadlines: HashMap<String, f64>,
    /// The profile's folder does not exist: capture and Switch are off for it.
    pub folder_missing: bool,
    /// The profile the folder's login was copied from; the capture was not saved.
    pub copied_chain_from: Option<String>,
}

pub struct ProfileRuntime {
    profile_id: String,
    config_dir: Option<String>,
    env: ClaudeEnv,
    /// `None` in dev runs, which must never touch Claude Code's files.
    switcher: Option<Switcher>,
    chains: Option<Arc<ChainIndex>>,
    controller: Mutex<AutoSwitchController>,
    state: Mutex<RuntimeState>,
    switching: AtomicBool,
}

/// One switch's claim on its profile; dropping it (also while a panic unwinds) ends it.
pub struct SwitchClaim(Arc<ProfileRuntime>);

impl Drop for SwitchClaim {
    fn drop(&mut self) {
        self.0.switching.store(false, Ordering::SeqCst);
    }
}

impl ProfileRuntime {
    pub(crate) fn new(
        profile: &Profile,
        env: ClaudeEnv,
        switcher: Option<Switcher>,
        chains: Option<Arc<ChainIndex>>,
    ) -> Self {
        ProfileRuntime {
            profile_id: profile.id.clone(),
            config_dir: profile.config_dir.clone(),
            env,
            switcher,
            chains,
            controller: Mutex::new(AutoSwitchController::new((!profile.is_default()).then(|| profile.id.clone()))),
            state: Mutex::default(),
            switching: AtomicBool::new(false),
        }
    }

    pub fn state(&self) -> RuntimeState {
        self.lock_state().clone()
    }

    fn lock_state(&self) -> MutexGuard<'_, RuntimeState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The profile's lock, hold and last event. Never held while a switch runs.
    pub fn controller(&self) -> MutexGuard<'_, AutoSwitchController> {
        self.controller.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn switcher(&self) -> Option<&Switcher> {
        self.switcher.as_ref()
    }

    /// A switch (manual or auto) runs in this profile.
    pub fn is_switching(&self) -> bool {
        self.switching.load(Ordering::SeqCst)
    }

    /// Claims the profile for one switch; `None` while another runs.
    pub(crate) fn begin_switch(self: &Arc<Self>) -> Option<SwitchClaim> {
        self.switching
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .ok()
            .map(|_| SwitchClaim(self.clone()))
    }

    /// A Claude Code session wrote a transcript in this profile within the last 30 minutes.
    pub(crate) fn is_in_use(&self, now: f64) -> bool {
        activity::is_in_use(&self.env.projects_dir(self.config_dir.as_deref()), now)
    }

    fn is_missing(&self) -> bool {
        self.config_dir.as_ref().is_some_and(|d| !std::path::Path::new(d).is_dir())
    }

    fn read_active_email(&self) -> Option<String> {
        let text = std::fs::read_to_string(self.env.claude_json_path(self.config_dir.as_deref())).ok()?;
        crate::claude_code::active_email_from(&text)
    }

    /// Re-reads only the active email (one file read), for a decision that must not rely on the
    /// last refresh.
    pub(crate) fn reload_active_email(&self) {
        let email = if self.is_missing() { None } else { self.read_active_email() };
        self.lock_state().active_email = email;
    }

    /// Captures the active login (only for `members`), then recomputes availability, deadlines
    /// and the warnings. File and DPAPI I/O; a failed capture only logs.
    pub(crate) fn refresh(&self, members: &[SwitchAccount]) {
        let mut found = RuntimeState { folder_missing: self.is_missing(), ..Default::default() };
        if !found.folder_missing {
            found.active_email = self.read_active_email();
            if let Some(switcher) = &self.switcher {
                match switcher.capture(members) {
                    Ok(Capture::CopiedChain(id)) => found.copied_chain_from = self.copied_from(&id),
                    Ok(_) => {}
                    Err(e) => eprintln!("[profiles] capture failed for {}: {e:?}", self.profile_id),
                }
                let state = switcher.switch_state(members);
                (found.availability, found.login_deadlines) = (state.availability, state.deadlines);
            }
        }
        *self.lock_state() = found;
    }

    /// The other profile whose vault copy of `account_id` holds this folder's refresh token.
    fn copied_from(&self, account_id: &str) -> Option<String> {
        let slot = FileSlot { path: self.env.credentials_path(self.config_dir.as_deref()) };
        let oauth = slot.read_oauth().ok()??;
        self.chains.as_ref()?.owner(account_id, &oauth.refresh_token, &self.profile_id)
    }
}
