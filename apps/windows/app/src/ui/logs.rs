//! Tools > Ping Log and Switch Log (macOS `PingLogView`, `AutoSwitchLogView`).

use claude_dashboard_core::auto_switch_log::filter_rows;
use claude_dashboard_core::format::local_offset_at;
use gpui::{div, prelude::*, px, uniform_list, AnyElement, Div, FontWeight, Hsla, SharedString};

use super::kit::{act, hline, icon, Btn, MenuItem};
use super::root::pane_header;
use super::theme::th;
use super::{confirm, open_menu};
use crate::app::{self, with, Dash};
use crate::ping_log_view::UiPingRow;
use crate::profiles;
use crate::switch_log_view::{self, UiSwitchRow};

/// Which rows a log shows; "" is all.
type Pick = fn(&mut crate::ui::UiState) -> &mut Option<String>;

/// A pop-up button over the accounts, in the order they are stored.
fn account_picker(d: &Dash, current: &Option<String>, help: &'static str, pick: Pick) -> AnyElement {
    let label = current
        .as_ref()
        .and_then(|id| d.rows.iter().find(|r| &r.account_id == id))
        .map_or("All accounts".to_string(), |r| profiles::shown(&r.name));
    let rows: Vec<(Option<String>, String)> = std::iter::once((None, "All accounts".to_string()))
        .chain(d.stored_rows().into_iter().map(|r| (Some(r.account_id.clone()), profiles::shown(&r.name))))
        .collect();
    let current = current.clone();
    popup("log-account", label, help, move || {
        rows.iter()
            .map(|(id, name)| {
                let (on, id) = (*id == current, id.clone());
                MenuItem::new(name.clone(), move |_, cx| with(cx, |d, _| *pick(&mut d.ui) = id.clone())).checked(on)
            })
            .collect()
    })
}

/// macOS `.menu` picker.
pub fn popup(
    id: &'static str,
    label: impl Into<SharedString>,
    help: &'static str,
    items: impl Fn() -> Vec<MenuItem> + 'static,
) -> AnyElement {
    Btn::new(id, label).trailing("updown").tip(help).click(move |w, cx| open_menu(items(), w, cx)).into_any_element()
}

fn badge(text: &str, c: Hsla) -> Div {
    super::kit::capsule(text.to_string(), c, c.opacity(0.18)).font_weight(FontWeight::SEMIBOLD)
}

fn trigger(text: &str) -> Div {
    badge(text, if text == "Manual" { th().blue } else { th().purple })
}

fn stamp(text: &str) -> Div {
    div().text_size(px(10.)).text_color(th().secondary).child(text.to_string())
}

fn outcome(text: &str, c: Hsla) -> Div {
    div().text_size(px(10.)).font_weight(FontWeight::SEMIBOLD).text_color(c).child(text.to_string())
}

fn detail(text: &str) -> Div {
    div().text_size(px(12.)).line_height(px(16.)).text_color(th().secondary).line_clamp(2).child(text.to_string())
}

/// One ping (macOS `PingLogRow`); an account page leaves the name out.
pub fn ping_row(p: &UiPingRow, named: bool) -> Div {
    let t = th();
    div()
        .flex()
        .items_start()
        .gap(px(12.))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(stamp(&p.time))
                        .child(trigger(&p.trigger))
                        .when(named, |d| d.child(div().text_size(px(10.)).font_weight(FontWeight::MEDIUM).child(p.account.clone()))),
                )
                .when(!p.detail.is_empty(), |d| d.child(detail(&p.detail))),
        )
        .child(
            div()
                .flex_none()
                .flex()
                .flex_col()
                .items_end()
                .gap(px(4.))
                .child(outcome(&p.outcome, if p.ok { t.green } else { t.red }))
                .child(stamp(&p.duration)),
        )
}

fn switch_row(s: &UiSwitchRow) -> Div {
    let t = th();
    div()
        .flex()
        .items_start()
        .gap(px(12.))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(stamp(&s.time))
                        .child(trigger(&s.trigger))
                        .when(s.desktop, |d| d.child(badge("Desktop", t.teal)))
                        .child(div().text_size(px(10.)).font_weight(FontWeight::MEDIUM).child(s.accounts.clone())),
                )
                .child(detail(&s.reason))
                .when(!s.detail.is_empty(), |d| d.child(detail(&s.detail))),
        )
        .child(outcome(&s.outcome, [t.green, t.red, t.orange][s.kind.clamp(0, 2) as usize]))
}

fn empty(name: &'static str, text: &'static str) -> Div {
    let t = th();
    div()
        .flex_1()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(12.))
        .child(icon(name, 40., t.secondary))
        .child(div().text_color(t.secondary).child(text))
}

