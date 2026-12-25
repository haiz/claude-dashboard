//! The app's state and actions behind both windows. `Dash` is one gpui entity every view
//! reads; actions run on the UI thread, hand blocking work to worker threads and come back
//! through `ui::post`. The refresh loop, auto switch, the Switch flow, pings and updates live
//! here; drawing lives in `ui`.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, OnceLock};

use claude_dashboard_core::account_kind::AccountKind;
use claude_dashboard_core::cc_switch::model::VaultEntry;
use claude_dashboard_core::format::local_offset_at;
use claude_dashboard_core::model::AccountStatus;
use claude_dashboard_core::profiles::view::OverviewScope;
use claude_dashboard_core::profiles::warning::LoginPrompt;
use claude_dashboard_core::profiles::DEFAULT_PROFILE_ID;
use claude_dashboard_core::rows::DisplayRow;
use claude_dashboard_core::settings;
use gpui::{App, AppContext, Context, Entity};

use crate::login_place::Place;
use crate::refresh::Nudge;
use crate::reset_reminder;
use crate::ui::post::post;
use crate::ui::shell;
use crate::{
    animal_assets, animal_clock, cc_flow, cc_login, cd_flow, cd_run, cd_state, history, login_place, model, overview, pin, ping,
    ping_log_view, profile_actions, profiles, ratio, refresh, resync, settings_accounts, settings_general,
    switch_log_view, tray, updater, usage_page, wizard,
};

/// What the main window shows (macOS `SidebarItem`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Pane {
    #[default]
    Dashboard,
    Overview,
    /// A Claude Code profile's page.
    Profile(String),
    Account(String),
    PingLog,
    SwitchLog,
    Help,
    /// Settings > Profiles.
    Profiles,
    Accounts,
    General,
}

/// The Switch flow's prompt, drawn in whichever window is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PromptKind {
    #[default]
    None,
    Confirm,
    Message,
    Waiting,
    CloseDesktop,
    /// The login warning's modal: why, and Sign In.
    Login,
    /// The sign-in asks which browser profile to open (`CcFlow::places`).
    PickProfile,
}

/// The confirmation waiting for the user, the running switches, the browser wait it can cancel
/// and the prompt that is up. Claude Desktop (macOS `switchClaudeCodeThenDesktop`): the
/// account awaiting "Close Claude Desktop?", and, read once per Switch press, whether Desktop
/// was running and the "Switch Claude Desktop too" box.
#[derive(Default)]
pub struct CcFlow {
    /// (account id, profile id)
    pending: Option<(String, String)>,
    /// Claude Code switches running, manual and automatic (macOS `claudeCodeSwitchesRunning`).
    running: u32,
    cancel: Option<Arc<AtomicBool>>,
    pub kind: PromptKind,
    pub title: String,
    pub text: String,
    desktop_pending: Option<String>,
    login_pending: Option<LoginPrompt>,
    /// The browser profiles to pick from, and the sign-in worker waiting for the pick.
    pub places: Vec<Place>,
    place_tx: Option<Sender<Place>>,
    pub ticked: bool,
    pub was_running: bool,
    /// Dismissing the message scrolls the cards to the top, where the account now is.
    pub scroll_top: bool,
}

impl CcFlow {
    pub fn switching(&self) -> bool {
        self.running > 0
    }
}

/// The Dashboard header's X history popover.
#[derive(Default)]
pub struct RatioView {
    pub open: bool,
    pub range: usize,
    pub points: Vec<claude_dashboard_core::usage_ratio::RatioPoint>,
    pub chart: ratio::ChartModel,
    /// Pointer position over the plot, 0..1.
    pub hover: Option<f64>,
}

/// Settings > General, mirrored for the toggles.
#[derive(Default, Clone)]
pub struct General {
    pub auto_refresh: bool,
    pub minutes: i64,
    pub launch: bool,
    pub auto_ping: bool,
    pub desktop_switch: bool,
    pub desktop_auto: bool,
    pub auto_update: bool,
}

pub struct Dash {
    /// The last published rows, in dashboard order.
    pub rows: Vec<DisplayRow>,
    pub candidates_seen: bool,
    pub last_changes: HashMap<String, f64>,
    /// Failed refreshes in a row, per account (macOS `consecutiveFailures`).
    pub failures: HashMap<String, u32>,
    /// Error lines set by a re-sync or pin, until the account is fetched again.
    pub errors: HashMap<String, String>,
    /// Accounts whose key a re-sync just replaced, with the error to show if the refresh that
    /// follows finds claude.ai rejects it (macOS `reportRejectedKeys`).
    resynced: HashMap<String, String>,
    pub refreshing: bool,
    /// "Re-syncing… (n/total)" while Re-sync All runs.
    pub resync_progress: Option<String>,
    pub pane: Pane,
    /// The usage window the account page's chart shows (5h = 0, 7d = 1, Fable = 3).
    pub window: i64,
    pub show_animals: bool,
    pub general: General,
    /// Why Open at login could not be changed; cleared by the next change that works.
    pub launch_error: Option<String>,
    pub settings: settings::Settings,
    pub flow: CcFlow,
    pub desktop_switching: bool,
    pub desktop_differs: bool,
    pub muted: Vec<String>,
    pub ping_log: Vec<ping_log_view::UiPingRow>,
    pub switch_log: Vec<claude_dashboard_core::auto_switch_log::LoggedRow>,
    pub recent_pings: Vec<ping_log_view::UiPingRow>,
    pub ratio: RatioView,
    pub update: updater::UpdateState,
    pub update_latest: Option<String>,
    /// An installed copy (a dev build cannot update itself).
    pub installed: bool,
    pub history: Option<history::History>,
    pub overview: Option<overview::Overview>,
    pub overview_speed: bool,
    pub overview_step: i64,
    /// Overview's accounts: all, or one profile's.
    pub overview_scope: OverviewScope,
    pub profiles: profile_actions::ProfilesUi,
    pub wizard: Option<wizard::Wizard>,
    pub ui: crate::ui::UiState,
}

thread_local! {
    static DASH: std::cell::RefCell<Option<Entity<Dash>>> = const { std::cell::RefCell::new(None) };
}

/// The one state entity. UI thread only, after [`install`].
pub fn dash() -> Entity<Dash> {
    DASH.with(|d| d.borrow().clone()).expect("app::install runs first")
}

/// Changes the state and redraws the open windows. Never call it inside itself.
pub fn with<R>(cx: &mut App, f: impl FnOnce(&mut Dash, &mut Context<Dash>) -> R) -> R {
    dash().update(cx, |d, cx| {
        let r = f(d, cx);
        cx.notify();
        r
    })
}

static NUDGE: OnceLock<Mutex<Sender<Nudge>>> = OnceLock::new();

/// Asks the refresh loop for `n`. Any thread.
pub fn nudge(n: Nudge) {
    if let Some(tx) = NUDGE.get() {
        let _ = tx.lock().unwrap_or_else(|e| e.into_inner()).send(n);
    }
}

pub(crate) fn unix_now() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

/// True for dev runs (`FAKE_ROWS`, `SMOKE`) that must never touch the real store.
pub fn dev_run() -> bool {
    std::env::var_os("CLAUDE_DASHBOARD_FAKE_ROWS").is_some() || std::env::var_os("CLAUDE_DASHBOARD_SMOKE").is_some()
}

impl Dash {
    /// Whether a menu, popover, prompt or sheet covers the content.
    pub fn floats(&self) -> bool {
        self.ui.menu.is_some()
            || self.ui.tip.is_some()
            || self.ui.confirm.is_some()
            || self.ratio.open
            || self.profiles.adding.is_some()
            || self.profiles.adding_accounts.is_some()
            || self.wizard.is_some()
            || self.flow.kind != PromptKind::None
    }

    /// Everything the views show about `r` now.
    pub fn ui_row(&self, r: &DisplayRow) -> model::UiRow {
        let now = unix_now();
        let mut ui = model::to_ui_row(r, now, self.show_animals);
        model::set_animal_activity(&mut ui, self.last_changes.get(&r.account_id).copied());
        if let Some(e) = self.errors.get(&r.account_id) {
            ui.error = e.clone();
        }
        (ui.pinging, ui.ping_caption, ui.ping_failed) =
            ping::controller().ui_fields(&r.account_id, local_offset_at);
        model::set_plan(&mut ui, r, &self.critical_params(), now);
        ui
    }

    fn critical_params(&self) -> claude_dashboard_core::critical::CriticalParameters {
        claude_dashboard_core::critical::parameters_from(&self.settings, ratio::current().x)
    }

    /// The rows in the order the accounts are stored, for the lists and menus that keep it
    /// (macOS `accountStore.accounts`).
    pub fn stored_rows(&self) -> Vec<&DisplayRow> {
        let accounts = profiles::get().accounts();
        let mut rows: Vec<_> = self.rows.iter().collect();
        rows.sort_by_key(|r| accounts.iter().position(|a| a.id == r.account_id).unwrap_or(usize::MAX));
        rows
    }

    /// The accounts of the profile picked on Overview; `None` = all.
    pub fn overview_scope_ids(&self) -> Option<HashSet<String>> {
        let OverviewScope::Profile(id) = &self.overview_scope else { return None };
        profiles::get().store().profile(id).map(|p| p.account_ids.into_iter().collect())
    }

