//! The main window: sidebar, the selected pane, and what floats over them.

use gpui::{
    div, prelude::*, px, AnyElement, Context, Div, FocusHandle, FontWeight, KeyDownEvent, SharedString, Window, WindowControlArea,
};

use super::input::InputEvent;
use super::kit::{self, act, icon, modal, prompt_card, Btn, Prompt};
use super::theme::{th, FONT};
use super::{menu_overlay, sidebar, switch_prompt};
use crate::app::{self, dash, with, Dash, Pane};
use crate::profile_actions;

/// Width of the three caption buttons.
pub const CAPTION_W: f32 = 138.;
/// Height of the title row; the pane header sits on it, as in System Settings.
pub const HEADER_H: f32 = 56.;

pub struct Root {
    pub focus: FocusHandle,
}

impl Root {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.observe(&dash(), |_, _, cx| cx.notify()).detach();
        cx.observe_window_activation(window, |_, window, cx| {
            if window.is_window_active() {
                app::reload_launch();
            }
            cx.notify()
        })
        .detach();
        cx.observe_window_appearance(window, |_, _, cx| cx.defer(super::shell::sync_theme)).detach();
        // The panes read the search and key fields: redraw as they are typed in.
        let (help, key) = {
            let d = dash();
            let ui = &d.read(cx).ui;
            (ui.help_input.clone(), ui.key_input.clone())
        };
        let (name, path, rename) = {
            let d = dash();
            let ui = &d.read(cx).ui;
            (ui.name_input.clone(), ui.path_input.clone(), ui.rename_input.clone())
        };
        for input in [&name, &path, &rename] {
            cx.observe(input, |_, _, cx| cx.notify()).detach();
        }
        cx.subscribe(&name, |_, _, e: &InputEvent, cx| match e {
            InputEvent::Submit => profile_actions::save_add(cx),
            InputEvent::Cancel => profile_actions::close_add(cx),
            InputEvent::Changed => profile_actions::name_typed(cx),
        })
        .detach();
        cx.subscribe(&path, |_, _, e: &InputEvent, cx| match e {
            InputEvent::Submit => profile_actions::save_add(cx),
            InputEvent::Cancel => profile_actions::close_add(cx),
            InputEvent::Changed => profile_actions::path_typed(cx),
        })
        .detach();
        cx.subscribe(&rename, |_, _, e: &InputEvent, cx| match e {
            InputEvent::Submit => profile_actions::commit_rename(cx),
            InputEvent::Cancel => with(cx, |d, _| d.profiles.renaming = None),
            InputEvent::Changed => {}
        })
        .detach();
        cx.observe(&help, |_, _, cx| cx.notify()).detach();
        cx.observe(&key, |_, _, cx| cx.notify()).detach();
        cx.subscribe(&help, |_, input, e: &InputEvent, cx| {
            if *e == InputEvent::Cancel {
                input.update(cx, |i, cx| i.set_text("", cx));
            }
        })
        .detach();
        cx.subscribe(&key, |_, _, e: &InputEvent, cx| match e {
            InputEvent::Submit => crate::wizard::paste_add(cx),
            InputEvent::Cancel => crate::wizard::close(cx),
            InputEvent::Changed => {}
        })
        .detach();
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        Root { focus }
    }
}

/// A pane's title row: the title, then its buttons. Empty space drags the window.
pub fn pane_header(title: impl Into<SharedString>, buttons: Vec<AnyElement>) -> Div {
    div()
        .h(px(HEADER_H))
        .flex_none()
        .pl(px(20.))
        .pr(px(CAPTION_W + 12.))
        .flex()
        .items_center()
        .justify_between()
        .gap(px(12.))
        .window_control_area(WindowControlArea::Drag)
        .child(div().min_w_0().truncate().text_size(px(17.)).font_weight(FontWeight::BOLD).child(title.into()))
        .child(div().flex().flex_none().items_center().gap(px(8.)).children(buttons))
}

/// Esc closes the topmost menu, popover, confirmation or sheet.
fn escape(cx: &mut gpui::App) {
    if with(cx, |d, _| d.ui.menu.take().is_some()) || crate::app::cc_escape(cx) {
        return;
    }
    let sheet = with(cx, |d, _| {
        if d.ui.tip.take().is_some() || d.ui.confirm.take().is_some() {
            return false;
        }
        if d.ratio.open {
            d.ratio.open = false;
            return false;
        }
        if d.profiles.adding.take().is_some() || d.profiles.adding_accounts.take().is_some() || d.profiles.renaming.take().is_some() {
            return false;
        }
        d.wizard.is_some()
    });
    if sheet {
        crate::wizard::close(cx);
    }
}

