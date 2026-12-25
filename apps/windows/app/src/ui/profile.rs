//! A Claude Code profile's page (macOS `ProfilePane`), Settings > Profiles, and the bits other
//! views share: the Default badge, the login warnings' text and button.

use claude_dashboard_core::config_dir::launch_line;
use claude_dashboard_core::profiles::warning::{LoginButton, ProfileWarning};
use claude_dashboard_core::profiles::{scanner, Profile};
use claude_dashboard_core::settings::{AUTO_SWITCH_FIVE_HOUR_RANGE, AUTO_SWITCH_SEVEN_DAY_RANGE};
use gpui::{
    div, prelude::*, px, AnyElement, Div, Focusable, FontWeight, HighlightStyle, InteractiveText, SharedString, StyledText, Window,
};

use super::account::{pane_section, stack};
use super::dashboard::{account_card, content_width, grid, Place};
use super::kit::{caption, icon, row, stepper, tip, toggle, Btn};
use super::root::{pane_header, refresh_button, scroller};
use super::settings::{block, form_with, label};
use super::theme::{th, MONO};
use crate::app::{self, Dash};
use crate::{profile_actions as actions, profiles};

/// The small "Default" capsule.
/// `selected`: on the sidebar's highlighted row.
pub fn default_badge(selected: bool) -> Div {
    let t = th();
    let (fg, bg) = if selected { (gpui::white(), gpui::white().opacity(0.2)) } else { (t.text, t.secondary.opacity(0.18)) };
    super::kit::capsule("Default", fg, bg)
}

/// A warning's text; the emails in it open their Sign In prompt.
pub fn warning_text(place: &str, w: &ProfileWarning, profile_id: &str) -> InteractiveText {
    let mut text = String::new();
    let (mut ranges, mut ids) = (Vec::new(), Vec::new());
    for (part, account) in w.linked_message() {
        let from = text.len();
        text.push_str(&profiles::shown(&part));
        if let Some(id) = account {
            ranges.push(from..text.len());
            ids.push(id);
        }
    }
    let link = HighlightStyle { color: Some(th().accent), ..Default::default() };
    let styled = StyledText::new(text.clone()).with_highlights(ranges.iter().cloned().map(|r| (r, link)));
    let profile_id = profile_id.to_string();
    let id: SharedString = format!("{place}-warning-{text}").into();
    InteractiveText::new(id, styled).on_click(ranges, move |i, _, cx| app::ask_login(cx, &ids[i], &profile_id))
}

/// Renew Login beside a warning that a saved login is about to expire.
pub fn renew_button(place: &str, w: &ProfileWarning, profile_id: &str, switching: bool) -> Option<Btn> {
    let ProfileWarning::LoginExpiring { member, is_active: false, .. } = w else { return None };
    Some(login_button(place, LoginButton::Renew, &member.account_id, profile_id, switching))
}

pub fn login_button(place: &str, kind: LoginButton, id: &str, profile_id: &str, switching: bool) -> Btn {
    let (id, profile_id) = (id.to_string(), profile_id.to_string());
    Btn::new(SharedString::from(format!("{place}-login-{id}")), kind.label())
        .icon("key")
        .disabled(switching)
        .tip(kind.help())
        .click(move |_, cx| app::renew_login(cx, id.clone(), profile_id.clone()))
}

fn add_button(d: &Dash, p: &Profile, id: &'static str) -> Btn {
    let none = d.addable_accounts(p).is_empty();
    let profile_id = p.id.clone();
    Btn::new(id, "Add Account")
        .disabled(none)
        .tip(if none { "Every account is already in this profile" } else { "Add accounts to this profile" })
        .click(move |_, cx| actions::open_add_accounts(cx, &profile_id))
}

fn launch(d: &Dash, p: &Profile) -> Div {
    let line = launch_line(p.config_dir.as_deref());
    let copy = line.clone();
    pane_section(
        Some("Launch"),
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(div().flex_1().min_w_0().font_family(MONO).text_size(px(12.)).child(line))
                    .child(
                        Btn::new("copy-launch", if d.profiles.copied { "Copied" } else { "Copy" })
                            .tip("Copy the launch line")
                            .click(move |_, cx| actions::copy_launch_line(cx, copy.clone())),
                    ),
            )
            .child(caption(if p.is_default() {
                "Run this in a terminal to start Claude Code with the default config folder, ~\\.claude."
            } else {
                "Run this in a terminal to start Claude Code in this profile's folder."
            }).text_size(px(10.))),
    )
}

