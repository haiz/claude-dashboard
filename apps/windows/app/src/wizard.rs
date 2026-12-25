//! The Add Account wizard's state and actions; `ui::wizard` draws it as a sheet over the main
//! window. All blocking work (scan, add, store polling) runs on worker threads.
//!
//! The Scan and Paste tabs follow macOS `SetupView` / `PasteKeyView`: the scan reads one
//! browser, picked once and remembered in `preferredScanBrowser`, and a successful add closes
//! the sheet. The Extension tab (Windows only: Chrome's cookies are app-bound there) lists
//! every browser profile with its extension state and one button per row (`ext_install`); its
//! poll also refreshes those states.

use std::collections::{BTreeSet, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use claude_dashboard_core::model::Browser;
use claude_dashboard_core::profiles::DEFAULT_PROFILE_ID;
use claude_dashboard_core::scan::{installed_windows_browsers, scan_windows_browser};
use claude_dashboard_core::{settings, store};
use gpui::App;

use crate::app::{dash, nudge, with};
use crate::ext_install::{self, ExtRow, StateCache};
use crate::refresh::Nudge;
use crate::setup::{self, DetectedAccount, RealScanEnv};
use crate::ui::post::post;

const POLL_INTERVAL: Duration = Duration::from_secs(2);
const WAITING: &str = "Waiting for a key\u{2026}";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Extension,
    Scan,
    Paste,
}

/// One opening of the sheet.
pub struct Wizard {
    pub tab: Tab,
    /// Distinguishes openings and scans: a superseded worker's result is dropped.
    generation: u64,
    pub ext_rows: Vec<ExtRow>,
    pub ext_status: String,
    pub ext_done: bool,
    pub ext_message: String,
    pub unpacked_path: String,
    /// Installed browsers, in picker order.
    pub browsers: Vec<Browser>,
    pub browser: usize,
    /// Two or more browsers and no saved choice: ask before reading any cookies.
    pub choosing: bool,
    pub scanning: bool,
    scanned: bool,
    pub found: Vec<(DetectedAccount, bool)>,
    pub scan_message: String,
    pub adding: bool,
    pub pasting: bool,
    pub paste_message: String,
    pub paste_ok: bool,
    /// Added with a warning the user must read: the sheet stays open.
    pub paste_hold: bool,
    /// The profiles new accounts join; none is Default.
    pub profiles: BTreeSet<String>,
}

static GENERATION: AtomicU64 = AtomicU64::new(0);
static EXT_CACHE: Mutex<Option<StateCache>> = Mutex::new(None);

/// The `preferredScanBrowser` value of a browser (its stored raw value).
fn browser_key(b: &Browser) -> &'static str {
    match b {
        Browser::Chrome => "chrome",
        Browser::ChromeDev => "chromeDev",
        Browser::Arc => "arc",
        Browser::Brave => "brave",
        Browser::Edge => "edge",
    }
}

/// Which browser the Scan tab starts on, and whether it must ask first
/// (macOS `SetupView.onAppear`): a saved choice that is still installed, else
/// the only browser, else ask when there are two or more.
fn initial_browser(installed: &[Browser], saved: Option<&str>) -> (usize, bool) {
    if let Some(i) = saved.and_then(|k| installed.iter().position(|b| browser_key(b) == k)) {
        return (i, false);
    }
    (0, installed.len() >= 2)
}

fn remember_browser(b: &Browser) {
    let key = browser_key(b).to_string();
    let _ = settings::update(|s| s.preferred_scan_browser = Some(key));
}


/// (id, display name) of every stored account; empty on a read error.
fn account_ids() -> Vec<(String, String)> {
    store::load_accounts()
        .map(|v| {
            v.into_iter()
                .map(|a| {
                    let name = a.email.clone().filter(|e| !e.is_empty()).unwrap_or(a.name);
                    (a.id, name)
                })
                .collect()
        })
        .unwrap_or_default()
}


fn read_ext_rows() -> Vec<ExtRow> {
    let mut c = EXT_CACHE.lock().unwrap_or_else(|e| e.into_inner());
    ext_install::current_rows(c.get_or_insert_with(StateCache::default))
}

