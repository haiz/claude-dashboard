//! Per-kind re-sync: a port of macOS `DashboardViewModel.resyncCore`, plus the
//! Windows account kinds (see `claude_dashboard_core::account_kind`).
//!
//! * Scanned: re-read the key from the stored browser profile, stop if the
//!   profile now holds a different Claude account, otherwise save the key and
//!   re-resolve the org.
//! * Extension: nothing to read; the caller nudges a refresh.
//! * Pasted key: nothing to read; the caller opens the sheet to paste a new one.
//!
//! All I/O that is not the account store goes through [`ResyncEnv`], so tests
//! touch no browser and no network.

use claude_dashboard_core::account_kind::{kind_of, AccountKind};
use claude_dashboard_core::api::{self, ParsedAccount};
use claude_dashboard_core::extension_sources;
use claude_dashboard_core::identity::resolve_org_id;
use claude_dashboard_core::model::{AccountStatus, Browser};
use claude_dashboard_core::plan::{parse_orgs, refreshed_plan_for};
use claude_dashboard_core::scan::{read_profile_session_key, ResyncReadError};
use claude_dashboard_core::store;
use std::path::PathBuf;

use crate::cc_login::{browser_command, install_roots};

#[derive(Debug, Clone, PartialEq)]
pub enum ResyncOutcome {
    /// A scanned account got a fresh key from its profile.
    Updated,
    /// An extension-fed account: nothing was read; the caller refreshes usage.
    Refreshed,
    Failed(String),
    /// The profile has no live claude.ai session (no cookie, or one claude.ai rejects):
    /// only signing in again there fixes it. A single Re-sync opens that profile at
    /// [`LOGIN_URL`] (macOS `LoginPage`); Re-sync All only shows `reason`.
    NeedsLogin { reason: String, browser: Browser, profile_dir: String, profile: String },
    /// A pasted key: there is nowhere to read a new one from. A single Re-sync opens the Add
    /// Account sheet on "Paste a key"; Re-sync All only shows this reason.
    NeedsKey(String),
}

impl ResyncOutcome {
    /// The card's error text, for any outcome that did not leave the account ready.
    pub fn failure_message(&self) -> Option<&str> {
        match self {
            ResyncOutcome::Failed(m) | ResyncOutcome::NeedsKey(m) | ResyncOutcome::NeedsLogin { reason: m, .. } => Some(m),
            ResyncOutcome::Updated | ResyncOutcome::Refreshed => None,
        }
    }
}

pub const LOGIN_URL: &str = "https://claude.ai/login";

/// The exe and arguments that open [`LOGIN_URL`] in `browser`'s `profile_dir`, looking
/// under `roots`. `None` when the browser is not there (or is Arc): unlike the usage page
/// there is no default-browser fallback, since signing in elsewhere gives this profile
/// no session.
pub fn login_command(browser: &Browser, profile_dir: &str, roots: &[PathBuf]) -> Option<(PathBuf, Vec<String>)> {
    browser_command(browser, Some(profile_dir), LOGIN_URL, roots)
}

/// Launches the login page; false when nothing was opened.
pub fn open_login_page(browser: &Browser, profile_dir: &str) -> bool {
    login_command(browser, profile_dir, &install_roots())
        .is_some_and(|(exe, args)| std::process::Command::new(exe).args(args).spawn().is_ok())
}

/// The card's text once the login page is open (macOS `openLoginPage`).
pub fn opened_message(browser: &Browser, profile: &str) -> String {
    format!(
        "Opened {} Browser profile \"{profile}\" on claude.ai. Log in there, then press Re-sync.",
        browser.display_name()
    )
}

/// The card's text when claude.ai rejects the key a Re-sync read.
fn rejected_message(browser: &Browser, profile: &str) -> String {
    format!(
        "Re-sync read a session key, but claude.ai rejected it. \
         Log in to claude.ai again in {} Browser profile \"{profile}\", then re-sync.",
        browser.display_name()
    )
}

/// What the card of `account_id`, just re-synced, says if the refresh that follows still finds its
/// session rejected (macOS `reportRejectedKeys`). `None` for an account no profile is read for.
pub fn rejected_after_refresh(account_id: &str) -> Option<String> {
    let account = store::load_accounts().ok()?.into_iter().find(|a| a.id == account_id)?;
    let sources = extension_sources::load(&extension_sources::sources_path()).unwrap_or_default();
    match kind_of(&account, &sources) {
        AccountKind::Scanned { browser, profile, .. } => Some(rejected_message(&browser, &profile)),
        AccountKind::Extension { .. } | AccountKind::PastedKey => None,
    }
}