    /// The row behind the tray icon: the selected profile's.
    fn tray_row(&self) -> Option<DisplayRow> {
        profiles::get().menu_bar_row(&self.rows, unix_now())
    }

    /// The yellow flyout banner while an update downloads or installs.
    pub fn update_banner(&self) -> Option<String> {
        use updater::UpdateState as S;
        matches!(self.update, S::Downloading | S::Installing).then(|| updater::status_text(&self.update))
    }

    /// "Sync failing for alice · last success 14:02": the tray's account expired, or its last
    /// three refreshes failed (macOS `menuBarSyncFailing`).
    pub fn sync_banner(&self) -> Option<String> {
        let r = self.tray_row()?;
        let expired = r.status == claude_dashboard_core::model::AccountStatus::Expired;
        let failing = expired || self.failures.get(&r.account_id).is_some_and(|n| *n >= 3);
        failing.then(|| sync_error_text(&profiles::shown(&r.name), r.last_synced_unix, unix_now(), local_offset_at))
    }

    /// Whether the account page's Ping can run (macOS `canPing`): an active account with an
    /// organization and a saved key, while no ping for it runs.
    pub fn can_ping(&self, r: &DisplayRow) -> bool {
        let id = &r.account_id;
        r.status == AccountStatus::Active
            && !ping::controller().is_in_flight(id)
            && (dev_run()
                || profiles::get().accounts().iter().any(|a| a.id == *id && a.org_id.is_some() && a.session_key.is_some()))
    }

    pub fn update_busy(&self) -> bool {
        use updater::UpdateState as S;
        matches!(self.update, S::Checking | S::Downloading | S::Installing)
    }
}

/// The date is added when the last success was not today; no clause when it never synced.
fn sync_error_text(name: &str, last: Option<f64>, now: f64, offset_at: fn(f64) -> f64) -> String {
    let head = format!("Sync failing for {name}");
    let Some(t) = last else { return head };
    let day = |t: f64| ((t + offset_at(t)) / 86_400.0).floor();
    let when = if day(t) == day(now) {
        ping::clock(t, offset_at(t))
    } else {
        ping_log_view::abbreviated_date_time(t + offset_at(t))
    };
    format!("{head} \u{b7} last success {when}")
}

/// Builds the state entity. Call once, on the UI thread.
pub fn install(cx: &mut App, tx: Sender<Nudge>) {
    let _ = NUDGE.set(Mutex::new(tx));
    let ui = crate::ui::UiState::new(cx);
    let settings = settings::load();
    // Reads Claude Code's own files; a dev run gets a sandbox instead.
    profiles::init(!dev_run());
    let entity = cx.new(|_| Dash {
        rows: Vec::new(),
        candidates_seen: false,
        last_changes: HashMap::new(),
        failures: HashMap::new(),
        errors: HashMap::new(),
        resynced: HashMap::new(),
        refreshing: false,
        resync_progress: None,
        pane: Pane::Dashboard,
        window: 0,
        show_animals: settings_general::show_burn_animals(),
        general: General { auto_refresh: true, minutes: 5, auto_update: true, ..General::default() },
        launch_error: None,
        overview_speed: settings.overview_chart_mode == settings::OVERVIEW_MODE_SPEED,
        overview_step: settings.overview_speed_step_minutes,
        overview_scope: OverviewScope::from_stored(&settings.overview_scope, &profiles::get().store().profiles()),
        profiles: Default::default(),
        settings,
        flow: CcFlow::default(),
        desktop_switching: false,
        desktop_differs: false,
        muted: Vec::new(),
        ping_log: Vec::new(),
        switch_log: Vec::new(),
        recent_pings: Vec::new(),
        ratio: RatioView::default(),
        update: updater::UpdateState::Idle,
        update_latest: None,
        installed: false,
        history: None,
        overview: None,
        wizard: None,
        ui,
    });
    DASH.with(|d| *d.borrow_mut() = Some(entity));
    cd_state::init(!dev_run());
    reload_muted();
    std::thread::spawn(|| {
        let (auto_refresh, minutes) = settings_general::current_auto_refresh();
        let g = General {
            auto_refresh,
            minutes: minutes as i64,
            launch: !dev_run() && settings_general::launch_is_enabled(),
            auto_ping: settings_general::auto_ping_enabled(),
            desktop_switch: settings_general::switch_desktop_enabled(),
            desktop_auto: settings_general::auto_switch_desktop_enabled(),
            auto_update: settings_general::auto_update_enabled(),
        };
        post(move |cx| with(cx, |d, _| d.general = g));
    });
    ping::set_on_change(|| {
        post(|cx| {
            with(cx, |_, _| ());
            load_recent_pings(cx);
        })
    });
    if !dev_run() {
        // The flames and the X button depend on X.
        ratio::spawn(|_| post(|cx| with(cx, |_, _| ())));
    }
}

// ---- navigation ----

/// Selects a pane; charts and logs load when their pane opens and are dropped when it closes.
pub fn go(cx: &mut App, pane: Pane) {
    let old = with(cx, |d, _| {
        d.ui.menu = None;
        d.profiles.renaming = None;
        std::mem::replace(&mut d.pane, pane.clone())
    });
    if old == pane {
        return;
    }
    match old {
        Pane::Account(_) => history::close(cx),
        Pane::Overview => overview::close(cx),
        // Help opens unfiltered next time.
        Pane::Help => {
            let input = with(cx, |d, _| d.ui.help_input.clone());
            input.update(cx, |i, cx| i.set_text("", cx));
        }
        _ => {}
    }
    match &pane {
        Pane::Account(id) => {
            let window = with(cx, |d, _| {
                d.ui.account_scroll.set_offset(Default::default());
                d.recent_pings.clear();
                d.window
            });
            history::open(cx, id, window);
            load_recent_pings(cx);
        }
        Pane::Overview => overview::open(cx),
        Pane::PingLog => load_ping_log(cx),
        Pane::SwitchLog => load_switch_log(),
        Pane::Profiles => profile_actions::load_folders(),
        Pane::General => reload_launch(),
        _ => {}
    }
}

/// A sidebar click: another account's page starts on its 5h chart, not on the window last picked
/// elsewhere (macOS `selectFromSidebar`).
pub fn go_from_sidebar(cx: &mut App, pane: Pane) {
    if dash().read(cx).pane != pane {
        with(cx, |d, _| d.window = 0);
    }
    go(cx, pane);
}

/// Opens an account's page on a usage window (macOS `openAccount(_:window:)`); a gauge click
/// on the page itself moves its chart.
pub fn open_account(cx: &mut App, id: &str, window: i64) {
    with(cx, |d, _| d.window = window);
    if dash().read(cx).pane == Pane::Account(id.to_string()) {
        history::open(cx, id, window);
    } else {
        go(cx, Pane::Account(id.to_string()));
    }
}

// ---- refresh results ----

/// The single fan-out for one refresh result: the rows, the tray ring and the open charts.
pub fn apply_output(cx: &mut App, out: refresh::RefreshOutput) {
    eprintln!("refresh: {} rows, peak {:.0}%", out.rows.len(), out.peak);
    let gone = with(cx, |d, _| {
        d.rows = out.rows;
        // Only a fetched account gets a new error line; the others keep theirs.
        for id in &out.fetched {
            d.errors.remove(id);
            let expired = d.rows.iter().any(|r| r.account_id == *id && r.status == AccountStatus::Expired);
            if let Some(rejected) = d.resynced.remove(id).filter(|_| expired) {
                d.errors.insert(id.clone(), rejected);
            }
        }
        d.last_changes = out.last_changes;
        d.refreshing = false;
        d.candidates_seen = true;
        d.desktop_differs = cd_state::differs();
        d.settings = settings::load();
        matches!(&d.pane, Pane::Account(id) if !d.rows.iter().any(|r| r.account_id == *id))
    });
    if gone {
        // The selected account was removed: fall back to Dashboard.
        go(cx, Pane::Dashboard);
    }
    history::on_refresh(cx);
    overview::on_refresh(cx);
    update_tray(cx);
    animal_clock::sync(cx);
    remind_free_resets(cx);
}

/// Notifies about the free Full resets that should be pressed now (macOS `remindFreeResets`).
fn remind_free_resets(cx: &App) {
    if !dev_run() {
        let d = dash().read(cx);
        reset_reminder::check(&d.rows, &d.critical_params(), unix_now());
    }
}

/// The tray ring and tooltip: the macOS menu-bar row. While its refreshes fail, a red sync mark
/// and the flyout banner's text instead.
pub fn update_tray(cx: &App) {
    let d = dash().read(cx);
    let bar = d.tray_row();
    let failing = d.sync_banner();
    tray::update_label(
        bar.as_ref().and_then(|r| r.five_hour.as_ref()).map(|w| w.utilization),
        failing.as_ref().unwrap_or(&model::tray_tooltip(bar.as_ref(), unix_now())),
        failing.is_some(),
    );
}

/// Every second: redraws the countdowns and the tray tooltip. Every 5 s: reminds about free
/// resets that became due, and refreshes everything while an active window's reset passed more
/// than 10 s ago, so a failed fetch is tried again (macOS `checkResetTriggers`).
pub fn start_clock(cx: &mut App) {
    cx.spawn(async move |cx| {
        let mut ticks = 0u32;
        loop {
            cx.background_executor().timer(std::time::Duration::from_secs(1)).await;
            ticks = ticks.wrapping_add(1);
            cx.update(|cx| {
                if shell::any_open() {
                    with(cx, |_, _| ());
                }
                update_tray(cx);
                if ticks.is_multiple_of(5) && !dev_run() {
                    let d = dash().read(cx);
                    if !d.refreshing && refresh::any_reset_passed(&d.rows, unix_now()) {
                        nudge(Nudge::All);
                    }
                    remind_free_resets(cx);
                }
            });
        }
    })
    .detach();
}