/// Opens `url` in one browser profile; false when the browser can't be started.
fn open_in_profile(browser: &Browser, profile_dir: &str, url: &str) -> bool {
    let roots = crate::cc_login::install_roots();
    let Some((exe, args)) = crate::cc_login::browser_command(browser, Some(profile_dir), url, &roots) else {
        return false;
    };
    std::process::Command::new(exe).args(args).spawn().is_ok()
}

/// Writes the setup page (and with `unpack` the unpacked copy) and returns its URL.
fn write_guide(browser: &Browser, unpack: bool) -> Result<String, String> {
    const FAILED: &str = "Could not write the extension setup files.";
    let (Some(dir), Some(page)) = (ext_install::unpacked_dir(), ext_install::guide_path()) else {
        return Err(FAILED.to_string());
    };
    if unpack {
        ext_install::write_unpacked(&dir).map_err(|_| FAILED.to_string())?;
    }
    let html = ext_install::guide_html(browser, unpack.then_some(dir.as_path()));
    std::fs::write(&page, html).map_err(|_| FAILED.to_string())?;
    Ok(ext_install::file_url(&page))
}


/// Runs `f` on the open sheet, only when it is still opening `generation`.
fn update(cx: &mut App, generation: u64, f: impl FnOnce(&mut Wizard)) {
    with(cx, |d, _| {
        if let Some(w) = d.wizard.as_mut().filter(|w| w.generation == generation) {
            f(w);
        }
    });
}

fn generation(cx: &App) -> u64 {
    dash().read(cx).wizard.as_ref().map_or(0, |w| w.generation)
}

/// Opens the sheet on the Extension tab and starts its poll.
pub fn open(cx: &mut App) {
    let generation = GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
    let browsers = installed_windows_browsers();
    let (browser, choosing) = initial_browser(&browsers, settings::load().preferred_scan_browser.as_deref());
    let unpacked_path = ext_install::CHROME_WEB_STORE_ID
        .is_none()
        .then(ext_install::unpacked_dir)
        .flatten()
        .map(|d| d.display().to_string())
        .unwrap_or_default();
    let key = with(cx, |d, _| {
        d.wizard = Some(Wizard {
            tab: Tab::Extension,
            generation,
            ext_rows: Vec::new(),
            ext_status: WAITING.into(),
            ext_done: false,
            ext_message: String::new(),
            unpacked_path,
            browsers,
            browser,
            choosing,
            scanning: false,
            scanned: false,
            found: Vec::new(),
            scan_message: String::new(),
            adding: false,
            pasting: false,
            paste_message: String::new(),
            paste_ok: false,
            paste_hold: false,
            profiles: BTreeSet::from([crate::profile_actions::wizard_profile(d)]),
        });
        d.ui.key_input.clone()
    });
    key.update(cx, |k, cx| k.set_text("", cx));
    poll(generation);
}

/// Opens the sheet on "Paste a key": Re-sync of an account whose key was pasted.
pub fn open_paste(cx: &mut App) {
    open(cx);
    select_tab(cx, Tab::Paste);
}

pub fn tick_profile(cx: &mut App, id: &str) {
    let g = generation(cx);
    update(cx, g, |w| {
        if !w.profiles.remove(id) {
            w.profiles.insert(id.to_string());
        }
    });
}

/// The ticked profiles of the open sheet.
fn ticked(cx: &App) -> Vec<String> {
    dash().read(cx).wizard.as_ref().map(|w| w.profiles.iter().cloned().collect()).unwrap_or_default()
}

/// The bridge wrote these accounts, and a refresh may already have put them in Default: moves
/// them to the ticked profiles.
fn place(ids: &[String], ticked: &[String]) {
    let c = crate::profiles::get();
    let _ = c.add_accounts(ticked, || Ok::<_, ()>(ids.to_vec()));
    if !ticked.is_empty() && !ticked.iter().any(|p| p == DEFAULT_PROFILE_ID) {
        for id in ids {
            c.remove_account(id, DEFAULT_PROFILE_ID);
        }
    }
}

pub fn close(cx: &mut App) {
    with(cx, |d, _| d.wizard = None);
}

