//! The two windows: the main window and the tray flyout. Both are created when opened and
//! destroyed when closed; the app itself lives in the tray (`QuitMode::Explicit`).

use std::cell::RefCell;
use std::time::{Duration, Instant};

use gpui::{
    point, prelude::*, px, size, AnyWindowHandle, App, Bounds, TitlebarOptions, WindowBackgroundAppearance,
    WindowBounds, WindowKind, WindowOptions,
};

use super::flyout::{Flyout, FLYOUT_WIDTH};
use super::root::Root;
use crate::app::{dash, dev_run, go, with, Pane};
use crate::{animal_clock, popover, wizard};

/// A tray click that lands while the flyout is closing on focus loss must not reopen it.
const REOPEN_GUARD: Duration = Duration::from_millis(350);
/// The flyout may take a moment to become the foreground window.
const SHOW_GRACE: Duration = Duration::from_millis(400);

#[derive(Default)]
struct Windows {
    main: Option<(AnyWindowHandle, isize)>,
    main_opening: bool,
    flyout: Option<(AnyWindowHandle, isize)>,
    flyout_opening: bool,
    tray: Option<popover::Rect>,
    /// Physical size last given to the flyout.
    placed: Option<popover::Size>,
    shown_at: Option<Instant>,
    hidden_at: Option<Instant>,
}

thread_local! {
    static WINDOWS: RefCell<Windows> = RefCell::new(Windows::default());
}

fn w<R>(f: impl FnOnce(&mut Windows) -> R) -> R {
    WINDOWS.with(|w| f(&mut w.borrow_mut()))
}

pub fn main_open() -> bool {
    w(|w| w.main.is_some() || w.main_opening)
}

pub fn flyout_open() -> bool {
    w(|w| w.flyout.is_some() || w.flyout_opening)
}

pub fn any_open() -> bool {
    main_open() || flyout_open()
}

/// Opens the main window, or brings the open one to the front. Like macOS
/// `MainWindow.onAppear`, a store with no accounts opens the Add Account sheet over it.
pub fn show_main(cx: &mut App) {
    if let Some((handle, hwnd)) = w(|w| w.main) {
        let _ = handle.update(cx, |_, window, _| window.activate_window());
        popover::raise(hwnd);
        return;
    }
    if w(|w| std::mem::replace(&mut w.main_opening, true)) {
        return;
    }
    animal_clock::before_show();
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(1200.), px(800.)), cx))),
        window_min_size: Some(size(px(900.), px(560.))),
        titlebar: Some(TitlebarOptions {
            title: Some(crate::settings_general::APP_NAME.into()),
            appears_transparent: true,
            ..Default::default()
        }),
        window_background: WindowBackgroundAppearance::Opaque,
        ..Default::default()
    };
    let opened = cx.open_window(options, |window, cx| {
        let hwnd = popover::hwnd_of(window).unwrap_or_default();
        w(|w| {
            w.main = Some((window.window_handle(), hwnd));
            w.main_opening = false;
        });
        window.on_window_should_close(cx, |_, cx| {
            w(|w| w.main = None);
            // Reopens on the Dashboard, like macOS dropping the window's views.
            wizard::close(cx);
            with(cx, |d, _| {
                d.profiles.adding = None;
                d.profiles.adding_accounts = None;
                d.profiles.renaming = None;
                d.ui.confirm = None;
                d.ui.tip = None;
                d.ratio.open = false;
            });
            go(cx, Pane::Dashboard);
            true
        });
        popover::raise(hwnd);
        cx.new(|cx| Root::new(window, cx))
    });
    cx.spawn(async move |cx| {
        if let Err(e) = opened.await {
            eprintln!("main window: {e}");
            w(|w| w.main_opening = false);
            return;
        }
        cx.update(|cx| {
            animal_clock::sync(cx);
            if !dev_run() && claude_dashboard_core::store::load_accounts().is_ok_and(|a| a.is_empty()) {
                wizard::open(cx);
            }
        });
    })
    .detach();
}

