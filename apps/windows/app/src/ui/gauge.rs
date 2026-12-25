//! The 5h / 7d / F gauges (macOS `UsageBar`, `UsageGaugeRow`, `LimitResetBadge`).

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use claude_dashboard_core::geometry as geo;
use gpui::{
    canvas, div, point, prelude::*, px, size, App, Bounds, Div, FontWeight, Hsla, LineCap, PathBuilder, PathStyle,
    Pixels, RenderImage, SharedString, StrokeOptions, Window,
};

use super::kit::{Act, icon, mono, shadow, tip};
use super::theme::{col, countdown_blue, th};
use crate::animal_assets::{CELL_PX, SHEET_COLUMNS};
use crate::animal_clock::ClockFrame;
use crate::app::with;
use crate::model::{UiRow, UiWindow};

/// Runs with the usage window code of the clicked gauge.
pub type OnWindow = Rc<dyn Fn(i64, &mut Window, &mut App)>;

fn stroke(width: f32, cap: LineCap) -> PathBuilder {
    PathBuilder::stroke(px(width)).with_style(PathStyle::Stroke(StrokeOptions {
        line_width: width,
        line_cap: cap,
        ..Default::default()
    }))
}

/// Strokes the arc from angle `a0` to `a1` (radians) around `b`'s centre.
fn arc(w: &mut Window, b: Bounds<Pixels>, r: f32, width: f32, (a0, a1): (f64, f64), cap: LineCap, color: Hsla) {
    let steps = (((a1 - a0).abs() / geo::TAU) * 120.).ceil().max(2.) as u32;
    let c = b.center();
    let mut p = stroke(width, cap);
    for i in 0..=steps {
        let a = a0 + (a1 - a0) * i as f64 / steps as f64;
        let at = point(c.x + px(r * a.cos() as f32), c.y + px(r * a.sin() as f32));
        if i == 0 { p.move_to(at) } else { p.line_to(at) }
    }
    if let Ok(path) = p.build() {
        w.paint_path(path, color);
    }
}

/// The track and the round-capped progress arc. SwiftUI strokes on the frame's edge, so the
/// ring is `line` wider than `d`.
fn ring(d: f32, line: f32, percent: f64, color: Hsla) -> impl IntoElement {
    let track = th().primary.opacity(0.2);
    canvas(
        |_, _, _| (),
        move |b, _, w, _| {
            arc(w, b, d / 2., line, (0., geo::TAU), LineCap::Butt, track);
            let (a0, a1) = geo::progress_arc(percent);
            if a1 > a0 {
                arc(w, b, d / 2., line, (a0, a1), LineCap::Round, color);
            }
        },
    )
    .absolute()
    .size_full()
}

/// The segmented countdown ring: 5 hours or 7 days.
fn countdown_ring(d: f32, line: f32, remaining: f64, total: f64, color: Hsla) -> impl IntoElement {
    let track = th().primary.opacity(0.08);
    canvas(
        |_, _, _| (),
        move |b, _, w, _| {
            let n = geo::segment_count_for(total);
            for i in 0..n {
                let (s, e) = geo::segment_range(i, d as f64, n);
                arc(w, b, d / 2., line, (geo::to_angle(s), geo::to_angle(e)), LineCap::Butt, track);
            }
            for (s, e) in geo::countdown_segments(remaining, total, d as f64, n) {
                arc(w, b, d / 2., line, (geo::to_angle(s), geo::to_angle(e)), LineCap::Butt, color);
            }
        },
    )
    .absolute()
    .size_full()
}

thread_local! {
    static SHEETS: RefCell<HashMap<String, Option<Arc<RenderImage>>>> = RefCell::new(HashMap::new());
}

/// Decodes an embedded PNG into gpui's BGRA image.
pub fn decode_png(bytes: &[u8]) -> Option<Arc<RenderImage>> {
    let mut img = image::load_from_memory(bytes).ok()?.into_rgba8();
    for p in img.pixels_mut() {
        p.0.swap(0, 2);
    }
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(img)])))
}