/// Worker for one opening: the profiles' extension states and the accounts the bridge added,
/// every 2 s until the sheet closes.
fn poll(generation: u64) {
    std::thread::spawn(move || {
        let mut known: HashSet<String> = account_ids().into_iter().map(|(id, _)| id).collect();
        let mut shown = Vec::new();
        loop {
            // The UI thread answers whether this opening is still up, on the Extension tab.
            let (tx, rx) = std::sync::mpsc::channel();
            post(move |cx| {
                let w = dash().read(cx).wizard.as_ref();
                let _ = tx.send(w.filter(|w| w.generation == generation).map(|w| (w.tab, ticked(cx))));
            });
            match rx.recv() {
                Ok(Some((Tab::Extension, into))) => {
                    let rows = read_ext_rows();
                    if rows != shown {
                        shown = rows.clone();
                        post(move |cx| update(cx, generation, |w| w.ext_rows = rows));
                    }
                    let mut added = account_ids();
                    added.retain(|(id, _)| known.insert(id.clone()));
                    if let Some((_, name)) = added.last().cloned() {
                        place(&added.into_iter().map(|a| a.0).collect::<Vec<_>>(), &into);
                        nudge(Nudge::All);
                        post(move |cx| {
                            update(cx, generation, |w| {
                                w.ext_status = format!("Added {name}");
                                w.ext_done = true;
                            })
                        });
                    }
                }
                Ok(Some(_)) => {}
                _ => return,
            }
            std::thread::sleep(POLL_INTERVAL);
        }
    });
}

/// Entering the Scan tab scans once per opening, unless a browser must be picked first.
pub fn select_tab(cx: &mut App, tab: Tab) {
    let g = generation(cx);
    let mut start = false;
    update(cx, g, |w| {
        w.tab = tab;
        start = tab == Tab::Scan && !w.choosing && !w.scanning && !w.scanned;
    });
    if start {
        scan(cx);
    }
}

/// An extension row's button: claude.ai, Install (the store page), or the local setup page
/// (turn on, or load the unpacked copy written first while unpublished).
pub fn ext_action(cx: &mut App, index: usize) {
    let g = generation(cx);
    let mut row = None;
    update(cx, g, |w| {
        w.ext_message.clear();
        row = w.ext_rows.get(index).cloned();
    });
    let Some(row) = row else { return };
    std::thread::spawn(move || {
        let url = match ext_install::action(&row) {
            ext_install::Action::Open(url) => Ok(url),
            ext_install::Action::Guide { unpack } => write_guide(&row.browser, unpack),
        };
        let error = match url {
            Err(e) => Some(e),
            Ok(url) if !open_in_profile(&row.browser, &row.profile_dir, &url) => {
                Some(format!("Could not open {}.", row.browser.display_name()))
            }
            Ok(_) => None,
        };
        if let Some(e) = error {
            post(move |cx| update(cx, g, |w| w.ext_message = e));
        }
    });
}

/// Picks and remembers the browser to scan, then scans it.
pub fn choose_browser(cx: &mut App, index: usize) {
    let g = generation(cx);
    update(cx, g, |w| {
        if let Some(b) = w.browsers.get(index) {
            remember_browser(b);
            w.browser = index;
            w.choosing = false;
        }
    });
    scan(cx);
}

/// Reads the picked browser's profiles, checks each key with claude.ai, offers the accounts
/// not stored yet and explains the rest.
pub fn scan(cx: &mut App) {
    let g = GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
    let browser = with(cx, |d, _| {
        let w = d.wizard.as_mut()?;
        w.scanned = true;
        w.found.clear();
        let browser = w.browsers.get(w.browser).cloned();
        w.scanning = browser.is_some();
        w.scan_message = if browser.is_some() { String::new() } else { setup::NO_BROWSER_MESSAGE.into() };
        browser
    });
    let Some(browser) = browser else { return };
    let open = generation(cx);
    SCAN.store(g, Ordering::SeqCst);
    std::thread::spawn(move || {
        let profiles = scan_windows_browser(browser.clone());
        let stored = setup::stored_identities();
        let (offered, message) = match setup::detect_accounts(profiles, &stored, &RealScanEnv) {
            None => (Vec::new(), setup::no_sessions_message(&browser)),
            Some((offered, skipped)) => {
                let m = setup::scan_summary(offered.len(), &skipped).unwrap_or_default();
                (offered, m)
            }
        };
        post(move |cx| {
            // A newer scan replaced this one (macOS cancels the previous `scanTask`).
            if SCAN.load(Ordering::SeqCst) != g {
                return;
            }
            update(cx, open, |w| {
                w.found = offered.into_iter().map(|d| (d, true)).collect();
                w.scan_message = message;
                w.scanning = false;
            })
        });
    });
}