fn caption_button(id: &'static str, name: &'static str, area: WindowControlArea) -> impl IntoElement {
    let close = area == WindowControlArea::Close;
    div()
        .id(id)
        .group(id)
        .w(px(CAPTION_W / 3.))
        .h(px(32.))
        .flex()
        .items_center()
        .justify_center()
        .occlude()
        .window_control_area(area)
        .hover(move |s| s.bg(if close { gpui::rgb(0xc42b1c).into() } else { th().primary.opacity(0.1) }))
        .child(icon(name, 12., th().text).when(close, |i| i.group_hover(id, |s| s.text_color(gpui::white()))))
}

fn captions(window: &Window) -> Div {
    let max = if window.is_maximized() { "restore" } else { "maximize" };
    div()
        .absolute()
        .top_0()
        .right_0()
        .flex()
        .child(caption_button("cap-min", "minus", WindowControlArea::Min))
        .child(caption_button("cap-max", max, WindowControlArea::Max))
        .child(caption_button("cap-close", "x", WindowControlArea::Close))
}

fn pane(d: &Dash, window: &mut Window, cx: &gpui::App) -> AnyElement {
    match &d.pane {
        Pane::Dashboard => super::dashboard::pane(d, window),
        Pane::Overview => super::overview::pane(d),
        Pane::Account(id) => super::account::pane(d, id),
        Pane::PingLog => super::logs::ping_pane(d),
        Pane::SwitchLog => super::logs::switch_pane(d),
        Pane::Help => super::help::pane(d, window, cx),
        Pane::Profile(id) => super::profile::pane(d, id, window),
        Pane::Profiles => super::profile::settings(d),
        Pane::Accounts => super::settings::accounts(d),
        Pane::General => super::settings::general(d),
    }
}

impl Render for Root {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let entity = dash();
        let d = entity.read(cx);
        let t = th();
        let hidden = d.ui.sidebar_hidden;
        let mut root = div()
            .relative()
            .size_full()
            .flex()
            .bg(t.window)
            .font_family(FONT)
            .text_size(px(13.))
            .line_height(px(17.))
            .text_color(t.text)
            .track_focus(&self.focus)
            .on_key_down(|e: &KeyDownEvent, window, cx| {
                let k = &e.keystroke;
                if k.key == "f" && k.modifiers.control {
                    super::help::focus_search(window, cx);
                } else if k.key == "escape" {
                    escape(cx);
                }
            })
            .when(!hidden, |x| x.child(sidebar::sidebar(d, window)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .when(hidden, |x| {
                        // The toggle owns the title row, as on macOS.
                        x.child(
                            div()
                                .h(px(36.))
                                .pl(px(10.))
                                .flex()
                                .flex_none()
                                .items_center()
                                .window_control_area(WindowControlArea::Drag)
                                .child(sidebar::toggle_button()),
                        )
                    })
                    .child(div().flex_1().min_h_0().flex().flex_col().child(pane(d, window, cx))),
            )
            .child(captions(window));
        if let Some(c) = d.ui.confirm.clone() {
            root = root.child(kit::floating(|| modal(prompt_card(Prompt {
                title: c.title,
                message: c.message,
                button: c.button.clone(),
                button_tip: c.button,
                destructive: true,
                toggle: None,
                cancel: Some(("Cancel".into(), act(|_, cx| with(cx, |d, _| d.ui.confirm = None)))),
                ok: act(move |w, cx| {
                    with(cx, |d, _| d.ui.confirm = None);
                    (c.act)(w, cx)
                }),
                body: None,
            }))));
        }
        kit::floating(|| {
            root.children(super::wizard::layer(d, cx))
                .children(super::profile_sheets::layers(d))
                .children(super::ratio::layer(d))
                .children(super::settings::tip_layer(d))
                .children(switch_prompt(d))
                .children(menu_overlay(d, window))
        })
    }
}

/// A pane body that scrolls below its header.
pub fn scroller(id: &'static str, handle: &gpui::ScrollHandle) -> gpui::Stateful<Div> {
    div().id(id).flex_1().min_h_0().overflow_y_scroll().track_scroll(handle)
}

/// The refresh button most panes carry.
pub fn refresh_button(d: &Dash, tip: &'static str, f: impl Fn(&mut gpui::App) + 'static) -> AnyElement {
    Btn::new("refresh", "Refresh")
        .icon("refresh")
        .disabled(d.refreshing)
        .tip(tip)
        .on(kit::act(move |_, cx| f(cx)))
        .into_any_element()
}
