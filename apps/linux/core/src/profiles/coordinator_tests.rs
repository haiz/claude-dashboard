//! The coordinator over real files in a temp home: Default signed in through `~/.claude`, a
//! profile P in `~/.claude-p`, plain-text vaults.

use super::*;
use crate::auto_switch_log::{Outcome, Trigger};
use crate::cc_switch::files::Vault;
use crate::cc_switch::model::OAuthCredential;
use crate::profiles::store::tests::{ids, Dir};
use crate::profiles::vault::tests::plain;
use crate::profiles::view::tests::{account, row};
use crate::rows::WindowView;
use serde_json::json;
use std::path::PathBuf;

const DEFAULT: &str = DEFAULT_PROFILE_ID;
const DAY: f64 = 86_400.0;

struct Fx {
    dir: Dir,
    accounts: Arc<Mutex<Option<Vec<Account>>>>,
    log: Arc<Mutex<Vec<LogRow>>>,
    now: f64,
}

/// Every login has its own deadline: the switcher takes an equal one for the same login.
fn token(t: &str, now: f64) -> OAuthCredential {
    let ms = |days: f64| ((now + days * DAY) * 1000.0) as i64;
    let own = t.bytes().fold(0i64, |n, b| (n * 31 + b as i64) % 997);
    OAuthCredential::from_value(&json!({"accessToken": "at", "refreshToken": t,
        "expiresAt": ms(1.0), "refreshTokenExpiresAt": ms(20.0) + own}))
    .unwrap()
}

impl Fx {
    /// The accounts exist, all in Default; `~/.claude` and `~/.claude-p` exist, signed out.
    fn new(account_ids: &[&str]) -> Self {
        let dir = Dir::new();
        for folder in [".claude", ".claude-p"] {
            std::fs::create_dir(dir.0.path().join(folder)).unwrap();
        }
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs_f64();
        let list = account_ids.iter().map(|id| account(id)).collect();
        Fx { dir, accounts: Arc::new(Mutex::new(Some(list))), log: Arc::default(), now }
    }

    fn set_accounts(&self, account_ids: &[&str]) {
        *self.accounts.lock().unwrap() = Some(account_ids.iter().map(|id| account(id)).collect());
    }

    fn vaults(&self) -> ProfileVaults {
        plain(&self.dir.0.path().join("vault"))
    }

    fn open_with(&self, store: Arc<ProfileStore>, vaults: Option<ProfileVaults>) -> ProfileCoordinator {
        let (accounts, log, now) = (self.accounts.clone(), self.log.clone(), self.now);
        ProfileCoordinator::new(
            store,
            CoordinatorConfig {
                vaults,
                load_accounts: Box::new(move || accounts.lock().unwrap().clone()),
                log: Box::new(move |r| log.lock().unwrap().push(r)),
                now_ms: Arc::new(move || (now * 1000.0) as i64),
                sleep: Arc::new(|_| {}),
            },
        )
    }

    fn open(&self) -> ProfileCoordinator {
        self.open_with(Arc::new(self.dir.open()), Some(self.vaults()))
    }

    /// `open`, plus profile P holding `members`.
    fn open_with_p(&self, members: &[&str]) -> (ProfileCoordinator, String) {
        let c = self.open();
        let p = c.store().add("P", "~/.claude-p").unwrap().id;
        c.store().add_accounts(&ids(members), &p);
        c.accounts_changed();
        (c, p)
    }

    fn folder(&self, name: &str) -> PathBuf {
        self.dir.0.path().join(name)
    }

    fn claude_json(&self, folder: &str) -> PathBuf {
        if folder == ".claude" { self.folder(".claude.json") } else { self.folder(folder).join(".claude.json") }
    }

    /// Claude Code in the folder uses `id` with refresh token `t`.
    fn sign_in(&self, folder: &str, id: &str, t: &str) {
        std::fs::write(self.claude_json(folder), json!({"oauthAccount": {"emailAddress": format!("{id}@x.com")}}).to_string())
            .unwrap();
        std::fs::write(
            self.folder(folder).join(".credentials.json"),
            json!({"claudeAiOauth": token(t, self.now).value(), "mcpOAuth": {"keep": 1}}).to_string(),
        )
        .unwrap();
    }

    fn slot_token(&self, folder: &str) -> String {
        let v: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(self.folder(folder).join(".credentials.json")).unwrap()).unwrap();
        v["claudeAiOauth"]["refreshToken"].as_str().unwrap().into()
    }

    fn entry(&self, id: &str, t: &str) -> VaultEntry {
        VaultEntry {
            oauth: token(t, self.now),
            oauth_account: json!({"emailAddress": format!("{id}@x.com")}).to_string(),
        }
    }

    fn save(&self, c: &ProfileCoordinator, profile_id: &str, id: &str, t: &str) {
        self.vaults().vault(profile_id).save(id, &self.entry(id, t)).unwrap();
        c.store().record_vault_key(&vault_key(profile_id, id));
    }

    fn saved(&self, profile_id: &str, id: &str) -> Option<String> {
        self.vaults().vault(profile_id).load(id).map(|e| e.oauth.refresh_token)
    }

    /// A session wrote a transcript in the folder just now.
    fn touch(&self, folder: &str) {
        let dir = self.folder(folder).join("projects").join("x");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("s.jsonl"), "{}").unwrap();
    }

    fn rows(&self, usage: &[(&str, f64, f64)]) -> Vec<DisplayRow> {
        usage
            .iter()
            .map(|(id, five, seven)| {
                let mut r = row(id, *five);
                let w = |u: f64, resets: f64| Some(WindowView { utilization: u, resets_at_unix: Some(resets), is_limited: u >= 100.0 });
                r.five_hour = w(*five, self.now + 3600.0);
                r.seven_day = w(*seven, self.now + 3.0 * DAY);
                r
            })
            .collect()
    }

    fn list(&self, c: &ProfileCoordinator, p: &Profile, rows: &[DisplayRow]) -> Vec<PlannerAccount> {
        // A pace no account reaches the reset with: nothing is critical.
        let params = CriticalParameters { x: 16.0, pace: 1000.0, high_pace: 1000.0, quiet: None };
        c.planner_accounts(p, rows, &params, self.now, &HashMap::new())
    }

    /// Evaluates with the real switch; returns what was asked for.
    fn evaluate(&self, c: &ProfileCoordinator, rows: &[DisplayRow]) -> Vec<(String, String)> {
        let asked = Mutex::new(Vec::new());
        c.evaluate_all(&|p| self.list(c, p, rows), &mut |_| 0, &|p, a| {
            asked.lock().unwrap().push((p.to_string(), a.to_string()));
            c.perform_auto_switch(p, a)
        });
        asked.into_inner().unwrap()
    }
}

