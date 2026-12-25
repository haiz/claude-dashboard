//! What the profile screens do (macOS `ProfilePane`, `ProfilesSettingsPane`, `AddProfileSheet`):
//! select, add, rename and delete a profile, move accounts in and out, and its Auto Switch.
//! UI thread; file work that can take a moment runs on a worker.

use std::collections::BTreeSet;
use std::time::Duration;

use claude_dashboard_core::profiles::add_form::AddProfileForm;
use claude_dashboard_core::profiles::coordinator::Removal;
use claude_dashboard_core::profiles::scanner::{self, FolderCandidate};
use claude_dashboard_core::profiles::view::{viewed_profile_id, OverviewScope};
use claude_dashboard_core::profiles::{Profile, ProfileAutoSwitchSettings};
use claude_dashboard_core::settings::{AUTO_SWITCH_FIVE_HOUR_RANGE, AUTO_SWITCH_SEVEN_DAY_RANGE};
use gpui::{App, PathPromptOptions};

use crate::app::{self, dash, dev_run, go, nudge, unix_now, with, Dash, Pane};
use crate::profiles;
use crate::refresh::Nudge;
use crate::ui::post::post;
use crate::ui::{confirm, kit::act};

/// View state of the profile screens.
#[derive(Default)]
pub struct ProfilesUi {
    /// The flyout's tab; `None`: the selected profile. Forgotten when the flyout closes.
    pub viewed: Option<String>,
    /// The Add Profile sheet.
    pub adding: Option<AddSheet>,
    /// The "Add accounts" sheet: the profile, and the ticked accounts.
    pub adding_accounts: Option<(String, BTreeSet<String>)>,
    /// The profile whose name is being edited in Settings > Profiles.
    pub renaming: Option<String>,
    /// `.claude-*` folders Settings > Profiles offers.
    pub folders: Vec<FolderCandidate>,
    pub folder_error: Option<String>,
    /// The folders being added now.
    pub importing: BTreeSet<String>,
    /// The launch line was just copied.
    pub copied: bool,
}

#[derive(Default)]
pub struct AddSheet {
    pub form: AddProfileForm,
    pub error: Option<&'static str>,
}

impl Dash {
    /// The profile the flyout shows.
    pub fn viewed_profile(&self) -> Option<Profile> {
        let store = profiles::get().store();
        store.profile(&viewed_profile_id(self.profiles.viewed.as_deref(), &store.profiles(), &store.selected_id()))
    }

    /// (id, name) of the accounts not in the profile yet, as the sidebar orders them.
    pub fn addable_accounts(&self, profile: &Profile) -> Vec<&claude_dashboard_core::rows::DisplayRow> {
        self.rows.iter().filter(|r| !profile.contains(&r.account_id)).collect()
    }
}

/// After any change to the profiles: every profile re-reads its login state and everything
/// redraws. Auto switch waits for the next refresh, as on macOS.
fn changed(cx: &mut App) {
    with(cx, |d, _| {
        let profiles = profiles::get().store().profiles();
        d.overview_scope = OverviewScope::from_stored(d.overview_scope.stored(), &profiles);
        if matches!(&d.pane, Pane::Profile(id) if !profiles.iter().any(|p| p.id == *id)) {
            d.pane = Pane::Dashboard;
        }
    });
    app::update_tray(cx);
    if dev_run() {
        // No refresh loop runs there.
        std::thread::spawn(|| {
            profiles::get().refresh_switch_state();
            post(|cx| with(cx, |_, _| ()));
        });
    } else {
        nudge(Nudge::Local);
    }
}

/// The profile the tray icon follows.
pub fn select(cx: &mut App, id: &str) {
    profiles::get().store().select(id);
    with(cx, |_, _| ());
    app::update_tray(cx);
}

/// The flyout's tab: which profile it shows, never which one is selected.
pub fn view(cx: &mut App, id: &str) {
    with(cx, |d, _| {
        d.profiles.viewed = Some(id.to_string());
        d.ui.flyout_scroll.set_offset(Default::default());
    });
}

// ---- Add Profile ----

pub fn open_add(cx: &mut App) {
    let inputs = with(cx, |d, _| {
        d.profiles.adding = Some(AddSheet::default());
        [d.ui.name_input.clone(), d.ui.path_input.clone()]
    });
    for i in inputs {
        i.update(cx, |i, cx| i.set_text("", cx));
    }
}

pub fn close_add(cx: &mut App) {
    with(cx, |d, _| d.profiles.adding = None);
}

/// The Name field changed: the folder follows it until the user edits the folder.
pub fn name_typed(cx: &mut App) {
    let (name, path) = with(cx, |d, _| (d.ui.name_input.clone(), d.ui.path_input.clone()));
    let text = name.read(cx).text().to_string();
    let home = profiles::get().store().env().home.clone();
    let shown = with(cx, |d, _| {
        d.profiles.adding.as_mut().map(|s| {
            s.form.name_changed(&text, &home);
            s.error = None;
            s.form.path.clone()
        })
    });
    if let Some(p) = shown.filter(|p| p != path.read(cx).text()) {
        path.update(cx, |i, cx| i.set_text(&p, cx));
    }
}

