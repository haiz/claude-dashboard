# Windows behaviour

Platform-scoped, for the Windows app (`apps/windows/`) and its native-messaging
bridge. Account **business rules** — plan detection, dedupe, org selection,
burn rate, the Fable window — are unchanged and stay governed by the other
`contract/` files; they now run on Windows too (the Swift-mirroring `core`
crate's tests execute under `cargo test` on `windows-latest`). This file covers
only what is Windows-specific.

Where nothing below says otherwise, the Windows app computes and decides exactly what the macOS app
does. A difference that is meant is written down here; one that is not is a bug.

## Data paths

| File | Location |
|---|---|
| Accounts store | `%APPDATA%\claude-dashboard\accounts.json` |
| Usage log DB | `%LOCALAPPDATA%\claude-dashboard\usage_logs.db` |
| Switch Log DB | `%LOCALAPPDATA%\claude-dashboard\auto_switch_logs.db` (newest 500) |
| Profiles | `%APPDATA%\claude-dashboard\profiles.json` (see "Profiles") |
| Claude Code logins | `%LOCALAPPDATA%\claude-dashboard\cc-vault\` (DPAPI; see "Profiles") |
| X history DB | `%LOCALAPPDATA%\claude-dashboard\ratio_logs.db` (90 days) |
| Extension sources | `%APPDATA%\claude-dashboard\extension-sources.json` (beside the store) |
| Store write lock | `%APPDATA%\claude-dashboard\accounts.json.lock` |

Two processes write `accounts.json` on Windows (the app and the bridge). A
writer holds an exclusive lock on `accounts.json.lock` across its whole
read-modify-write, then writes a temp file and renames it over the store.

## At-rest session-key protection

Session keys in the store are sealed with the Windows Data Protection API
(`CryptProtectData`, current-user scope) and base64-encoded — the same one
base64-string wire shape as the Unix scheme, but **not** byte-compatible: a
store is useless on another machine or OS, and `sessionKey` was never portable
(see `account-schema.md`, "sessionKey is not portable").

## Cookie formats

Chromium cookies on Windows carry a 3-byte version tag:

- `v10` / `v11`: AES-256-GCM, body = `nonce(12) || ciphertext || tag`, keyed by
  `Local State`'s `os_crypt.encrypted_key` (base64, `"DPAPI"` prefix, then a
  DPAPI blob). Decoded by `core::cookie::win::decode_value`.
- `v20`: app-bound encryption (Chrome 127+), whose key is bound to the browser
  through a SYSTEM service. **Never opened.** It reports
  `CookieError::AppBoundEncrypted`, and the app routes the user to the browser
  extension instead of scanning.

A schema-version >= 24 plaintext carries a `SHA256(host_key)` prefix, stripped
exactly as on the other platforms.

## Native messaging

Host name: `com.claude_dashboard.bridge`. The browser launches a fresh host
process per message; the host reads one message, acts, replies, and exits.

Framing: a 32-bit little-endian length followed by that many bytes of UTF-8
JSON (the Chrome native-messaging convention).

**Message in** (extension → host):

    { "type": "sessionKey", "installId": "<uuid>", "browser": "chrome|edge|brave",
      "sessionKey": "<key>" }

**Reply out** (host → extension):

    { "ok": true, "email": "<email or null>" }
    { "ok": false, "error": "<code>", "message": "<human text>" }

Error codes: `bad_message` (unparseable, wrong type, or missing install id),
`no_key` (blank session key), `muted` (this install's account was deleted),
`rejected` (the session key was not accepted by `/api/account`), `no_chat_org`
(the account has no organization with chat access), `store` (an account- or
sources-store read/write failed).

The session key never appears in a reply, a log line, or any error message.

Processing order (the bridge): parse and validate (no I/O) → muted check
(before the network) → fetch `/api/account` then `/api/organizations` (never
under the lock) → under the store lock: reload sources, re-check muted, load
accounts, apply the key (add or repair, via `core::key_intake`), save accounts,
bind the install, save sources → after the lock: notify the app.

## Registration

The host manifest (`com.claude_dashboard.bridge.json`) sits next to the bridge
exe and is registered under the per-user key each browser reads. The MSI ships
a static manifest (`apps/windows/app/wix/com.claude_dashboard.bridge.json`)
whose `path` is the relative `claude-dashboard-bridge.exe`; Chromium resolves a
relative `path` against the manifest's directory on Windows. It registers the
same two HKCU keys, each defaulting to the installed manifest's absolute path
(`[INSTALLDIR]com.claude_dashboard.bridge.json`):

- `HKCU\Software\Google\Chrome\NativeMessagingHosts\com.claude_dashboard.bridge`
  (Chrome, Brave, Arc)
- `HKCU\Software\Microsoft\Edge\NativeMessagingHosts\com.claude_dashboard.bridge`
  (Edge)

`allowed_origins` lists the extension's fixed id
(`chrome-extension://cadpjcfajhlgdaipepkdojcehfmkkedh/`), which is fixed by the
`key` field in the extension manifest. `apps/windows/scripts/register-dev-host.ps1`
is for dev builds only: it writes a manifest with an absolute `path` and the same
registry keys.

## extension-sources.json

    {
      "bindings": { "<installId>": { "accountId": "<id>", "browser": "chrome" } },
      "muted": ["<installId>", ...]
    }

`bindings` records which extension install feeds which account, so the app can
tell an extension-sourced account from a hand-pasted one. **Muted rule:**
deleting an extension-sourced account adds its `installId` to `muted`; the host
then ignores that install's keys (reply `muted`) so a deleted account is not
silently re-added. Settings offers an unmute. This file is kept out of
`accounts.json` so the cross-platform account schema stays unchanged;
extension-sourced accounts are stored with `source: "manual"`.

## settings.json

`%APPDATA%\claude-dashboard\settings.json`:

    { "autoRefreshEnabled": true, "autoRefreshMinutes": 5, "preferredScanBrowser": "chrome", "launchAtStartup": false }

Settings are **non-critical**: a missing or corrupt file yields defaults and never
blocks startup. `autoRefreshEnabled` defaults to true and `autoRefreshMinutes` to 5 (as on macOS),
clamped to [1, 60]; when disabled the app refreshes only on demand. A legacy
`autoRefreshSeconds` (no `autoRefreshMinutes` present) migrates on load to
`round(seconds / 60)` clamped to [1, 60] (0 means 5) and is not written back. The
removed `shell` key is dropped the same way.
Changes take effect without a restart. An Auto Refresh change only re-arms the
refresh timer with the new interval (as macOS reschedules its timer); it never
starts a fetch. Writes from the Settings pane run one at a time, in click order.
`hasLaunchedBefore` (default false) is set on the first launch and survives Reset
All Settings.
`showBurnAnimals` (bool, default false; macOS key and default) is Settings > General >
Display > Show burn-rate animals: when true, the large 5h ring of a card, the account
page and the flyout alternates between the percentage and the animal (10 s shared phase,
restarted on the percentage when the main window or flyout opens with neither shown, 12 fps sprite sheets, only while that account's 5h usage changed in the last 600 s; see
`contract/README.md`). The 7d and Fable rings, the Overview legend and the Help sample
gauge show no animal; the Help animal scale (a static legend) stays. Display only: the
burn-rate tracker and the burn-rate sort order run the same either way. Toggling redraws the
shown rows in place from the last refresh (no fetch). Reset All Settings turns it off.
Auto Switch and Critical Accounts use the macOS keys and defaults: `autoSwitchEnabled`
(true), `autoSwitchFiveHourThreshold` (95, 50...99), `autoSwitchSevenDayThreshold` (99,
50...100), `autoSwitchShowWidgetToggle` (true), `autoSwitchPriorityAccountId` and
`autoSwitchPriorityBaseline` (Unix seconds; the home account), `autoSwitchExcludedAccountIds`
(a sorted array of account ids auto switch never moves Claude Code to; absent when empty, a
non-array value loads as empty), `criticalPace` (50, 10...100),
`criticalHighPace` (80, never below `criticalPace`), `criticalQuietStart` / `criticalQuietEnd`
(0 / 7, 0...23; equal means no quiet hours) and `criticalTimeZone` (`Asia/Ho_Chi_Minh`, an IANA
name). A stored value out of range, or an unknown zone, loads as the default. Reset All
Settings restores them all and keeps the home account and the excluded accounts.

## Launch at startup

Enabled by writing value `ClaudeDashboard` = the quoted exe path under
`HKCU\Software\Microsoft\Windows\CurrentVersion\Run`; removing the value disables it.
Task Manager > Startup apps switches an entry off without removing it, in
`HKCU\...\CurrentVersion\Explorer\StartupApproved\Run` (a binary value whose first byte is odd). Such an
entry reads as off, and turning Open at login on deletes that record. As on macOS the system's list is the
truth: the switch is read again when Settings > General opens and when the window is activated, and a
failed change shows a red line under it.

## Scan behaviour

The Add Account scan classifies each browser profile as Found (a decodable `v10`
session), AppBound (`v20` cookie: the UI says "use the extension") or NoSession.
AppBound profiles are never force-decoded. Deleting an extension-sourced account
from the Settings Accounts pane mutes its install (see the muted rule above).

The scan follows macOS `SetupView`. It reads one browser at a time, picked from
the installed ones (those whose `User Data` directory exists) and saved as
`preferredScanBrowser` in `settings.json`. With two or more browsers and no
saved choice that is still installed, the tab asks which one before it reads
any cookie; otherwise it scans when the tab first opens. Each Found profile's
key is checked with `/api/account`, and its org is resolved as on macOS. Any
account already stored (`contract/cases/dedupe.json`) is skipped. The scan
offers the rest, showing the email (else the profile name), the plan, and
`<Browser>: <Google email, else profile dir>`. When nothing is offered, it
lists each skipped profile in natural order under "Nothing new to add. What
the scan found:". The reasons are: already added as X, signed out (HTTP
401/403), no organization with chat access, could not be read, and, Windows
only, app-bound (use the Browser extension tab). Add Selected stores the picked
accounts as scanned accounts (`source: browser`, `chromeProfilePath` = the
profile dir, `chromeProfileName` = the Google email, else the profile name). It
re-checks dedupe, refreshes and closes the wizard. A pasted key that is saved
closes the wizard too, unless the account has no organization with chat
access: then the warning stays on screen.

