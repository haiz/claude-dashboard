use std::collections::HashSet;
use std::path::PathBuf;

use claude_dashboard_core::auto_switch::{decide, Account, Decision, Reason, Snapshot, Thresholds, Usage, Window};
use claude_dashboard_core::cc_switch::switcher::Availability;
use claude_dashboard_core::critical::{CriticalAssessment, CriticalParameters, QuietHours};
use claude_dashboard_core::limit_resets::{ResetGrant, ResetKind};
use claude_dashboard_core::reset_plan::{plan, ResetAdvice, ResetPlan};
use claude_dashboard_core::rows::WindowView;
use claude_dashboard_core::usage::parse_iso8601_to_unix_trunc;
use serde_json::Value;

fn contract(rel: &str) -> String {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent().unwrap().parent().unwrap().parent().unwrap()
        .join("contract").join(rel);
    std::fs::read_to_string(&root).unwrap_or_else(|e| panic!("read {root:?}: {e}"))
}

fn date(v: &Value) -> Option<f64> {
    v.as_str().map(|s| parse_iso8601_to_unix_trunc(s).unwrap_or_else(|| panic!("date {s}")) as f64)
}

fn pack(a: Option<ResetAdvice>) -> (Option<&'static str>, Option<f64>) {
    match a {
        Some(ResetAdvice::Keep { until }) => (Some("keep"), Some(until)),
        Some(ResetAdvice::BurnFirst { by }) => (Some("burn-first"), by),
        Some(ResetAdvice::UseNow { before }) => (Some("use-now"), Some(before)),
        None => (None, None),
    }
}

fn params(x: f64, quiet: &Value) -> CriticalParameters {
    let quiet = (!quiet.is_null()).then(|| QuietHours {
        start_hour: quiet["start"].as_u64().unwrap() as u32,
        end_hour: quiet["end"].as_u64().unwrap() as u32,
        tz: quiet["zone"].as_str().unwrap().parse().unwrap(),
    });
    CriticalParameters { x, pace: 50.0, high_pace: 80.0, quiet }
}

#[test]
fn reset_plan_cases() {
    let cases: Vec<Value> = serde_json::from_str(&contract("cases/reset-plan.json")).unwrap();
    assert_eq!(cases.len(), 23);
    for c in &cases {
        let name = c["name"].as_str().unwrap();
        let week = WindowView {
            utilization: c["seven_day"].as_f64().unwrap(),
            resets_at_unix: date(&c["week_resets_at"]),
            is_limited: false,
        };
        let grants: Vec<ResetGrant> = (!c["reset"].is_null())
            .then(|| ResetGrant {
                kind: if c["reset"]["kind"] == "fable" { ResetKind::Fable } else { ResetKind::Full },
                resets_left: 1,
                ends_at: date(&c["reset"]["expires_at"]).unwrap() as i64,
            })
            .into_iter()
            .collect();
        let p = plan(Some(&week), &grants, &params(c["x"].as_f64().unwrap(), &c["quiet"]), date(&c["now"]).unwrap());
        let e = &c["expect"];
        assert_eq!(p.deadline, date(&e["deadline"]), "deadline - {name}");
        let (kind, when) = pack(p.advice);
        assert_eq!(kind, e["advice"].as_str(), "advice - {name}");
        assert_eq!(when, date(&e["advice_date"]), "advice date - {name}");
        assert_eq!(p.is_due_by_reset(), matches!(kind, Some("burn-first" | "use-now")), "{name}");
    }
}

#[test]
fn missing_usage_has_no_plan() {
    assert_eq!(plan(None, &[], &params(16.0, &Value::Null), 0.0), ResetPlan::week(None));
}

// ---- Auto Switch against the two-account example of the spec (macOS `AutoSwitchResetPlanTests`) ----

fn account(name: &str, five: f64, seven: f64, week: &str, reset_until: Option<&str>, active: bool) -> Account {
    let at = |s: &str| parse_iso8601_to_unix_trunc(s).unwrap();
    let quiet = serde_json::json!({ "start": 0, "end": 7, "zone": "Asia/Ho_Chi_Minh" });
    let view = WindowView { utilization: seven, resets_at_unix: Some(at(week) as f64), is_limited: false };
    let grants: Vec<ResetGrant> =
        reset_until.map(|r| ResetGrant { kind: ResetKind::Full, resets_left: 1, ends_at: at(r) }).into_iter().collect();
    Account {
        id: name.into(),
        display_name: name.into(),
        usage: Some(Usage {
            five_hour: Window { utilization: five, resets_at: None },
            seven_day: Window { utilization: seven, resets_at: view.resets_at_unix },
        }),
        reset_plan: plan(Some(&view), &grants, &params(16.0, &quiet), at(NOW) as f64),
        availability: Some(if active { Availability::Active } else { Availability::Ready }),
        is_usable: true,
        is_active: active,
        is_fresh: true,
        critical: CriticalAssessment::NONE,
        five_hour_log: Vec::new(),
    }
}

const NOW: &str = "2026-12-23T11:00:00+07:00";

/// The account the threshold tiers pick once the active one is at its 5h limit.
fn pick(candidates: Vec<Account>) -> String {
    let mut accounts = vec![account("active", 96.0, 50.0, "2026-12-28T07:00:00+07:00", None, true)];
    accounts.extend(candidates);
    let s = Snapshot {
        accounts,
        thresholds: Thresholds { five_hour: 95.0, seven_day: 99.0 },
        lock: None,
        hold: None,
        priority: None,
        excluded: HashSet::new(),
        now: parse_iso8601_to_unix_trunc(NOW).unwrap() as f64,
    };
    match decide(&s, |_| 0) {
        Decision::SwitchTo(id, Reason::Threshold(1)) => id,
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_earlier_real_deadline_goes_first() {
    let one = |seven| account("one", 0.0, seven, "2026-12-26T07:00:00+07:00", None, false);
    let two = |seven, reset| account("two", 0.0, seven, "2026-12-29T06:00:00+07:00", reset, false);
    let reset = Some("2026-12-25T12:00:00+07:00");
    assert_eq!(pick(vec![one(0.0), two(0.0, reset)]), "two");
    // Holding a reset is not a priority by itself.
    assert_eq!(pick(vec![two(60.0, reset), one(0.0)]), "one");
    // Without one the weekly reset decides, as before.
    assert_eq!(pick(vec![two(0.0, None), one(0.0)]), "one");
}
