//! `DisplayRow` -> `UiRow`: every display string and colour a card, a page or the flyout
//! shows, computed from `core` at `now`. The views rebuild it on each frame, so countdowns,
//! reset labels, limit reset badges and animals are never stale.

use claude_dashboard_core::burn_rate::BurnRateResult;
use claude_dashboard_core::critical::CriticalParameters;
use claude_dashboard_core::colors::{avatar_index, countdown_color, usage_color, Rgb};
use claude_dashboard_core::format::{format_reset_time, formatted_countdown, local_offset_at};
use claude_dashboard_core::limit_resets_text::{self, Badge, Line};
use claude_dashboard_core::model::{AccountPlan, AccountStatus};
use claude_dashboard_core::reset_plan::{plan_for_row, ResetPlan};
use claude_dashboard_core::rows::{sidebar_percent, DisplayRow, WindowView};

use crate::animal_assets;
use claude_dashboard_core::animal_display::{five_hour_full, ACTIVITY_SECONDS};

const GRAY: Rgb = Rgb { r: 0.5, g: 0.5, b: 0.5 };

/// One usage window of a row.
#[derive(Debug, Clone, PartialEq)]
pub struct UiWindow {
    pub present: bool,
    pub percent: f64,
    pub color: Rgb,
    pub limited: bool,
    pub reset_label: String,
    pub countdown: String,
    pub countdown_color: Rgb,
    /// Seconds to the reset for the countdown ring; `None` draws no ring (no reset, Fable).
    pub remaining: Option<f64>,
    pub total: f64,
    /// Accessible name of the burn rate (emoji); "" when unknown or animals are off.
    pub animal: String,
    /// Animated sheet id, 5h only.
    pub animal_asset: String,
    /// Monotonic seconds when the animal lapses; -1 = no change seen.
    pub animal_expires_at: f64,
    pub badge_count: u32,
    pub badge_urgent: bool,
    /// 7d only: the Full reset should be pressed now, so the badge says "now", not the count.
    pub badge_use_now: bool,
    pub badge_tip: String,
}

impl Default for UiWindow {
    fn default() -> Self {
        UiWindow {
            present: false,
            percent: 0.0,
            color: GRAY,
            limited: false,
            reset_label: String::new(),
            countdown: String::new(),
            countdown_color: GRAY,
            remaining: None,
            total: FIVE_HOUR_S,
            animal: String::new(),
            animal_asset: String::new(),
            animal_expires_at: NO_EXPIRY,
            badge_count: 0,
            badge_urgent: false,
            badge_use_now: false,
            badge_tip: String::new(),
        }
    }
}

/// Everything a card, an account page or the flyout shows about one account.
#[derive(Debug, Clone, PartialEq)]
pub struct UiRow {
    pub id: String,
    pub name: String,
    pub email: String,
    pub initial: String,
    pub plan: String,
    pub status: String,
    pub five_hour: UiWindow,
    pub seven_day: UiWindow,
    pub fable: UiWindow,
    /// Index into macOS's avatar palette (`ui::theme::avatar`).
    pub avatar: usize,
    pub staleness: String,
    pub error: String,
    pub extension_sourced: bool,
    pub claude_code: bool,
    pub pinned: bool,
    pub expired: bool,
    pub kind_label: String,
    pub expired_hint: String,
    pub sidebar_percent: Option<f64>,
    pub sidebar_color: Rgb,
    pub pinging: bool,
    pub ping_caption: String,
    pub ping_failed: bool,
    pub critical_level: i32,
    pub critical_help: String,
    pub resets: Vec<Line>,
    /// What to do with the free Full reset; "" without one to plan for.
    pub reset_advice: String,
}

const FIVE_HOUR_S: f64 = 18000.0;
const SEVEN_DAY_S: f64 = 604800.0;

pub fn plan_str(p: &AccountPlan) -> &'static str {
    match p {
        AccountPlan::Pro => "Pro",
        AccountPlan::Max5x => "Max 5x",
        AccountPlan::Max20x => "Max 20x",
        AccountPlan::Max200 => "Max",
        AccountPlan::Team => "Team",
        AccountPlan::Enterprise => "Enterprise",
        AccountPlan::Free => "Free",
    }
}