## Extension tab

The Add Account wizard's first tab lists every profile under the scan roots below
(one row each: `<Browser> · <profile name, else dir>`, the Google e-mail, the
extension state) and refreshes the states on its 2 s poll. State comes from the
profile's `Secure Preferences`, then `Preferences`, `extensions.settings.<id>` for
the unpacked id and the store ids (`CHROME_WEB_STORE_ID`, `EDGE_ADDONS_ID` in
`app/src/ext_install.rs`, unset until published; each must also be in both host
manifests' `allowed_origins`, a test checks). An entry without `location` is a
tombstone (not installed); a non-empty `disable_reasons` (list, or a non-zero
legacy bitmask) or `state: 0` is **Turned off**; otherwise **Installed**. Installed
wins across ids and files. The row's button opens, in that profile
(`--profile-directory`): claude.ai when installed; otherwise the store page (Edge
Add-ons for Edge when its id is set, else the Chrome Web Store). Browsers ignore
`chrome://` URLs on the command line (verified: Chrome opens a New Tab), so when
turned off, or not installed with no store id, it writes
`%LOCALAPPDATA%\claude-dashboard\extension-setup.html` and opens that as a `file:///`
URL: copy buttons for the browser's extensions page (`chrome://`, `edge://`,
`brave://extensions`) and, when installing, for the folder. Installing with no store
id first writes the embedded extension to `%LOCALAPPDATA%\claude-dashboard\extension`
(files already identical are left alone); the tab also shows that folder with a Copy
button. No silent install exists without enterprise policy, which is not used.

