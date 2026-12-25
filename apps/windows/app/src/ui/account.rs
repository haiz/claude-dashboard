//! One account's page (macOS `AccountPane`): summary, limit resets, history, actions, pings.

use std::rc::Rc;

use claude_dashboard_core::profiles::DEFAULT_PROFILE_ID;
use gpui::{div, prelude::*, px, AnyElement, Div, FontWeight, SharedString};

use super::card::{dot, plan_badge};
use super::chart::history_box;
use super::gauge::gauge_row;
use super::kit::{act, avatar, hline, icon, spinner, toggle, Btn, MenuItem};
use super::logs::ping_row;
use super::profile::login_button;
use super::root::{pane_header, scroller};
use super::theme::{avatar_tint, th};
use crate::app::{self, Dash, Pane};
use crate::model::UiRow;
use crate::profiles::{self, CardInfo};
use crate::{cd_run, profile_actions};

/// macOS `PaneSection`: a headline over a rounded box.
pub fn pane_section(title: Option<&'static str>, content: impl IntoElement) -> Div {
    let t = th();
    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .children(title.map(|s| div().pl(px(4.)).font_weight(FontWeight::BOLD).child(s)))
        .child(div().p(px(12.)).rounded(px(10.)).bg(t.card).border_1().border_color(t.box_border).child(content))
}

fn action(title: &'static str, control: impl IntoElement) -> AnyElement {
    div().flex().items_center().justify_between().gap(px(12.)).child(title).child(control).into_any_element()
}

/// Rows with a hairline between them.
pub fn stack(rows: Vec<AnyElement>, gap: f32) -> Div {
    let mut d = div().flex().flex_col().gap(px(gap));
    for (i, r) in rows.into_iter().enumerate() {
        if i > 0 {
            d = d.child(hline());
        }
        d = d.child(r);
    }
    d
}

fn status(r: &UiRow, login_warning: Option<&'static str>) -> Vec<AnyElement> {
    let t = th();
    let caption = |s: &str, c| div().text_size(px(10.)).line_height(px(14.)).text_color(c).child(s.to_string()).into_any_element();
    let mut out = Vec::new();
    if r.expired {
        out.push(
            div()
                .flex()
                .items_center()
                .gap(px(5.))
                .text_size(px(12.))
                .text_color(t.orange)
                .child(icon("warn", 12., t.orange))
                .child("Session expired")
                .into_any_element(),
        );
        if !r.expired_hint.is_empty() {
            out.push(caption(&r.expired_hint, t.secondary));
        }
        if !r.error.is_empty() {
            out.push(caption(&r.error, t.red));
        }
        let id = r.id.clone();
        out.push(
            div()
                .flex()
                .child(
                    Btn::new("resync-top", "Re-sync")
                        .small()
                        .tip("Read a fresh session key from the browser")
                        .click(move |_, _| app::resync_account(id.clone())),
                )
                .into_any_element(),
        );
    } else if !r.error.is_empty() {
        out.push(div().text_size(px(12.)).text_color(t.red).child(r.error.clone()).into_any_element());
    }
    if let Some(w) = login_warning {
        out.push(
            div()
                .flex()
                .items_start()
                .gap(px(5.))
                .text_size(px(12.))
                .line_height(px(16.))
                .text_color(t.orange)
                .child(div().flex_none().pt(px(2.)).child(icon("warn", 12., t.orange)))
                .child(div().min_w_0().child(w))
                .into_any_element(),
        );
    }
    out
}

fn summary(d: &Dash, r: &UiRow, info: &CardInfo) -> Div {
    let t = th();
    let id = r.id.clone();
    let gauges = if r.five_hour.present || r.seven_day.present {
        gauge_row(
            r,
            "page",
            false,
            Some(Rc::new(move |code, _, cx| app::open_account(cx, &id, code))),
            d.ui.hovered_gauge.clone(),
        )
        .into_any_element()
    } else {
        div()
            .text_color(t.secondary)
            .child(if d.refreshing { "Loading\u{2026}" } else { "No usage data yet." })
            .into_any_element()
    };
    div()
        .py(px(4.))
        .flex()
        .items_center()
        .gap(px(14.))
        .child(avatar(&r.initial, avatar_tint(r.avatar), 56.))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(3.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(div().min_w_0().truncate().text_size(px(15.)).line_height(px(20.)).font_weight(FontWeight::SEMIBOLD).child(r.name.clone()))
                        .when(r.claude_code, |d| d.child(dot("Currently active in Claude Code")))
                        .child(plan_badge(&r.plan)),
                )
                .when(!r.email.is_empty() && r.email != r.name, |d| d.child(div().text_color(t.secondary).child(r.email.clone())))
                .children(status(r, info.login_warning)),
        )
        .child(div().flex_none().child(gauges))
}

