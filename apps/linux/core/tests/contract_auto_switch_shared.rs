use std::collections::HashSet;
use std::path::PathBuf;

use claude_dashboard_core::auto_switch::{decide_shared, Account, Decision, Priority, Reason, Snapshot, Thresholds, Usage, Window};
use claude_dashboard_core::cc_switch::switcher::Availability;
use claude_dashboard_core::critical::{CriticalAssessment, CriticalLevel};
use claude_dashboard_core::reset_plan::ResetPlan;
use serde_json::Value;

const NOW: f64 = 1_800_000_000.0;

fn contract(rel: &str) -> String {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent().unwrap()
        .parent().unwrap()
        .parent().unwrap()
        .join("contract").join(rel);
    std::fs::read_to_string(&root).unwrap_or_else(|e| panic!("read {root:?}: {e}"))
}

fn reason_key(r: Reason) -> String {
    match r {
        Reason::PriorityReset => "priority-reset".into(),
        Reason::Critical(CriticalLevel::High) => "critical-high".into(),
        Reason::Critical(_) => "critical".into(),
        Reason::Threshold(tier) => format!("threshold-{tier}"),
    }
}

/// How an account active in another profile ("busy elsewhere") is ranked.
#[test]
fn shared_account_cases() {
    let cases: Vec<Value> = serde_json::from_str(&contract("cases/auto-switch-shared.json")).unwrap();
    assert!(!cases.is_empty());
    for c in &cases {
        let name = c["name"].as_str().unwrap();
        let (mut busy, mut excluded, mut priority, mut accounts) = (HashSet::new(), HashSet::new(), None, Vec::new());
        for a in c["accounts"].as_array().unwrap() {
            let id = a["id"].as_str().unwrap().to_string();
            let flag = |k: &str| a[k].as_bool().unwrap_or(false);
            let number = |k: &str| a[k].as_f64().unwrap_or(0.0);
            if flag("busy") {
                busy.insert(id.clone());
            }
            if flag("excluded") {
                excluded.insert(id.clone());
            }
            if flag("home") {
                // A due home reset: the window reset since the baseline an hour ago.
                priority = Some(Priority { account_id: id.clone(), baseline: Some(NOW - 3600.0) });
            }
            let level = match a["critical"].as_str() {
                Some("high") => CriticalLevel::High,
                Some("critical") => CriticalLevel::Critical,
                None => CriticalLevel::None,
                Some(other) => panic!("{name}: unknown level {other}"),
            };
            accounts.push(Account {
                display_name: id.clone(),
                id,
                usage: Some(Usage {
                    five_hour: Window { utilization: number("five"), resets_at: None },
                    seven_day: Window {
                        utilization: number("seven"),
                        resets_at: a["sevenResetsInDays"].as_f64().map(|d| NOW + d * 86_400.0),
                    },
                }),
                reset_plan: ResetPlan::week(a["sevenResetsInDays"].as_f64().map(|d| NOW + d * 86_400.0)),
                availability: Some(if flag("active") { Availability::Active } else { Availability::Ready }),
                is_usable: true,
                is_active: flag("active"),
                is_fresh: true,
                critical: CriticalAssessment { level, waste: number("waste") },
                five_hour_log: Vec::new(),
            });
        }
        let s = Snapshot {
            accounts,
            thresholds: Thresholds { five_hour: 95.0, seven_day: 99.0 },
            lock: None,
            hold: None,
            priority,
            excluded,
            now: NOW,
        };
        let Decision::SwitchTo(id, reason) = decide_shared(&s, &busy, |_| 0) else {
            panic!("{name}: expected a switch");
        };
        assert_eq!(id, c["expected"]["account"].as_str().unwrap(), "{name}");
        assert_eq!(reason_key(reason), c["expected"]["reason"].as_str().unwrap(), "{name}");
    }
}
