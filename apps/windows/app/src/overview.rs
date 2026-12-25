//! Overview pane: one line per shown account on shared axes, as usage or as speed (macOS
//! `OverviewChartView` / `OverviewSpeedChart`). Reuses `chart::Interaction` for
//! range/zoom/hover/size and `chart_model` for geometry; this module adds the per-account
//! series, the legend toggles and the speed lines. The state lives in `Dash::overview`.

use std::collections::{BTreeMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};

use claude_dashboard_core::chart::{limit_points, rate_at, weighted_average_rate, with_reset_transitions, Entry, Offset};
use claude_dashboard_core::speed_series::{account_speed, total_speed, AccountSpeed, SpeedPoint};
use claude_dashboard_core::store::UsageLogStore;
use gpui::App;

use crate::app::{dash, with};
use crate::chart::{frame_top, now_ms, vis_with_context, Interaction, Tip, TipRow, View};
use crate::chart_model::{interpolate, local_day, local_stamp, palette_slot, points_to_entries, series_path, x_to_ms};
use crate::ui::post::post;

/// One drawn line.
#[derive(Debug, Clone, PartialEq)]
pub struct ChartLine {
    pub path: String,
    /// Palette slot; [`TOTAL_SLOT`] is the bold primary-coloured Total.
    pub slot: i32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ChartLegendItem {
    pub id: String,
    pub name: String,
    pub email: String,
    pub slot: i32,
    pub on: bool,
}

pub const TOTAL_SLOT: i32 = -1;
/// macOS `SpeedStep`, minutes.
pub const STEPS: [i64; 4] = [6, 10, 20, 30];
/// The Speed chart's smallest y-axis top (%/h).
const MIN_SPEED_TOP: f64 = 10.0;

/// macOS `OverviewChartView.initialPreset` (.fiveHour).
const DEFAULT_PRESET: &str = "5h";
const DEFAULT_WINDOW: &str = "5h";
/// How far back the loaded history reaches (covers the 30d preset and pans).
const HISTORY_DAYS: f64 = 400.0;

static GENERATION: AtomicU64 = AtomicU64::new(0);

/// Window selector value -> store window code (5h=0, 7d=1, Fable=3).
pub fn window_code(w: &str) -> i64 {
    match w {
        "7d" => 1,
        "fable" => 3,
        _ => 0,
    }
}

#[derive(Debug, Clone)]
pub struct Account {
    pub id: String,
    pub name: String,
    /// Shown in the legend after the name when it differs ("" = none).
    pub email: String,
    /// Plan weight for the Avg overlay (`core::speed_series::plan_weight`, Swift `PlanWeight.weight`).
    pub weight: f64,
}

/// `core::speed_series::plan_weight` (Swift `PlanWeight.weight`), from the plan label.
pub use claude_dashboard_core::speed_series::plan_weight;

/// One frame of the Overview chart: the view state, the lines, the legend and
/// the limit-hit markers.
pub type OverviewView = (View, Vec<ChartLine>, Vec<ChartLegendItem>, Vec<(f64, f64)>);

pub struct Overview {
    pub inner: Interaction,
    pub window: String,
    accounts: Vec<Account>,
    /// Accounts with at least one point in the loaded window (absent == no line).
    series: BTreeMap<String, Vec<Entry>>,
    /// The limited samples per account (red dot + warning).
    limited: BTreeMap<String, Vec<Entry>>,
    hidden: HashSet<String>,
    /// Speed chart shown instead of Usage.
    pub speed: bool,
    pub step_min: i64,
    /// Accounts of the picked profile; `None` = all accounts.
    pub scope: Option<HashSet<String>>,
    /// The first load finished (an empty chart then reads "No data yet").
    pub has_loaded: bool,
}

impl Overview {
    pub fn new(window: &str, preset: &str, accounts: Vec<Account>, now: f64) -> Self {
        // Same container as History: Pan by default, toggle to Zoom.
        let inner = Interaction::new(preset, now);
        Self {
            inner,
            window: window.to_string(),
            accounts,
            series: BTreeMap::new(),
            limited: BTreeMap::new(),
            hidden: HashSet::new(),
            speed: false,
            step_min: STEPS[0],
            scope: None,
            has_loaded: false,
        }
    }

