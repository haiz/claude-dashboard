//! Runs the auto switch planner for one profile (port of macOS `AutoSwitchController`). Holds what
//! the planner must not: the lock and the hold (in memory only), the 10-minute failure cooldown,
//! the last event, and the Switch Log rows. Never opens a browser and never prompts.
//!
//! An evaluation has two halves, so no lock is held while a switch waits (up to 30 s):
//!
//! ```text
//! let pending = c.begin(&settings, &accounts, &busy, now, pick, &mut log)?;
//! let result = switch(&pending.account_id);
//! c.finish(pending, result, &settings, &mut log);
//! ```

use std::collections::{HashMap, HashSet};

use crate::auto_switch::{self as planner, Account, Decision, Hold, Lock, LogPoint, Priority, Reason, Snapshot, StayReason, Usage, Window};
use crate::auto_switch_log::{EntryIds, LogRow, NewEntry, Outcome, SwitchTarget, Trigger};
use crate::cc_switch::switcher::{Availability, SwitchError};
use crate::critical::{assess, CriticalAssessment, CriticalLevel, CriticalParameters};
use crate::model::AccountStatus;
use crate::profiles::ProfileAutoSwitchSettings;
use crate::reset_plan::plan_for_row;
use crate::rows::{DisplayRow, WindowView};
use crate::store::SeriesPoint;

pub const FAILURE_COOLDOWN_S: f64 = 600.0;
/// The fast poll's period while an active account is in the warning zone.
pub const FAST_POLL_S: u64 = 60;
/// 5h log rows the near-reset rule reads: well over its 6 minutes at the 60 s poll.
pub const NEAR_RESET_LOG_ROWS: usize = 20;

#[derive(Debug, Clone, PartialEq)]
pub enum EventKind {
    Switched(Reason),
    Failed(String),
    NoCandidate,
}

/// The last evaluation that did something.
#[derive(Debug, Clone, PartialEq)]
pub struct Event {
    pub kind: EventKind,
    pub account_name: Option<String>,
    pub date_unix: f64,
}

impl Event {
    pub fn text(&self) -> String {
        let name = self.account_name.as_deref().unwrap_or("account");
        match &self.kind {
            EventKind::Switched(Reason::PriorityReset) => format!("Switched to {name} after its 5h reset"),
            EventKind::Switched(Reason::Critical(level)) => format!("Switched to {name}: {} account", level.label()),
            EventKind::Switched(_) => format!("Auto-switched to {name}"),
            EventKind::Failed(reason) => format!("Could not switch to {name}: {reason}"),
            EventKind::NoCandidate => "No account to switch to".into(),
        }
    }

    pub fn is_failure(&self) -> bool {
        matches!(self.kind, EventKind::Failed(_))
    }
}

/// A decided switch the caller performs between `begin` and `finish`.
#[derive(Debug, Clone, PartialEq)]
pub struct PendingSwitch {
    pub account_id: String,
    pub reason: Reason,
    reason_text: String,
    from: Option<(String, String)>,
    target: Option<Account>,
    at: f64,
}

#[derive(Debug, Clone, Default)]
pub struct AutoSwitchController {
    /// The profile stamped on the log rows; `None` is Default.
    profile_id: Option<String>,
    pub last_event: Option<Event>,
    pub lock: Option<Lock>,
    pub hold: Option<Hold>,
    cooldown_until: HashMap<String, f64>,
    /// Set when a switch fails because of Claude Code's current login, not the target: every
    /// target would fail the same way, so auto switch pauses as a whole.
    paused_until: Option<f64>,
    /// "No candidate" repeats on every refresh until something changes; it is logged once.
    logged_no_candidate: bool,
}

impl AutoSwitchController {
    /// `profile_id`: `None` for Default.
    pub fn new(profile_id: Option<String>) -> Self {
        AutoSwitchController { profile_id, ..Default::default() }
    }

    /// A manual Switch to `id`: ends the lock and holds Claude Code there until its 5h window
    /// resets, so the critical rules do not undo the user's choice on the next refresh.
    pub fn note_manual_switch(&mut self, id: &str, usage: Option<Usage>, now: f64) {
        self.lock = None;
        self.hold = Some(make_hold(id, usage, now));
    }

