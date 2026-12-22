//! macOS-style controls drawn with gpui divs: buttons, switches, steppers, menus, group boxes,
//! prompts. Stateless: callers pass values in and get `Act`s back.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    div, percentage, prelude::*, px, svg, Animation, AnimationExt, AnyElement, AnyView, App, BoxShadow, ClickEvent,
    Context, Div, ElementId, FontWeight, Hsla, IntoElement, MouseButton, Pixels, Point, SharedString, Stateful, Svg,
    Transformation, Window,
};

use super::theme::{gradient, th, MONO};

pub type Act = Rc<dyn Fn(&mut Window, &mut App)>;

pub fn act(f: impl Fn(&mut Window, &mut App) + 'static) -> Act {
    Rc::new(f)
}

pub fn icon(name: &str, size: f32, color: Hsla) -> Svg {
    svg().path(format!("icons/{name}.svg")).size(px(size)).flex_none().text_color(color)
}

/// macOS `SettingsIcon`: a white symbol on a coloured rounded tile.
pub fn tile(name: &str, color: Hsla, size: f32) -> Div {
    div()
        .size(px(size))
        .flex_none()
        .rounded(px(size * 0.25))
        .bg(gradient(color))
        .flex()
        .items_center()
        .justify_center()
        .child(icon(name, size * 0.66, gpui::white()))
}

/// macOS `AccountAvatar`.
pub fn avatar(initial: &str, color: Hsla, size: f32) -> Div {
    div()
        .size(px(size))
        .flex_none()
        .rounded_full()
        .bg(gradient(color))
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(size * 0.45))
        .line_height(px(size))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(gpui::white())
        .child(initial.to_string())
}

thread_local! {
    /// Whether the elements being built float over the window's content (a menu, a sheet).
    static FLOATING: Cell<bool> = const { Cell::new(false) };
}

/// Builds `f`'s elements as floating ones, whose tips still show while something floats.
pub fn floating<T>(f: impl FnOnce() -> T) -> T {
    FLOATING.set(true);
    let out = f();
    FLOATING.set(false);
    out
}

struct Tip {
    text: SharedString,
    floating: bool,
}

impl Render for Tip {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The tip of the button just clicked must not cover the menu or sheet it opened.
        if !self.floating && crate::app::dash().read(cx).floats() {
            return div();
        }
        // The outer padding keeps the bubble off the pointer.
        div().pt(px(6.)).pl(px(4.)).child(
            div()
                .max_w(px(320.))
                .px(px(7.))
                .py(px(4.))
                .rounded(px(5.))
                .bg(th().menu)
                .border_1()
                .border_color(th().border)
                .shadow(shadow(0.25, 6., 2.))
                .font_family(super::theme::FONT)
                .text_size(px(11.))
                .line_height(px(15.))
                .text_color(th().text)
                .child(self.text.clone()),
        )
    }
}

/// `.tooltip(tip("text"))` (macOS `.help`).
pub fn tip(text: impl Into<SharedString>) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    tip_in(text.into(), FLOATING.get())
}

fn tip_in(text: SharedString, floating: bool) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    move |_, cx| cx.new(|_| Tip { text: text.clone(), floating }).into()
}

pub fn shadow(alpha: f32, blur: f32, y: f32) -> Vec<BoxShadow> {
    vec![BoxShadow {
        color: gpui::hsla(0., 0., 0., alpha),
        offset: gpui::point(px(0.), px(y)),
        blur_radius: px(blur),
        spread_radius: px(0.),
        inset: false,
    }]
}

#[derive(Clone, Copy, PartialEq)]
enum Look {
    /// The system bordered button.
    Bordered,
    /// `.borderedProminent` / the default action.
    Prominent,
    /// `HoverableButtonStyle`: no background until hovered.
    Plain,
    /// `.link`.
    Link,
}

/// A button. `Btn::new("id", "Refresh").icon("refresh").tip("...").on(act(|_, cx| ...))`
#[derive(IntoElement)]
pub struct Btn {
    id: ElementId,
    label: SharedString,
    icon: Option<&'static str>,
    trailing: Option<&'static str>,
    look: Look,
    selected: bool,
    destructive: bool,
    disabled: bool,
    small: bool,
    large: bool,
    full: bool,
    color: Option<Hsla>,
    text_size: Option<f32>,
    pad: Option<(f32, f32)>,
    tip: Option<SharedString>,
    floating: bool,
    act: Option<Act>,
}

