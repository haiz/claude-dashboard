//! Draws `chart::View` and turns the pointer into `chart::Interaction` calls (macOS
//! `InteractiveChartContainer`, `AccountDetailView.usageChart`, `OverviewChartView`).

use gpui::{
    canvas, div, point, prelude::*, px, size, AnyElement, App, Bounds, ContentMask, CursorStyle, Div, FontWeight, Hsla,
    LineCap, LineJoin, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PathBuilder, PathStyle, Pixels,
    Point, SharedString, StrokeOptions, Window,
};

use super::kit::{icon, shadow, tip, vline, Btn};
use super::theme::th;
use crate::app::{dash, with, Dash};
use crate::chart::{local_offset, now_ms, Interaction, Mode, Tip, View};
use crate::{history, overview};

/// Which chart the pointer works on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Host {
    History,
    Overview,
}

impl Host {
    fn edit(self, cx: &mut App, f: impl FnOnce(&mut Interaction)) {
        match self {
            Host::History => history::update(cx, |h| f(&mut h.inner)),
            Host::Overview => overview::update(cx, |o| f(&mut o.inner)),
        }
    }

    fn read(self, d: &Dash) -> Option<&Interaction> {
        match self {
            Host::History => d.history.as_ref().map(|h| &h.inner),
            Host::Overview => d.overview.as_ref().map(|o| &o.inner),
        }
    }

    /// Ends the pointer drag at `x` (`None`: its release was missed) and runs the refresh that
    /// came meanwhile.
    fn end_drag(self, x: Option<f32>, cx: &mut App) {
        with(cx, |d, _| d.ui.drag = None);
        let mut missed = false;
        self.edit(cx, |i| missed = i.release(x.map(f64::from)));
        match self {
            _ if !missed => {}
            Host::History => history::on_refresh(cx),
            Host::Overview => overview::on_refresh(cx),
        }
    }
}

/// Adds SVG path data (absolute M, L, C, Z only, as `chart_model` writes) to `p`.
/// Returns whether anything was added.
fn add_path(p: &mut PathBuilder, d: &str, at: Point<Pixels>) -> bool {
    let mut nums: Vec<f32> = Vec::new();
    let mut cmd = ' ';
    let mut any = false;
    let to = |n: &[f32]| point(at.x + px(n[0]), at.y + px(n[1]));
    let mut take = |p: &mut PathBuilder, cmd: char, nums: &mut Vec<f32>| {
        match cmd {
            'M' | 'L' => {
                for (i, n) in nums.as_chunks::<2>().0.iter().enumerate() {
                    if cmd == 'M' && i == 0 { p.move_to(to(n)) } else { p.line_to(to(n)) }
                    any = true;
                }
            }
            'C' => {
                for n in nums.as_chunks::<6>().0 {
                    p.cubic_bezier_to(to(&n[4..]), to(n), to(&n[2..]));
                }
            }
            'Z' => p.close(),
            _ => {}
        }
        nums.clear();
    };
    let mut word = String::new();
    for c in d.chars().chain(" ".chars()) {
        if c.is_ascii_alphabetic() || c == ' ' || c == ',' {
            if let Ok(n) = word.parse() {
                nums.push(n);
            }
            word.clear();
            if c.is_ascii_alphabetic() {
                take(p, cmd, &mut nums);
                cmd = c;
            }
        } else {
            word.push(c);
        }
    }
    take(p, cmd, &mut nums);
    any
}

fn stroke(w: &mut Window, d: &str, at: Point<Pixels>, width: f32, color: Hsla) {
    let mut p = PathBuilder::stroke(px(width)).with_style(PathStyle::Stroke(StrokeOptions {
        line_width: width,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Default::default()
    }));
    if add_path(&mut p, d, at) {
        if let Ok(path) = p.build() {
            w.paint_path(path, color);
        }
    }
}

fn fill(w: &mut Window, d: &str, at: Point<Pixels>, color: Hsla) {
    let mut p = PathBuilder::fill();
    if add_path(&mut p, d, at) {
        if let Ok(path) = p.build() {
            w.paint_path(path, color);
        }
    }
}