fn resets(r: &UiRow) -> Div {
    let t = th();
    let id = r.id.clone();
    let mut lines: Vec<AnyElement> = r
        .resets
        .iter()
        .map(|l| {
            div()
                .flex()
                .gap(px(6.))
                .child(l.title.clone())
                .child(div().text_color(t.secondary).child("\u{2014}"))
                .child(div().text_color(if l.urgent { t.red } else { t.secondary }).child(l.expiry.clone()))
                .into_any_element()
        })
        .collect();
    if !r.reset_advice.is_empty() {
        // Advice is only ever about the Full reset, the first line.
        let use_now = r.seven_day.badge_use_now;
        let line = div()
            .text_size(px(12.))
            .line_height(px(16.))
            .text_color(if use_now { t.red } else { t.secondary })
            .when(use_now, |d| d.font_weight(FontWeight::SEMIBOLD))
            .child(r.reset_advice.clone());
        lines.insert(1, line.into_any_element());
    }
    div()
        .flex()
        .items_center()
        .gap(px(12.))
        .child(div().flex_1().min_w_0().flex().flex_col().gap(px(6.)).children(lines))
        .child(
            Btn::new("usage-page", "Open Usage Page")
                .icon("open")
                .tip("Open claude.ai's usage page in the browser this account signs in with")
                .click(move |_, _| app::open_usage_page(id.clone())),
        )
}

/// The profiles this account is in, and a menu to add it to another.
fn profile_list(id: &str) -> Div {
    let (inside, others): (Vec<_>, Vec<_>) =
        profiles::get().store().profiles().into_iter().partition(|p| p.contains(id));
    let mut out = div().flex().flex_wrap().items_center().gap(px(8.));
    if inside.is_empty() {
        out = out.child(div().text_color(th().secondary).child("In no profile. Auto Switch never picks it."));
    }
    for p in inside {
        let pane = Pane::Profile(p.id.clone());
        out = out.child(
            Btn::new(SharedString::from(format!("in-{}", p.id)), p.name.clone())
                .icon("folder")
                .tip(format!("Open the {} profile", p.name))
                .click(move |_, cx| app::go(cx, pane.clone())),
        );
    }
    out = out.child(div().flex_1());
    if others.is_empty() {
        return out;
    }
    let id = id.to_string();
    let items = move || -> Vec<MenuItem> {
        others
            .iter()
            .map(|p| {
                let (id, profile_id) = (id.clone(), p.id.clone());
                MenuItem::new(p.name.clone(), move |_, cx| {
                    profile_actions::add_accounts(cx, std::slice::from_ref(&id), &profile_id)
                })
            })
            .collect()
    };
    out.child(
        Btn::new("add-to-profile", "Add to Profile")
            .trailing("chev-down")
            .tip("Add this account to another Claude Code profile")
            .click(move |w, cx| super::open_menu(items(), w, cx)),
    )
}