    pub fn loaded(
        &mut self,
        series: BTreeMap<String, Vec<Entry>>,
        limited: BTreeMap<String, Vec<Entry>>,
    ) {
        self.series = series;
        self.limited = limited;
        self.inner.loaded(Vec::new());
        self.has_loaded = true;
    }

    /// On in the legend and inside the picked profile.
    fn shown(&self, id: &str) -> bool {
        !self.hidden.contains(id) && self.in_scope(id)
    }

    fn in_scope(&self, id: &str) -> bool {
        self.scope.as_ref().is_none_or(|s| s.contains(id))
    }

    pub fn set_scope(&mut self, scope: Option<HashSet<String>>) {
        self.rescope(|o| o.scope = scope);
    }

    /// Changes the accounts or the scope. When that changes which accounts are in scope, all of
    /// them show (macOS `onChange(of: Set(scopedIds))`); from or to none, the chart starts over
    /// on 5h, as macOS builds its container again.
    fn rescope(&mut self, change: impl FnOnce(&mut Self)) {
        let before = self.scoped_ids();
        change(self);
        let ids = self.scoped_ids();
        if ids == before {
            return;
        }
        self.hidden.clear();
        if ids.is_empty() || before.is_empty() {
            let (w, h) = self.inner.size();
            self.inner = Interaction::new(DEFAULT_PRESET, now_ms());
            self.inner.set_size(w, h);
        }
    }

    fn scoped_ids(&self) -> HashSet<String> {
        self.accounts.iter().filter(|a| self.in_scope(&a.id)).map(|a| a.id.clone()).collect()
    }

    /// The picked profile has no account the app lists.
    pub fn scope_is_empty(&self) -> bool {
        self.scope.is_some() && !self.accounts.iter().any(|a| self.in_scope(&a.id))
    }

    /// No account in scope has data.
    fn no_data(&self) -> bool {
        !self.accounts.iter().any(|a| self.in_scope(&a.id) && self.series.get(&a.id).is_some_and(|s| !s.is_empty()))
    }

    /// Shown accounts with data, with their palette slot (by list position) and the points
    /// macOS loads for the range.
    fn selected(&self) -> impl Iterator<Item = (i32, &Account, &[Entry])> {
        self.accounts.iter().enumerate().filter_map(move |(i, a)| {
            if !self.shown(&a.id) {
                return None;
            }
            self.series
                .get(&a.id)
                .filter(|v| !v.is_empty())
                .map(|v| (palette_slot(i), a, vis_with_context(v, self.inner.range)))
        })
    }

    /// A legend click; hiding the last shown account shows them all again.
    pub fn toggle(&mut self, id: &str) {
        if !self.hidden.remove(id) {
            self.hidden.insert(id.to_string());
        }
        if !self.accounts.iter().any(|a| self.shown(&a.id)) {
            self.hidden.clear();
        }
    }