fn warnings(d: &Dash, p: &Profile) -> Option<Div> {
    let all = profiles::get().profile_warnings(&p.id, &d.rows, app::unix_now());
    if all.is_empty() {
        return None;
    }
    let t = th();
    let rows = all.into_iter().enumerate().map(|(i, w)| {
        let add = match &w {
            ProfileWarning::ActiveNotMember { known_account_id: Some(id), .. } => {
                let (id, profile_id) = (id.clone(), p.id.clone());
                Some(
                    Btn::new(("add-active", i), "Add to profile")
                        .tip("Make this account a member of the profile")
                        .click(move |_, cx| actions::add_accounts(cx, std::slice::from_ref(&id), &profile_id)),
                )
            }
            _ => None,
        };
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(icon("warn", 14., t.orange))
            .child(div().flex_1().min_w_0().child(warning_text("page", &w, &p.id)))
            .children(add)
            .children(renew_button("page", &w, &p.id, d.flow.switching()))
    });
    Some(
        div()
            .p(px(12.))
            .flex()
            .flex_col()
            .gap(px(8.))
            .rounded(px(10.))
            .bg(t.orange.opacity(0.1))
            .children(rows.collect::<Vec<_>>()),
    )
}

fn cards(d: &Dash, p: &Profile, members: &[claude_dashboard_core::rows::DisplayRow], window: &Window) -> Div {
    if members.is_empty() {
        return div()
            .py(px(30.))
            .flex()
            .flex_col()
            .items_center()
            .gap(px(10.))
            .child(div().text_size(px(15.)).font_weight(FontWeight::BOLD).child("No accounts in this profile"))
            .child(div().text_color(th().secondary).child("Add accounts to switch Claude Code between them here."))
            .child(add_button(d, p, "add-empty"));
    }
    let cards = members.iter().map(|r| account_card(d, r, Place::ProfilePage(&p.id)).into_any_element()).collect();
    grid(content_width(d, window), cards)
}

fn auto_switch(p: &Profile) -> Div {
    let s = &p.auto_switch;
    let steps = |id: &'static str, v: i64, range: std::ops::RangeInclusive<i64>, set: fn(&mut gpui::App, &str, i64)| {
        let go = |to: i64| {
            let profile_id = p.id.clone();
            range.contains(&to).then(|| super::kit::act(move |_, cx| set(cx, &profile_id, to)))
        };
        stepper(id, format!("{v}%"), go(v + 1), go(v - 1), false)
    };
    let switch = |id: &'static str, on: bool, set: fn(&mut gpui::App, &str, bool)| {
        let profile_id = p.id.clone();
        toggle(id, on, true, move |v, _, cx| set(cx, &profile_id, v))
    };
    let line = |text: &'static str, tip_id: &'static str, control: AnyElement| {
        div().flex().items_center().justify_between().child(label(text, tip_id)).child(control).into_any_element()
    };
    let rows = vec![
        line("Enable auto switch", "auto-switch", switch("p-on", s.is_enabled, actions::set_auto_switch).into_any_element()),
        line(
            "Switch at 5h usage",
            "five-hour-threshold",
            steps("p-five", s.five_hour_threshold, AUTO_SWITCH_FIVE_HOUR_RANGE, actions::set_five_hour).into_any_element(),
        ),
        line(
            "Switch at 7d usage",
            "seven-day-threshold",
            steps("p-seven", s.seven_day_threshold, AUTO_SWITCH_SEVEN_DAY_RANGE, actions::set_seven_day).into_any_element(),
        ),
        line(
            "Show toggle in the tray flyout",
            "menu-bar-toggle",
            switch("p-widget", s.show_widget_toggle, actions::set_widget_toggle).into_any_element(),
        ),
    ];
    pane_section(
        Some("Auto Switch"),
        stack(rows, 10.).child(
            caption("Moves Claude Code in this profile only, between the accounts listed above. Tick a card's bolt for its home account; use its menu to exclude an account.")
                .text_size(px(10.)),
        ),
    )
}

pub fn pane(d: &Dash, id: &str, window: &Window) -> AnyElement {
    let c = profiles::get();
    let Some(p) = c.store().profile(id) else { return div().child(pane_header("", vec![])).into_any_element() };
    let t = th();
    let members = c.member_rows(&p.id, &d.rows, app::unix_now());
    let mut buttons: Vec<AnyElement> = Vec::new();
    if p.is_default() {
        buttons.push(default_badge(false).into_any_element());
    }
    buttons.push(if c.store().selected_id() == p.id {
        div()
            .id("selected")
            .flex()
            .items_center()
            .gap(px(5.))
            .text_color(t.yellow)
            .child(icon("star-fill", 13., t.yellow))
            .child("Selected")
            .tooltip(tip("This profile's usage is shown in the tray"))
            .into_any_element()
    } else {
        let id = p.id.clone();
        Btn::new("select", "Set as Selected")
            .icon("star")
            .tip("Show this profile's usage in the tray")
            .click(move |_, cx| actions::select(cx, &id))
            .into_any_element()
    });
    buttons.push(add_button(d, &p, "add-accounts").icon("plus").into_any_element());
    if !members.is_empty() {
        let ids: Vec<String> = members.iter().map(|r| r.account_id.clone()).collect();
        buttons.push(refresh_button(d, "Refresh usage for this profile's accounts", move |cx| {
            app::refresh_accounts(cx, ids.clone())
        }));
    }
    let overview_id = p.id.clone();
    buttons.push(
        Btn::new("to-overview", "Overview")
            .icon("overview")
            .tip("Show this profile's accounts on the Overview chart")
            .click(move |_, cx| actions::show_on_overview(cx, &overview_id))
            .into_any_element(),
    );
    let body = div()
        .flex()
        .flex_col()
        .gap(px(16.))
        .px(px(20.))
        .pb(px(20.))
        .child(launch(d, &p))
        .children(warnings(d, &p))
        .child(cards(d, &p, &members, window))
        .child(auto_switch(&p));
    div()
        .size_full()
        .flex()
        .flex_col()
        .child(pane_header(p.name.clone(), buttons))
        .child(scroller("profile", &d.ui.profile_scroll).child(body))
        .into_any_element()
}

