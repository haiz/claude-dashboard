//! The sidebar (macOS `SidebarView`): Usage, Profiles, Accounts, Tools, Settings.

use gpui::{div, prelude::*, px, Div, FontWeight, Hsla, SharedString, Stateful, Window, WindowControlArea};

use super::kit::{avatar, icon, tile, tip, Btn};
use super::profile::default_badge;
use super::theme::{avatar_tint, col, th};
use crate::app::{go_from_sidebar, with, Dash, Pane};
use crate::{profile_actions, profiles, wizard};

pub fn toggle_button() -> Btn {
    Btn::new("sidebar-toggle", "").icon("sidebar").plain().pad(7., 6.).text_size(16.).tip("Show or hide the sidebar").click(|_, cx| {
        with(cx, |d, _| d.ui.sidebar_hidden = !d.ui.sidebar_hidden)
    })
}

fn heading(title: &'static str, add: Option<(&'static str, super::kit::Act)>) -> Div {
    div()
        .h(px(28.))
        .mt(px(6.))
        .pl(px(14.))
        .pr(px(12.))
        .flex()
        .items_center()
        .justify_between()
        .text_size(px(11.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(th().tertiary)
        .child(title)
        .children(add.map(|(tip, a)| Btn::new(title, "").icon("plus").plain().pad(3., 3.).text_size(12.).color(th().secondary).tip(tip).on(a)))
}

/// One row: the selected one is accent coloured while the window is active.
fn item(id: impl Into<SharedString>, on: bool, active: bool, pane: Pane) -> Stateful<Div> {
    let t = th();
    div()
        .id(id.into())
        .h(px(32.))
        .mx(px(10.))
        .px(px(6.))
        .flex()
        .items_center()
        .gap(px(8.))
        .rounded(px(7.))
        .when(on && active, |d| d.bg(t.accent).text_color(gpui::white()))
        .when(on && !active, |d| d.bg(t.primary.opacity(0.13)))
        .when(on, |d| d.font_weight(FontWeight::SEMIBOLD))
        .on_click(move |_, _, cx| go_from_sidebar(cx, pane.clone()))
}

pub fn sidebar(d: &Dash, window: &Window) -> Div {
    let t = th();
    let active = window.is_window_active();
    let fixed = |title: &'static str, name: &'static str, c: Hsla, pane: Pane| {
        item(title.to_string() + "-row", d.pane == pane, active, pane).child(tile(name, c, 20.)).child(title)
    };
    let mut list = div()
        .id("sidebar-list")
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .pb(px(12.))
        .child(heading("Usage", None).mt_0())
        .child(fixed("Dashboard", "grid", t.blue, Pane::Dashboard))
        .child(fixed("Overview", "overview", t.orange, Pane::Overview))
        .child(heading("Profiles", Some(("Add Profile", super::kit::act(|_, cx| profile_actions::open_add(cx))))));
    let c = profiles::get();
    let selected = c.store().selected_id();
    for p in c.store().profiles() {
        let pane = Pane::Profile(p.id.clone());
        let on = d.pane == pane;
        list = list.child(
            item(format!("profile-{}", p.id), on, active, pane)
                .child(tile("terminal", t.purple, 20.))
                .child(div().min_w_0().truncate().child(p.name.clone()))
                .when(p.is_default(), |r| r.child(default_badge(on && active)))
                .child(div().flex_1())
                .when(p.id == selected, |r| {
                    r.child(div().id("profile-star").child(icon("star-fill", 11., t.yellow)).tooltip(tip("Selected profile")))
                }),
        );
    }
    list = list.child(heading("Accounts", Some(("Add Account", super::kit::act(|_, cx| wizard::open(cx))))));
    for row in c.rows_members_first(&d.rows) {
        let r = d.ui_row(&row);
        let dimmed = c.is_in_no_profile(&r.id);
        let on = d.pane == Pane::Account(r.id.clone());
        let row = item(format!("acc-{}", r.id), on, active, Pane::Account(r.id.clone()))
            .child(avatar(&r.initial, avatar_tint(r.avatar), 20.))
            .child(div().flex_1().min_w_0().when(dimmed && !(on && active), |x| x.text_color(t.secondary)).text_ellipsis_middle().whitespace_nowrap().overflow_hidden().child(r.name.clone()));
        list = list.child(if r.expired {
            row.child(icon("warn", 13., t.orange))
        } else if let Some(p) = r.sidebar_percent {
            row.child(div().flex_none().text_color(col(r.sidebar_color)).child(format!("{}%", p as i64)))
        } else {
            row
        });
    }
    list = list
        .child(heading("Tools", None))
        .child(fixed("Ping Log", "radio", t.indigo, Pane::PingLog))
        .child(fixed("Switch Log", "swap", t.pink, Pane::SwitchLog))
        .child(fixed("Help", "qmark", t.green, Pane::Help))
        .child(heading("Settings", None))
        .child(fixed("Profiles", "profiles", t.purple, Pane::Profiles))
        .child(fixed("Accounts", "users", t.teal, Pane::Accounts))
        .child(fixed("General", "gear", t.gray, Pane::General));
    div()
        .w(px(d.ui.sidebar_width))
        .h_full()
        .flex_none()
        .flex()
        .flex_col()
        .bg(t.sidebar)
        .child(
            div()
                .h(px(46.))
                .flex_none()
                .pr(px(8.))
                .flex()
                .items_center()
                .justify_end()
                .window_control_area(WindowControlArea::Drag)
                .child(toggle_button()),
        )
        .child(list)
}
