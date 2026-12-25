//! The per-account History chart (macOS `AccountDetailView`): the reusable
//! `chart::Interaction` container plus what only this chart has - the whole window's history
//! loaded off the UI thread, limit points, the 5h reset markers on the 7d window and the
//! Reset Cycles list. The state lives in `Dash::history`; `ui::chart` draws it.

use std::sync::atomic::{AtomicU64, Ordering};

use claude_dashboard_core::chart::{limit_points, with_reset_transitions, Entry, Offset};
use claude_dashboard_core::store::{ResetCycle, UsageLogStore};
use gpui::App;

use crate::app::{dash, with};
use crate::chart::{frame_top, now_ms, Interaction, Mode, View, DEFAULT_PRESET};
use crate::chart_model::{dashed_hlines, dashed_vlines, day_bands, local_stamp, points_to_entries, rects_path};
use crate::ui::post::post;

/// How far back the loaded history reaches (covers the 30d preset and pans).
const HISTORY_DAYS: f64 = 400.0;

/// Bumped on every open / window change / close so a slow worker never
/// overwrites a newer view.
static GENERATION: AtomicU64 = AtomicU64::new(0);

/// Everything one worker read for one account + window.
#[derive(Debug, Clone, Default)]
pub struct Loaded {
    pub entries: Vec<Entry>,
    pub limited: Vec<Entry>,
    pub cycles: Vec<ResetCycle>,
    /// 5h reset instants (ms); only read for the 7d window.
    pub five_h_resets: Vec<f64>,
}

/// The chart parts the shared `View` does not carry.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Extras {
    /// Every other local day shaded (macOS `chartDayBands`).
    pub band_path: String,
    /// The red dashed 100% limit rule.
    pub limit_path: String,
    pub reset_path: String,
    pub reset_xs: Vec<f64>,
    pub limit_points: Vec<(f64, f64)>,
    /// (range label, peak %, points, selected) newest first.
    pub cycles: Vec<(String, f64, usize, bool)>,
    pub has_cycle: bool,
}

pub struct History {
    pub id: String,
    pub inner: Interaction,
    limited: Vec<Entry>,
    cycles: Vec<ResetCycle>,
    five_h_resets: Vec<f64>,
}

impl History {
    pub fn new(id: &str, window: i64, now: f64) -> Self {
        let mut inner = Interaction::new(DEFAULT_PRESET, now);
        inner.set_window(window);
        inner.set_mode(Mode::Pan);
        Self {
            id: id.to_string(),
            inner,
            limited: Vec::new(),
            cycles: Vec::new(),
            five_h_resets: Vec::new(),
        }
    }

    pub fn loaded(&mut self, l: Loaded, now: f64) {
        self.limited = l.limited;
        self.cycles = l.cycles;
        self.five_h_resets = l.five_h_resets;
        self.inner.loaded(l.entries);
        // The picked cycle is known by its first sample: the newest one still grows, and its
        // reset time moves with every poll. One that no longer exists (the log was trimmed) is
        // dropped.
        if let Some(c) = self.inner.selected_cycle {
            match self.cycles.iter().find(|x| x.first_unix == c.first_unix) {
                Some(x) => self.inner.selected_cycle = Some(*x),
                None => self.inner.select_cycle(None, now),
            }
        }
    }

    /// The window picker: new window, data reloaded by the caller.
    pub fn switch_window(&mut self, window: i64) {
        self.inner.set_window(window);
        self.inner.clear_for_reload();
        self.limited.clear();
        self.cycles.clear();
        self.five_h_resets.clear();
    }

    pub fn select_cycle_at(&mut self, index: usize) {
        if let Some(c) = self.cycles.get(index).copied() {
            self.inner.select_cycle(Some(c), now_ms());
        }
    }

