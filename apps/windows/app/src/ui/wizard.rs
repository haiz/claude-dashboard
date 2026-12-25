//! The Add Account sheet (macOS `SetupView`, `PasteKeyView`) with the Windows extension tab.

use gpui::{div, prelude::*, px, AnyElement, Div, FontWeight, SharedString};

use super::card::plan_badge;
use super::chart::segmented;
use super::kit::{act, checkbox, hline, icon, modal, sheet, spinner, Btn, MenuItem};
use super::logs::popup;
use super::theme::{th, MONO};
use crate::app::Dash;
use crate::ext_install::ExtState;
use crate::setup;
use crate::wizard::{self as w, Tab, Wizard};

const TABS: [Tab; 3] = [Tab::Extension, Tab::Scan, Tab::Paste];

fn note(text: impl Into<SharedString>) -> Div {
    div().text_size(px(11.)).line_height(px(15.)).text_color(th().secondary).child(text.into())
}

fn extension(z: &Wizard) -> Div {
    let t = th();
    let mut list = div()
        .id("ext-rows")
        .flex_1()
        .min_h(px(90.))
        .overflow_y_scroll()
        .rounded(px(8.))
        .bg(t.card)
        .border_1()
        .border_color(t.box_border)
        .px(px(10.));
    if z.ext_rows.is_empty() {
        list = list.child(div().py(px(14.)).child(note(
            "No Chrome, Edge or Brave profile found. In Arc, install Claude Dashboard Sync from the Chrome Web Store.",
        )));
    }
    for (i, r) in z.ext_rows.iter().enumerate() {
        let (state, c, button, tip) = match r.state {
            ExtState::Installed => ("Installed", t.green, "Open claude.ai", "Open claude.ai in this profile; the extension sends its key"),
            ExtState::TurnedOff => {
                ("Turned off", t.orange, "Turn on", "Open a page in this profile that shows how to turn the extension back on")
            }
            ExtState::NotInstalled if z.unpacked_path.is_empty() => {
                ("Not installed", t.secondary, "Install", "Open the extension's store page in this profile")
            }
            ExtState::NotInstalled => {
                ("Not installed", t.secondary, "Install", "Open a page in this profile that walks through loading the extension")
            }
        };
        if i > 0 {
            list = list.child(hline());
        }
        list = list.child(
            div()
                .py(px(7.))
                .flex()
                .items_center()
                .gap(px(8.))
                .child(icon("globe", 15., t.secondary))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(div().truncate().child(r.label.clone()))
                        .when(!r.detail.is_empty(), |d| d.child(note(r.detail.clone()))),
                )
                .child(div().text_size(px(11.)).text_color(c).child(state))
                .child(Btn::new(("ext", i), button).small().tip(tip).click(move |_, cx| w::ext_action(cx, i))),
        );
    }
    div()
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .gap(px(10.))
        .child(note(
            "Recommended. Install the extension in each Browser profile you use Claude in. It keeps that profile's session key in sync, including profiles the scan cannot read.",
        ))
        .child(list)
        .when(!z.unpacked_path.is_empty(), |d| {
            let path = z.unpacked_path.clone();
            d.child(note(
                "Until the store listing is live, Install opens a setup page in that profile: open the extensions page, turn on Developer mode, choose Load unpacked and paste this folder.",
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(div().flex_1().min_w_0().truncate().font_family(MONO).text_size(px(10.)).text_color(t.secondary).child(path.clone()))
                    .child(Btn::new("copy-path", "Copy").icon("copy").small().tip("Copy the folder path").click(move |_, cx| {
                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(path.clone()))
                    })),
            )
        })
        .when(!z.ext_message.is_empty(), |d| d.child(note(z.ext_message.clone()).text_color(t.red)))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(if z.ext_done { icon("check", 13., t.green).into_any_element() } else { spinner("ext-wait", 13.).into_any_element() })
                .child(note(z.ext_status.clone()).when(z.ext_done, |d| d.text_color(t.green))),
        )
}

fn chooser(z: &Wizard) -> Div {
    let t = th();
    div()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(12.))
        .child(div().font_weight(FontWeight::BOLD).child("Choose the browser where you're signed in to Claude"))
        .child(note("We'll only read cookies from the browser you pick."))
        .child(div().w(px(320.)).pt(px(4.)).flex().flex_col().gap(px(8.)).children(z.browsers.iter().enumerate().map(|(i, b)| {
            div()
                .id(("browser", i))
                .px(px(14.))
                .py(px(10.))
                .flex()
                .items_center()
                .gap(px(10.))
                .rounded(px(8.))
                .bg(t.primary.opacity(0.06))
                .hover(|s| s.bg(th().primary.opacity(0.12)))
                .child(icon("globe", 15., t.secondary))
                .child(div().flex_1().child(b.display_name()))
                .child(icon("chev-right", 12., t.tertiary))
                .tooltip(super::kit::tip(format!("Scan {} profiles for Claude sessions", b.display_name())))
                .on_click(move |_, _, cx| w::choose_browser(cx, i))
        })))
}

