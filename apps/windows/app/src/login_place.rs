//! Which browser profile an account signs in with. A scanned account has its own; an
//! extension-fed or pasted one stores none, so the sign-in asks, best guess first, and
//! remembers the profile once a sign-in there gave the right email.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use claude_dashboard_core::browser::{discover_windows_profiles_under, WindowsProfile};
use claude_dashboard_core::extension_sources::ExtensionSources;
use claude_dashboard_core::model::{Account, AccountSource, Browser};
use serde::{Deserialize, Serialize};

use crate::ext_install::{known_ids, profile_path};

/// Why a profile is offered first, weakest to strongest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Evidence {
    None,
    /// The extension is installed in it, feeding another account now.
    HasExtension,
    /// Its Google account has this account's email.
    SameEmail,
    /// The extension installed in it feeds this account.
    Extension,
    /// The last sign-in for this account ran in it.
    Remembered,
}

impl Evidence {
    pub fn hint(self) -> Option<&'static str> {
        match self {
            Evidence::None => None,
            Evidence::HasExtension => Some("Has the extension"),
            Evidence::SameEmail => Some("Same email"),
            Evidence::Extension => Some("Extension syncs this account"),
            Evidence::Remembered => Some("Used last time"),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Place {
    pub browser: Browser,
    /// The profile directory (`Profile 1`).
    pub profile_dir: String,
    /// The name the browser shows for it.
    pub name: String,
    pub google_email: Option<String>,
    pub evidence: Evidence,
}

impl Place {
    /// `Google Chrome profile "Work"`.
    pub fn label(&self) -> String {
        format!("{} profile \"{}\"", self.browser.display_name(), self.name)
    }

    /// The picker's second line: tells same-named profiles apart.
    pub fn detail(&self) -> &str {
        self.google_email.as_deref().unwrap_or(&self.profile_dir)
    }
}

/// `login-profiles.json`: account id to the profile its last sign-in ran in.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Remembered(BTreeMap<String, Saved>);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Saved {
    browser: Browser,
    profile_dir: String,
}

fn remembered_path() -> PathBuf {
    claude_dashboard_core::store::accounts_path().with_file_name("login-profiles.json")
}

/// A missing or unreadable file only loses the hint.
fn load(path: &Path) -> Remembered {
    std::fs::read_to_string(path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

/// Keeps `place` for `id`, and drops accounts not in `known`.
fn remember_in(path: &Path, id: &str, place: &Place, known: &[&str]) -> Result<(), String> {
    let mut all = load(path);
    all.0.retain(|k, _| known.contains(&k.as_str()));
    all.0.insert(id.to_string(), Saved { browser: place.browser.clone(), profile_dir: place.profile_dir.clone() });
    let json = serde_json::to_value(&all).map_err(|e| e.to_string())?;
    claude_dashboard_core::cc_switch::files::write_atomic_json(path, &json)
}

pub fn remember(id: &str, place: &Place, accounts: &[Account]) {
    let known: Vec<&str> = accounts.iter().map(|a| a.id.as_str()).collect();
    if let Err(e) = remember_in(&remembered_path(), id, place, &known) {
        eprintln!("[login] could not remember the browser profile: {e}");
    }
}

/// What the extension in `profile` says: `Extension` when its install id is one of `installs`.
/// The browser keeps the extension's `chrome.storage.local` as plain LevelDB files. Best effort.
fn extension_evidence(profile: &Path, installs: &[&str]) -> Evidence {
    let mut found = Evidence::None;
    for id in known_ids() {
        let Ok(files) = std::fs::read_dir(profile.join("Local Extension Settings").join(id)) else { continue };
        found = Evidence::HasExtension;
        let feeds = files
            .filter_map(Result::ok)
            .map(|f| f.path())
            .filter(|p| p.extension().is_some_and(|e| e == "log" || e == "ldb"))
            .filter_map(|p| std::fs::read(p).ok())
            .any(|b| installs.iter().any(|i| !i.is_empty() && b.windows(i.len()).any(|w| w == i.as_bytes())));
        if feeds {
            return Evidence::Extension;
        }
    }
    found
}

/// Every browser profile as a place for `a`, the likeliest first.
pub fn places(a: &Account, sources: &ExtensionSources, profiles: &[WindowsProfile], saved: &Remembered) -> Vec<Place> {
    let installs: Vec<&str> = sources.bindings.iter().filter(|(_, b)| b.account_id == a.id).map(|(k, _)| k.as_str()).collect();
    let email = a.email.as_deref().filter(|e| !e.is_empty());
    let mut out: Vec<Place> = profiles
        .iter()
        .map(|p| {
            let evidence = if saved.0.get(&a.id).is_some_and(|s| s.browser == p.browser && s.profile_dir == p.profile_dir) {
                Evidence::Remembered
            } else {
                let same = email.zip(p.google_email.as_deref()).is_some_and(|(a, b)| a.eq_ignore_ascii_case(b));
                extension_evidence(&profile_path(p), &installs).max(if same { Evidence::SameEmail } else { Evidence::None })
            };
            Place {
                browser: p.browser.clone(),
                profile_dir: p.profile_dir.clone(),
                name: p.display_name.clone().filter(|n| !n.is_empty()).unwrap_or_else(|| p.profile_dir.clone()),
                google_email: p.google_email.clone().filter(|e| !e.is_empty()),
                evidence,
            }
        })
        .collect();
    out.sort_by_key(|p| std::cmp::Reverse(p.evidence));
    out
}

/// A scanned account's own profile; `None` for one that stores no profile.
pub fn own(a: &Account) -> Option<Place> {
    (a.source == AccountSource::Browser && !a.chrome_profile_path.is_empty()).then(|| Place {
        browser: a.browser.clone(),
        profile_dir: a.chrome_profile_path.clone(),
        name: a.chrome_profile_name.clone().filter(|n| !n.is_empty()).unwrap_or_else(|| a.chrome_profile_path.clone()),
        google_email: None,
        evidence: Evidence::Remembered,
    })
}

/// [`places`] on this PC.
pub fn current(a: &Account, sources: &ExtensionSources) -> Vec<Place> {
    let Some(local) = std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty()) else { return Vec::new() };
    places(a, sources, &discover_windows_profiles_under(Path::new(&local)), &load(&remembered_path()))
}

/// The profile `a` is known to use, without asking: its own, the remembered one, or the one
/// whose extension feeds it.
pub fn known(a: &Account, sources: &ExtensionSources) -> Option<Place> {
    own(a).or_else(|| current(a, sources).into_iter().next().filter(|p| p.evidence >= Evidence::Extension))
}

#[cfg(test)]
mod tests {
    use super::*;
    use claude_dashboard_core::extension_sources::Binding;

    fn account(json: &str) -> Account {
        Account::from_json_object(json).unwrap()
    }

    fn pasted() -> Account {
        account(r#"{"id":"p","name":"p","email":"P@x.com","chromeProfilePath":"","plan":"Pro","status":"active","source":"manual"}"#)
    }

    fn profile(root: &Path, dir: &str, name: Option<&str>, google: Option<&str>) -> WindowsProfile {
        WindowsProfile {
            browser: Browser::Chrome,
            profile_dir: dir.into(),
            display_name: name.map(Into::into),
            google_email: google.map(Into::into),
            cookies_db: root.join(dir).join("Cookies"),
            local_state: root.join("Local State"),
        }
    }

    #[test]
    fn the_likeliest_profile_comes_first() {
        let d = tempfile::tempdir().unwrap();
        let profiles = [
            profile(d.path(), "Default", Some("Home"), None),
            profile(d.path(), "Profile 1", None, Some("p@X.com")),
            profile(d.path(), "Profile 2", Some("Work"), None),
            profile(d.path(), "Profile 3", Some("Old"), None),
            profile(d.path(), "Profile 4", None, None),
        ];
        std::fs::create_dir_all(d.path().join("Profile 4").join("Local Extension Settings").join(known_ids()[0])).unwrap();
        let store = d.path().join("Profile 2").join("Local Extension Settings").join(known_ids()[0]);
        std::fs::create_dir_all(&store).unwrap();
        std::fs::write(store.join("000003.log"), b"\x01\xffinstallId\"inst-1\"\x00").unwrap();
        let mut sources = ExtensionSources::default();
        sources.bindings.insert("inst-1".into(), Binding { account_id: "p".into(), browser: "chrome".into() });
        sources.bindings.insert("inst-2".into(), Binding { account_id: "other".into(), browser: "chrome".into() });

        let file = d.path().join("login-profiles.json");
        let order = |saved: &Remembered| {
            places(&pasted(), &sources, &profiles, saved).into_iter().map(|p| (p.profile_dir, p.evidence)).collect::<Vec<_>>()
        };
        assert_eq!(
            order(&load(&file)),
            [
                ("Profile 2".to_string(), Evidence::Extension),
                ("Profile 1".into(), Evidence::SameEmail),
                ("Profile 4".into(), Evidence::HasExtension),
                ("Default".into(), Evidence::None),
                ("Profile 3".into(), Evidence::None),
            ]
        );
        let all = places(&pasted(), &sources, &profiles, &Remembered::default());
        assert_eq!((all[0].label().as_str(), all[0].detail()), ("Google Chrome profile \"Work\"", "Profile 2"));
        assert_eq!((all[1].label().as_str(), all[1].detail()), ("Google Chrome profile \"Profile 1\"", "p@X.com"));

        let old = places(&pasted(), &sources, &profiles, &Remembered::default()).pop().unwrap();
        remember_in(&file, "gone", &old, &["gone"]).unwrap();
        remember_in(&file, "p", &old, &["p"]).unwrap();
        assert_eq!(load(&file).0.keys().collect::<Vec<_>>(), ["p"], "a removed account is dropped");
        assert_eq!(order(&load(&file))[0], ("Profile 3".to_string(), Evidence::Remembered));
    }

    #[test]
    fn only_a_scanned_account_has_its_own_profile() {
        let scanned = account(r#"{"id":"s","name":"s","chromeProfilePath":"Profile 2","browser":"edge","plan":"Pro","status":"active"}"#);
        assert_eq!(own(&scanned).unwrap().label(), "Microsoft Edge profile \"Profile 2\"");
        assert_eq!(own(&pasted()), None);
    }

    #[test]
    fn a_corrupt_file_reads_as_nothing_remembered() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("login-profiles.json");
        std::fs::write(&file, "{").unwrap();
        assert_eq!(load(&file), Remembered::default());
    }
}
