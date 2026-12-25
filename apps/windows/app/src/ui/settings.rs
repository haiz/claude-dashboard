//! Settings > Accounts and General (macOS `AccountsSettingsPane`, `GeneralSettingsPane`).

use claude_dashboard_core::model::AccountSource;
use gpui::{div, img, prelude::*, px, AnyElement, Div, FontWeight, SharedString};

use super::kit::{act, avatar, caption, group, icon, row, section, small_toggle, stepper, Act, Btn, MenuItem};
use super::logs::popup;
use super::root::{pane_header, scroller};
use super::theme::{avatar_tint, th};
use super::{confirm, help};
use crate::app::{self, with, Dash};
use crate::{profiles, settings_general, tips, updater, wizard};

/// macOS grouped forms stop growing here and stay centred.
const FORM_W: f32 = 704.;

fn form(d: &Dash, title: &'static str, sections: Vec<Div>) -> AnyElement {
    form_with(d, title, vec![], sections)
}

/// A pane of grouped sections, with buttons in its header.
pub fn form_with(d: &Dash, title: &'static str, buttons: Vec<AnyElement>, sections: Vec<Div>) -> AnyElement {
    div()
        .size_full()
        .flex()
        .flex_col()
        .child(pane_header(title, buttons))
        .child(
            scroller(title, &d.ui.cards_scroll).child(
                div()
                    .mx_auto()
                    .w_full()
                    .max_w(px(FORM_W + 40.))
                    .px(px(20.))
                    .pt(px(16.))
                    .pb(px(24.))
                    .flex()
                    .flex_col()
                    .gap(px(29.))
                    .children(sections),
            ),
        )
        .into_any_element()
}

/// A titled group with an optional footer line.
pub fn block(title: Option<&'static str>, rows: Vec<AnyElement>, footer: Option<&'static str>) -> Div {
    div()
        .children(title.map(section))
        .child(group(rows))
        .children(footer.map(|f| caption(f).text_size(px(10.)).line_height(px(13.)).px(px(10.)).pt(px(10.))))
}

/// The label of a setting and its info icon (macOS `InfoTip`).
pub fn label(text: &'static str, id: &'static str) -> Div {
    let summary = tips::TIPS.iter().find(|t| t.id == id).map_or("", |t| t.summary);
    div().flex().items_center().gap(px(4.)).child(text).child(
        Btn::new(id, "").icon("info").plain().pad(2., 2.).color(th().secondary).tip(summary).click(move |w, cx| {
            let at = w.mouse_position();
            with(cx, |d, _| d.ui.tip = if d.ui.tip.is_some_and(|t| t.0 == id) { None } else { Some((id, at)) })
        }),
    )
}

/// The open info popover, on top of everything.
pub fn tip_layer(d: &Dash) -> Option<AnyElement> {
    let (id, at) = d.ui.tip?;
    let tip = tips::TIPS.iter().find(|t| t.id == id)?;
    let t = th();
    let close = || act(|_, cx| with(cx, |d, _| d.ui.tip = None));
    let out = close();
    let topic = tip.help_topic;
    let card = div()
        .id("tip-card")
        .occlude()
        .w(px(340.))
        .p(px(14.))
        .flex()
        .flex_col()
        .items_start()
        .gap(px(10.))
        .rounded(px(10.))
        .bg(t.menu)
        .border_1()
        .border_color(t.border)
        .shadow(super::kit::shadow(0.35, 18., 6.))
        .child(div().w_full().child(tip.detail))
        .child(div().text_size(px(10.)).font_weight(FontWeight::BOLD).text_color(t.secondary).child("Example"))
        .child(div().w_full().text_color(t.secondary).child(tip.example))
        .child(Btn::new("more-help", "More in Help").link().click(move |_, cx| {
            with(cx, |d, _| d.ui.tip = None);
            help::open(cx, topic);
        }))
        .on_mouse_down_out(move |_, w, cx| out(w, cx));
    Some(
        gpui::deferred(
            gpui::anchored().position(at + gpui::point(px(14.), px(-20.))).snap_to_window_with_margin(px(8.)).child(card),
        )
        .priority(4)
        .into_any_element(),
    )
}