/// Why `/api/account` gave no identity for a freshly read key.
#[derive(Debug, Clone, PartialEq)]
pub enum AccountFetchError {
    /// HTTP 401/403: claude.ai revoked this cookie (the profile is logged out).
    Rejected,
    /// Network, timeout, or an unreadable body: says nothing about the key.
    Other(String),
}

pub trait ResyncEnv {
    /// The profile's sessionKey and its `lastActiveOrg` cookie, if any.
    fn read_key(
        &self,
        b: Browser,
        profile: &str,
    ) -> Result<(String, Option<String>), ResyncReadError>;
    fn fetch_account(&self, key: &str) -> Result<ParsedAccount, AccountFetchError>;
    /// The raw `/api/organizations` body.
    fn fetch_orgs(&self, key: &str) -> Result<String, String>;
}

pub struct RealResyncEnv;

impl ResyncEnv for RealResyncEnv {
    fn read_key(
        &self,
        b: Browser,
        profile: &str,
    ) -> Result<(String, Option<String>), ResyncReadError> {
        read_profile_session_key(b, profile)
    }
    fn fetch_account(&self, key: &str) -> Result<ParsedAccount, AccountFetchError> {
        let body = api::fetch_account(key).map_err(|e| match e {
            api::ApiError::HttpError(401 | 403) => AccountFetchError::Rejected,
            e => AccountFetchError::Other(e.to_string()),
        })?;
        api::parse_account(&body)
            .ok_or_else(|| AccountFetchError::Other("could not identify this session".to_string()))
    }
    fn fetch_orgs(&self, key: &str) -> Result<String, String> {
        api::fetch_organizations(key).map_err(|e| e.to_string())
    }
}

/// Why Re-sync refused the profile's session: it belongs to another Claude account.
/// Names both accounts when known and the two ways out. Same text as macOS
/// `DashboardViewModel.differentAccountMessage`.
///
/// `different_account_message("Google Chrome", "Work", Some("b@x.com"), Some("a@x.com"))` is
/// "Re-sync stopped. Google Chrome Browser profile \"Work\" is now signed in as b@x.com. Sign it back
/// in as a@x.com, or remove this account and add b@x.com from Settings > Accounts."
pub fn different_account_message(
    browser: &str,
    profile: &str,
    signed_in: Option<&str>,
    expected: Option<&str>,
) -> String {
    let who = signed_in.map_or("to a different Claude account".to_string(), |e| format!("as {e}"));
    let back = expected.map_or("Sign it back in to this account".to_string(), |e| {
        format!("Sign it back in as {e}")
    });
    let add = signed_in.map_or("add that account".to_string(), |e| format!("add {e}"));
    format!(
        "Re-sync stopped. {browser} Browser profile \"{profile}\" is now signed in {who}. \
         {back}, or remove this account and {add} from Settings > Accounts."
    )
}

fn failed(msg: &str) -> ResyncOutcome {
    ResyncOutcome::Failed(msg.to_string())
}