fn scan(z: &Wizard) -> Div {
    let t = th();
    let col = div().flex_1().min_h_0().flex().flex_col().gap(px(14.));
    if z.choosing {
        return col.child(chooser(z));
    }
    let picked = z.browsers.get(z.browser);
    let name = picked.map(|b| b.display_name().to_string()).unwrap_or_default();
    let mut col = col;
    if !z.browsers.is_empty() {
        let (names, on): (Vec<String>, usize) = (z.browsers.iter().map(|b| b.display_name().to_string()).collect(), z.browser);
        col = col.child(div().flex().items_center().justify_center().gap(px(8.)).child("Browser").child(popup(
            "scan-browser",
            name.clone(),
            "Scan browser",
            move || {
                names
                    .iter()
                    .enumerate()
                    .map(|(i, n)| MenuItem::new(n.clone(), move |_, cx| w::choose_browser(cx, i)).checked(i == on))
                    .collect()
            },
        )));
    }
    let centered = || div().flex_1().flex().flex_col().items_center().justify_center().gap(px(8.)).text_center();
    if z.scanning {
        return col.child(
            centered().child(spinner("scan", 22.)).child(note(format!("Scanning {name} profiles and detecting accounts..."))),
        );
    }
    if z.found.is_empty() {
        let text = match picked {
            Some(b) if z.scan_message.is_empty() => setup::no_sessions_message(b),
            _ => z.scan_message.clone(),
        };
        return col.child(
            centered()
                .child(icon("warn-outline", 26., t.orange))
                .child(div().max_w(px(420.)).text_color(t.secondary).children(text.lines().map(|l| div().child(l.to_string()))))
                .child(div().pt(px(8.)).child(Btn::new("retry", "Retry Scan").tip("Scan the Browser profiles again").click(|_, cx| w::scan(cx)))),
        );
    }
    col.child(
        div()
            .id("found")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .rounded(px(8.))
            .bg(t.field)
            .border_1()
            .border_color(t.box_border)
            .px(px(12.))
            .children(z.found.iter().enumerate().map(|(i, (a, on))| {
                div()
                    .py(px(8.))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(checkbox(("found", i), "", *on, !z.adding, move |_, _, cx| w::toggle_found(cx, i)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.))
                                    .child(div().font_weight(FontWeight::BOLD).child(a.name.clone()))
                                    .children(a.plan.as_ref().map(|p| plan_badge(crate::model::plan_str(p)).font_weight(FontWeight::NORMAL))),
                            )
                            .child(div().text_size(px(10.)).text_color(t.tertiary).child(a.detail())),
                    )
            })),
    )
    .when(!z.scan_message.is_empty(), |d| d.child(note(z.scan_message.clone())))
}

fn paste(d: &Dash, z: &Wizard) -> Div {
    let t = th();
    div()
        .flex_1()
        .flex()
        .flex_col()
        .gap(px(14.))
        .child(div().font_weight(FontWeight::BOLD).child("Paste a session key"))
        .child(note(
            "Open claude.ai in your browser, copy the value of the sessionKey cookie, and paste it here. Use this when the app cannot read the cookie from the browser itself.",
        ))
        .child(d.ui.key_input.clone())
        .when(!z.paste_message.is_empty(), |d| {
            d.child(note(z.paste_message.clone()).text_color(if z.paste_ok { t.secondary } else { t.red }))
        })
}

pub fn layer(d: &Dash, cx: &gpui::App) -> Option<AnyElement> {
    let z = d.wizard.as_ref()?;
    let on = TABS.iter().position(|t| *t == z.tab).unwrap_or(0);
    let names = ["Extension".into(), "Scan".into(), "Paste a key".into()];
    let ok = match z.tab {
        Tab::Extension => None,
        Tab::Scan if z.found.is_empty() => None,
        Tab::Scan => Some(
            Btn::new("add-selected", if z.adding { "Adding\u{2026}" } else { "Add Selected" })
                .prominent()
                .disabled(z.adding || !z.found.iter().any(|f| f.1))
                .tip("Add the checked accounts to the dashboard")
                .click(|_, cx| w::add_selected(cx)),
        ),
        Tab::Paste => Some(
            Btn::new("add-key", if z.pasting { "Checking\u{2026}" } else { "Add" })
                .prominent()
                .disabled(z.pasting || d.ui.key_input.read(cx).text().trim().is_empty())
                .tip("Check the key with claude.ai and add its account")
                .click(|_, cx| w::paste_add(cx)),
        ),
    };
    let done = z.ext_done && z.tab == Tab::Extension || z.paste_hold && z.tab == Tab::Paste;
    let body = match z.tab {
        Tab::Extension => extension(z),
        Tab::Scan => scan(z),
        Tab::Paste => paste(d, z),
    };
    let checklist = super::profile_sheets::checklist(&z.profiles);
    Some(modal(
        sheet(520.)
            .h(px(if checklist.is_some() { 540. } else { 450. }))
            .p(px(24.))
            .gap(px(14.))
            .child(div().text_center().text_size(px(17.)).line_height(px(22.)).font_weight(FontWeight::BOLD).child("Add Account"))
            .child(div().flex().justify_center().child(segmented("wizard-tab", &names, on, Some(330.), true, |i, _, cx| w::select_tab(cx, TABS[i]))))
            .child(body)
            .children(checklist)
            .child(
                div()
                    .flex()
                    .justify_between()
                    .child(
                        Btn::new("close", if done { "Done" } else { "Cancel" })
                            .tip(if done { "Close this window" } else { "Close without adding accounts" })
                            .on(act(|_, cx| w::close(cx))),
                    )
                    .children(ok),
            ),
    ))
}