Scan roots, under `%LOCALAPPDATA%`: `Google\Chrome\User Data`,
`Google\Chrome Dev\User Data` (shown as "Chrome Dev", stored as `"chromeDev"`),
`Microsoft\Edge\User Data` and `BraveSoftware\Brave-Browser\User Data`. Arc is
reached only through the extension.

Downgrade: a Windows build from before Chrome Dev support has no `chromeDev`
browser, so it fails to decode a `"chromeDev"` record (the same hazard
`contract/account-schema.md` describes for macOS). Once a Chrome Dev account is
added, do not run such a build.

## Account kinds

Windows has three kinds of account (macOS has only scanned and pasted). Labels
and hints come from `core::account_kind`:

| Kind | How to tell | Settings > Accounts label | Expired-card hint | Re-sync |
|---|---|---|---|---|
| Scanned | `source` is a browser and `chromeProfilePath` is set | `<browser> profile "<profile folder>"` | `Open <browser> Browser profile "<profile name, else folder>" and login to claude.ai, then re-sync.` | re-reads the key from that `v10` profile with the macOS `resyncCore` rules: stop if the profile now holds a different account (by `account_uuid`), else save the key, set `active` and re-resolve the org (`README.md`, "Org selection", with its Re-sync preference for the stored org) |
| Extension | `source: manual` with a binding in `extension-sources.json` | `Browser extension (<browser>)` | `Open <browser> and sign in to claude.ai; the extension sends the new key.` | reads nothing; refreshes usage |
| Pasted key | `source: manual`, no binding | `Pasted key` | `This key was pasted by hand, so it can't be read again. Press Re-sync to paste a new one.` | reads nothing; a single Re-sync opens the Add Account sheet on "Paste a key" in the main window (from the flyout too); Re-sync All shows "This account's session key was pasted by hand. Paste a new one to re-sync it." |

**Re-sync All** re-syncs every account by its kind, then refreshes the accounts
that re-synced in a single pass (macOS `refreshAll(only:)`); a single card's
Re-sync refreshes that account only. Its "Re-syncing… (n/total)" progress counts
every account, as on macOS; per-account failures show after the refresh, where errors
show (see "Refresh"). A profile with no live session (no cookie, or a
key `/api/account` rejects with `401`/`403`) follows macOS: nothing is written, and a
single card's Re-sync opens that profile at `https://claude.ai/login`
(`resync::login_command`; no default-browser fallback, Arc opens nothing); Re-sync All
opens none (see `contract/README.md`, the re-sync outcomes).

## Refresh

