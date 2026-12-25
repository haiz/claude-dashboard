#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod animal_assets;
mod animal_clock;
mod app;
mod cc_flow;
mod cc_login;
mod cd_flow;
mod cd_run;
mod cd_state;
mod chart;
mod chart_model;
mod ext_install;
mod help;
mod history;
mod instance;
mod migration;
mod login_place;
mod model;
mod overview;
mod pin;
mod ping;
mod ping_log_view;
mod pipe;
mod popover;
mod profile_actions;
mod profiles;
mod ratio;
mod refresh;
mod reset_reminder;
mod resync;
mod settings_accounts;
mod settings_general;
mod setup;
mod switch_log_view;
#[cfg(test)]
mod testenv;
mod tips;
mod toast;
mod tray;
mod ui;
mod updater;
mod usage_page;
mod wizard;

use claude_dashboard_core::settings;
use gpui::{App, QuitMode};

use app::{dev_run, nudge};
use refresh::Nudge;
use ui::post::post;
use ui::shell;

/// True when the system app theme is dark (AppsUseLightTheme == 0).
fn system_is_dark() -> bool {
    // Dev only: `CLAUDE_DASHBOARD_THEME=dark|light`.
    if let Some(t) = std::env::var_os("CLAUDE_DASHBOARD_THEME").filter(|_| dev_run()) {
        return t == "dark";
    }
    use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
    let key: Vec<u16> = "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize\0"
        .encode_utf16()
        .collect();
    let val: Vec<u16> = "AppsUseLightTheme\0".encode_utf16().collect();
    let mut data: u32 = 1;
    let mut size = std::mem::size_of::<u32>() as u32;
    let rc = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            val.as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            &mut data as *mut u32 as *mut _,
            &mut size,
        )
    };
    rc == 0 && data == 0
}

/// Asks before quitting from the tray menu, with the flyout's Quit prompt text.
fn confirm_quit() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, IDOK, MB_ICONQUESTION, MB_OKCANCEL, MB_SETFOREGROUND};
    let wide = |s: &str| s.encode_utf16().chain(std::iter::once(0)).collect::<Vec<u16>>();
    let (text, title) = (wide("Usage monitoring stops until you open the app again."), wide("Quit Claude Dashboard?"));
    let r = unsafe {
        MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), MB_OKCANCEL | MB_ICONQUESTION | MB_SETFOREGROUND)
    };
    r == IDOK
}

/// Launch housekeeping (never in dev runs): the retired Run Command feature's files, and
/// usage history older than 90 days (macOS prunes at launch too).
fn clean_up() {
    if let (Some(local), Some(roaming)) = (std::env::var_os("LOCALAPPDATA"), std::env::var_os("APPDATA")) {
        migration::run_launch_cleanup(local.as_ref(), roaming.as_ref());
    }
    if let Ok(mut log) = claude_dashboard_core::store::UsageLogStore::open() {
        log.delete_older_than(app::unix_now() - 90.0 * 86400.0);
    }
}

fn install_tray() -> Option<tray::TrayHandle> {
    let actions = tray::TrayActions {
        toggle_popover: Box::new(|rect| post(move |cx| shell::toggle_flyout(cx, rect))),
        open_dashboard: Box::new(|| {
            post(|cx| {
                shell::close_flyout(cx);
                shell::show_main(cx);
            })
        }),
        refresh: Box::new(|| nudge(Nudge::All)),
        quit: Box::new(|| {
            // Off the UI thread: the message box runs its own loop.
            std::thread::spawn(|| {
                if confirm_quit() {
                    post(|cx| cx.quit());
                }
            });
        }),
    };
    tray::install_tray(None, &model::tray_tooltip(None, 0.0), actions)
        .map_err(|e| eprintln!("tray unavailable: {e}"))
        .ok()
}

/// Dev seed: the sample rows, with every 5h value just changed (a baseline 1% lower, then the
/// seed) so the rings animate once Show burn-rate animals is on.
fn seed_fake_rows(cx: &mut App) {
    let mut out = app::fake_rows(app::unix_now());
    let mut baseline = out.rows.clone();
    for w in baseline.iter_mut().filter_map(|r| r.five_hour.as_mut()) {
        w.utilization -= 1.0;
    }
    let mut animals = claude_dashboard_core::animal_display::AnimalActivityTracker::new();
    let t = animal_assets::monotonic_now();
    animal_assets::record_activity(&mut animals, &baseline, t);
    animal_assets::record_activity(&mut animals, &out.rows, t);
    out.last_changes = animal_assets::last_changes(&animals, &out.rows);
    app::apply_output(cx, out);
    history::seed_fake_history();
}

