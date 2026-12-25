//! The reusable chart container: preset / range / pan / zoom / ruler / hover state and the
//! view it produces (`Interaction`, plain data). The per-account History chart
//! (`history.rs`) and the Overview (`overview.rs`) both wrap it. All geometry comes from
//! `core::chart` via `chart_model`; `ui::chart` only draws what this module computes.

use claude_dashboard_core::chart::{
    average_rate, make_scale, noon_markers, rate_at, window_summary, Entry, Offset, Range, Scale, Y_MAX,
};
use claude_dashboard_core::format::local_offset_at;
use claude_dashboard_core::store::ResetCycle;

use crate::chart_model::{
    axis_ticks, dashed_hlines, dashed_vlines, format_duration, interpolate, local_stamp,
    preset_span_ms, range_label, series_path, tip_on_left, window_span_ms, x_to_ms,
};

/// Space (px) around the plot frame. As macOS: no frame border, the plot runs
/// to the left edge and the y labels sit on the right; x labels go below.
pub(crate) const PAD_LEFT: f64 = 2.0;
pub(crate) const PAD_TOP: f64 = 4.0;
pub(crate) const PAD_RIGHT: f64 = 40.0;
pub(crate) const PAD_BOTTOM: f64 = 20.0;
/// macOS `.chartYScale(domain: 0...105)`: headroom so 100% is not the top edge.
const Y_DOMAIN_MAX: f64 = 105.0;
pub const DEFAULT_PRESET: &str = "24h";
/// The smallest zoom span (macOS `InteractiveChartContainer`: 5 minutes).
const MIN_ZOOM_MS: f64 = 5.0 * 60_000.0;
/// How far the pointer moves before a press is a drag (macOS `DragGesture(minimumDistance: 2)`).
const MIN_DRAG_PX: f64 = 2.0;
/// Samples loaded on each side of the range (macOS `logsBefore` / `logsAfter`).
const CONTEXT: usize = 2;

/// Drag behaviour on the plot (macOS `InteractionMode`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Pan,
    Zoom,
}

/// One line of the hover card: the History card has a single unnamed row;
/// the Overview card one per shown account, with its palette slot.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TipRow {
    pub name: String,
    pub slot: i32,
    pub value: Option<f64>,
    pub rate: Option<f64>,
}

/// The hover card (macOS `hoverTooltip`): the time, then the rows.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Tip {
    pub time: String,
    pub rows: Vec<TipRow>,
}

/// What the UI should show; plain data so it is testable without a window.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct View {
    pub line_path: String,
    pub x_ticks: Vec<(f64, String)>,
    pub y_ticks: Vec<(f64, String)>,
    /// Dashed vertical gridlines at the x ticks (macOS `AxisGridLine`).
    pub grid_path: String,
    /// The pointer (px) while it is over the plot.
    pub cross: Option<(f64, f64)>,
    /// Dashed hover rule, plus the ruler's horizontal crosshair while armed.
    pub cross_path: String,
    pub tip: Option<Tip>,
    /// The hover / measure card sits top-left (pointer on the right half).
    pub tip_left: bool,
    pub empty: bool,
    pub loading: bool,
    pub preset: String,
    pub plot: (f64, f64, f64, f64),
    /// "Custom" label shown after a pan / zoom / cycle selection.
    pub custom: bool,
    pub pan_mode: bool,
    pub ruler: bool,
    /// Dashed local-noon rules as one path.
    pub noon_path: String,
    /// "Avg: 1.2%/h" or "Avg: --" and whether it is shown hot (> 0.1); `None` without a rate.
    pub avg_text: String,
    pub avg_hot: Option<bool>,
    /// Range label beside Avg (`core::chart::window_summary`): time "14:02 → now" and usage
    /// "2% → 9%" (empty when hidden); both empty on Overview.
    pub range_time: String,
    pub range_usage: String,
    /// Ruler: x of point A / B (px) and the Δ% card lines.
    pub measure_a_x: Option<f64>,
    pub measure_b_x: Option<f64>,
    pub measure_range: String,
    pub measure_delta: String,
    pub measure_duration: String,
    pub measure_up: bool,
}

/// A press on the plot, and once it is a drag (`from`) the range it started on.
#[derive(Debug, Clone, Copy)]
struct Drag {
    x: f64,
    y: f64,
    from: Option<Range>,
}

