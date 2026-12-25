//! Dashboard pane: the account card grid, the X button and the empty state.

use std::rc::Rc;

use claude_dashboard_core::format::local_offset_at;
use claude_dashboard_core::profiles::DEFAULT_PROFILE_ID;
use claude_dashboard_core::rows::DisplayRow;
use gpui::{div, prelude::*, px, AnyElement, Div, FontWeight, Stateful, Window};

use super::card::{card, CardOpts, Switch};
use super::kit::{act, icon, Btn, MenuItem};
use super::root::{pane_header, refresh_button, scroller};
use super::theme::th;
use crate::app::{self, with, Dash};
use crate::{profile_actions as actions, profiles, ratio, wizard};

/// Where a card is drawn: the general dashboard shows every profile, the others one.
#[derive(Clone, Copy)]
pub enum Place<'a> {
    Dashboard,
    ProfilePage(&'a str),
    Flyout(&'a str),
}

/// One account's card with everything it can do in `place`.
pub fn account_card(d: &Dash, row: &DisplayRow, place: Place) -> Stateful<Div> {
    let r = d.ui_row(row);
    let (name, profile_id) = match place {
        Place::Dashboard => ("dash", None),
        Place::ProfilePage(p) => ("prof", Some(p)),
        Place::Flyout(p) => ("fly", Some(p)),
    };
    let on_page = matches!(place, Place::ProfilePage(_));
    let compact = matches!(place, Place::Flyout(_));
    let info = profiles::card_info(row, profile_id);
    let id = r.id.clone();
    // The bolt and the exclusion are the place's profile's, Default's on the dashboard.
    let own = profile_id.unwrap_or(DEFAULT_PROFILE_ID).to_string();
    let on = |profile_id: &str, f: fn(&mut gpui::App, &str, &str)| {
        let (id, profile_id) = (id.clone(), profile_id.to_string());
        act(move |_, cx| f(cx, &id, &profile_id))
    };
    let request: fn(&mut gpui::App, &str, &str) = |cx, id, p| app::cc_request(cx, id.into(), p.into());

    let (pin_id, pinned) = (id.clone(), r.pinned);
    let mut menu = vec![MenuItem::new(if pinned { "Unpin" } else { "Pin to Top" }, move |_, cx| {
        app::toggle_pin(cx, pin_id.clone(), !pinned)
    })
    .icon(if pinned { "pin-off" } else { "pin" })];
    let excluded = info.is_excluded;
    let toggle_excluded = {
        let (id, own) = (id.clone(), own.clone());
        act(move |_, cx| actions::set_excluded(cx, &id, !excluded, &own))
    };
    if on_page {
        let (exclude, id, own) = (toggle_excluded.clone(), id.clone(), own.clone());
        menu.push(
            MenuItem::new("Exclude from Auto Switch", move |w, cx| exclude(w, cx))
                .checked(excluded)
                .tip("Auto Switch never moves Claude Code in this profile to this account; a manual Switch still can"),
        );
        menu.push(MenuItem::separator());
        menu.push(
            MenuItem::new("Remove from profile", move |_, cx| actions::remove_account(cx, id.clone(), own.clone()))
                .icon("minus-circle")
                .destructive()
                .tip("Take this account out of this profile; its login copy here is deleted"),
        );
    }

    let (chart_id, resync_id) = (id.clone(), id.clone());
    let opts = CardOpts {
        place: name,
        compact,
        active_names: info.chips,
        dot: info.active,
        no_profile: info.in_no_profile,
        login_warning: info.login_warning.map(|w| (w, on(&info.profile_id, app::ask_login))),
        excluded: if on_page {
            excluded.then(|| {
                ("Excluded from Auto Switch in this profile. Click to include it again".to_string(), Some(toggle_excluded))
            })
        } else {
            info.excluded_note.map(|n| (n, None))
        },
        home: info.home.map(|ticked| (ticked, on(&own, actions::toggle_home))),
        switch: if !info.targets.is_empty() {
            let items = info.targets.iter().map(|t| {
                let (id, profile_id) = (id.clone(), t.profile_id.clone());
                MenuItem::new(t.menu_label(), move |_, cx| app::cc_request(cx, id.clone(), profile_id.clone()))
                    .tip(t.availability.help().unwrap_or_default())
            });
            Switch::Menu(items.collect())
        } else {
            info.switch_help.map_or(Switch::None, |tip| Switch::Button { tip, act: on(&info.profile_id, request) })
        },
        switching: d.flow.switching(),
        more: on_page,
        menu,
        on_chart: Rc::new(move |code, _, cx| {
            let id = chart_id.clone();
            if compact {
                super::shell::from_flyout(cx, |cx| app::open_account(cx, &id, code));
            } else {
                app::open_account(cx, &id, code);
            }
        }),
        on_resync: act(move |_, _| app::resync_account(resync_id.clone())),
        hovered: d.ui.hovered_gauge.clone(),
    };
    card(&r, opts)
}

/// macOS `GridItem(.adaptive(minimum: 420, maximum: 480), spacing: 12)`: column width for `w`.
pub fn column_width(w: f32) -> f32 {
    let n = ((w + 12.) / 432.).floor().max(1.);
    ((w - 12. * (n - 1.)) / n).min(480.)
}

/// Width of a pane's content between its 20 px margins.
pub fn content_width(d: &Dash, window: &Window) -> f32 {
    let side = if d.ui.sidebar_hidden { 0. } else { d.ui.sidebar_width };
    f32::from(window.viewport_size().width) - side - 40.
}

pub fn grid(width: f32, cards: Vec<AnyElement>) -> Div {
    let w = column_width(width);
    div().flex().flex_wrap().items_start().gap(px(12.)).children(cards.into_iter().map(|c| div().w(px(w)).child(c)))
}

fn x_button(d: &Dash) -> AnyElement {
    let v = ratio::current();
    let default = v.is_default();
    let _ = d;
    Btn::new("ratio", ratio::label(&v))
        .color(if default { th().secondary } else { th().text })
        .tip(ratio::help(&v, v.updated_unix.map_or(0., local_offset_at)))
        .click(|w, cx| {
            let at = w.mouse_position();
            with(cx, |d, _| {
                d.ratio.open = !d.ratio.open;
                d.ratio.range = 0;
                d.ui.ratio_at = at;
            });
            app::load_ratio(cx);
        })
        .into_any_element()
}

fn empty() -> Div {
    let t = th();
    div()
        .flex_1()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(16.))
        .child(icon("user-plus", 48., t.secondary))
        .child(div().text_size(px(15.)).font_weight(FontWeight::BOLD).child("No Accounts"))
        .child(div().text_color(t.secondary).child("Sync your Claude accounts from your browser to get started."))
        .child(
            Btn::new("add-first", "Add Account")
                .prominent()
                .tip("Add a Claude account from your browser or a pasted session key")
                .click(|_, cx| wizard::open(cx)),
        )
}

pub fn pane(d: &Dash, window: &Window) -> AnyElement {
    let mut buttons = vec![x_button(d)];
    if !d.rows.is_empty() {
        buttons.push(refresh_button(d, "Refresh usage for all accounts", app::refresh_all));
    }
    let col = div().size_full().flex().flex_col().child(pane_header("Dashboard", buttons));
    if d.rows.is_empty() {
        return if d.candidates_seen { col.child(empty()) } else { col }.into_any_element();
    }
    let rows = profiles::get().rows_members_first(&d.rows);
    let cards = rows.iter().map(|r| account_card(d, r, Place::Dashboard).into_any_element()).collect();
    col.child(
        scroller("cards", &d.ui.cards_scroll).child(div().px(px(20.)).pb(px(20.)).child(grid(content_width(d, window), cards))),
    )
    .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::column_width;

    #[test]
    fn the_grid_matches_swiftui_adaptive_columns() {
        assert_eq!(column_width(930.), 459.);
        assert_eq!(column_width(630.), 480., "one column never stretches past 480");
        assert_eq!(column_width(1296.), 424.);
    }
}
