//! Problems the profile page shows under its header, and the login modal behind a card's warning
//! icon (port of macOS `ProfileWarning` and `LoginPrompt`). Texts: `contract/profiles.md`.
//! (macOS's trailing-slash warning has no Windows counterpart: both spellings are one folder.)

use std::collections::HashSet;

use super::coordinator::ProfileCoordinator;
use super::runtime::RuntimeState;
use super::Profile;
use crate::cc_switch::switcher::Availability;
use crate::login_expiry::{day_phrase, state, LoginExpiryState};
use crate::model::{Account, AccountSource};
use crate::rows::DisplayRow;

/// A member named in a warning: the account and the email (or name) shown for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoginMember {
    pub account_id: String,
    pub email: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProfileWarning {
    /// The profile's folder does not exist.
    FolderMissing { path: String },
    /// The folder's login is a copy of the one in another profile.
    CopiedChain { from_profile_name: String },
    /// The folder's active login is not a member. `known_account_id`: it is one of the app's
    /// accounts (the page offers "Add to profile").
    ActiveNotMember { email: String, known_account_id: Option<String> },
    /// A member's login expires within a week or has expired. `is_active`: the folder's Claude
    /// Code uses it (renewed by /login, not Renew Login).
    LoginExpiring { member: LoginMember, state: LoginExpiryState, is_active: bool },
    /// Members auto switch cannot move Claude Code to: no saved login in this profile. Each email
    /// opens that account's Sign In modal (`linked_message`).
    NotCaptured { members: Vec<LoginMember> },
}

impl ProfileWarning {
    pub fn message(&self) -> String {
        match self {
            ProfileWarning::FolderMissing { path } => format!("Folder not found: {path}"),
            ProfileWarning::CopiedChain { from_profile_name } => {
                format!("This folder's login was copied from {from_profile_name}. Sign in again in this folder.")
            }
            ProfileWarning::ActiveNotMember { email, known_account_id: None } => {
                format!("Signed in as {email}, not in your accounts. Add it first.")
            }
            ProfileWarning::ActiveNotMember { email, .. } => {
                format!("Claude Code here uses {email}, which is not in this profile.")
            }
            ProfileWarning::LoginExpiring { member, state, is_active } => {
                let (head, tail) = match state {
                    LoginExpiryState::Expiring(days) => (
                        format!("expires in {}.", day_phrase(*days)),
                        "Renew it so Auto Switch can keep using it.",
                    ),
                    _ => ("has expired.".to_string(), "Auto Switch skips it until you renew it."),
                };
                let tail = if *is_active { "Run /login in Claude Code with it." } else { tail };
                format!("Claude Code login for {} {head} {tail}", member.email)
            }
            ProfileWarning::NotCaptured { .. } => self.linked_message().into_iter().map(|(text, _)| text).collect(),
        }
    }

    /// `message` in pieces, each with the account whose Sign In modal it opens (the emails of
    /// `NotCaptured`), else `None`.
    pub fn linked_message(&self) -> Vec<(String, Option<String>)> {
        let ProfileWarning::NotCaptured { members } = self else { return vec![(self.message(), None)] };
        let mut out = vec![("Auto Switch can't move Claude Code to ".to_string(), None)];
        for (i, m) in members.iter().enumerate() {
            if i > 0 {
                out.push((", ".into(), None));
            }
            out.push((m.email.clone(), Some(m.account_id.clone())));
        }
        let them = if members.len() == 1 { "it" } else { "each" };
        out.push((format!(" yet: no saved login. Press Switch on {them} once to sign in."), None));
        out
    }

    /// The ones the flyout banner shows.
    pub fn is_about_login(&self) -> bool {
        matches!(self, ProfileWarning::LoginExpiring { .. } | ProfileWarning::NotCaptured { .. })
    }