fn pair(p: &str, a: &str) -> (String, String) {
    (p.into(), a.into())
}

fn enable(c: &ProfileCoordinator, p: &str, on: bool) {
    c.store().update_auto_switch(p, |s| s.is_enabled = on);
}

fn members(c: &ProfileCoordinator, p: &str) -> Vec<String> {
    c.store().profile(p).unwrap().account_ids
}

// ---- Refresh ----

#[test]
fn each_profile_reads_its_own_files() {
    let f = Fx::new(&["a", "b"]);
    let (c, p) = f.open_with_p(&["b"]);
    f.sign_in(".claude", "a", "ra");
    f.sign_in(".claude-p", "b", "rb");
    c.refresh_switch_state();
    assert!(c.is_active("a", DEFAULT) && !c.is_active("a", &p) && c.is_active("b", &p));
    assert_eq!((f.saved(DEFAULT, "a").as_deref(), f.saved(&p, "b").as_deref()), (Some("ra"), Some("rb")));
    assert_eq!(f.saved(DEFAULT, "b"), None);
    assert_eq!(c.availability("b", DEFAULT), Some(Availability::NotCaptured));
    assert_eq!(c.availability("b", &p), Some(Availability::Active));
    assert_eq!(c.availability("a", &p), None, "members only");
    let deadline = c.runtime(&p).unwrap().state().login_deadlines["b"];
    assert!((deadline - f.now - 20.0 * DAY).abs() < 2.0);
    assert_eq!(c.active_profiles("b").iter().map(|x| x.id.clone()).collect::<Vec<_>>(), [p]);
    assert_eq!(c.active_account_ids(), ["a", "b"]);
}

#[test]
fn a_non_member_is_active_but_never_captured() {
    let f = Fx::new(&["a", "b"]);
    let (c, p) = f.open_with_p(&["b"]);
    f.sign_in(".claude-p", "a", "ra");
    c.refresh_switch_state();
    assert!(c.is_active("a", &p));
    assert_eq!(f.saved(&p, "a"), None);
    let warnings = c.profile_warnings(&p, &f.rows(&[("a", 0.0, 0.0), ("b", 0.0, 0.0)]), f.now);
    assert_eq!(warnings[0].message(), "Claude Code here uses a@x.com, which is not in this profile.");
}

#[test]
fn a_copied_chain_is_not_saved_and_is_reported() {
    let f = Fx::new(&["a"]);
    let (c, p) = f.open_with_p(&["a"]);
    f.sign_in(".claude", "a", "same");
    f.sign_in(".claude-p", "a", "same");
    c.refresh_switch_state();
    assert_eq!((f.saved(DEFAULT, "a").as_deref(), f.saved(&p, "a")), (Some("same"), None));
    assert_eq!(c.runtime(&p).unwrap().state().copied_chain_from.as_deref(), Some(DEFAULT));
    let texts: Vec<String> = c.profile_warnings(&p, &f.rows(&[("a", 0.0, 0.0)]), f.now).iter().map(|w| w.message()).collect();
    assert_eq!(texts, ["This folder's login was copied from Default. Sign in again in this folder."]);
    // Signed in again there: its own chain is saved.
    f.sign_in(".claude-p", "a", "own");
    c.refresh_switch_state();
    assert_eq!(f.saved(&p, "a").as_deref(), Some("own"));
    assert_eq!(c.runtime(&p).unwrap().state().copied_chain_from, None);
}

#[test]
fn a_missing_folder_only_sets_the_flag() {
    let f = Fx::new(&["a", "b"]);
    let (c, p) = f.open_with_p(&["b"]);
    f.sign_in(".claude-p", "b", "rb");
    c.refresh_switch_state();
    std::fs::remove_dir_all(f.folder(".claude-p")).unwrap();
    std::fs::remove_dir_all(f.folder(".claude")).unwrap();
    c.refresh_switch_state();
    let state = c.runtime(&p).unwrap().state();
    assert!(state.folder_missing && state.active_email.is_none() && state.availability.is_empty());
    assert_eq!(f.saved(&p, "b").as_deref(), Some("rb"), "the copy stays");
    assert!(!c.runtime(DEFAULT).unwrap().state().folder_missing, "Default is never missing");
}