pub fn accounts(d: &Dash) -> AnyElement {
    let t = th();
    let mut rows: Vec<AnyElement> = Vec::new();
    if d.rows.is_empty() {
        rows.push(row(div().text_color(t.secondary).child("No accounts yet."), div()).into_any_element());
    }
    let stored = profiles::get().accounts();
    for r in d.stored_rows().into_iter().map(|r| d.ui_row(r)) {
        let (id, name) = (r.id.clone(), r.name.clone());
        let source = stored.iter().find(|a| a.id == r.id && a.source == AccountSource::Browser).map(|a| {
            let profile = a.chrome_profile_name.as_deref().map_or(String::new(), |n| format!(" ({})", profiles::shown(n)));
            format!("The browser profile this account's session key is read from{profile}")
        });
        rows.push(
            div()
                .py(px(12.))
                .flex()
                .items_center()
                .gap(px(10.))
                .child(avatar(&r.initial, avatar_tint(r.avatar), 28.))
                .child(
                    div().flex_1().min_w_0().flex().flex_col().gap(px(3.)).child(div().truncate().child(r.name.clone())).child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.))
                            .child(super::kit::capsule(r.plan.clone(), t.text, t.secondary.opacity(0.15)).font_weight(FontWeight::NORMAL))
                            .child(
                                div()
                                    .id(SharedString::from(format!("kind-{}", r.id)))
                                    .text_size(px(10.))
                                    .text_color(t.secondary)
                                    .child(r.kind_label.clone())
                                    .when_some(source, |d, s| d.tooltip(super::kit::tip(s))),
                            ),
                    ),
                )
                .when(r.expired, |d| {
                    d.child(
                        div().id(SharedString::from(format!("exp-{}", r.id))).child(icon("warn", 14., t.orange)).tooltip(super::kit::tip("Session expired")),
                    )
                })
                .child(
                    Btn::new(SharedString::from(format!("del-{}", r.id)), "")
                        .icon("trash")
                        .plain()
                        .pad(6., 4.)
                        .text_size(14.)
                        .color(t.red)
                        .tip("Remove account")
                        .click(move |_, cx| {
                            let id = id.clone();
                            confirm(
                                cx,
                                &format!("Remove {name}?"),
                                "",
                                "Remove Account",
                                act(move |_, cx| app::delete_account(cx, id.clone())),
                            )
                        }),
                )
                .into_any_element(),
        );
    }
    let busy = d.resync_progress.clone();
    let foot = div()
        .pt(px(10.))
        .pr(px(10.))
        .flex()
        .justify_end()
        .gap(px(8.))
        .child(
            Btn::new("add", "Add Account\u{2026}")
                .tip("Add a Claude account from your browser or a pasted session key")
                .click(|_, cx| wizard::open(cx)),
        )
        .child(
            Btn::new("resync-all", busy.clone().unwrap_or("Re-sync All".into()))
                .disabled(busy.is_some() || d.rows.is_empty())
                .tip("Read fresh session keys from the browser for every account")
                .click(|_, cx| app::resync_all(cx)),
        );
    let mut out = vec![div().child(group(rows)).child(foot)];
    if !d.muted.is_empty() {
        let muted = d
            .muted
            .iter()
            .map(|m| {
                let id = m.clone();
                let short: String = m.chars().take(8).collect();
                row(
                    div().text_color(t.secondary).child(format!("Extension install {short}")),
                    Btn::new(SharedString::from(format!("unmute-{m}")), "Allow Again")
                        .tip("Let this browser extension add its account again")
                        .click(move |_, _| app::unmute(id.clone())),
                )
                .into_any_element()
            })
            .collect();
        out.push(block(
            Some("Ignored Extension Installs"),
            muted,
            Some("Removing an account stops its browser extension from adding it back."),
        ));
    }
    form(d, "Accounts", out)
}

fn about() -> Div {
    let t = th();
    let date = settings_general::format_release_date(settings_general::RELEASE_DATE);
    div()
        .pt(px(25.))
        .pb(px(16.))
        .flex()
        .flex_col()
        .items_center()
        .gap(px(8.))
        .child(img("app-icon.png").size(px(52.)))
        .child(div().pt(px(3.)).text_size(px(17.)).line_height(px(22.)).font_weight(FontWeight::BOLD).child("Claude Dashboard"))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .text_color(t.secondary)
                .child(format!("Version {}", settings_general::APP_VERSION))
                .when(!date.is_empty(), |d| d.child(div().text_size(px(10.)).child(format!("({date})")))),
        )
}

/// A stepper over `value`; each end stops at its bound.
fn steps(id: &'static str, text: String, value: i64, step: i64, range: std::ops::RangeInclusive<i64>, f: fn(&mut gpui::App, i64)) -> Div {
    let go = |v: i64| -> Option<Act> { range.contains(&v).then(|| act(move |_, cx| f(cx, v))) };
    stepper(id, text, go(value + step), go(value - step), true)
}

fn switch_row(text: &'static str, tip: &'static str, on: bool, f: fn(&mut gpui::App, bool)) -> AnyElement {
    row(label(text, tip), small_toggle(SharedString::from(format!("t-{tip}")), on, move |v, _, cx| f(cx, v))).into_any_element()
}

fn hour(id: &'static str, value: i64, key: &'static str) -> AnyElement {
    popup(id, format!("{value:02}:00"), "Pick an hour", move || {
        (0..24)
            .map(|h| MenuItem::new(format!("{h:02}:00"), move |_, cx| app::set_critical_setting(cx, key, h)).checked(h == value))
            .collect()
    })
}

