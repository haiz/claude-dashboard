//! The app's Claude Code profiles: the one `ProfileCoordinator`, and what a card shows about
//! Claude Code in a place (macOS `ProfileCoordinator` as `DashboardViewModel` uses it).
//!
//! ```text
//! profiles::init(!dev_run());                                // once, at launch
//! let c = profiles::get();
//! let on_page = profiles::card_info(&row, Some(&profile_id)); // that profile's bolt, Switch, marks
//! let general = profiles::card_info(&row, None);              // chips and a Switch menu
//! ```

use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

use claude_dashboard_core::auto_switch::Account as PlannerAccount;
use claude_dashboard_core::auto_switch_controller::{log_points, NEAR_RESET_LOG_ROWS};
use claude_dashboard_core::auto_switch_log::{AutoSwitchLogStore, LogRow};
use claude_dashboard_core::config_dir::ClaudeEnv;
use claude_dashboard_core::model::Account;
use claude_dashboard_core::profiles::coordinator::{CoordinatorConfig, ProfileCoordinator};
use claude_dashboard_core::profiles::store::ProfileStore;
use claude_dashboard_core::profiles::view::SwitchTarget;
use claude_dashboard_core::profiles::warning::{expiring_ids, login_warning, LoginButton};
use claude_dashboard_core::profiles::{Profile, DEFAULT_PROFILE_ID};
use claude_dashboard_core::rows::DisplayRow;
use claude_dashboard_core::store::UsageLogStore;

static COORDINATOR: OnceLock<ProfileCoordinator> = OnceLock::new();

/// Call once at launch. A dev run gets a sandbox: fake Claude Code folders in the temp
/// directory, so no real login is ever read or written.
pub fn init(live: bool) {
    let _ = COORDINATOR.set(if live { open_live() } else { sandbox() });
}

pub fn get() -> &'static ProfileCoordinator {
    COORDINATOR.get_or_init(nothing)
}

fn open_live() -> ProfileCoordinator {
    ProfileCoordinator::new(Arc::new(ProfileStore::open()), CoordinatorConfig::live(Box::new(log_row)))
}

fn log_row(row: LogRow) {
    if let Ok(log) = AutoSwitchLogStore::open() {
        log.insert_with_ids(&row.entry, &row.ids);
    }
}

/// Before `init` (unit tests): one empty profile in memory, and nothing can switch.
fn nothing() -> ProfileCoordinator {
    let config = CoordinatorConfig::without_switching(Box::new(|| Some(Vec::new())), Box::new(|_| {}));
    ProfileCoordinator::new(Arc::new(ProfileStore::in_memory(ClaudeEnv::new(""), Vec::new())), config)
}