/// Background loop: refresh now, then every Auto Refresh interval (re-read each
/// cycle, so a settings change applies without restart) or whenever nudged. A
/// `Nudge::One` cycle fetches only that account and keeps the other rows (and their
/// burn projections) from the previous output.
pub fn spawn_refresh_loop(
    rx: std::sync::mpsc::Receiver<refresh::Nudge>,
    tx: std::sync::mpsc::Sender<refresh::Nudge>,
) {
    use refresh::Nudge;
    std::thread::spawn(move || {
        let mut prev: Vec<claude_dashboard_core::rows::DisplayRow> = Vec::new();
        let mut tracker = claude_dashboard_core::burn_rate::BurnRateTracker::default();
        // Burn-animal activity: only real fetches feed it; each output carries its last changes.
        let mut animals = claude_dashboard_core::animal_display::AnimalActivityTracker::new();
        let mut timer = refresh::AutoTimer::default();
        let mut poll = refresh::FastPoll::default();
        let mut poll_targets: Vec<String> = Vec::new();
        // Fast refresh (contract "Fast refresh"): accounts burning at cheetah or rocket, every 60 s.
        let mut burn_poll = refresh::FastPoll::default();
        let mut burn_targets: Vec<String> = Vec::new();
        let mut fails: HashMap<String, u32> = HashMap::new();
        // The stored accounts show at once; their usage follows with the first refresh.
        if let Ok(accounts) = claude_dashboard_core::store::load_accounts() {
            let out = refresh::relabel(&prev, &accounts, unix_now());
            prev = out.rows.clone();
            post(move |cx| apply_output(cx, out));
        }
        let mut jobs = vec![Nudge::All];
        loop {
            // `coalesce` drops `Reschedule`: an empty batch just waits again below,
            // with the interval re-read from settings.
            for job in std::mem::take(&mut jobs) {
                if job == Nudge::Reschedule {
                    continue;
                }
                let now = unix_now();
                if job.fetches() {
                    // The header Refresh buttons stay disabled until apply_output.
                    post(|cx| with(cx, |d, _| d.refreshing = true));
                }
                let mut out = match &job {
                    Nudge::Local | Nudge::Evaluate => match claude_dashboard_core::store::load_accounts() {
                        Ok(accounts) => refresh::relabel(&prev, &accounts, now),
                        Err(e) => refresh::merge_errors(&prev, Err(e.to_string()), now),
                    },
                    Nudge::All | Nudge::Reschedule => {
                        let fresh = refresh::refresh_once(now);
                        let fetched = fresh.is_ok();
                        let mut out = refresh::merge_errors(&prev, fresh, now);
                        // Only a real fetch is a new measurement; a failed refresh keeps the previous projections.
                        if fetched {
                            refresh::apply_projections(&mut tracker, &mut out.rows, now);
                            animal_assets::record_activity(&mut animals, &out.rows, animal_assets::monotonic_now());
                        }
                        out
                    }
                    Nudge::One(_) | Nudge::Some(_) => {
                        let ids = match &job {
                            Nudge::One(id) => vec![id.clone()],
                            Nudge::Some(ids) => ids.clone(),
                            _ => Vec::new(),
                        };
                        let mut out = refresh::refresh_some(&ids, &prev, now);
                        if out.rows != prev {
                            for i in 0..out.rows.len() {
                                if ids.contains(&out.rows[i].account_id) {
                                    refresh::apply_projections(&mut tracker, &mut out.rows[i..=i], now);
                                    animal_assets::record_activity(&mut animals, &out.rows[i..=i], animal_assets::monotonic_now());
                                }
                            }
                        }
                        out
                    }
                };
                count_failures(&mut fails, &out.rows, &out.fetched);
                out.peak = claude_dashboard_core::rows::peak_utilization(&out.rows);
                // Claude Code: each profile copies its active login into its vault and recomputes
                // what Switch can do (macOS `refreshClaudeCodeSwitchState`, part of every refresh).
                let coordinator = profiles::get();
                coordinator.refresh_switch_state();
                // Claude Desktop: same, plus whether it differs from Default's account.
                if cd_state::switcher().is_some() {
                    let accounts = coordinator.accounts();
                    let active = accounts.iter().find(|a| coordinator.is_active(&a.id, DEFAULT_PROFILE_ID));
                    cd_state::refresh(&accounts, active.and_then(|a| a.account_uuid.as_deref()));
                }
                // Auto Switch after every refresh (macOS `refreshAll` -> `runAutoSwitch`), then the
                // 60 s poll of each profile's active account while it is near a limit.
                poll_targets = run_auto_switch(&mut out, now, job != Nudge::Local);
                poll.update(!poll_targets.is_empty(), std::time::Instant::now());
                burn_targets = refresh::burn_fast_ids(&out.rows, claude_dashboard_core::settings::load().auto_refresh_enabled);
                burn_poll.update(!burn_targets.is_empty(), std::time::Instant::now());
                if job == Nudge::All {
                    poll.rearm(std::time::Instant::now());
                    burn_poll.rearm(std::time::Instant::now());
                }
                // Auto Ping on this refresh's own fetches (macOS `refreshAll`); never in dev runs.
                let enabled = !dev_run() && claude_dashboard_core::settings::load().auto_ping_enabled;
                let targets = ping::controller().claim_targets(&out.candidates, enabled, now);
                spawn_auto_pings(targets, tx.clone());
                prev = out.rows.clone();
                // After auto switch, which can rebuild `out` (relabel) without them.
                out.last_changes = animal_assets::last_changes(&animals, &out.rows);
                let failures = fails.clone();
                post(move |cx| {
                    with(cx, |d, _| d.failures = failures);
                    apply_output(cx, out)
                });
            }
            // The Auto Refresh tick keeps its own schedule: nudged refreshes never push it
            // back; a `Reschedule` (settings change) or the tick itself restarts it.
            let interval = refresh::loop_timeout(&claude_dashboard_core::settings::load());
            let tick = timer.wait(interval, std::time::Instant::now());
            let now = std::time::Instant::now();
            let wait = [tick, poll.wait(now), burn_poll.wait(now)].into_iter().flatten().min();
            let batch = match wait {
                Some(t) => match rx.recv_timeout(t) {
                    Ok(n) => pending(n, &rx),
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                        let now = std::time::Instant::now();
                        if timer.wait(interval, now).is_some_and(|left| left.is_zero()) {
                            timer.restart(interval, now);
                            vec![Nudge::All]
                        } else {
                            // Each poll fetches only its own accounts (macOS `refreshAll(only:)`):
                            // Claude Code's near a limit, and the fast-burning ones. Both are
                            // fired so each keeps its schedule; one fetch covers both.
                            let cc: &[String] = if poll.fire(now) { &poll_targets } else { &[] };
                            let burn: &[String] = if burn_poll.fire(now) { &burn_targets } else { &[] };
                            refresh::poll_nudge(cc, burn).into_iter().collect()
                        }
                    }
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
                },
                // Auto refresh off: wait for a nudge only.
                None => match rx.recv() {
                    Ok(n) => pending(n, &rx),
                    Err(_) => return,
                },
            };
            if batch.contains(&Nudge::Reschedule) {
                let interval = refresh::loop_timeout(&claude_dashboard_core::settings::load());
                timer.restart(interval, std::time::Instant::now());
                refresh::stop_burn_poll_if_off(interval, &mut burn_poll, &mut burn_targets, std::time::Instant::now());
            }
            jobs = refresh::coalesce(batch);
        }
    });
}


/// Counts failed fetches in a row; a rejected session is one, a skipped account keeps its count.
fn count_failures(fails: &mut HashMap<String, u32>, rows: &[DisplayRow], fetched: &[String]) {
    for r in rows.iter().filter(|r| fetched.contains(&r.account_id)) {
        if r.error.is_some() || r.status == AccountStatus::Expired {
            *fails.entry(r.account_id.clone()).or_default() += 1;
        } else {
            fails.remove(&r.account_id);
        }
    }
}

/// The first nudge plus whatever else is already queued (not yet folded: the loop reads
/// `Reschedule` out of it before `coalesce` drops it).
fn pending(first: Nudge, rx: &std::sync::mpsc::Receiver<Nudge>) -> Vec<Nudge> {
    let mut all = vec![first];
    all.extend(rx.try_iter());
    all
}