/// A plain polyline scaled from a 1000 x 1000 box into its bounds (the X history chart).
pub fn unit_line(d: String, color: Hsla) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |b, _, w, _| {
            let (kx, ky) = (f32::from(b.size.width) / 1000., f32::from(b.size.height) / 1000.);
            let mut out = String::new();
            for (i, n) in d.split_whitespace().filter(|s| s.parse::<f32>().is_ok()).enumerate() {
                let v: f32 = n.parse().unwrap_or(0.);
                match i {
                    0 => out.push_str("M "),
                    i if i % 2 == 0 => out.push_str("L "),
                    _ => {}
                }
                out.push_str(&format!("{} ", v * if i % 2 == 0 { kx } else { ky }));
            }
            stroke(w, &out, b.origin, 2., color);
        },
    )
    .size_full()
}

/// macOS `OverviewChartView` line colours; `overview::TOTAL_SLOT` is the primary colour.
pub fn slot_color(slot: i32) -> Hsla {
    let t = th();
    match slot {
        0 => t.orange,
        1 => t.cyan,
        2 => t.green,
        3 => t.purple,
        4 => t.pink,
        5 => t.blue,
        6 => t.yellow,
        7 => t.mint,
        8 => t.indigo,
        9 => t.red,
        _ => t.text,
    }
}

/// What one chart draws besides its `View`.
#[derive(Default)]
pub struct Layers {
    /// (path, colour, width)
    pub lines: Vec<(String, Hsla, f32)>,
    pub bands: String,
    /// The red dashed 100% rule.
    pub limit: String,
    pub resets: String,
    pub reset_xs: Vec<f64>,
    pub limit_points: Vec<(f64, f64)>,
    /// Drawn above the y labels ("%/h (Max)").
    pub unit: Option<&'static str>,
    /// Hover values are speeds, not percentages.
    pub speed: bool,
}