fn padded(row: Div) -> Div {
    div().child(row.px(px(16.)).py(px(10.))).child(hline())
}

fn buttons(reload: fn(&mut gpui::App), help: [&'static str; 2], can_clear: bool, clear: fn(&mut gpui::App)) -> Vec<AnyElement> {
    vec![
        Btn::new("refresh", "Refresh").icon("refresh").tip(help[0]).click(move |_, cx| reload(cx)).into_any_element(),
        Btn::new("clear", "Clear All")
            .icon("trash")
            .destructive()
            .color(th().text)
            .disabled(!can_clear)
            .tip(help[1])
            .click(move |_, cx| clear(cx))
            .into_any_element(),
    ]
}

pub fn ping_pane(d: &Dash) -> AnyElement {
    let filter = &d.ui.ping_filter;
    // Rows keep a fixed height, so only the visible ones are laid out.
    let rows: std::rc::Rc<Vec<UiPingRow>> = std::rc::Rc::new(
        d.ping_log.iter().filter(|p| filter.as_ref().is_none_or(|id| &p.account_id == id)).cloned().collect(),
    );
    let mut head = vec![account_picker(d, filter, "Show the pings of one account", |u| &mut u.ping_filter)];
    head.extend(buttons(
        |cx| app::load_ping_log(cx),
        ["Reload the ping log", "Delete every ping log entry"],
        // A filter that hides every ping does not disable it: it clears them all.
        !rows.is_empty() || filter.is_some(),
        |cx| {
            let (title, message) = if app::dash().read(cx).ui.ping_filter.is_some() {
                ("Clear every account's pings?", "Clear All deletes the pings of every account, not only the one shown.")
            } else {
                ("Clear the ping log?", "")
            };
            confirm(cx, title, message, "Clear All", act(|_, _| app::clear_ping_log()))
        },
    ));
    let col = div().size_full().flex().flex_col().child(pane_header("Ping Log", head)).child(hline());
    if rows.is_empty() {
        let text = if filter.is_none() { "No pings yet." } else { "No pings for this account." };
        return col.child(empty("radio", text)).into_any_element();
    }
    let n = rows.len();
    let plain = rows.iter().all(|r| r.detail.is_empty());
    col.child(if plain {
        uniform_list("ping-list", n, move |range, _, _| range.map(|i| padded(ping_row(&rows[i], true))).collect())
            .flex_1()
            .into_any_element()
    } else {
        div().id("ping-list").flex_1().min_h_0().overflow_y_scroll().children(rows.iter().map(|r| padded(ping_row(r, true)).flex_none())).into_any_element()
    })
    .into_any_element()
}

pub fn switch_pane(d: &Dash) -> AnyElement {
    let filter = &d.ui.switch_filter;
    let c = profiles::get();
    let all = c.store().profiles();
    // A deleted profile's filter is dropped.
    let profile = d.ui.switch_profile.as_deref().and_then(|id| all.iter().find(|p| p.id == id));
    let found = filter_rows(&d.switch_log, profile.map(|p| p.id.as_str()), filter.as_deref(), &c.accounts());
    let rows = switch_log_view::rows(found.into_iter().map(|r| &r.entry), local_offset_at);
    let current = profile.map(|p| p.id.clone());
    let names: Vec<(Option<String>, String)> = std::iter::once((None, "All profiles".to_string()))
        .chain(all.iter().map(|p| (Some(p.id.clone()), p.name.clone())))
        .collect();
    let profile_picker = popup(
        "log-profile",
        profile.map_or("All profiles".to_string(), |p| p.name.clone()),
        "Show the switches of one profile",
        move || {
            names
                .iter()
                .map(|(id, name)| {
                    let (on, id) = (*id == current, id.clone());
                    MenuItem::new(name.clone(), move |_, cx| with(cx, |d, _| d.ui.switch_profile = id.clone())).checked(on)
                })
                .collect()
        },
    );
    let mut head = vec![
        profile_picker,
        account_picker(d, filter, "Show the switches from or to one account", |u| &mut u.switch_filter),
    ];
    head.extend(buttons(
        |_| app::load_switch_log(),
        ["Reload the switch log", "Delete every switch log entry"],
        !d.switch_log.is_empty(),
        |cx| confirm(cx, "Clear the switch log?", "", "Clear All", act(|_, _| app::clear_switch_log())),
    ));
    let col = div().size_full().flex().flex_col().child(pane_header("Switch Log", head)).child(hline());
    if rows.is_empty() {
        let text = if d.switch_log.is_empty() { "No switches yet." } else { "No switches match the filters." };
        return col.child(empty("swap", text)).into_any_element();
    }
    col.child(
        div()
            .id("switch-list")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .children(rows.iter().map(|s| padded(switch_row(s)).flex_none())),
    )
    .into_any_element()
}