    /// The Switch Log row of a Switch button press. `error`: the message the user saw, `None`
    /// for a switch that went through. Accounts as they were before the switch.
    pub fn manual_row(&self, active: Option<&Account>, target: Option<&Account>, error: Option<&str>, now: f64) -> LogRow {
        LogRow {
            entry: NewEntry {
                date_unix: now,
                trigger: Trigger::Manual,
                target: SwitchTarget::ClaudeCode,
                outcome: if error.is_none() { Outcome::Switched } else { Outcome::Failed },
                from_name: active.map(|a| a.display_name.clone()),
                to_name: target.map(|a| a.display_name.clone()),
                reason: "Manual switch".into(),
                detail: error.map(String::from).or_else(|| target.map(described)),
            },
            ids: self.ids(active.map(|a| a.id.clone()), target.map(|a| a.id.clone())),
        }
    }

    /// Decides. `None`: nothing to switch to or no reason to (a new no-candidate stretch is
    /// logged). Run `update_home_baseline` on `settings` first. `busy`: the accounts active in
    /// the other profiles in use.
    pub fn begin(
        &mut self,
        settings: &ProfileAutoSwitchSettings,
        accounts: &[Account],
        busy: &HashSet<String>,
        now: f64,
        pick_index: impl FnMut(usize) -> usize,
        log: &mut dyn FnMut(LogRow),
    ) -> Option<PendingSwitch> {
        if !settings.is_enabled || self.paused_until.is_some_and(|p| p > now) {
            return None;
        }
        self.paused_until = None;
        self.cooldown_until.retain(|_, until| *until > now);
        let active = accounts.iter().find(|a| a.is_active);
        self.lock = planner::updated_lock(self.lock.take(), active);
        self.hold = updated_hold(self.hold.take(), active, now);
        let snapshot = Snapshot {
            accounts: accounts.to_vec(),
            thresholds: settings.thresholds(),
            lock: self.lock.clone(),
            hold: self.hold.clone(),
            priority: settings.priority(),
            excluded: settings.excluded.iter().chain(self.cooldown_until.keys()).cloned().collect(),
            now,
        };
        let decision = planner::decide_shared(&snapshot, busy, pick_index);
        if decision != Decision::Stay(StayReason::NoCandidate) {
            self.logged_no_candidate = false;
        }
        let from = active.map(|a| (a.id.clone(), a.display_name.clone()));
        match decision {
            Decision::Stay(StayReason::NoCandidate) => {
                self.last_event = Some(Event { kind: EventKind::NoCandidate, account_name: None, date_unix: now });
                if !std::mem::replace(&mut self.logged_no_candidate, true) {
                    let reason = self.trigger_text(active, settings);
                    let detail = planner::skipped_candidates(accounts, &snapshot.excluded);
                    log(self.auto_row(now, Outcome::NoCandidate, from, None, reason, detail));
                }
                None
            }
            Decision::Stay(_) => None,
            Decision::SwitchTo(id, reason) => {
                let target = accounts.iter().find(|a| a.id == id).cloned();
                let reason_text = match reason {
                    Reason::PriorityReset => "Ticked account's 5h window reset".to_string(),
                    Reason::Critical(level) => {
                        let kind = if level == CriticalLevel::High { "High critical" } else { "Critical" };
                        let waste = percent(target.as_ref().map_or(0.0, |t| t.critical.waste));
                        let loss = if target.as_ref().is_some_and(|t| t.reset_plan.is_due_by_reset()) {
                            "would be left before its free reset should be used"
                        } else {
                            "would go unused"
                        };
                        format!("{kind} account's 5h window is free, {waste} of 7d {loss}")
                    }
                    Reason::Threshold(tier) => format!("{}, tier {tier}", self.trigger_text(active, settings)),
                };
                Some(PendingSwitch { account_id: id, reason, reason_text, from, target, at: now })
            }
        }
    }