#[derive(Debug, Clone)]
pub struct Interaction {
    /// The active preset; stays set while `custom` (the label is drawn instead).
    pub preset: String,
    /// Usage window code: 5h = 0, 7d = 1, Fable = 3.
    pub window: i64,
    pub mode: Mode,
    /// A pan / zoom / cycle selection froze the range (no live-edge following).
    pub custom: bool,
    drag: Option<Drag>,
    /// A refresh came during the drag; [`Self::release`] asks for it.
    missed_refresh: bool,
    /// The ruler tool is armed: clicks measure, drags and presets are off.
    pub ruler: bool,
    /// Ruler points: A, then B once the second click lands.
    pub measure: Option<(Entry, Option<Entry>)>,
    pub selected_cycle: Option<ResetCycle>,
    entries: Vec<Entry>,
    pub range: Range,
    size: (f64, f64),
    hover: Option<(f64, f64)>,
    /// The last pointer x: picks the card corner, and like macOS the measure
    /// card keeps it after the pointer leaves.
    last_hover_x: f64,
    loading: bool,
}

impl Interaction {
    pub fn new(preset: &str, now_ms: f64) -> Self {
        Self {
            preset: preset.to_string(),
            window: 0,
            mode: Mode::Pan,
            custom: false,
            drag: None,
            missed_refresh: false,
            ruler: false,
            measure: None,
            selected_cycle: None,
            entries: Vec::new(),
            range: preset_range(preset, now_ms),
            size: (640.0, 320.0),
            hover: None,
            last_hover_x: 0.0,
            loading: true,
        }
    }

    /// Switch the usage window (5h / 7d / Fable): drops the cycle filter and
    /// the ruler points; the range and its `custom` state are kept.
    pub fn set_window(&mut self, window: i64) {
        self.window = window;
        self.selected_cycle = None;
        self.measure = None;
    }

    /// A preset click: the trailing window of that preset ending at `now_ms`;
    /// clears `custom`; a picked cycle stays picked. Entries stay (the caller
    /// loaded the whole window's history).
    pub fn set_preset(&mut self, preset: &str, now_ms: f64) {
        self.preset = preset.to_string();
        self.range = preset_range(preset, now_ms);
        self.custom = false;
        self.measure = None;
        self.hover = None;
    }

    pub fn set_mode(&mut self, mode: Mode) {
        self.mode = mode;
    }

    /// Arm / disarm the ruler; disarming drops the points.
    pub fn set_ruler(&mut self, on: bool) {
        self.ruler = on;
        if !on {
            self.measure = None;
        }
    }

    /// The button went down on the plot.
    pub fn press(&mut self, x: f64, y: f64) {
        self.drag = Some(Drag { x, y, from: None });
    }

    /// The pointer moved with the button down; pans in Pan mode. Returns whether the press is a
    /// drag by now: a click that barely moves changes nothing.
    pub fn drag_to(&mut self, x: f64, y: f64, now_ms: f64) -> bool {
        let Some(d) = self.drag.as_mut() else { return false };
        if d.from.is_none() && (x - d.x).hypot(y - d.y) < MIN_DRAG_PX {
            return false;
        }
        let from = *d.from.get_or_insert(self.range);
        let dx = x - d.x;
        self.hover = None;
        if self.mode == Mode::Pan {
            self.pan(from, dx, now_ms);
        }
        true
    }

    /// The button went up at `x`, or the release was missed (`None`): a zoom drag zooms onto its
    /// span. Returns whether a refresh was held back meanwhile.
    pub fn release(&mut self, x: Option<f64>) -> bool {
        let drag = self.drag.take().filter(|d| d.from.is_some() && self.mode == Mode::Zoom);
        if let (Some(d), Some(x)) = (drag, x) {
            self.select(d.x, x);
        }
        std::mem::take(&mut self.missed_refresh)
    }

    /// Whether a refresh must wait because a drag is in progress (macOS `handleLiveTick`);
    /// [`Self::release`] then reports it.
    pub fn hold_refresh(&mut self) -> bool {
        self.missed_refresh = self.drag.is_some_and(|d| d.from.is_some());
        self.missed_refresh
    }

    /// Pan `start` by the drag's whole movement in px (drag right = back in time); freezes the
    /// range (`custom`) and never moves its end past "now".
    fn pan(&mut self, start: Range, dx: f64, now_ms: f64) {
        let span = start.to_ms - start.from_ms;
        let to = (start.to_ms - dx * span / self.scale().plot_width).min(now_ms);
        self.range = Range {
            from_ms: to - span,
            to_ms: to,
        };
        self.custom = true;
    }

    /// Zoom onto a drag-selected px span: clamped to the visible range;
    /// selections under 5 minutes are ignored. Freezes the range.
    pub fn zoom_select(&mut self, x0: f64, x1: f64) {
        let sc = self.scale();
        let (a, b) = (x_to_ms(x0.min(x1), &sc), x_to_ms(x0.max(x1), &sc));
        let a = a.max(self.range.from_ms);
        let b = b.min(self.range.to_ms);
        if b - a < MIN_ZOOM_MS {
            return;
        }
        self.range = Range {
            from_ms: a,
            to_ms: b,
        };
        self.custom = true;
        self.hover = None;
    }