    pub fn view(&self, now_ms: f64, offset: Offset) -> OverviewView {
        if self.speed {
            return self.speed_view(now_ms, offset);
        }
        let mut v = self.inner.view(now_ms, offset);
        let sc = self.inner.scale();
        let range = self.inner.range;

        let mut lines = Vec::new();
        let mut limits = Vec::new();
        for (slot, a, entries) in self.selected() {
            if let Some(l) = self.limited.get(&a.id) {
                limits.extend(
                    l.iter()
                        .filter(|e| e.ms >= range.from_ms && e.ms <= range.to_ms)
                        .map(|e| (sc.x(e.ms), sc.y(e.value))),
                );
            }
            lines.push(ChartLine { path: series_path(entries, &sc), slot });
        }

        // As macOS: the dashed rule follows the pointer; the card lists every
        // shown account's interpolated value and local burn rate at that instant.
        v.tip = v.cross.map(|(hx, _)| {
            let ms = x_to_ms(hx, &sc);
            let rows = self
                .accounts
                .iter()
                .enumerate()
                .filter(|(_, a)| self.shown(&a.id))
                .map(|(i, a)| {
                    let es = self.series.get(&a.id).map(Vec::as_slice).unwrap_or(&[]);
                    TipRow {
                        name: a.name.clone(),
                        slot: palette_slot(i),
                        value: interpolate(es, ms),
                        rate: rate_at(es, ms),
                    }
                })
                .collect();
            Tip {
                time: local_stamp(ms, offset),
                rows,
            }
        });
        v.line_path.clear();
        v.range_time.clear();
        v.range_usage.clear();
        v.empty = self.no_data();

        // Plan-weighted Avg over the visible range (macOS `weightedAverageRate`).
        let pairs: Vec<(&[Entry], f64)> = self.selected().map(|(_, a, e)| (e, a.weight)).collect();
        (v.avg_text, v.avg_hot) = match weighted_average_rate(&pairs, range.from_ms, range.to_ms) {
            Some(r) => (format!("Avg: {r:.1}%/h"), Some(r > 0.1)),
            None => ("Avg: --".to_string(), None),
        };

        (v, lines, self.legend(), limits)
    }

    fn legend(&self) -> Vec<ChartLegendItem> {
        self.accounts
            .iter()
            .enumerate()
            .filter(|(_, a)| self.in_scope(&a.id))
            .map(|(i, a)| ChartLegendItem {
                id: a.id.clone(),
                name: a.name.clone(),
                // macOS shows the email only when the name is not already it.
                email: if a.email == a.name { String::new() } else { a.email.clone() },
                slot: palette_slot(i),
                on: !self.hidden.contains(&a.id),
            })
            .collect()
    }