    /// Records how the switch `begin` asked for went: cooldown or pause on a failure, lock and
    /// hold on success, one log row either way.
    pub fn finish(
        &mut self,
        p: PendingSwitch,
        result: Result<(), SwitchError>,
        settings: &ProfileAutoSwitchSettings,
        log: &mut dyn FnMut(LogRow),
    ) {
        let to = Some((p.account_id.clone(), p.target.as_ref().map(|t| t.display_name.clone())));
        let account_name = p.target.as_ref().map(|t| t.display_name.clone());
        if let Err(e) = result {
            if is_active_login_error(&e) {
                self.paused_until = Some(p.at + FAILURE_COOLDOWN_S);
            } else {
                self.cooldown_until.insert(p.account_id, p.at + FAILURE_COOLDOWN_S);
            }
            self.last_event = Some(Event { kind: EventKind::Failed(describe(&e)), account_name, date_unix: p.at });
            log(self.auto_row(p.at, Outcome::Failed, p.from, to, p.reason_text, Some(describe(&e))));
            return;
        }
        let usage = p.target.as_ref().and_then(|t| t.usage);
        self.lock = usage.and_then(|u| planner::make_lock(&p.account_id, &u, &settings.thresholds()));
        self.hold = matches!(p.reason, Reason::Critical(_)).then(|| make_hold(&p.account_id, usage, p.at));
        self.last_event = Some(Event { kind: EventKind::Switched(p.reason), account_name, date_unix: p.at });
        log(self.auto_row(p.at, Outcome::Switched, p.from, to, p.reason_text, p.target.as_ref().map(described)));
    }

    fn ids(&self, from_id: Option<String>, to_id: Option<String>) -> EntryIds {
        EntryIds { profile_id: self.profile_id.clone(), from_id, to_id }
    }

    fn auto_row(
        &self,
        now: f64,
        outcome: Outcome,
        from: Option<(String, String)>,
        to: Option<(String, Option<String>)>,
        reason: String,
        detail: Option<String>,
    ) -> LogRow {
        let (from_id, from_name) = from.unzip();
        let (to_id, to_name) = to.unzip();
        LogRow {
            entry: NewEntry {
                date_unix: now,
                trigger: Trigger::Auto,
                target: SwitchTarget::ClaudeCode,
                outcome,
                from_name,
                to_name: to_name.flatten(),
                reason,
                detail,
            },
            ids: self.ids(from_id, to_id),
        }
    }

    /// The active account's windows at or over their limit (the lock's 100 included), e.g.
    /// "5h 96% >= 95%". Falls back to both windows' usage when none is over.
    fn trigger_text(&self, active: Option<&Account>, settings: &ProfileAutoSwitchSettings) -> String {
        let Some((active, u)) = active.and_then(|a| a.usage.map(|u| (a, u))) else {
            return "Claude Code's account has no usage".into();
        };
        let limits = planner::effective_thresholds(&active.id, &settings.thresholds(), self.lock.as_ref());
        let over: Vec<String> = [("5h", u.five_hour.utilization, limits.five_hour), ("7d", u.seven_day.utilization, limits.seven_day)]
            .into_iter()
            .filter(|(_, v, l)| v >= l)
            .map(|(w, v, l)| format!("{w} {} >= {}", percent(v), percent(l)))
            .collect();
        if over.is_empty() { usage_text(active) } else { over.join(", ") }
    }
}

/// While the home account is active, moves its baseline to the window Claude Code uses, so
/// leaving it waits for that window's reset. Runs even while auto switch is off. (macOS also
/// prunes gone accounts here; in Rust only `ProfileStore::reconcile` does, so a refresh that read
/// no rows is never taken for a removal.)
pub fn update_home_baseline(s: &mut ProfileAutoSwitchSettings, accounts: &[Account], now: f64) {
    let Some(p) = s.priority() else { return };
    let Some(home) = accounts.iter().find(|a| a.id == p.account_id && a.is_active && a.is_fresh) else { return };
    let Some(u) = home.usage else { return };
    s.set_priority(Some(Priority { baseline: Some(planner::priority_baseline(&u, now)), ..p }));
}

/// True while auto switch is on and the active account is in the warning zone.
pub fn should_fast_poll(s: &ProfileAutoSwitchSettings, accounts: &[Account]) -> bool {
    let Some(active) = accounts.iter().find(|a| a.is_active) else { return false };
    s.is_enabled && active.is_fresh && active.usage.is_some_and(|u| planner::is_in_warning_zone(&u, &s.thresholds()))
}

/// Until the account's 5h reset, or a full window from now when its window has not started
/// (or the card still shows a reset already past).
fn make_hold(id: &str, usage: Option<Usage>, now: f64) -> Hold {
    let resets = usage.and_then(|u| u.five_hour.resets_at).filter(|r| *r > now);
    Hold { account_id: id.to_string(), until: resets.unwrap_or(now + planner::FIVE_HOUR_WINDOW_S) }
}