/// Refresh thread: with `evaluate`, every profile's auto switch on this refresh's rows (macOS
/// `runAutoSwitch`), Default first; a switch in Default moves the badge in `out`. Returns the
/// accounts the 60 s poll should fetch: each profile's active account while it is near a limit.
fn run_auto_switch(out: &mut refresh::RefreshOutput, now: f64, evaluate: bool) -> Vec<String> {
    let c = profiles::get();
    let params = claude_dashboard_core::critical::parameters_from(&settings::load(), ratio::current().x);
    let logs = profiles::five_hour_logs(now);
    let switched = std::cell::Cell::new(false);
    let perform = |profile_id: &str, account_id: &str| {
        if profile_id != DEFAULT_PROFILE_ID {
            return c.perform_auto_switch(profile_id, account_id);
        }
        // The Switch buttons are disabled meanwhile (macOS `isSwitchingClaudeCode`).
        post(|cx| cc_set_switching(cx, true));
        let result = c.perform_auto_switch(profile_id, account_id);
        if result.is_ok() {
            switched.set(true);
            cd_run::look_ahead(account_id, &c.accounts(), now);
        }
        post(|cx| cc_set_switching(cx, false));
        result
    };
    if evaluate {
        c.evaluate_all(
            &|p| c.planner_accounts(p, &out.rows, &params, now, &logs),
            &mut |n| (uuid::Uuid::new_v4().as_u128() % n.max(1) as u128) as usize,
            &perform,
        );
    }
    if switched.get() {
        out.rows = refresh::relabel(&out.rows, &c.accounts(), now).rows;
    }
    c.auto_switch_poll_ids(&|p| c.planner_accounts(p, &out.rows, &params, now, &logs)).into_iter().collect()
}

/// Pings the claimed accounts in parallel on a worker, then refreshes them in one pass
/// (macOS `runAutoPings`). A claim whose ping never ran (one was already running) is released.
fn spawn_auto_pings(targets: Vec<ping::PingTarget>, tx: std::sync::mpsc::Sender<refresh::Nudge>) {
    if targets.is_empty() {
        return;
    }
    std::thread::spawn(move || {
        std::thread::scope(|s| {
            for t in &targets {
                s.spawn(move || {
                    if ping::run_ping(t, claude_dashboard_core::ping_log::PingTrigger::Auto).is_none() {
                        ping::controller().release_claim(&t.account_id);
                    }
                });
            }
        });
        let _ = tx.send(refresh::Nudge::Some(targets.into_iter().map(|t| t.account_id).collect()));
    });
}


// ---- logs ----

/// Tools > Ping Log: reads it on a worker, names from the current rows. Dev runs show none.
pub fn load_ping_log(cx: &App) {
    let names = row_names(cx);
    std::thread::spawn(move || {
        let entries = read_pings(claude_dashboard_core::ping_log::MAX_ENTRIES);
        post(move |cx| with(cx, |d, _| d.ping_log = ping_log_view::rows(&entries, &names, local_offset_at)));
    });
}

fn row_names(cx: &App) -> HashMap<String, String> {
    dash().read(cx).rows.iter().map(|r| (r.account_id.clone(), profiles::shown(&r.name))).collect()
}

fn read_pings(limit: usize) -> Vec<claude_dashboard_core::ping_log::PingLogEntry> {
    if dev_run() {
        return ping_log_view::fake_entries(unix_now());
    }
    claude_dashboard_core::ping_log::PingLogStore::open().map(|log| log.fetch(limit)).unwrap_or_default()
}

/// The account page's five newest pings.
pub fn load_recent_pings(cx: &App) {
    const COUNT: usize = 5;
    let Pane::Account(id) = dash().read(cx).pane.clone() else { return };
    let names = row_names(cx);
    std::thread::spawn(move || {
        let mut entries = read_pings(claude_dashboard_core::ping_log::MAX_ENTRIES);
        entries.retain(|e| e.account_id == id);
        entries.truncate(COUNT);
        post(move |cx| {
            with(cx, |d, _| {
                if d.pane == Pane::Account(id) {
                    d.recent_pings = ping_log_view::rows(&entries, &names, local_offset_at);
                }
            })
        });
    });
}

pub fn clear_ping_log() {
    std::thread::spawn(|| {
        if !dev_run() {
            if let Ok(mut log) = claude_dashboard_core::ping_log::PingLogStore::open() {
                log.clear();
            }
        }
        ping::controller().clear_latest();
        post(|cx| load_ping_log(cx));
    });
}

/// Tools > Switch Log: reads it on a worker. Dev runs show made-up rows.
pub fn load_switch_log() {
    std::thread::spawn(|| {
        let entries = if dev_run() {
            switch_log_view::fake_rows(unix_now())
        } else {
            claude_dashboard_core::auto_switch_log::AutoSwitchLogStore::open()
                .map(|log| log.fetch_with_ids(claude_dashboard_core::auto_switch_log::MAX_ENTRIES))
                .unwrap_or_default()
        };
        post(move |cx| with(cx, |d, _| d.switch_log = entries));
    });
}

pub fn clear_switch_log() {
    std::thread::spawn(|| {
        if !dev_run() {
            if let Ok(log) = claude_dashboard_core::auto_switch_log::AutoSwitchLogStore::open() {
                log.clear();
            }
        }
        load_switch_log();
    });
}

/// Loads the X history for the picked range.
pub fn load_ratio(cx: &App) {
    let range = dash().read(cx).ratio.range;
    std::thread::spawn(move || {
        let points = if dev_run() { Vec::new() } else { ratio::history(range, unix_now()) };
        post(move |cx| {
            with(cx, |d, _| {
                d.ratio.chart = ratio::chart(&points, crate::chart::local_offset);
                d.ratio.points = points;
                d.ratio.hover = None;
            })
        });
    });
}

// ---- auto switch settings ----

/// Saves a settings change and redraws.
fn edit_settings(cx: &mut App, f: impl FnOnce(&mut settings::Settings)) {
    let _ = settings::update(f);
    with(cx, |d, _| d.settings = settings::load());
}

pub fn set_critical_setting(cx: &mut App, key: &'static str, value: i64) {
    edit_settings(cx, |s| settings_general::apply_critical_setting(s, key, value));
}

/// Overview's chart, speed step and accounts are remembered (macOS `@AppStorage`).
pub fn set_overview_speed(cx: &mut App, on: bool) {
    edit_settings(cx, |s| {
        s.overview_chart_mode = if on { settings::OVERVIEW_MODE_SPEED } else { settings::OVERVIEW_MODE_USAGE }.into()
    });
    with(cx, |d, _| d.overview_speed = on);
    overview::update(cx, |o| o.speed = on);
}

pub fn set_overview_step(cx: &mut App, minutes: i64) {
    edit_settings(cx, |s| s.overview_speed_step_minutes = minutes);
    with(cx, |d, _| d.overview_step = minutes);
    overview::update(cx, |o| o.step_min = minutes);
}

pub fn set_overview_scope(cx: &mut App, scope: OverviewScope) {
    edit_settings(cx, |s| s.overview_scope = scope.stored().to_string());
    let ids = with(cx, |d, _| {
        d.overview_scope = scope;
        d.overview_scope_ids()
    });
    overview::update(cx, |o| o.set_scope(ids));
}

pub fn set_critical_zone(cx: &mut App, zone: &str) {
    edit_settings(cx, |s| settings_general::apply_critical_zone(s, zone));
}

// ---- Claude Code Switch flow (macOS `requestSwitchClaudeCode` / `switchClaudeCode`) ----

/// Shows a prompt (`None` hides it). With no window open it opens the main one.
pub fn cc_prompt(cx: &mut App, kind: PromptKind, title: &str, text: &str) {
    with(cx, |d, _| {
        d.flow.kind = kind;
        d.flow.title = title.to_string();
        d.flow.text = text.to_string();
    });
    if kind != PromptKind::None && cc_flow::needs_main_window(shell::flyout_open(), shell::main_open()) {
        shell::show_main(cx);
    }
}

pub fn cc_message(cx: &mut App, text: &str) {
    cc_prompt(cx, PromptKind::Message, cc_flow::MESSAGE_TITLE, text);
}

/// The prompt's browser wait cancels this flag (a Claude Code or a Desktop switch).
pub fn cc_set_cancel(cx: &mut App, cancel: Option<Arc<AtomicBool>>) {
    with(cx, |d, _| d.flow.cancel = cancel);
}

/// "Close Claude Desktop?" for `id`: the only way to a Desktop quit.
pub fn cd_ask_close(cx: &mut App, id: String) {
    with(cx, |d, _| d.flow.desktop_pending = Some(id));
    cc_prompt(cx, PromptKind::CloseDesktop, cd_flow::CLOSE_TITLE, cd_flow::CLOSE_MESSAGE);
}

/// A Claude Code switch runs (its worker owns the prompt slot and the cancel flag).
pub fn cc_is_switching(cx: &App) -> bool {
    dash().read(cx).flow.switching()
}

/// One switch starts or ends; the buttons stay disabled while any runs.
pub fn cc_set_switching(cx: &mut App, on: bool) {
    with(cx, |d, _| d.flow.running = if on { d.flow.running + 1 } else { d.flow.running.saturating_sub(1) });
}

fn row_name(r: &DisplayRow) -> String {
    r.email.clone().filter(|e| !e.is_empty()).unwrap_or_else(|| r.name.clone())
}

