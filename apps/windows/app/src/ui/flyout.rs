//! The tray flyout (macOS `MenuBarPopover` and `PopoverFooter`).

use gpui::{canvas, div, prelude::*, px, AnyElement, App, Context, Div, FocusHandle, FontWeight, KeyDownEvent, Window};

use claude_dashboard_core::profiles::view::shows_auto_switch_toggle;
use claude_dashboard_core::profiles::Profile;

use super::dashboard::{account_card, Place};
use super::kit::{self, act, hline, icon, mini_toggle, modal, prompt_card, spinner, tip, Btn, Prompt};
use super::profile::{renew_button, warning_text};
use super::theme::{th, FONT};
use super::{menu_overlay, shell, switch_prompt};
use crate::app::{self, dash, go, with, Dash, Pane};
use crate::settings_general::{APP_NAME, APP_VERSION};
use crate::{profile_actions as actions, profiles, wizard};

pub const FLYOUT_WIDTH: f32 = 352.;
const LIST_MAX: f32 = 400.;

pub struct Flyout {
    focus: FocusHandle,
}

impl Flyout {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.observe(&dash(), |_, _, cx| cx.notify()).detach();
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        Flyout { focus }
    }
}

fn header_button(id: &'static str, name: &'static str, disabled: bool, help: &'static str, a: super::kit::Act) -> impl IntoElement {
    let t = th();
    div()
        .id(id)
        .size(px(24.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(6.))
        .bg(t.primary.opacity(0.07))
        .child(icon(name, 12., t.text))
        .tooltip(tip(help))
        .map(|d| {
            if disabled {
                d.opacity(0.45)
            } else {
                d.hover(|s| s.bg(th().primary.opacity(0.15))).on_click(move |_, w, cx| a(w, cx))
            }
        })
}

fn header(d: &Dash) -> Div {
    div()
        .px(px(16.))
        .py(px(12.))
        .flex()
        .items_center()
        .gap(px(8.))
        .child(div().flex_1().font_weight(FontWeight::BOLD).child(APP_NAME))
        .when(!d.rows.is_empty(), |x| {
            x.child(header_button("fly-refresh", "refresh", d.refreshing, "Refresh usage for all accounts", act(|_, cx| app::refresh_all(cx))))
        })
        .child(header_button("fly-open", "expand", false, "Open the main window", act(|_, cx| shell::from_flyout(cx, |_| {}))))
        .child(header_button("fly-help", "help", false, "Help", act(|_, cx| shell::from_flyout(cx, |cx| go(cx, Pane::Help)))))
        .child(header_button("fly-set", "gear", false, "Open Settings", act(|_, cx| shell::from_flyout(cx, |cx| go(cx, Pane::General)))))
}

fn empty() -> Div {
    let t = th();
    div()
        .p(px(24.))
        .flex()
        .flex_col()
        .items_center()
        .gap(px(12.))
        .child(icon("user-plus", 26., t.secondary))
        .child(div().text_size(px(11.)).text_color(t.secondary).child("No accounts configured"))
        .child(
            Btn::new("fly-add", "Add Account")
                .prominent()
                .text_size(11.)
                .tip("Open the main window to add a Claude account")
                .click(|_, cx| shell::from_flyout(cx, wizard::open)),
        )
}

/// One tab per profile; a click shows it here and never changes the selected one.
fn tabs(viewed: &str) -> Div {
    let t = th();
    let store = profiles::get().store();
    let selected = store.selected_id();
    div().px(px(12.)).py(px(6.)).flex().flex_wrap().gap(px(4.)).children(store.profiles().into_iter().map(|p| {
        let (on, is_selected, id) = (p.id == viewed, p.id == selected, p.id.clone());
        let path = profiles::short_path(&p);
        div()
            .id(gpui::SharedString::from(format!("tab-{}", p.id)))
            .px(px(8.))
            .py(px(4.))
            .flex()
            .items_center()
            .gap(px(4.))
            .rounded(px(6.))
            .text_size(px(11.))
            .line_height(px(14.))
            .when(on, |x| x.bg(t.accent.opacity(0.2)).font_weight(FontWeight::BOLD))
            .when(!on, |x| x.hover(|s| s.bg(th().primary.opacity(0.10))))
            .when(is_selected, |x| x.child(icon("star-fill", 9., t.yellow)))
            .child(p.name)
            .tooltip(tip(if is_selected { format!("{path} (selected profile)") } else { path }))
            .on_click(move |_, _, cx| actions::view(cx, &id))
    }))
}

fn footer(d: &Dash, viewed: &Profile) -> Div {
    let t = th();
    let on = viewed.auto_switch.is_enabled;
    let near = profiles::get().is_near_limit(&d.rows, viewed);
    let id = viewed.id.clone();
    div()
        .px(px(16.))
        .py(px(8.))
        .flex()
        .items_center()
        .gap(px(8.))
        .text_size(px(10.))
        .child(div().flex_1().flex().child(
            Btn::new("quit", "Quit")
                .icon("power")
                .plain()
                .pad(6., 4.)
                .text_size(11.)
                .color(t.secondary)
                .tip("Quit the app and stop monitoring usage")
                .click(|_, cx| with(cx, |d, _| d.ui.quit_asked = true)),
        ))
        .child(
            div()
                .id("version")
                .text_color(t.tertiary)
                .child(format!("v{APP_VERSION}"))
                .tooltip(tip(format!("{APP_NAME} {APP_VERSION}"))),
        )
        .child(div().flex_1().flex().justify_end().when(shows_auto_switch_toggle(viewed), |x| {
            x.child(
                div()
                    .id("auto-switch")
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .when(!near, |x| x.opacity(0.4))
                    .child("Auto switch")
                    .child(mini_toggle("auto-switch-toggle", on, move |on, _, cx| actions::set_auto_switch(cx, &id, on)))
                    .tooltip(tip("Move Claude Code in this profile to another account when this one reaches its limit")),
            )
        }))
}

/// One coloured strip under the header; a long text wraps.
fn banner(color: gpui::Hsla, lead: AnyElement, text: impl IntoElement) -> Div {
    div()
        .px(px(12.))
        .py(px(6.))
        .flex()
        .items_center()
        .justify_center()
        .gap(px(6.))
        .bg(color)
        .text_size(px(10.))
        .line_height(px(14.))
        .text_color(th().secondary)
        .child(lead)
        .child(div().min_w_0().child(text))
}

/// Esc closes the topmost menu or prompt, else the flyout.
fn escape(cx: &mut App) {
    if with(cx, |d, _| d.ui.menu.take().is_some() || std::mem::take(&mut d.ui.quit_asked)) || app::cc_escape(cx) {
        return;
    }
    shell::close_flyout(cx);
}

impl Render for Flyout {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let entity = dash();
        let d = entity.read(cx);
        let t = th();
        let mut col = div().relative().w_full().flex().flex_col();
        if let Some(text) = d.update_banner() {
            col = col.child(banner(t.yellow.opacity(0.15), spinner("upd", 12.).into_any_element(), text));
        }
        col = col.child(header(d));
        if let Some(text) = d.sync_banner() {
            col = col.child(banner(t.red.opacity(0.12), icon("cycle", 12., t.red).into_any_element(), text));
        }
        let Some(viewed) = d.viewed_profile() else { return div() };
        let c = profiles::get();
        let now = app::unix_now();
        for w in c.login_warnings(&viewed.id, &d.rows, now) {
            let text = warning_text("fly", &w, &viewed.id);
            col = col.child(
                banner(t.orange.opacity(0.12), icon("clock-alert", 12., t.orange).into_any_element(), text)
                    .children(renew_button("fly", &w, &viewed.id, d.flow.switching()).map(|b| b.small())),
            );
        }
        col = col.child(hline());
        if c.store().profiles().len() > 1 {
            col = col.child(tabs(&viewed.id));
        }
        let members = c.member_rows(&viewed.id, &d.rows, now);
        col = if d.rows.is_empty() {
            // Nothing until the store was read, as on the Dashboard.
            col.when(d.candidates_seen, |c| c.child(empty()))
        } else if members.is_empty() {
            col.child(div().p(px(24.)).text_center().text_size(px(11.)).text_color(t.secondary).child("No accounts in this profile"))
        } else {
            let cards = members.iter().map(|r| account_card(d, r, Place::Flyout(&viewed.id))).collect::<Vec<_>>();
            col.child(
                div()
                    .id("fly-cards")
                    .max_h(px(LIST_MAX))
                    .overflow_y_scroll()
                    .track_scroll(&d.ui.flyout_scroll)
                    .child(div().p(px(12.)).flex().flex_col().gap(px(8.)).children(cards)),
            )
        };
        // Measures the content, then sizes the window to it.
        let scale = window.scale_factor();
        // The profile picker needs more room than one or two cards.
        let least = if d.flow.kind == app::PromptKind::PickProfile { 420. } else { 0. };
        col = col.child(hline()).child(footer(d, &viewed)).child(
            canvas(
                move |b, _, cx| {
                    let h = f32::from(b.size.height).max(least);
                    // In a task: gpui drops the resize event while the app is being updated.
                    cx.spawn(async move |_| shell::fit_flyout(h, scale)).detach();
                },
                |_, _, _, _| (),
            )
            .absolute()
            .size_full(),
        );
        div()
            .relative()
            .size_full()
            .bg(t.popover)
            .font_family(FONT)
            .text_size(px(13.))
            .line_height(px(17.))
            .text_color(t.text)
            .track_focus(&self.focus)
            .on_key_down(|e: &KeyDownEvent, _, cx| {
                if e.keystroke.key == "escape" {
                    escape(cx);
                }
            })
            .child(col)
            .children(kit::floating(|| switch_prompt(d)))
            .when(d.ui.quit_asked, |x| {
                x.child(modal(prompt_card(Prompt {
                    title: "Quit Claude Dashboard?".into(),
                    message: "Usage monitoring stops until you open the app again.".into(),
                    button: "Quit".into(),
                    button_tip: "Quit the app and stop monitoring usage".into(),
                    destructive: false,
                    toggle: None,
                    cancel: Some(("Cancel".into(), act(|_, cx| with(cx, |d, _| d.ui.quit_asked = false)))),
                    ok: act(|_, cx| cx.quit()),
                    body: None,
                })))
            })
            .children(kit::floating(|| menu_overlay(d, window)))
    }
}