    /// Speed: Max-equivalent %/h per account and their Total, straight lines between bucket
    /// ends (rules in `contract/README.md`, "Speed series").
    fn speed_view(&self, now_ms: f64, offset: Offset) -> OverviewView {
        let mut v = self.inner.view(now_ms, offset);
        let sc = self.inner.scale();
        let range = self.inner.range;
        let step_ms = self.step_min as f64 * 60_000.0;
        // As macOS: every bucket is aligned with the range end's offset.
        let bucket_offset = offset(range.to_ms);
        let accounts: Vec<(i32, &Account, Vec<SpeedPoint>, f64)> = self
            .selected()
            .map(|(slot, a, e)| {
                let p = account_speed(e, step_ms, bucket_offset, range.from_ms, range.to_ms, a.weight / 10.0);
                (slot, a, p, e.last().map_or(0.0, |x| x.ms))
            })
            .collect();
        let inputs: Vec<AccountSpeed> =
            accounts.iter().map(|(_, _, p, last)| AccountSpeed { points: p, last_entry_ms: *last }).collect();
        let total = total_speed(&inputs, now_ms);
        let top = speed_top(accounts.iter().flat_map(|a| a.2.iter()).chain(&total).map(|p| p.value));

        let (y0, y1) = (sc.bottom, frame_top(&sc));
        let y = |value: f64| y0 - (value / top) * (y0 - y1);
        let path = |points: &[SpeedPoint]| -> String {
            points
                .iter()
                .enumerate()
                .map(|(i, p)| format!("{} {:.2} {:.2}", if i == 0 { "M" } else { "L" }, sc.x(p.end_ms), y(p.value)))
                .collect::<Vec<_>>()
                .join(" ")
        };
        let mut lines: Vec<ChartLine> =
            accounts.iter().filter(|a| !a.2.is_empty()).map(|a| ChartLine { path: path(&a.2), slot: a.0 }).collect();
        if !total.is_empty() {
            lines.push(ChartLine { path: path(&total), slot: TOTAL_SLOT });
        }
        let step = tick_step(top);
        v.y_ticks = (0..)
            .map(|i| step * f64::from(i))
            .take_while(|t| *t <= top)
            .map(|t| (y(t), format!("{t:.1}")))
            .collect();

        // The hovered bucket is the one with end - step < hover <= end, on the local clock.
        v.tip = v.cross.map(|(hx, _)| {
            let ms = x_to_ms(hx, &sc);
            let end = ((ms + bucket_offset) / step_ms).ceil() * step_ms - bucket_offset;
            let at = |p: &[SpeedPoint]| p.iter().find(|p| (p.end_ms - end).abs() < 1.0).map(|p| p.value);
            let mut rows: Vec<TipRow> = accounts
                .iter()
                .map(|(slot, a, p, _)| TipRow { name: a.name.clone(), slot: *slot, value: at(p), rate: None })
                .collect();
            rows.push(TipRow { name: "Total".into(), slot: TOTAL_SLOT, value: at(&total), rate: None });
            Tip { time: bucket_label(end, step_ms, now_ms, offset), rows }
        });
        v.line_path.clear();
        v.range_time.clear();
        v.range_usage.clear();
        // macOS `showsAverageRate: !isSpeed`.
        v.avg_text.clear();
        v.empty = self.no_data();
        (v, lines, self.legend(), Vec::new())
    }
}

/// The y-axis top: 10% above the largest value, rounded up to a multiple of 5, at least 10.
fn speed_top(values: impl Iterator<Item = f64>) -> f64 {
    let max = values.fold(0.0, f64::max);
    ((max * 1.1 / 5.0).ceil() * 5.0).max(MIN_SPEED_TOP)
}

/// "14:00–14:06", with the day in front unless the bucket ends today.
fn bucket_label(end_ms: f64, step_ms: f64, now_ms: f64, offset: Offset) -> String {
    let (from, to) = (local_stamp(end_ms - step_ms, offset), local_stamp(end_ms, offset));
    let clock = |s: &str| s.rsplit(' ').next().unwrap_or(s).to_string();
    let label = format!("{}\u{2013}{}", clock(&from), clock(&to));
    if local_day(end_ms, offset) == local_day(now_ms, offset) {
        return label;
    }
    match to.rsplit_once(' ') {
        Some((d, _)) => format!("{d} {label}"),
        None => label,
    }
}

fn accounts_of(cx: &App) -> Vec<Account> {
    let d = dash().read(cx);
    d.rows
        .iter()
        .map(|r| {
            let ui = d.ui_row(r);
            Account { id: ui.id, name: ui.name, email: ui.email, weight: plan_weight(&ui.plan) }
        })
        .collect()
}

type Series = BTreeMap<String, Vec<Entry>>;

/// The whole window's history per account (so pan / zoom stay in memory) and
/// each account's limited samples.
fn read_all(code: i64, now: f64) -> (Series, Series) {
    let store = match UsageLogStore::open() {
        Ok(s) => s,
        Err(e) => {
            eprintln!("overview: usage log unavailable: {e}");
            return (Series::new(), Series::new());
        }
    };
    let from = (now - HISTORY_DAYS * 86_400_000.0) / 1000.0;
    let mut series = Series::new();
    let mut limited = Series::new();
    for (id, pts) in store.series_all(code, from, now / 1000.0) {
        let pts = with_reset_transitions(&pts);
        let entries = points_to_entries(&pts);
        if entries.is_empty() {
            continue;
        }
        let pairs: Vec<(Entry, bool)> = entries
            .iter()
            .copied()
            .zip(pts.iter().map(|p| p.is_limited))
            .collect();
        limited.insert(id.clone(), limit_points(&pairs));
        series.insert(id, entries);
    }
    (series, limited)
}

/// Reads the current window on a worker; applies on the UI thread unless superseded.
fn load(cx: &App) {
    let generation = GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
    let Some(code) = dash().read(cx).overview.as_ref().map(|o| window_code(&o.window)) else { return };
    std::thread::spawn(move || {
        let (series, limited) = read_all(code, now_ms());
        post(move |cx| {
            if GENERATION.load(Ordering::SeqCst) == generation {
                update(cx, |o| o.loaded(series, limited));
            }
        });
    });
}

/// Runs `f` on the open pane (if any) and redraws.
pub fn update(cx: &mut App, f: impl FnOnce(&mut Overview)) {
    with(cx, |d, _| {
        if let Some(o) = d.overview.as_mut() {
            f(o);
        }
    });
}

/// As macOS (@State): every visit starts on 5h with all accounts shown.
pub fn open(cx: &mut App) {
    let accounts = accounts_of(cx);
    with(cx, |d, _| {
        let mut o = Overview::new(DEFAULT_WINDOW, DEFAULT_PRESET, accounts, now_ms());
        (o.speed, o.step_min) = (d.overview_speed, d.overview_step);
        o.set_scope(d.overview_scope_ids());
        d.overview = Some(o);
    });
    load(cx);
}

pub fn close(cx: &mut App) {
    GENERATION.fetch_add(1, Ordering::SeqCst);
    with(cx, |d, _| d.overview = None);
}

pub fn set_window(cx: &mut App, window: &str) {
    update(cx, |o| {
        if o.window != window {
            o.window = window.to_string();
            o.series.clear();
            o.limited.clear();
            o.has_loaded = false;
            o.inner.clear_for_reload();
        }
    });
    load(cx);
}

/// A refresh finished: refresh the legend accounts, slide a following range to
/// "now" and reload so fresh points show (after the drag, when one is in progress). No-op when
/// the pane is not open.
pub fn on_refresh(cx: &mut App) {
    if dash().read(cx).overview.is_none() {
        return;
    }
    let accounts = accounts_of(cx);
    let scope = dash().read(cx).overview_scope_ids();
    let mut held = false;
    update(cx, |o| {
        o.rescope(|o| (o.accounts, o.scope) = (accounts, scope));
        held = o.inner.hold_refresh();
        if !held {
            o.inner.live_tick(now_ms());
        }
    });
    if !held {
        load(cx);
    }
}

/// The space between the speed axis' labels: the first of 1, 2, 5, 10, ... that leaves at most
/// four of them.
fn tick_step(top: f64) -> f64 {
    let ten = 10f64.powf((top / 3.0).log10().floor());
    [1.0, 2.0, 5.0, 10.0].map(|k| k * ten).into_iter().find(|s| *s >= top / 3.0).unwrap_or(top)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chart::Mode;
    use crate::chart_model::utc;

    #[test]
    fn speed_shows_accounts_then_a_total_and_no_average() {
        let mut o = ov();
        o.speed = true;
        let (v, lines, _, limits) = o.view(NOW, utc);
        // Only a covers whole buckets; the Total follows it.
        assert_eq!(lines.iter().map(|l| l.slot).collect::<Vec<_>>(), [0, TOTAL_SLOT]);
        assert!(v.avg_text.is_empty() && limits.is_empty());
        assert_eq!(v.y_ticks.iter().map(|t| t.1.as_str()).collect::<Vec<_>>(), ["0.0", "5.0", "10.0"]);
    }

    #[test]
    fn speed_ticks_are_round_numbers() {
        assert_eq!([10.0, 15.0, 20.0, 45.0, 100.0].map(tick_step), [5.0, 5.0, 10.0, 20.0, 50.0]);
    }

    #[test]
    fn speed_axis_top_rounds_up_to_fives() {
        assert_eq!(speed_top([1.0].into_iter()), 10.0);
        assert_eq!(speed_top([19.0, 3.0].into_iter()), 25.0);
    }

    #[test]
    fn bucket_labels_name_the_day_unless_today() {
        let end = NOW + 6.0 * 60_000.0;
        assert_eq!(bucket_label(end, 360_000.0, NOW + H, utc), "00:00\u{2013}00:06");
        assert!(bucket_label(end, 360_000.0, NOW + 30.0 * H, utc).ends_with(" 00:00\u{2013}00:06"));
    }

    #[test]
    fn a_scope_limits_lines_and_legend_and_resets_the_toggles() {
        let mut o = ov();
        o.toggle("a");
        o.set_scope(Some(HashSet::from(["a".to_string()])));
        let (_, lines, legend, _) = o.view(NOW, utc);
        assert_eq!((lines.len(), legend.len(), legend[0].on), (1, 1, true));
        assert!(!o.scope_is_empty());
        o.set_scope(Some(HashSet::new()));
        assert!(o.scope_is_empty());
    }

    #[test]
    fn the_toggles_reset_only_when_the_accounts_in_scope_change() {
        let mut o = ov();
        let on = |o: &Overview| o.view(NOW, utc).2.iter().map(|l| l.on).collect::<Vec<_>>();
        o.toggle("a");
        // The same accounts, picked as a profile and listed in another order.
        o.set_scope(Some(HashSet::from(["a", "b", "c", "gone"].map(String::from))));
        o.rescope(|o| o.accounts.reverse());
        assert_eq!(on(&o), [true, true, false]);
        // A refresh that lists one more account in scope shows them all.
        o.rescope(|o| o.accounts.push(acct("gone")));
        assert_eq!(on(&o), [true; 4]);
    }

    #[test]
    fn hiding_the_last_shown_account_shows_them_all() {
        let mut o = ov();
        o.set_scope(Some(HashSet::from(["a", "b"].map(String::from))));
        o.toggle("a");
        o.toggle("b");
        assert!(o.view(NOW, utc).2.iter().all(|l| l.on));
    }

    #[test]
    fn only_the_accounts_in_scope_count_as_data() {
        let mut o = ov();
        o.set_scope(Some(HashSet::from(["c".to_string()])));
        assert!(o.view(NOW, utc).0.empty);
        o.speed = true;
        assert!(o.view(NOW, utc).0.empty);
    }

    #[test]
    fn an_empty_scope_starts_the_chart_over() {
        let mut o = ov();
        o.inner.set_preset("7d", NOW);
        o.inner.set_mode(Mode::Zoom);
        o.set_scope(Some(HashSet::from(["a".to_string()])));
        assert_eq!(o.inner.preset, "7d", "a scope with accounts keeps the range");
        o.set_scope(Some(HashSet::new()));
        assert_eq!((o.inner.preset.as_str(), o.inner.mode, o.inner.custom), ("5h", Mode::Pan, false));
        assert!((o.inner.range.to_ms - now_ms()).abs() < 60_000.0);
        assert_eq!(o.inner.size(), (536.0, 336.0));
    }

    #[test]
    fn speed_gets_the_range_and_two_samples_each_side() {
        // A poll every 2 minutes for an hour before NOW, then more after the range.
        let mut o = ov();
        o.speed = true;
        o.step_min = 30;
        let polls = (0..60).map(|k| Entry { ms: NOW - H + f64::from(k) * 120_000.0, value: f64::from(k) }).collect();
        o.loaded(BTreeMap::from([("a".to_string(), polls)]), BTreeMap::new());
        o.inner.range = claude_dashboard_core::chart::Range { from_ms: NOW - 0.75 * H, to_ms: NOW };
        // The bucket that starts 15 minutes before the range is not covered by the two samples
        // before it, so the first point ends at NOW.
        let path = o.view(NOW, utc).1[0].path.clone();
        assert_eq!(path.matches(['M', 'L']).count(), 1, "{path}");
        assert!(path.starts_with(&format!("M {:.2} ", o.inner.scale().x(NOW))), "{path}");
    }

    const H: f64 = 3_600_000.0;
    const NOW: f64 = 1_000.0 * 86_400_000.0;

    fn acct(id: &str) -> Account {
        Account {
            id: id.into(),
            name: id.to_uppercase(),
            email: format!("{id}@x.dev"),
            weight: 1.0,
        }
    }

    fn ov() -> Overview {
        let mut o = Overview::new("5h", "5h", vec![acct("a"), acct("b"), acct("c")], NOW);
        o.inner.set_size(536.0, 336.0);
        let mut m = BTreeMap::new();
        m.insert(
            "a".to_string(),
            vec![
                Entry {
                    ms: NOW - 3.0 * H,
                    value: 10.0,
                },
                Entry {
                    ms: NOW - 1.0 * H,
                    value: 30.0,
                },
            ],
        );
        m.insert(
            "b".to_string(),
            vec![Entry {
                ms: NOW - 2.0 * H,
                value: 50.0,
            }],
        );
        o.loaded(m, BTreeMap::new());
        o
    }

    #[test]
    fn opens_on_the_5h_preset_like_macos() {
        assert_eq!(DEFAULT_PRESET, "5h");
        let o = Overview::new(DEFAULT_WINDOW, DEFAULT_PRESET, Vec::new(), NOW);
        assert_eq!(o.inner.preset, "5h");
    }

    #[test]
    fn window_codes() {
        assert_eq!(
            (window_code("5h"), window_code("7d"), window_code("fable")),
            (0, 1, 3)
        );
    }

    #[test]
    fn account_without_data_is_absent_not_zero() {
        let o = ov();
        let (v, lines, legend, _) = o.view(NOW, utc);
        assert_eq!(lines.len(), 2, "c has no data -> no line");
        assert!(!v.empty);
        // c still has its legend row (macOS lists every account).
        assert_eq!(legend.len(), 3);
    }

    #[test]
    fn colours_follow_list_position_like_macos() {
        let mut o = ov();
        o.toggle("a");
        // b keeps slot 1 (cyan) with a hidden; the legend keeps every slot.
        let (_, lines, legend, _) = o.view(NOW, utc);
        assert_eq!(lines.iter().map(|l| l.slot).collect::<Vec<_>>(), [1]);
        assert_eq!(legend.iter().map(|l| l.slot).collect::<Vec<_>>(), [0, 1, 2]);
        assert_eq!(legend[0].email.as_str(), "a@x.dev");
        // The email is left out when it is the name.
        o.accounts[1].email = o.accounts[1].name.clone();
        assert_eq!(o.view(NOW, utc).2[1].email.as_str(), "");
    }

    #[test]
    fn toggle_hides_and_shows_line() {
        let mut o = ov();
        o.toggle("a");
        assert_eq!(o.view(NOW, utc).1.len(), 1);
        assert!(!o.view(NOW, utc).2[0].on);
        o.toggle("a");
        assert_eq!(o.view(NOW, utc).1.len(), 2);
    }

    #[test]
    fn hover_lists_each_selected_account() {
        let mut o = ov();
        let sc = o.inner.scale();
        o.inner.hover_at(sc.x(NOW - 2.0 * H), sc.top + 5.0);
        let (v, _lines, _, _) = o.view(NOW, utc);
        assert!(v.cross.is_some());
        let tip = v.tip.expect("card");
        let names: Vec<&str> = tip.rows.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["A", "B", "C"]);
        assert_eq!(tip.rows[1].value, Some(50.0));
        o.toggle("b");
        let tip = o.view(NOW, utc).0.tip.expect("card");
        assert_eq!(tip.rows.len(), 2);
        assert_eq!(tip.rows[1].slot, 2, "c keeps its own colour");
    }