    /// The profile's warnings, in display order. `copied_from_name`: the name of the profile
    /// `found.copied_chain_from` names. `members`: its rows, in display order. Emails compare
    /// case-insensitively. A missing saved login is reported only while the profile's auto switch
    /// is on, and not for an excluded member.
    pub fn make(
        profile: &Profile,
        found: &RuntimeState,
        copied_from_name: Option<String>,
        members: &[DisplayRow],
        accounts: &[Account],
        now: f64,
    ) -> Vec<ProfileWarning> {
        let mut list = Vec::new();
        if let (Some(path), true) = (&profile.config_dir, found.folder_missing) {
            list.push(ProfileWarning::FolderMissing { path: path.clone() });
        }
        if let Some(from_profile_name) = copied_from_name {
            list.push(ProfileWarning::CopiedChain { from_profile_name });
        }
        let is_active = |email: Option<&String>| {
            found.active_email.as_ref().zip(email).is_some_and(|(a, e)| a.eq_ignore_ascii_case(e))
        };
        if let Some(email) = &found.active_email {
            if !members.iter().any(|m| is_active(m.email.as_ref())) {
                let known = accounts.iter().find(|a| is_active(a.email.as_ref()));
                list.push(ProfileWarning::ActiveNotMember {
                    email: email.clone(),
                    known_account_id: known.map(|a| a.id.clone()),
                });
            }
        }
        for m in members {
            let state = state(found.login_deadlines.get(&m.account_id).copied(), now);
            if state != LoginExpiryState::Ok {
                list.push(ProfileWarning::LoginExpiring {
                    member: member(m),
                    state,
                    is_active: is_active(Some(m.email.as_ref().unwrap_or(&m.name))),
                });
            }
        }
        let is_unreachable = |m: &&DisplayRow| {
            found.availability.get(&m.account_id) == Some(&Availability::NotCaptured)
                && !profile.auto_switch.excluded.contains(&m.account_id)
        };
        let missing: Vec<LoginMember> = if profile.auto_switch.is_enabled {
            members.iter().filter(is_unreachable).map(member).collect()
        } else {
            Vec::new()
        };
        if !missing.is_empty() {
            list.push(ProfileWarning::NotCaptured { members: missing });
        }
        list
    }
}

fn member(r: &DisplayRow) -> LoginMember {
    LoginMember { account_id: r.account_id.clone(), email: r.email.clone().unwrap_or_else(|| r.name.clone()) }
}

impl ProfileCoordinator {
    /// The warnings under the profile page's header, as of the last refresh.
    pub fn profile_warnings(&self, profile_id: &str, rows: &[DisplayRow], now: f64) -> Vec<ProfileWarning> {
        let (Some(profile), Some(runtime)) = (self.store().profile(profile_id), self.runtime(profile_id)) else {
            return Vec::new();
        };
        let found = runtime.state();
        let copied_from = found.copied_chain_from.as_ref().map(|id| {
            self.store().profile(id).map_or_else(|| "another profile".to_string(), |p| p.name)
        });
        let members = self.member_rows(profile_id, rows, now);
        ProfileWarning::make(&profile, &found, copied_from, &members, &self.accounts(), now)
    }

    /// The flyout banner's: the login warnings only.
    pub fn login_warnings(&self, profile_id: &str, rows: &[DisplayRow], now: f64) -> Vec<ProfileWarning> {
        self.profile_warnings(profile_id, rows, now).into_iter().filter(ProfileWarning::is_about_login).collect()
    }

    /// The login modal for the account in the profile; `None` when its login there is usable.
    pub fn login_prompt(&self, account_id: &str, profile_id: &str) -> Option<LoginPrompt> {
        let account = self.accounts().iter().find(|a| a.id == account_id).cloned()?;
        LoginPrompt::make(&account, self.availability(account_id, profile_id), &self.store().profile(profile_id)?)
    }
}

/// The modal behind a card's login warning icon: why the account has no usable Claude Code login
/// in the profile, and a Sign In button (`ProfileCoordinator::begin_login_renewal`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoginPrompt {
    pub account_id: String,
    pub profile_id: String,
    pub title: &'static str,
    pub message: String,
}

pub const SIGN_IN_HELP: &str =
    "Sign this account in in its Browser profile and save the login. Claude Code is not switched.";
pub const RENEW_HELP: &str = "Sign this account in again in its Browser profile. Claude Code is not switched.";