#[test]
fn without_vaults_nothing_is_captured_or_switched() {
    let f = Fx::new(&["a", "b"]);
    let c = f.open_with(Arc::new(f.dir.open()), None);
    f.sign_in(".claude", "a", "ra");
    c.refresh_switch_state();
    assert!(c.is_active("a", DEFAULT), "the active badge still works");
    assert_eq!(c.availability("a", DEFAULT), None);
    assert!(c.begin_manual_switch(DEFAULT, "b", vec![]).is_none());
    assert_eq!(c.perform_auto_switch(DEFAULT, "b"), Err(SwitchError::NotCaptured));
    assert!(f.evaluate(&c, &f.rows(&[("a", 99.0, 0.0), ("b", 0.0, 0.0)])).is_empty());
    assert!(!f.folder("vault").exists());
}

// ---- Reconcile ----

#[test]
fn a_gone_account_loses_every_copy_and_setting() {
    let f = Fx::new(&["a", "b"]);
    let (c, p) = f.open_with_p(&["a", "b"]);
    f.save(&c, DEFAULT, "a", "1");
    f.save(&c, &p, "a", "2");
    f.save(&c, &p, "b", "3");
    c.set_excluded("a", true, &p);
    f.set_accounts(&["b"]);
    c.accounts_changed();
    assert_eq!((f.saved(DEFAULT, "a"), f.saved(&p, "a"), f.saved(&p, "b").as_deref()), (None, None, Some("3")));
    assert_eq!(members(&c, &p), ["b"]);
    assert!(c.store().profile(&p).unwrap().auto_switch.excluded.is_empty());
}

#[test]
fn forget_account_deletes_every_copy_even_for_the_last_account() {
    let f = Fx::new(&["a"]);
    let (c, p) = f.open_with_p(&["a"]);
    f.save(&c, DEFAULT, "a", "1");
    f.save(&c, &p, "a", "2");
    c.forget_account("a");
    f.set_accounts(&[]);
    c.accounts_changed();
    assert_eq!((f.saved(DEFAULT, "a"), f.saved(&p, "a")), (None, None));
    assert!(c.store().vault_keys().is_empty());
}

#[test]
fn an_untrusted_or_unreadable_account_list_drops_nothing() {
    let f = Fx::new(&["a", "b"]);
    let (c, p) = f.open_with_p(&["b"]);
    f.save(&c, &p, "b", "rb");
    c.set_excluded("b", true, &p);
    let intact = |c: &ProfileCoordinator| {
        assert_eq!(f.saved(&p, "b").as_deref(), Some("rb"));
        assert_eq!(members(c, &p), ["b"]);
        assert!(c.store().profile(&p).unwrap().auto_switch.excluded.contains("b"));
    };
    // Empty while profiles name accounts.
    f.set_accounts(&[]);
    c.refresh_switch_state();
    intact(&c);
    // The store could not be read.
    *f.accounts.lock().unwrap() = None;
    c.refresh_switch_state();
    intact(&c);
    // Quarantined, then a new account added over it.
    f.dir.put("accounts.json.unreadable.1", "x");
    f.set_accounts(&["n"]);
    c.refresh_switch_state();
    f.evaluate(&c, &f.rows(&[("n", 0.0, 0.0)]));
    intact(&c);
    assert!(members(&c, DEFAULT).contains(&"n".to_string()));
    drop(c);
    // The next launch trusts the list again.
    let c = f.open();
    assert_eq!((f.saved(&p, "b"), members(&c, &p).len()), (None, 0));
}

#[test]
fn launch_deletes_orphan_copies() {
    let f = Fx::new(&["a", "b"]);
    let (c, p) = f.open_with_p(&["b"]);
    f.save(&c, &p, "b", "rb");
    f.save(&c, DEFAULT, "a", "ra");
    f.save(&c, "GONE", "b", "x");
    drop(c);
    f.set_accounts(&["b"]);
    f.open();
    assert_eq!((f.saved(DEFAULT, "a"), f.saved("GONE", "b"), f.saved(&p, "b").as_deref()), (None, None, Some("rb")));
}

/// Default's copies from before profiles were never recorded; launch records them.
#[test]
fn launch_adopts_the_copies_of_older_builds() {
    let f = Fx::new(&["a"]);
    f.vaults().vault(DEFAULT).save("a", &f.entry("a", "ra")).unwrap();
    let c = f.open();
    assert_eq!(c.store().vault_keys(), ["a"]);
    c.refresh_switch_state();
    assert_eq!(c.availability("a", DEFAULT), Some(Availability::Ready));
}

#[test]
fn an_unreadable_profile_list_keeps_other_profiles_copies() {
    let f = Fx::new(&["a", "b"]);
    let (c, p) = f.open_with_p(&["b"]);
    f.save(&c, &p, "b", "rb");
    f.save(&c, DEFAULT, "a", "ra");
    let keys = json!(c.store().vault_keys());
    drop(c);
    f.dir.put("profiles.json", &json!({"profiles": "bad", "profileVaultKeys": keys}).to_string());
    f.set_accounts(&["b"]);
    let c = f.open();
    assert!(c.store().recovered_from_unreadable());
    assert_eq!((f.saved(&p, "b").as_deref(), f.saved(DEFAULT, "a")), (Some("rb"), None));
    assert!(c.store().vault_keys().contains(&vault_key(&p, "b")));
}

// ---- Adding ----

