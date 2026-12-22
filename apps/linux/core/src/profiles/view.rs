//! What the views read per profile (port of macOS `DashboardViewModel+Profiles`'s members, general
//! dashboard and profile-scoped controls, `OverviewScope` and the flyout's profile tabs). Reads
//! the last refresh only: no I/O, except the setters, which save.

use std::collections::HashSet;

use super::coordinator::ProfileCoordinator;
use super::{Profile, DEFAULT_PROFILE_ID};
use crate::auto_switch::{is_in_toggle_zone, priority_baseline, Priority};
use crate::auto_switch_controller::usage_of;
use crate::cc_switch::switcher::Availability;
use crate::rows::{sort_rows, DisplayRow};

/// One entry of a card's Switch menu on the general dashboard: a profile that contains the
/// account and where Switch is offered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SwitchTarget {
    pub profile_id: String,
    pub profile_name: String,
    pub availability: Availability,
}

impl SwitchTarget {
    /// Tooltip of the plain Switch button (the account's only target), naming the profile unless
    /// it is Default.
    pub fn button_help(&self) -> String {
        let help = self.availability.help().unwrap_or_default();
        if self.profile_id == DEFAULT_PROFILE_ID {
            help.into()
        } else {
            format!("{}. {help}", self.menu_label())
        }
    }

    /// The menu item when the account has two targets or more.
    pub fn menu_label(&self) -> String {
        format!("Switch {} to this account", self.profile_name)
    }
}

impl ProfileCoordinator {
    // ---- Members ----

    /// The profile's cards: its members among `rows`, sorted inside the profile (pinned, then,
    /// when no member is pinned, the account Claude Code uses there, then burn rate), with
    /// `is_active_claude_code` meaning active in this profile.
    pub fn member_rows(&self, profile_id: &str, rows: &[DisplayRow], now: f64) -> Vec<DisplayRow> {
        let Some(profile) = self.store().profile(profile_id) else { return Vec::new() };
        let mut members: Vec<DisplayRow> = rows.iter().filter(|r| profile.contains(&r.account_id)).cloned().collect();
        for r in &mut members {
            r.is_active_claude_code = self.is_active(&r.account_id, profile_id);
        }
        sort_rows(&mut members, now);
        members
    }

    /// The account the tray icon stands for, among the selected profile's members: the pinned
    /// one with usage, else the active one with usage, else the first with usage; with no usage
    /// anywhere the same order without that condition.
    pub fn menu_bar_row(&self, rows: &[DisplayRow], now: f64) -> Option<DisplayRow> {
        menu_bar_choice(&self.member_rows(&self.store().selected_id(), rows, now)).cloned()
    }

    /// The account belongs to no profile. Still refreshed, never an auto switch candidate.
    pub fn is_in_no_profile(&self, account_id: &str) -> bool {
        self.store().profiles_containing(account_id).is_empty()
    }

    /// `rows` with the accounts in no profile moved last (sidebar and general dashboard).
    pub fn rows_members_first(&self, rows: &[DisplayRow]) -> Vec<DisplayRow> {
        let (mut placed, unplaced): (Vec<_>, Vec<_>) =
            rows.iter().cloned().partition(|r| !self.is_in_no_profile(&r.account_id));
        placed.extend(unplaced);
        placed
    }

    /// Where the general dashboard's Switch can act: the profiles that contain the account and
    /// offer a Switch. Two or more make the button a menu.
    pub fn switch_targets(&self, account_id: &str) -> Vec<SwitchTarget> {
        self.store()
            .profiles_containing(account_id)
            .into_iter()
            .filter_map(|p| {
                let availability = self.availability(account_id, &p.id)?;
                availability.help()?;
                Some(SwitchTarget { profile_id: p.id, profile_name: p.name, availability })
            })
            .collect()
    }

    /// The profiles holding the account whose auto switch excludes it (the read-only marker).
    pub fn excluded_profiles(&self, account_id: &str) -> Vec<Profile> {
        let mut profiles = self.store().profiles_containing(account_id);
        profiles.retain(|p| p.auto_switch.excluded.contains(account_id));
        profiles
    }

    // ---- Profile-scoped controls ----

    /// A home tick needs a member that is active in the profile or one auto switch could move
    /// to, with usage loaded, and not excluded.
    pub fn can_tick_home(&self, row: &DisplayRow, profile: &Profile) -> bool {
        profile.contains(&row.account_id)
            && (self.availability(&row.account_id, &profile.id) == Some(Availability::Ready)
                || self.is_active(&row.account_id, &profile.id))
            && usage_of(row).is_some()
            && !profile.auto_switch.excluded.contains(&row.account_id)
    }