    /// Ruler click: first click sets A, second sets B (ignored within a
    /// second of A), a third starts over. Values are interpolated on the
    /// series like macOS; clicks outside the plot are ignored.
    pub fn measure_click(&mut self, x: f64, _y: f64) {
        let sc = self.scale();
        if x < sc.left || x > sc.right {
            return;
        }
        let ms = x_to_ms(x, &sc);
        let Some(value) = interpolate(self.logs(), ms) else {
            return;
        };
        let p = Entry { ms, value };
        self.measure = match self.measure {
            None => Some((p, None)),
            Some((a, None)) => {
                if (p.ms - a.ms).abs() > 1000.0 {
                    Some((a, Some(p)))
                } else {
                    Some((a, None))
                }
            }
            Some((_, Some(_))) => None,
        };
    }

    /// Filter the chart to one reset cycle (range = the cycle's data extent
    /// plus a 2% margin, at least 5 minutes), or `None` for "Show All": back
    /// to the preset's trailing window ending at `now_ms`.
    pub fn select_cycle(&mut self, cycle: Option<ResetCycle>, now_ms: f64) {
        self.measure = None;
        self.hover = None;
        match cycle {
            Some(c) => {
                let (first, last) = (c.first_unix * 1000.0, c.last_unix * 1000.0);
                let span = (last - first).max(MIN_ZOOM_MS);
                let margin = span * 0.02;
                self.range = Range {
                    from_ms: first - margin,
                    to_ms: first + span + margin,
                };
                self.custom = true;
                self.selected_cycle = Some(c);
            }
            None => {
                if self.selected_cycle.take().is_some() {
                    self.range = preset_range(&self.preset, now_ms);
                    self.custom = false;
                }
            }
        }
    }

    /// A refresh finished: while following the live edge (a preset, no
    /// pan / zoom / cycle) slide the window to end at `now_ms`. Returns
    /// whether the range moved. The armed ruler is left alone.
    pub fn live_tick(&mut self, now_ms: f64) -> bool {
        if self.ruler || self.custom || self.selected_cycle.is_some() {
            return false;
        }
        self.range = preset_range(&self.preset, now_ms);
        true
    }

    pub(crate) fn scale(&self) -> Scale {
        plot_scale(self.range, self.size.0, self.size.1)
    }

    /// The points macOS holds for this range, which all the chart shows is computed from: the
    /// picked cycle's, else those of the range with their context (ascending).
    pub(crate) fn logs(&self) -> &[Entry] {
        let Some(c) = self.selected_cycle else { return vis_with_context(&self.entries, self.range) };
        let from = self.entries.partition_point(|e| e.ms < c.first_unix * 1000.0);
        let to = self.entries.partition_point(|e| e.ms <= c.resets_at_unix * 1000.0);
        &self.entries[from..to.max(from)]
    }

    pub fn size(&self) -> (f64, f64) {
        self.size
    }

    pub fn set_size(&mut self, w: f64, h: f64) {
        if w > 0.0 && h > 0.0 {
            self.size = (w, h);
        }
    }

    /// New series; the range and the hover card stay (`live_tick` moves the range).
    pub fn loaded(&mut self, entries: Vec<Entry>) {
        self.entries = entries;
        self.loading = false;
    }

    /// The window changed: show "loading" with no data until `loaded` lands
    /// (the range and its custom state are kept).
    pub(crate) fn clear_for_reload(&mut self) {
        self.entries.clear();
        self.hover = None;
        self.loading = true;
    }

    pub fn hover_at(&mut self, x: f64, y: f64) {
        self.hover = Some((x, y));
        self.last_hover_x = x;
    }

    pub fn hover_off(&mut self) {
        self.hover = None;
    }

    /// Drag-select between two pointer x positions (px), see `zoom_select`.
    pub fn select(&mut self, x0: f64, x1: f64) {
        self.zoom_select(x0, x1);
    }

    /// Double-click: back to the preset's trailing window (frees `custom`), or
    /// to the picked cycle.
    pub fn reset(&mut self, now_ms: f64) {
        // While measuring the range must hold still (macOS disables interaction).
        if self.ruler {
            return;
        }
        if self.selected_cycle.is_some() {
            self.select_cycle(self.selected_cycle, now_ms);
            return;
        }
        self.range = preset_range(&self.preset, now_ms);
        self.custom = false;
        self.hover = None;
    }