fn sheet(id: &str) -> Option<Arc<RenderImage>> {
    SHEETS.with(|s| {
        s.borrow_mut()
            .entry(id.to_string())
            .or_insert_with(|| decode_png(super::assets::bytes(&format!("burn-animals/{id}.png"))?))
            .clone()
    })
}

/// One cell of an animal's sprite sheet, `side` px wide.
fn animal(id: &str, side: f32, frame: ClockFrame) -> Option<Div> {
    let img = sheet(id)?;
    let k = side / CELL_PX as f32;
    let px_size = img.size(0);
    let full = size(px(px_size.width.0 as f32 * k), px(px_size.height.0 as f32 * k));
    debug_assert_eq!(px_size.width.0 as u32, SHEET_COLUMNS * CELL_PX);
    let (dx, dy) = (frame.clip_x as f32 * k, frame.clip_y as f32 * k);
    Some(
        div().size(px(side)).child(
            canvas(
                |_, _, _| (),
                move |b, _, w, _| {
                    let at = Bounds { origin: point(b.origin.x - px(dx), b.origin.y - px(dy)), size: full };
                    let _ = w.paint_image(b, at, Default::default(), img, 0, false);
                },
            )
            .size_full(),
        ),
    )
}

fn percent_text(percent: f64, d: f32) -> Div {
    let n = percent as i64;
    // macOS `minimumScaleFactor`: three digits shrink to stay inside the ring.
    let k = if n >= 100 { 0.9 } else { 1. };
    div()
        .flex()
        .items_baseline()
        .whitespace_nowrap()
        .text_color(th().text)
        .child(
            div()
                .text_size(px(d * 0.33 * k))
                .line_height(px(d * 0.4))
                .font_weight(FontWeight::SEMIBOLD)
                .child(n.to_string()),
        )
        .child(div().text_size(px(d * 0.20)).line_height(px(d * 0.4)).child("%"))
}

/// The small "arrow + count" capsule beside 7d or F; `use_now` turns the count into "now", in red.
pub fn reset_badge(count: u32, urgent: bool, use_now: bool, tooltip: &str, compact: bool) -> impl IntoElement {
    let text = if use_now { "now".to_string() } else { count.to_string() };
    let fs = if compact { 8. } else { 10. };
    div()
        .id(SharedString::from(format!("badge-{tooltip}")))
        .flex()
        .items_center()
        .gap(px(if use_now { 3. } else { 1. }))
        .h(px(fs + 5.))
        .px(px(if compact { 3.5 } else { 5. }))
        .rounded_full()
        .bg(if urgent || use_now { th().red } else { countdown_blue() })
        .child(icon("refresh", fs, gpui::white()))
        .child(mono(text, fs, gpui::white()).font_weight(FontWeight::SEMIBOLD))
        .when(!tooltip.is_empty(), |d| d.tooltip(tip(tooltip.to_string())))
}

/// What a gauge needs beyond its window.
pub struct GaugeOpts {
    pub id: SharedString,
    pub label: &'static str,
    pub compact: bool,
    pub on: Option<Act>,
    pub hovered: Option<SharedString>,
    pub frame: ClockFrame,
}

/// Makes a ring clickable, with macOS's hover: slightly larger, a coloured glow, a hand.
fn hot(
    id: SharedString,
    d: f32,
    color: Hsla,
    o: &GaugeOpts,
    draw: impl FnOnce(f32) -> Div,
) -> impl IntoElement {
    let over = o.on.is_some() && o.hovered.as_ref() == Some(&id);
    let k = if over { 1.06 } else { 1. };
    let hover_id = id.clone();
    let help = if o.label == "F" { "Fable" } else { o.label };
    div()
        .id(id)
        .size(px(d))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .when(over, |x| x.shadow({
            let mut s = shadow(1., 9., 0.);
            s[0].color = color.opacity(0.35);
            s
        }))
        .child(draw(d * k))
        .when_some(o.on.clone(), |x, on| {
            x.cursor_pointer()
                .tooltip(tip(format!("Open the {help} usage chart")))
                .on_hover(move |h, _, cx| {
                    let (h, id) = (*h, hover_id.clone());
                    with(cx, |d, _| {
                        if h {
                            d.ui.hovered_gauge = Some(id);
                        } else if d.ui.hovered_gauge.as_ref() == Some(&id) {
                            d.ui.hovered_gauge = None;
                        }
                    })
                })
                .on_click(move |_, w, cx| {
                    cx.stop_propagation();
                    on(w, cx)
                })
        })
}