#[test]
fn added_accounts_go_to_the_ticked_profiles_or_default() {
    for (ticked_default, ticked_p, unknown) in [(false, true, false), (false, false, false), (true, true, false), (false, false, true)] {
        let f = Fx::new(&["a"]);
        let (c, p) = f.open_with_p(&[]);
        let mut ticked = Vec::new();
        if ticked_default { ticked.push(DEFAULT.to_string()) }
        if ticked_p { ticked.push(p.clone()) }
        if unknown { ticked.push("NOPE".to_string()) }
        let added = c.add_accounts(&ticked, || {
            f.set_accounts(&["a", "n", "m"]);
            Ok::<_, ()>(ids(&["n", "m"]))
        });
        assert_eq!(added, Ok(ids(&["n", "m"])));
        let in_default = ticked_default || !ticked_p;
        assert_eq!(members(&c, DEFAULT), if in_default { vec!["a", "n", "m"] } else { vec!["a"] });
        assert_eq!(members(&c, &p).len(), if ticked_p { 2 } else { 0 });
    }
    let f = Fx::new(&["a"]);
    let c = f.open();
    assert_eq!(c.add_accounts(&[], || Err::<Vec<String>, _>("disk")), Err("disk"));
}

#[test]
fn import_adopts_the_folder_and_its_known_account() {
    let f = Fx::new(&["a", "b"]);
    f.sign_in(".claude-p", "b", "rb");
    let c = f.open();
    let p = c.import_folder(&f.dir.path(".claude-p")).unwrap();
    assert_eq!((p.name.as_str(), p.account_ids.clone()), ("p", ids(&["b"])));
    assert_eq!(f.saved(&p.id, "b").as_deref(), Some("rb"));
    assert_eq!(c.import_folder(&f.dir.path(".claude-p")), Err(ProfileStoreError::DuplicatePath));
}

#[test]
fn import_of_an_unknown_account_or_a_copied_login() {
    let f = Fx::new(&["a"]);
    f.sign_in(".claude-p", "stranger", "x");
    let c = f.open();
    let p = c.import_folder("~/.claude-p").unwrap();
    assert!(p.account_ids.is_empty());
    c.delete_profile(&p.id).unwrap();
    f.sign_in(".claude", "a", "same");
    c.refresh_switch_state();
    f.sign_in(".claude-p", "a", "same");
    let p = c.import_folder("~/.claude-p").unwrap();
    assert_eq!((p.account_ids.clone(), f.saved(&p.id, "a")), (ids(&["a"]), None));
    assert_eq!(c.runtime(&p.id).unwrap().state().copied_chain_from.as_deref(), Some(DEFAULT));
}

// ---- Auto switch ----

const TIRED: (f64, f64) = (96.0, 40.0);

#[test]
fn an_auto_switch_moves_only_its_profile_and_logs_it() {
    let f = Fx::new(&["a", "b", "c"]);
    let (c, p) = f.open_with_p(&["b", "c"]);
    f.sign_in(".claude", "a", "ra");
    f.sign_in(".claude-p", "b", "rb");
    f.save(&c, &p, "c", "rc");
    c.refresh_switch_state();
    let rows = f.rows(&[("a", 10.0, 10.0), ("b", TIRED.0, TIRED.1), ("c", 10.0, 10.0)]);
    assert_eq!(f.evaluate(&c, &rows), [pair(&p, "c")]);
    assert_eq!((f.slot_token(".claude-p").as_str(), f.slot_token(".claude").as_str()), ("rc", "ra"));
    assert!(c.is_active("c", &p) && c.is_active("a", DEFAULT));
    assert_eq!(f.saved(&p, "b").as_deref(), Some("rb"));
    let log = f.log.lock().unwrap();
    assert_eq!(log.len(), 1);
    assert_eq!(log[0].ids.profile_id.as_deref(), Some(p.as_str()));
    assert_eq!((log[0].ids.from_id.as_deref(), log[0].ids.to_id.as_deref()), (Some("b"), Some("c")));
}

/// Default moves to c first; P then avoids c although c scores best, idle or not.
#[test]
fn two_profiles_never_pick_the_same_account() {
    let f = Fx::new(&["a", "b", "c", "d"]);
    let (c, p) = f.open_with_p(&["b", "c", "d"]);
    f.sign_in(".claude", "a", "ra");
    f.sign_in(".claude-p", "b", "rb");
    for (profile, id) in [(DEFAULT, "c"), (DEFAULT, "d"), (p.as_str(), "c"), (p.as_str(), "d")] {
        f.save(&c, profile, id, &format!("{profile}-{id}"));
    }
    c.refresh_switch_state();
    let rows = f.rows(&[("a", TIRED.0, TIRED.1), ("b", TIRED.0, TIRED.1), ("c", 10.0, 10.0), ("d", 10.0, 50.0)]);
    assert_eq!(f.evaluate(&c, &rows), [pair(DEFAULT, "c"), pair(&p, "d")], "Default first");
    assert_eq!(c.busy_elsewhere(&p), HashSet::new(), "no transcript: not in use");
}

#[test]
fn an_account_is_busy_only_while_the_other_profile_is_in_use() {
    let f = Fx::new(&["a", "b", "c", "d"]);
    let (c, p) = f.open_with_p(&["b", "c"]);
    enable(&c, &p, false);
    f.sign_in(".claude", "a", "ra");
    f.sign_in(".claude-p", "c", "rc");
    f.save(&c, DEFAULT, "c", "1");
    f.save(&c, DEFAULT, "d", "2");
    c.store().remove_account("b", DEFAULT);
    c.refresh_switch_state();
    let rows = f.rows(&[("a", TIRED.0, TIRED.1), ("c", 10.0, 10.0), ("d", 10.0, 50.0)]);
    f.touch(".claude-p");
    assert_eq!(c.busy_elsewhere(DEFAULT), ["c".to_string()].into());
    assert_eq!(f.evaluate(&c, &rows), [pair(DEFAULT, "d")]);
    // Only c left: a busy account is still better than none.
    f.sign_in(".claude", "a", "ra");
    c.set_excluded("d", true, DEFAULT);
    assert_eq!(f.evaluate(&c, &rows), [pair(DEFAULT, "c")]);
}