    pub fn view(&self, now_ms: f64, offset: Offset) -> (View, Extras) {
        let v = self.inner.view(now_ms, offset);
        let sc = self.inner.scale();
        let r = self.inner.range;
        let in_range = |ms: f64| ms >= r.from_ms && ms <= r.to_ms;
        let logs = self.inner.logs();
        let shown = |ms: f64| logs.first().is_some_and(|f| ms >= f.ms) && logs.last().is_some_and(|l| ms <= l.ms);

        let limit_points = self
            .limited
            .iter()
            .filter(|e| in_range(e.ms) && shown(e.ms))
            .map(|e| (sc.x(e.ms), sc.y(e.value)))
            .collect();
        // macOS draws the 5h resets only while the 7d window is shown.
        let reset_xs: Vec<f64> = if self.inner.window == 1 {
            self.five_h_resets
                .iter()
                .copied()
                .filter(|&ms| in_range(ms))
                .map(|ms| sc.x(ms))
                .collect()
        } else {
            Vec::new()
        };
        let selected = self.inner.selected_cycle.map(|c| c.first_unix);
        let cycles = self
            .cycles
            .iter()
            .map(|c| {
                (
                    format!(
                        "{} \u{2013} {}",
                        local_stamp(c.first_unix * 1000.0, offset),
                        local_stamp(c.resets_at_unix * 1000.0, offset)
                    ),
                    c.peak,
                    c.points,
                    selected == Some(c.first_unix),
                )
            })
            .collect();
        // As macOS: bands over the days of the loaded points (not the range's), clipped to the
        // range, so the first loaded day decides which days are shaded.
        let bands: Vec<(f64, f64)> = match (logs.first(), logs.last()) {
            (Some(f), Some(l)) => day_bands(f.ms, l.ms, offset)
                .into_iter()
                .filter(|&(a, b)| b > r.from_ms && a < r.to_ms)
                .map(|(a, b)| (sc.x(a.max(r.from_ms)), sc.x(b.min(r.to_ms))))
                .collect(),
            _ => Vec::new(),
        };
        let top = frame_top(&sc);
        let extras = Extras {
            band_path: rects_path(&bands, top, sc.bottom),
            limit_path: dashed_hlines(&[sc.y(100.0)], sc.left, sc.right, 5.0, 5.0),
            reset_path: dashed_vlines(&reset_xs, top, sc.bottom, 2.0, 4.0),
            reset_xs,
            limit_points,
            cycles,
            has_cycle: selected.is_some(),
        };
        (v, extras)
    }
}

fn read_loaded(account_id: &str, window: i64, now: f64) -> Loaded {
    let store = match UsageLogStore::open() {
        Ok(s) => s,
        Err(e) => {
            eprintln!("history: usage log unavailable: {e}");
            return Loaded::default();
        }
    };
    let from = (now - HISTORY_DAYS * 86_400_000.0) / 1000.0;
    let points = with_reset_transitions(&store.series(account_id, window, from, now / 1000.0));
    let pairs: Vec<(Entry, bool)> = points
        .iter()
        .map(|p| {
            (
                Entry {
                    ms: p.t_unix * 1000.0,
                    value: p.utilization,
                },
                p.is_limited,
            )
        })
        .collect();
    let five_h_resets = if window == 1 {
        store
            .reset_cycles(account_id, 0)
            .iter()
            .map(|c| c.resets_at_unix * 1000.0)
            .collect()
    } else {
        Vec::new()
    };
    Loaded {
        entries: points_to_entries(&points),
        limited: limit_points(&pairs),
        cycles: store.reset_cycles(account_id, window),
        five_h_resets,
    }
}

/// Read the current account + window on a worker; apply on the UI thread
/// unless a newer request superseded it.
fn load(cx: &App) {
    let generation = GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
    let Some((id, window)) = dash().read(cx).history.as_ref().map(|h| (h.id.clone(), h.inner.window)) else {
        return;
    };
    std::thread::spawn(move || {
        let now = now_ms();
        let loaded = read_loaded(&id, window, now);
        post(move |cx| {
            if GENERATION.load(Ordering::SeqCst) == generation {
                update(cx, |h| h.loaded(loaded, now));
            }
        });
    });
}

