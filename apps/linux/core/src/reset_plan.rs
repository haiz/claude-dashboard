//! Which date an account's 7d quota should be burnt by when it holds a free **Full** reset, and what
//! to do with that reset. Port of macOS `ResetPlanner`; rules in `contract/README.md`, "Reset plan",
//! cases in `contract/cases/reset-plan.json`. Pressing a reset sets 5h and 7d to 0 but keeps the
//! weekly reset time, so what was burnt before the press comes back and must be burnt again before
//! the week ends. Pure; the app never presses a reset.
//!
//! ```text
//! let plan = plan_for_row(&row, &parameters_from(&settings, 15.4), now);
//! plan.deadline   // feeds critical::assess and auto_switch::score
//! plan.advice     // Some(ResetAdvice::BurnFirst { by: Some(..) })
//! ```

use crate::critical::{active_hours, latest_start, CriticalParameters, SEVEN_DAY_LIMIT, WINDOW_HOURS};
use crate::limit_resets::{summarize, ResetGrant};
use crate::model::AccountStatus;
use crate::rows::{DisplayRow, WindowView};

/// Usable hours kept before the expiry so the user has time to press.
pub const LAST_CALL_HOURS: f64 = 2.0;
/// A deadline already past becomes this far ahead, so it reads as urgent rather than over.
pub const MINIMUM_LEAD_S: f64 = 60.0;

/// What to do with an account's free Full reset. Times are Unix seconds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ResetAdvice {
    /// The week resets by itself at `until`, before the reset expires: press it after that.
    Keep { until: f64 },
    /// Burn the 7d quota first; press at 100%, or by this date. `None`: only at 100%, because the
    /// week resets before the reset expires, so a late press is better kept for after that.
    BurnFirst { by: Option<f64> },
    /// Press now; it is worth nothing after `before`.
    UseNow { before: f64 },
}

impl ResetAdvice {
    pub fn is_use_now(self) -> bool {
        matches!(self, ResetAdvice::UseNow { .. })
    }
}

/// When the 7d quota an account has now should be burnt by. `None`: the week has not started.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResetPlan {
    pub deadline: Option<f64>,
    pub advice: Option<ResetAdvice>,
}

impl ResetPlan {
    /// No free reset to plan for: the weekly reset is the deadline.
    pub fn week(resets_at: Option<f64>) -> Self {
        ResetPlan { deadline: resets_at, advice: None }
    }

    /// The deadline comes from the free reset, not from the weekly one.
    pub fn is_due_by_reset(&self) -> bool {
        matches!(self.advice, Some(ResetAdvice::BurnFirst { .. } | ResetAdvice::UseNow { .. }))
    }
}

/// `seven_day`: `None` when the usage never loaded, which has no plan.
pub fn plan(seven_day: Option<&WindowView>, grants: &[ResetGrant], params: &CriticalParameters, now: f64) -> ResetPlan {
    let week = seven_day.and_then(|w| w.resets_at_unix);
    let Some(used) = seven_day.map(|w| w.utilization) else { return ResetPlan::week(week) };
    if params.x <= 0.0 || week.is_some_and(|w| w <= now) {
        return ResetPlan::week(week);
    }
    let Some(full) = summarize(grants, now.floor() as i64).full.filter(|f| f.urgent) else { return ResetPlan::week(week) };
    let expiry = full.expires_at as f64;
    let quiet = params.quiet.as_ref();
    // The 7d points one account can burn between two dates, using every 5h window fully.
    let capacity = |from: f64, to: f64| active_hours(from, to, quiet) / WINDOW_HOURS * params.x;
    let upcoming = |t: f64| t.max(now + MINIMUM_LEAD_S);
    let full_week_hours = 100.0 / params.x * WINDOW_HOURS;

    if let Some(week) = week.filter(|w| *w < expiry) {
        let gain_after = capacity(week, expiry).min(100.0);
        let gain_before = (capacity(now, week) - (100.0 - used)).max(0.0);
        if gain_after >= gain_before {
            return ResetPlan { deadline: Some(week), advice: Some(ResetAdvice::Keep { until: week }) };
        }
        return ResetPlan {
            deadline: Some(upcoming(latest_start(week, full_week_hours, quiet))),
            advice: Some(if used >= SEVEN_DAY_LIMIT {
                ResetAdvice::UseNow { before: week }
            } else {
                ResetAdvice::BurnFirst { by: None }
            }),
        };
    }

    let last_call = latest_start(expiry, LAST_CALL_HOURS, quiet);
    let deadline = week.map_or(last_call, |w| last_call.min(latest_start(w, full_week_hours, quiet)));
    let is_due = used >= SEVEN_DAY_LIMIT || (now >= last_call && used > 0.0);
    ResetPlan {
        deadline: Some(upcoming(deadline)),
        advice: Some(if is_due {
            ResetAdvice::UseNow { before: expiry }
        } else {
            ResetAdvice::BurnFirst { by: Some(if now >= last_call { expiry } else { last_call }) }
        }),
    }
}

/// A row's plan. A stale fetch or an account that is not active gets its weekly reset and no
/// advice (macOS `DashboardViewModel.resetPlan(for:)`).
pub fn plan_for_row(r: &DisplayRow, params: &CriticalParameters, now: f64) -> ResetPlan {
    if r.error.is_some() || r.status != AccountStatus::Active {
        return ResetPlan::week(r.seven_day.as_ref().and_then(|w| w.resets_at_unix));
    }
    plan(r.seven_day.as_ref(), &r.reset_grants, params, now)
}