impl LoginPrompt {
    /// `None` when the availability carries no warning (`login_warning`).
    pub fn make(account: &Account, availability: Option<Availability>, profile: &Profile) -> Option<LoginPrompt> {
        let who = account.email.as_ref().unwrap_or(&account.name);
        let name = &profile.name;
        let (title, reason) = match availability? {
            Availability::NotCaptured => (
                "No Saved Claude Code Login",
                format!(
                    "Profile \"{name}\" has no saved Claude Code login for {who}, \
                     so Auto Switch can't move Claude Code to this account."
                ),
            ),
            Availability::LoginExpired => (
                "Claude Code Login Expired",
                format!(
                    "The saved Claude Code login for {who} in profile \"{name}\" has expired \
                     (a login lasts about 30 days), so Auto Switch skips this account."
                ),
            ),
            Availability::Active | Availability::Ready | Availability::NeedsLogin => return None,
        };
        let folder = (account.source == AccountSource::Browser).then_some(&account.chrome_profile_path);
        let browser_profile = account.chrome_profile_name.as_ref().or(folder).filter(|p| !p.is_empty());
        let opens = match browser_profile {
            Some(p) => format!(
                "Sign In opens this account's Browser profile ({} profile \"{p}\") on Claude's sign-in page. \
                 Sign in there and click Authorize: the login is saved for this profile",
                account.browser.display_name()
            ),
            // An extension-fed or pasted account stores no profile.
            None => format!(
                "Sign In asks which Browser profile is signed in to claude.ai as {who}, then opens it on Claude's \
                 sign-in page. Click Authorize there: the login is saved for Claude Code profile \"{name}\""
            ),
        };
        let message = format!("{reason}\n\n{opens}. Claude Code is not switched.");
        Some(LoginPrompt { account_id: account.id.clone(), profile_id: profile.id.clone(), title, message })
    }
}

/// The card's warning for an account auto switch cannot move to; `None` when the login is usable
/// (macOS `SwitchAvailability.loginWarning`).
pub fn login_warning(a: Availability) -> Option<&'static str> {
    match a {
        Availability::NotCaptured => Some("No saved Claude Code login. Auto Switch can't move here until you sign in."),
        Availability::LoginExpired => {
            Some("The saved Claude Code login has expired. Auto Switch skips this account until you sign in again.")
        }
        _ => None,
    }
}

/// The button a member's login needs (macOS `LoginButtonKind`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoginButton {
    SignIn,
    Renew,
}

impl LoginButton {
    /// `is_expiring`: the account has a `LoginExpiring` warning and is not the active one.
    pub fn make(availability: Option<Availability>, is_expiring: bool) -> Option<LoginButton> {
        if availability == Some(Availability::NotCaptured) {
            return Some(LoginButton::SignIn);
        }
        is_expiring.then_some(LoginButton::Renew)
    }

    pub fn label(self) -> &'static str {
        match self {
            LoginButton::SignIn => "Sign In",
            LoginButton::Renew => "Renew Login",
        }
    }

    pub fn help(self) -> &'static str {
        match self {
            LoginButton::SignIn => SIGN_IN_HELP,
            LoginButton::Renew => RENEW_HELP,
        }
    }
}