/// Tray left click.
pub fn toggle_flyout(cx: &mut App, tray: popover::Rect) {
    if flyout_open() {
        close_flyout(cx);
        return;
    }
    if w(|w| w.hidden_at.is_some_and(|t| t.elapsed() < REOPEN_GUARD)) {
        return;
    }
    animal_clock::before_show();
    w(|w| {
        w.flyout_opening = true;
        w.tray = Some(tray);
        w.placed = None;
    });
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds {
            origin: point(px(0.), px(0.)),
            size: size(px(FLYOUT_WIDTH), px(480.)),
        })),
        titlebar: None,
        kind: WindowKind::PopUp,
        is_resizable: false,
        is_minimizable: false,
        // Shown by `fit_flyout`, once its content has been measured.
        show: false,
        focus: false,
        window_background: WindowBackgroundAppearance::Opaque,
        ..Default::default()
    };
    let opened = cx.open_window(options, |window, cx| {
        let hwnd = popover::hwnd_of(window).unwrap_or_default();
        popover::style_flyout(hwnd);
        w(|w| {
            w.flyout = Some((window.window_handle(), hwnd));
            w.flyout_opening = false;
        });
        cx.new(|cx| Flyout::new(window, cx))
    });
    cx.spawn(async move |cx| {
        if let Err(e) = opened.await {
            eprintln!("flyout: {e}");
            w(|w| w.flyout_opening = false);
            return;
        }
        cx.update(animal_clock::sync);
        // Close on focus loss.
        loop {
            cx.background_executor().timer(Duration::from_millis(150)).await;
            let open = cx.update(|cx| {
                let Some((_, hwnd)) = w(|w| w.flyout) else { return false };
                let settled = w(|w| w.shown_at.is_some_and(|t| t.elapsed() > SHOW_GRACE));
                if settled && popover::lost_focus(hwnd) && std::env::var_os("CLAUDE_DASHBOARD_KEEP_FLYOUT").is_none() {
                    close_flyout(cx);
                    return false;
                }
                true
            });
            if !open {
                return;
            }
        }
    })
    .detach();
}

/// The flyout's content is `height` logical px tall: sizes the window to it beside the tray
/// icon, and shows it the first time.
pub fn fit_flyout(height: f32, scale: f32) {
    let Some((hwnd, tray)) = w(|w| w.flyout.map(|f| f.1).zip(w.tray)) else { return };
    let phys = |v: f32| (v * scale).round() as i32;
    let size = popover::Size { width: phys(FLYOUT_WIDTH), height: phys(height) };
    if w(|w| w.placed == Some(size)) {
        return;
    }
    let first = w(|w| w.placed.replace(size).is_none());
    popover::place_flyout(hwnd, popover::popover_origin(tray, size, popover::work_area_near(tray)), size);
    if first {
        popover::focus_flyout(hwnd);
        w(|w| w.shown_at = Some(Instant::now()));
    }
}

pub fn close_flyout(cx: &mut App) {
    let Some((handle, _)) = w(|w| {
        w.hidden_at = Some(Instant::now());
        w.shown_at = None;
        w.flyout.take()
    }) else {
        return;
    };
    // Deferred: a click inside the flyout is still updating its window, and updating it again
    // fails, which left the flyout on screen with nothing able to close it.
    cx.defer(move |cx| {
        if let Err(e) = handle.update(cx, |_, window, _| window.remove_window()) {
            eprintln!("flyout: could not close: {e}");
        }
    });
    with(cx, |d, _| {
        d.ui.quit_asked = false;
        d.ui.menu = None;
        // It reopens on the selected profile.
        d.profiles.viewed = None;
    });
}

/// The flyout's buttons that lead to the main window.
pub fn from_flyout(cx: &mut App, f: impl FnOnce(&mut App)) {
    close_flyout(cx);
    f(cx);
    show_main(cx);
}

/// Follows the system light / dark setting.
pub fn sync_theme(cx: &mut App) {
    let dark = crate::system_is_dark();
    if super::theme::is_dark() != dark {
        super::theme::set_dark(dark);
        let _ = dash().read(cx);
        with(cx, |_, _| ());
    }
}