/// The plot, its axes and its pointer handling, `height` px tall.
pub fn plot(d: &Dash, host: Host, v: View, l: Layers, height: f32) -> AnyElement {
    let t = th();
    let cell = d.ui.chart_at.clone();
    let known = host.read(d).map(|i| i.size()).unwrap_or_default();
    let (left, top, pw, ph) = v.plot;
    let frame = Bounds {
        origin: point(px(left as f32), px(top as f32)),
        size: size(px(pw as f32), px(ph as f32)),
    };
    let zoom = d.ui.drag.filter(|_| !v.pan_mode && !v.ruler);
    let (ax, bx) = (v.measure_a_x, v.measure_b_x);

    let mut root = div().id("plot").relative().w_full().h(px(height)).flex_none().cursor(if v.ruler || !v.pan_mode {
        CursorStyle::Crosshair
    } else if d.ui.drag.is_some() {
        CursorStyle::ClosedHand
    } else {
        CursorStyle::OpenHand
    });

    let (x_ticks, y_ticks) = (v.x_ticks.clone(), v.y_ticks.clone());
    let layers = (v.grid_path.clone(), v.noon_path.clone(), v.cross_path.clone());
    let (bands, limit, resets, lines, dots) = (l.bands, l.limit, l.resets, l.lines, l.limit_points.clone());
    let y_px: Vec<f32> = y_ticks.iter().map(|t| t.0 as f32).collect();
    root = root.child(
        canvas(
            move |b, _, cx| {
                cell.set(b);
                let now = (f32::from(b.size.width) as f64, f32::from(b.size.height) as f64);
                if (now.0 - known.0).abs() > 0.5 || (now.1 - known.1).abs() > 0.5 {
                    cx.defer(move |cx| host.edit(cx, |i| i.set_size(now.0, now.1)));
                }
            },
            move |b, _, w, _| {
                let t = th();
                let o = b.origin;
                let plot = Bounds { origin: point(o.x + frame.origin.x, o.y + frame.origin.y), size: frame.size };
                let grid = t.primary.opacity(0.12);
                for y in y_px {
                    w.paint_quad(gpui::fill(
                        Bounds { origin: point(plot.origin.x, o.y + px(y - 0.5)), size: size(plot.size.width, px(1.)) },
                        grid,
                    ));
                }
                w.with_content_mask(Some(ContentMask { bounds: plot }), |w| {
                    fill(w, &bands, o, t.primary.opacity(0.04));
                    stroke(w, &layers.0, o, 1., t.primary.opacity(0.15));
                    stroke(w, &layers.1, o, 1., t.primary.opacity(0.08));
                    stroke(w, &limit, o, 1., t.red.opacity(0.4));
                    stroke(w, &resets, o, 1., t.cyan.opacity(0.4));
                    if let Some(a) = ax {
                        let edge = |x: f64| Bounds {
                            origin: point(o.x + px(x as f32), plot.origin.y),
                            size: size(px(1.), plot.size.height),
                        };
                        if let Some(b2) = bx {
                            let (x0, x1) = (a.min(b2) as f32, a.max(b2) as f32);
                            w.paint_quad(gpui::fill(
                                Bounds { origin: point(o.x + px(x0), plot.origin.y), size: size(px(x1 - x0), plot.size.height) },
                                t.accent.opacity(0.12),
                            ));
                            w.paint_quad(gpui::fill(edge(b2), t.accent.opacity(0.8)));
                        }
                        w.paint_quad(gpui::fill(edge(a), t.accent.opacity(0.8)));
                    }
                    for (path, color, width) in &lines {
                        stroke(w, path, o, *width, *color);
                    }
                    if let Some((x0, x1)) = zoom {
                        w.paint_quad(gpui::fill(
                            Bounds {
                                origin: point(o.x + px(x0.min(x1)), plot.origin.y),
                                size: size(px((x1 - x0).abs()), plot.size.height),
                            },
                            t.accent.opacity(0.15),
                        ));
                    }
                    stroke(w, &layers.2, o, 1., t.primary.opacity(0.35));
                });
                for (x, y) in dots {
                    let r = 4.;
                    w.paint_quad(
                        gpui::fill(
                            Bounds { origin: point(o.x + px(x as f32 - r), o.y + px(y as f32 - r)), size: size(px(2. * r), px(2. * r)) },
                            t.red,
                        )
                        .corner_radii(px(r)),
                    );
                }
            },
        )
        .absolute()
        .size_full(),
    );

    let label = |text: String| div().absolute().text_size(px(10.)).line_height(px(13.)).text_color(t.secondary).whitespace_nowrap().child(text);
    for (x, text) in x_ticks {
        root = root.child(label(text).left(px(x as f32 + 4.)).top(px((top + ph) as f32 + 4.)));
    }
    for (y, text) in y_ticks {
        root = root.child(label(text).left(px((left + pw) as f32 + 4.)).top(px(y as f32 - 6.5)));
    }
    if let Some(u) = l.unit {
        root = root.child(label(u.to_string()).right(px(0.)).top(px(-14.)));
    }
    for (x, y) in l.limit_points {
        root = root.child(div().absolute().left(px(x as f32 - 5.)).top(px(y as f32 - 17.)).child(icon("warn-outline", 10., t.text)));
    }
    for x in l.reset_xs {
        root = root.child(div().absolute().left(px(x as f32 - 4.)).top(px(-9.)).child(icon("history", 8., t.cyan.opacity(0.7))));
    }
    let card = |c: Div| {
        let c = c.absolute().top(px(top as f32 + 6.));
        if v.tip_left { c.left(px(left as f32 + 6.)) } else { c.right(px(super::chart::PAD_RIGHT_PX + 6.)) }
    };
    if v.measure_b_x.is_some() {
        root = root.child(card(measure_card(&v)));
    } else if let Some(x) = &v.tip {
        root = root.child(card(tip_card(x, l.speed)));
    }

    // ---- pointer ----
    let at = d.ui.chart_at.clone();
    let local = move |p: Point<Pixels>| {
        let b = at.get();
        (f32::from(p.x - b.origin.x), f32::from(p.y - b.origin.y))
    };
    let (l1, l2, l3) = (local.clone(), local.clone(), local);
    root.on_mouse_down(MouseButton::Left, move |e: &MouseDownEvent, _, cx| {
        let (x, y) = l1(e.position);
        if e.click_count == 2 {
            host.edit(cx, |i| i.reset(now_ms()));
            return;
        }
        let ruler = host.read(dash().read(cx)).is_some_and(|i| i.ruler);
        if ruler {
            host.edit(cx, |i| i.measure_click(x as f64, y as f64));
        } else {
            with(cx, |d, _| d.ui.drag = Some((x, x)));
            host.edit(cx, |i| i.press(x as f64, y as f64));
        }
    })
    .on_mouse_move(move |e: &MouseMoveEvent, _, cx| {
        let (x, y) = l2(e.position);
        let drag = dash().read(cx).ui.drag;
        match drag.filter(|_| e.pressed_button == Some(MouseButton::Left)) {
            Some((x0, _)) => {
                let mut dragging = false;
                host.edit(cx, |i| dragging = i.drag_to(x as f64, y as f64, now_ms()));
                if dragging {
                    with(cx, |d, _| d.ui.drag = Some((x0, x)));
                }
            }
            None => {
                if drag.is_some() {
                    host.end_drag(None, cx);
                }
                host.edit(cx, |i| i.hover_at(x as f64, y as f64));
            }
        }
    })
    .capture_any_mouse_up(move |e: &MouseUpEvent, _, cx| {
        if dash().read(cx).ui.drag.is_some() {
            host.end_drag(Some(l3(e.position).0), cx);
        }
    })
    .on_hover(move |over, _, cx| {
        if !over {
            host.edit(cx, |i| i.hover_off());
        }
    })
    .into_any_element()
}