The app's refresh follows macOS `refreshAll`: an HTTP `401`/`403` marks the
account `expired` (stored, and expired accounts are no longer polled until a
re-sync); other failures retry 3 times 1 s apart while the card keeps its last-good
usage and sort position, and the error shows on the account page (on the card too when it
is expired or has no usage to show); a successful fetch sets `active`,
`lastSynced`, the plan from `/api/organizations` and a missing `accountUuid` /
`email` from `/api/account`. The Auto Refresh tick keeps its own schedule (only a
settings change restarts it); pinning re-sorts without a fetch; countdowns and the
tray tooltip move every second; a 5h/7d reset that passed more than 10 s ago
triggers a refresh, tried again every 5 s until the account shows a new window. At launch the
stored accounts show at once, before the first fetch. Removing an account fetches nothing.
Usage history older than 90 days is pruned at launch.
After 3 failed refreshes in a row of the account the tray icon follows, or once it is expired, the
icon becomes the red sync mark, its tooltip says so, and the flyout shows the "Sync failing" banner.
Local times use the UTC offset of their own date, not today's, so they stay right across a
daylight-saving change.

## Ping

Ping, Auto Ping and the Ping Log follow macOS exactly (`contract/README.md`, "Ping";
`docs/superpowers/specs/2026-10-17-windows-ping-design.md`). The request sequence is
`core::ping`; the rules (latch per "window not running" episode, 10-minute retry after a
failed auto ping, never on a failed fetch or a capped account) are `app/src/ping.rs`.
`settings.json` key `autoPingEnabled`, default false; Reset All Settings turns it off.
(Its neighbour in Settings > General, `showBurnAnimals`, is described under "settings.json".)
The log is `ping_logs.db` (SQLite, the macOS schema) beside `usage_logs.db` in
`%LOCALAPPDATA%\claude-dashboard`, newest 500 kept. Dev runs never ping.

## Claude Code switch

Follows macOS (`docs/superpowers/specs/2026-10-08-claude-code-account-switch-design.md`;
Windows design `docs/superpowers/specs/2026-10-17-windows-claude-code-switch-design.md`).
Claude Code keeps its login in `%USERPROFILE%\.claude\.credentials.json` (`claudeAiOauth`, plus
other keys such as `mcpOAuth` that a switch keeps) and its identity in `%USERPROFILE%\.claude.json`
(`oauthAccount`); with `CLAUDE_CONFIG_DIR` set both live in that directory. Each refresh copies
the active login into the app's vault, one DPAPI-sealed file per account in
`%LOCALAPPDATA%\claude-dashboard\cc-vault\<account id>.bin`; deleting an account deletes its file.
A switch writes the target's `claudeAiOauth` and `oauthAccount` (temp file + rename, compare
before write, rollback on failure). An account with no usable copy signs in once through its
browser profile (`--profile-directory`), and the waiting prompt names that profile and the account's
email. Only a scanned account stores its profile. For an extension-fed or pasted account every sign-in
(Switch, Sign In, Renew Login, Claude Desktop) first asks: a list of the browser profiles on this PC,
likeliest first (`app/src/login_place.rs`): the one its last sign-in ran in, then the one whose
extension feeds the account (its install id is in the profile's `Local Extension Settings\<id>`
files), then the same Google email, then one that has the extension. After a sign-in that gave the
right email the profile is kept in `%APPDATA%\claude-dashboard\login-profiles.json`
(`{ "<account id>": { "browser", "profileDir" } }`; only a hint, a corrupt file reads as empty). "Open
Usage Page" uses the first two kinds without asking. Dev runs have no switcher.

A config folder with no `.claude.json` (Claude Code never ran there) gets one holding only
`oauthAccount`, created without replacing a file made meanwhile; a file that is not a JSON object is
still refused. A live login that no `.claude.json` names is replaced only when some account's vault
copy equals it exactly; otherwise the switch stops with `ActiveAccountUnknown`.

## Profiles

Rules: `profiles.md` (with its "Profiles on Windows" section). The logic is `core::profiles`,
`core::config_dir`, `core::auto_switch_controller` and `core::login_expiry`; the app calls
`ProfileCoordinator`.

`%APPDATA%\claude-dashboard\profiles.json` (temp file + rename; only the app writes it) holds `profiles`
(`id`, `name`, `configDir`, `accountIds`, `autoSwitch`), `selectedProfileId`, `placedAccountIds`,
`profileVaultKeys`, `declinedProfileFolders`, `profileFoldersOffered` and `seenAccountQuarantines`.
Default's `autoSwitch` is written back to the `autoSwitch*` keys of `settings.json` on every change, for
older builds; after the first launch those keys are never read back.

| | Default | Other profile |
|---|---|---|
| Login | `%USERPROFILE%\.claude\.credentials.json` | `<configDir>\.credentials.json` |
| Identity | `%USERPROFILE%\.claude.json` | `<configDir>\.claude.json` |
| Saved logins | `cc-vault\<account id>.bin` | `cc-vault\<profile id>\<account id>.bin` |
| Launch line (PowerShell) | `claude` | `$env:CLAUDE_CONFIG_DIR = '<configDir>'; claude` |