fn status_str(s: &AccountStatus) -> &'static str {
    match s {
        AccountStatus::Active => "Active",
        AccountStatus::Expired => "Expired",
        AccountStatus::Error => "Error",
    }
}

fn staleness(last: Option<f64>, now: f64) -> String {
    let Some(t) = last else { return "Never synced".into() };
    let d = (now - t).max(0.0) as i64;
    if d < 60 {
        "Updated just now".into()
    } else if d < 3600 {
        format!("Updated {}m ago", d / 60)
    } else if d < 86400 {
        format!("Updated {}h ago", d / 3600)
    } else {
        format!("Updated {}d ago", d / 86400)
    }
}

fn animal_for(r: &Option<BurnRateResult>) -> &'static str {
    r.as_ref().map(|r| r.animal).unwrap_or("")
}

/// The 5h, 7d and Fable animals of `row`: "" each when Settings > General > Show burn-rate
/// animals is off (`show_animals`), else the animal of that window's burn result ("" = unknown).
fn animals(row: &DisplayRow, show_animals: bool) -> [&'static str; 3] {
    if !show_animals {
        return ["", "", ""];
    }
    [
        animal_for(&row.burn),
        animal_for(&row.burn_7d),
        animal_for(&row.burn_fable),
    ]
}

fn window(
    w: &Option<WindowView>,
    total_s: f64,
    now: f64,
    animal: &str,
    countdown_ring_shown: bool,
) -> UiWindow {
    let Some(v) = w else { return UiWindow { total: total_s, ..UiWindow::default() } };
    let (reset_label, countdown, countdown_color) = match v.resets_at_unix {
        Some(r) => {
            let remaining = r - now;
            // Both shifted by the offset at the reset: `now` is only compared with it.
            let shift = local_offset_at(r);
            (
                format_reset_time(r + shift, total_s, now + shift),
                formatted_countdown(remaining, total_s),
                countdown_color(remaining, total_s),
            )
        }
        None => (String::new(), String::new(), GRAY),
    };
    UiWindow {
        present: true,
        percent: v.utilization,
        color: usage_color(v.utilization),
        limited: v.is_limited,
        reset_label,
        countdown,
        countdown_color,
        remaining: v.resets_at_unix.filter(|_| countdown_ring_shown).map(|r| r - now),
        total: total_s,
        animal: animal.to_string(),
        ..UiWindow::default()
    }
}

/// Puts a limit reset badge on `w` (the 7d window for the Full reset, F for Fable). A window
/// with no gauge gets none: the account page's "Limit resets" section still lists the kind.
fn with_badge(w: UiWindow, badge: Option<&Badge>) -> UiWindow {
    match badge {
        Some(b) if w.present => UiWindow {
            badge_count: b.count,
            badge_urgent: b.urgent,
            badge_tip: b.tip.clone(),
            ..w
        },
        _ => w,
    }
}

/// `UiWindow.animal-expires-at` while the 5h value has not changed since launch.
const NO_EXPIRY: f64 = -1.0;

/// The animated asset id for the 5h ring: the stable id of `animal` while `show_animals` is on,
/// the packaged manifest lists it and the 5h window is not full (`core::animal_display::
/// five_hour_full`), else "" (percentage only). Activity is separate: see [`set_animal_activity`].
fn five_hour_asset(animal: &str, show_animals: bool, five_hour: &Option<WindowView>) -> String {
    if !show_animals || five_hour_full(five_hour.as_ref().map(|w| w.utilization)) {
        return Default::default();
    }
    animal_assets::asset_for_emoji(animal).unwrap_or("").into()
}

/// Stamps the 5h window with when its animal activity lapses: `changed_at` (monotonic seconds,
/// `animal_assets::monotonic_now` scale) + 600 s, or -1 for "no change seen yet".
pub fn set_animal_activity(ui: &mut UiRow, changed_at: Option<f64>) {
    ui.five_hour.animal_expires_at = changed_at.map_or(NO_EXPIRY, |c| c + ACTIVITY_SECONDS);
}

