//! The Overview pane (macOS `OverviewChartView`): Usage and Speed of every account.

use claude_dashboard_core::profiles::view::OverviewScope;
use gpui::{div, prelude::*, px, AnyElement, SharedString};

use super::chart::{no_data, plot, segmented, slot_color, toolbar, Host, Layers, WINDOWS};
use super::kit::{hline, tip, MenuItem};
use super::logs::popup;
use super::root::pane_header;
use super::theme::th;
use crate::app::{self, Dash};
use crate::overview::{self, STEPS, TOTAL_SLOT};
use crate::profiles;

/// Every account, or one profile's.
fn scope_picker(d: &Dash) -> AnyElement {
    let current = d.overview_scope.clone();
    let scopes: Vec<(OverviewScope, String)> = std::iter::once((OverviewScope::All, "All accounts".to_string()))
        .chain(profiles::get().store().profiles().into_iter().map(|p| (OverviewScope::Profile(p.id), p.name)))
        .collect();
    let label = scopes.iter().find(|s| s.0 == current).map_or("All accounts".to_string(), |s| s.1.clone());
    popup("scope", label, "Show every account, or one profile's accounts", move || {
        scopes
            .iter()
            .map(|(scope, name)| {
                let (on, scope) = (*scope == current, scope.clone());
                MenuItem::new(name.clone(), move |_, cx| app::set_overview_scope(cx, scope.clone())).checked(on)
            })
            .collect()
    })
}

pub fn pane(d: &Dash) -> AnyElement {
    let speed = d.overview_speed;
    let modes = ["Usage".into(), "Speed".into()];
    let picker = div()
        .id("mode-box")
        .child(segmented("chart-mode", &modes, usize::from(speed), None, true, |i, _, cx| app::set_overview_speed(cx, i == 1)))
        .tooltip(tip("Show usage, or the speed of use per time step"));
    let col = div()
        .size_full()
        .flex()
        .flex_col()
        .child(pane_header("Overview", vec![scope_picker(d), picker.into_any_element()]))
        .child(hline());
    let Some(o) = d.overview.as_ref() else { return col.into_any_element() };
    let empty = |s| no_data(s, None, 0.).flex_1();
    if o.scope_is_empty() {
        return col.child(empty("No accounts in this profile")).into_any_element();
    }
    let (v, lines, legend, limits) = o.view(crate::chart::offset_ms());
    let t = th();
    let chart = if v.empty {
        if o.has_loaded { empty("No data yet") } else { div().flex_1() }
    } else {
        let names: Vec<SharedString> = WINDOWS.iter().map(|w| w.0.into()).collect();
        let on = WINDOWS.iter().position(|w| w.1 == overview::window_code(&o.window)).unwrap_or(0);
        let mut extra = vec![segmented("win", &names, on, Some(180.), false, |i, _, cx| {
            overview::set_window(cx, ["5h", "7d", "fable"][i])
        })
        .into_any_element()];
        if speed {
            let labels: Vec<SharedString> = STEPS.iter().map(|s| format!("{s}m").into()).collect();
            let on = STEPS.iter().position(|s| *s == o.step_min).unwrap_or(0);
            extra.push(
                div()
                    .id("step-box")
                    .child(segmented("step", &labels, on, None, true, |i, _, cx| app::set_overview_step(cx, STEPS[i])))
                    .tooltip(tip("Width of each speed step"))
                    .into_any_element(),
            );
        }
        let layers = Layers {
            lines: lines
                .into_iter()
                .map(|l| (l.path, slot_color(l.slot), if l.slot == TOTAL_SLOT { 3. } else { 1.5 }))
                .collect(),
            limit_points: limits,
            unit: speed.then_some("%/h (Max)"),
            speed,
            ..Default::default()
        };
        let bar = toolbar(Host::Overview, &v, extra);
        div().flex_none().flex().flex_col().child(bar).child(div().pt(px(12.)).child(plot(d, Host::Overview, v, layers, 300.)))
    };
    let list = legend.into_iter().enumerate().map(|(i, l)| {
        let id = l.id.clone();
        div()
            .id(("legend", i))
            .px(px(16.))
            .h(px(24.))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(8.))
            .text_size(px(10.))
            .when(l.on, |d| d.bg(t.accent.opacity(0.12)))
            .hover(|s| s.bg(th().primary.opacity(0.08)))
            .child(div().size(px(8.)).rounded_full().bg(if l.on { slot_color(l.slot) } else { t.secondary.opacity(0.3) }))
            .child(div().text_color(if l.on { t.text } else { t.secondary }).child(l.name))
            .child(div().text_color(t.tertiary).child(l.email))
            .tooltip(tip(if l.on { "Hide this account on the chart" } else { "Show this account on the chart" }))
            .on_click(move |_, _, cx| overview::update(cx, |o| o.toggle(&id)))
    });
    col.child(chart)
        .child(hline())
        .child(div().id("legend-list").flex_1().min_h(px(60.)).overflow_y_scroll().flex().flex_col().gap(px(3.)).children(list))
        .into_any_element()
}