/// Every Switch button: while the account the profile's Claude Code uses now still has quota
/// left, ask first; otherwise switch straight away. Claude Desktop follows Default only.
pub fn cc_request(cx: &mut App, id: String, profile_id: String) {
    // A Desktop switch owns the prompt slot and the cancel flag until it finishes.
    if cd_state::is_busy() {
        return;
    }
    // Desktop's state as of this press; the box shows only while it runs.
    let running = profile_id == DEFAULT_PROFILE_ID && cd_run::desktop_running();
    let ticked = cd_flow::initial_tick(cd_run::enabled(), running);
    let rows = with(cx, |d, _| {
        d.flow.ticked = ticked;
        d.flow.was_running = running;
        d.rows.clone()
    });
    let active = rows.iter().find(|r| profiles::get().is_active(&r.account_id, &profile_id));
    if let (Some(active), Some(target)) = (active, rows.iter().find(|r| r.account_id == id)) {
        let usage = active.five_hour.as_ref().zip(active.seven_day.as_ref()).map(|(f, s)| (f.utilization, s.utilization));
        if active.account_id != id && cc_flow::needs_confirm(usage) {
            let (five, seven) = usage.unwrap_or_default();
            let text = cc_flow::confirm_message(&row_name(active), five, seven, &row_name(target));
            with(cx, |d, _| d.flow.pending = Some((id, profile_id)));
            cc_prompt(cx, PromptKind::Confirm, cc_flow::CONFIRM_TITLE, &text);
            return;
        }
    }
    cc_start(cx, id, profile_id);
}

/// Takes the switch slot for a worker: its cancel flag, or `None` while another one runs.
fn cc_claim(cx: &mut App) -> Option<Arc<AtomicBool>> {
    if cc_is_switching(cx) || cd_state::is_busy() {
        return None;
    }
    let cancel = Arc::new(AtomicBool::new(false));
    with(cx, |d, _| d.flow.cancel = Some(cancel.clone()));
    cc_set_switching(cx, true);
    Some(cancel)
}

fn cc_start(cx: &mut App, id: String, profile_id: String) {
    let Some(profile) = profiles::get().store().profile(&profile_id) else { return };
    let Some(cancel) = cc_claim(cx) else { return };
    // The Switch Log row: names and usage as they were before the switch.
    let rows = dash().read(cx).rows.clone();
    let (ticked, was_running) = with(cx, |d, _| (d.flow.ticked, d.flow.was_running));
    std::thread::spawn(move || {
        let before = profiles::planner_accounts(&profile, &rows, unix_now());
        let result = cc_run(&id, &profile_id, before, &cancel);
        let switched = matches!(result, Some(Ok(_)));
        let message = result.map(|r| r.unwrap_or_else(|e| e));
        // Claude Desktop, only after a Claude Code switch in Default (macOS
        // `switchClaudeCodeThenDesktop`).
        let in_default = switched && profile_id == DEFAULT_PROFILE_ID;
        let mut desktop_pending = None;
        let message = match cd_flow::after_cc_switch(in_default, ticked, cd_run::enabled(), was_running) {
            cd_flow::DesktopStep::RunNow => match cd_run::run_now(&id, &cancel) {
                Some(d) => Some(cd_flow::join(message.as_deref(), &d)),
                None => message,
            },
            cd_flow::DesktopStep::AskClose => {
                desktop_pending = Some(id.clone());
                message
            }
            cd_flow::DesktopStep::None => message,
        };
        nudge(Nudge::Local);
        post(move |cx| {
            with(cx, |d, _| {
                d.flow.desktop_pending = desktop_pending;
                d.flow.scroll_top = switched;
            });
            cc_finish(cx, message);
        });
    });
}

/// Worker: signs the account in first when the profile has no usable login of it, then
/// switches. `None`: nothing to show (the user cancelled the browser wait, or an auto switch
/// has the profile now). A cancel is not logged; everything else is, by the coordinator.
fn cc_run(
    id: &str,
    profile_id: &str,
    before: Vec<claude_dashboard_core::auto_switch::Account>,
    cancel: &AtomicBool,
) -> Option<Result<String, String>> {
    let switch = profiles::get().begin_manual_switch(profile_id, id, before)?;
    if switch.needs_sign_in() {
        match browser_sign_in(id, cancel) {
            Ok(entry) => {
                if let Err(e) = switch.store_login(&entry) {
                    return Some(Err(switch.fail(e)));
                }
            }
            Err(message) => return message.map(|m| Err(switch.fail(m))),
        }
    }
    Some(switch.switch())
}

/// Worker: opens the account's browser profile on Claude's consent page and waits for the
/// login, first asking which profile when the account stores none. `Err(None)` when the user
/// cancelled.
pub fn browser_sign_in(id: &str, cancel: &AtomicBool) -> Result<VaultEntry, Option<String>> {
    let accounts = profiles::get().accounts();
    let account = accounts.iter().find(|a| a.id == id).ok_or(None)?;
    let Some(email) = account.email.clone().filter(|e| !e.is_empty()) else {
        return Err(Some(cc_flow::resync_first_message(&account.name)));
    };
    let own = login_place::own(account);
    let place = match own.clone() {
        Some(place) => place,
        None => {
            let places = if dev_run() { fake_places() } else { login_place::current(account, &extension_sources()) };
            if places.is_empty() {
                return Err(Some(cc_flow::NO_BROWSER_PROFILE.into()));
            }
            ask_place(&email, places, cancel).ok_or(None)?
        }
    };
    let waiting = cc_flow::waiting_text(&place.label(), &email);
    let on_awaiting = || post(move |cx| cc_prompt(cx, PromptKind::Waiting, cc_flow::WAITING_TITLE, &waiting));
    if dev_run() {
        on_awaiting();
        std::thread::sleep(std::time::Duration::from_secs(5));
        return Err(Some("The browser sign-in is off in dev runs.".into()));
    }
    let input = cc_login::ProvisionInput {
        email: email.clone(),
        browser: place.browser.clone(),
        profile_dir: place.profile_dir.clone(),
    };
    match cc_login::provision(&input, cancel, on_awaiting, &cc_login::RealDeps, cc_login::BROWSER_TIMEOUT) {
        Ok(_) if cancel.load(Ordering::SeqCst) => Err(None),
        Ok(entry) => {
            if own.is_none() {
                login_place::remember(id, &place, &accounts);
            }
            Ok(entry)
        }
        Err(e) => Err(e.message(&email)),
    }
}

fn extension_sources() -> claude_dashboard_core::extension_sources::ExtensionSources {
    use claude_dashboard_core::extension_sources::{load, sources_path};
    load(&sources_path()).unwrap_or_default()
}

/// Worker: shows the picker and waits for a click. `None` when cancelled or left alone.
fn ask_place(email: &str, places: Vec<Place>, cancel: &AtomicBool) -> Option<Place> {
    let (tx, rx) = std::sync::mpsc::channel();
    let text = cc_flow::pick_text(email);
    post(move |cx| {
        with(cx, |d, _| {
            d.flow.places = places;
            d.flow.place_tx = Some(tx);
        });
        cc_prompt(cx, PromptKind::PickProfile, cc_flow::PICK_TITLE, &text);
    });
    let deadline = std::time::Instant::now() + cc_login::BROWSER_TIMEOUT;
    while !cancel.load(Ordering::SeqCst) && std::time::Instant::now() < deadline {
        match rx.recv_timeout(std::time::Duration::from_millis(100)) {
            Ok(place) => return Some(place),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return None,
        }
    }
    None
}

/// A click on one of the picker's profiles.
pub fn cc_pick(cx: &mut App, place: Place) {
    let tx = with(cx, |d, _| d.flow.place_tx.take());
    cc_hide(cx);
    if let Some(tx) = tx {
        let _ = tx.send(place);
    }
}

/// Dev runs: the picker's sample profiles.
fn fake_places() -> Vec<Place> {
    use claude_dashboard_core::model::Browser;
    use login_place::Evidence as E;
    let place = |browser, dir: &str, name: &str, google: Option<&str>, evidence| Place {
        browser,
        profile_dir: dir.into(),
        name: name.into(),
        google_email: google.map(Into::into),
        evidence,
    };
    vec![
        place(Browser::Chrome, "Profile 7", "Work", None, E::Extension),
        place(Browser::Chrome, "Default", "Home", Some("home@example.com"), E::None),
        place(Browser::Chrome, "Profile 1", "Client", Some("client@example.com"), E::None),
        place(Browser::Chrome, "Profile 3", "Person 3", None, E::None),
        place(Browser::Edge, "Default", "Default", None, E::None),
    ]
}

/// Renew Login / Sign In: a fresh browser sign-in saved as the profile's copy, without
/// switching Claude Code (macOS `renewClaudeCodeLogin`).
pub fn renew_login(cx: &mut App, id: String, profile_id: String) {
    let Some(cancel) = cc_claim(cx) else { return };
    std::thread::spawn(move || {
        let message = match profiles::get().begin_login_renewal(&profile_id, &id) {
            Err(message) => message,
            Ok(renewal) => match browser_sign_in(&id, &cancel) {
                Ok(entry) => Some(renewal.store_login(&entry).unwrap_or_else(|e| e)),
                Err(message) => message,
            },
        };
        nudge(Nudge::Local);
        post(move |cx| cc_finish(cx, message));
    });
}

/// The click on a login warning: why, with a Sign In button. Nothing when the login is usable.
pub fn ask_login(cx: &mut App, id: &str, profile_id: &str) {
    let Some(p) = profiles::get().login_prompt(id, profile_id) else { return };
    let (title, text) = (p.title, profiles::shown(&p.message));
    with(cx, |d, _| d.flow.login_pending = Some(p));
    cc_prompt(cx, PromptKind::Login, title, &text);
}

/// Shows the outcome. When a Desktop close waits (Desktop runs and the box was ticked), its
/// OK opens "Close Claude Desktop?": there is one prompt slot, so the two never stack.
fn cc_finish(cx: &mut App, message: Option<String>) {
    cc_set_switching(cx, false);
    with(cx, |d, _| d.flow.cancel = None);
    match message {
        Some(m) => cc_message(cx, &m),
        None => cc_hide(cx),
    }
}