/// The hold covers the first 5h window the held account runs after the switch. While that
/// window has not started, `until` slides a full window ahead; once it starts before
/// `until`, `until` becomes its real reset. Dropped once Claude Code uses another account;
/// kept when no active account is detected (a failed read of Claude Code's login).
fn updated_hold(hold: Option<Hold>, active: Option<&Account>, now: f64) -> Option<Hold> {
    let mut hold = hold?;
    let Some(active) = active else { return Some(hold) };
    if active.id != hold.account_id {
        return None;
    }
    let Some(u) = active.usage.filter(|_| active.is_fresh && now < hold.until) else { return Some(hold) };
    match u.five_hour.resets_at {
        Some(resets) => {
            if resets - planner::FIVE_HOUR_WINDOW_S < hold.until {
                hold.until = resets;
            }
        }
        None => hold.until = hold.until.max(now + planner::FIVE_HOUR_WINDOW_S),
    }
    Some(hold)
}

fn is_active_login_error(e: &SwitchError) -> bool {
    matches!(e, SwitchError::ActiveAccountNotInDashboard(_) | SwitchError::ActiveAccountUnknown)
}

fn describe(e: &SwitchError) -> String {
    match e {
        SwitchError::NotCaptured | SwitchError::LoginExpired => "it needs a browser sign-in first".into(),
        SwitchError::ActiveAccountNotInDashboard(_) | SwitchError::ActiveAccountUnknown => {
            "Claude Code's current login is not a dashboard account".into()
        }
        other => other.log_name().into(),
    }
}

fn described(a: &Account) -> String {
    format!("{}: {}", a.display_name, usage_text(a))
}

fn usage_text(a: &Account) -> String {
    format!("5h {}, 7d {}", percent(a.five_hour()), percent(a.seven_day()))
}

fn percent(v: f64) -> String {
    format!("{}%", v.round() as i64)
}

// ---- Rows to planner accounts ----

/// A row's 5h and 7d windows; `None` unless both are known.
pub fn usage_of(r: &DisplayRow) -> Option<Usage> {
    let w = |v: &WindowView| Window { utilization: v.utilization, resets_at: v.resets_at_unix };
    Some(Usage { five_hour: w(r.five_hour.as_ref()?), seven_day: w(r.seven_day.as_ref()?) })
}

/// One row as auto switch sees it (macOS `autoSwitchAccount`): fresh means the last fetch
/// succeeded; critical is assessed only for a fresh, active-status account.
pub fn planner_account(
    r: &DisplayRow,
    availability: Option<Availability>,
    is_active: bool,
    params: &CriticalParameters,
    now: f64,
) -> Account {
    // An expired account keeps its last numbers but no error: they are stale all the same.
    let is_fresh = r.error.is_none() && r.status != AccountStatus::Expired;
    let is_usable = r.status == AccountStatus::Active;
    let reset_plan = plan_for_row(r, params, now);
    let critical = if is_fresh && is_usable {
        assess(r.seven_day.as_ref(), reset_plan.deadline, params, now)
    } else {
        CriticalAssessment::NONE
    };
    Account {
        id: r.account_id.clone(),
        display_name: r.email.clone().unwrap_or_else(|| r.name.clone()),
        usage: usage_of(r),
        reset_plan,
        availability,
        is_usable,
        is_active,
        is_fresh,
        critical,
        five_hour_log: Vec::new(),
    }
}

