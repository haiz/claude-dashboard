//! Claude Code profiles: one config directory (`CLAUDE_CONFIG_DIR`) plus the accounts the app may
//! put in it (port of macOS `Services/Profiles`). Rules: `contract/profiles.md`, Windows paths and
//! vault files in its "Profiles on Windows" section.
//!
//! ```text
//! let store = Arc::new(ProfileStore::open());
//! let c = ProfileCoordinator::new(store, CoordinatorConfig::live(log));
//! // on every refresh, on a worker thread:
//! c.refresh_switch_state();
//! c.evaluate_all(&|p| c.planner_accounts(p, &rows, &params, now, &logs), &mut pick, &|p, a| c.perform_auto_switch(p, a));
//! ```

pub mod activity;
pub mod add_form;
pub mod coordinator;
pub mod model;
pub mod runtime;
pub mod scanner;
pub mod store;
pub mod vault;
pub mod view;
pub mod warning;

pub use model::{Profile, ProfileAutoSwitchSettings, DEFAULT_PROFILE_ID};
