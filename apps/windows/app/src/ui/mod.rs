//! The gpui views. `Dash` (`crate::app`) holds the state; these modules only draw it and call
//! its actions.

pub mod account;
pub mod assets;
pub mod card;
pub mod chart;
pub mod dashboard;
pub mod flyout;
pub mod gauge;
pub mod help;
pub mod input;
pub mod kit;
pub mod logs;
pub mod overview;
pub mod post;
pub mod profile;
pub mod profile_sheets;
pub mod ratio;
pub mod root;
pub mod settings;
pub mod shell;
pub mod sidebar;
pub mod theme;
pub mod wizard;

use gpui::{div, prelude::*, px, App, AppContext, Entity, Pixels, Point, ScrollHandle, SharedString, Window, WindowId};

use crate::app::with;
use input::TextInput;
use kit::{Act, Menu, MenuItem};

/// A confirmation over the main window.
#[derive(Clone)]
pub struct Confirm {
    pub title: SharedString,
    pub message: SharedString,
    pub button: SharedString,
    pub act: Act,
}

/// View state that is not app state: what is open, hovered or scrolled.
pub struct UiState {
    pub menu: Option<(WindowId, Menu)>,
    /// The open setting tip (its id) and where it was clicked.
    pub tip: Option<(&'static str, Point<Pixels>)>,
    /// Where the X button's popover hangs.
    pub ratio_at: Point<Pixels>,
    pub confirm: Option<Confirm>,
    pub quit_asked: bool,
    pub sidebar_hidden: bool,
    pub sidebar_width: f32,
    pub hovered_gauge: Option<SharedString>,
    pub cycles_open: bool,
    /// The Help topic to scroll to once.
    pub help_focus: Option<&'static str>,
    pub ping_filter: Option<String>,
    pub switch_filter: Option<String>,
    /// The Switch Log's profile.
    pub switch_profile: Option<String>,
    /// The log confirm dialogs and the wizard's secure field.
    pub key_input: Entity<TextInput>,
    pub help_input: Entity<TextInput>,
    /// The Add Profile sheet's fields, and the inline rename.
    pub name_input: Entity<TextInput>,
    pub path_input: Entity<TextInput>,
    pub rename_input: Entity<TextInput>,
    pub profile_scroll: ScrollHandle,
    pub cards_scroll: ScrollHandle,
    pub flyout_scroll: ScrollHandle,
    pub account_scroll: ScrollHandle,
    pub help_scroll: ScrollHandle,
    /// The pointer drag in progress on a chart: start and current x (chart px).
    pub drag: Option<(f32, f32)>,
    /// Where the open pane's chart is in the window, for turning pointer positions into chart px.
    pub chart_at: std::rc::Rc<std::cell::Cell<gpui::Bounds<Pixels>>>,
}

impl UiState {
    pub fn new(cx: &mut App) -> Self {
        let key_input = cx.new(|cx| TextInput::new(cx, "sk-ant-sid\u{2026}").secure());
        let help_input = cx.new(|cx| TextInput::new(cx, "Search Help").with_icon("search"));
        let name_input = cx.new(|cx| TextInput::new(cx, ""));
        let path_input = cx.new(|cx| TextInput::new(cx, "~\\.claude-name"));
        let rename_input = cx.new(|cx| TextInput::new(cx, "Name"));
        UiState {
            menu: None,
            tip: None,
            ratio_at: Point::default(),
            confirm: None,
            quit_asked: false,
            sidebar_hidden: false,
            sidebar_width: 230.,
            hovered_gauge: None,
            cycles_open: false,
            help_focus: None,
            ping_filter: None,
            switch_filter: None,
            switch_profile: None,
            key_input,
            help_input,
            name_input,
            path_input,
            rename_input,
            profile_scroll: ScrollHandle::new(),
            cards_scroll: ScrollHandle::new(),
            flyout_scroll: ScrollHandle::new(),
            account_scroll: ScrollHandle::new(),
            help_scroll: ScrollHandle::new(),
            drag: None,
            chart_at: Default::default(),
        }
    }
}

/// Opens a menu at the pointer in `window`.
pub fn open_menu(items: Vec<MenuItem>, window: &Window, cx: &mut App) {
    let menu = Menu { at: window.mouse_position(), items };
    let id = window.window_handle().window_id();
    with(cx, |d, _| d.ui.menu = Some((id, menu)));
}

/// Asks before a destructive action.
pub fn confirm(cx: &mut App, title: &str, message: &str, button: &str, act: Act) {
    let c = Confirm {
        title: title.to_string().into(),
        message: message.to_string().into(),
        button: button.to_string().into(),
        act,
    };
    with(cx, |d, _| d.ui.confirm = Some(c));
}

/// The menu open in `window`, on top of everything.
pub fn menu_overlay(d: &crate::app::Dash, window: &Window) -> Option<gpui::AnyElement> {
    let (id, menu) = d.ui.menu.as_ref()?;
    (*id == window.window_handle().window_id())
        .then(|| kit::menu_layer(menu, kit::act(|_, cx| with(cx, |d, _| d.ui.menu = None))))
}

/// The Switch flow's prompt (macOS `claudeCodeSwitchAlert` / `claudeCodeSwitchOverlay`).
pub fn switch_prompt(d: &crate::app::Dash) -> Option<gpui::AnyElement> {
    use crate::app::{cc_cancel, cc_ok, PromptKind as K};
    let f = &d.flow;
    let (button, tip, cancel) = match f.kind {
        K::None => return None,
        K::Confirm => ("Switch", "Switch Claude Code to this account", Some("Cancel")),
        K::Message => ("OK", "Dismiss this message", None),
        K::Waiting => ("Cancel", "Stop waiting for the browser sign-in", None),
        K::PickProfile => ("Cancel", "Close without signing in", None),
        K::CloseDesktop => ("Close and Switch", "Quit Claude Desktop and switch it", Some("Not Now")),
        K::Login => ("Sign In", claude_dashboard_core::profiles::warning::SIGN_IN_HELP, Some("Cancel")),
    };
    let ok = if matches!(f.kind, K::Waiting | K::PickProfile) { kit::act(|_, cx| cc_cancel(cx)) } else { kit::act(|_, cx| cc_ok(cx)) };
    let toggle: Option<kit::PromptToggle> =
        (f.kind == K::Confirm && f.was_running).then(|| {
            let f2: kit::OnToggle =
                std::rc::Rc::new(|on, _, cx| with(cx, |d, _| d.flow.ticked = on));
            (crate::cd_flow::CHECKBOX.into(), f.ticked, f2)
        });
    Some(kit::modal(kit::prompt_card(kit::Prompt {
        title: f.title.clone().into(),
        message: crate::profiles::shown(&f.text).into(),
        button: button.into(),
        button_tip: tip.into(),
        destructive: false,
        toggle,
        cancel: cancel.map(|c| (c.into(), kit::act(|_, cx| cc_cancel(cx)))),
        ok,
        body: (f.kind == K::PickProfile).then(|| place_list(&f.places).into_any_element()),
    })))
}

/// The browser profiles to sign in with; a click opens one.
fn place_list(places: &[crate::login_place::Place]) -> impl IntoElement {
    let t = theme::th();
    div().id("places").max_h(px(200.)).overflow_y_scroll().flex().flex_col().gap(px(4.)).children(places.iter().enumerate().map(
        |(i, p)| {
            let place = p.clone();
            div()
                .id(("place", i))
                .flex_none()
                .px(px(10.))
                .py(px(6.))
                .rounded(px(6.))
                .bg(t.primary.opacity(0.07))
                .hover(|s| s.bg(theme::th().primary.opacity(0.15)))
                .child(div().truncate().child(format!("{} \u{b7} {}", p.browser.display_name(), p.name)))
                .child(
                    div()
                        .flex()
                        .gap(px(6.))
                        .text_size(px(11.))
                        .line_height(px(14.))
                        .child(div().min_w_0().truncate().text_color(t.secondary).child(crate::profiles::shown(p.detail())))
                        .children(p.evidence.hint().map(|h| div().flex_none().text_color(t.accent).child(h))),
                )
                .tooltip(kit::tip(format!("Open {} on Claude's sign-in page", p.label())))
                .on_click(move |_, _, cx| crate::app::cc_pick(cx, place.clone()))
        },
    ))
}