/// `UsageLogStore::series_before(id, 0, now + 1, NEAR_RESET_LOG_ROWS)` for the near-reset rule.
pub fn log_points(series: &[SeriesPoint]) -> Vec<LogPoint> {
    series
        .iter()
        .map(|p| LogPoint { t: p.t_unix, utilization: p.utilization, resets_at: p.resets_at_unix })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reset_plan::{ResetAdvice, ResetPlan};

    const NOW: f64 = 1_800_000_000.0;
    const HOUR: f64 = 3600.0;

    fn acct(id: &str, five: f64, seven: f64) -> Account {
        Account {
            reset_plan: ResetPlan::week(Some(NOW + 48.0 * HOUR)),
            id: id.into(),
            display_name: format!("{id}@x.com"),
            usage: Some(Usage {
                five_hour: Window { utilization: five, resets_at: Some(NOW + HOUR) },
                seven_day: Window { utilization: seven, resets_at: Some(NOW + 48.0 * HOUR) },
            }),
            availability: Some(Availability::Ready),
            is_usable: true,
            is_active: false,
            is_fresh: true,
            critical: CriticalAssessment::NONE,
            five_hour_log: Vec::new(),
        }
    }

    fn active(id: &str, five: f64, seven: f64) -> Account {
        Account { is_active: true, availability: Some(Availability::Active), ..acct(id, five, seven) }
    }

    fn high(id: &str) -> Account {
        let mut a = acct(id, 0.0, 10.0);
        a.usage.as_mut().unwrap().five_hour.resets_at = None;
        a.critical = CriticalAssessment { level: CriticalLevel::High, waste: 12.0 };
        a
    }

    /// Drives the two halves like the coordinator does.
    struct Rig {
        c: AutoSwitchController,
        s: ProfileAutoSwitchSettings,
        log: Vec<LogRow>,
        tried: Vec<String>,
        busy: HashSet<String>,
    }

    impl Rig {
        fn new() -> Self {
            Rig {
                c: AutoSwitchController::new(Some("P".into())),
                s: ProfileAutoSwitchSettings::default(),
                log: vec![],
                tried: vec![],
                busy: HashSet::new(),
            }
        }

        fn run(&mut self, accounts: &[Account], now: f64, result: Result<(), SwitchError>) -> Option<String> {
            update_home_baseline(&mut self.s, accounts, now);
            let log = &mut self.log;
            let p = self.c.begin(&self.s, accounts, &self.busy, now, |_| 0, &mut |r| log.push(r))?;
            let id = p.account_id.clone();
            self.tried.push(id.clone());
            let ok = result.is_ok();
            self.c.finish(p, result, &self.s, &mut |r| log.push(r));
            ok.then_some(id)
        }
    }

    #[test]
    fn switches_and_logs_with_ids() {
        let mut r = Rig::new();
        assert_eq!(r.run(&[active("A", 96.0, 10.0), acct("B", 10.0, 20.0)], NOW, Ok(())).as_deref(), Some("B"));
        let row = &r.log[0];
        assert_eq!(row.ids, EntryIds { profile_id: Some("P".into()), from_id: Some("A".into()), to_id: Some("B".into()) });
        assert_eq!((row.entry.trigger, row.entry.outcome), (Trigger::Auto, Outcome::Switched));
        assert_eq!(row.entry.reason, "5h 96% >= 95%, tier 1");
        assert_eq!(row.entry.detail.as_deref(), Some("B@x.com: 5h 10%, 7d 20%"));
        assert_eq!(r.c.last_event.as_ref().unwrap().text(), "Auto-switched to B@x.com");
        assert!(r.c.hold.is_none() && r.c.lock.is_none());
    }

    #[test]
    fn off_does_nothing_but_still_moves_the_home_baseline() {
        let mut r = Rig::new();
        r.s.is_enabled = false;
        r.s.set_priority(Some(Priority { account_id: "A".into(), baseline: None }));
        assert_eq!(r.run(&[active("A", 99.0, 10.0), acct("B", 0.0, 0.0)], NOW, Ok(())), None);
        assert!(r.tried.is_empty() && r.log.is_empty());
        assert_eq!(r.s.priority_baseline, Some(NOW + HOUR));
    }

    #[test]
    fn a_home_account_without_a_row_keeps_its_tick() {
        let mut s = ProfileAutoSwitchSettings::default();
        s.set_priority(Some(Priority { account_id: "A".into(), baseline: Some(1.0) }));
        let before = s.clone();
        update_home_baseline(&mut s, &[], NOW);
        assert_eq!(s, before);
    }

    #[test]
    fn a_stale_home_account_keeps_its_baseline() {
        let mut s = ProfileAutoSwitchSettings::default();
        s.set_priority(Some(Priority { account_id: "A".into(), baseline: Some(5.0) }));
        let mut a = active("A", 0.0, 0.0);
        a.is_fresh = false;
        update_home_baseline(&mut s, &[a], NOW);
        assert_eq!(s.priority_baseline, Some(5.0));
    }

    #[test]
    fn a_failed_target_cools_down_and_the_next_one_is_tried() {
        let mut r = Rig::new();
        let list = [active("A", 96.0, 10.0), acct("B", 10.0, 10.0), acct("C", 10.0, 10.0)];
        assert_eq!(r.run(&list, NOW, Err(SwitchError::NotCaptured)), None);
        assert_eq!(r.log[0].entry.detail.as_deref(), Some("it needs a browser sign-in first"));
        assert_eq!(r.log[0].entry.outcome, Outcome::Failed);
        assert!(r.c.last_event.as_ref().unwrap().is_failure());
        r.run(&list, NOW + 60.0, Err(SwitchError::Config));
        r.run(&list, NOW + 120.0, Ok(()));
        assert_eq!(r.tried, ["B", "C"], "both cooling down at +120");
        assert_eq!(r.run(&list, NOW + FAILURE_COOLDOWN_S, Ok(())).as_deref(), Some("B"));
    }

    #[test]
    fn an_active_login_error_pauses_every_target() {
        let mut r = Rig::new();
        let list = [active("A", 96.0, 10.0), acct("B", 10.0, 10.0), acct("C", 10.0, 10.0)];
        r.run(&list, NOW, Err(SwitchError::ActiveAccountUnknown));
        assert_eq!(r.log[0].entry.detail.as_deref(), Some("Claude Code's current login is not a dashboard account"));
        assert_eq!(r.run(&list, NOW + 599.0, Ok(())), None);
        assert_eq!(r.run(&list, NOW + 600.0, Ok(())).as_deref(), Some("B"));
    }

    #[test]
    fn no_candidate_is_logged_once_per_stretch_with_the_diagnosis() {
        let mut r = Rig::new();
        r.s.set_excluded("B", true);
        let over = [active("A", 96.0, 10.0), acct("B", 10.0, 10.0)];
        r.run(&over, NOW, Ok(()));
        r.run(&over, NOW + 60.0, Ok(()));
        assert_eq!(r.log.len(), 1);
        assert_eq!(r.log[0].entry.outcome, Outcome::NoCandidate);
        assert_eq!(r.log[0].entry.detail.as_deref(), Some("Skipped: B@x.com (excluded or cooling down)"));
        assert_eq!((r.log[0].ids.from_id.as_deref(), r.log[0].ids.to_id.clone()), (Some("A"), None));
        r.run(&[active("A", 10.0, 10.0), acct("B", 10.0, 10.0)], NOW + 120.0, Ok(()));
        r.run(&over, NOW + 180.0, Ok(()));
        assert_eq!(r.log.len(), 2, "a new stretch");
    }

    #[test]
    fn busy_accounts_lose_to_idle_ones() {
        let mut r = Rig::new();
        r.busy.insert("B".into());
        let list = [active("A", 96.0, 10.0), acct("B", 0.0, 0.0), acct("C", 50.0, 50.0)];
        assert_eq!(r.run(&list, NOW, Ok(())).as_deref(), Some("C"));
        assert_eq!(r.run(&list[..2], NOW, Ok(())).as_deref(), Some("B"));
    }

    #[test]
    fn a_target_at_its_threshold_is_locked() {
        let mut r = Rig::new();
        assert_eq!(r.run(&[active("A", 97.0, 10.0), acct("B", 96.0, 10.0)], NOW, Ok(())).as_deref(), Some("B"));
        assert_eq!(r.c.lock.as_ref().unwrap().five_hour, Some(Some(NOW + HOUR)));
        assert_eq!(r.run(&[acct("A", 0.0, 0.0), active("B", 96.0, 10.0)], NOW + 60.0, Ok(())), None, "raised to 100");
    }

    #[test]
    fn a_critical_switch_holds_and_a_threshold_switch_clears_it() {
        let mut r = Rig::new();
        assert_eq!(r.run(&[active("A", 10.0, 10.0), high("B")], NOW, Ok(())).as_deref(), Some("B"));
        assert_eq!(r.c.hold, Some(Hold { account_id: "B".into(), until: NOW + 5.0 * HOUR }));
        assert!(r.log[0].entry.reason.starts_with("High critical account's 5h window is free, 12% of 7d"));
        assert_eq!(r.run(&[active("B", 96.0, 10.0), acct("A", 0.0, 0.0)], NOW + 60.0, Ok(())).as_deref(), Some("A"));
        assert_eq!(r.c.hold, None);
    }

    #[test]
    fn a_critical_reason_names_a_free_reset_deadline() {
        let reason = |plan: ResetPlan| {
            let mut r = Rig::new();
            r.run(&[active("A", 10.0, 10.0), Account { reset_plan: plan, ..high("B") }], NOW, Ok(()));
            r.log[0].entry.reason.clone()
        };
        let head = "High critical account's 5h window is free, 12% of 7d";
        assert_eq!(reason(ResetPlan::week(Some(NOW + HOUR))), format!("{head} would go unused"));
        let due = ResetPlan { deadline: Some(NOW + HOUR), advice: Some(ResetAdvice::BurnFirst { by: None }) };
        assert_eq!(reason(due), format!("{head} would be left before its free reset should be used"));
        let keep = ResetPlan { deadline: Some(NOW + HOUR), advice: Some(ResetAdvice::Keep { until: NOW + HOUR }) };
        assert_eq!(reason(keep), format!("{head} would go unused"));
    }

    #[test]
    fn a_manual_switch_holds_against_the_critical_rules() {
        let mut r = Rig::new();
        let list = [active("A", 10.0, 10.0), high("B")];
        r.c.lock = Some(Lock { account_id: "A".into(), five_hour: Some(None), seven_day: None });
        r.c.note_manual_switch("A", list[0].usage, NOW);
        assert_eq!((r.c.lock.clone(), r.c.hold.clone()), (None, Some(Hold { account_id: "A".into(), until: NOW + HOUR })));
        assert_eq!(r.run(&list, NOW + 60.0, Ok(())), None);
        // Another active account ends the hold; no detected one keeps it.
        r.run(&[acct("A", 0.0, 0.0)], NOW + 120.0, Ok(()));
        assert!(r.c.hold.is_some());
        r.run(&[active("C", 0.0, 0.0), acct("A", 0.0, 0.0)], NOW + 180.0, Ok(()));
        assert!(r.c.hold.is_none());
    }

    #[test]
    fn the_hold_follows_a_window_that_starts_after_an_idle_gap() {
        let idle = |id: &str| {
            let mut a = active(id, 0.0, 10.0);
            a.usage.as_mut().unwrap().five_hour.resets_at = None;
            a
        };
        let hold = Some(Hold { account_id: "A".into(), until: NOW + 5.0 * HOUR });
        let slid = updated_hold(hold, Some(&idle("A")), NOW + 4.0 * HOUR);
        assert_eq!(slid.as_ref().unwrap().until, NOW + 9.0 * HOUR);
        let mut started = active("A", 5.0, 10.0);
        started.usage.as_mut().unwrap().five_hour.resets_at = Some(NOW + 11.0 * HOUR);
        let real = updated_hold(slid, Some(&started), NOW + 6.5 * HOUR);
        assert_eq!(real.as_ref().unwrap().until, NOW + 11.0 * HOUR);
        // The window after that one gets no hold.
        started.usage.as_mut().unwrap().five_hour.resets_at = Some(NOW + 17.0 * HOUR);
        assert_eq!(updated_hold(real, Some(&started), NOW + 12.0 * HOUR).unwrap().until, NOW + 11.0 * HOUR);
    }

    #[test]
    fn manual_rows() {
        let c = AutoSwitchController::new(None);
        let (a, b) = (active("A", 10.0, 20.0), acct("B", 30.0, 40.0));
        let row = c.manual_row(Some(&a), Some(&b), None, NOW);
        assert_eq!((row.entry.trigger, row.entry.outcome, row.entry.reason.as_str()), (Trigger::Manual, Outcome::Switched, "Manual switch"));
        assert_eq!(row.entry.detail.as_deref(), Some("B@x.com: 5h 30%, 7d 40%"));
        assert_eq!(row.ids.profile_id, None, "Default");
        let row = c.manual_row(None, Some(&b), Some("nope"), NOW);
        assert_eq!((row.entry.outcome, row.entry.detail.as_deref()), (Outcome::Failed, Some("nope")));
    }

    #[test]
    fn fast_poll_needs_auto_switch_on_and_a_fresh_active_account_near_a_limit() {
        let mut s = ProfileAutoSwitchSettings::default();
        assert!(should_fast_poll(&s, &[active("A", 92.0, 0.0)]));
        assert!(!should_fast_poll(&s, &[active("A", 91.9, 0.0)]));
        assert!(!should_fast_poll(&s, &[acct("A", 99.0, 0.0)]));
        let stale = Account { is_fresh: false, ..active("A", 99.0, 0.0) };
        assert!(!should_fast_poll(&s, &[stale]));
        s.is_enabled = false;
        assert!(!should_fast_poll(&s, &[active("A", 99.0, 0.0)]));
    }
}