impl Btn {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Btn {
            id: id.into(),
            label: label.into(),
            icon: None,
            trailing: None,
            look: Look::Bordered,
            selected: false,
            destructive: false,
            disabled: false,
            small: false,
            large: false,
            full: false,
            color: None,
            text_size: None,
            pad: None,
            tip: None,
            floating: FLOATING.get(),
            act: None,
        }
    }
    pub fn icon(mut self, name: &'static str) -> Self {
        self.icon = Some(name);
        self
    }
    /// A chevron after the label (menu buttons).
    pub fn trailing(mut self, name: &'static str) -> Self {
        self.trailing = Some(name);
        self
    }
    pub fn prominent(mut self) -> Self {
        self.look = Look::Prominent;
        self
    }
    pub fn plain(mut self) -> Self {
        self.look = Look::Plain;
        self
    }
    pub fn link(mut self) -> Self {
        self.look = Look::Link;
        self
    }
    pub fn selected(mut self, on: bool) -> Self {
        self.selected = on;
        self
    }
    pub fn destructive(mut self) -> Self {
        self.destructive = true;
        self
    }
    pub fn disabled(mut self, on: bool) -> Self {
        self.disabled = on;
        self
    }
    pub fn small(mut self) -> Self {
        self.small = true;
        self
    }
    pub fn large(mut self) -> Self {
        self.large = true;
        self
    }
    pub fn full(mut self) -> Self {
        self.full = true;
        self
    }
    pub fn color(mut self, c: Hsla) -> Self {
        self.color = Some(c);
        self
    }
    pub fn text_size(mut self, s: f32) -> Self {
        self.text_size = Some(s);
        self
    }
    /// Horizontal and vertical padding of a plain button.
    pub fn pad(mut self, h: f32, v: f32) -> Self {
        self.pad = Some((h, v));
        self
    }
    pub fn tip(mut self, t: impl Into<SharedString>) -> Self {
        self.tip = Some(t.into());
        self
    }
    pub fn on(mut self, a: Act) -> Self {
        self.act = Some(a);
        self
    }
    pub fn click(self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on(act(f))
    }
}

impl RenderOnce for Btn {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let t = th();
        let size = self.text_size.unwrap_or(if self.small { 11. } else { 13. });
        let color = self.color.unwrap_or(match self.look {
            Look::Prominent => gpui::white(),
            Look::Link => t.accent,
            _ if self.destructive => t.red,
            _ => t.text,
        });
        let mut d = div()
            .id(self.id)
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .gap(px(if self.small { 5. } else { 7. }))
            .text_size(px(size))
            .line_height(px(size + 4.))
            .text_color(color)
            // Window drags start on empty header space, not on a button.
            .occlude();
        d = match self.look {
            Look::Bordered | Look::Prominent => {
                let h = if self.large { 28. } else if self.small { 20. } else { 24. };
                let (bg, hover, active) = if self.look == Look::Prominent {
                    (t.accent, t.accent.blend(gpui::hsla(0., 0., 1., 0.12)), t.accent.blend(gpui::hsla(0., 0., 0., 0.15)))
                } else {
                    (t.button, t.button_hover, t.button_active)
                };
                let d = d
                    .h(px(h))
                    .px(px(if self.small { 9. } else { 12. }))
                    .rounded(px(if self.large { 7. } else { 6. }))
                    .bg(bg)
                    .border_1()
                    .border_color(if self.look == Look::Prominent { t.accent } else { t.button_border });
                if self.disabled { d } else { d.hover(move |s| s.bg(hover)).active(move |s| s.bg(active)) }
            }
            Look::Plain => {
                let (h, v) = self.pad.unwrap_or((10., 5.));
                let (bg, hover) = if self.selected {
                    (t.accent.opacity(0.2), t.accent.opacity(0.28))
                } else {
                    (t.primary.opacity(0.), t.primary.opacity(0.10))
                };
                let d = d.px(px(h)).py(px(v)).rounded(px(if h <= 3. { 4. } else { 6. })).bg(bg);
                if self.disabled { d } else { d.hover(move |s| s.bg(hover)).active(|s| s.bg(th().primary.opacity(0.18))) }
            }
            Look::Link => d.cursor_pointer().when(!self.disabled, |d| d.hover(|s| s.underline())),
        };
        d.when(self.full, |d| d.flex_1())
            .when(self.disabled, |d| d.opacity(0.45))
            .children(self.icon.map(|n| icon(n, size, color)))
            .when(!self.label.is_empty(), |d| d.child(div().whitespace_nowrap().child(self.label.clone())))
            .children(self.trailing.map(|n| icon(n, size - 2., color)))
            .when_some(self.tip, |d, x| d.tooltip(tip_in(x, self.floating)))
            .when_some(self.act.filter(|_| !self.disabled), |d, a| {
                d.on_click(move |_: &ClickEvent, w, cx| {
                    cx.stop_propagation();
                    a(w, cx)
                })
            })
    }
}