/// Runs `f` on the open chart (if any) and redraws.
pub fn update(cx: &mut App, f: impl FnOnce(&mut History)) {
    with(cx, |d, _| {
        if let Some(h) = d.history.as_mut() {
            f(h);
        }
    });
}

/// Shows account `id` on `window` (5h = 0, 7d = 1, Fable = 3). The account already open
/// keeps its range, as on macOS.
pub fn open(cx: &mut App, id: &str, window: i64) {
    with(cx, |d, _| match d.history.as_mut() {
        Some(h) if h.id == id => {
            if h.inner.window != window {
                h.switch_window(window);
            }
        }
        _ => {
            d.history = Some(History::new(id, window, now_ms()));
            d.ui.cycles_open = false;
        }
    });
    load(cx);
}

pub fn close(cx: &mut App) {
    GENERATION.fetch_add(1, Ordering::SeqCst);
    with(cx, |d, _| d.history = None);
}

/// A refresh finished: slide the live window to "now" and reload so fresh points show (macOS
/// `handleLiveTick`). No-op when no chart is open or the ruler is armed (the measure anchors
/// on absolute dates); during a drag it waits for its end.
pub fn on_refresh(cx: &mut App) {
    if dash().read(cx).history.as_ref().is_none_or(|h| h.inner.ruler) {
        return;
    }
    let mut held = false;
    update(cx, |h| {
        held = h.inner.hold_refresh();
        if !held {
            h.inner.live_tick(now_ms());
        }
    });
    if !held {
        load(cx);
    }
}

/// Dev seed (only under `CLAUDE_DASHBOARD_FAKE_ROWS`, never in production):
/// logs history for the fake accounts f2/f3 (f1 stays empty so the "No data
/// yet" state is reachable): a reset and a limited point inside the last 24h
/// on the 5h window, and 5 days of 7d points. Runs on a worker; skips an
/// account/window that already has a reset.
pub fn seed_fake_history() {
    std::thread::spawn(|| {
        let Ok(mut store) = UsageLogStore::open() else {
            return;
        };
        store.batch(seed);
        crate::ui::post::post(|cx| {
            on_refresh(cx);
            crate::overview::on_refresh(cx);
        });
    });
}

fn seed(store: &mut UsageLogStore) {
    let now = now_ms() / 1000.0;
    // 5h window, one point every 40 min for ~26h: climbs to a limit, resets, climbs again.
    let five_h: [(&str, [f64; 40]); 2] = [
        (
            "f2",
            seed_5h(&[
                (0, 8.0),
                (5, 35.0),
                (11, 78.0),
                (13, 100.0),
                (14, 0.0),
                (24, 30.0),
                (39, 64.0),
            ]),
        ),
        (
            "f3",
            seed_5h(&[
                (0, 12.0),
                (7, 60.0),
                (14, 100.0),
                (16, 100.0),
                (17, 0.0),
                (28, 55.0),
                (39, 96.0),
            ]),
        ),
    ];
    for (id, vals) in five_h {
        if store.reset_cycles(id, 0).len() >= 2 {
            continue;
        }
        let n = vals.len() as f64;
        let reset_k = vals.iter().position(|&x| x == 0.0).unwrap_or(0);
        let reset_t = now - (n - 1.0 - reset_k as f64) * 2400.0;
        for (k, v) in vals.iter().enumerate() {
            let t = now - (n - 1.0 - k as f64) * 2400.0;
            let rat = if k < reset_k { reset_t } else { now + 7200.0 };
            store.record_at(id, 0, rat, *v, *v >= 100.0, t);
        }
    }
    // 7d window, one point every 6h for 5 days: three small steps and a reset.
    for (id, scale) in [("f2", 1.0_f64), ("f3", 1.4)] {
        if store.reset_cycles(id, 1).len() >= 2 {
            continue;
        }
        let vals: [f64; 20] = [
            5.0, 12.0, 20.0, 31.0, 44.0, 52.0, 60.0, 71.0, 83.0, 91.0, 0.0, 9.0, 18.0, 24.0,
            30.0, 38.0, 45.0, 52.0, 58.0, 66.0,
        ];
        let n = vals.len() as f64;
        let reset_k = vals.iter().position(|&x| x == 0.0).unwrap_or(0);
        let reset_t = now - (n - 1.0 - reset_k as f64) * 21_600.0;
        for (k, v) in vals.iter().enumerate() {
            let t = now - (n - 1.0 - k as f64) * 21_600.0;
            let rat = if k < reset_k { reset_t } else { now + 86_400.0 };
            store.record_at(id, 1, rat, (v * scale).min(100.0), false, t);
        }
    }
}