    /// The home (bolt) control shows only while that profile's auto switch is on.
    pub fn shows_home_control(&self, row: &DisplayRow, profile: &Profile) -> bool {
        profile.contains(&row.account_id)
            && profile.auto_switch.is_enabled
            && (self.can_tick_home(row, profile)
                || profile.auto_switch.priority_account_id.as_ref() == Some(&row.account_id))
    }

    /// Ticks the account (moving the tick off any other one) or unticks it. Members only.
    /// Evaluate afterwards: it may be due now.
    pub fn toggle_home(&self, row: &DisplayRow, profile_id: &str, now: f64) {
        let id = &row.account_id;
        let baseline = usage_of(row).and_then(|u| {
            if self.is_active(id, profile_id) { Some(priority_baseline(&u, now)) } else { u.five_hour.resets_at }
        });
        if !self.store().profile(profile_id).is_some_and(|p| p.contains(id)) {
            return;
        }
        self.store().update_auto_switch(profile_id, |s| {
            let ticked = s.priority_account_id.as_ref() == Some(id);
            s.set_priority((!ticked).then(|| Priority { account_id: id.clone(), baseline }));
        });
    }

    /// Excluding also unticks the home account. Members only. Evaluate afterwards: an included
    /// account may be a target now.
    pub fn set_excluded(&self, account_id: &str, on: bool, profile_id: &str) {
        if self.store().profile(profile_id).is_some_and(|p| p.contains(account_id)) {
            self.store().update_auto_switch(profile_id, |s| s.set_excluded(account_id, on));
        }
    }

    /// The profile's active account is in the toggle zone. Outside it the flyout footer dims an
    /// on toggle.
    pub fn is_near_limit(&self, rows: &[DisplayRow], profile: &Profile) -> bool {
        rows.iter()
            .find(|r| self.is_active(&r.account_id, &profile.id))
            .and_then(usage_of)
            .is_some_and(|u| is_in_toggle_zone(&u, &profile.auto_switch.thresholds()))
    }
}

/// The flyout footer shows the profile's auto switch toggle: always while it is on, and while off
/// when the user lets it.
pub fn shows_auto_switch_toggle(profile: &Profile) -> bool {
    profile.auto_switch.is_enabled || profile.auto_switch.show_widget_toggle
}

/// `ProfileCoordinator::menu_bar_row`'s choice among sorted member rows.
pub fn menu_bar_choice(members: &[DisplayRow]) -> Option<&DisplayRow> {
    let has_usage = |r: &&DisplayRow| r.five_hour.is_some();
    let pinned = members.iter().find(|r| r.is_pinned);
    let active = members.iter().find(|r| r.is_active_claude_code);
    pinned
        .filter(has_usage)
        .or(active.filter(has_usage))
        .or_else(|| members.iter().find(has_usage))
        .or(pinned)
        .or(active)
        .or(members.first())
}

/// The profile the flyout views: the tab the user clicked while it exists, else the selected one.
/// Forget `requested` when the flyout closes. Viewing never changes the selected profile.
pub fn viewed_profile_id(requested: Option<&str>, profiles: &[Profile], selected_id: &str) -> String {
    requested.filter(|id| profiles.iter().any(|p| p.id == *id)).unwrap_or(selected_id).to_string()
}

/// Which accounts the Overview pane shows (macOS `OverviewScope`). Stored as "" for All, else the
/// profile's id; an id no profile has reads as All, so the pane never goes blank.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OverviewScope {
    All,
    Profile(String),
}

impl OverviewScope {
    pub fn from_stored(stored: &str, profiles: &[Profile]) -> Self {
        if profiles.iter().any(|p| p.id == stored) {
            OverviewScope::Profile(stored.to_string())
        } else {
            OverviewScope::All
        }
    }

    pub fn stored(&self) -> &str {
        match self {
            OverviewScope::All => "",
            OverviewScope::Profile(id) => id,
        }
    }