/// Dev runs: `app::fake_rows`' accounts, signed in as bob in Default and as alice in "Pipeline",
/// under a temp folder made anew at each launch. Real switching code runs, on fake files only.
fn sandbox() -> ProfileCoordinator {
    use claude_dashboard_core::cc_switch::files::Vault;
    use claude_dashboard_core::cc_switch::model::{OAuthCredential, VaultEntry};
    use claude_dashboard_core::profiles::vault::ProfileVaults;

    fn plain(bytes: &[u8]) -> Option<Vec<u8>> {
        Some(bytes.to_vec())
    }
    let now = crate::app::unix_now();
    let accounts = fake_accounts(now);
    let id = |name: &str| accounts.iter().find(|a| a.name == name).map(|a| a.id.clone()).unwrap_or_default();
    let root = std::env::temp_dir().join(format!("claude-dashboard-dev-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let home = root.join("home");
    let login = |name: &str, chain: &str, days: f64| {
        let ms = |days: f64| ((now + days * 86_400.0) * 1000.0) as i64;
        let oauth = OAuthCredential::from_value(&serde_json::json!({
            "accessToken": "dev", "refreshToken": format!("dev-{chain}-{name}"),
            "expiresAt": ms(0.3), "refreshTokenExpiresAt": ms(days),
        }));
        let account = serde_json::json!({"emailAddress": format!("{name}@example.com"), "accountUuid": name});
        oauth.map(|oauth| VaultEntry { oauth, oauth_account: account.to_string() })
    };
    let env = ClaudeEnv::new(&home.to_string_lossy());
    let pipeline = home.join(".claude-pipeline").to_string_lossy().into_owned();
    for (dir, name) in [(None, "bob"), (Some(pipeline.as_str()), "alice")] {
        let Some(e) = login(name, dir.unwrap_or("default"), 25.0) else { continue };
        let (credentials, claude_json) = (env.credentials_path(dir), env.claude_json_path(dir));
        for p in [&credentials, &claude_json] {
            let _ = p.parent().map(std::fs::create_dir_all);
        }
        let _ = std::fs::write(credentials, serde_json::json!({"claudeAiOauth": e.oauth.value()}).to_string());
        let identity = serde_json::json!({"oauthAccount": {"emailAddress": format!("{name}@example.com"), "accountUuid": name}});
        let _ = std::fs::write(claude_json, identity.to_string());
    }
    let _ = std::fs::create_dir_all(home.join(".claude-work"));
    let _ = std::fs::write(home.join(".claude-work").join(".claude.json"), "{}");

    let vaults = ProfileVaults::new(root.join("vault"), plain, plain);
    let dave = id("dave");
    let members: Vec<String> = accounts.iter().map(|a| a.id.clone()).collect();
    let store = ProfileStore::in_memory(env, members);
    if let Ok(p) = store.add("Pipeline", &pipeline) {
        store.add_accounts(&[id("alice"), id("bob"), id("carol")], &p.id);
        for (name, days) in [("bob", 3.5), ("carol", 20.0)] {
            if let Some(e) = login(name, "pipeline", days) {
                let _ = vaults.vault(&p.id).save(&id(name), &e);
            }
        }
    }
    if let Some(e) = login("alice", "vault", 4.2) {
        let _ = vaults.vault(DEFAULT_PROFILE_ID).save(&id("alice"), &e);
    }
    let config = CoordinatorConfig {
        vaults: Some(vaults),
        ..CoordinatorConfig::without_switching(Box::new(move || Some(accounts.clone())), Box::new(|_| {}))
    };
    let c = ProfileCoordinator::new(Arc::new(store), config);
    c.refresh_switch_state();
    c.remove_account(&dave, DEFAULT_PROFILE_ID); // in no profile
    c
}

fn fake_accounts(now: f64) -> Vec<Account> {
    crate::app::fake_rows(now)
        .rows
        .iter()
        .filter_map(|r| {
            // carol: a pasted key, so its sign-in asks for a browser profile.
            let (path, source) = if r.name == "carol" { ("", "manual") } else { ("Default", "browser") };
            let json = serde_json::json!({
                "id": r.account_id, "name": r.name, "email": r.email, "chromeProfilePath": path, "source": source,
                "plan": "Pro", "status": "active",
            });
            Account::from_json_object(&json.to_string()).ok()
        })
        .collect()
}

/// The 5h logs auto switch reads near a reset: the newest rows of each account active somewhere.
/// No time limit: equal values are not logged again, so the newest row may be hours old.
pub fn five_hour_logs(now: f64) -> HashMap<String, Vec<claude_dashboard_core::auto_switch::LogPoint>> {
    let Ok(log) = UsageLogStore::open() else { return HashMap::new() };
    get().active_account_ids().into_iter().map(|id| {
        let points = log_points(&log.series_before(&id, 0, now + 1.0, NEAR_RESET_LOG_ROWS));
        (id, points)
    }).collect()
}

/// The profile's members as auto switch and the Switch Log see them.
pub fn planner_accounts(profile: &Profile, rows: &[DisplayRow], now: f64) -> Vec<PlannerAccount> {
    let params = claude_dashboard_core::critical::parameters_from(
        &claude_dashboard_core::settings::load(),
        crate::ratio::current().x,
    );
    get().planner_accounts(profile, rows, &params, now, &HashMap::new())
}

/// What one account's card shows about Claude Code in one place.
#[derive(Debug, Clone, Default)]
pub struct CardInfo {
    /// The profile the card's buttons act on: the place's own, on the general dashboard the
    /// only profile the account can be switched in, else Default.
    pub profile_id: String,
    /// The green dot: Claude Code in this profile uses the account.
    pub active: bool,
    /// General dashboard, in place of the dot: names of the profiles that use the account.
    pub chips: Vec<String>,
    pub in_no_profile: bool,
    /// Why auto switch cannot move here; none for an excluded account.
    pub login_warning: Option<&'static str>,
    pub is_excluded: bool,
    /// The read-only `nosign` marker's tooltip.
    pub excluded_note: Option<String>,
    /// The bolt, and whether it is ticked.
    pub home: Option<bool>,
    pub switch_help: Option<String>,
    /// General dashboard, two or more: Switch is a menu over them.
    pub targets: Vec<SwitchTarget>,
}

/// `profile_id`: the profile whose card this is (its page, the flyout, the account page's
/// Default); `None` on the general dashboard.
pub fn card_info(row: &DisplayRow, profile_id: Option<&str>) -> CardInfo {
    let c = get();
    let id = row.account_id.as_str();
    let mut targets = if profile_id.is_none() { c.switch_targets(id) } else { Vec::new() };
    let single = (targets.len() == 1).then(|| targets.remove(0));
    // The bolt and the exclusion that hides the warning are Default's on the general dashboard.
    let own = profile_id.unwrap_or(DEFAULT_PROFILE_ID);
    let Some(profile) = c.store().profile(own) else { return CardInfo::default() };
    let is_excluded = profile.auto_switch.excluded.contains(id);
    let availability = match profile_id {
        Some(p) => c.availability(id, p),
        None => single.as_ref().map(|t| t.availability),
    };
    let excluded_note = match profile_id {
        Some(_) => is_excluded.then(|| "Excluded from Auto Switch in this profile".to_string()),
        None => {
            let names: Vec<String> = c.excluded_profiles(id).into_iter().map(|p| p.name).collect();
            (!names.is_empty()).then(|| format!("Excluded from Auto Switch in: {}", names.join(", ")))
        }
    };
    CardInfo {
        profile_id: single.as_ref().map_or(own.to_string(), |t| t.profile_id.clone()),
        active: profile_id.is_some_and(|p| c.is_active(id, p)),
        chips: if profile_id.is_none() { c.active_profiles(id).into_iter().map(|p| p.name).collect() } else { Vec::new() },
        in_no_profile: profile_id.is_none() && c.is_in_no_profile(id),
        login_warning: availability.filter(|_| !is_excluded).and_then(login_warning),
        is_excluded,
        excluded_note,
        home: c
            .shows_home_control(row, &profile)
            .then(|| profile.auto_switch.priority_account_id.as_deref() == Some(id)),
        switch_help: match single {
            Some(t) => Some(t.button_help()),
            None => availability.and_then(|a| a.help()).map(str::to_string),
        },
        targets,
    }
}

/// The account page's Sign In / Renew Login button, for Default.
pub fn login_button(id: &str, rows: &[DisplayRow], now: f64) -> Option<LoginButton> {
    let c = get();
    let warnings = c.profile_warnings(DEFAULT_PROFILE_ID, rows, now);
    LoginButton::make(c.availability(id, DEFAULT_PROFILE_ID), expiring_ids(&warnings).contains(id))
}

/// A real name or email as the screens show it: itself, or a made-up address in a demo run
/// (macOS `DemoNames.shown`). Display only.
pub fn shown(text: &str) -> String {
    use claude_dashboard_core::demo_names;
    if !demo_names::is_enabled() {
        return text.to_string();
    }
    demo_names::mask(text, &demo_names::table(&get().accounts()))
}

/// `C:\Users\me\.claude-work` as `~\.claude-work`; Default's folder is `~\.claude`.
pub fn short_path(profile: &Profile) -> String {
    match &profile.config_dir {
        None => "~\\.claude".to_string(),
        Some(dir) => short_folder(dir),
    }
}

pub fn short_folder(path: &str) -> String {
    let home = get().store().env().home.clone();
    let rest = (!home.is_empty() && path.to_lowercase().starts_with(&home.to_lowercase())).then(|| &path[home.len()..]);
    match rest {
        Some(rest) if rest.is_empty() || rest.starts_with('\\') => format!("~{rest}"),
        _ => path.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sandbox_shows_every_card_state() {
        let c = sandbox();
        let ids = |name: &str| fake_accounts(1e9).into_iter().find(|a| a.name == name).unwrap().id;
        assert_eq!(c.store().profiles().len(), 2);
        let pipeline = c.store().profiles()[1].id.clone();
        assert!(c.is_active(&ids("bob"), DEFAULT_PROFILE_ID));
        assert!(c.is_active(&ids("alice"), &pipeline));
        assert_eq!(c.switch_targets(&ids("carol")).len(), 2);
        assert!(c.is_in_no_profile(&ids("dave")));
    }
}