    /// What to draw at `now_ms`, with times on the local clock.
    pub fn view(&self, now_ms: f64, offset: Offset) -> View {
        let sc = self.scale();
        let logs = self.logs();
        let max_ticks = ((sc.plot_width / 90.0) as usize).max(2);
        let (xs, ys) = axis_ticks(self.range, &sc, max_ticks, offset);
        let empty = self.entries.is_empty();
        let top = frame_top(&sc);
        let mut cross = None;
        let mut cross_path = String::new();
        let mut tip = None;
        // As macOS: a dashed rule follows the pointer; the card shows the time,
        // the interpolated value and the local burn rate.
        if let Some((hx, hy)) = self.hover {
            let inside = hx >= sc.left && hx <= sc.right && hy >= top && hy <= sc.bottom;
            if inside {
                let ms = x_to_ms(hx, &sc);
                cross = Some((hx, hy));
                cross_path = dashed_vlines(&[hx], top, sc.bottom, 4.0, 4.0);
                // Ruler armed, no B yet: a horizontal crosshair at the pointer.
                if self.ruler && !matches!(self.measure, Some((_, Some(_)))) {
                    cross_path.push(' ');
                    cross_path.push_str(&dashed_hlines(&[hy], sc.left, sc.right, 4.0, 4.0));
                }
                if let Some(value) = interpolate(logs, ms) {
                    tip = Some(Tip {
                        time: local_stamp(ms, offset),
                        rows: vec![TipRow {
                            name: String::new(),
                            slot: 0,
                            value: Some(value),
                            rate: rate_at(logs, ms),
                        }],
                    });
                }
            }
        }
        let grid_x: Vec<f64> = xs.iter().map(|t| t.0).collect();
        let noon_x: Vec<f64> = noon_markers(self.range.from_ms, self.range.to_ms, offset)
            .into_iter()
            .map(|ms| sc.x(ms))
            .collect();
        let (avg_text, avg_hot) =
            match average_rate(logs, self.range.from_ms, self.range.to_ms) {
                Some(r) => (format!("Avg: {r:.1}%/h"), Some(r > 0.1)),
                None => ("Avg: --".to_string(), None),
            };
        let mut v = View {
            line_path: series_path(logs, &sc),
            x_ticks: xs,
            y_ticks: ys
                .into_iter()
                .map(|(v, py)| (py, format!("{v:.0}%")))
                .collect(),
            grid_path: dashed_vlines(&grid_x, top, sc.bottom, 2.0, 3.0),
            cross,
            cross_path,
            tip,
            tip_left: tip_on_left(self.last_hover_x, sc.left, sc.right),
            empty,
            loading: self.loading,
            preset: self.preset.clone(),
            plot: (sc.left, top, sc.plot_width, sc.bottom - top),
            custom: self.custom,
            pan_mode: self.mode == Mode::Pan,
            ruler: self.ruler,
            noon_path: dashed_vlines(&noon_x, top, sc.bottom, 3.0, 4.0),
            avg_text,
            avg_hot,
            ..View::default()
        };
        (v.range_time, v.range_usage) = range_label(
            self.range,
            &window_summary(logs, self.range, now_ms, window_span_ms(self.window)),
            now_ms,
            offset,
        );
        if let Some((a, b)) = self.measure {
            v.measure_a_x = Some(sc.x(a.ms));
            if let Some(b) = b {
                // As macOS: the hover rule and card step aside while the Δ card shows.
                v.cross = None;
                v.cross_path.clear();
                v.tip = None;
                v.measure_b_x = Some(sc.x(b.ms));
                let (s, e) = if a.ms <= b.ms { (a, b) } else { (b, a) };
                let delta = e.value - s.value;
                v.measure_range = format!(
                    "{} \u{2192} {}",
                    local_stamp(s.ms, offset),
                    local_stamp(e.ms, offset)
                );
                v.measure_delta = format!("{delta:+.0}%: {:.0}% \u{2192} {:.0}%", s.value, e.value);
                v.measure_duration = format_duration(e.ms - s.ms);
                v.measure_up = delta >= 0.0;
            }
        }
        v
    }
}

/// Entries inside the range plus [`CONTEXT`] on each side, so the line enters
/// and leaves at the plot's edges, also with no sample inside the range (the
/// view clips the path to the plot frame).
pub(crate) fn vis_with_context(entries: &[Entry], r: Range) -> &[Entry] {
    let first = entries.partition_point(|e| e.ms < r.from_ms);
    let last = entries.partition_point(|e| e.ms <= r.to_ms);
    &entries[first.saturating_sub(CONTEXT)..(last + CONTEXT).min(entries.len())]
}