fn actions(r: &UiRow, info: &CardInfo, can_ping: bool) -> Div {
    let t = th();
    let id = |f: fn(&mut gpui::App, String)| {
        let id = r.id.clone();
        act(move |_, cx| f(cx, id.clone()))
    };
    let (pin, ex, home, name, del) = (r.id.clone(), r.id.clone(), r.id.clone(), r.name.clone(), r.id.clone());
    let mut rows =
        vec![action("Pin to Top", toggle("pin", r.pinned, true, move |on, _, cx| app::toggle_pin(cx, pin.clone(), on)))];
    // Both are Default's; each other profile's are on its own page.
    if profiles::get().store().profile(DEFAULT_PROFILE_ID).is_some_and(|p| p.contains(&r.id)) {
        rows.push(action(
            "Exclude from Auto Switch",
            toggle("exclude", info.is_excluded, true, move |on, _, cx| {
                profile_actions::set_excluded(cx, &ex, on, DEFAULT_PROFILE_ID)
            })
            .tooltip(super::kit::tip("Auto Switch never moves Claude Code to this account; a manual Switch still can")),
        ));
    }
    if let Some(on) = info.home {
        rows.push(action(
            "Switch here after 5h reset",
            toggle("home", on, true, move |_, _, cx| profile_actions::toggle_home(cx, &home, DEFAULT_PROFILE_ID))
                .tooltip(super::kit::tip("Switch Claude Code back to this account each time its 5h limit resets")),
        ));
    }
    rows.push(action(
        "Start the 5h window now",
        div()
            .flex()
            .flex_col()
            .items_end()
            .gap(px(2.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .when(r.pinging, |d| d.child(spinner("pinging", 14.)))
                    .child(
                        Btn::new("ping", "Ping")
                            .disabled(!can_ping)
                            .tip("Send one short message from this account to start its 5h and 7d windows")
                            .on(id(|_, id| app::ping_now(id))),
                    ),
            )
            .when(!r.ping_caption.is_empty(), |d| {
                d.child(
                    div()
                        .text_size(px(10.))
                        .text_color(if r.ping_failed { t.red } else { t.secondary })
                        .child(r.ping_caption.clone()),
                )
            }),
    ));
    rows.push(action(
        "Read a fresh session key from the browser",
        Btn::new("resync", "Re-sync").tip("Read a fresh session key from the browser").on(id(|_, id| app::resync_account(id))),
    ));
    rows.push(action(
        "Remove this account from the dashboard",
        Btn::new("remove", "Remove Account\u{2026}").destructive().tip("Remove this account from the dashboard").click(move |_, cx| {
            let id = del.clone();
            super::confirm(cx, &format!("Remove {name}?"), "", "Remove Account", act(move |_, cx| app::delete_account(cx, id.clone())))
        }),
    ));
    stack(rows, 10.)
}

pub fn pane(d: &Dash, id: &str) -> AnyElement {
    let Some(row) = d.rows.iter().find(|r| r.account_id == id) else {
        return div().child(pane_header("", vec![])).into_any_element();
    };
    // The page's Switch, sign-in, home and exclusion are Default's.
    let (r, info) = (d.ui_row(row), profiles::card_info(row, Some(DEFAULT_PROFILE_ID)));
    let own = r.id.clone();
    let mut buttons: Vec<AnyElement> = Vec::new();
    if let Some(help) = info.switch_help.clone() {
        let id = own.clone();
        buttons.push(
            Btn::new("switch", "Switch")
                .icon("swap")
                .disabled(d.flow.switching())
                .tip(help)
                .click(move |_, cx| app::cc_request(cx, id.clone(), DEFAULT_PROFILE_ID.into()))
                .into_any_element(),
        );
    }
    if let Some(kind) = profiles::login_button(&own, &d.rows, app::unix_now()) {
        buttons.push(login_button("page", kind, &own, DEFAULT_PROFILE_ID, d.flow.switching()).into_any_element());
    }
    if r.claude_code && d.desktop_differs {
        let id = own.clone();
        buttons.push(
            Btn::new("switch-desktop", "Switch Desktop to this account")
                .icon("window")
                .disabled(d.desktop_switching)
                .tip("Claude Desktop uses another account than Claude Code. Asks before closing Desktop.")
                .click(move |_, cx| cd_run::request(cx, id.clone()))
                .into_any_element(),
        );
    }
    buttons.push(
        Btn::new("refresh", "Refresh")
            .icon("refresh")
            .disabled(d.refreshing || r.expired)
            .tip(if r.expired {
                "Session expired. Re-sync to read a fresh key from the browser."
            } else {
                "Fetch the latest usage for this account"
            })
            .click(move |_, cx| app::refresh_accounts(cx, vec![own.clone()]))
            .into_any_element(),
    );
    let pings = if d.recent_pings.is_empty() {
        div().text_color(th().secondary).child("No pings yet.")
    } else {
        stack(d.recent_pings.iter().map(|p| div().py(px(6.)).child(ping_row(p, false)).into_any_element()).collect(), 0.)
    };
    let mut body = div()
        .flex()
        .flex_col()
        .gap(px(20.))
        .px(px(20.))
        .pb(px(20.))
        .child(pane_section(None, summary(d, &r, &info)));
    if !r.resets.is_empty() {
        body = body.child(pane_section(Some("Limit resets"), resets(&r)));
    }
    body = body.child(pane_section(Some("Profiles"), profile_list(&r.id)));
    if let Some(h) = d.history.as_ref().filter(|h| h.id == r.id) {
        body = body.child(pane_section(Some("History"), history_box(d, h)));
    }
    body = body.child(pane_section(Some("Actions"), actions(&r, &info, d.can_ping(row)))).child(pane_section(Some("Recent pings"), pings));
    div()
        .size_full()
        .flex()
        .flex_col()
        .child(pane_header(SharedString::from(r.name.clone()), buttons))
        .child(scroller("account", &d.ui.account_scroll).child(body))
        .into_any_element()
}