pub fn general(d: &Dash) -> AnyElement {
    let t = th();
    let g = &d.general;
    let s = settings_general::critical_state(&d.settings);
    let mut refresh = vec![switch_row("Enable auto refresh", "auto-refresh", g.auto_refresh, app::set_auto_refresh)];
    if g.auto_refresh {
        refresh.push(
            row(label("Interval", "refresh-interval"), steps("minutes", format!("{} min", g.minutes), g.minutes, 1, 1..=60, app::set_minutes))
                .into_any_element(),
        );
    }
    let zone = s.zone.clone();
    let critical = vec![
        row(
            label("Critical pace", "critical-pace"),
            steps("pace", format!("{}%", s.pace), s.pace, 5, 10..=100, |cx, v| app::set_critical_setting(cx, "pace", v)),
        )
        .into_any_element(),
        row(
            label("High critical pace", "high-critical-pace"),
            steps("high", format!("{}%", s.high_pace), s.high_pace, 5, s.pace..=100, |cx, v| app::set_critical_setting(cx, "high-pace", v)),
        )
        .into_any_element(),
        row(
            label("Quiet hours", "quiet-hours"),
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(hour("quiet-start", s.quiet_start, "quiet-start"))
                .child("to")
                .child(hour("quiet-end", s.quiet_end, "quiet-end")),
        )
        .into_any_element(),
        row(
            label("Time zone", "time-zone"),
            popup("zone", s.zone, "Pick a time zone", move || {
                claude_dashboard_core::critical::time_zone_names()
                    .into_iter()
                    .map(|z| MenuItem::new(z, move |_, cx| app::set_critical_zone(cx, z)).checked(z == zone))
                    .collect()
            }),
        )
        .into_any_element(),
    ];
    let mut startup = vec![switch_row("Open at login", "launch-at-login", g.launch, app::set_launch)];
    if let Some(e) = &d.launch_error {
        startup.push(caption(e.clone()).py(px(8.)).text_color(t.red).into_any_element());
    }
    let mut updates = vec![switch_row("Auto-update daily", "auto-update", g.auto_update, app::set_auto_update)];
    if let Some(v) = &d.update_latest {
        updates.push(row("Latest version", div().text_color(t.secondary).child(format!("v{v}"))).into_any_element());
    }
    let status = updater::status_text(&d.update);
    if !status.is_empty() {
        let c = [t.secondary, t.green, t.red][updater::status_kind(&d.update).clamp(0, 2) as usize];
        updates.push(row("Status", div().text_color(c).child(status)).into_any_element());
    }
    let busy = d.update_busy();
    updates.push(
        row(
            div(),
            Btn::new("check", if busy { "Working\u{2026}" } else { "Check for Updates" })
                .disabled(busy || !d.installed)
                .tip(if d.installed {
                    "Check GitHub for a newer version and install it"
                } else {
                    "Updates only run in installed builds"
                })
                .click(|_, cx| app::check_updates(cx)),
        )
        .into_any_element(),
    );
    form(
        d,
        "General",
        vec![
            block(None, vec![about().into_any_element()], None),
            block(
                Some("Startup"),
                startup,
                None,
            ),
            block(Some("Auto Refresh"), refresh, None),
            block(
                Some("Display"),
                vec![switch_row("Show burn-rate animals", "show-burn-animals", d.show_animals, app::set_show_animals)],
                None,
            ),
            block(
                Some("Auto Ping"),
                vec![switch_row("Ping when a usage window is not running", "auto-ping", g.auto_ping, app::set_auto_ping)],
                Some("Starts a new window for every active account whose 5h or 7d window is not running. Each ping sends one short message from that account."),
            ),
            block(
                Some("Auto Switch"),
                vec![row(
                    div().text_color(t.secondary).child("Auto Switch is set per profile. Open a profile to change it."),
                    div(),
                )
                .into_any_element()],
                None,
            ),
            block(
                Some("Claude Desktop"),
                vec![
                    switch_row("Switch Claude Desktop with Switch", "switch-desktop", g.desktop_switch, app::set_desktop_switch),
                    switch_row("Let auto switch move Desktop when it is closed", "auto-switch-desktop", g.desktop_auto, app::set_desktop_auto),
                ],
                Some("Both are off by default. Auto switch never quits a running Claude Desktop."),
            ),
            block(
                Some("Critical Accounts"),
                critical,
                Some("Marks accounts whose weekly quota will go unused, and lets auto switch move Claude Code to them when their 5h window is free."),
            ),
            block(
                Some("Updates"),
                updates,
                g.auto_update.then_some("Checks GitHub once a day and installs new releases automatically."),
            ),
            block(
                None,
                vec![row(
                    div(),
                    Btn::new("reset", "Reset All Settings\u{2026}")
                        .destructive()
                        .tip("Restore every setting on this page to its default")
                        .click(|_, cx| {
                            confirm(
                                cx,
                                "Reset all settings to their defaults?",
                                "Open at login, auto refresh, Auto Ping, Claude Desktop, Auto Switch, Critical Accounts and Updates go back to their defaults.",
                                "Reset All Settings",
                                act(|_, _| app::reset_all_settings()),
                            )
                        }),
                )
                .into_any_element()],
                Some("Accounts, the home account and logs are kept."),
            ),
        ],
    )
}