// ---- Settings > Profiles ----

fn profile_row(d: &Dash, p: Profile, selected: &str) -> AnyElement {
    let t = th();
    let renaming = d.profiles.renaming.as_ref() == Some(&p.id);
    let key = |s: &str| SharedString::from(format!("{s}-{}", p.id));
    let name = if renaming {
        div().w(px(240.)).child(d.ui.rename_input.clone())
    } else {
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .child(div().min_w_0().truncate().child(p.name.clone()))
            .when(p.is_default(), |x| x.child(default_badge(false).font_weight(FontWeight::NORMAL)))
    };
    let left = div().flex().flex_col().gap(px(2.)).child(name).child(
        div().text_size(px(10.)).line_height(px(13.)).text_color(t.secondary).truncate().child(profiles::short_path(&p)),
    );
    let star = if p.id == selected {
        div()
            .id("selected-star")
            .px(px(4.))
            .child(icon("star-fill", 14., t.yellow))
            .tooltip(tip("Selected profile: its usage is shown in the tray"))
            .into_any_element()
    } else {
        let id = p.id.clone();
        Btn::new(key("select"), "Select")
            .icon("star")
            .tip("Show this profile's usage in the tray")
            .click(move |_, cx| actions::select(cx, &id))
            .into_any_element()
    };
    let rename = if renaming {
        Btn::new(key("done"), "Done").tip("Save the new name").click(|_, cx| actions::commit_rename(cx))
    } else {
        let p = p.clone();
        Btn::new(key("rename"), "Rename").tip("Rename this profile").click(move |w, cx| {
            actions::start_rename(cx, &p);
            let input = app::dash().read(cx).ui.rename_input.clone();
            w.focus(&input.focus_handle(cx), cx);
        })
    };
    let default = p.is_default();
    let trash = Btn::new(key("delete"), "")
        .icon("trash")
        .plain()
        .pad(6., 4.)
        .text_size(14.)
        .color(if default { t.secondary } else { t.red })
        .disabled(default)
        .tip(if default { "The Default profile cannot be deleted" } else { "Delete this profile" })
        .click(move |_, cx| actions::ask_delete(cx, &p));
    row(left, div().flex().items_center().gap(px(10.)).child(star).child(rename).child(trash)).into_any_element()
}

fn folder_row(d: &Dash, i: usize, f: &scanner::FolderCandidate) -> AnyElement {
    let left = div()
        .flex()
        .flex_col()
        .gap(px(2.))
        .when(f.declined, |x| x.opacity(0.6))
        .child(scanner::profile_name(&f.path))
        .child(caption(profiles::short_folder(&f.path)).text_size(px(10.)));
    let (skip, add) = (f.path.clone(), f.path.clone());
    let right = div()
        .flex()
        .gap(px(8.))
        .when(!f.declined, |x| {
            x.child(
                Btn::new(("skip", i), "Not now")
                    .tip("Stop offering this folder automatically; it stays listed here")
                    .click(move |_, _| actions::decline_folder(&skip)),
            )
        })
        .child(
            Btn::new(("adopt", i), "Add")
                .disabled(d.profiles.importing.contains(&f.path))
                .tip("Add this folder as a profile")
                .click(move |_, cx| actions::import_folder(cx, add.clone())),
        );
    row(left, right).into_any_element()
}

pub fn settings(d: &Dash) -> AnyElement {
    let store = profiles::get().store();
    let selected = store.selected_id();
    let rows = store.profiles().into_iter().map(|p| profile_row(d, p, &selected)).collect();
    let mut out = vec![block(
        None,
        rows,
        Some("A profile is one Claude Code config folder (CLAUDE_CONFIG_DIR) with its own login and Auto Switch. The starred profile is the one the tray shows. Deleting a profile keeps its folder and its Claude Code login."),
    )];
    if !d.profiles.folders.is_empty() {
        let mut rows: Vec<AnyElement> = d.profiles.folders.iter().enumerate().map(|(i, f)| folder_row(d, i, f)).collect();
        if let Some(e) = &d.profiles.folder_error {
            rows.push(caption(e.clone()).py(px(8.)).text_color(th().red).into_any_element());
        }
        out.push(block(
            Some("Find existing folders"),
            rows,
            Some("These folders already hold a Claude Code login. Adding one only reads it; nothing is changed or copied."),
        ));
    }
    let add = Btn::new("add-profile", "Add Profile\u{2026}")
        .tip("Add a Claude Code config folder as a profile")
        .click(|_, cx| actions::open_add(cx));
    form_with(d, "Profiles", vec![add.into_any_element()], out)
}