/// Members whose login the profile page shows a warning for, by id (the cards' icons).
pub fn expiring_ids(warnings: &[ProfileWarning]) -> HashSet<&str> {
    warnings
        .iter()
        .filter_map(|w| match w {
            ProfileWarning::LoginExpiring { member, is_active: false, .. } => Some(member.account_id.as_str()),
            _ => None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::super::view::tests::{account, row};
    use super::*;
    use std::collections::HashMap;
    use crate::profiles::ProfileAutoSwitchSettings;

    const NOW: f64 = 1_800_000_000.0;
    const DAY: f64 = 86_400.0;

    fn profile() -> Profile {
        Profile {
            id: "P".into(),
            name: "Work".into(),
            config_dir: Some("/p".into()),
            account_ids: vec!["a".into(), "b".into(), "c".into()],
            auto_switch: ProfileAutoSwitchSettings::default(),
        }
    }

    fn make(p: &Profile, found: &RuntimeState, copied: Option<&str>) -> Vec<ProfileWarning> {
        let members = [row("a", 1.0), row("b", 1.0), row("c", 1.0)];
        let accounts = [account("a"), account("b"), account("c"), account("z")];
        ProfileWarning::make(p, found, copied.map(Into::into), &members, &accounts, NOW)
    }

    #[test]
    fn all_warnings_in_order_with_their_texts() {
        let found = RuntimeState {
            active_email: Some("Z@x.com".into()),
            availability: HashMap::from([
                ("a".into(), Availability::Ready),
                ("b".into(), Availability::NotCaptured),
                ("c".into(), Availability::NotCaptured),
            ]),
            login_deadlines: HashMap::from([("a".into(), NOW + 3.5 * DAY), ("b".into(), NOW - 1.0), ("c".into(), NOW + 8.0 * DAY)]),
            folder_missing: true,
            copied_chain_from: None,
        };
        let messages: Vec<String> = make(&profile(), &found, Some("Default")).iter().map(|w| w.message()).collect();
        assert_eq!(
            messages,
            [
                "Folder not found: /p",
                "This folder's login was copied from Default. Sign in again in this folder.",
                "Claude Code here uses Z@x.com, which is not in this profile.",
                "Claude Code login for a@x.com expires in 3 days. Renew it so Auto Switch can keep using it.",
                "Claude Code login for b@x.com has expired. Auto Switch skips it until you renew it.",
                "Auto Switch can't move Claude Code to b@x.com, c@x.com yet: no saved login. Press Switch on each once to sign in.",
            ]
        );
    }

    #[test]
    fn active_member_in_any_case_is_fine_and_renews_by_login() {
        let found = RuntimeState {
            active_email: Some("A@X.COM".into()),
            login_deadlines: HashMap::from([("a".into(), NOW + 0.5 * DAY)]),
            ..Default::default()
        };
        let list = make(&profile(), &found, None);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].message(), "Claude Code login for a@x.com expires in less than a day. Run /login in Claude Code with it.");
        assert!(list[0].is_about_login() && expiring_ids(&list).is_empty());
    }

    #[test]
    fn a_stranger_has_no_known_account() {
        let found = RuntimeState { active_email: Some("who@x.com".into()), ..Default::default() };
        let list = make(&profile(), &found, None);
        assert_eq!(list, [ProfileWarning::ActiveNotMember { email: "who@x.com".into(), known_account_id: None }]);
        assert_eq!(list[0].message(), "Signed in as who@x.com, not in your accounts. Add it first.");
        assert!(!list[0].is_about_login());
    }

    #[test]
    fn missing_logins_are_reported_only_while_auto_switch_wants_them() {
        let found = RuntimeState {
            availability: ["a", "b", "c"].map(|i| (i.to_string(), Availability::NotCaptured)).into(),
            ..Default::default()
        };
        let mut p = profile();
        p.auto_switch.set_excluded("a", true);
        p.auto_switch.set_excluded("c", true);
        let list = make(&p, &found, None);
        assert_eq!(
            list[0].linked_message(),
            [
                ("Auto Switch can't move Claude Code to ".to_string(), None),
                ("b@x.com".into(), Some("b".into())),
                (" yet: no saved login. Press Switch on it once to sign in.".into(), None),
            ]
        );
        p.auto_switch.is_enabled = false;
        assert!(make(&p, &found, None).is_empty());
    }

    #[test]
    fn login_prompt_texts() {
        let mut a = account("a");
        a.chrome_profile_name = Some("Alice".into());
        let p = LoginPrompt::make(&a, Some(Availability::NotCaptured), &profile()).unwrap();
        assert_eq!((p.title, p.profile_id.as_str()), ("No Saved Claude Code Login", "P"));
        assert_eq!(
            p.message,
            "Profile \"Work\" has no saved Claude Code login for a@x.com, so Auto Switch can't move Claude Code to this account.\n\n\
             Sign In opens this account's Browser profile (Google Chrome profile \"Alice\") on Claude's sign-in page. \
             Sign in there and click Authorize: the login is saved for this profile. Claude Code is not switched."
        );
        a.chrome_profile_name = None;
        a.chrome_profile_path = "Default".into();
        let p = LoginPrompt::make(&a, Some(Availability::LoginExpired), &profile()).unwrap();
        assert_eq!(p.title, "Claude Code Login Expired");
        assert!(p.message.contains("(Google Chrome profile \"Default\")"), "no display name: the folder. {}", p.message);
        let mut pasted = account("a");
        pasted.source = AccountSource::Manual;
        pasted.chrome_profile_path = String::new();
        let p = LoginPrompt::make(&pasted, Some(Availability::NotCaptured), &profile()).unwrap();
        assert!(p.message.contains("asks which Browser profile is signed in to claude.ai as a@x.com, then"), "{}", p.message);
        for usable in [None, Some(Availability::Active), Some(Availability::Ready), Some(Availability::NeedsLogin)] {
            assert_eq!(LoginPrompt::make(&account("a"), usable, &profile()), None);
            assert_eq!(usable.and_then(login_warning), None);
        }
        assert!(login_warning(Availability::NotCaptured).is_some());
    }

    #[test]
    fn login_buttons() {
        assert_eq!(LoginButton::make(Some(Availability::NotCaptured), true), Some(LoginButton::SignIn));
        assert_eq!(LoginButton::make(Some(Availability::Ready), true).unwrap().label(), "Renew Login");
        assert_eq!(LoginButton::make(Some(Availability::Ready), false), None);
    }
}