/// One window: label (with its reset badge), the usage ring and the countdown ring.
pub fn gauge(w: &UiWindow, o: GaugeOpts) -> Div {
    let m = geo::metrics_for(o.compact);
    let (large, small) = (m.large_diameter as f32, m.small_diameter as f32);
    let (ll, sl) = (m.large_line_width as f32, m.small_line_width as f32);
    let fs = m.window_label_font_size as f32;
    let color = col(w.color);
    let percent = w.percent;
    let f = o.frame;
    let animated = f.sampled && !w.animal_asset.is_empty() && f.clock <= w.animal_expires_at;
    let asset = w.animal_asset.clone();
    let big = hot(format!("{}-u", o.id).into(), large, color, &o, |d| {
        let side = d - 2. * ll - 2.;
        div()
            .relative()
            .size(px(d))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .child(ring(d, ll, percent, color.opacity(if d > large { 1. } else { 0.92 })))
            .child(percent_text(percent, d).when(animated, |x| x.opacity(f.percent_opacity)))
            .when(animated, |x| {
                x.children(animal(&asset, side, f).map(|a| {
                    a.absolute().top(px((d - side) / 2.)).left(px((d - side) / 2.)).opacity(f.animal_opacity)
                }))
            })
    });
    let clock = w.remaining.map(|remaining| {
        let c = col(w.countdown_color);
        let (text, total) = (w.countdown.clone(), w.total);
        div()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(2.))
            .child(mono(w.reset_label.clone(), m.reset_label_font_size as f32, th().secondary))
            .child(hot(format!("{}-c", o.id).into(), small, c, &o, move |d| {
                let fs = d * 0.24 * if text.chars().count() > 5 { 0.85 } else { 1. };
                div()
                    .relative()
                    .size(px(d))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(countdown_ring(d, sl, remaining, total, c))
                    .child(mono(text, fs, th().primary.opacity(0.85)))
            }))
    });
    div()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(5.))
        .child(
            div()
                .h(px(fs + 3.))
                .flex()
                .items_center()
                .gap(px(if o.compact { 3. } else { 4. }))
                .child(mono(o.label, fs, th().secondary))
                .when(w.badge_count > 0, |d| d.child(reset_badge(w.badge_count, w.badge_urgent, w.badge_use_now, &w.badge_tip, o.compact))),
        )
        .child(div().flex().items_end().gap(px(m.ring_gap as f32)).child(big).children(clock))
}

/// 5h, 7d and, when the account has it, Fable.
pub fn gauge_row(r: &UiRow, place: &str, compact: bool, on: Option<OnWindow>, hovered: Option<SharedString>) -> Div {
    let frame = crate::animal_clock::frame();
    let one = |label: &'static str, code: i64, w: &UiWindow| {
        w.present.then(|| {
            gauge(
                w,
                GaugeOpts {
                    id: format!("{place}-{}-{code}", r.id).into(),
                    label,
                    compact,
                    on: on.clone().map(|f| Rc::new(move |w: &mut Window, cx: &mut App| f(code, w, cx)) as _),
                    hovered: hovered.clone(),
                    frame,
                },
            )
        })
    };
    div()
        .flex()
        .justify_center()
        .items_start()
        .gap(px(if compact { 20. } else { 30. }))
        .children(one("5h", 0, &r.five_hour))
        .children(one("7d", 1, &r.seven_day))
        .children(one("F", 3, &r.fable))
}