/// Dev only: `CLAUDE_DASHBOARD_PANE` opens a pane at launch, for screenshots
/// (`overview`, `speed`, `account:f2`, `profile:1`, `profiles`, `add-profile`, `ping-log`, `switch-log`,
/// `help`, `accounts`, `general`, `flyout`, `wizard`).
fn open_dev_pane(cx: &mut App) {
    use app::Pane;
    let Ok(name) = std::env::var("CLAUDE_DASHBOARD_PANE") else { return };
    let pane = match name.as_str() {
        "overview" => Pane::Overview,
        "speed" => {
            app::set_overview_speed(cx, true);
            Pane::Overview
        }
        "ping-log" => Pane::PingLog,
        "switch-log" => Pane::SwitchLog,
        "help" => Pane::Help,
        "profiles" => Pane::Profiles,
        "accounts" => Pane::Accounts,
        "general" => Pane::General,
        "wizard" => return wizard::open(cx),
        "flyout" => return shell::toggle_flyout(cx, popover::Rect { x: 1500, y: 1040, width: 24, height: 24 }),
        "add-profile" => return profile_actions::open_add(cx),
        // `profile:0` is Default, `profile:1` the sandbox's other one.
        other => match other.split_once(':') {
            Some(("account", id)) => Pane::Account(id.to_string()),
            Some(("profile", i)) => {
                let all = profiles::get().store().profiles();
                let Some(p) = i.parse::<usize>().ok().and_then(|i| all.get(i)) else { return };
                Pane::Profile(p.id.clone())
            }
            _ => return,
        },
    };
    app::go(cx, pane);
}

fn main() {
    let Some(_instance) = instance::acquire_single_instance() else {
        // Already running: let that instance take focus and show its window.
        unsafe {
            windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(
                windows_sys::Win32::UI::WindowsAndMessaging::ASFW_ANY,
            );
        }
        if !dev_run() {
            pipe::send("show");
        }
        return;
    };
    if !dev_run() {
        clean_up();
    }
    ui::theme::set_dark(system_is_dark());
    gpui_platform::application().with_assets(ui::assets::Assets).run(|cx: &mut App| {
        cx.set_quit_mode(QuitMode::Explicit);
        ui::assets::load_fonts(cx);
        ui::input::bind_keys(cx);
        ui::post::install(cx);
        let (tx, rx) = std::sync::mpsc::channel::<Nudge>();
        app::install(cx, tx.clone());
        // Dev runs leave the pipe to an installed copy.
        if !dev_run() {
            pipe::serve(|msg| {
                nudge(Nudge::All);
                if msg == pipe::PipeMsg::Show {
                    post(shell::show_main);
                }
            });
        }
        app::install_updates(cx);
        // Dropping the handle removes the icon: it lives as long as the app.
        if let Some(tray) = install_tray() {
            cx.on_app_quit(move |_| {
                let _ = &tray;
                toast::clear();
                async {}
            })
            .detach();
        }
        // macOS opens the window by itself only on the very first launch
        // (`hasLaunchedBefore`); later ones, launch at startup included, start in the tray.
        let first_launch = !dev_run() && !settings::load().has_launched_before;
        if first_launch {
            let _ = settings::update(|s| s.has_launched_before = true);
        }
        if first_launch || dev_run() {
            shell::show_main(cx);
        }
        if std::env::var_os("CLAUDE_DASHBOARD_FAKE_ROWS").is_some() {
            seed_fake_rows(cx);
            open_dev_pane(cx);
        } else {
            // Each account page's latest ping, from the Ping Log.
            ping::load_latest();
            profile_actions::offer_folders();
            app::spawn_refresh_loop(rx, tx);
        }
        app::start_clock(cx);
        // Smoke path: exit on its own so launches can be verified unattended.
        if std::env::var_os("CLAUDE_DASHBOARD_SMOKE").is_some() {
            cx.spawn(async move |cx| {
                cx.background_executor().timer(std::time::Duration::from_millis(1200)).await;
                cx.update(|cx| cx.quit());
            })
            .detach();
        }
    });
}