/// The value scale of a `w` x `h` chart: the frame inside the PAD_* margins,
/// with 0% at its bottom and `Y_DOMAIN_MAX` at its top, so `scale.top` is the
/// 100% line and `frame_top` the frame's real top.
pub(crate) fn plot_scale(range: Range, w: f64, h: f64) -> Scale {
    let fw = (w - PAD_LEFT - PAD_RIGHT).max(1.0);
    let fh = (h - PAD_TOP - PAD_BOTTOM).max(1.0);
    let head = fh * (Y_DOMAIN_MAX - Y_MAX) / Y_DOMAIN_MAX;
    let mut sc = make_scale(range, fw, fh - head, 0.0);
    sc.left += PAD_LEFT;
    sc.right += PAD_LEFT;
    sc.top += PAD_TOP + head;
    sc.bottom += PAD_TOP + head;
    sc
}

/// The plot frame's top (px): above the 100% line by the y-domain headroom.
pub(crate) fn frame_top(sc: &Scale) -> f64 {
    sc.top - sc.plot_height * (Y_DOMAIN_MAX - Y_MAX) / Y_MAX
}

pub(crate) fn preset_range(preset: &str, now_ms: f64) -> Range {
    Range {
        from_ms: now_ms - preset_span_ms(preset),
        to_ms: now_ms,
    }
}

pub(crate) fn now_ms() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64() * 1000.0)
        .unwrap_or(0.0)
}