    /// `all_ids` filtered to the scope's members, in `all_ids` order, so an account keeps its line
    /// colour across scopes. A profile not in `profiles` gives them all.
    pub fn account_ids(&self, all_ids: &[String], profiles: &[Profile]) -> Vec<String> {
        let OverviewScope::Profile(id) = self else { return all_ids.to_vec() };
        let Some(profile) = profiles.iter().find(|p| p.id == *id) else { return all_ids.to_vec() };
        let members: HashSet<&String> = profile.account_ids.iter().collect();
        all_ids.iter().filter(|a| members.contains(a)).cloned().collect()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::extension_sources::ExtensionSources;
    use crate::model::{Account, AccountStatus};
    use crate::profiles::ProfileAutoSwitchSettings;
    use crate::rows::{build_rows, BuildInput, WindowView};
    use std::collections::HashMap;

    pub(crate) fn account(id: &str) -> Account {
        Account::from_json_object(&format!(
            r#"{{"id":"{id}","name":"{id}","email":"{id}@x.com","chromeProfilePath":"","plan":"Pro","status":"active"}}"#
        ))
        .unwrap()
    }

    /// A row at `five`% of its 5h window (no windows when negative), 7d at 10%.
    pub(crate) fn row(id: &str, five: f64) -> DisplayRow {
        let mut rows = build_rows(BuildInput {
            accounts: &[account(id)],
            usage_by_account: &HashMap::new(),
            errors: &HashMap::new(),
            sources: &ExtensionSources::default(),
            now_unix_s: 0.0,
            active_claude_code_email: None,
        });
        let mut r = rows.remove(0);
        let window = |u| Some(WindowView { utilization: u, resets_at_unix: None, is_limited: u >= 100.0 });
        if five >= 0.0 {
            (r.five_hour, r.seven_day) = (window(five), window(10.0));
        }
        assert_eq!(r.status, AccountStatus::Active);
        r
    }

    fn profile(id: &str, members: &[&str]) -> Profile {
        Profile {
            id: id.into(),
            name: id.into(),
            config_dir: Some(format!("/{id}")),
            account_ids: members.iter().map(|s| s.to_string()).collect(),
            auto_switch: ProfileAutoSwitchSettings::default(),
        }
    }

    #[test]
    fn menu_bar_order() {
        let choose = |f: &dyn Fn(&mut Vec<DisplayRow>)| {
            let mut rows = vec![row("a", 50.0), row("b", 40.0), row("c", 30.0)];
            f(&mut rows);
            menu_bar_choice(&rows).map(|r| r.account_id.clone())
        };
        assert_eq!(choose(&|_| {}).as_deref(), Some("a"));
        assert_eq!(choose(&|r| r[1].is_active_claude_code = true).as_deref(), Some("b"));
        assert_eq!(choose(&|r| (r[1].is_active_claude_code, r[2].is_pinned) = (true, true)).as_deref(), Some("c"));
        assert_eq!(choose(&|r| (r[2].is_pinned, r[2].five_hour) = (true, None)).as_deref(), Some("a"));
        let none = |r: &mut Vec<DisplayRow>| r.iter_mut().for_each(|r| r.five_hour = None);
        assert_eq!(choose(&none).as_deref(), Some("a"));
        assert_eq!(choose(&|r| { none(r); r[1].is_active_claude_code = true }).as_deref(), Some("b"));
        assert_eq!(choose(&|r| r.clear()), None);
    }

    #[test]
    fn switch_target_help() {
        let t = |id: &str, name: &str| SwitchTarget { profile_id: id.into(), profile_name: name.into(), availability: Availability::Ready };
        assert_eq!(t(DEFAULT_PROFILE_ID, "Default").button_help(), "Use this account in Claude Code");
        assert_eq!(t("P", "Work").button_help(), "Switch Work to this account. Use this account in Claude Code");
    }

    #[test]
    fn toggle_visibility() {
        let mut p = profile("P", &[]);
        assert!(shows_auto_switch_toggle(&p));
        p.auto_switch.is_enabled = false;
        assert!(shows_auto_switch_toggle(&p));
        p.auto_switch.show_widget_toggle = false;
        assert!(!shows_auto_switch_toggle(&p));
        p.auto_switch.is_enabled = true;
        assert!(shows_auto_switch_toggle(&p));
    }

    #[test]
    fn viewed_profile_falls_back_to_the_selected_one() {
        let list = [profile("P", &[]), profile("Q", &[])];
        assert_eq!(viewed_profile_id(None, &list, "P"), "P");
        assert_eq!(viewed_profile_id(Some("Q"), &list, "P"), "Q");
        assert_eq!(viewed_profile_id(Some("GONE"), &list, "P"), "P");
    }

    #[test]
    fn overview_scope() {
        let list = [profile("P", &["c", "a", "gone"]), profile("E", &[])];
        let all: Vec<String> = ["a", "b", "c"].map(String::from).into();
        let ids = |stored: &str| OverviewScope::from_stored(stored, &list).account_ids(&all, &list);
        assert_eq!(ids(""), all);
        assert_eq!(ids("P"), ["a", "c"], "full-list order, stale member dropped");
        assert!(ids("E").is_empty());
        assert_eq!(OverviewScope::from_stored("DELETED", &list), OverviewScope::All);
        assert_eq!(OverviewScope::Profile("DELETED".into()).account_ids(&all, &list), all);
        for scope in [OverviewScope::All, OverviewScope::Profile("P".into())] {
            assert_eq!(OverviewScope::from_stored(scope.stored(), &list), scope);
        }
    }
}