#[test]
fn a_switching_profile_is_skipped_and_the_others_go_on() {
    let f = Fx::new(&["a", "b", "c", "d"]);
    let (c, p) = f.open_with_p(&["b", "d"]);
    f.sign_in(".claude", "a", "ra");
    f.sign_in(".claude-p", "b", "rb");
    f.save(&c, DEFAULT, "c", "1");
    f.save(&c, &p, "d", "2");
    c.refresh_switch_state();
    let rows = f.rows(&[("a", TIRED.0, TIRED.1), ("b", TIRED.0, TIRED.1), ("c", 10.0, 10.0), ("d", 10.0, 10.0)]);
    let claim = c.begin_manual_switch(&p, "d", vec![]).unwrap();
    assert!(c.runtime(&p).unwrap().is_switching());
    assert!(c.begin_manual_switch(DEFAULT, "c", vec![]).is_none(), "one manual switch at a time");
    assert_eq!(c.perform_auto_switch(&p, "d"), Err(SwitchError::NotCaptured));
    assert_eq!(f.evaluate(&c, &rows), [pair(DEFAULT, "c")]);
    drop(claim);
    assert!(!c.runtime(&p).unwrap().is_switching());
    assert_eq!(f.evaluate(&c, &rows), [pair(&p, "d")]);
}

#[test]
fn a_profile_with_a_missing_folder_is_skipped_and_never_busy() {
    let f = Fx::new(&["a", "b", "c", "d"]);
    let (c, p) = f.open_with_p(&["b", "c"]);
    f.sign_in(".claude", "a", "ra");
    f.sign_in(".claude-p", "c", "rc");
    f.touch(".claude-p");
    f.save(&c, DEFAULT, "c", "1");
    f.save(&c, DEFAULT, "d", "2");
    std::fs::remove_dir_all(f.folder(".claude-p")).unwrap();
    c.refresh_switch_state();
    let rows = f.rows(&[("a", TIRED.0, TIRED.1), ("b", 99.0, 0.0), ("c", 10.0, 10.0), ("d", 10.0, 50.0)]);
    let seen = Mutex::new(Vec::new());
    c.evaluate_all(
        &|x| {
            seen.lock().unwrap().push(x.id.clone());
            f.list(&c, x, &rows)
        },
        &mut |_| 0,
        &|_, a| {
            assert_eq!(a, "c");
            Ok(())
        },
    );
    assert_eq!(seen.into_inner().unwrap(), [DEFAULT]);
    assert!(!members(&c, &p).is_empty());
}

/// Two refreshes at once: the second waits, reads the login the first one left and stays.
#[test]
fn overlapping_evaluations_switch_once() {
    let f = Fx::new(&["b", "c"]);
    let c = f.open();
    f.sign_in(".claude", "b", "rb");
    f.save(&c, DEFAULT, "c", "rc");
    c.refresh_switch_state();
    let rows = f.rows(&[("b", TIRED.0, TIRED.1), ("c", 10.0, 10.0)]);
    let asked: usize = std::thread::scope(|s| {
        let runs: Vec<_> = (0..4).map(|_| s.spawn(|| f.evaluate(&c, &rows).len())).collect();
        runs.into_iter().map(|r| r.join().unwrap()).sum()
    });
    assert_eq!(asked, 1);
}

#[test]
fn cooldown_and_hold_are_per_profile() {
    let f = Fx::new(&["a", "c"]);
    let (c, p) = f.open_with_p(&["a", "c"]);
    f.sign_in(".claude", "a", "ra");
    f.sign_in(".claude-p", "a", "rp");
    f.save(&c, &p, "c", "x");
    f.save(&c, DEFAULT, "c", "y");
    c.refresh_switch_state();
    let rows = f.rows(&[("a", TIRED.0, TIRED.1), ("c", 10.0, 10.0)]);
    let asked = Mutex::new(Vec::new());
    let run = || {
        c.evaluate_all(&|x| f.list(&c, x, &rows), &mut |_| 0, &|x, _| {
            asked.lock().unwrap().push(x.to_string());
            if x == DEFAULT { Err(SwitchError::Config) } else { Ok(()) }
        });
        std::mem::take(&mut *asked.lock().unwrap())
    };
    assert_eq!(run(), [DEFAULT.to_string(), p.clone()]);
    assert_eq!(run(), std::slice::from_ref(&p), "c cools down in Default only");
    let list = f.list(&c, &c.store().profile(&p).unwrap(), &rows);
    c.begin_manual_switch(&p, "c", list).unwrap().switch().unwrap();
    assert_eq!(c.runtime(&p).unwrap().controller().hold.as_ref().unwrap().account_id, "c");
    assert!(c.runtime(DEFAULT).unwrap().controller().hold.is_none());
}

#[test]
fn an_account_in_no_profile_is_never_a_candidate() {
    let f = Fx::new(&["a", "b"]);
    let c = f.open();
    f.sign_in(".claude", "a", "ra");
    f.save(&c, DEFAULT, "b", "rb");
    c.remove_account("b", DEFAULT);
    c.refresh_switch_state();
    assert!(c.is_in_no_profile("b"));
    let rows = f.rows(&[("b", 0.0, 0.0), ("a", TIRED.0, TIRED.1)]);
    assert!(f.evaluate(&c, &rows).is_empty());
    let order: Vec<_> = c.rows_members_first(&rows).into_iter().map(|r| r.account_id).collect();
    assert_eq!(order, ["a", "b"]);
    assert_eq!(f.log.lock().unwrap()[0].entry.outcome, Outcome::NoCandidate);
}