pub fn path_typed(cx: &mut App) {
    let input = dash().read(cx).ui.path_input.clone();
    let text = input.read(cx).text().to_string();
    with(cx, |d, _| {
        if let Some(s) = d.profiles.adding.as_mut() {
            s.form.path_changed(&text);
            s.error = None;
        }
    });
}

/// Browse…: the system folder picker.
pub fn browse(cx: &mut App) {
    let picked = cx.prompt_for_paths(PathPromptOptions { files: false, directories: true, multiple: false, prompt: None });
    cx.spawn(async move |cx| {
        let Ok(Ok(Some(paths))) = picked.await else { return };
        let Some(path) = paths.into_iter().next() else { return };
        cx.update(|cx| {
            let input = dash().read(cx).ui.path_input.clone();
            input.update(cx, |i, cx| i.set_text(&path.to_string_lossy(), cx));
            path_typed(cx);
        });
    })
    .detach();
}

pub fn save_add(cx: &mut App) {
    let Some(form) = dash().read(cx).profiles.adding.as_ref().map(|s| s.form.clone()) else { return };
    match form.save(profiles::get().store()) {
        Ok(_) => {
            close_add(cx);
            profiles::get().accounts_changed();
            changed(cx);
            load_folders();
        }
        Err(e) => with(cx, |d, _| {
            if let Some(s) = d.profiles.adding.as_mut() {
                s.error = Some(e.message());
            }
        }),
    }
}

// ---- Settings > Profiles ----

pub fn start_rename(cx: &mut App, profile: &Profile) {
    let input = with(cx, |d, _| {
        d.profiles.renaming = Some(profile.id.clone());
        d.ui.rename_input.clone()
    });
    input.update(cx, |i, cx| i.set_text(&profile.name, cx));
}

/// An empty name is refused by the store: the old one stays.
pub fn commit_rename(cx: &mut App) {
    let (id, input) = with(cx, |d, _| (d.profiles.renaming.take(), d.ui.rename_input.clone()));
    let name = input.read(cx).text().to_string();
    if let Some(id) = id {
        let _ = profiles::get().store().rename(&id, &name);
    }
    with(cx, |_, _| ());
}

pub fn ask_delete(cx: &mut App, profile: &Profile) {
    let id = profile.id.clone();
    confirm(
        cx,
        &format!("Delete the profile \"{}\"?", profile.name),
        &format!(
            "The folder {} and its Claude Code login are kept. Only the dashboard's copies of the logins are removed.",
            profiles::short_path(profile)
        ),
        "Delete Profile",
        act(move |_, cx| {
            if let Err(e) = profiles::get().delete_profile(&id) {
                app::cc_message(cx, e.message());
            }
            changed(cx);
            load_folders();
        }),
    );
}

/// The `.claude-*` folders not used by a profile yet, declined ones last.
pub fn load_folders() {
    std::thread::spawn(|| {
        let store = profiles::get().store();
        let found = scanner::settings_candidates(store.env(), &store.config_dirs(), &store.declined_folders());
        post(move |cx| with(cx, |d, _| d.profiles.folders = found));
    });
}

pub fn decline_folder(path: &str) {
    profiles::get().store().decline_folder(path);
    load_folders();
}

pub fn import_folder(cx: &mut App, path: String) {
    with(cx, |d, _| {
        d.profiles.importing.insert(path.clone());
        d.profiles.folder_error = None;
    });
    std::thread::spawn(move || {
        let error = profiles::get().import_folder(&path).err().map(|_| format!("Could not add {}.", profiles::short_folder(&path)));
        post(move |cx| {
            with(cx, |d, _| {
                d.profiles.importing.remove(&path);
                d.profiles.folder_error = error;
            });
            changed(cx);
            load_folders();
        });
    });
}

/// First launch only: opens Settings > Profiles when there are folders to adopt.
pub fn offer_folders() {
    std::thread::spawn(|| {
        let store = profiles::get().store();
        let found = scanner::candidates(store.env(), &store.config_dirs(), &store.declined_folders());
        if store.evaluate_folder_offer(!found.is_empty()) {
            post(|cx| go(cx, Pane::Profiles));
        }
    });
}

// ---- A profile's page ----

pub fn copy_launch_line(cx: &mut App, line: String) {
    cx.write_to_clipboard(gpui::ClipboardItem::new_string(line));
    with(cx, |d, _| d.profiles.copied = true);
    cx.spawn(async move |cx| {
        cx.background_executor().timer(Duration::from_millis(1500)).await;
        cx.update(|cx| with(cx, |d, _| d.profiles.copied = false));
    })
    .detach();
}

pub fn show_on_overview(cx: &mut App, id: &str) {
    app::set_overview_scope(cx, OverviewScope::Profile(id.to_string()));
    go(cx, Pane::Overview);
}

pub fn open_add_accounts(cx: &mut App, profile_id: &str) {
    with(cx, |d, _| d.profiles.adding_accounts = Some((profile_id.to_string(), BTreeSet::new())));
}

