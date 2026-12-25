//! Says once, as a Windows notification, that it is time to press an account's free Full reset
//! (`ResetAdvice::UseNow`), and takes it back once that is no longer true: the reset was pressed, or
//! it is better kept now. Port of macOS `ResetReminder` and `DashboardViewModel.remindFreeResets`.
//! In memory only, so an app restart announces a due reset again. A click opens the usage page.
//!
//! ```text
//! reset_reminder::check(&rows, &params, now);   // after each refresh, and every 5 s
//! ```

use std::collections::HashSet;
use std::sync::{LazyLock, Mutex};

use claude_dashboard_core::critical::CriticalParameters;
use claude_dashboard_core::format::local_offset_at;
use claude_dashboard_core::limit_resets_text::{current_year, expiry_date};
use claude_dashboard_core::model::AccountStatus;
use claude_dashboard_core::reset_plan::{plan_for_row, ResetAdvice};
use claude_dashboard_core::rows::DisplayRow;

use crate::{app, profiles, toast};

#[derive(Debug, Clone, PartialEq)]
struct Item {
    account_id: String,
    name: String,
    /// The reset is worth nothing after this time.
    before: f64,
}

#[derive(Default)]
struct ResetReminder {
    announced: HashSet<String>,
}

impl ResetReminder {
    /// `due`: every account whose reset should be pressed now; `not_due`: every account known not
    /// to be. An account in neither (its last fetch failed) keeps what it has. Returns the
    /// notifications to send and the accounts whose notification to withdraw.
    fn update(&mut self, due: Vec<Item>, not_due: Vec<String>) -> (Vec<Item>, Vec<String>) {
        let withdraw = not_due.into_iter().filter(|id| self.announced.remove(id)).collect();
        let send = due.into_iter().filter(|i| self.announced.insert(i.account_id.clone())).collect();
        (send, withdraw)
    }
}

/// The accounts to press a reset on now, and those known not to need it.
fn split(rows: &[DisplayRow], params: &CriticalParameters, now: f64) -> (Vec<Item>, Vec<String>) {
    let (mut due, mut not_due) = (Vec::new(), Vec::new());
    for r in rows.iter().filter(|r| r.seven_day.is_some() && r.error.is_none() && r.status == AccountStatus::Active) {
        match plan_for_row(r, params, now).advice {
            Some(ResetAdvice::UseNow { before }) => due.push(Item {
                account_id: r.account_id.clone(),
                name: profiles::shown(r.email.as_deref().unwrap_or(&r.name)),
                before,
            }),
            _ => not_due.push(r.account_id.clone()),
        }
    }
    (due, not_due)
}

fn tag(account_id: &str) -> String {
    format!("free-reset-{account_id}")
}

/// Never call it in a dev run: it posts real notifications.
pub fn check(rows: &[DisplayRow], params: &CriticalParameters, now: f64) {
    static REMINDER: LazyLock<Mutex<ResetReminder>> = LazyLock::new(Default::default);
    let (due, not_due) = split(rows, params, now);
    let (send, withdraw) = REMINDER.lock().unwrap_or_else(|e| e.into_inner()).update(due, not_due);
    withdraw.iter().for_each(|id| toast::remove(tag(id)));
    for Item { account_id, name, before } in send {
        let year = current_year(now as i64, local_offset_at(now) as i64);
        let when = expiry_date(before as i64, local_offset_at(before) as i64, year);
        toast::show(
            tag(&account_id),
            format!("Use the free reset on {name}"),
            format!("Use it before {when}. Click to open the usage page."),
            move || app::open_usage_page(account_id.clone()),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use claude_dashboard_core::limit_resets::{ResetGrant, ResetKind};

    const NOW: f64 = 1e9;

    fn item(id: &str) -> Item {
        Item { account_id: id.into(), name: id.into(), before: NOW }
    }

    #[test]
    fn a_due_reset_is_sent_once_and_again_only_after_it_was_withdrawn() {
        let mut r = ResetReminder::default();
        assert_eq!(r.update(vec![item("a")], vec!["b".into()]), (vec![item("a")], vec![]));
        assert_eq!(r.update(vec![item("a")], vec!["b".into()]), (vec![], vec![]));
        // Its fetch failed: neither due nor not due.
        assert_eq!(r.update(vec![], vec!["b".into()]), (vec![], vec![]));
        assert_eq!(r.update(vec![], vec!["a".into(), "b".into()]), (vec![], vec!["a".to_string()]));
        assert_eq!(r.update(vec![item("a")], vec![]), (vec![item("a")], vec![]));
    }

    #[test]
    fn only_a_fresh_active_account_is_judged() {
        let params = claude_dashboard_core::critical::parameters_from(&Default::default(), 16.0);
        let mut rows = app::fake_rows(NOW).rows;
        rows.truncate(3);
        for r in rows.iter_mut() {
            // 7d is used up and the reset ends before the week does: press it now.
            let w = r.seven_day.as_mut().unwrap();
            (w.utilization, w.resets_at_unix) = (100.0, Some(NOW + 3.0 * 86_400.0));
            r.reset_grants = vec![ResetGrant { kind: ResetKind::Full, resets_left: 1, ends_at: NOW as i64 + 86_400 }];
        }
        rows[1].error = Some("HTTP 500".into());
        rows[2].reset_grants.clear();
        let (due, not_due) = split(&rows, &params, NOW);
        assert_eq!(due, [Item { account_id: "f1".into(), name: "alice@example.com".into(), before: NOW + 86_400.0 }]);
        assert_eq!(not_due, ["f3"]);
        rows[0].status = AccountStatus::Expired;
        assert!(split(&rows, &params, NOW).0.is_empty());
    }
}