    #[test]
    fn hover_tooltip_interpolates_and_shows_rate_like_macos() {
        let mut o = ov();
        let sc = o.inner.scale();
        // a: 10% at -3h, 30% at -1h -> 20% at -2h, +10%/h. b has one sample: 50%, no rate.
        o.inner.hover_at(sc.x(NOW - 2.0 * H), sc.top + 5.0);
        let tip = o.view(NOW, utc).0.tip.expect("card");
        let a = &tip.rows[0];
        assert!((a.value.unwrap() - 20.0).abs() < 1e-9 && a.rate == Some(10.0));
        assert_eq!((tip.rows[1].value, tip.rows[1].rate), (Some(50.0), None));
        // No data: no value, rate "--".
        assert_eq!((tip.rows[2].value, tip.rows[2].rate), (None, None));
        // The rule follows the pointer exactly (no snapping to a sample).
        let hx = sc.x(NOW - 2.2 * H);
        o.inner.hover_at(hx, sc.top + 5.0);
        assert_eq!(o.view(NOW, utc).0.cross.map(|c| c.0), Some(hx));
    }

    #[test]
    fn avg_rate_text_uses_weighted_rate() {
        // a (w1) climbs 10 -> 30 (+20) and 20 -> 50 (+30); b (w5) +10; c (w20) has one point
        // and does not count. Sum = (50*1 + 10*5) / 6 per 10h.
        let mut o = Overview::new("5h", "5h", vec![acct("a"), acct("b"), acct("c")], NOW);
        o.accounts[1].weight = 5.0;
        o.accounts[2].weight = 20.0;
        o.inner.range = claude_dashboard_core::chart::Range {
            from_ms: NOW - 10.0 * H,
            to_ms: NOW,
        };
        let e = |h: f64, v: f64| Entry {
            ms: NOW - 10.0 * H + h * H,
            value: v,
        };
        let mut m = BTreeMap::new();
        m.insert(
            "a".to_string(),
            vec![e(1.0, 10.0), e(2.0, 30.0), e(3.0, 20.0), e(4.0, 50.0)],
        );
        m.insert("b".to_string(), vec![e(1.0, 0.0), e(2.0, 10.0)]);
        m.insert("c".to_string(), vec![e(5.0, 70.0)]);
        o.loaded(m, BTreeMap::new());
        let (v, ..) = o.view(NOW, utc);
        assert_eq!(v.avg_text, "Avg: 1.7%/h");
        assert_eq!(v.avg_hot, Some(true), "1.7%/h is above 0.1");
        // toggling b off drops its weight from the mean
        o.toggle("b");
        o.toggle("c");
        assert_eq!(
            o.view(NOW, utc).0.avg_text,
            format!("Avg: {:.1}%/h", 50.0 / 10.0)
        );
        // only c, with its one point, left
        o.toggle("c");
        o.toggle("a");
        assert_eq!(o.view(NOW, utc).0.avg_text, "Avg: --");
    }