pub fn close_add_accounts(cx: &mut App) {
    with(cx, |d, _| d.profiles.adding_accounts = None);
}

pub fn tick_account(cx: &mut App, id: &str) {
    with(cx, |d, _| {
        if let Some((_, ids)) = d.profiles.adding_accounts.as_mut() {
            if !ids.remove(id) {
                ids.insert(id.to_string());
            }
        }
    });
}

/// The sheet's Add.
pub fn add_ticked_accounts(cx: &mut App) {
    let Some((profile_id, ticked)) = with(cx, |d, _| d.profiles.adding_accounts.take()) else { return };
    let ids: Vec<String> =
        dash().read(cx).rows.iter().map(|r| r.account_id.clone()).filter(|id| ticked.contains(id)).collect();
    add_accounts(cx, &ids, &profile_id);
}

pub fn add_accounts(cx: &mut App, ids: &[String], profile_id: &str) {
    profiles::get().store().add_accounts(ids, profile_id);
    changed(cx);
}

/// Takes an account out of a profile. The one Claude Code uses there is confirmed first: the
/// dialog names the account that takes over.
pub fn remove_account(cx: &mut App, id: String, profile_id: String) {
    let rows = dash().read(cx).rows.clone();
    let now = unix_now();
    let Some(prompt) =
        profiles::get().removal_prompt(&id, &profile_id, &|p| profiles::planner_accounts(p, &rows, now))
    else {
        profiles::get().remove_account(&id, &profile_id);
        changed(cx);
        return;
    };
    let (title, message, button) = (prompt.title.clone(), profiles::shown(&prompt.message), prompt.confirm_title);
    let run = act(move |_, cx| {
        let (id, profile_id, prompt) = (id.clone(), profile_id.clone(), prompt.clone());
        let rows = dash().read(cx).rows.clone();
        app::cc_set_switching(cx, true);
        std::thread::spawn(move || {
            let accounts = |p: &Profile| profiles::planner_accounts(p, &rows, unix_now());
            let result = profiles::get().confirm_removal(&id, &profile_id, &prompt, &accounts);
            post(move |cx| {
                app::cc_set_switching(cx, false);
                // Claude Code moved to the replacement: show it, as after a Switch.
                let switched = matches!(result, Removal::Removed(Some(_)));
                if let Removal::Removed(Some(m)) | Removal::Stopped(m) = result {
                    with(cx, |d, _| d.flow.scroll_top = switched);
                    app::cc_message(cx, &m);
                }
                changed(cx);
            });
        });
    });
    confirm(cx, &title, &message, button, run);
}

// ---- A profile's Auto Switch ----

fn edit(cx: &mut App, profile_id: &str, f: impl FnOnce(&mut ProfileAutoSwitchSettings)) {
    profiles::get().store().update_auto_switch(profile_id, f);
    with(cx, |_, _| ());
}

/// Turning it on near a limit acts now, not at the next refresh.
pub fn set_auto_switch(cx: &mut App, profile_id: &str, on: bool) {
    edit(cx, profile_id, |s| s.is_enabled = on);
    nudge(if on { Nudge::Evaluate } else { Nudge::Local });
}

pub fn set_five_hour(cx: &mut App, profile_id: &str, v: i64) {
    if AUTO_SWITCH_FIVE_HOUR_RANGE.contains(&v) {
        edit(cx, profile_id, |s| s.five_hour_threshold = v);
    }
}

pub fn set_seven_day(cx: &mut App, profile_id: &str, v: i64) {
    if AUTO_SWITCH_SEVEN_DAY_RANGE.contains(&v) {
        edit(cx, profile_id, |s| s.seven_day_threshold = v);
    }
}

pub fn set_widget_toggle(cx: &mut App, profile_id: &str, on: bool) {
    edit(cx, profile_id, |s| s.show_widget_toggle = on);
}

/// The bolt (macOS `togglePriority`): a tick runs auto switch now, on the current rows.
pub fn toggle_home(cx: &mut App, id: &str, profile_id: &str) {
    let Some(row) = dash().read(cx).rows.iter().find(|r| r.account_id == id).cloned() else { return };
    let c = profiles::get();
    c.toggle_home(&row, profile_id, unix_now());
    with(cx, |_, _| ());
    let home = c.store().profile(profile_id).and_then(|p| p.auto_switch.priority_account_id);
    nudge(if home.as_deref() == Some(id) { Nudge::Evaluate } else { Nudge::Local });
}

/// "Exclude from Auto Switch": excluding also unticks the home account.
pub fn set_excluded(cx: &mut App, id: &str, on: bool, profile_id: &str) {
    profiles::get().set_excluded(id, on, profile_id);
    with(cx, |_, _| ());
    nudge(Nudge::Evaluate);
}

/// The profile the Add Account wizard starts with ticked: the open profile page's, else the
/// selected one.
pub fn wizard_profile(d: &Dash) -> String {
    match &d.pane {
        Pane::Profile(id) => id.clone(),
        _ => profiles::get().store().selected_id(),
    }
}