/// The System Settings switch.
pub fn toggle(id: impl Into<ElementId>, on: bool, enabled: bool, f: impl Fn(bool, &mut Window, &mut App) + 'static) -> Stateful<Div> {
    let t = th();
    div()
        .id(id)
        .flex_none()
        .w(px(44.))
        .h(px(20.))
        .p(px(2.))
        .rounded_full()
        .flex()
        .when(on, |d| d.justify_end())
        .bg(if on { t.accent } else { t.primary.opacity(0.16) })
        .child(div().w(px(26.)).h(px(16.)).rounded_full().bg(gpui::white()).shadow(shadow(0.2, 1., 0.5)))
        .when(!enabled, |d| d.opacity(0.45))
        .when(enabled, |d| d.on_click(move |_, w, cx| f(!on, w, cx)))
}

/// The same switch at `.small` control size, as grouped forms draw it.
pub fn small_toggle(id: impl Into<ElementId>, on: bool, f: impl Fn(bool, &mut Window, &mut App) + 'static) -> Stateful<Div> {
    let t = th();
    div()
        .id(id)
        .flex_none()
        .w(px(36.))
        .h(px(16.))
        .p(px(1.5))
        .rounded_full()
        .flex()
        .when(on, |d| d.justify_end())
        .bg(if on { t.accent } else { t.primary.opacity(0.13) })
        .child(div().w(px(21.)).h(px(13.)).rounded_full().bg(gpui::white()).shadow(shadow(0.2, 1., 0.5)))
        .on_click(move |_, w, cx| f(!on, w, cx))
}

/// macOS `AccentSwitchToggleStyle` (the popover footer).
pub fn mini_toggle(id: impl Into<ElementId>, on: bool, f: impl Fn(bool, &mut Window, &mut App) + 'static) -> Stateful<Div> {
    let t = th();
    div()
        .id(id)
        .flex_none()
        .w(px(30.))
        .h(px(16.))
        .p(px(1.5))
        .rounded_full()
        .flex()
        .when(on, |d| d.justify_end())
        .bg(if on { t.accent } else { t.primary.opacity(0.2) })
        .child(div().size(px(13.)).rounded_full().bg(gpui::white()).shadow(shadow(0.25, 0.5, 0.5)))
        .on_click(move |_, w, cx| f(!on, w, cx))
}

pub fn checkbox(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    on: bool,
    enabled: bool,
    f: impl Fn(bool, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let t = th();
    let label: SharedString = label.into();
    div()
        .id(id)
        .flex()
        .items_center()
        .gap(px(6.))
        .child(
            div()
                .size(px(14.))
                .flex_none()
                .rounded(px(4.))
                .flex()
                .items_center()
                .justify_center()
                .bg(if on { t.accent } else { t.field })
                .border_1()
                .border_color(if on { t.accent } else { t.border })
                .when(on, |d| d.child(icon("check", 11., gpui::white()))),
        )
        .when(!label.is_empty(), |d| d.child(label))
        .when(!enabled, |d| d.opacity(0.45))
        .when(enabled, |d| {
            d.on_click(move |_, w, cx| {
                cx.stop_propagation();
                f(!on, w, cx)
            })
        })
}

/// A value with macOS's up / down stepper; in a grouped form the value sits `after` it.
pub fn stepper(
    id: &str,
    text: impl Into<SharedString>,
    up: Option<Act>,
    down: Option<Act>,
    after: bool,
) -> Div {
    let half = |suffix: &str, name: &'static str, a: Option<Act>| {
        let t = th();
        let on = a.is_some();
        div()
            .id(SharedString::from(format!("{id}-{suffix}")))
            .w(px(18.))
            .h(px(11.))
            .flex()
            .items_center()
            .justify_center()
            .child(icon(name, 10., if on { t.text } else { t.tertiary }))
            .when_some(a, |d, a| {
                d.hover(|s| s.bg(th().primary.opacity(0.12))).active(|s| s.bg(th().primary.opacity(0.2))).on_click(move |_, w, cx| a(w, cx))
            })
    };
    div()
        .flex()
        .items_center()
        .when(after, |d| d.flex_row_reverse())
        .gap(px(8.))
        .child(text.into())
        .child(
            div()
                .flex()
                .flex_col()
                .rounded(px(6.))
                .overflow_hidden()
                .bg(th().button)
                .border_1()
                .border_color(th().button_border)
                .child(half("up", "chev-up", up))
                .child(half("down", "chev-down", down)),
        )
}