`auto_switch_logs.db` gains the nullable text columns `profile_id` (NULL is Default), `from_id` and
`to_id`, added when an older database is opened; its rows read as Default's.

## Claude Desktop switch

Follows macOS (`ClaudeDesktopSwitcher`; Windows design
`docs/superpowers/specs/2026-10-27-windows-claude-desktop-switch-design.md`; core `cd_switch`,
app `cd_state.rs` / `cd_flow.rs` / `cd_run.rs`). Claude Desktop's data dir is the newest-`config.json`
one of every `%LOCALAPPDATA%\Packages\Claude_*\LocalCache\Roaming\Claude` (MSIX) and
`%APPDATA%\Claude` (Squirrel) that holds `Local State` (a tie or no config prefers MSIX); none found
means no Desktop switcher. It holds `config.json` (`oauth:tokenCacheV2`, `lastKnownAccountUuid`, other
keys kept) and the Chromium cookie DB `Network\Cookies` (else `Cookies` at the root). Everything is
Chromium OSCrypt: `v10` + 12-byte nonce + AES-256-GCM, the key from `Local State`
(`os_crypt.encrypted_key`, DPAPI); `tokenCacheV2` is the base64 of that blob with no host prefix, a
cookie value carries `sha256(host_key)` first when `meta.version >= 24`; `v20` (app-bound) values are
unreadable and never written over. The cookie write is one `BEGIN IMMEDIATE` transaction (delete then
insert `sessionKey`, `lastActiveOrg`, `routingHint`, `sessionKeyLC`), and both the grant and the cookie
are verified by reading them back. Claude Desktop is the process whose full image path is exactly
`...\AnthropicClaude\app-*\claude.exe` or `...\WindowsApps\Claude_*\app\claude.exe` (helpers
included); Claude Code's `claude.exe` (`~\.local\bin`, npm, a data-dir download) never matches, so
it is never closed. Quit posts `WM_CLOSE` to Desktop's visible windows, waits 5 s, then terminates what
is left and waits 1 s. Desktop has its own DPAPI vault, one file per account in
`%LOCALAPPDATA%\claude-dashboard\desktop-vault\<account id>.bin` (deleted with the account),
never sharing a refresh-token chain with Claude Code. Settings keys `switchDesktopEnabled` and
`autoSwitchDesktopEnabled` (both false; Reset All Settings clears them); the Switch Log gains a
`target` column (0 Claude Code, 1 Claude Desktop) and the `Skipped` outcome. Nothing writes while
Desktop runs; it is quit only after "Close and Switch", never by Auto Switch. Prompt order (one modal
slot): when Desktop runs and is ticked, the Claude Code message shows first, its OK opens "Close Claude
Desktop?", and Close and Switch runs the Desktop step and shows its message; when Desktop is closed and
the setting is on, the Desktop step runs right after the Claude Code switch and one message shows both
results (a browser capture shows "Finish signing in" first). A Desktop failure never undoes the Claude
Code switch. Dev runs (`CLAUDE_DASHBOARD_FAKE_ROWS=1`) have no Desktop switcher. Unverified live (no
Desktop on the build machine): the MSIX dir, `Network\Cookies`, `v10` GCM in `config.json`, and that
`WM_CLOSE` quits rather than hides to tray.

## Auto Switch and Critical accounts