#[test]
fn fast_poll_covers_each_profiles_active_account() {
    let f = Fx::new(&["a", "b", "c"]);
    let (c, p) = f.open_with_p(&["b", "c"]);
    f.sign_in(".claude", "a", "ra");
    f.sign_in(".claude-p", "b", "rb");
    c.refresh_switch_state();
    let rows = f.rows(&[("a", 93.0, 0.0), ("b", 93.0, 0.0), ("c", 93.0, 0.0)]);
    let poll = || c.auto_switch_poll_ids(&|x| f.list(&c, x, &rows));
    assert_eq!(poll(), ids(&["a", "b"]).into_iter().collect());
    enable(&c, &p, false);
    assert_eq!(poll(), ids(&["a"]).into_iter().collect());
}

// ---- Manual switch and login renewal ----

#[test]
fn a_manual_switch_writes_only_its_profile_and_logs_it() {
    let f = Fx::new(&["a", "b", "c"]);
    let (c, p) = f.open_with_p(&["b", "c"]);
    f.sign_in(".claude", "a", "ra");
    f.sign_in(".claude-p", "b", "rb");
    c.refresh_switch_state();
    let rows = f.rows(&[("b", 10.0, 10.0), ("c", 20.0, 30.0)]);
    let before = f.list(&c, &c.store().profile(&p).unwrap(), &rows);
    // No copy yet: the browser flow stores one under P's key, then it switches.
    let s = c.begin_manual_switch(&p, "c", before).unwrap();
    assert!(s.needs_sign_in());
    s.store_login(&f.entry("c", "new")).unwrap();
    assert_eq!(
        s.switch().unwrap(),
        "Claude Code now uses c@x.com. Running sessions pick it up within about 30 seconds."
    );
    assert_eq!((f.slot_token(".claude-p").as_str(), f.slot_token(".claude").as_str()), ("new", "ra"));
    assert_eq!((f.saved(&p, "c").as_deref(), f.saved(DEFAULT, "c")), (Some("new"), None));
    assert!(c.is_active("c", &p) && !c.runtime(&p).unwrap().is_switching());
    let log = f.log.lock().unwrap();
    assert_eq!((log[0].entry.trigger, log[0].entry.outcome), (Trigger::Manual, Outcome::Switched));
    assert_eq!(log[0].entry.detail.as_deref(), Some("c@x.com: 5h 20%, 7d 30%"));
    assert_eq!((log[0].ids.profile_id.as_deref(), log[0].ids.from_id.as_deref()), (Some(p.as_str()), Some("b")));
}

#[test]
fn a_failed_or_cancelled_manual_switch() {
    let f = Fx::new(&["a", "c"]);
    let c = f.open();
    f.sign_in(".claude", "a", "ra");
    c.refresh_switch_state();
    drop(c.begin_manual_switch(DEFAULT, "c", vec![]).unwrap());
    assert!(f.log.lock().unwrap().is_empty(), "cancelled: nothing logged");
    assert_eq!(c.begin_manual_switch(DEFAULT, "c", vec![]).unwrap().fail("no".into()), "no");
    let message = c.begin_manual_switch(DEFAULT, "c", vec![]).unwrap().switch().unwrap_err();
    assert_eq!(message, SwitchError::NotCaptured.message("c@x.com"));
    assert_eq!(f.log.lock().unwrap().len(), 2);
    assert!(c.runtime(DEFAULT).unwrap().controller().hold.is_none());
    // The active account's credential went blank: only /login helps.
    std::fs::write(f.folder(".claude").join(".credentials.json"), "{}").unwrap();
    c.refresh_switch_state();
    let message = c.begin_manual_switch(DEFAULT, "a", vec![]).unwrap().switch().unwrap_err();
    assert_eq!(message, "Claude Code lost the login for a@x.com. Run /login once with it.");
}

#[test]
fn renewing_saves_the_profiles_copy_without_switching() {
    let f = Fx::new(&["a", "b"]);
    let (c, p) = f.open_with_p(&["a", "b"]);
    f.sign_in(".claude-p", "b", "rb");
    c.refresh_switch_state();
    assert!(c.login_prompt("a", &p).is_some() && c.login_prompt("b", &p).is_none());
    let message = c.begin_login_renewal(&p, "a").ok().unwrap().store_login(&f.entry("a", "fresh")).unwrap();
    assert_eq!(message, "Saved a new Claude Code login for a@x.com. Claude Code was not switched.");
    assert_eq!((f.saved(&p, "a").as_deref(), f.slot_token(".claude-p").as_str()), (Some("fresh"), "rb"));
    assert_eq!(c.availability("a", &p), Some(Availability::Ready));
    let active = "Run /login in Claude Code with it to renew its login.";
    assert!(c.begin_login_renewal(&p, "b").err().unwrap().unwrap().ends_with(active));
    // Claude Code moved to the account while the browser was open.
    let renewal = c.begin_login_renewal(&p, "a").ok().unwrap();
    f.sign_in(".claude-p", "a", "live");
    assert!(renewal.store_login(&f.entry("a", "late")).unwrap_err().ends_with(active));
    assert_eq!(f.saved(&p, "a").as_deref(), Some("fresh"));
}