pub fn capsule(text: impl Into<SharedString>, color: Hsla, fill: Hsla) -> Div {
    div()
        .flex_none()
        .px(px(6.))
        .py(px(2.))
        .rounded_full()
        .bg(fill)
        .text_size(px(10.))
        .line_height(px(13.))
        .font_weight(FontWeight::BOLD)
        .text_color(color)
        .whitespace_nowrap()
        .child(text.into())
}

/// A small mono caption.
pub fn mono(text: impl Into<SharedString>, size: f32, color: Hsla) -> Div {
    div().font_family(MONO).text_size(px(size)).line_height(px(size * 1.3)).text_color(color).whitespace_nowrap().child(text.into())
}

pub fn caption(text: impl Into<SharedString>) -> Div {
    div().text_size(px(11.)).line_height(px(15.)).text_color(th().secondary).child(text.into())
}

/// A section title above a [`group`].
pub fn section(title: impl Into<SharedString>) -> Div {
    div().px(px(10.)).pb(px(11.)).font_weight(FontWeight::BOLD).child(title.into())
}

/// macOS grouped form section: rows in a rounded box with hairlines between them.
pub fn group(rows: Vec<AnyElement>) -> Div {
    let t = th();
    let n = rows.len();
    let mut d = div().flex().flex_col().px(px(10.)).rounded(px(10.)).bg(t.card);
    for (i, r) in rows.into_iter().enumerate() {
        d = d.child(r);
        if i + 1 < n {
            d = d.child(hline());
        }
    }
    d
}

pub fn hline() -> Div {
    div().h(px(1.)).flex_none().bg(th().separator)
}

pub fn vline(h: f32) -> Div {
    div().w(px(1.)).h(px(h)).flex_none().bg(th().separator)
}

/// One form row: label side, spacer, control side.
pub fn row(left: impl IntoElement, right: impl IntoElement) -> Div {
    div()
        .min_h(px(38.))
        .py(px(6.))
        .flex()
        .items_center()
        .justify_between()
        .gap(px(12.))
        .child(div().flex_1().min_w_0().child(left))
        .child(div().flex_none().child(right))
}

pub fn spinner(id: impl Into<ElementId>, size: f32) -> impl IntoElement {
    icon("cycle", size, th().secondary).with_animation(
        id,
        Animation::new(Duration::from_millis(900)).repeat(),
        |s, d| s.with_transformation(Transformation::rotate(percentage(d))),
    )
}

// ---- menus ----

#[derive(Clone)]
pub struct MenuItem {
    pub label: SharedString,
    pub icon: Option<&'static str>,
    pub checked: bool,
    pub destructive: bool,
    pub separator: bool,
    pub tip: Option<SharedString>,
    pub act: Option<Act>,
}

impl MenuItem {
    pub fn new(label: impl Into<SharedString>, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        MenuItem { act: Some(act(f)), ..Self::separator_with(label.into(), false) }
    }
    pub fn separator() -> Self {
        Self::separator_with("".into(), true)
    }
    fn separator_with(label: SharedString, separator: bool) -> Self {
        MenuItem { label, icon: None, checked: false, destructive: false, separator, tip: None, act: None }
    }
    pub fn icon(mut self, name: &'static str) -> Self {
        self.icon = Some(name);
        self
    }
    pub fn checked(mut self, on: bool) -> Self {
        self.checked = on;
        self
    }
    pub fn destructive(mut self) -> Self {
        self.destructive = true;
        self
    }
    pub fn tip(mut self, t: impl Into<SharedString>) -> Self {
        self.tip = Some(t.into());
        self
    }
}

/// An open menu: where, and what. Drawn by [`menu_layer`].
#[derive(Clone)]
pub struct Menu {
    pub at: Point<Pixels>,
    pub items: Vec<MenuItem>,
}