Follows macOS (`docs/superpowers/specs/2026-10-16-critical-accounts-design.md` and the macOS
`AutoSwitchPlanner` / `AutoSwitchController`; Windows design
`docs/superpowers/specs/2026-10-17-windows-auto-switch-critical-design.md`). The planner, the
critical assessment, the X estimate and both logs are pure `core` modules (`auto_switch`,
`auto_switch_log`, `critical`, `usage_ratio`); the app's controller (`app/src/auto_switch.rs`)
runs on the refresh thread after every refresh, and without a fetch when Auto Switch is turned on, an
account is excluded, a home account is ticked or the settings are reset (`Nudge::Evaluate`); any other
change in place (`Nudge::Local`, a manual Switch say) never runs it. Then a switch re-captures Claude
Code's login and moves the badge. Only `ready` accounts are used, through `Switcher::switch_to`: never a
browser, never a prompt. An account with **Exclude from Auto Switch** on (its page's Actions) is
never a target, at any tier (high critical, home, critical, thresholds); it may still be the
active account and be left. Excluding the home account unticks it, an excluded account cannot
be ticked, and an excluded id whose account left the store is dropped on the next evaluation. A manual Switch and an auto switch never run together, and a manual
Switch holds Claude Code on its target until its 5h reset. While auto switch is on and the
active account is in the warning zone, the active account is fetched every 60 s. X is
recomputed at launch and hourly from `usage_logs.db` (default 16 until 100 points of 5h use).
Dev runs (`CLAUDE_DASHBOARD_FAKE_ROWS=1`) have no switcher, so they never switch, and keep the
default X. Settings texts say "tray flyout" where macOS says "menu bar".

Fast-burning accounts (`contract/README.md`, "Fast refresh") have a second 60 s poll beside that
one: a `FastPoll` for the burn targets, recomputed after every refresh by `burn_fast_ids`
(`app/src/refresh.rs`). The refresh loop waits for the earliest of the Auto Refresh tick, the
Claude Code poll and the burn poll; on a poll timeout only the polls that are due fetch, their
accounts unioned into one `Nudge::Some` (`poll_nudge`), so an account in both is fetched once. A
full `Nudge::All` refresh re-arms both polls 60 s on. Turning Auto Refresh off stops the burn poll
at once (`stop_burn_poll_if_off`, on the `Reschedule` the settings change sends).

## Reset plan

The rules are `README.md`'s "Reset plan" (`core::reset_plan`); badges, account page texts and the "↻ now"
mark follow macOS. The reminder is a Windows notification (`app/src/toast.rs`, `app/src/reset_reminder.rs`),
posted once while a Full reset should be pressed now and taken back once it should not; a click opens the
usage page. Quitting removes the notifications, since nothing would handle their click. They are posted under
the app id `ClaudeDashboard`, whose name is the value `DisplayName` of
`HKCU\Software\Classes\AppUserModelId\ClaudeDashboard`: the app writes it before each notification, the
installer writes it too and removes it on uninstall. The app never presses a reset. Dev runs post nothing.

## App reload pipe

The app serves a named pipe `\\.\pipe\claude-dashboard`; the bridge writes
`reload\n` after a successful store change so a running app refreshes. A missing
pipe means the app is not running and is not an error.

## App shell

- **Single instance:** the app holds the named mutex
  `Local\ClaudeDashboardSingleInstance` for its lifetime; a second launch fails
  to acquire it and exits.
- **Main window:** as on macOS it opens by itself only on the first launch
  (`hasLaunchedBefore`); later launches, Launch at startup included, start in the
  tray. Showing it with no accounts opens the Add Account wizard. Closing it hides
  it and returns it to the Dashboard. The tray menu's Quit asks first, with the
  flyout's Quit prompt text.
- **Reload pipe consumer:** the app is the *reader* of `\\.\pipe\claude-dashboard`
  and refreshes on each `reload` line; the bridge (sub-project 1) is the writer.

## Charts

The History and Overview charts follow macOS: the drawn points are the range plus two on each side, a drag
starts after 2 px, a refresh during a drag waits for its end, and each time uses the UTC offset of its own
date. Picking a reset cycle shows that cycle alone and moves the chart to it (its samples, at least 5
minutes, plus 2% on each side); a preset clicked after that keeps the cycle picked, and Show All
returns to the last preset, ending now.
Windows only: a double-click on the chart returns to the picked cycle, or else to the preset.

## Launch cleanup

Run Command and the Command Log were removed (as on macOS). At startup the app
deletes the files they left behind, ignoring every error:
`%LOCALAPPDATA%\claude-dashboard\command_logs.db` (with its `-wal` and `-shm`)
and `%APPDATA%\claude-dashboard\run-commands.json`
(`migration::run_launch_cleanup`). It does not run under
`CLAUDE_DASHBOARD_FAKE_ROWS` or `CLAUDE_DASHBOARD_SMOKE`.

## Claude Code badge

**Active Claude Code account.** `%USERPROFILE%\.claude.json` ->
`oauthAccount.emailAddress` (trimmed; missing, unparseable or blank is none) is
matched against each account's email, ignoring case. A match shows the green dot
(Claude Code badge). It adds a sort tier after pinned accounts and before burn
rate, applied only when no account is pinned; the badge shows regardless.

## Installer

`apps/windows/scripts/build-msi.ps1` builds the release workspace, then runs
`cargo wix` (WiX 3.14, `apps/windows/app/wix/main.wxs`) to produce
`apps/windows/target/wix/ClaudeDashboard-x64.msi`. The version comes from the
Cargo workspace version, which `scripts/sync-version.sh` keeps equal to `/VERSION`.

- **Scope:** per user, x64 (`InstallScope="perUser"`, `InstallPrivileges="limited"`);
  no admin prompt. Everything lives under the user's profile and HKCU.
- **Install dir:** `%LOCALAPPDATA%\Programs\ClaudeDashboard\`, holding
  `claude-dashboard.exe`, `claude-dashboard-bridge.exe` and
  `com.claude_dashboard.bridge.json`.
- **Registry:** the two native-messaging keys from "Registration", the notification
  name from "Reset plan", plus the marker values `HKCU\Software\ClaudeDashboard`
  `Installed` and `StartMenuShortcut`.
- **Start Menu:** a per-user shortcut "Claude Dashboard" targeting the installed exe.
- **Icon:** `app/ui/assets/app-icon.ico` is linked into `claude-dashboard.exe` as
  resource id 1 (gpui loads the window icon by that id; Explorer and the shortcut use it
  too) and set as `ARPPRODUCTICON` for Settings > Apps. `scripts/make-icon.ps1` rebuilds
  it from the macOS AppIcon PNGs.
- **UpgradeCode** `173B2BBC-0CBB-472C-B3BF-E88EE21C4D58`, fixed forever. The three
  component GUIDs (`AppFiles`, `NativeMessagingHost`, `ToastAppId`) are fixed too and must
  never change, or upgrades orphan files and keys.
- **Upgrade:** `MajorUpgrade` (scheduled after `InstallInitialize`) replaces the
  old version in place. A downgrade is refused with "A newer version of Claude
  Dashboard is already installed."
- **Uninstall:** removes the files, the install and Programs directories (when
  empty), the Start Menu shortcut, both native-messaging keys, the notification name and the
  `ClaudeDashboard` value under `HKCU\...\CurrentVersion\Run` (the app's Launch at
  startup). The `Run` value is dropped by a deferred `reg.exe delete` custom
  action, conditioned on `REMOVE="ALL" AND NOT UPGRADINGPRODUCTCODE` so an upgrade
  keeps the setting, and `Return="ignore"` because the value may be absent.
- **User data is never touched:** the installer does not reference
  `%APPDATA%\claude-dashboard` or `%LOCALAPPDATA%\claude-dashboard`, so accounts,
  settings and logs survive both upgrade and uninstall.
- **One-liner:** `/install.ps1` (published URL, must stay at the repo root;
  `irm .../install.ps1 | iex`) resolves the latest release's assets by exact
  name, stops a running `claude-dashboard.exe`, runs `msiexec /i <msi> /passive
  /norestart` (exit 0 or 3010 is success), unpacks the extension zip to
  `%LOCALAPPDATA%\claude-dashboard\extension` (replacing that folder only) and
  starts the app. A release without the MSI is an error; one without the zip
  only skips the extension. It never calls `exit` (under `iex` that closes the
  user's shell), stays ASCII-only for Windows PowerShell 5.1, and loads
  definitions only when `CLAUDE_DASHBOARD_INSTALL_TEST` is set.
  `apps/windows/scripts/test-install-ps1.ps1` checks it.
- **Artifacts:** `ClaudeDashboard-x64.msi` and `claude-dashboard-extension.zip`.
  The zip is built by `apps/windows/scripts/pack-extension.ps1` with .NET
  `ZipArchive`, using `/` entry names and an allowlist of eleven files
  (`manifest.json`, `background.js`, `popup.html`, `popup.js`, `lib/extension-id.js`,
  `lib/status.js`, `lib/sync.js`, `icons/icon-{16,32,48,128}.png`), so a local
  `extension-private.pem` can never be packed. `-Store` writes the store-upload
  zip: the same files with the manifest `key` line removed (the store assigns its
  own id). `test-pack-extension.ps1` checks both. The app embeds the same files
  (`app/src/ext_install.rs`) for the wizard's unpacked fallback.

## Updates

Release checks and decisions live in `core::update` (shared with Linux); the
download and install live in the app (`apps/windows/app/src/updater.rs`).

- **Endpoint:** `GET https://api.github.com/repos/haiz/claude-dashboard/releases/latest`
  with `Accept: application/vnd.github+json`, `X-GitHub-Api-Version: 2022-11-28`
  and `User-Agent: claude-dashboard/<version>`; 20 s timeout. A non-200 or
  transport failure is an error.
- **Version:** the tag is `vX.Y.Z`; one leading `v` is stripped. `is_newer`
  compares dot-separated components numerically (missing component = 0,
  non-numeric components dropped), so `1.18.10 > 1.18.9` and an equal or lower
  version is never offered.
- **Ignored:** a `draft` or `prerelease` release yields no update.
- **Asset:** the release must carry `ClaudeDashboard-x64.msi`; a newer release
  without it is an error ("The release has no Windows installer.").
- **Schedule:** the background loop wakes hourly and checks when the last check
  is at least 24 h old (`CHECK_INTERVAL_S` = 86400), never checked, or the clock
  moved backwards. The stamp is written before the request.
- **Settings:** `settings.json` keys `autoUpdate` (bool, default `true`) and
  `lastAutoUpdateCheck` (Unix seconds, omitted until the first check).
- **Installed copy only:** auto-update runs only when the exe is
  `%LOCALAPPDATA%\Programs\ClaudeDashboard\claude-dashboard.exe` (compared
  case-insensitively, `/` read as `\`). A dev build may check but shows
  "Development build — install the MSI to update" and never downloads or runs
  `msiexec`. Auto-update also requires `autoUpdate` on and `DISABLE_AUTOUPDATER`
  not equal to `1`. The loop does not run under `CLAUDE_DASHBOARD_SMOKE` or
  `CLAUDE_DASHBOARD_FAKE_ROWS`.
- **Auto vs manual:** both do the same, as on macOS: a newer release is downloaded,
  the relauncher started and the app quits. The daily check shows its state in Settings >
  General > Updates like "Check for Updates" does, and turning Auto-update on checks at
  once when a check is due.
- **Download checks:** the version in the release must match `[0-9A-Za-z.-]+`
  (it names a temp file). The MSI is streamed to
  `%TEMP%\ClaudeDashboard-update-<version>-<uuid>.msi` with a 300 s timeout and
  must be at most 200 MiB and start with the OLE compound-file magic
  `D0 CF 11 E0 A1 B1 1A E1`. Otherwise the file is deleted and the update fails
  ("The update is too large." / "The downloaded update is not a Windows
  installer.").
- **Relauncher:** a hidden, detached `powershell.exe` (`-NoProfile
  -NonInteractive -ExecutionPolicy Bypass -WindowStyle Hidden`, `CREATE_NO_WINDOW`
  only — not `DETACHED_PROCESS`: a detached `powershell.exe` exits without running
  `-Command`; the child is in no job, so it outlives the app). Its script waits for the app's PID to exit (up to 30 s),
  runs `msiexec /i "<msi>" /passive /norestart` and waits for it, then starts the
  installed exe. Waiting first means Windows Installer never meets a locked exe
  and the single-instance mutex is free on relaunch. Each path is a PowerShell
  single-quoted literal with `'` doubled, and also U+2018, U+2019, U+201A and
  U+201B, which PowerShell treats as single quotes. The script carries no secrets.

## Release

`.github/workflows/release-windows.yml` runs on `windows-latest` after
`scripts/release.sh` publishes a release (`release: types: [published]`), or by
`workflow_dispatch` with an existing `tag` as the retry path. It checks out the
resolved tag, installs the pinned toolchain, runs clippy and tests with
`--locked`, installs WiX 3.14 from the pinned zip (SHA-256 verified) and
`cargo-wix` 0.3.9 (`--locked --version`), builds the MSI, packs the extension and
runs `gh release upload ... --clobber` for `ClaudeDashboard-x64.msi` and
`claude-dashboard-extension.zip`.

Build input: `CLAUDE_DASHBOARD_RELEASE_DATE` (`yyyy-MM-dd`), the tag's commit
date (`%cs`), set before the MSI build. `app/build.rs` bakes it into the binary
for the About header ("Oct 17, 2026"); unset or empty (local builds, or no git
output) means no date is shown.

Guardrails, the same five as `release-linux.yml`: published-release trigger only
(never a tag push); upload only (exactly one `gh release` line, which is `upload`;
no `gh api`; the only `uses:` is `actions/checkout`); never name the macOS
artifacts `ClaudeDashboard.app.zip` or `claude-dashboard-cli.tar.gz`; never write
release notes (`release.sh` does); never commit or push. Windows-specific: the
exact MSI and zip upload paths, the WiX SHA-256 and the `cargo-wix` pin must
appear, and checkout must be pinned to the resolved tag.
`scripts/test-release-workflow.sh` enforces all of this on both workflows against
a comment-stripped copy of each file.

## Manual smoke test

End-to-end extension → bridge → store is verified by hand (the automated
`roundtrip` test covers framing and the rejected path; the happy path is
covered by the handler's unit tests):

1. Build the bridge, then run `apps/windows/scripts/register-dev-host.ps1`
   with the built exe path and the fixed extension id.
2. Load `apps/windows/extension/` as an unpacked extension.
3. Open claude.ai logged in. The extension popup should show
   "Synced <email>", and the account should appear in `accounts.json`.

### UI smoke test

`CLAUDE_DASHBOARD_FAKE_ROWS=1 cargo run -p claude-dashboard` (stop any installed copy first; it holds the
single-instance mutex). Check each pane:

- **Dashboard:** five cards: alice (pinned, Pro), bob (Max 5x, green Claude Code dot, Fable ring at 40%),
  carol (5h at 100%), dave (expired, pasted-key hint), erin (expired, scanned-browser hint).
- **Account page (bob):** summary gauges, History chart with a reset inside the last 24 h and a limited
  point, Reset Cycles list, Open Usage Page, Profiles buttons; Pin / Re-sync / Remove.
- **Overview:** one line per account with data, the legend rows toggle a line, hover card,
  pan and window chips; Speed shows %/h per account and a bold Total.
- **Settings > Accounts:** Add Account wizard (extension / scan / paste), Re-sync All progress `(n/5)`,
  the trash button, kind labels (Google Chrome profile "Default", Browser extension (Microsoft Edge), Pasted key).
- **Settings > General:** About header, info tips on Enable auto refresh and Interval, interval stepper,
  Open at login, Updates card, Reset All Settings with confirmation (accounts, logs and launch at
  startup kept). The stepper and Reset write the real `settings.json`, even under FAKE_ROWS.
- **Help:** the topic chips and their cards; search highlights matches, Esc clears it.
- **Profile page:** launch line, login warnings, member cards with their "..." menu, Auto Switch.
- **Settings > Profiles:** Add Profile sheet, rename, delete.
- **Tray flyout:** left-click the tray icon; cards fit, Quit confirmation.
