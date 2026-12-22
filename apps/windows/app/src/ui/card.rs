//! The account card (macOS `AccountCard`). Callers resolve every action into [`CardOpts`].

use gpui::{div, prelude::*, px, Div, FontWeight, MouseButton, SharedString, Stateful};

use super::gauge::{gauge_row, OnWindow};
use super::kit::{capsule, icon, Act, Btn, MenuItem};
use super::open_menu;
use super::theme::{th, FONT};
use crate::model::UiRow;

/// The card's Switch control.
pub enum Switch {
    None,
    Button { tip: String, act: Act },
    /// One item per profile.
    Menu(Vec<MenuItem>),
}

pub struct CardOpts {
    /// Unique prefix of the card's element ids.
    pub place: &'static str,
    pub compact: bool,
    /// Profiles whose Claude Code uses this account (general dashboard); replaces the dot.
    pub active_names: Vec<String>,
    pub dot: bool,
    pub no_profile: bool,
    /// Why Auto Switch cannot move here, and the click that signs in.
    pub login_warning: Option<(&'static str, Act)>,
    /// The `nosign` marker: its tooltip, and the click that includes the account again.
    pub excluded: Option<(String, Option<Act>)>,
    /// The home tick: ticked, and its click.
    pub home: Option<(bool, Act)>,
    pub switch: Switch,
    pub switching: bool,
    /// The "more" button (profile page).
    pub more: bool,
    /// The right-click menu, and what the "more" button opens.
    pub menu: Vec<MenuItem>,
    pub on_chart: OnWindow,
    pub on_resync: Act,
    pub hovered: Option<SharedString>,
}

/// macOS `AccountPlan.badgeColor`.
pub fn plan_color(plan: &str) -> gpui::Hsla {
    match plan {
        "Pro" => th().blue,
        "Max 20x" => th().orange,
        "Team" => th().teal,
        "Enterprise" => th().indigo,
        "Free" => th().gray,
        _ => th().purple,
    }
}

pub fn plan_badge(plan: &str) -> Div {
    capsule(plan.to_string(), th().text, plan_color(plan).opacity(if super::theme::is_dark() { 0.25 } else { 0.15 }))
}

pub fn dot(tooltip: &'static str) -> Stateful<Div> {
    div().id("cc-dot").size(px(8.)).flex_none().rounded_full().bg(th().green).tooltip(super::kit::tip(tooltip))
}

fn mark(id: String, name: &'static str, color: gpui::Hsla, tooltip: String, act: Option<Act>) -> gpui::AnyElement {
    match act {
        Some(a) => Btn::new(SharedString::from(id), "").icon(name).plain().pad(3., 2.).color(color).tip(tooltip).on(a).into_any_element(),
        None => div()
            .id(SharedString::from(id))
            .px(px(3.))
            .child(icon(name, 13., color))
            .tooltip(super::kit::tip(tooltip))
            .into_any_element(),
    }
}

pub fn card(r: &UiRow, o: CardOpts) -> Stateful<Div> {
    let t = th();
    let id = |s: &str| format!("{}-{}-{s}", o.place, r.id);
    let mut marks = div().flex().flex_none().items_center().gap(px(2.));
    if let Some((text, act)) = o.login_warning {
        marks = marks.child(mark(id("login"), "warn", t.orange, format!("{text} Click to sign in."), Some(act)));
    }
    if r.critical_level > 0 {
        let (name, c) = if r.critical_level > 1 { ("flame-fill", t.red) } else { ("flame", t.orange) };
        marks = marks.child(mark(id("crit"), name, c, r.critical_help.clone(), None));
    }
    if let Some((text, act)) = o.excluded {
        marks = marks.child(mark(id("ban"), "ban", t.secondary, text, act));
    }
    if let Some((on, act)) = o.home {
        let (name, c, text) = if on {
            ("bolt-fill", t.orange, "Ticked: Claude Code comes back here each time its 5h limit resets. Click to cancel")
        } else {
            ("bolt", t.secondary, "Switch Claude Code here each time its 5h limit resets")
        };
        marks = marks.child(mark(id("home"), name, c, text.into(), Some(act)));
    }
    match o.switch {
        Switch::None => {}
        Switch::Button { tip, act } => {
            marks = marks.child(
                Btn::new(SharedString::from(id("sw")), "")
                    .icon("swap")
                    .plain()
                    .pad(3., 2.)
                    .color(t.secondary)
                    .disabled(o.switching)
                    .tip(tip)
                    .on(act),
            )
        }
        Switch::Menu(items) => {
            marks = marks.child(
                Btn::new(SharedString::from(id("sw")), "")
                    .icon("swap")
                    .plain()
                    .pad(3., 2.)
                    .color(t.secondary)
                    .disabled(o.switching)
                    .tip("Switch Claude Code in one of these profiles to this account")
                    .click(move |w, cx| open_menu(items.clone(), w, cx)),
            )
        }
    }
    if o.more {
        let items = o.menu.clone();
        marks = marks.child(
            Btn::new(SharedString::from(id("more")), "")
                .icon("ellipsis")
                .plain()
                .pad(3., 2.)
                .color(t.secondary)
                .tip("More actions")
                .click(move |w, cx| open_menu(items.clone(), w, cx)),
        );
    }
    marks = marks.child(div().pl(px(2.)).child(plan_badge(&r.plan)));

    let mut name = div().flex().items_center().gap(px(6.)).min_w_0().child(
        div()
            .min_w_0()
            .truncate()
            .text_size(px(15.))
            .line_height(px(20.))
            .when(o.no_profile, |d| d.text_color(t.secondary))
            .child(r.name.clone()),
    );
    if o.no_profile {
        name = name.child(div().flex_none().text_size(px(10.)).text_color(t.secondary).child("In no profile"));
    }
    for n in &o.active_names {
        name = name.child(
            div()
                .id(SharedString::from(id(&format!("chip-{n}"))))
                .child(capsule(n.clone(), t.green, t.green.opacity(0.15)).font_weight(FontWeight::SEMIBOLD))
                .tooltip(super::kit::tip(format!("Claude Code in profile {n} uses this account"))),
        );
    }
    if o.dot {
        name = name.child(dot("Currently active in Claude Code"));
    }

    let title = div().min_w_0().flex().flex_col().gap(px(2.)).child(name).when(
        !r.email.is_empty() && r.email != r.name,
        |d| d.child(div().truncate().text_size(px(11.)).line_height(px(14.)).text_color(t.secondary).child(r.email.clone())),
    );
    let header = div()
        .flex()
        .items_center()
        .gap(px(8.))
        .child(title)
        .when(r.pinned, |d| d.child(icon("pin-fill", 10., t.secondary)))
        .child(div().flex_1())
        .child(marks)
        .when(r.expired, |d| {
            d.child(mark(id("exp"), "warn", t.orange, "Session expired. Re-sync to read a fresh key from the browser.".into(), None))
        });

    let menu = o.menu.clone();
    let mut c = div()
        .id(SharedString::from(id("card")))
        .font_family(FONT)
        .px(px(13.))
        .py(px(9.))
        .rounded(px(10.))
        .bg(t.card)
        .flex()
        .flex_col()
        .gap(px(12.))
        .child(header)
        .on_mouse_down(MouseButton::Right, move |_, w, cx| open_menu(menu.clone(), w, cx));
    if r.expired {
        let resync = o.on_resync;
        c = c.child(
            div()
                .flex()
                .flex_col()
                .items_start()
                .gap(px(8.))
                .text_size(px(11.))
                .line_height(px(15.))
                .text_color(t.secondary)
                .child("Session expired.")
                .when(!r.expired_hint.is_empty(), |d| d.child(r.expired_hint.clone()))
                .when(!r.error.is_empty(), |d| d.child(div().text_color(t.red).child(r.error.clone())))
                .child(
                    Btn::new(SharedString::from(id("resync")), "Re-sync")
                        .small()
                        .tip("Read a fresh session key from the browser")
                        .on(resync),
                ),
        );
    } else if r.five_hour.present || r.seven_day.present {
        c = c.child(gauge_row(r, o.place, o.compact, Some(o.on_chart), o.hovered));
        if !r.error.is_empty() {
            c = c.child(div().text_size(px(11.)).text_color(t.red).child(r.error.clone()));
        }
    } else if !r.error.is_empty() {
        c = c.child(div().text_size(px(11.)).text_color(t.red).child(r.error.clone()));
    }
    c
}