/// `chart::PAD_RIGHT` as px.
const PAD_RIGHT_PX: f32 = crate::chart::PAD_RIGHT as f32;

fn floating() -> Div {
    let t = th();
    div()
        .p(px(8.))
        .flex()
        .flex_col()
        .gap(px(2.))
        .rounded(px(6.))
        .bg(t.menu)
        .border_1()
        .border_color(t.border)
        .shadow(shadow(0.25, 6., 2.))
        .text_size(px(10.))
        .line_height(px(14.))
        .whitespace_nowrap()
}

/// The rate beside a hover card's value, as macOS prints it.
fn rate_text(rate: Option<f64>) -> String {
    rate.map_or("--".into(), |r| format!("{r:+.1}%/h"))
}

fn tip_card(x: &Tip, speed: bool) -> Div {
    let t = th();
    let mut c = floating().child(div().text_color(t.secondary).child(x.time.clone()));
    for r in &x.rows {
        let mut row = div().flex().items_center().gap(px(5.));
        if !r.name.is_empty() {
            row = row
                .child(div().size(px(6.)).rounded_full().bg(slot_color(r.slot)))
                .child(div().max_w(px(180.)).truncate().child(r.name.clone()));
        }
        if let Some(v) = r.value {
            let value = if speed { format!("{v:.1}") } else { format!("{v:.0}%") };
            row = row.child(div().font_weight(FontWeight::SEMIBOLD).child(value));
        }
        // Speed has no rate: only its missing values print "--".
        if !speed || r.value.is_none() {
            let color = match r.rate {
                Some(rate) if rate > 0.0 => t.orange,
                Some(_) => t.green,
                None => t.tertiary,
            };
            row = row.child(div().text_color(color).child(rate_text(r.rate)));
        }
        c = c.child(row);
    }
    c
}

fn measure_card(v: &View) -> Div {
    let t = th();
    floating()
        .child(div().text_color(t.secondary).child(v.measure_range.clone()))
        .child(
            div()
                .text_size(px(12.))
                .font_weight(FontWeight::BOLD)
                .text_color(if v.measure_up { t.orange } else { t.green })
                .child(v.measure_delta.clone()),
        )
        .child(div().text_color(t.secondary).child(v.measure_duration.clone()))
}

fn pill(text: AnyElement, color: Hsla) -> Div {
    div()
        .flex_none()
        .flex()
        .gap(px(6.))
        .px(px(6.))
        .py(px(3.))
        .rounded(px(5.))
        .bg(color.opacity(0.08))
        .text_color(color)
        .text_size(px(10.))
        .line_height(px(13.))
        .font_weight(FontWeight::MEDIUM)
        .child(text)
}

/// A segmented picker (macOS `.segmented`).
pub fn segmented(
    id: &'static str,
    items: &[SharedString],
    on: usize,
    width: Option<f32>,
    prominent: bool,
    f: impl Fn(usize, &mut Window, &mut App) + Clone + 'static,
) -> Div {
    segmented_with_tips(id, items, &[], on, width, prominent, f)
}

/// The 5h / 7d / F picker (macOS `UsageWindowPicker`); `window` is the shown one's code.
pub fn window_picker(window: i64, f: impl Fn(usize, &mut Window, &mut App) + Clone + 'static) -> AnyElement {
    let on = WINDOWS.iter().position(|w| w.1 == window).unwrap_or(0);
    let tips = ["5-hour", "7-day", "Fable"].map(|w| format!("Show the {w} usage window").into());
    segmented_with_tips("win", &WINDOWS.map(|w| w.0.into()), &tips, on, Some(180.), false, f).into_any_element()
}