/// This machine's UTC offset (ms) at an instant (ms).
pub(crate) fn local_offset(ms: f64) -> f64 {
    local_offset_at(ms / 1000.0) * 1000.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chart_model::utc;
    use claude_dashboard_core::store::ResetCycle;

    const H: f64 = 3_600_000.0;
    const NOW: f64 = 1_000.0 * 86_400_000.0;

    fn loaded() -> Interaction {
        let mut i = Interaction::new("5h", NOW);
        i.set_size(536.0, 336.0); // frame 494 x 312 inside the PAD_* margins
        i.loaded(
            vec![
                Entry {
                    ms: NOW - 4.0 * H,
                    value: 10.0,
                },
                Entry {
                    ms: NOW - 2.0 * H,
                    value: 40.0,
                },
                Entry {
                    ms: NOW - 1.0 * H,
                    value: 60.0,
                },
            ],
        );
        i
    }

    /// A whole pan drag, `dx` px to the right.
    fn pan(i: &mut Interaction, dx: f64) {
        i.press(100.0, 100.0);
        i.drag_to(100.0 + dx, 100.0, NOW);
        i.release(Some(100.0 + dx));
    }

    #[test]
    fn empty_series_has_no_crosshair() {
        let mut i = Interaction::new("5h", NOW);
        i.loaded(Vec::new());
        i.hover_at(200.0, 100.0);
        let v = i.view(NOW, utc);
        assert!(v.empty && v.tip.is_none() && v.line_path.is_empty());
    }

    #[test]
    fn hover_tooltip_is_time_interpolated_value_and_rate() {
        let mut i = loaded();
        let sc = i.scale();
        let hx = sc.x(NOW - 2.1 * H);
        i.hover_at(hx, sc.top + 10.0);
        let v = i.view(NOW, utc);
        let (cx, _) = v.cross.expect("crosshair");
        // The dashed rule follows the pointer.
        assert!((cx - hx).abs() < 1e-6);
        assert!(
            v.cross_path.starts_with(&format!("M {hx:.2} ")),
            "{}",
            v.cross_path
        );
        // 10 -> 40 over 2h = +15%/h.
        let tip = v.tip.expect("card");
        assert_eq!(tip.time, "26 Sep 21:54");
        assert_eq!(tip.rows.len(), 1);
        assert!((tip.rows[0].value.unwrap() - 38.5).abs() < 1e-6);
        assert_eq!(tip.rows[0].rate, Some(15.0));
        // Pointer on the right half (2.9h into 5h): the card is pinned top-left,
        // and top-right for a pointer on the left half.
        assert!(v.tip_left);
        i.hover_at(sc.left + 5.0, sc.top + 10.0);
        assert!(!i.view(NOW, utc).tip_left);
    }

    #[test]
    fn y_domain_has_headroom_above_100() {
        let i = loaded();
        let sc = i.scale();
        let v = i.view(NOW, utc);
        let (_, top, _, height) = v.plot;
        assert_eq!(top, PAD_TOP);
        assert!((top + height - (336.0 - PAD_BOTTOM)).abs() < 1e-9);
        // 100% sits 5/105 of the frame below its top; 0% on the bottom.
        assert!((sc.y(100.0) - (top + height * 5.0 / 105.0)).abs() < 1e-9);
        assert!((sc.y(0.0) - (top + height)).abs() < 1e-9);
        assert!((frame_top(&sc) - top).abs() < 1e-9);
        // The hover reaches into the headroom.
        let mut i = i;
        i.hover_at(sc.x(NOW - 2.0 * H), top + 1.0);
        assert!(i.view(NOW, utc).cross.is_some());
    }

    #[test]
    fn ruler_adds_horizontal_crosshair_until_b() {
        let mut i = loaded();
        let sc = i.scale();
        let (hx, hy) = (sc.x(NOW - 2.0 * H), sc.y(50.0));
        i.hover_at(hx, hy);
        // Horizontal dashes all start at y = hy (a vertical one may, once).
        let rows = |p: &str| p.matches(&format!(" {hy:.2} L ")).count();
        assert!(rows(&i.view(NOW, utc).cross_path) <= 1);
        i.set_ruler(true);
        assert!(rows(&i.view(NOW, utc).cross_path) > 1);
        i.measure_click(sc.x(NOW - 4.0 * H), hy);
        assert!(rows(&i.view(NOW, utc).cross_path) > 1, "still armed with only A");
        i.measure_click(sc.x(NOW - 1.0 * H), hy);
        let v = i.view(NOW, utc);
        assert!(v.cross_path.is_empty() && v.tip.is_none() && v.measure_b_x.is_some());
    }

    #[test]
    fn reset_is_ignored_while_measuring() {
        let mut i = loaded();
        pan(&mut i, 40.0);
        let panned = i.range;
        i.set_ruler(true);
        i.reset(NOW);
        assert_eq!(i.range, panned);
        i.set_ruler(false);
        i.reset(NOW);
        assert_ne!(i.range, panned);
    }

    #[test]
    fn hover_off_plot_hides_crosshair() {
        let mut i = loaded();
        i.hover_at(1.0, 1.0); // inside padding, outside plot
        assert!(i.view(NOW, utc).cross.is_none());
        let sc = i.scale();
        i.hover_at(sc.right + 1.0, sc.top + 5.0);
        assert!(i.view(NOW, utc).cross.is_none());
        i.hover_at(sc.x(NOW - 2.0 * H), sc.top + 5.0);
        assert!(i.view(NOW, utc).cross.is_some());
        i.hover_off();
        assert!(i.view(NOW, utc).cross.is_none());
    }

    #[test]
    fn drag_selects_subrange_then_reset_restores() {
        let mut i = loaded();
        let base = i.range;
        let sc = i.scale();
        i.select(sc.x(NOW - 3.0 * H), sc.x(NOW - 1.5 * H));
        assert!(i.range.from_ms > base.from_ms && i.range.to_ms < base.to_ms);
        assert!(i.range.from_ms < i.range.to_ms);
        assert!((i.range.to_ms - i.range.from_ms - 1.5 * H).abs() < 1000.0);
        i.reset(NOW);
        assert_eq!(i.range, base);
    }

    #[test]
    fn drag_is_clamped_and_order_independent() {
        let mut i = loaded();
        let base = i.range;
        let sc = i.scale();
        i.select(sc.right + 500.0, sc.left - 500.0);
        assert_eq!(i.range, base);
        // Zero-width selection is ignored.
        i.select(100.0, 100.0);
        assert_eq!(i.range, base);
    }

    #[test]
    fn zoom_hides_out_of_range_hover_targets() {
        let mut i = loaded();
        let sc = i.scale();
        i.select(sc.x(NOW - 2.5 * H), sc.x(NOW - 0.5 * H));
        let sc2 = i.scale();
        i.hover_at(sc2.left + 1.0, sc2.top + 1.0);
        let (cx, _) = i.view(NOW, utc).cross.expect("crosshair");
        assert!(cx >= sc2.left && cx <= sc2.right);
    }

    // ---- Task 10: container state (presets, custom, pan/zoom, ruler, cycles) ----

    fn cycle(first_h: f64, last_h: f64) -> ResetCycle {
        ResetCycle {
            resets_at_unix: (NOW + last_h * H + 600_000.0) / 1000.0,
            first_unix: (NOW + first_h * H) / 1000.0,
            last_unix: (NOW + last_h * H) / 1000.0,
            peak: 60.0,
            points: 3,
        }
    }

    #[test]
    fn default_preset_is_24h_on_5h_window() {
        let i = Interaction::new(DEFAULT_PRESET, NOW);
        assert_eq!(i.preset, "24h");
        assert_eq!(i.window, 0);
        assert!(!i.custom && i.mode == Mode::Pan && !i.ruler);
        assert_eq!(i.range.to_ms - i.range.from_ms, 24.0 * H);
        assert_eq!(i.range.to_ms, NOW);
    }

    #[test]
    fn zoom_never_below_five_minutes() {
        let mut i = loaded();
        let sc = i.scale();
        // A selection narrower than 5 minutes is ignored.
        let before = i.range;
        i.select(sc.x(NOW - 2.0 * H), sc.x(NOW - 2.0 * H + 60_000.0));
        assert_eq!(i.range, before);
        // Zoom in repeatedly: the span never drops under 5 minutes.
        for _ in 0..12 {
            let sc = i.scale();
            let mid = (sc.left + sc.right) / 2.0;
            i.zoom_select(mid - 20.0, mid + 20.0);
            assert!(i.range.to_ms - i.range.from_ms >= 5.0 * 60_000.0 - 1e-6);
        }
        assert!(i.custom);
    }

    #[test]
    fn pan_sets_custom_and_stops_following_live_edge() {
        let mut i = loaded();
        let span = i.range.to_ms - i.range.from_ms;
        pan(&mut i, 50.0);
        assert!(i.custom);
        // Drag right = back in time, by 50 px of the plot's ms-per-px.
        let expect = 50.0 * span / i.scale().plot_width;
        assert!(
            (i.range.from_ms - (NOW - span - expect)).abs() < 1.0,
            "{:?}",
            i.range
        );
        let frozen = i.range;
        assert!(!i.live_tick(NOW + H));
        assert_eq!(i.range, frozen);
    }

    #[test]
    fn pan_cannot_pass_now() {
        let mut i = loaded();
        pan(&mut i, -500.0);
        assert_eq!(i.range.to_ms, NOW);
        assert_eq!(i.range.to_ms - i.range.from_ms, 5.0 * H);
        // "Now" is the time of the drag, not of the last load.
        i.press(400.0, 100.0);
        i.drag_to(0.0, 100.0, NOW + H);
        assert_eq!(i.range.to_ms, NOW + H);
    }

    #[test]
    fn a_click_that_barely_moves_keeps_following() {
        let mut i = loaded();
        i.press(100.0, 100.0);
        assert!(!i.drag_to(101.0, 101.0, NOW));
        assert!(!i.hold_refresh() && !i.release(Some(101.0)));
        assert!(!i.custom && i.live_tick(NOW + H));
        // Two pixels in any direction start the drag, and moving back does not end it.
        i.press(100.0, 100.0);
        assert!(i.drag_to(100.0, 102.0, NOW + H) && i.drag_to(100.0, 100.0, NOW + H));
        assert!(i.custom);
    }

    #[test]
    fn a_pan_follows_the_whole_drag_from_its_start() {
        let mut i = loaded();
        let start = i.range;
        // Left at the live edge goes nowhere; back at the press point it is where it began.
        i.press(300.0, 100.0);
        i.drag_to(200.0, 100.0, NOW);
        assert_eq!(i.range, start);
        i.drag_to(300.0, 100.0, NOW);
        assert_eq!(i.range, start);
    }

    #[test]
    fn a_refresh_waits_for_the_drag_and_is_asked_for_at_its_end() {
        let mut i = loaded();
        i.set_mode(Mode::Zoom);
        i.press(100.0, 100.0);
        i.drag_to(200.0, 100.0, NOW);
        assert!(i.hold_refresh());
        assert!(i.release(Some(200.0)), "held back: run it now");
        assert!(i.custom, "the drag zoomed");
        assert!(!i.hold_refresh() && !i.release(None));
        // A release that never came zooms nothing.
        let zoomed = i.range;
        i.press(100.0, 100.0);
        i.drag_to(200.0, 100.0, NOW);
        i.release(None);
        assert_eq!(i.range, zoomed);
    }

    #[test]
    fn a_reload_keeps_the_range_and_the_hover_card() {
        let mut i = loaded();
        let sc = i.scale();
        i.hover_at(sc.x(NOW - 2.0 * H), sc.top + 10.0);
        let range = i.range;
        i.loaded(vec![Entry { ms: NOW - 3.0 * H, value: 30.0 }, Entry { ms: NOW - H, value: 30.0 }]);
        assert_eq!(i.range, range);
        assert_eq!(i.view(NOW, utc).tip.expect("card").rows[0].value, Some(30.0));
    }

    #[test]
    fn the_label_reads_now_only_within_a_minute_of_it() {
        let i = loaded();
        assert!(i.view(NOW + 50_000.0, utc).range_time.ends_with("now"));
        assert!(i.view(NOW + 70_000.0, utc).range_time.ends_with("00:00"));
    }

    #[test]
    fn a_range_between_two_samples_is_crossed_by_the_line() {
        let mut i = loaded();
        let sc = i.scale();
        i.zoom_select(sc.x(NOW - 3.5 * H), sc.x(NOW - 2.5 * H));
        let sc = i.scale();
        let v = i.view(NOW, utc);
        assert!(v.line_path.starts_with(&format!("M {:.2} ", sc.x(NOW - 4.0 * H))), "{}", v.line_path);
        assert_eq!(v.line_path.matches(" C ").count(), 2, "to the two samples after the range");
    }

    #[test]
    fn live_tick_follows_now_while_not_custom() {
        let mut i = loaded();
        assert!(i.live_tick(NOW + H));
        assert_eq!(i.range.to_ms, NOW + H);
        assert_eq!(i.range.to_ms - i.range.from_ms, 5.0 * H);
    }

    #[test]
    fn preset_click_clears_custom() {
        let mut i = loaded();
        pan(&mut i, 30.0);
        assert!(i.custom);
        i.set_preset("24h", NOW + H);
        assert!(!i.custom);
        assert_eq!(i.preset, "24h");
        assert_eq!(i.range.to_ms, NOW + H);
        assert_eq!(i.range.to_ms - i.range.from_ms, 24.0 * H);
    }

    #[test]
    fn measure_two_clicks_gives_delta() {
        let mut i = loaded();
        let sc = i.scale();
        i.measure_click(sc.x(NOW - 4.0 * H), sc.top + 5.0);
        let (a, b) = i.measure.expect("point A");
        assert!(b.is_none() && (a.value - 10.0).abs() < 1e-6);
        i.measure_click(sc.x(NOW - 2.0 * H), sc.top + 5.0);
        let (a, b) = i.measure.expect("both");
        let b = b.expect("point B");
        assert!((b.value - a.value - 30.0).abs() < 1e-6);
        let v = i.view(NOW, utc);
        assert!(v.measure_delta.starts_with("+30%"), "{}", v.measure_delta);
        assert_eq!(v.measure_duration, "2h 0m");
    }

    #[test]
    fn measure_third_click_restarts() {
        let mut i = loaded();
        let sc = i.scale();
        i.measure_click(sc.x(NOW - 4.0 * H), 0.0);
        i.measure_click(sc.x(NOW - 2.0 * H), 0.0);
        i.measure_click(sc.x(NOW - 1.0 * H), 0.0);
        assert!(i.measure.is_none());
        i.measure_click(sc.x(NOW - 3.0 * H), 0.0);
        assert!(matches!(i.measure, Some((_, None))));
    }

    #[test]
    fn selecting_cycle_sets_range_to_cycle() {
        let mut i = loaded();
        let c = cycle(-4.0, -1.0);
        i.select_cycle(Some(c), NOW);
        assert_eq!(i.selected_cycle, Some(c));
        assert!(i.custom);
        assert!(i.range.from_ms <= c.first_unix * 1000.0 && i.range.to_ms >= c.last_unix * 1000.0);
        assert!(i.range.to_ms - i.range.from_ms < 4.0 * H);
        // Frozen: the live edge does not move it.
        let frozen = i.range;
        i.live_tick(NOW + H);
        assert_eq!(i.range, frozen);
        // Show All restores the preset window.
        i.select_cycle(None, NOW);
        assert!(i.selected_cycle.is_none() && !i.custom);
        assert_eq!(i.range.to_ms - i.range.from_ms, 5.0 * H);
    }

    #[test]
    fn a_picked_cycle_stays_and_shows_only_its_points() {
        let mut i = loaded();
        // The samples at -4 h and -2 h; the one at -1 h belongs to the next cycle.
        let c = ResetCycle { resets_at_unix: (NOW - 1.5 * H) / 1000.0, ..cycle(-4.0, -2.0) };
        i.select_cycle(Some(c), NOW);
        let picked = i.range;
        pan(&mut i, 30.0);
        i.select(100.0, 300.0);
        i.reset(NOW);
        assert_eq!((i.range, i.selected_cycle), (picked, Some(c)), "a double-click shows the cycle again");
        i.set_preset("5h", NOW);
        assert_eq!(i.selected_cycle, Some(c));
        assert!(!i.custom && !i.live_tick(NOW + H));
        assert_eq!(i.logs().iter().map(|e| e.value).collect::<Vec<_>>(), [10.0, 40.0]);
        assert_eq!(i.view(NOW, utc).line_path.matches(" C ").count(), 1);
    }

    #[test]
    fn set_window_clears_cycle() {
        let mut i = loaded();
        i.select_cycle(Some(cycle(-4.0, -1.0)), NOW);
        let sc = i.scale();
        i.measure_click(sc.x(NOW - 2.0 * H), 0.0);
        i.set_window(1);
        assert_eq!(i.window, 1);
        assert!(i.selected_cycle.is_none() && i.measure.is_none());
    }

    #[test]
    fn ruler_off_clears_measure_and_view_has_noon_and_avg() {
        let mut i = loaded();
        i.set_preset("24h", NOW);
        let v = i.view(NOW, utc);
        assert!(v.avg_text.starts_with("Avg: "), "{}", v.avg_text);
        assert!(!v.noon_path.is_empty());
        let sc = i.scale();
        i.set_ruler(true);
        i.measure_click(sc.x(NOW - 2.0 * H), 0.0);
        i.set_ruler(false);
        assert!(i.measure.is_none());
    }
}
