//! A profile and its auto switch settings (port of macOS `Models/Profile.swift` and
//! `AutoSwitchSettings`).

use std::collections::{BTreeSet, HashSet};

use serde::{Deserialize, Serialize};

use crate::auto_switch::{Priority, Thresholds};
use crate::settings::{
    Settings, AUTO_SWITCH_FIVE_HOUR_RANGE, AUTO_SWITCH_SEVEN_DAY_RANGE, DEFAULT_AUTO_SWITCH_FIVE_HOUR,
    DEFAULT_AUTO_SWITCH_SEVEN_DAY,
};

/// Fixed id of the Default profile (`~/.claude`).
pub const DEFAULT_PROFILE_ID: &str = "00000000-0000-0000-0000-00000000DEF0";

/// One profile's auto switch settings. Missing keys decode to the defaults, so a build that adds
/// a field still reads older data; an out-of-range threshold reads as its default.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ProfileAutoSwitchSettings {
    pub is_enabled: bool,
    pub five_hour_threshold: i64,
    pub seven_day_threshold: i64,
    /// Lets the flyout footer show the toggle while auto switch is off.
    pub show_widget_toggle: bool,
    /// The home account (bolt).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub priority_account_id: Option<String>,
    /// Its 5h `resetsAt`, Unix seconds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub priority_baseline: Option<f64>,
    /// Accounts auto switch never moves Claude Code to (a manual Switch still can).
    pub excluded: BTreeSet<String>,
}

impl Default for ProfileAutoSwitchSettings {
    fn default() -> Self {
        ProfileAutoSwitchSettings {
            is_enabled: true,
            five_hour_threshold: DEFAULT_AUTO_SWITCH_FIVE_HOUR,
            seven_day_threshold: DEFAULT_AUTO_SWITCH_SEVEN_DAY,
            show_widget_toggle: true,
            priority_account_id: None,
            priority_baseline: None,
            excluded: BTreeSet::new(),
        }
    }
}

impl ProfileAutoSwitchSettings {
    pub fn thresholds(&self) -> Thresholds {
        Thresholds { five_hour: self.five_hour_threshold as f64, seven_day: self.seven_day_threshold as f64 }
    }

    pub fn priority(&self) -> Option<Priority> {
        self.priority_account_id.clone().map(|account_id| Priority { account_id, baseline: self.priority_baseline })
    }

    /// Clearing the home account clears its baseline too.
    pub fn set_priority(&mut self, priority: Option<Priority>) {
        self.priority_baseline = priority.as_ref().and_then(|p| p.baseline);
        self.priority_account_id = priority.map(|p| p.account_id);
    }

    /// Excluding the home account unticks it: auto switch can't move there any more.
    pub fn set_excluded(&mut self, id: &str, on: bool) {
        if !on {
            self.excluded.remove(id);
            return;
        }
        self.excluded.insert(id.to_string());
        if self.priority_account_id.as_deref() == Some(id) {
            self.set_priority(None);
        }
    }

    /// "Reset All Settings": the home account and the excluded accounts are kept.
    pub fn reset_to_defaults(&mut self) {
        let d = ProfileAutoSwitchSettings::default();
        self.is_enabled = d.is_enabled;
        self.five_hour_threshold = d.five_hour_threshold;
        self.seven_day_threshold = d.seven_day_threshold;
        self.show_widget_toggle = d.show_widget_toggle;
    }

    /// Drops excluded ids and a home tick that are not in `ids`.
    pub(crate) fn prune(&mut self, ids: &HashSet<&str>) {
        self.excluded.retain(|e| ids.contains(e.as_str()));
        if self.priority_account_id.as_deref().is_some_and(|h| !ids.contains(h)) {
            self.set_priority(None);
        }
    }

    pub(crate) fn normalize(&mut self) {
        if !AUTO_SWITCH_FIVE_HOUR_RANGE.contains(&self.five_hour_threshold) {
            self.five_hour_threshold = DEFAULT_AUTO_SWITCH_FIVE_HOUR;
        }
        if !AUTO_SWITCH_SEVEN_DAY_RANGE.contains(&self.seven_day_threshold) {
            self.seven_day_threshold = DEFAULT_AUTO_SWITCH_SEVEN_DAY;
        }
    }

    /// The pre-profiles global keys of `settings.json`.
    pub(crate) fn from_legacy(s: &Settings) -> Self {
        ProfileAutoSwitchSettings {
            is_enabled: s.auto_switch_enabled,
            five_hour_threshold: s.auto_switch_five_hour,
            seven_day_threshold: s.auto_switch_seven_day,
            show_widget_toggle: s.auto_switch_show_widget_toggle,
            priority_account_id: s.auto_switch_priority_id.clone(),
            priority_baseline: s.auto_switch_priority_id.as_ref().and(s.auto_switch_priority_baseline),
            excluded: s.auto_switch_excluded_ids.iter().cloned().collect(),
        }
    }

    pub(crate) fn write_legacy(&self, s: &mut Settings) {
        s.auto_switch_enabled = self.is_enabled;
        s.auto_switch_five_hour = self.five_hour_threshold;
        s.auto_switch_seven_day = self.seven_day_threshold;
        s.auto_switch_show_widget_toggle = self.show_widget_toggle;
        s.auto_switch_priority_id = self.priority_account_id.clone();
        s.auto_switch_priority_baseline = self.priority_baseline;
        s.auto_switch_excluded_ids = self.excluded.iter().cloned().collect();
    }
}

/// One Claude Code config directory plus the accounts the dashboard may put in it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    pub id: String,
    pub name: String,
    /// Canonical absolute path (`config_dir::canonical`); `None` is the Default profile.
    #[serde(default)]
    pub config_dir: Option<String>,
    /// In the order the user added them.
    pub account_ids: Vec<String>,
    #[serde(default)]
    pub auto_switch: ProfileAutoSwitchSettings,
}

impl Profile {
    pub fn is_default(&self) -> bool {
        self.config_dir.is_none()
    }

    pub fn contains(&self, account_id: &str) -> bool {
        self.account_ids.iter().any(|a| a == account_id)
    }

    /// Drops the settings about accounts that are not members.
    pub(crate) fn prune(&mut self) {
        let members: HashSet<&str> = self.account_ids.iter().map(String::as_str).collect();
        self.auto_switch.prune(&members);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_keys_decode_to_defaults() {
        let p: Profile = serde_json::from_str(r#"{"id":"P","name":"n","configDir":"/x","accountIds":[],"autoSwitch":{"isEnabled":false}}"#).unwrap();
        assert_eq!(p.auto_switch, ProfileAutoSwitchSettings { is_enabled: false, ..Default::default() });
        assert!(!p.is_default());
    }

    #[test]
    fn home_and_exclude_rules() {
        let mut s = ProfileAutoSwitchSettings::default();
        s.set_priority(Some(Priority { account_id: "a".into(), baseline: Some(5.0) }));
        s.set_excluded("b", true);
        assert_eq!(s.priority().unwrap().baseline, Some(5.0));
        s.is_enabled = false;
        s.five_hour_threshold = 60;
        s.reset_to_defaults();
        assert!(s.is_enabled && s.five_hour_threshold == 95 && s.excluded.contains("b") && s.priority().is_some());
        s.set_excluded("a", true);
        assert_eq!((s.priority_account_id.clone(), s.priority_baseline), (None, None), "excluding home unticks it");
        s.set_excluded("b", false);
        assert_eq!(s.excluded.iter().collect::<Vec<_>>(), ["a"]);
    }
}