pub fn cc_hide(cx: &mut App) {
    cc_prompt(cx, PromptKind::None, "", "");
}

/// The prompt's main button: Switch on the confirmation, OK on a message (then the Desktop
/// close prompt, if one waits), Close and Switch, or Sign In.
pub fn cc_ok(cx: &mut App) {
    match dash().read(cx).flow.kind {
        PromptKind::Confirm => {
            let pending = with(cx, |d, _| d.flow.pending.take());
            cc_hide(cx);
            if let Some((id, profile_id)) = pending {
                cc_start(cx, id, profile_id);
            }
        }
        PromptKind::Message => {
            let desktop = with(cx, |d, _| {
                if std::mem::take(&mut d.flow.scroll_top) {
                    for s in [&d.ui.cards_scroll, &d.ui.flyout_scroll, &d.ui.profile_scroll] {
                        s.set_offset(Default::default());
                    }
                }
                d.flow.desktop_pending.take()
            });
            match desktop {
                Some(id) => cd_ask_close(cx, id),
                None => cc_hide(cx),
            }
        }
        PromptKind::CloseDesktop => {
            let pending = with(cx, |d, _| d.flow.desktop_pending.take());
            cc_hide(cx);
            if let Some(id) = pending {
                cd_run::start(cx, id, true);
            }
        }
        PromptKind::Login => {
            let pending = with(cx, |d, _| d.flow.login_pending.take());
            cc_hide(cx);
            if let Some(p) = pending {
                renew_login(cx, p.account_id, p.profile_id);
            }
        }
        PromptKind::None | PromptKind::Waiting | PromptKind::PickProfile => {}
    }
}

/// Esc on a prompt: false when none is up, or only the browser wait (Esc must not end that).
pub fn cc_escape(cx: &mut App) -> bool {
    match dash().read(cx).flow.kind {
        PromptKind::None | PromptKind::Waiting => return false,
        PromptKind::Message => cc_ok(cx),
        _ => cc_cancel(cx),
    }
    true
}

/// Cancel: drops what the prompt was about, or stops waiting for the browser.
pub fn cc_cancel(cx: &mut App) {
    with(cx, |d, _| match d.flow.kind {
        PromptKind::Confirm => d.flow.pending = None,
        PromptKind::Waiting | PromptKind::PickProfile => {
            d.flow.place_tx = None;
            if let Some(c) = &d.flow.cancel {
                c.store(true, Ordering::SeqCst);
            }
        }
        PromptKind::CloseDesktop => d.flow.desktop_pending = None,
        PromptKind::Login => d.flow.login_pending = None,
        PromptKind::None | PromptKind::Message => {}
    });
    cc_hide(cx);
}

// ---- card and page actions ----

/// What a manual ping needs for account `id`: an active stored account with an org and a
/// session key (macOS `pingTarget`).
fn ping_target(id: &str) -> Option<ping::PingTarget> {
    use claude_dashboard_core::{model::AccountStatus, store};
    let a = store::load_accounts().ok()?.into_iter().find(|a| a.id == id)?;
    if a.status != AccountStatus::Active {
        return None;
    }
    let session_key = a.session_key.as_deref().and_then(store::decrypt_session_key)?;
    Some(ping::PingTarget { account_id: a.id, org_id: a.org_id?, session_key })
}


pub fn refresh_all(_: &mut App) {
    nudge(Nudge::All);
}

pub fn refresh_accounts(cx: &mut App, ids: Vec<String>) {
    if dev_run() {
        // Fake rows: hold the Refresh button busy for a moment.
        with(cx, |d, _| d.refreshing = true);
        cx.spawn(async move |cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(1200)).await;
            cx.update(|cx| with(cx, |d, _| d.refreshing = false));
        })
        .detach();
        return;
    }
    nudge(Nudge::Some(ids));
}

/// Pings `id`, then refreshes it only if the ping ran (macOS `pingNow`).
pub fn ping_now(id: String) {
    if dev_run() {
        eprintln!("ping {id}: skipped in a dev run");
        return;
    }
    std::thread::spawn(move || {
        let Some(target) = ping_target(&id) else { return };
        if ping::run_ping(&target, claude_dashboard_core::ping_log::PingTrigger::Manual).is_some() {
            nudge(Nudge::One(id));
        }
    });
}

/// The account page's "Open Usage Page" (macOS `UsagePage.open`).
pub fn open_usage_page(id: String) {
    if dev_run() {
        eprintln!("open usage page {id}: skipped in a dev run");
        return;
    }
    std::thread::spawn(move || {
        let Some(a) = claude_dashboard_core::store::load_accounts().ok().and_then(|all| all.into_iter().find(|a| a.id == id)) else { return };
        let sources = extension_sources();
        if !usage_page::open(&a, &sources, login_place::known(&a, &sources).as_ref()) {
            eprintln!("open usage page {id}: could not start the browser");
        }
    });
}

fn set_error(cx: &mut App, id: String, text: String) {
    with(cx, |d, _| d.errors.insert(id, text));
}

pub fn toggle_pin(cx: &mut App, id: String, pinned: bool) {
    if dev_run() {
        // Fake rows: flip the flags locally (the tray follows the pin).
        with(cx, |d, _| {
            for r in d.rows.iter_mut() {
                r.is_pinned = if r.account_id == id { pinned } else { r.is_pinned && !pinned };
            }
        });
        update_tray(cx);
        return;
    }
    std::thread::spawn(move || match pin::set_pinned(&id, pinned) {
        // Re-sort from the store; no fetch (macOS `togglePin`).
        Ok(()) => nudge(Nudge::Local),
        Err(e) => {
            eprintln!("pin failed: {e}");
            post(move |cx| set_error(cx, id, format!("Could not change the pin. {e}")));
        }
    });
}

/// Reads a fresh key for one account, then refreshes just it; a failure shows in its error
/// line. An account that must sign in again opens its browser profile; one whose key was
/// pasted opens the sheet to paste a new one.
pub fn resync_account(id: String) {
    // From the card, the account page or the flyout (closed first): the sheet is in the main window.
    let ask_key = || post(|cx| shell::from_flyout(cx, wizard::open_paste));
    if dev_run() {
        // Fake rows are not in the store; only the pasted one's sheet can be shown.
        post(move |cx| {
            let pasted = AccountKind::PastedKey.settings_label();
            if dash().read(cx).rows.iter().any(|r| r.account_id == id && r.kind_label == pasted) {
                shell::from_flyout(cx, wizard::open_paste);
            } else {
                eprintln!("resync {id}: skipped in a dev run");
            }
        });
        return;
    }
    std::thread::spawn(move || {
        let message = match resync::resync(&id, &resync::RealResyncEnv) {
            resync::ResyncOutcome::Updated => {
                expect_accepted(std::slice::from_ref(&id));
                // The card is active again before its usage arrives.
                nudge(Nudge::Local);
                nudge(Nudge::One(id));
                return;
            }
            resync::ResyncOutcome::Refreshed => {
                nudge(Nudge::One(id));
                return;
            }
            resync::ResyncOutcome::Failed(msg) => msg,
            resync::ResyncOutcome::NeedsKey(_) => return ask_key(),
            // If the browser won't launch, the card keeps the reason and its manual steps.
            resync::ResyncOutcome::NeedsLogin { reason, browser, profile_dir, profile } => {
                if resync::open_login_page(&browser, &profile_dir) {
                    resync::opened_message(&browser, &profile)
                } else {
                    reason
                }
            }
        };
        post(move |cx| set_error(cx, id, message));
        // An incomplete re-sync saved the key, so the account is active again.
        nudge(Nudge::Local);
    });
}

/// Worker: the re-synced `ids` say so on their card if the refresh finds the key rejected.
fn expect_accepted(ids: &[String]) {
    let texts: Vec<(String, String)> =
        ids.iter().filter_map(|id| Some((id.clone(), resync::rejected_after_refresh(id)?))).collect();
    post(move |cx| with(cx, |d, _| d.resynced.extend(texts)));
}

/// Settings > Accounts "Re-sync All": every account is re-read on a worker with
/// "Re-syncing… (n/total)" progress, then the ones that worked refresh in one pass.
pub fn resync_all(cx: &mut App) {
    let ids: Vec<String> = dash().read(cx).stored_rows().iter().map(|r| r.account_id.clone()).collect();
    if ids.is_empty() || dash().read(cx).resync_progress.is_some() {
        return;
    }
    with(cx, |d, _| d.resync_progress = Some(settings_accounts::progress_text(0, ids.len())));
    std::thread::spawn(move || {
        let show = |text: Option<String>| post(move |cx| with(cx, |d, _| d.resync_progress = text));
        if dev_run() {
            // Dev runs never touch the store: just walk the progress text.
            for done in 1..=ids.len() {
                std::thread::sleep(std::time::Duration::from_millis(500));
                show(Some(settings_accounts::progress_text(done, ids.len())));
            }
            show(None);
            return;
        }
        let results = resync::resync_all(&ids, &resync::RealResyncEnv, &|done, total| {
            show(Some(settings_accounts::progress_text(done, total)));
        });
        // NeedsLogin and NeedsKey included, but no browser or sheet opens: one window per expired
        // account would be a flood (macOS `resyncAll` opens none either).
        let failed: Vec<(String, String)> =
            results.iter().filter_map(|(id, o)| Some((id.clone(), o.failure_message()?.to_string()))).collect();
        let ok: Vec<String> =
            results.into_iter().filter(|(_, o)| o.failure_message().is_none()).map(|(id, _)| id).collect();
        post(move |cx| with(cx, |d, _| d.errors.extend(failed)));
        expect_accepted(&ok);
        show(None);
        nudge(Nudge::Local);
        if !ok.is_empty() {
            nudge(Nudge::Some(ok));
        }
    });
}