// ---- Removal ----

#[test]
fn removing_a_member_deletes_only_that_profiles_copy() {
    let f = Fx::new(&["a", "b"]);
    let (c, p) = f.open_with_p(&["a", "b"]);
    f.save(&c, DEFAULT, "a", "1");
    f.save(&c, &p, "a", "2");
    c.remove_account("a", &p);
    assert_eq!((f.saved(DEFAULT, "a").as_deref(), f.saved(&p, "a")), (Some("1"), None));
    assert_eq!((members(&c, &p), members(&c, DEFAULT)), (ids(&["b"]), ids(&["a", "b"])));
    // Out of every profile it stays in none, through changes and launches.
    c.remove_account("a", DEFAULT);
    c.accounts_changed();
    assert!(c.is_in_no_profile("a"));
    drop(c);
    assert!(f.open().is_in_no_profile("a"));
}

#[test]
fn deleting_a_profile_keeps_its_folder() {
    let f = Fx::new(&["a", "b"]);
    let (c, p) = f.open_with_p(&["a", "b"]);
    f.sign_in(".claude-p", "b", "rb");
    c.refresh_switch_state();
    f.save(&c, &p, "a", "1");
    // A former member whose copy could not be deleted then.
    f.save(&c, &p, "old", "2");
    c.store().select(&p);
    c.delete_profile(&p).unwrap();
    assert_eq!((f.saved(&p, "a"), f.saved(&p, "b"), f.saved(&p, "old")), (None, None, None));
    assert_eq!(f.slot_token(".claude-p"), "rb");
    assert!(f.claude_json(".claude-p").exists());
    assert!(c.runtime(&p).is_none() && c.store().selected_id() == DEFAULT);
    assert_eq!(c.delete_profile(DEFAULT), Err(ProfileStoreError::CannotDeleteDefault));
}

struct Removing {
    f: Fx,
    c: ProfileCoordinator,
    p: String,
}

impl Removing {
    /// P: b is active, c and d have saved logins there.
    fn new() -> Self {
        let f = Fx::new(&["a", "b", "c", "d"]);
        let (c, p) = f.open_with_p(&["b", "c", "d"]);
        f.sign_in(".claude-p", "b", "rb");
        f.save(&c, &p, "c", "rc");
        f.save(&c, &p, "d", "rd");
        c.refresh_switch_state();
        Removing { f, c, p }
    }
    fn prompt(&self, id: &str, rows: &[DisplayRow]) -> Option<RemovalPrompt> {
        self.c.removal_prompt(id, &self.p, &|x| self.f.list(&self.c, x, rows))
    }
    fn confirm(&self, prompt: &RemovalPrompt, rows: &[DisplayRow]) -> Removal {
        self.c.confirm_removal("b", &self.p, prompt, &|x| self.f.list(&self.c, x, rows))
    }
}

#[test]
fn removing_the_active_account_switches_to_the_named_member_first() {
    let r = Removing::new();
    let rows = r.f.rows(&[("b", 10.0, 10.0), ("c", 10.0, 10.0), ("d", 100.0, 10.0)]);
    assert_eq!(r.prompt("c", &rows), None, "not active: no question");
    let prompt = r.prompt("b", &rows).unwrap();
    assert_eq!(prompt.title, "Remove b@x.com from P?");
    assert_eq!(prompt.message, "Claude Code in this folder will switch to c@x.com first.");
    assert_eq!((prompt.confirm_title, prompt.replacement_id.as_deref()), ("Switch and Remove", Some("c")));
    let Removal::Removed(Some(message)) = r.confirm(&prompt, &rows) else { panic!() };
    assert!(message.starts_with("Claude Code now uses c@x.com."));
    assert_eq!(members(&r.c, &r.p), ["c", "d"]);
    assert_eq!((r.f.slot_token(".claude-p").as_str(), r.f.saved(&r.p, "b")), ("rc", None));
}

#[test]
fn removal_without_a_replacement_leaves_the_login() {
    let r = Removing::new();
    r.c.set_excluded("c", true, &r.p);
    r.c.set_excluded("d", true, &r.p);
    let rows = r.f.rows(&[("b", 10.0, 10.0), ("c", 10.0, 10.0), ("d", 10.0, 10.0)]);
    let prompt = r.prompt("b", &rows).unwrap();
    assert_eq!((prompt.confirm_title, prompt.replacement_id.clone()), ("Remove", None));
    assert!(prompt.message.starts_with("No other account can take over"));
    // A candidate that appeared since changes nothing: the user agreed to no switch.
    r.c.set_excluded("c", false, &r.p);
    assert_eq!(r.confirm(&prompt, &rows), Removal::Removed(None));
    assert_eq!(r.f.slot_token(".claude-p"), "rb");
}

#[test]
fn removal_falls_back_to_a_used_up_member() {
    let r = Removing::new();
    let rows = r.f.rows(&[("b", 10.0, 10.0), ("c", 100.0, 10.0), ("d", 100.0, 100.0)]);
    let prompt = r.prompt("b", &rows).unwrap();
    assert_eq!(prompt.replacement_id.as_deref(), Some("c"));
    assert!(prompt.message.contains(" c@x.com is used up until "));
    assert!(matches!(r.confirm(&prompt, &rows), Removal::Removed(Some(_))));
}