/// Re-syncs one account according to its kind.
pub fn resync(account_id: &str, env: &dyn ResyncEnv) -> ResyncOutcome {
    let accounts = match store::load_accounts() {
        Ok(a) => a,
        Err(e) => return ResyncOutcome::Failed(format!("Re-sync failed. {e}")),
    };
    let Some(account) = accounts.iter().find(|a| a.id == account_id) else {
        return failed("Re-sync failed. This account no longer exists.");
    };
    let sources = extension_sources::load(&extension_sources::sources_path()).unwrap_or_default();

    let (browser, profile) = match kind_of(account, &sources) {
        AccountKind::Extension { .. } => return ResyncOutcome::Refreshed,
        AccountKind::PastedKey => {
            return ResyncOutcome::NeedsKey(
                "This account's session key was pasted by hand. Paste a new one to re-sync it.".to_string(),
            )
        }
        AccountKind::Scanned { browser, profile, .. } => (browser, profile),
    };

    let (key, cookie_org) =
        match env.read_key(account.browser.clone(), &account.chrome_profile_path) {
            Ok(k) => k,
            Err(ResyncReadError::AppBound) => {
                return ResyncOutcome::Failed(format!(
                    "Re-sync failed. {} protects this profile's cookies (app-bound encryption). \
                 Use the browser extension for this account instead.",
                    browser.display_name()
                ))
            }
            Err(ResyncReadError::NoSession) => {
                return ResyncOutcome::NeedsLogin {
                    reason: format!(
                        "Re-sync failed. Open {} Browser profile \"{}\" and login to claude.ai first.",
                        browser.display_name(),
                        profile
                    ),
                    browser,
                    profile_dir: account.chrome_profile_path.clone(),
                    profile,
                }
            }
        };

    // Who the profile is signed in as now. An unreachable endpoint is not fatal:
    // the new key is still worth saving, and `Active` is what lets the next refresh
    // retry. A rejected key is: saving it would only expire again on that refresh,
    // with no message left on the card (macOS reports the same text after its refresh).
    let info = match env.fetch_account(&key) {
        Ok(info) => Some(info),
        Err(AccountFetchError::Rejected) => {
            return ResyncOutcome::NeedsLogin {
                reason: rejected_message(&browser, &profile),
                browser,
                profile_dir: account.chrome_profile_path.clone(),
                profile,
            }
        }
        Err(AccountFetchError::Other(_)) => None,
    };
    if let (Some(info), Some(stored)) = (&info, &account.account_uuid) {
        if &info.uuid != stored {
            return ResyncOutcome::Failed(different_account_message(
                browser.display_name(),
                &profile,
                info.email.as_deref(),
                account.email.as_deref(),
            ));
        }
    }
    // Plan hint only; a failed fetch just leaves the plan as it is.
    let orgs = env
        .fetch_orgs(&key)
        .map(|b| parse_orgs(&b))
        .unwrap_or_default();

    let _lock = match store::lock_store() {
        Ok(l) => l,
        Err(e) => return ResyncOutcome::Failed(format!("Re-sync failed. {e}")),
    };
    // Reload under the lock: another writer may have changed the list while we
    // were on the network.
    let (mut accounts, _) = match store::load_accounts_for_write() {
        Ok(v) => v,
        Err(e) => return ResyncOutcome::Failed(format!("Re-sync failed. {e}")),
    };
    let Some(target) = accounts.iter_mut().find(|a| a.id == account_id) else {
        return failed("Re-sync failed. This account no longer exists.");
    };

    target.session_key = Some(store::encrypt_session_key(&key));
    target.status = AccountStatus::Active;

    // The org follows the org-selection rule, never a raw cookie: without a usable
    // one the stored org stays, as long as the account still chats in it.
    // When /api/account was unreachable the stored org is untouched.
    let mut org_unresolved = false;
    if let Some(info) = &info {
        if target.account_uuid.is_none() {
            target.account_uuid = Some(info.uuid.clone());
        }
        if target.email.is_none() {
            target.email = info.email.clone();
        }
        match resolve_org_id(cookie_org.as_deref(), target.org_id.as_deref(), &info.memberships) {
            Some(org) => target.org_id = Some(org),
            None => org_unresolved = true,
        }
    }
    if let Some(plan) = refreshed_plan_for(target, &orgs) {
        target.plan = plan;
    }
    if let Err(e) = store::save_accounts(&accounts) {
        return ResyncOutcome::Failed(format!("Re-sync failed. {e}"));
    }
    if org_unresolved {
        return failed("Re-sync incomplete. This account has no organization with chat access.");
    }
    ResyncOutcome::Updated
}