static SCAN: AtomicU64 = AtomicU64::new(0);

pub fn toggle_found(cx: &mut App, index: usize) {
    let g = generation(cx);
    update(cx, g, |w| {
        if let Some(f) = w.found.get_mut(index) {
            f.1 = !f.1;
        }
    });
}

pub fn add_selected(cx: &mut App) {
    let g = generation(cx);
    let mut selected = Vec::new();
    update(cx, g, |w| {
        if !w.adding {
            selected = w.found.iter().filter(|f| f.1).map(|f| f.0.clone()).collect();
            w.adding = !selected.is_empty();
            w.scan_message.clear();
        }
    });
    if selected.is_empty() {
        return;
    }
    let into = ticked(cx);
    std::thread::spawn(move || {
        let result = setup::add_detected(&selected, &into);
        if result.is_ok() {
            nudge(Nudge::All);
        }
        post(move |cx| match result {
            // macOS adds, refreshes and closes the sheet.
            Ok(()) if generation(cx) == g => close(cx),
            Ok(()) => {}
            Err(e) => update(cx, g, |w| {
                w.adding = false;
                w.scan_message = e;
            }),
        });
    });
}

pub fn paste_add(cx: &mut App) {
    let input = dash().read(cx).ui.key_input.clone();
    let key = input.read(cx).text().to_string();
    let g = generation(cx);
    let mut busy = key.trim().is_empty();
    update(cx, g, |w| {
        busy |= w.pasting;
        if !busy {
            w.pasting = true;
            w.paste_hold = false;
            w.paste_message.clear();
        }
    });
    if busy {
        return;
    }
    let into = ticked(cx);
    std::thread::spawn(move || {
        // Only the pasted account is fetched (macOS `applyManualKey`); its card shows at once.
        let outcome = setup::add_from_session_key(&key, &into, |id| {
            nudge(Nudge::Local);
            nudge(Nudge::One(id));
        });
        post(move |cx| {
            if generation(cx) != g {
                return;
            }
            update(cx, g, |w| {
                w.pasting = false;
                w.paste_ok = !outcome.is_failure();
                w.paste_message = outcome.message();
                w.paste_hold = !outcome.is_failure() && outcome.holds_open();
            });
            if outcome.is_failure() {
                return;
            }
            // macOS PasteKeyView: clear the key; close unless a warning must be read.
            input.update(cx, |k, cx| k.set_text("", cx));
            if !outcome.holds_open() {
                close(cx);
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_saved_installed_browser_is_used_without_asking() {
        let installed = [Browser::Chrome, Browser::Edge, Browser::Brave];
        assert_eq!(initial_browser(&installed, Some("edge")), (1, false));
    }

    #[test]
    fn two_browsers_and_no_usable_choice_ask_first() {
        let installed = [Browser::Chrome, Browser::Edge];
        assert_eq!(initial_browser(&installed, None), (0, true));
        // Saved but since uninstalled: ask again, as macOS does.
        assert_eq!(initial_browser(&installed, Some("brave")), (0, true));
    }

    #[test]
    fn one_or_no_browser_never_asks() {
        assert_eq!(initial_browser(&[Browser::Brave], None), (0, false));
        assert_eq!(initial_browser(&[], None), (0, false));
    }

    #[test]
    fn browser_keys_are_the_stored_raw_values() {
        assert_eq!(browser_key(&Browser::ChromeDev), "chromeDev");
        assert_eq!(browser_key(&Browser::Edge), "edge");
    }
}