/// The open menu on top of everything; `close` runs on an outside click or after a pick.
pub fn menu_layer(menu: &Menu, close: Act) -> AnyElement {
    let t = th();
    let checks = menu.items.iter().any(|i| i.checked);
    let mut list = div()
        .id("menu")
        .occlude()
        .min_w(px(120.))
        .max_h(px(420.))
        .overflow_y_scroll()
        .p(px(5.))
        .rounded(px(8.))
        .bg(t.menu)
        .border_1()
        .border_color(t.border)
        .shadow(shadow(0.35, 16., 6.))
        .text_size(px(13.))
        .text_color(t.text);
    for (i, it) in menu.items.iter().enumerate() {
        if it.separator {
            list = list.child(div().py(px(5.)).px(px(8.)).child(hline()));
            continue;
        }
        let color = if it.destructive { t.red } else { t.text };
        let mut r = div()
            .id(("menu-item", i))
            .h(px(22.))
            .px(px(8.))
            .gap(px(7.))
            .flex()
            .items_center()
            .rounded(px(5.))
            .text_color(color)
            .whitespace_nowrap()
            .when(checks, |d| {
                d.child(div().w(px(12.)).flex_none().when(it.checked, |d| d.child(icon("check", 12., color))))
            })
            .children(it.icon.map(|n| icon(n, 13., color)))
            .child(it.label.clone())
            .when_some(it.tip.clone(), |d, x| d.tooltip(tip(x)));
        if let Some(a) = it.act.clone() {
            let close = close.clone();
            r = r.hover(|s| s.bg(th().accent).text_color(gpui::white())).on_click(move |_, w, cx| {
                close(w, cx);
                a(w, cx);
            });
        }
        list = list.child(r);
    }
    let out = close.clone();
    gpui::deferred(
        gpui::anchored().position(menu.at).snap_to_window_with_margin(px(8.)).child(
            list.on_mouse_down_out(move |_, w, cx| out(w, cx)),
        ),
    )
    .priority(5)
    .into_any_element()
}

// ---- prompts and sheets ----

/// Dims the window and centres `card`; swallows every click behind it.
pub fn modal(card: impl IntoElement) -> AnyElement {
    gpui::deferred(
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .bg(gpui::hsla(0., 0., 0., 0.35))
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(card),
    )
    .priority(2)
    .into_any_element()
}

/// A prompt's checkbox: label, ticked, and what a click does.
pub type PromptToggle = (SharedString, bool, OnToggle);
pub type OnToggle = Rc<dyn Fn(bool, &mut Window, &mut App)>;

/// macOS `InlinePrompt` / alert: title, message, optional checkbox, Cancel and the action.
pub struct Prompt {
    pub title: SharedString,
    pub message: SharedString,
    pub button: SharedString,
    pub button_tip: SharedString,
    pub destructive: bool,
    pub toggle: Option<PromptToggle>,
    pub cancel: Option<(SharedString, Act)>,
    pub ok: Act,
    /// Between the message and the buttons.
    pub body: Option<AnyElement>,
}

pub fn prompt_card(p: Prompt) -> Div {
    let t = th();
    div()
        .w(px(280.))
        .p(px(16.))
        .flex()
        .flex_col()
        .gap(px(10.))
        .rounded(px(12.))
        .bg(t.sheet)
        .border_1()
        .border_color(t.border)
        .shadow(shadow(0.45, 24., 6.))
        .text_size(px(13.))
        .line_height(px(17.))
        .child(div().font_weight(FontWeight::BOLD).child(p.title))
        .child(div().children(p.message.split('\n').map(|l| div().child(l.to_string())).collect::<Vec<_>>()))
        .children(p.body)
        .when_some(p.toggle, |d, (label, on, f)| d.child(checkbox("prompt-check", label, on, true, move |v, w, cx| f(v, w, cx))))
        .child(
            div()
                .flex()
                .gap(px(8.))
                .pt(px(4.))
                .when_some(p.cancel, |d, (label, a)| {
                    d.child(Btn::new("prompt-cancel", label).large().full().tip("Close without continuing").on(a))
                })
                .child({
                    let b = Btn::new("prompt-ok", p.button).large().full().tip(p.button_tip).on(p.ok);
                    if p.destructive { b.destructive() } else { b.prominent() }
                }),
        )
}

/// A sheet's surface.
pub fn sheet(w: f32) -> Div {
    let t = th();
    div()
        .w(px(w))
        .rounded(px(12.))
        .bg(t.sheet)
        .border_1()
        .border_color(t.border)
        .shadow(shadow(0.45, 30., 8.))
        .flex()
        .flex_col()
}