#[test]
fn a_changed_replacement_or_a_failed_switch_removes_nothing() {
    let r = Removing::new();
    let rows = r.f.rows(&[("b", 10.0, 10.0), ("c", 10.0, 10.0), ("d", 10.0, 50.0)]);
    let prompt = r.prompt("b", &rows).unwrap();
    // The switch fails: the vault copy is gone since the refresh.
    r.f.vaults().delete(&vault_key(&r.p, "c")).unwrap();
    let failed = r.confirm(&prompt, &rows);
    assert_eq!(failed, Removal::Stopped(SwitchError::NotCaptured.message("c@x.com")));
    // Refused: another switch runs there.
    let r = Removing::new();
    let claim = r.c.begin_manual_switch(&r.p, "d", vec![]).unwrap();
    let refused = Removal::Stopped("Could not switch Claude Code in P. The account was not removed.".into());
    assert_eq!(r.confirm(&prompt, &rows), refused);
    drop(claim);
    // The named target is excluded by now.
    r.c.set_excluded("c", true, &r.p);
    assert_eq!(r.confirm(&prompt, &rows), Removal::Stopped(REPLACEMENT_GONE_MESSAGE.into()));
    assert_eq!(members(&r.c, &r.p).len(), 3);
    // Claude Code moved away meanwhile: just removed.
    r.f.sign_in(".claude-p", "d", "rd2");
    r.c.refresh_switch_state();
    assert_eq!(r.confirm(&prompt, &rows), Removal::Removed(None));
    assert_eq!(r.f.slot_token(".claude-p"), "rd2");
}

#[test]
fn replacement_messages() {
    let at = |s: &str| chrono::DateTime::parse_from_rfc3339(s).unwrap().timestamp() as f64;
    let now = at("2026-11-07T09:00:00Z");
    let text = |used, resets_at| {
        replacement_message(&ReplacementTarget { id: "c".into(), is_used_up: used, resets_at }, "C", now, &chrono::Utc)
    };
    let head = "Claude Code in this folder will switch to C first.";
    assert_eq!(text(false, Some(now)), head);
    assert_eq!(text(true, Some(at("2026-11-07T14:02:00Z"))), format!("{head} C is used up until 14:02."));
    assert_eq!(text(true, Some(at("2026-11-08T04:02:00Z"))), format!("{head} C is used up until 8 Nov 04:02."));
    assert_eq!(text(true, None), format!("{head} C is used up or its usage is unknown."));
}

// ---- What the views read ----

#[test]
fn members_menu_bar_and_switch_targets_per_profile() {
    let f = Fx::new(&["a", "b", "c"]);
    let (c, p) = f.open_with_p(&["a", "b"]);
    f.sign_in(".claude", "a", "ra");
    f.sign_in(".claude-p", "b", "rb");
    f.save(&c, DEFAULT, "b", "1");
    c.refresh_switch_state();
    let rows = f.rows(&[("a", 80.0, 80.0), ("b", 5.0, 5.0), ("c", 90.0, 90.0)]);
    let order = |x: &str| c.member_rows(x, &rows, f.now).into_iter().map(|r| r.account_id).collect::<Vec<_>>();
    assert_eq!(order(&p), ["b", "a"], "P's active account first, no lift for Default's");
    assert_eq!(order(DEFAULT)[0], "a");
    assert_eq!(c.menu_bar_row(&rows, f.now).unwrap().account_id, "a");
    c.store().select(&p);
    assert_eq!(c.menu_bar_row(&rows, f.now).unwrap().account_id, "b");
    // A pinned non-member never takes the tray icon.
    let mut pinned = rows.clone();
    pinned[2].is_pinned = true;
    assert_eq!(c.menu_bar_row(&pinned, f.now).unwrap().account_id, "b");
    // b is Ready in Default and Active in P: one target.
    let targets = c.switch_targets("b");
    assert_eq!(targets.iter().map(|t| t.profile_name.as_str()).collect::<Vec<_>>(), ["Default"]);
}

#[test]
fn home_and_exclude_are_per_profile_and_members_only() {
    let f = Fx::new(&["a", "b", "z"]);
    let (c, p) = f.open_with_p(&["a", "b"]);
    f.sign_in(".claude-p", "a", "ra");
    f.save(&c, &p, "b", "rb");
    c.refresh_switch_state();
    let rows = f.rows(&[("a", 5.0, 5.0), ("b", 5.0, 5.0), ("z", 5.0, 5.0)]);
    let auto = |x: &str| c.store().profile(x).unwrap().auto_switch;
    c.toggle_home(&rows[1], &p, f.now);
    assert_eq!((auto(&p).priority_account_id.as_deref(), auto(DEFAULT).priority_account_id), (Some("b"), None));
    assert!(auto(&p).priority_baseline.is_some());
    let profile = c.store().profile(&p).unwrap();
    assert!(c.shows_home_control(&rows[0], &profile) && !c.shows_home_control(&rows[2], &profile));
    assert!(!c.can_tick_home(&row("b", -1.0), &profile), "needs usage");
    c.set_excluded("b", true, &p);
    assert_eq!(auto(&p).priority_account_id, None, "excluding unticks home");
    assert!(!c.can_tick_home(&rows[1], &c.store().profile(&p).unwrap()));
    assert_eq!(c.excluded_profiles("b").len(), 1);
    c.set_excluded("z", true, &p);
    c.toggle_home(&rows[2], &p, f.now);
    assert!(!auto(&p).excluded.contains("z") && auto(&p).priority_account_id.is_none());
    enable(&c, &p, false);
    assert!(!c.shows_home_control(&rows[0], &c.store().profile(&p).unwrap()));
    assert!(!c.is_near_limit(&rows, &profile) && c.is_near_limit(&f.rows(&[("a", 90.0, 0.0)]), &profile));
}