fn reload_muted() {
    std::thread::spawn(|| {
        let muted = settings_accounts::muted_sources();
        post(move |cx| with(cx, |d, _| d.muted = muted));
    });
}

/// The account's row goes at once, and its page closes.
fn drop_row(cx: &mut App, id: &str) {
    let gone = with(cx, |d, _| {
        d.rows.retain(|r| r.account_id != id);
        d.errors.remove(id);
        matches!(&d.pane, Pane::Account(open) if open == id)
    });
    if gone {
        go(cx, Pane::Dashboard);
    }
    update_tray(cx);
}

/// Settings > Accounts and the account page's "Remove Account…" share this path. No fetch.
pub fn delete_account(cx: &mut App, id: String) {
    if dev_run() {
        // Fake rows: the real store is left alone.
        return drop_row(cx, &id);
    }
    std::thread::spawn(move || {
        match settings_accounts::delete_account(&id) {
            Ok(_) => {
                // No refresh token outlives its account (macOS `forgetLogins`). Before
                // the coordinator re-reads the accounts: an empty list there deletes nothing.
                profiles::get().forget_account(&id);
                profiles::get().accounts_changed();
                if let Some(s) = cd_state::switcher() {
                    s.forget(&id);
                }
                post(move |cx| drop_row(cx, &id));
                nudge(Nudge::Local);
            }
            Err(e) => eprintln!("delete account failed: {e}"),
        }
        reload_muted();
    });
}

pub fn unmute(id: String) {
    std::thread::spawn(move || {
        if let Err(e) = settings_accounts::unmute(&id) {
            eprintln!("unmute failed: {e}");
        }
        reload_muted();
    });
}

// ---- Settings > General ----

/// Shows the new value now and saves it on the settings writer; `then` runs after a save.
fn save_general(
    cx: &mut App,
    show: impl FnOnce(&mut General),
    save: impl FnOnce() -> Result<(), String> + Send + 'static,
    then: Option<Nudge>,
) {
    with(cx, |d, _| show(&mut d.general));
    settings_general::writer().submit(move || match save() {
        Ok(()) => {
            if let Some(n) = then {
                nudge(n);
            }
        }
        Err(e) => eprintln!("save setting failed: {e}"),
    });
}

pub fn set_auto_refresh(cx: &mut App, on: bool) {
    // Reschedule: the loop re-reads the interval and restarts its wait; no fetch.
    save_general(cx, |g| g.auto_refresh = on, move || settings_general::set_auto_refresh_enabled(on), Some(Nudge::Reschedule));
}

pub fn set_minutes(cx: &mut App, minutes: i64) {
    let m = minutes.clamp(1, 60);
    save_general(cx, |g| g.minutes = m, move || settings_general::set_auto_refresh_minutes(m as u64), Some(Nudge::Reschedule));
}

/// Turning it on refreshes now, so idle accounts are pinged without waiting for the interval.
pub fn set_auto_ping(cx: &mut App, on: bool) {
    save_general(cx, |g| g.auto_ping = on, move || settings_general::set_auto_ping(on), on.then_some(Nudge::All));
}

pub fn set_desktop_switch(cx: &mut App, on: bool) {
    save_general(cx, |g| g.desktop_switch = on, move || settings_general::set_switch_desktop(on), None);
}

pub fn set_desktop_auto(cx: &mut App, on: bool) {
    save_general(cx, |g| g.desktop_auto = on, move || settings_general::set_auto_switch_desktop(on), None);
}

/// Turning it on checks now when the last daily check is a day old (macOS `restartBackgroundChecks`).
pub fn set_auto_update(cx: &mut App, on: bool) {
    let save = move || settings_general::set_auto_update(on).inspect(|()| wake_updater());
    save_general(cx, |g| g.auto_update = on, save, None);
}

pub fn set_launch(cx: &mut App, on: bool) {
    with(cx, |d, _| d.general.launch = on);
    if dev_run() {
        return; // the real registry
    }
    settings_general::writer().submit(move || {
        let error = launch_error(settings_general::set_launch_at_startup(on));
        // Re-read the real state so the toggle reflects what stuck.
        let actual = settings_general::launch_is_enabled();
        post(move |cx| {
            with(cx, |d, _| {
                d.general.launch = actual;
                d.launch_error = error;
            })
        });
    });
}

fn launch_error(result: Result<(), String>) -> Option<String> {
    result.err().map(|e| format!("Could not change Open at login: {e}"))
}

/// Re-reads Open at login: Task Manager can change it too (macOS `LaunchAtLoginController.refresh`,
/// run when Settings > General opens and when the window becomes active).
pub fn reload_launch() {
    if dev_run() {
        return;
    }
    settings_general::writer().submit(|| {
        let actual = settings_general::launch_is_enabled();
        post(move |cx| with(cx, |d, _| d.general.launch = actual));
    });
}

/// Display only: the burn-rate tracker is untouched.
pub fn set_show_animals(cx: &mut App, on: bool) {
    with(cx, |d, _| d.show_animals = on);
    animal_clock::sync(cx);
    settings_general::writer().submit(move || {
        if let Err(e) = settings_general::set_show_burn_animals(on) {
            eprintln!("save show burn animals failed: {e}");
        }
    });
}

pub fn reset_all_settings() {
    settings_general::writer().submit(|| match settings_general::reset_all() {
        Ok(state) => {
            // Only Default's auto switch, as on macOS: the other profiles keep theirs.
            profiles::get().store().update_auto_switch(DEFAULT_PROFILE_ID, |s| s.reset_to_defaults());
            // macOS turns Open at login off too. Never in dev runs: it is the real registry.
            let error = if dev_run() { None } else { launch_error(settings_general::set_launch_at_startup(false)) };
            let launch = !dev_run() && settings_general::launch_is_enabled();
            post(move |cx| {
                with(cx, |d, _| {
                    d.general = General {
                        auto_refresh: state.auto_refresh_enabled,
                        minutes: state.auto_refresh_minutes as i64,
                        launch,
                        auto_ping: state.auto_ping,
                        desktop_switch: state.switch_desktop,
                        desktop_auto: state.auto_switch_desktop,
                        auto_update: state.auto_update,
                    };
                    d.launch_error = error;
                    d.show_animals = state.show_burn_animals;
                    d.settings = settings::load();
                });
                animal_clock::sync(cx);
            });
            nudge(Nudge::Reschedule);
            // macOS `resetSettingsToDefaults` runs auto switch right away, and Auto-update is on again.
            nudge(Nudge::Evaluate);
            wake_updater();
        }
        Err(e) => eprintln!("reset settings failed: {e}"),
    });
}

// ---- updates ----

/// Process-wide claim on the download+install pipeline: the manual Install
/// button and the background auto-update must never run two at once (two
/// concurrent msiexec would fail with error 1618).
static UPDATE_IN_FLIGHT: AtomicBool = AtomicBool::new(false);

static UPDATE_WAKE: OnceLock<Mutex<Sender<()>>> = OnceLock::new();

/// The daily check looks at once whether it is due, instead of at its next hourly look.
fn wake_updater() {
    if let Some(tx) = UPDATE_WAKE.get() {
        let _ = tx.lock().unwrap_or_else(|e| e.into_inner()).send(());
    }
}

fn post_update_state(state: updater::UpdateState) {
    post(move |cx| {
        with(cx, |d, _| {
            // The Latest version row stays once a check has found a release (macOS `latestVersion`).
            if let Some(v) = updater::latest_version(&state) {
                d.update_latest = Some(v);
            }
            d.update = state;
        })
    });
}

/// Worker: download, hand off to the relauncher, then quit. Any failure is shown.
/// A second claimant does nothing; the claim is released on failure (on success the app quits).
fn download_and_apply(info: &claude_dashboard_core::update::UpdateInfo, exe: &std::path::Path) {
    use std::sync::atomic::Ordering;
    use updater::UpdateState as S;
    if UPDATE_IN_FLIGHT
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return;
    }
    post_update_state(S::Downloading);
    let result = updater::download(info, settings_general::APP_VERSION).and_then(|msi| {
        post_update_state(S::Installing);
        updater::apply(&msi, exe)
    });
    match result {
        Ok(()) => {
            post(|cx| cx.quit());
        }
        Err(m) => {
            UPDATE_IN_FLIGHT.store(false, Ordering::Release);
            post_update_state(S::Failed(m));
        }
    }
}

/// Check for Updates checks and, when a newer release exists, installs it in one go (macOS
/// `checkNow(autoInstall: true)`).
pub fn check_updates(cx: &mut App) {
    use updater::UpdateState as S;
    if !dash().read(cx).installed {
        return;
    }
    with(cx, |d, _| d.update = S::Checking);
    std::thread::spawn(|| check_and_install(&std::env::current_exe().unwrap_or_default()));
}