/// The local UTC offset at a Unix time, in whole seconds (`limit_resets_text`).
fn offset_at(unix: i64) -> i64 {
    local_offset_at(unix as f64) as i64
}

/// `show_animals` is Settings > General > Show burn-rate animals: off blanks every animal.
pub fn to_ui_row(row: &DisplayRow, now_unix_s: f64, show_animals: bool) -> UiRow {
    let seed = if row.account_id.is_empty() { &row.name } else { &row.account_id };
    let [animal, animal_7d, animal_fable] = animals(row, show_animals);
    let sidebar = sidebar_percent(row);
    // Summarised against `now`, so an expired reset drops and one turns red without a refetch.
    let resets = limit_resets_text::view(&row.reset_grants, now_unix_s.floor() as i64, offset_at);
    let name = crate::profiles::shown(&row.name);
    UiRow {
        id: row.account_id.clone(),
        email: row.email.as_deref().map(crate::profiles::shown).unwrap_or_default(),
        initial: name.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default(),
        name,
        plan: plan_str(&row.plan).into(),
        status: status_str(&row.status).into(),
        five_hour: UiWindow {
            animal_asset: five_hour_asset(animal, show_animals, &row.five_hour),
            ..window(&row.five_hour, FIVE_HOUR_S, now_unix_s, animal, true)
        },
        seven_day: with_badge(
            window(&row.seven_day, SEVEN_DAY_S, now_unix_s, animal_7d, true),
            resets.full.as_ref(),
        ),
        // macOS `showCountdown: false` for Fable: no countdown ring.
        fable: with_badge(
            window(&row.fable, SEVEN_DAY_S, now_unix_s, animal_fable, false),
            resets.fable.as_ref(),
        ),
        avatar: avatar_index(seed),
        staleness: staleness(row.last_synced_unix, now_unix_s),
        error: row.error.clone().unwrap_or_default(),
        extension_sourced: row.is_extension_sourced,
        claude_code: row.is_active_claude_code,
        pinned: row.is_pinned,
        expired: row.status == AccountStatus::Expired,
        kind_label: row.kind_label.clone(),
        expired_hint: row.expired_hint.clone(),
        sidebar_percent: sidebar,
        sidebar_color: usage_color(sidebar.unwrap_or(0.0)),
        pinging: false,
        ping_caption: String::new(),
        ping_failed: false,
        critical_level: 0,
        critical_help: String::new(),
        resets: resets.lines,
        reset_advice: String::new(),
    }
}

/// The parts that depend on X and the pace: the flame, and what to do with a free Full reset
/// (the end of the 7d badge's tooltip, "now" on the badge, the account page's line).
pub fn set_plan(ui: &mut UiRow, row: &DisplayRow, params: &CriticalParameters, now: f64) {
    let plan = plan_for_row(row, params, now);
    (ui.critical_level, ui.critical_help) = critical_fields(row, &plan, params, now);
    let Some(advice) = plan.advice else { return };
    ui.reset_advice = limit_resets_text::advice_text(advice, now.floor() as i64, offset_at);
    ui.seven_day.badge_use_now = advice.is_use_now();
    ui.seven_day.badge_tip = format!("{}\n{}", ui.seven_day.badge_tip, ui.reset_advice);
}

/// The flame: 0 none, 1 critical, 2 high critical, and its tooltip. Assessed only for an active
/// account whose last fetch succeeded.
fn critical_fields(row: &DisplayRow, plan: &ResetPlan, params: &CriticalParameters, now: f64) -> (i32, String) {
    use claude_dashboard_core::critical::{assess, badge, CriticalLevel};
    if row.error.is_some() || row.status != AccountStatus::Active {
        return (0, String::new());
    }
    let a = assess(row.seven_day.as_ref(), plan.deadline, params, now);
    let level = match a.level {
        CriticalLevel::None => 0,
        CriticalLevel::Critical => 1,
        CriticalLevel::High => 2,
    };
    (level, badge(&a, params, plan).unwrap_or_default())
}