/// Piecewise-linear fill of 40 samples from `(index, value)` knots; a drop to
/// a small value after 100 is the reset.
fn seed_5h(knots: &[(usize, f64)]) -> [f64; 40] {
    let mut out = [0.0; 40];
    for w in knots.windows(2) {
        let ((i0, v0), (i1, v1)) = (w[0], w[1]);
        for (i, slot) in out.iter_mut().enumerate().take(i1 + 1).skip(i0) {
            // The step right after a limit hit is the reset itself (no ramp).
            *slot = if i1 == i0 + 1 {
                if i == i0 {
                    v0
                } else {
                    v1
                }
            } else {
                v0 + (v1 - v0) * (i - i0) as f64 / (i1 - i0) as f64
            };
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chart_model::utc;

    const H: f64 = 3_600_000.0;
    const NOW: f64 = 1_000.0 * 86_400_000.0;

    fn e(h_ago: f64, v: f64) -> Entry {
        Entry {
            ms: NOW - h_ago * H,
            value: v,
        }
    }

    fn hist(window: i64) -> History {
        let mut h = History::new("a", window, NOW);
        h.inner.set_size(536.0, 336.0);
        h.inner.set_preset("7d", NOW);
        h.loaded(
            Loaded {
                entries: vec![e(30.0, 10.0), e(20.0, 100.0), e(10.0, 5.0), e(1.0, 20.0)],
                limited: vec![e(20.0, 100.0), e(300.0, 100.0)],
                cycles: vec![
                    ResetCycle {
                        resets_at_unix: (NOW - 10.0 * H) / 1000.0,
                        first_unix: (NOW - 20.0 * H) / 1000.0,
                        last_unix: (NOW - 1.0 * H) / 1000.0,
                        peak: 100.0,
                        points: 2,
                    },
                    ResetCycle {
                        resets_at_unix: (NOW - 30.0 * H) / 1000.0,
                        first_unix: (NOW - 40.0 * H) / 1000.0,
                        last_unix: (NOW - 31.0 * H) / 1000.0,
                        peak: 40.0,
                        points: 4,
                    },
                ],
                five_h_resets: vec![NOW - 12.0 * H, NOW - 400.0 * H],
            },
            NOW,
        );
        h
    }

    #[test]
    fn limit_points_only_inside_the_range() {
        let h = hist(0);
        let (_, x) = h.view(NOW, utc);
        assert_eq!(x.limit_points.len(), 1, "the 300h-old point is outside 7d");
    }

    #[test]
    fn day_bands_and_limit_rule() {
        // Samples from 30h to 1h ago (NOW is a UTC midnight): days NOW-2d,
        // NOW-1d; only the second (odd) one is shaded.
        let h = hist(0);
        let (_, x) = h.view(NOW, utc);
        assert_eq!(x.band_path.matches('Z').count(), 1, "{}", x.band_path);
        let sc = h.inner.scale();
        assert!(x
            .band_path
            .starts_with(&format!("M {:.2} ", sc.x(NOW - 24.0 * H))));
        assert!(x
            .limit_path
            .starts_with(&format!("M {:.2} {:.2} L", sc.left, sc.y(100.0))));
        // A 5h range inside the unshaded day has no band.
        let mut h = h;
        h.inner.set_preset("5h", NOW - 26.0 * H);
        assert!(h.view(NOW, utc).1.band_path.is_empty());
    }

    #[test]
    fn five_hour_resets_only_on_the_seven_day_window() {
        let (_, on_7d) = hist(1).view(NOW, utc);
        assert_eq!(on_7d.reset_xs.len(), 1);
        assert!(!on_7d.reset_path.is_empty());
        let (_, on_5h) = hist(0).view(NOW, utc);
        assert!(on_5h.reset_xs.is_empty() && on_5h.reset_path.is_empty());
    }

    #[test]
    fn cycle_selection_marks_the_row_and_shows_all_clears_it() {
        let mut h = hist(0);
        h.select_cycle_at(1);
        let (v, x) = h.view(NOW, utc);
        assert!(v.custom && x.has_cycle);
        assert_eq!(x.cycles.iter().filter(|c| c.3).count(), 1);
        assert!(x.cycles[1].3 && !x.cycles[0].3);
        h.inner.select_cycle(None, NOW);
        let (v, x) = h.view(NOW, utc);
        assert!(!v.custom && !x.has_cycle);
    }

    #[test]
    fn the_newest_cycle_stays_picked_while_its_reset_time_moves() {
        let mut h = hist(0);
        h.select_cycle_at(0);
        let range = h.inner.range;
        let newer = ResetCycle { resets_at_unix: NOW / 1000.0 + 60.0, points: 9, ..h.cycles[0] };
        h.loaded(Loaded { entries: vec![e(20.0, 100.0)], cycles: vec![newer], ..Default::default() }, NOW);
        assert_eq!(h.inner.selected_cycle, Some(newer), "with its new values");
        assert_eq!(h.inner.range, range);
        assert!(h.view(NOW, utc).1.cycles[0].3);
    }

    #[test]
    fn a_picked_cycle_hides_the_limit_points_of_the_others() {
        let mut h = hist(0);
        h.select_cycle_at(1);
        h.inner.set_preset("7d", NOW);
        assert!(h.view(NOW, utc).1.limit_points.is_empty());
    }

    #[test]
    fn day_bands_count_from_the_first_loaded_day() {
        let mut h = hist(0);
        let daily = (0..10).rev().map(|d| e(24.0 * f64::from(d) + 12.0, 10.0)).collect();
        h.loaded(Loaded { entries: daily, ..Default::default() }, NOW);
        // The range starts at the sample 60 h ago and the two before it are loaded too, so the
        // first day starts 5 days ago and the shaded ones 4 and 2 days ago.
        h.inner.range = claude_dashboard_core::chart::Range { from_ms: NOW - 60.0 * H, to_ms: NOW };
        let path = h.view(NOW, utc).1.band_path;
        let sc = h.inner.scale();
        assert_eq!(path.matches('Z').count(), 1, "{path}");
        assert!(path.starts_with(&format!("M {:.2} ", sc.x(NOW - 48.0 * H))), "{path}");
    }

    #[test]
    fn switching_window_empties_until_the_reload_lands() {
        let mut h = hist(0);
        h.switch_window(1);
        let (v, x) = h.view(NOW, utc);
        assert!(v.empty && v.loading && x.cycles.is_empty() && x.limit_points.is_empty());
        assert_eq!(h.inner.window, 1);
    }

    #[test]
    fn a_vanished_cycle_is_dropped_on_reload() {
        let mut h = hist(0);
        h.select_cycle_at(0);
        h.loaded(Loaded::default(), NOW);
        assert!(h.inner.selected_cycle.is_none());
    }

    #[test]
    fn seed_ramps_and_resets() {
        let v = seed_5h(&[(0, 8.0), (5, 35.0), (13, 100.0), (14, 0.0), (39, 64.0)]);
        assert_eq!(v[0], 8.0);
        assert_eq!(v[13], 100.0);
        assert_eq!(v[14], 0.0);
        assert_eq!(v[39], 64.0);
    }
}