    #[test]
    fn plan_weights_follow_macos() {
        assert_eq!(
            ["Pro", "Max 5x", "Max 20x", "Max", "Team", "Enterprise", "Free"].map(plan_weight),
            [1.0, 5.0, 20.0, 10.0, 1.0, 1.0, 1.0]
        );
    }

    #[test]
    fn noon_rules_and_limit_points_are_drawn() {
        let mut o = ov();
        // a 48h range always contains a local noon (offset 0 here).
        o.inner.set_preset("3d", NOW);
        let mut lim = BTreeMap::new();
        lim.insert(
            "a".to_string(),
            vec![Entry {
                ms: NOW - 1.0 * H,
                value: 100.0,
            }],
        );
        let series = o.series.clone();
        o.loaded(series, lim);
        let (v, _, _, limits) = o.view(NOW, utc);
        assert!(!v.noon_path.is_empty());
        assert_eq!(limits.len(), 1);
        // hiding the account hides its limit marker
        o.toggle("a");
        assert!(o.view(NOW, utc).3.is_empty());
    }

    #[test]
    fn overview_defaults_to_pan_and_toggles_to_zoom() {
        let mut o = ov();
        assert!(o.view(NOW, utc).0.pan_mode);
        o.inner.set_mode(Mode::Zoom);
        assert!(!o.view(NOW, utc).0.pan_mode);
    }

    #[test]
    fn pan_sets_custom_and_keeps_series() {
        let mut o = ov();
        o.inner.press(100.0, 100.0);
        o.inner.drag_to(140.0, 100.0, NOW);
        let (v, lines, ..) = o.view(NOW, utc);
        assert!(v.custom);
        assert!(lines.len() <= 2);
        assert!(!o.series.is_empty());
    }

    #[test]
    fn a_line_crosses_a_range_without_samples() {
        let mut o = ov();
        let sc = o.inner.scale();
        // Between a's samples, 3h and 1h ago; b's only one stays left of the plot.
        o.inner.select(sc.x(NOW - 1.8 * H), sc.x(NOW - 1.2 * H));
        let sc = o.inner.scale();
        let (_, lines, ..) = o.view(NOW, utc);
        assert!(lines[0].path.starts_with(&format!("M {:.2} ", sc.x(NOW - 3.0 * H))), "{}", lines[0].path);
        assert!(lines[0].path.ends_with(&format!("{:.2} {:.2}", sc.x(NOW - H), sc.y(30.0))), "{}", lines[0].path);
        assert_eq!(lines[1].path, format!("M {:.2} {:.2}", sc.x(NOW - 2.0 * H), sc.y(50.0)));
    }
}