/// Worker: one check, shown as it goes, and the install of a newer release. The error of a
/// failed check. A running download keeps its own state on show.
fn check_and_install(exe: &std::path::Path) -> Result<(), String> {
    use updater::UpdateState as S;
    let show = |s: S| {
        if !UPDATE_IN_FLIGHT.load(Ordering::Acquire) {
            post_update_state(s);
        }
    };
    show(S::Checking);
    match updater::check(settings_general::APP_VERSION) {
        Ok(Some(info)) => {
            show(S::Available(info.clone()));
            download_and_apply(&info, exe);
        }
        Ok(None) => show(S::UpToDate),
        Err(m) => {
            show(S::Failed(m.clone()));
            return Err(m);
        }
    }
    Ok(())
}

/// The update state at launch plus the daily background auto-update.
pub fn install_updates(cx: &mut App) {
    use updater::UpdateState as S;
    let exe = std::env::current_exe().unwrap_or_default();
    let local_appdata = std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default());
    let installed = updater::is_installed_copy(&exe, &local_appdata);
    eprintln!("updater: installed copy = {installed}");
    with(cx, |d, _| {
        d.installed = installed;
        d.update = if installed { S::Idle } else { S::DevBuild(None) };
    });
    // Never under smoke/fake runs (no network, no msiexec).
    if dev_run() {
        return;
    }
    let (tx, wake) = std::sync::mpsc::channel();
    let _ = UPDATE_WAKE.set(Mutex::new(tx));
    std::thread::spawn(move || loop {
        let current = settings::load();
        let disable = std::env::var("DISABLE_AUTOUPDATER").ok();
        let now = unix_now();
        if updater::auto_update_allowed(current.auto_update, installed, disable.as_deref())
            && claude_dashboard_core::update::is_due(
                current.last_auto_update_check_unix,
                now,
                claude_dashboard_core::update::CHECK_INTERVAL_S,
            )
        {
            if let Err(e) = settings::update(|s| s.last_auto_update_check_unix = Some(now)) {
                eprintln!("stamp update check failed: {e}");
            }
            if let Err(e) = check_and_install(&exe) {
                eprintln!("auto update check failed: {e}");
                // The release exists but its MSI isn't uploaded yet: retry hourly.
                if let Some(t) = updater::restamp_after(&e, now) {
                    if let Err(e) = settings::update(|s| s.last_auto_update_check_unix = Some(t)) {
                        eprintln!("restamp update check failed: {e}");
                    }
                }
            }
        }
        let _ = wake.recv_timeout(std::time::Duration::from_secs(3600));
    });
}

/// Dev-only: `CLAUDE_DASHBOARD_FAKE_ROWS=1` seeds sample cards (no network): a pinned
/// account, a Fable account, an extension account, and an expired one of each kind; two
/// carry limit resets (one urgent).
pub fn fake_rows(now: f64) -> refresh::RefreshOutput {
    use claude_dashboard_core::account_kind::AccountKind;
    use claude_dashboard_core::burn_rate::BurnRateResult;
    use claude_dashboard_core::limit_resets::{ResetGrant, ResetKind};
    use claude_dashboard_core::model::{AccountPlan, AccountStatus, Browser};
    use claude_dashboard_core::rows::{DisplayRow, WindowView};
    let win = |u: f64, resets_in: f64| WindowView { utilization: u, resets_at_unix: Some(now + resets_in), is_limited: false };
    let mk = |id: &str, name: &str, plan, u5: f64, u7: f64, burn: Option<BurnRateResult>| DisplayRow {
        is_active_claude_code: name == "bob",
        account_id: id.into(),
        name: name.into(),
        email: Some(format!("{name}@example.com")),
        plan,
        status: AccountStatus::Active,
        five_hour: Some(win(u5, 7200.0)),
        seven_day: Some(win(u7, 259200.0)),
        fable: None,
        peak_utilization: u5.max(u7),
        burn,
        burn_7d: None,
        burn_fable: None,
        reset_grants: Vec::new(),
        is_extension_sourced: false,
        error: None,
        last_synced_unix: Some(now),
        is_pinned: name == "alice",
        kind_label: AccountKind::Scanned { browser: Browser::Chrome, profile: "Default".into(), dir: "Default".into() }.settings_label(),
        expired_hint: String::new(),
    };
    let expired = |id: &str, name: &str, kind: AccountKind| DisplayRow {
        status: AccountStatus::Expired,
        five_hour: None,
        seven_day: None,
        peak_utilization: 0.0,
        is_extension_sourced: matches!(kind, AccountKind::Extension { .. }),
        kind_label: kind.settings_label(),
        expired_hint: kind.expired_hint(),
        ..mk(id, name, AccountPlan::Pro, 0.0, 0.0, None)
    };
    let mut bob = mk("f2", "bob", AccountPlan::Max5x, 64.0, 48.0, Some(BurnRateResult::from_projected_time(3600.0)));
    bob.fable = Some(win(40.0, 259200.0));
    bob.burn_fable = Some(BurnRateResult::from_projected_time(5400.0));
    bob.is_extension_sourced = true;
    bob.kind_label = AccountKind::Extension { browser: Browser::Edge }.settings_label();
    // carol burns at 10 %/min: the rocket.
    let mut carol = mk("f3", "carol", AccountPlan::Max20x, 100.0, 100.0, Some(BurnRateResult::from_rate(10.0, 0.0, 100.0)));
    if let Some(w) = carol.five_hour.as_mut() {
        w.is_limited = true;
    }
    // Flames: alice high critical (7d 60%, 10 hours left), bob critical (7d 55%, 25 hours left).
    let mut alice = mk("f1", "alice", AccountPlan::Pro, 12.0, 60.0, None);
    alice.seven_day = Some(win(60.0, 10.0 * 3600.0));
    bob.seven_day = Some(win(55.0, 25.0 * 3600.0));
    // Limit resets: bob has both kinds (blue 7d and F badges), alice a Full reset expiring in
    // 2 days (red 7d badge, red expiry, "Keep it for now"), carol one to use now.
    let grant = |kind, resets_left, days: f64| ResetGrant { kind, resets_left, ends_at: (now + days * 86400.0) as i64 };
    bob.reset_grants = vec![grant(ResetKind::Full, 1, 20.0), grant(ResetKind::Fable, 2, 60.0)];
    alice.reset_grants = vec![grant(ResetKind::Full, 1, 2.0)];
    carol.reset_grants = vec![grant(ResetKind::Full, 1, 1.0)];
    let rows = vec![
        alice,
        bob,
        carol,
        expired("f4", "dave", AccountKind::PastedKey),
        expired("f5", "erin", AccountKind::Scanned { browser: Browser::Edge, profile: "Work".into(), dir: "Profile 2".into() }),
    ];
    refresh::RefreshOutput { peak: 100.0, rows, candidates: Vec::new(), last_changes: Default::default(), fetched: Vec::new() }
}


#[cfg(test)]
mod tests {
    #[test]
    fn failures_count_only_fetched_accounts_and_reset_on_success() {
        let mut rows = super::fake_rows(1e9).rows;
        rows[0].error = Some("x".into());
        let (id, expired) = (rows[0].account_id.clone(), rows[4].account_id.clone());
        let mut f = std::collections::HashMap::new();
        super::count_failures(&mut f, &rows, &[id.clone(), expired.clone()]);
        super::count_failures(&mut f, &rows, &[]);
        super::count_failures(&mut f, &rows, &["other".into(), id.clone()]);
        assert_eq!((f.get(&id), f.get(&expired)), (Some(&2), Some(&1)), "a rejected session counts, a skipped account keeps its count");
        rows[0].error = None;
        super::count_failures(&mut f, &rows, std::slice::from_ref(&id));
        assert_eq!(f.get(&id), None);
    }

    #[test]
    fn sync_error_text_adds_a_date_only_for_another_day() {
        let t = super::sync_error_text;
        assert_eq!(t("a", None, 1e9, |_| 0.0), "Sync failing for a");
        let today = t("a", Some(1e9 - 60.0), 1e9, |_| 0.0);
        assert!(today.starts_with("Sync failing for a \u{b7} last success ") && !today.contains(','), "{today}");
        assert!(t("a", Some(1e9 - 3.0 * 86_400.0), 1e9, |_| 0.0).contains(','));
    }

    #[test]
    fn fake_rows_cover_every_card_state() {
        // alice (pinned), bob (extension, Fable), carol (100%), dave and erin (expired).
        let out = super::fake_rows(1_000_000.0);
        assert_eq!(out.rows.len(), 5);
        assert_eq!(out.rows.iter().filter(|r| r.status == claude_dashboard_core::model::AccountStatus::Expired).count(), 2);
        let params = claude_dashboard_core::critical::parameters_from(&claude_dashboard_core::settings::Settings::default(), 16.0);
        let ui = |i: usize| {
            let mut ui = crate::model::to_ui_row(&out.rows[i], 1_000_000.0, false);
            crate::model::set_plan(&mut ui, &out.rows[i], &params, 1_000_000.0);
            ui
        };
        assert_eq!((ui(0).critical_level, ui(1).critical_level), (2, 1), "alice high critical, bob critical");
        assert!(ui(0).reset_advice.starts_with("Keep it for now"), "{}", ui(0).reset_advice);
        assert!(ui(1).reset_advice.is_empty() && ui(2).seven_day.badge_use_now);
    }
}