fn segmented_with_tips(
    id: &'static str,
    items: &[SharedString],
    tips: &[SharedString],
    on: usize,
    width: Option<f32>,
    prominent: bool,
    f: impl Fn(usize, &mut Window, &mut App) + Clone + 'static,
) -> Div {
    let t = th();
    let n = items.len();
    div()
        .flex()
        .flex_none()
        .when_some(width, |d, w| d.w(px(w)))
        .h(px(26.))
        .p(px(1.))
        .rounded(px(6.))
        .bg(t.primary.opacity(0.07))
        .occlude()
        .children(items.iter().enumerate().map(|(i, s)| {
            let f = f.clone();
            div()
                .id((id, i))
                .relative()
                .h_full()
                .flex()
                .items_center()
                .justify_center()
                .map(|d| if width.is_some() { d.w(gpui::relative(1. / n as f32)) } else { d.px(px(12.)) })
                .rounded(px(5.))
                .when(i == on, |d| {
                    if prominent { d.bg(t.accent).text_color(gpui::white()) } else { d.bg(t.accent.opacity(0.3)) }
                })
                .when(i != on, |d| d.hover(|s| s.bg(th().primary.opacity(0.08))))
                // Between two unselected segments, as AppKit draws it.
                .when(prominent && i > 0 && i != on && i - 1 != on, |d| {
                    d.child(div().absolute().left_0().top(px(5.)).w(px(1.)).h(px(14.)).bg(t.primary.opacity(0.2)))
                })
                .child(s.clone())
                .when_some(tips.get(i).cloned(), |d, s| d.tooltip(tip(s)))
                .on_click(move |_, w, cx| f(i, w, cx))
        }))
}

const PRESETS: [&str; 5] = ["5h", "24h", "3d", "7d", "30d"];
const WINDOWS: [(&str, i64); 3] = [("5h", 0), ("7d", 1), ("F", 3)];

/// Mode button, presets, "Custom", range label and Avg, then `extra`.
pub fn toolbar(host: Host, v: &View, extra: Vec<AnyElement>) -> Div {
    let t = th();
    let locked = v.ruler;
    let (name, help) = if v.pan_mode {
        ("hand", "Switch to zoom mode")
    } else {
        ("search", "Switch to pan mode")
    };
    let pan = v.pan_mode;
    let mut bar = div()
        .px(px(8.))
        .py(px(6.))
        .flex()
        .items_center()
        .gap(px(6.))
        .child(
            Btn::new("mode", "")
                .icon(name)
                .plain()
                .pad(3., 3.)
                .text_size(14.)
                .disabled(locked)
                .tip(help)
                .click(move |_, cx| host.edit(cx, |i| i.set_mode(if pan { Mode::Zoom } else { Mode::Pan }))),
        )
        .child(vline(16.));
    for p in PRESETS {
        bar = bar.child(
            Btn::new(p, p)
                .plain()
                .pad(6., 3.)
                .text_size(10.)
                .selected(!v.custom && v.preset == p)
                .disabled(locked)
                .tip(format!("Show the last {p}"))
                .click(move |_, cx| host.edit(cx, |i| i.set_preset(p, now_ms()))),
        );
    }
    if v.custom {
        bar = bar.child(div().text_size(px(10.)).text_color(t.secondary).child("Custom"));
    }
    bar = bar.child(div().flex_1());
    if !v.range_time.is_empty() {
        bar = bar.child(pill(
            div()
                .flex()
                .gap(px(6.))
                .child(v.range_time.clone())
                .when(!v.range_usage.is_empty(), |d| d.child(div().text_color(t.text).child(v.range_usage.clone())))
                .into_any_element(),
            t.secondary,
        ));
    }
    if !v.avg_text.is_empty() {
        let color = v.avg_hot.map_or(t.secondary, |hot| if hot { t.orange } else { t.green });
        bar = bar.child(pill(v.avg_text.clone().into_any_element(), color));
    }
    bar.child(div().flex_1()).children(extra)
}

/// Nothing logged yet.
pub fn no_data(title: &'static str, detail: Option<&'static str>, height: f32) -> Div {
    let t = th();
    div()
        .h(px(height))
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(8.))
        .child(icon("trend-down", 36., t.secondary))
        .child(div().text_size(px(11.)).text_color(t.secondary).child(title))
        .children(detail.map(|d| div().text_size(px(10.)).text_color(t.tertiary).child(d)))
}

/// A Reset Cycles row's peak and point count, as macOS prints them (the peak is cut, not rounded).
fn cycle_texts(peak: f64, points: usize) -> (String, String) {
    (format!("peak: {}%", peak as i64), format!("{points} pts"))
}