/// Re-syncs every id in order. `progress(done, total)` is called after each account
/// finishes; `total` counts every account, as macOS `resyncAll` does.
pub fn resync_all(
    ids: &[String],
    env: &dyn ResyncEnv,
    progress: &dyn Fn(usize, usize),
) -> Vec<(String, ResyncOutcome)> {
    let mut out = Vec::with_capacity(ids.len());
    for (i, id) in ids.iter().enumerate() {
        out.push((id.clone(), resync(id, env)));
        progress(i + 1, ids.len());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use claude_dashboard_core::identity::OrgMembership;
    use claude_dashboard_core::model::{Account, AccountPlan, AccountSource};
    use std::cell::RefCell;

    struct Fake {
        key: Result<String, ResyncReadError>,
        cookie_org: Option<String>,
        account: Result<ParsedAccount, AccountFetchError>,
        read_calls: RefCell<Vec<(String, String)>>,
    }

    impl ResyncEnv for Fake {
        fn read_key(
            &self,
            b: Browser,
            profile: &str,
        ) -> Result<(String, Option<String>), ResyncReadError> {
            self.read_calls
                .borrow_mut()
                .push((b.display_name().to_string(), profile.to_string()));
            self.key.clone().map(|k| (k, self.cookie_org.clone()))
        }
        fn fetch_account(&self, _key: &str) -> Result<ParsedAccount, AccountFetchError> {
            self.account.clone()
        }
        fn fetch_orgs(&self, _key: &str) -> Result<String, String> {
            Err("offline".into())
        }
    }

    fn fake(key: Result<&str, ResyncReadError>, uuid: &str) -> Fake {
        Fake {
            key: key.map(String::from),
            cookie_org: None,
            account: Ok(ParsedAccount {
                uuid: uuid.into(),
                email: Some("a@b.c".into()),
                memberships: ["org-new", "org-cookie", "org-stored"]
                    .iter()
                    .map(|u| OrgMembership {
                        uuid: u.to_string(),
                        name: "Org".into(),
                        capabilities: vec!["chat".into()],
                    })
                    .collect(),
            }),
            read_calls: RefCell::new(Vec::new()),
        }
    }

    fn account(id: &str, source: AccountSource) -> Account {
        Account {
            id: id.into(),
            name: id.into(),
            email: None,
            chrome_profile_path: if source == AccountSource::Browser {
                "Profile 2".into()
            } else {
                String::new()
            },
            chrome_profile_name: None,
            org_id: Some("org-old".into()),
            account_uuid: Some("uuid-1".into()),
            session_key: Some(store::encrypt_session_key("sk-old")),
            browser: Browser::Edge,
            plan: AccountPlan::Pro,
            last_synced: None,
            status: AccountStatus::Expired,
            is_pinned: false,
            source,
        }
    }

    /// Points APPDATA at a tempdir and seeds the store.
    fn setup(accounts: &[Account], bind: &[(&str, &str)]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        std::env::set_var("APPDATA", dir.path());
        std::env::set_var("LOCALAPPDATA", dir.path());
        store::save_accounts(accounts).unwrap();
        if !bind.is_empty() {
            let mut s = extension_sources::ExtensionSources::default();
            for (i, (acct, browser)) in bind.iter().enumerate() {
                s.bind(&format!("inst{i}"), acct, browser);
            }
            extension_sources::save(&extension_sources::sources_path(), &s).unwrap();
        }
        dir
    }

    fn stored(id: &str) -> Account {
        store::load_accounts()
            .unwrap()
            .into_iter()
            .find(|a| a.id == id)
            .unwrap()
    }

    #[test]
    fn scanned_same_account_updates_key_and_org() {
        let _g = crate::testenv::lock();
        let _d = setup(&[account("s", AccountSource::Browser)], &[]);
        let env = fake(Ok("sk-new"), "uuid-1");
        assert_eq!(resync("s", &env), ResyncOutcome::Updated);
        let a = stored("s");
        assert_eq!(
            store::decrypt_session_key(a.session_key.as_deref().unwrap()).as_deref(),
            Some("sk-new")
        );
        assert_eq!(a.org_id.as_deref(), Some("org-new"));
        assert_eq!(a.status, AccountStatus::Active);
        assert_eq!(
            env.read_calls.borrow()[0],
            ("Microsoft Edge".to_string(), "Profile 2".to_string())
        );
    }

    #[test]
    fn cookie_org_wins_over_stored_org_and_stored_is_the_fallback() {
        let _g = crate::testenv::lock();
        let mut a = account("s", AccountSource::Browser);
        a.org_id = Some("org-stored".into());
        let _d = setup(&[a], &[]);

        let mut env = fake(Ok("sk-new"), "uuid-1");
        env.cookie_org = Some("org-cookie".into());
        assert_eq!(resync("s", &env), ResyncOutcome::Updated);
        assert_eq!(stored("s").org_id.as_deref(), Some("org-cookie"));

        // No cookie org: the stored org is the preference.
        let mut a = stored("s");
        a.org_id = Some("org-stored".into());
        store::save_accounts(&[a]).unwrap();
        let env = fake(Ok("sk-new"), "uuid-1");
        assert_eq!(resync("s", &env), ResyncOutcome::Updated);
        assert_eq!(stored("s").org_id.as_deref(), Some("org-stored"));
    }

    #[test]
    fn an_unusable_cookie_org_falls_back_to_the_stored_org() {
        let _g = crate::testenv::lock();
        let mut a = account("s", AccountSource::Browser);
        a.org_id = Some("org-stored".into());
        let _d = setup(&[a], &[]);
        for cookie_org in ["", "org-the-account-left"] {
            let mut env = fake(Ok("sk-new"), "uuid-1");
            env.cookie_org = Some(cookie_org.into());
            assert_eq!(resync("s", &env), ResyncOutcome::Updated);
            assert_eq!(stored("s").org_id.as_deref(), Some("org-stored"), "cookie {cookie_org:?}");
        }
    }

    #[test]
    fn different_account_message_names_both_accounts_or_falls_back() {
        assert_eq!(
            different_account_message("Google Chrome", "Work", Some("b@x.com"), Some("a@x.com")),
            "Re-sync stopped. Google Chrome Browser profile \"Work\" is now signed in as b@x.com. \
             Sign it back in as a@x.com, or remove this account and add b@x.com from Settings > Accounts."
        );
        assert_eq!(
            different_account_message("Google Chrome", "Work", None, None),
            "Re-sync stopped. Google Chrome Browser profile \"Work\" is now signed in to a different Claude account. \
             Sign it back in to this account, or remove this account and add that account from Settings > Accounts."
        );
    }

    #[test]
    fn scanned_different_account_writes_nothing() {
        let _g = crate::testenv::lock();
        let _d = setup(&[account("s", AccountSource::Browser)], &[]);
        let env = fake(Ok("sk-new"), "uuid-OTHER");
        assert_eq!(
            resync("s", &env),
            ResyncOutcome::Failed(different_account_message(
                "Microsoft Edge",
                "Profile 2",
                Some("a@b.c"),
                None
            ))
        );
        let a = stored("s");
        assert_eq!(
            store::decrypt_session_key(a.session_key.as_deref().unwrap()).as_deref(),
            Some("sk-old")
        );
        assert_eq!(a.status, AccountStatus::Expired);
        assert_eq!(a.org_id.as_deref(), Some("org-old"));
    }

    /// The profile still holds a sessionKey cookie that claude.ai has revoked. Saving
    /// it would mark the account active only for the next refresh to expire it again,
    /// with nothing on the card to say why.
    #[test]
    fn scanned_rejected_key_fails_and_writes_nothing() {
        let _g = crate::testenv::lock();
        let mut a = account("s", AccountSource::Browser);
        a.chrome_profile_name = Some("Work".into());
        let _d = setup(&[a], &[]);
        let mut env = fake(Ok("sk-revoked"), "uuid-1");
        env.account = Err(AccountFetchError::Rejected);
        assert_eq!(
            resync("s", &env),
            ResyncOutcome::NeedsLogin {
                reason: "Re-sync read a session key, but claude.ai rejected it. Log in to claude.ai again in Microsoft Edge Browser profile \"Work\", then re-sync.".into(),
                browser: Browser::Edge,
                profile_dir: "Profile 2".into(),
                profile: "Work".into(),
            }
        );
        let a = stored("s");
        assert_eq!(
            store::decrypt_session_key(a.session_key.as_deref().unwrap()).as_deref(),
            Some("sk-old")
        );
        assert_eq!(a.status, AccountStatus::Expired);
    }

    /// Unreachable is not rejected: the key is still saved (see `resync`).
    #[test]
    fn scanned_unreachable_account_endpoint_still_saves_the_key() {
        let _g = crate::testenv::lock();
        let _d = setup(&[account("s", AccountSource::Browser)], &[]);
        let mut env = fake(Ok("sk-new"), "uuid-1");
        env.account = Err(AccountFetchError::Other("offline".into()));
        assert_eq!(resync("s", &env), ResyncOutcome::Updated);
        assert_eq!(stored("s").status, AccountStatus::Active);
    }

    #[test]
    fn scanned_no_cookie_fails_with_browser_name() {
        let _g = crate::testenv::lock();
        let mut a = account("s", AccountSource::Browser);
        a.chrome_profile_name = Some("Work".into());
        let _d = setup(&[a], &[]);
        let env = fake(Err(ResyncReadError::NoSession), "uuid-1");
        assert_eq!(
            resync("s", &env),
            ResyncOutcome::NeedsLogin {
                reason: "Re-sync failed. Open Microsoft Edge Browser profile \"Work\" and login to claude.ai first.".into(),
                browser: Browser::Edge,
                profile_dir: "Profile 2".into(),
                profile: "Work".into(),
            }
        );
        assert_eq!(stored("s").status, AccountStatus::Expired);
    }

    #[test]
    fn extension_refreshes_only() {
        let _g = crate::testenv::lock();
        let _d = setup(&[account("e", AccountSource::Manual)], &[("e", "edge")]);
        let env = fake(Ok("sk-new"), "uuid-1");
        assert_eq!(resync("e", &env), ResyncOutcome::Refreshed);
        assert!(env.read_calls.borrow().is_empty());
        let a = stored("e");
        assert_eq!(
            store::decrypt_session_key(a.session_key.as_deref().unwrap()).as_deref(),
            Some("sk-old")
        );
        assert_eq!(a.status, AccountStatus::Expired);
    }

    #[test]
    fn pasted_asks_for_a_new_key() {
        let _g = crate::testenv::lock();
        let _d = setup(&[account("p", AccountSource::Manual)], &[]);
        let env = fake(Ok("sk-new"), "uuid-1");
        assert_eq!(
            resync("p", &env),
            ResyncOutcome::NeedsKey(
                "This account's session key was pasted by hand. Paste a new one to re-sync it."
                    .into()
            )
        );
        assert!(env.read_calls.borrow().is_empty());
    }

    #[test]
    fn resync_all_progress_counts_every_account() {
        let _g = crate::testenv::lock();
        let _d = setup(
            &[
                account("s", AccountSource::Browser),
                account("e", AccountSource::Manual),
                account("p", AccountSource::Manual),
            ],
            &[("e", "chrome")],
        );
        let env = fake(Ok("sk-new"), "uuid-1");
        let calls = RefCell::new(Vec::new());
        let ids: Vec<String> = ["s", "e", "p"].iter().map(|s| s.to_string()).collect();
        let out = resync_all(&ids, &env, &|d, t| calls.borrow_mut().push((d, t)));
        assert_eq!(*calls.borrow(), vec![(1, 3), (2, 3), (3, 3)]);
        assert_eq!(out.len(), 3);
        assert_eq!(out[0].1, ResyncOutcome::Updated);
        assert_eq!(out[1].1, ResyncOutcome::Refreshed);
        assert!(matches!(out[2].1, ResyncOutcome::NeedsKey(_)));
    }

    #[test]
    fn login_command_opens_the_profile_at_claude_login() {
        let d = tempfile::tempdir().unwrap();
        let exe = d.path().join("Microsoft").join("Edge").join("Application").join("msedge.exe");
        std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
        std::fs::write(&exe, b"").unwrap();
        assert_eq!(
            login_command(&Browser::Edge, "Profile 2", &[d.path().to_path_buf()]),
            Some((exe, vec!["--profile-directory=Profile 2".to_string(), "https://claude.ai/login".to_string()]))
        );
    }

    /// No default-browser fallback: signing in elsewhere gives this profile no session.
    #[test]
    fn login_command_is_none_when_the_browser_is_missing_or_arc() {
        let d = tempfile::tempdir().unwrap();
        let roots = [d.path().to_path_buf()];
        assert_eq!(login_command(&Browser::Chrome, "Default", &roots), None);
        assert_eq!(login_command(&Browser::Arc, "Default", &roots), None);
    }

    #[test]
    fn opened_message_names_the_browser_and_profile() {
        assert_eq!(
            opened_message(&Browser::Chrome, "Shared.Engineer"),
            "Opened Google Chrome Browser profile \"Shared.Engineer\" on claude.ai. Log in there, then press Re-sync."
        );
    }

    #[test]
    fn failure_message_covers_every_outcome_that_left_the_account_unready() {
        let needs = ResyncOutcome::NeedsLogin {
            reason: "why".into(),
            browser: Browser::Edge,
            profile_dir: "P".into(),
            profile: "W".into(),
        };
        assert_eq!(needs.failure_message(), Some("why"));
        assert_eq!(ResyncOutcome::Failed("x".into()).failure_message(), Some("x"));
        assert_eq!(ResyncOutcome::NeedsKey("k".into()).failure_message(), Some("k"));
        assert_eq!(ResyncOutcome::Updated.failure_message(), None);
        assert_eq!(ResyncOutcome::Refreshed.failure_message(), None);
    }
}