/// Tray tooltip text: the menu-bar row's 5h utilization and reset countdown.
pub fn tray_tooltip(row: Option<&DisplayRow>, now: f64) -> String {
    let Some(w) = row.and_then(|r| r.five_hour.as_ref()) else {
        return "Claude Dashboard - --".into();
    };
    // Truncated, like macOS `Int(utilization)`; the countdown is always `XhYYm`.
    let mut s = format!("Claude Dashboard - {}%", w.utilization as i64);
    if let Some(reset) = w.resets_at_unix {
        if reset > now {
            let mins = ((reset - now) / 60.0).floor() as i64;
            s.push_str(&format!(" \u{b7} resets in {}h{:02}m", mins / 60, mins % 60));
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use claude_dashboard_core::limit_resets::{ResetGrant, ResetKind};

    #[test]
    fn tray_tooltip_with_reset() {
        let mut r = row();
        r.five_hour = Some(WindowView { utilization: 64.4, resets_at_unix: Some(1e9 + 72.0 * 60.0), is_limited: false });
        assert_eq!(tray_tooltip(Some(&r), 1e9), "Claude Dashboard - 64% \u{b7} resets in 1h12m");
        r.five_hour = Some(WindowView { utilization: 64.0, resets_at_unix: Some(1e9 + 45.0 * 60.0), is_limited: false });
        assert_eq!(tray_tooltip(Some(&r), 1e9), "Claude Dashboard - 64% \u{b7} resets in 0h45m");
        // The last minute still shows (macOS `menuBarTimeText`).
        r.five_hour = Some(WindowView { utilization: 64.0, resets_at_unix: Some(1e9 + 30.0), is_limited: false });
        assert_eq!(tray_tooltip(Some(&r), 1e9), "Claude Dashboard - 64% \u{b7} resets in 0h00m");
        // Truncated, not rounded (macOS Int()).
        r.five_hour = Some(WindowView { utilization: 64.9, resets_at_unix: Some(1e9 + 125.0 * 60.0), is_limited: false });
        assert_eq!(tray_tooltip(Some(&r), 1e9), "Claude Dashboard - 64% \u{b7} resets in 2h05m");
    }

    #[test]
    fn tray_tooltip_no_data() {
        assert_eq!(tray_tooltip(None, 1e9), "Claude Dashboard - --");
    }

    #[test]
    fn tray_tooltip_no_reset_omits_suffix() {
        let mut r = row();
        r.five_hour = Some(WindowView { utilization: 12.0, resets_at_unix: None, is_limited: false });
        assert_eq!(tray_tooltip(Some(&r), 1e9), "Claude Dashboard - 12%");
        // A reset already in the past is omitted too.
        r.five_hour = Some(WindowView { utilization: 12.0, resets_at_unix: Some(1e9 - 5.0), is_limited: false });
        assert_eq!(tray_tooltip(Some(&r), 1e9), "Claude Dashboard - 12%");
    }

    #[test]
    fn claude_code_flag_maps_to_ui() {
        let mut r = row();
        assert!(!to_ui_row(&r, 1e9, true).claude_code);
        r.is_active_claude_code = true;
        assert!(to_ui_row(&r, 1e9, true).claude_code);
    }

    fn row() -> DisplayRow {
        DisplayRow {
            account_id: "a".into(),
            name: "work".into(),
            email: None,
            plan: AccountPlan::Pro,
            status: AccountStatus::Active,
            five_hour: Some(WindowView { utilization: 0.0, resets_at_unix: None, is_limited: false }),
            seven_day: None,
            fable: None,
            peak_utilization: 0.0,
            burn: None,
            burn_7d: None,
            burn_fable: None,
            reset_grants: Vec::new(),
            is_extension_sourced: false,
            error: None,
            last_synced_unix: None,
            is_active_claude_code: false,
            is_pinned: false,
            kind_label: String::new(),
            expired_hint: String::new(),
        }
    }

    const NOW: f64 = 1e9;

    fn grant(kind: ResetKind, resets_left: u32, ends_in_s: i64) -> ResetGrant {
        ResetGrant { kind, resets_left, ends_at: NOW as i64 + ends_in_s }
    }

    fn row_with_gauges() -> DisplayRow {
        let mut r = row();
        let w = WindowView { utilization: 10.0, resets_at_unix: Some(NOW + 3600.0), is_limited: false };
        r.seven_day = Some(w.clone());
        r.fable = Some(w);
        r
    }

    #[test]
    fn both_kinds_badge_7d_and_f_and_list_two_lines() {
        let mut r = row_with_gauges();
        r.reset_grants = vec![grant(ResetKind::Full, 1, 28 * 86_400), grant(ResetKind::Fable, 2, 117 * 86_400)];
        let ui = to_ui_row(&r, NOW, true);
        assert_eq!(ui.seven_day.badge_count, 1);
        assert_eq!(ui.fable.badge_count, 2);
        assert!(!ui.seven_day.badge_urgent && !ui.fable.badge_urgent);
        assert!(ui.seven_day.badge_tip.starts_with("Full reset · expires "));
        assert!(ui.fable.badge_tip.starts_with("Fable resets · 2 · expire "));
        assert_eq!(ui.five_hour.badge_count, 0);
        assert_eq!(ui.resets.len(), 2);
        assert_eq!(ui.resets[0].title.as_str(), "Full reset · 1");
        assert_eq!(ui.resets[1].title.as_str(), "Fable reset · 2");
    }

    #[test]
    fn a_fable_reset_without_a_fable_gauge_has_no_badge_but_a_line() {
        let mut r = row_with_gauges();
        r.fable = None;
        r.reset_grants = vec![grant(ResetKind::Fable, 1, 30 * 86_400)];
        let ui = to_ui_row(&r, NOW, true);
        assert_eq!(ui.fable.badge_count, 0);
        assert_eq!(ui.seven_day.badge_count, 0);
        assert_eq!(ui.resets.len(), 1);
    }

    #[test]
    fn a_full_reset_ending_within_seven_days_is_urgent() {
        let mut r = row_with_gauges();
        r.reset_grants = vec![grant(ResetKind::Full, 1, 6 * 86_400)];
        let ui = to_ui_row(&r, NOW, true);
        assert!(ui.seven_day.badge_urgent);
        assert!(ui.resets[0].urgent);
    }

    #[test]
    fn a_full_reset_that_should_be_pressed_says_so_on_the_7d_badge_only() {
        let params = claude_dashboard_core::critical::parameters_from(&Default::default(), 16.0);
        let mut r = row_with_gauges();
        r.seven_day = Some(WindowView { utilization: 100.0, resets_at_unix: Some(NOW + 3.0 * 86_400.0), is_limited: true });
        r.reset_grants = vec![grant(ResetKind::Full, 1, 86_400), grant(ResetKind::Fable, 1, 86_400)];
        let mut ui = to_ui_row(&r, NOW, true);
        set_plan(&mut ui, &r, &params, NOW);
        assert!(ui.seven_day.badge_use_now && !ui.fable.badge_use_now);
        assert!(ui.reset_advice.starts_with("Use it now, before "), "{}", ui.reset_advice);
        assert!(ui.seven_day.badge_tip.ends_with(&format!("\n{}", ui.reset_advice)));
        assert!(!ui.fable.badge_tip.contains('\n'));
        // Stale numbers: the reset is listed, with no advice.
        r.error = Some("HTTP 500".into());
        let mut ui = to_ui_row(&r, NOW, true);
        set_plan(&mut ui, &r, &params, NOW);
        assert!(!ui.seven_day.badge_use_now && ui.reset_advice.is_empty() && ui.seven_day.badge_count == 1);
    }

    #[test]
    fn a_free_reset_due_before_the_week_ends_raises_the_flame() {
        let params = claude_dashboard_core::critical::parameters_from(&Default::default(), 16.0);
        let mut r = row_with_gauges();
        r.seven_day = Some(WindowView { utilization: 60.0, resets_at_unix: Some(NOW + 150.0 * 3600.0), is_limited: false });
        let level = |r: &DisplayRow| {
            let mut ui = to_ui_row(r, NOW, true);
            set_plan(&mut ui, r, &params, NOW);
            (ui.critical_level, ui.critical_help)
        };
        assert_eq!(level(&r).0, 0);
        r.reset_grants = vec![grant(ResetKind::Full, 1, 12 * 3600)];
        let (l, help) = level(&r);
        assert_eq!(l, 2);
        assert!(help.contains("before its free reset should be used"), "{help}");
    }

    #[test]
    fn every_window_carries_its_animal_and_fable_has_no_countdown() {
        let mut r = row();
        let reset = Some(1e9 + 3600.0);
        r.five_hour = Some(WindowView { utilization: 10.0, resets_at_unix: reset, is_limited: false });
        r.seven_day = Some(WindowView { utilization: 10.0, resets_at_unix: reset, is_limited: false });
        r.fable = Some(WindowView { utilization: 10.0, resets_at_unix: reset, is_limited: false });
        r.burn = Some(BurnRateResult::from_projected_time(600.0));
        r.burn_7d = Some(BurnRateResult::from_projected_time(1.0e6));
        r.burn_fable = Some(BurnRateResult::from_projected_time(600.0));
        let ui = to_ui_row(&r, 1e9, true);
        assert!(!ui.five_hour.animal.is_empty());
        assert!(!ui.seven_day.animal.is_empty());
        assert!(!ui.fable.animal.is_empty());
        assert_ne!(ui.five_hour.animal, ui.seven_day.animal);
        assert!(ui.five_hour.remaining.is_some() && ui.seven_day.remaining.is_some());
        assert!(ui.fable.remaining.is_none());
    }

    fn burning_row() -> DisplayRow {
        let mut r = row();
        let reset = Some(1e9 + 3600.0);
        r.five_hour = Some(WindowView { utilization: 10.0, resets_at_unix: reset, is_limited: false });
        r.seven_day = Some(WindowView { utilization: 10.0, resets_at_unix: reset, is_limited: false });
        r.fable = Some(WindowView { utilization: 10.0, resets_at_unix: reset, is_limited: false });
        r.burn = Some(BurnRateResult::from_projected_time(600.0));
        r.burn_7d = Some(BurnRateResult::from_projected_time(1.0e6));
        r.burn_fable = Some(BurnRateResult::from_projected_time(600.0));
        r
    }

    #[test]
    fn rocket_burn_shows_the_rocket_and_hidden_animals_show_nothing() {
        let mut r = burning_row();
        r.burn = Some(BurnRateResult::from_rate(10.0, 0.0, 50.0));
        let on = to_ui_row(&r, 1e9, true);
        assert_eq!(on.five_hour.animal.as_str(), "\u{1F680}");
        assert_eq!(on.five_hour.animal_asset.as_str(), "rocket");
        let off = to_ui_row(&r, 1e9, false);
        assert!(off.five_hour.animal.is_empty() && off.five_hour.animal_asset.is_empty());
        // Fast refresh does not depend on the animals setting.
        assert_eq!(crate::refresh::burn_fast_ids(&[r], true), ["a"]);
    }

    #[test]
    fn show_animals_off_blanks_every_animal_and_on_keeps_them() {
        let r = burning_row();
        let off = to_ui_row(&r, 1e9, false);
        for a in [&off.five_hour.animal, &off.seven_day.animal, &off.fable.animal] {
            assert!(a.is_empty(), "off: no animal, got {a}");
        }
        let on = to_ui_row(&r, 1e9, true);
        assert_eq!(on.five_hour.animal.as_str(), "\u{1F406}");
        assert_eq!(on.seven_day.animal.as_str(), "\u{1F40C}");
        assert_eq!(on.fable.animal.as_str(), "\u{1F406}");
        // Display only: the gauges themselves are the same either way.
        assert_eq!(on.five_hour.percent, off.five_hour.percent);
        assert_eq!(on.five_hour.countdown, off.five_hour.countdown);
    }

    #[test]
    fn pin_expired_and_sidebar_fields_map_to_ui() {
        let mut r = row();
        r.is_pinned = true;
        r.status = AccountStatus::Expired;
        r.expired_hint = "hint".into();
        let ui = to_ui_row(&r, 1e9, true);
        assert!(ui.pinned && ui.expired && ui.sidebar_percent.is_none());
        assert_eq!(ui.expired_hint.as_str(), "hint");
        r.status = AccountStatus::Active;
        r.five_hour = Some(WindowView { utilization: 42.0, resets_at_unix: None, is_limited: false });
        let ui = to_ui_row(&r, 1e9, true);
        assert_eq!(ui.sidebar_percent, Some(42.0));
    }

    #[test]
    fn error_maps_to_non_empty_string() {
        let mut r = row();
        r.error = Some("boom".into());
        assert_eq!(to_ui_row(&r, 1e9, true).error.as_str(), "boom");
        assert!(to_ui_row(&row(), 1e9, true).error.is_empty());
    }

    #[test]
    fn zero_usage_is_green_and_missing_window_absent() {
        let ui = to_ui_row(&row(), 1e9, true);
        assert!(ui.five_hour.present);
        assert!(!ui.seven_day.present);
        let c = ui.five_hour.color;
        assert!(c.g > c.r && c.g > c.b);
        assert_eq!(ui.plan.as_str(), "Pro");
        assert_eq!(ui.staleness.as_str(), "Never synced");
    }

    #[test]
    fn a_full_five_hour_window_shows_no_animal_asset() {
        let mut r = burning_row();
        r.five_hour = Some(WindowView { utilization: 100.0, resets_at_unix: Some(1e9 + 3600.0), is_limited: true });
        assert!(to_ui_row(&r, 1e9, true).five_hour.animal_asset.is_empty());
        r.five_hour = Some(WindowView { utilization: 99.0, resets_at_unix: Some(1e9 + 3600.0), is_limited: false });
        assert!(!to_ui_row(&r, 1e9, true).five_hour.animal_asset.is_empty());
    }

    #[test]
    fn only_the_five_hour_window_carries_an_animal_asset() {
        let r = burning_row();
        let on = to_ui_row(&r, 1e9, true);
        let expected = animal_assets::asset_for_emoji("\u{1F406}").unwrap_or("");
        assert_eq!(on.five_hour.animal_asset.as_str(), expected);
        assert!(!expected.is_empty(), "600 s projection maps to a packaged animal");
        assert!(on.seven_day.animal_asset.is_empty() && on.fable.animal_asset.is_empty());
        // 7d / Fable animals are unchanged.
        assert_eq!(on.seven_day.animal.as_str(), "\u{1F40C}");
        assert_eq!(on.fable.animal.as_str(), "\u{1F406}");
    }

    #[test]
    fn a_later_frame_moves_the_countdown_and_drops_an_expired_badge() {
        let mut r = row_with_gauges();
        r.five_hour = Some(WindowView { utilization: 10.0, resets_at_unix: Some(NOW + 600.0), is_limited: false });
        r.reset_grants = vec![grant(ResetKind::Full, 1, 3_600)];
        let ui = to_ui_row(&r, NOW, true);
        assert_eq!((ui.five_hour.countdown.as_str(), ui.seven_day.badge_count), ("10:00", 1));
        assert_eq!(to_ui_row(&r, NOW + 1.0, true).five_hour.countdown, "9:59");
        let later = to_ui_row(&r, NOW + 3_600.0, true);
        assert_eq!((later.seven_day.badge_count, later.resets.len()), (0, 0));
    }

    #[test]
    fn animal_activity_lapses_600_s_after_the_last_change() {
        let mut ui = to_ui_row(&burning_row(), 1e9, true);
        assert_eq!(ui.five_hour.animal_expires_at, -1.0);
        set_animal_activity(&mut ui, Some(100.0));
        assert_eq!(ui.five_hour.animal_expires_at, 700.0);
    }

    #[test]
    fn countdown_turns_green_under_30_percent() {
        let color = |left: f64| {
            let mut r = row();
            r.five_hour = Some(WindowView { utilization: 1.0, resets_at_unix: Some(NOW + left), is_limited: false });
            to_ui_row(&r, NOW, true).five_hour.countdown_color
        };
        let (b, g) = (color(FIVE_HOUR_S * 0.6), color(FIVE_HOUR_S * 0.1));
        assert!(b.b > b.g && g.g > g.b && g.g > g.r);
    }
}
