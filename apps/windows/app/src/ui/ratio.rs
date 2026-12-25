//! The X button's history popover (macOS `UsageRatioChart`).

use claude_dashboard_core::format::local_offset_at;
use gpui::{canvas, div, prelude::*, px, AnyElement, Bounds, FontWeight, MouseMoveEvent, Pixels};

use super::chart::{segmented, unit_line};
use super::kit::shadow;
use super::theme::th;
use crate::app::{load_ratio, with, Dash};
use crate::ratio;

thread_local! {
    static PLOT: std::cell::Cell<Bounds<Pixels>> = std::cell::Cell::new(Bounds::default());
}

pub fn layer(d: &Dash) -> Option<AnyElement> {
    if !d.ratio.open {
        return None;
    }
    let t = th();
    let r = &d.ratio;
    let names: Vec<_> = ratio::RANGES.iter().map(|x| x.0.into()).collect();
    let head = div()
        .flex()
        .items_center()
        .justify_between()
        .child(div().font_weight(FontWeight::BOLD).child("X over time"))
        .child(segmented("ratio-range", &names, r.range, Some(220.), true, |i, _, cx| {
            with(cx, |d, _| d.ratio.range = i);
            load_ratio(cx);
        }));
    let body = if r.points.is_empty() {
        div().flex_1().flex().items_center().justify_center().text_color(t.secondary).child("No history yet")
    } else {
        let m = &r.chart;
        let hovered = r
            .hover
            .and_then(|f| ratio::nearest(&r.points, m.t_from + f * (m.t_to - m.t_from)))
            .map(|i| &r.points[i]);
        let text = hovered.map_or(" ".to_string(), |p| ratio::readout(p, local_offset_at(p.t_unix)));
        let spot = hovered.map(|p| {
            let x = (p.t_unix - m.t_from) / (m.t_to - m.t_from).max(1.);
            let y = 1. - p.x / m.y_max.max(1e-9);
            div()
                .absolute()
                .left(gpui::relative(x as f32))
                .top(gpui::relative(y as f32))
                .child(div().ml(px(-4.)).mt(px(-4.)).size(px(8.)).rounded_full().bg(t.accent))
        });
        let tick = |s: &str| div().absolute().text_size(px(10.)).line_height(px(13.)).text_color(t.secondary).whitespace_nowrap().child(s.to_string());
        div()
            .flex_1()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(div().text_size(px(10.)).text_color(t.secondary).text_right().child("% of 7d per full 5h"))
            .child(
                div().flex_1().relative().child(
                    div()
                        .id("ratio-plot")
                        .absolute()
                        .left(px(0.))
                        .right(px(34.))
                        .top(px(4.))
                        .bottom(px(18.))
                        .children(m.y_ticks.iter().map(|(y, s)| {
                            div()
                                .absolute()
                                .left_0()
                                .right_0()
                                .top(gpui::relative(1. - *y as f32))
                                .h(px(1.))
                                .bg(t.primary.opacity(0.12))
                                .child(tick(s).left(gpui::relative(1.)).ml(px(4.)).top(px(-6.)))
                        }))
                        .children(m.x_ticks.iter().map(|(x, s)| tick(s).left(gpui::relative(*x as f32)).top(gpui::relative(1.)).mt(px(4.))))
                        .child(canvas(|b, _, _| PLOT.with(|p| p.set(b)), |_, _, _, _| ()).absolute().size_full())
                        .child(unit_line(m.path.clone(), t.accent))
                        .children(spot)
                        .on_mouse_move(|e: &MouseMoveEvent, _, cx| {
                            let b = PLOT.with(|p| p.get());
                            let f = f32::from(e.position.x - b.origin.x) / f32::from(b.size.width).max(1.);
                            with(cx, |d, _| d.ratio.hover = Some(f.clamp(0., 1.) as f64));
                        })
                        .on_hover(|over, _, cx| {
                            if !over {
                                with(cx, |d, _| d.ratio.hover = None)
                            }
                        }),
                ),
            )
            .child(div().text_size(px(10.)).text_color(t.secondary).child(text))
    };
    let card = div()
        .id("ratio-card")
        .occlude()
        .w(px(472.))
        .h(px(312.))
        .p(px(16.))
        .flex()
        .flex_col()
        .gap(px(10.))
        .rounded(px(10.))
        .bg(t.menu)
        .border_1()
        .border_color(t.border)
        .shadow(shadow(0.35, 18., 6.))
        .child(head)
        .child(body)
        .on_mouse_down_out(|_, _, cx| with(cx, |d, _| d.ratio.open = false));
    Some(
        gpui::deferred(
            gpui::anchored()
                .position(d.ui.ratio_at + gpui::point(px(-236.), px(18.)))
                .snap_to_window_with_margin(px(8.))
                .child(card),
        )
        .priority(4)
        .into_any_element(),
    )
}