/// The per-account History chart: toolbar, plot and the Reset Cycles list.
pub fn history_box(d: &Dash, h: &history::History) -> Div {
    let t = th();
    let (v, x) = h.view(now_ms(), local_offset);
    if v.empty {
        return if v.loading { div().h(px(200.)) } else { no_data("No data yet", Some("Data will appear after the next refresh."), 200.) };
    }
    let (ruler, id) = (v.ruler, h.id.clone());
    let mut extra = vec![window_picker(h.inner.window, move |i, _, cx| {
        crate::app::open_account(cx, &id, WINDOWS[i].1)
    })];
    if x.has_cycle {
        extra.push(
            Btn::new("show-all", "Show All")
                .plain()
                .pad(10., 3.)
                .text_size(10.)
                .tip("Show every reset cycle on the chart")
                .click(|_, cx| history::update(cx, |h| h.inner.select_cycle(None, now_ms())))
                .into_any_element(),
        );
    }
    extra.push(vline(16.).into_any_element());
    extra.push(
        Btn::new("ruler", "")
            .icon("ruler")
            .plain()
            .pad(3., 3.)
            .text_size(14.)
            .color(if ruler { t.accent } else { t.text })
            .tip(if ruler { "Turn off measure tool" } else { "Measure tool: click 2 points to see \u{394}%" })
            .click(move |_, cx| history::update(cx, |h| h.inner.set_ruler(!ruler)))
            .into_any_element(),
    );
    let bar = toolbar(Host::History, &v, extra);
    let layers = Layers {
        lines: vec![(v.line_path.clone(), t.blue, 2.)],
        bands: x.band_path,
        limit: x.limit_path,
        resets: x.reset_path,
        reset_xs: x.reset_xs,
        limit_points: x.limit_points,
        ..Default::default()
    };
    let open = d.ui.cycles_open;
    let mut body = div().flex().flex_col().child(bar).child(div().pt(px(10.)).child(plot(d, Host::History, v, layers, 250.)));
    if !x.cycles.is_empty() {
        body = body.child(super::kit::hline()).child(
            div()
                .id("cycles")
                .px(px(16.))
                .py(px(8.))
                .flex()
                .items_center()
                .justify_between()
                .text_size(px(11.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(t.secondary)
                .child("Reset Cycles")
                .child(icon(if open { "chev-down" } else { "chev-right" }, 12., t.secondary))
                .tooltip(tip(if open { "Hide the reset cycles" } else { "Show the reset cycles" }))
                .on_click(|_, _, cx| with(cx, |d, _| d.ui.cycles_open = !d.ui.cycles_open)),
        );
        if open {
            body = body.child(div().id("cycle-list").max_h(px(180.)).overflow_y_scroll().children(x.cycles.into_iter().enumerate().map(
                |(i, (label, peak, points, on))| {
                    let (peak_text, points_text) = cycle_texts(peak, points);
                    div()
                        .id(("cycle", i))
                        .px(px(16.))
                        .py(px(6.))
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .rounded(px(6.))
                        .text_size(px(11.))
                        .when(on, |d| d.bg(t.accent.opacity(0.2)))
                        .hover(|s| s.bg(th().primary.opacity(0.08)))
                        .child(div().size(px(8.)).rounded_full().bg(super::theme::usage(peak)))
                        .child(div().flex_1().child(label))
                        .child(div().text_color(t.secondary).child(peak_text))
                        .child(div().text_size(px(10.)).text_color(t.tertiary).child(points_text))
                        .tooltip(tip("Show only this cycle on the chart"))
                        .on_click(move |_, _, cx| history::update(cx, |h| h.select_cycle_at(i)))
                },
            )));
        }
    }
    body
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chart_model_paths_parse() {
        let at = Point::default();
        let mut p = PathBuilder::stroke(px(1.));
        assert!(add_path(&mut p, "M 0 0 C 1 1 2 2 3 3 L 4,4", at));
        assert!(p.build().is_ok());
        let mut p = PathBuilder::fill();
        assert!(add_path(&mut p, "M0 0 L10 0 L10 10 L0 10 Z", at));
        assert!(p.build().is_ok());
        assert!(!add_path(&mut PathBuilder::fill(), "", at));
    }

    #[test]
    fn hover_and_cycle_texts_match_macos() {
        assert_eq!([Some(15.0), Some(-3.24), Some(0.0), None].map(rate_text), ["+15.0%/h", "-3.2%/h", "+0.0%/h", "--"]);
        assert_eq!(cycle_texts(45.9, 12), ("peak: 45%".to_string(), "12 pts".to_string()));
    }
}
