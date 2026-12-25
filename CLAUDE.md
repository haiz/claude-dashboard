# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## Project Overview

macOS menu bar app (SwiftUI) that monitors Claude.ai token usage across multiple accounts. Extracts session keys from the encrypted cookie database of a supported Chromium browser (Chrome, Chrome Dev, Arc, Brave, or Edge), fetches usage data from Claude.ai API, and displays real-time utilization with burn-rate-based sorting.

## macOS and Windows must match

The macOS app and the Windows app have the same logic: burn rate, speed, X, critical accounts, the reset plan,
Auto Switch, profiles, refresh and expiry rules, pings, chart math, and what the UI shows, sorts and says for
them. The same inputs must give the same numbers and the same decisions. For any change to such logic:

1. Change the rule in `contract/` first, with its case file in `contract/cases/` (add one for a new rule).
2. Change macOS (Swift) and Windows (`apps/linux/core`, `apps/windows/app`) **in the same change**. A feature
   or fix for one of them is not done until the other has it. Never leave "macOS only for now".
3. Both test suites read the shared case file; where a rule has none, write the same tests on both sides.
4. Before changing one side, read the other side's code for that rule. If they already differ, fix that too.
5. A difference that is meant (the platform has no equivalent, say) is written down in `contract/windows.md`, or
   `contract/profiles.md` for profiles. Any other difference is a bug.

Swift builds only on a Mac: when working elsewhere, still make the Swift change and say it was not compiled.

## Build & Test Commands

```bash
# Generate Xcode project from project.yml (required after adding files/targets)
cd apps/macos && xcodegen generate

# Build
xcodebuild -project apps/macos/ClaudeDashboard.xcodeproj -scheme ClaudeDashboard build

# Run all tests (app + Shared)
xcodebuild -project apps/macos/ClaudeDashboard.xcodeproj -scheme ClaudeDashboardTests test

# Run the helper CLI tests — a separate bundle; the scheme above never compiles Helper/
xcodebuild -project apps/macos/ClaudeDashboard.xcodeproj -scheme ClaudeDashboardHelperTests test

# Run a single test class
xcodebuild test -project apps/macos/ClaudeDashboard.xcodeproj -scheme ClaudeDashboardTests -only-testing:ClaudeDashboardTests/UsageDataTests

# Run a single test method
xcodebuild test -project apps/macos/ClaudeDashboard.xcodeproj -scheme ClaudeDashboardTests -only-testing:ClaudeDashboardTests/UsageDataTests/testDecodeUsageData

# Run the GNOME Shell extension's test suite (apps/linux/)
cd apps/linux && CLAUDE_DASHBOARD_REPO="$(git rev-parse --show-toplevel)" gjs -m tests/run.js

# Guard: the limit-resets field name must not appear in any tracked file (also run in CI)
bash scripts/test-no-codename.sh

# Windows: core on Windows (paths, DPAPI, v10 cookies)
cd apps/linux && cargo test -p claude-dashboard-core
# Windows: the bridge workspace (framing, sources, handler, roundtrip)
cd apps/windows && cargo test --workspace
# Windows: the browser extension
cd apps/windows/extension && node --test
# Windows: run the gpui app (CLAUDE_DASHBOARD_FAKE_ROWS=1 seeds sample cards, no network)
cd apps/windows && cargo run -p claude-dashboard
# Windows: build the per-user MSI (needs WiX 3.14 + cargo-wix 0.3.9; output apps/windows/target/wix/)
powershell -File apps/windows/scripts/build-msi.ps1
# Windows: check the extension zip packer
powershell -File apps/windows/scripts/test-pack-extension.ps1
# Windows: check the one-liner installer (install.ps1), offline
powershell -File apps/windows/scripts/test-install-ps1.ps1
```

No external dependencies — pure native Swift (SwiftUI, AppKit, Combine, Security, CommonCrypto, SQLite3).

## Architecture

**Data flow:** Browser cookies — Chrome/Chrome Dev/Arc/Brave/Edge (SQLite + AES decryption) → Session keys (AES-GCM encrypted in UserDefaults) → Claude.ai API → Usage data → ViewModel → SwiftUI views

### Services Layer
- **BrowserCookieService** — Decrypts the SQLite cookie DB of Chrome, Chrome Dev, Arc, Brave, or Edge using PBKDF2-SHA1 + AES-128-CBC. The Safe Storage password is read from the Keychain per-browser, under that browser's own service name (e.g. "Chrome Safe Storage", "Brave Safe Storage" — see `Browser.swift`; Chrome Dev shares Chrome's). Copies DB to avoid WAL locks.
- **UsageAPIService** — Fetches `/api/organizations/{orgId}/usage` from claude.ai. Plan tier
  comes from the **organizations** endpoint's `capabilities` (`claude_pro` / `claude_max`),
  never from the usage response — `extra_usage` is a pay-as-you-go overage toggle with no
  tier field. The API exposes no Max 5x vs 20x signal, so consumer Max accounts resolve to
  the generic `Max`. A `raven` org is Team or Enterprise by its `raven_type`; a chat-only org is
  Free only when `analytics_subscription_plan` is `claude_free`; anything else is nil (keeps the
  stored plan, never guessed). Handles session key refresh via Set-Cookie headers.
  Account identity comes from `/api/account` (`fetchAccount`), which returns the
  account's own `uuid` and `email_address` — `orgId` identifies an organisation,
  not an account, and is never used for dedupe. See `contract/README.md`'s
  "Account identity" and "Org selection" sections.
- **CryptoService** — AES-GCM encryption of session keys at rest, with the key derived via HKDF from the machine's `IOPlatformUUID`. Session keys live inside the `Account` JSON in UserDefaults, not in the Keychain.
- **AccountStore** — CRUD over UserDefaults JSON persistence. Publishes changes via Combine `@Published`.
- **ClaudeCodeSwitcher** (`Services/ClaudeCodeSwitch/`) — one-click switch of the account Claude
  Code uses in one config folder: `~/.claude` for Default, else the profile's `CLAUDE_CONFIG_DIR`
  (one switcher per profile, see **Profiles**). Each refresh copies the active `claudeAiOauth` from the
  profile's Keychain entry (`Claude Code-credentials`, plus `-<8 hex>` for another folder) into a per-account vault (`ClaudeDashboard.cc-vault`),
  since Claude Code rotates refresh tokens; Switch saves the active account, writes the target's
  credential (keeping `mcpOAuth`) and its `oauthAccount` in the folder's `.claude.json` (`~/.claude.json` for Default). Capture and switch
  are serialized by a lock. Switch refuses when Claude Code's active login is not a dashboard
  account or the profile folder's `.claude.json` (`~/.claude.json` for Default) names no account, while it holds a live login that no vault copy matches (a missing `.claude.json`, as in a folder Claude Code never ran in, is created holding only `oauthAccount`). All Keychain access
  goes through `/usr/bin/security` (no access prompt); writes send hex on stdin of `security -i` when the
  command line is at most 4032 characters (it truncates longer lines), otherwise hex in argv,
  matching Claude Code's own rule. Disabled under XCTest (`ClaudeCodeSwitcher.live(isRunningTests:)`
  returns nil). Never copy one account's login between folders: two copies of one refresh-token
  chain kill each other. Another `CLAUDE_CONFIG_DIR` is only safe as its own profile, which holds
  its own login for the account.
  Spec: `docs/superpowers/specs/2026-10-08-claude-code-account-switch-design.md`.
- **ClaudeCodeLoginProvisioner** (`Services/ClaudeCodeSwitch/`) — switching to a **captured**
  account swaps its stored refresh token in: one click, no browser (the token endpoint renews
  without the elevated-auth gate, for ~30 days until `refreshTokenExpiresAt`, a fixed absolute
  deadline that does **not** extend on refresh — verified: the endpoint returns
  `refresh_token_expires_in` as seconds-to-that-fixed-deadline). An account with **no usable
  vault copy** (`notCaptured` / `loginExpired`) can't be minted silently — claude.ai gates the
  first grant behind a recent interactive sign-in. So a Switch opens that account's **exact
  browser profile** (`BrowserProfileOpener`) on Claude's OAuth consent page with a loopback
  redirect (`OAuthCallbackListener`); the user signs in there, `ClaudeCodeOAuthClient` exchanges
  the returned code, the email is verified, and `ClaudeCodeSwitcher.store` saves it to the vault
  before the switch. The specific profile matters: the default browser could grant the wrong
  account. `needsLogin` (active, credential blanked) keeps a "Run /login" message (`store` writes
  the vault, not the active slot). Nil under XCTest, like the switcher. (Git history has removed
  silent-mint `ClaudeAIGrantClient` and a terminal `claude auth login` handoff — the first used an
  undocumented endpoint behind the 24h gate; the second couldn't target the per-account profile.)
  From 7 days before a member's vault `refreshTokenExpiresAt` (`LoginExpiry`, deadlines from
  `ClaudeCodeSwitcher.switchState` via `ProfileRuntime.loginDeadlines`) the profile page and the popover
  warn (`ProfileWarning.loginExpiring`); **Renew Login** (`renewClaudeCodeLogin`) runs the same browser
  sign-in and stores the vault copy without switching; a `notCaptured` account's page shows the same button as **Sign In** (`LoginButtonKind`). Not offered for the active account (/login).
- **AutoSwitch** (`Services/AutoSwitch/`) — moves Claude Code to another account when the
  active one reaches 5h >= T5 or 7d >= T7 (default 95/99), or to a ticked account
  right after its 5h reset. Auto Switch is **per profile** (settings and controller; on the profile
  page, no longer in Settings > General): each profile only moves among its own accounts, and
  Default's settings are also written to the old global keys. Rules in **Profiles**. `AutoSwitchPlanner` is pure (three tiers, score = 7d days elapsed
  x (98 - 7d%), random within 85% of the top); `AutoSwitchController` holds the in-memory lock,
  a 10-minute failure cooldown, the last event (`lastEvent`, no longer shown in the footer) and the Switch Log (`AutoSwitchLogStore`,
  `auto_switch_logs.db`: each switch and failed attempt, and one row per no-candidate stretch; manual Switch presses are logged
  there too, tagged Manual via the `trig` column, 0 auto / 1 manual). It only uses `.ready` accounts via
  `ClaudeCodeSwitcher.switchTo`: never a browser, never `switchMessage`. An account with
  **Exclude from Auto Switch** on is never a target at any tier; excluding the home account unticks it.
  The account page's Exclude (and home tick) are Default's (its settings, written back to
  `autoSwitchExcludedAccountIds`); each other profile's excludes live on that profile's page.
  Spec: `docs/superpowers/specs/2026-10-13-auto-switch-design.md`.
- **Profiles** (`Services/Profiles/`): a profile is one Claude Code config folder
  (`CLAUDE_CONFIG_DIR`) with its accounts and its own Auto Switch. **Default** (`configDir` nil,
  `~/.claude`, id `Profile.defaultId`) always exists and cannot be deleted. `ProfileStore` persists
  the profiles, the selected one, vault keys written and declined folders (migrates from the
  global Auto Switch keys on first launch, reconciles accounts on every launch). An account may
  belong to **no** profile: only a never-seen account (not in the `claude-dashboard.placedAccountIds`
  set that reconcile keeps) joins Default; one the user removed from every profile stays in none.
  Remove from profile is always possible (the active account asks for confirmation first and Claude Code there switches
  to a replacement: a candidate, else the used-up ready member that resets soonest, else none; only that
  profile's vault copy is deleted). An account in no profile is still refreshed and listed in Settings
  > Accounts, never an Auto Switch candidate, and shows dimmed and sorted last in the sidebar and on the
  general dashboard (`DashboardViewModel.accountStatesMembersFirst`, caption "In no profile" on the card).
  `ProfileCoordinator` builds one `ProfileRuntime` per profile (its switcher, `AutoSwitchController`
  and last refresh result) and evaluates them sequentially, Default first; evaluations are serial and a
  profile whose switch is running (`ProfileRuntime.isSwitching`) is skipped. Reconcile never runs its
  destructive part on an untrusted account list (quarantined store, or empty while profiles name accounts). `ConfigDirectory` is pure:
  canonical path (`~` expanded, trailing `/` removed, symlinks not resolved), Keychain service
  (`Claude Code-credentials-` + first 8 hex of SHA-256 of the literal path; Default has no suffix),
  file locations, slug and launch line. `ProfileCredentialVault` is the vault per profile: key is the
  bare `accountId` for Default, `<profileId>:<accountId>` otherwise, so no refresh-token chain is
  ever shared between profiles (a copied chain is refused by `isCopiedChain`). `ExistingFolderScanner`
  offers `~/.claude-*` folders holding a `.claude.json`; `ProfileActivityProbe` tells whether a
  folder is in use (a `projects/*/*.jsonl` changed in the last 30 minutes), which feeds
  `busyElsewhere`: a non-critical target prefers accounts not active in an in-use
  profile, within each threshold tier (a healthier tier still wins over idleness). The menu bar follows the selected profile (set from a profile's page or Settings > Profiles); the popover has one tab per profile and shows the viewed one (a tab click never changes the selection); the general dashboard shows
  every account (with a chip per profile where it is active), a profile page only its members. The
  `chromeProfilePath` / `chromeProfileName` JSON keys of `Account` do not change. Claude Desktop
  switching stays Default only.
  Spec: `docs/superpowers/specs/2026-12-14-claude-code-profiles-design.md`; rules and fixture:
  `contract/profiles.md`.
- **Critical** (`Services/Critical/`) — `UsageRatioController` recomputes X (7d % per full 5h window,
  all accounts pooled, last 3 days of `usage_logs`, `resetsAt` jitter tolerated) at launch and hourly
  into `ratio_logs.db` (90 days; default 16 until 100 points of 5h use exist); the Dashboard header
  shows it with a history chart. `CriticalPlanner` (pure) marks an account **critical** when
  `7d + usable hours / 5 x pace x X <= 100` at its weekly reset (pace 50, quiet hours 00:00-07:00
  Asia/Ho_Chi_Minh excluded) and **high critical** at pace 80 around the clock; `CriticalSettings`
  holds all five values. Auto switch order: high critical > home (bolt) > critical > threshold tiers;
  a target needs a free 5h window (`resetsAt == nil` or `<= 2%`); after a critical switch or a
  manual Switch, `AutoSwitchHold` keeps Claude Code there until its 5h reset (the critical rules
  skip a held account; home and thresholds still apply). The 5h threshold waits out the last 5
  minutes of the home (no high critical waiting) or most critical account's window when the 5h used
  in the last N+1 minutes (`usage_logs`) fits in what is left less 1%.
  The deadline is the weekly reset unless a free Full reset must be used first (**Reset plan**).
  Spec: `docs/superpowers/specs/2026-10-16-critical-accounts-design.md`.
- **Reset plan** (`Services/Critical/ResetPlanner.swift`; Windows `core::reset_plan`) — a Full reset empties 5h and 7d but
  keeps the weekly `resets_at`, so an account holding one that expires in under 7 days gets its own
  deadline and an advice: keep (the week resets first), burn first, or use now. The deadline replaces the
  weekly reset in `CriticalPlanner.assess` and `AutoSwitchPlanner.score` (`AutoSwitchAccount.resetPlan`,
  no default). Use now turns the 7d badge to "↻ now" and posts one notification while it stays
  due, taken back once it is not (`Services/ResetReminder/`, nothing under XCTest; Windows `app/src/reset_reminder.rs` over `toast.rs`, nothing in dev runs); a click opens the usage page. The app
  still never presses a reset. Rules and fixture: `contract/README.md`, "Reset plan",
  `contract/cases/reset-plan.json`. Spec: `docs/superpowers/specs/2026-12-23-reset-aware-deadline-design.md`.
- **Ping** (`Shared/PingService.swift`, `Services/Ping/`) — starts an account's 5h/7d window by
  sending one short claude.ai message with its session key (create conversation, completion,
  delete; see `contract/README.md`, "Ping"). The account page's **Ping** button pings by hand;
  Settings > General > **Auto Ping** (key `autoPingEnabled`, default off, one switch for every
  account) makes `PingController` ping each `.active` account whose fresh usage shows
  `five_hour` or `seven_day` `resets_at: null` and neither window at 100%, latched until both windows run again, with a
  10-minute retry after a failed auto ping. `PingLogStore` keeps the newest 500 pings in
  `ping_logs.db` (Tools > Ping Log). `PingMigration` deletes Run Command leftovers
  (`command_logs.db`, `runCommand_*` keys) at launch. Windows removed Run Command too and deletes its leftovers at launch (`apps/windows/app/src/migration.rs`).
  Spec: `docs/superpowers/specs/2026-10-14-ping-design.md`.
- **Burn animal animation** — with `showBurnAnimals` on, only the 5h ring alternates percentage and
  animal (10 s shared phase, 12 fps, 600 s activity window; none once 5h >= 100%; 7d/Fable/Overview
  legend/Help sample show none). Level 6 is a rocket above the cheetah; the current rate comes from three samples
  with a 50 s minimum gap. With Auto Refresh on, an account at cheetah or rocket is refreshed
  alone every 60 s. Rules and fixture: `contract/cases/animal-display.json`; pure model in Swift
  `AnimalDisplayModels` and Rust `core::animal_display`. macOS: `AnimalDisplayClock`,
  `BurnAnimalAssetCatalog`, `Resources/BurnAnimals`; Windows: `app/src/animal_clock.rs`,
  `animal_assets.rs`, `ui/assets/burn-animals`. Sprite sheets are generated from
  `tools/burn-animal-animation/` (Blender, build time only); after changing them run
  `python3 -I tools/burn-animal-animation/validate_assets.py` on the tool dir and both app copies.
  Spec: `docs/superpowers/specs/2026-10-27-burn-animal-animation-design.md` and
  `docs/superpowers/specs/2026-10-29-rocket-burn-level-design.md`.
- **Limit resets** (`Shared/LimitResets.swift`, `LimitResetsText.swift`, views `LimitResetBadge` and
  `LimitResetsSection`) — a usage-payload field ("the limit-resets field") lists the free resets an
  account holds, each with a count and an expiry. `/usage` is requested with that field's query
  parameter; the field name is stored base64-encoded and decoded at runtime, never written in
  plain text (`scripts/test-no-codename.sh` enforces it, run in CI). The app only reads the field
  and never calls the reset endpoint (no reset button); the account page's "Limit resets"
  section has an **Open Usage Page** button that opens `claude.ai/settings/usage` in the
  account's own browser profile (`UsagePage` on macOS, `app/src/usage_page.rs` on Windows; a
  pasted key, or a browser that won't launch, uses the default browser). Dashboard cards show a badge beside the
  7d label (full reset) and the F label (fable reset): a clockwise arrow icon (SF Symbol on
  macOS, a Lucide SVG on Windows, `view-refresh-symbolic` on GNOME, not a text character) plus the
  count, blue, red when it expires in under 7 days. Badges show on dashboard cards, the
  popover/flyout and the account-page gauges; the account page also has a "Limit resets" section
  with the expiry detail lines (macOS, Windows; Linux shows badges only: GNOME `accountRow.js`).
  Windows: the `model.rs` badge/lines mapping and the badge in `src/ui/gauge.rs`, over
  `core::limit_resets_text`. Rules and fixture: `contract/cases/limit-resets.json` and
  `contract/README.md`, "Limit resets"; Rust `core::limit_resets` and `core::limit_resets_text`;
  JS `apps/linux/lib/limitResets.js` and `lib/timestamp.js`.

### ViewModel
- **DashboardViewModel** — `@MainActor` observable. Parallel refresh via `TaskGroup`. Sorts accounts by burn rate (utilization / time-remaining). The menu bar label follows `menuBarState` (the selected profile's pinned member, else its active account, else its top member by burn rate, each preferring one with usage); after 3 failed refreshes in a row of that account (`consecutiveFailures`, in memory) or when it is expired, `menuBarSyncFailing` swaps the percentage for a red sync mark and the popover shows a "Sync failing" banner.

### Views
- **ClaudeDashboardApp** — Entry point. `MenuBarExtra` with `AppDelegate` managing window lifecycle.
- **MenuBarPopover** — Compact menu bar dropdown. Expand button opens `MainWindow`.
- **MainWindow** — System Settings-style `NavigationSplitView`. `SidebarView` lists Usage (Dashboard, Overview), Profiles (one row per profile, opening `ProfilePane`: launch line, warnings, member accounts, that profile's Auto Switch), Accounts (one row per account), Tools (Ping Log, Switch Log, Help) and Settings (Profiles, Accounts, General); `DashboardViewModel.selection: SidebarItem` picks the pane. Each pane starts with a `PaneHeader` (title + its buttons; the AppKit window has no native toolbar).
- **DashboardPane / AccountPane** — the `AccountCard` grid, and the per-account page (header, `UsageGaugeRow`, the `AccountDetailView` chart, actions). The History toolbar's range label ("14:02 2% → now 9%") comes from `ChartWindowSummary` (Rust `core::chart::window_summary`), rules in `contract/cases/chart-window-summary.json`.
- **Overview charts** — the Overview pane has two charts, Usage and Speed, switched in the pane header (`overviewChartMode`). Speed (`OverviewSpeedChart`, `SpeedSeries`) draws Max-equivalent %/h per account plus a bold Total, in 6/10/20/30 min steps (`overviewSpeedStepMinutes`); rules in `contract/cases/speed-series.json` and `contract/README.md`, "Speed series"; Rust `core::speed_series`.
- **AccountCard / UsageBar** — Per-account display with color-interpolated progress bars (green→red).
- **HelpView** (Tools > Help) — the content is data, `HelpTopic.blocks` in `HelpContent.swift` (Markdown text, `{sym:name}` for an inline SF Symbol), drawn by the components in `HelpBlocks.swift` and searched by `HelpSearch` (pure: every query word in a block or its topic title, a matching subheading keeps its section; ⌘F focuses the field, Esc clears it). While searching, matching words are highlighted (`HelpMarkup.highlight`, fed by the `helpHighlight` environment value; same case/accent-insensitive match). Keep the wording in step with the UI labels it names.
- **SetupView** — Wizard scanning browser profiles for active Claude sessions. Offers the installed browsers (Chrome, Chrome Dev, Arc, Brave, Edge) and scans the one the user picks, remembering the choice in `preferredScanBrowser`.
- **Settings panes** (`Views/Settings/`) — `ProfilesSettingsPane` (add, rename, delete a profile, existing folders), `AccountsSettingsPane` (add via the `SetupView` sheet, delete, Re-sync All) and `GeneralSettingsPane` (About header, Startup, Auto Refresh, Updates; Auto Switch moved to the profile page). Startup's **Open at login** (default off) is `LaunchAtLoginController` over `SMAppService.mainApp` (`Services/LaunchAtLogin/`): no stored key, the state is read from Login Items each time, in memory under XCTest; Reset All Settings turns it off. Toggling it in a Debug build registers that Debug build. There is no account rename UI (profiles can be renamed); an account's name is derived at sync time (email when available, else the browser profile name).

### Tests
- **ClaudeDashboardTests** — the app bundle, hosted by `ClaudeDashboard.app`.
- **ClaudeDashboardHelperTests** — a second bundle with no test host, compiling
  `Helper/` (minus `main.swift`) and `Shared/` directly; this is the only way
  anything under `Helper/` is reachable from `xcodebuild test`. `SyncCommand` is
  driven through `runAsync(env:)` with an injected `Environment`, so tests never
  touch a browser, the Keychain, UserDefaults or the network. Code shared by both
  bundles lives in `ClaudeDashboardTests/TestSupport/` and nowhere else.

### Models
- **Account** — Core model with `AccountPlan` enum (pro/max5x/max20x/max200/team/enterprise/free; 5x/20x are no longer derived) and `AccountStatus` (active/expired/error).
- **UsageData** — Decoded API response with `UsageLimit` entries for the 5-hour and 7-day
  windows, plus an optional Fable window. Fable has no top-level field: it is derived from
  the `limits` array entry whose `scope.model.display_name` is `"Fable"`, reading `percent`
  rather than `utilization`. `seven_day_sonnet` is a removed field the decoder ignores.
  `resetGrants` holds the parsed limit-reset grants (see Limit resets).

### Linux
- **apps/linux/lib/** — canonical pure modules (no `gi://` or `resource:///org/gnome/shell` imports)
  ported from macOS: ring-gauge geometry, colors, and burn-rate math. Consumed by both the
  GNOME extension and the GTK app. The extension reaches `lib/` via symlink at
  `apps/linux/gnome-extension/lib` → `../lib`.
- **apps/linux/tests/** — test suite (ESM, run under `gjs`) driving the pure modules. Run with
  `cd apps/linux && CLAUDE_DASHBOARD_REPO="$(git rev-parse --show-toplevel)" gjs -m tests/run.js`.
- **apps/linux/gnome-extension/** — a GNOME Shell panel indicator driving the same
  `claude-dashboard-helper` binary the CLI uses.

### Windows
- **apps/windows/** — a separate Cargo workspace (Rust) for the Windows port. It reuses
  `apps/linux/core` by path dependency (no crate move), so the Linux CI and release flow are
  untouched. Sub-project 1 delivers the bridge and extension; sub-project 2 the app (Slint at first, now gpui):
  - **apps/windows/app/** — `claude-dashboard`, the UI binary, drawn with **gpui** (pinned version) to look like the
    macOS app: macOS palette, radii, switches, segmented controls and sidebar in light and dark, with the
    caption buttons at the top right; Inter, JetBrains Mono and Lucide icons (`ui/assets/`) stand in for SF.
    `src/app.rs` holds the one state entity (`Dash`; change it with `with(cx, ..)`, never nested) and the
    actions; `src/ui/` holds the views (`theme`, `kit` controls, one file per pane, `flyout`, `shell` for the
    Win32 window work, `post` to reach the UI thread). It has the sidebar, Dashboard card grid, profile and
    per-account pages, a tray ring icon (the menu-bar row's 5h usage) with a flyout, a background
    refresh loop, a single-instance mutex, and the consumer of the `\\.\pipe\claude-dashboard`
    reload pipe. Closing the window hides it; the app lives in the tray. GUI rendering is
    verified by run-checks, not CI. Sub-project 3 adds the Add Account wizard (extension / scan /
    paste tabs; the extension tab lists every browser profile with its extension state and an
    Install button, `src/ext_install.rs`, see `contract/windows.md`, "Extension tab", and
    `extension/STORE.md` for the store submission) and the Settings Accounts (delete + mute, re-sync) and General (auto refresh,
    launch at startup) panes. Sub-project 4 adds charts: the per-account interactive usage chart
    (`src/ui/chart.rs`, `src/chart.rs`, pure helpers in `chart_model.rs`), shown in the History
    box on the account page (`src/history.rs`, with the Reset Cycles list), and the Overview multi-account chart opened from the sidebar "Overview" item. Sub-project 5 adds
    the green Claude Code badge (`core::claude_code`) and the Help pane. Ping, Auto Ping and
    the Ping Log match macOS (`core::ping`, `core::ping_log`, `app/src/ping.rs`; see
    `contract/windows.md`, "Ping"). The Claude Code account switch matches macOS too
    (`core::cc_switch`, `core::cc_oauth`, `app/src/cc_*.rs`; credentials file + DPAPI vault;
    see `contract/windows.md`, "Claude Code switch"). The Claude Desktop switch matches macOS too
    (`core::cd_switch`, `app/src/cd_*.rs`; see `contract/windows.md`, "Claude Desktop switch"). Auto Switch, the Switch Log, critical
    accounts and X match macOS as well (`core::auto_switch`, `core::auto_switch_log`,
    `core::critical`, `core::usage_ratio`, `core::auto_switch_controller`; `app/src/ratio.rs`,
    `switch_log_view.rs`; see `contract/windows.md`, "Auto Switch and Critical accounts"). Run Command and the
    Command Log were later removed, as on macOS; the app deletes their leftover files at launch
    (`app/src/migration.rs`; see `contract/windows.md`, "Launch cleanup"). Sub-project 6 adds
    release: a per-user MSI
    (`app/wix/main.wxs`, built by `scripts/build-msi.ps1`; relative-path host manifest, fixed
    UpgradeCode and component GUIDs, uninstall keeps user data), the extension zip
    (`scripts/pack-extension.ps1`), auto-update (`app/src/updater.rs` for guards, MSI download
    checks and the detached relauncher, over `core::update` and the `autoUpdate` /
    `lastAutoUpdateCheck` settings; installed copy only, `DISABLE_AUTOUPDATER=1` disables) and
    the `release-windows.yml` workflow. See `contract/windows.md`, "Installer", "Updates", "Release".
  - **macOS parity, part 1** — Run Command and the Command Log are removed (leftover files are deleted at
    launch, `app/src/migration.rs`); accounts carry a `core::account_kind::AccountKind` (scanned / extension /
    pasted key) that drives the Settings label and the expired-card hint; `settings.json` keys are
    `autoRefreshEnabled`, `autoRefreshMinutes`, `launchAtStartup`, `autoUpdate`, `lastAutoUpdateCheck`
    (+ `preferredScanBrowser`); the dev seed (`CLAUDE_DASHBOARD_FAKE_ROWS=1`) shows alice/bob/carol/dave/erin,
    covering every card state. Also `pin.rs` (one pinned account), `resync.rs` (per-kind re-sync and
    Re-sync All), `tips.rs` (Settings info tips), `help.rs` (Help topics). Dev runs open a pane with
    `CLAUDE_DASHBOARD_PANE` (e.g. `overview`, `speed`, `account:f2`, `profile:0`, `flyout`) and force a theme with
    `CLAUDE_DASHBOARD_THEME=dark|light`.
  - **Profiles** match macOS: `core::profiles` (store, vault, coordinator, warnings), `core::config_dir`,
    `core::login_expiry`; app side `profiles.rs`, `profile_actions.rs`, `ui/profile.rs`,
    `ui/profile_sheets.rs`. Rules: `contract/profiles.md` and `contract/windows.md`, "Profiles". Auto Refresh changes send
    `Nudge::Reschedule` (re-arm the timer, no fetch).
  - **apps/windows/bridge/** — `claude-dashboard-bridge.exe`, a native-messaging host for the
    browser extension. `handler.rs` runs the key intake over an injected `Environment` trait
    (so tests touch no network/store/pipe); `real_env.rs` is the production wiring; `framing.rs`
    speaks the Chrome native-messaging length-prefix framing; `sources.rs` owns
    `extension-sources.json` (install→account bindings and muted installs); `notify.rs` pokes
    the app's named pipe. See `contract/windows.md`.
  - **apps/windows/extension/** — an MV3 browser extension (ES modules) that reads the claude.ai
    `sessionKey` cookie via `chrome.cookies` and forwards it to the bridge. Logic lives in
    `lib/` and is tested with `node --test`; the extension id is fixed by the manifest `key`.
- **Windows-specific `core` modules:** `store.rs` resolves `%APPDATA%`/`%LOCALAPPDATA%` and seals
  session keys with DPAPI (`cfg(windows)`); `userprotect.rs` wraps `CryptProtectData`;
  `cookie/win.rs` decodes `v10` cookies and refuses `v20` app-bound ones; `browser.rs` gains
  `discover_windows_profiles_under`. The add/repair logic shared by the helper's `add-key` and
  the bridge lives in `core::key_intake`. The cross-process store lock is `store::lock_store`.
- **Presentation `core` modules** (ported from `apps/linux/lib/`, same values, tested): `colors`
  (usage color interpolation), `geometry` (ring-gauge geometry), `format` (percent/reset text),
  `rows` (`DisplayRow` view models and burn-rate ordering).
- **Setup & Settings `core` modules:** `settings.rs` (`settings.json`: auto refresh, preferred scan
  browser, launch at startup; non-critical, missing/corrupt -> defaults); `scan.rs` (scans Windows
  profiles and classifies each as `ScannedSession` / `AppBound` / `NoSession`); `startup.rs`
  (launch-at-startup via the HKCU `Run` key).
- **Chart `core` modules:** `chart` (chart math ported from `apps/linux/lib/chart.js`: scale, ticks,
  zoom, reset-split segments) and the `UsageLogStore::series`/`series_all` read of the usage log
  that feeds it. See `contract/usage-log.md`.

## Key Technical Details

- **LSUIElement: true** in Info.plist — app runs as menu bar only (no Dock icon)
- **App Sandbox disabled** — required for browser cookie DB access and Keychain reads (each browser's Safe Storage password)
- **Deployment target:** macOS 13.0, Swift 5.0
- **XcodeGen** manages the `.xcodeproj` from `project.yml` — edit `project.yml` for target/build setting changes, then run `xcodegen generate` from `apps/macos/`
- Tests use `MockURLProtocol` for network mocking and isolated `UserDefaults` suites
- **App code reads `AppDefaults.shared`, never `UserDefaults.standard`** — the
  `ClaudeDashboardTests` scheme is hosted by `ClaudeDashboard.app`, so every
  `xcodebuild test` launches the real app and runs its startup writes.
  `AppDefaults` diverts those to a suite of its own under XCTest (or to
  `CLAUDE_DASHBOARD_DEFAULTS_SUITE`, the variable the helper CLI reads). A new
  `UserDefaults.standard` in the app target escapes that guard silently
- **SQLite log stores resolve their directory through `LogStoreDirectory.current`** — under XCTest it is a
  per-process folder in `NSTemporaryDirectory()`, so a `DashboardViewModel` or store built without an injected
  path in a test never writes to the real `~/Library/Application Support/ClaudeDashboard/*.db`; never call
  `FileManager`'s application-support URL for a log path directly (`LogStoreDirectoryTests` guards it)
- **Screenshots without real addresses** — `DemoNames` (Debug builds only): launch with
  `open -n --env CLAUDE_DASHBOARD_DEMO_NAMES=1 build/DerivedData/Build/Products/Debug/ClaudeDashboard.app`
  (quit the installed app first) and every account name and email is drawn as a fake `@acme.dev` one,
  including addresses inside Switch Log text. Display only (views call `account.shownName` /
  `shownEmail` / `DemoNames.shown`): the store, logs and switching never see the fakes. A new view that
  draws an account name should use `shownName`. README images live in `docs/screenshot/`.
- **ISO8601 date parsing** — Custom decoder handles both with and without fractional seconds (`.SSS`); this is a known API inconsistency
- **`contract/` is the source of truth for cross-platform behaviour** — plan detection, the
  Fable window, burn-rate thresholds, the helper CLI surface, and the account schema. The
  Swift tests under `apps/macos/ClaudeDashboardTests/*ContractTests.swift` read
  `contract/cases/*.json` directly from the working tree; the Rust core (Windows and Linux) reads
  the same files. Change a rule there first, then both implementations (see "macOS and Windows must match").

## Releasing

When asked to create a release:

1. Determine the new semver (ask if unclear).
2. Commit any uncommitted changes first.
3. Generate release notes from the git log since the last tag:
   ```bash
   git log "v$(cat VERSION)..HEAD" --pretty=format:"%s" --no-merges | grep -v "chore: release"
   ```
   Write 2-5 plain-English bullet points from a user perspective (what users notice/benefit from). Use `-` bullets, no header.
4. Run the release, from any machine, with the **release** workflow
   (`.github/workflows/release.yml`): Actions > release > Run workflow, or
   ```bash
   gh workflow run release.yml --ref main -f version=<new-version> -f notes="- Fixed X\n- Added Y"
   ```
   It runs `scripts/release.sh` unchanged on a `macos-latest` runner, then starts
   `release-linux.yml` and `release-windows.yml` (a release made with `GITHUB_TOKEN` fires no
   `release: published` event). On a Mac you can still run the script yourself instead:
   ```bash
   ./scripts/release.sh <new-version> --notes "- Fixed X\n- Added Y"
   ```

The script handles everything else: version bump, sync, xcodegen, build (app + helper), tests, artifact creation, Homebrew sha256 update, commit, tag, push, and `gh release create`.

**Signing.** `release.sh` signs the app and helper with one self-signed certificate
("ClaudeDashboard Release Signing", SHA-1 pinned as `SIGNING_CERT_SHA1`) and checks the
designated requirement is `certificate leaf = H"..."`. macOS keys privacy grants (macOS 27's
Files & Folders switch for browser data) and Keychain "Always Allow" on that requirement; the
old ad-hoc signature made it a per-build cdhash, so every update lost them. The workflow imports
the `.p12` from the `MACOS_SIGNING_P12_BASE64` / `MACOS_SIGNING_P12_PASSWORD` secrets into a
throwaway keychain (trust is not needed). To release by hand, import the same `.p12` into your
login keychain first. Never replace the certificate casually: every user loses those grants once.
Debug builds stay ad-hoc (`project.yml`).

If no `--notes` flag is passed, the script falls back to GitHub's auto-generated notes.

**Manual steps (only if the script fails):**

1. Edit `VERSION` to the new semver, then run `./scripts/sync-version.sh`.
2. Build `ClaudeDashboard` and `ClaudeDashboardHelper` schemes (Release config).
3. Create artifacts — names matter:
   - `ClaudeDashboard.app.zip` (Cask URL expects this exact name)
   - `claude-dashboard-cli.tar.gz` (must contain both `claude-dashboard-cli` AND `claude-dashboard-helper`)
4. Update `sha256` in `Formula/claude-dashboard-cli.rb` and `Casks/claude-dashboard.rb`.
5. Commit, tag, push, `gh release create` with both artifacts.

After `release.sh` publishes, `.github/workflows/release-windows.yml` builds and attaches `ClaudeDashboard-x64.msi` and `claude-dashboard-extension.zip` (and `release-linux.yml` the Linux CLI tarballs); if one fails, re-run it by hand with `workflow_dispatch` and the tag. `scripts/test-release-workflow.sh` enforces their upload-only guardrails and the release workflow's own rules (dispatch only, main only, macOS runner, release logic only in `release.sh`, inputs through `env:`, both platform builds started).

Validate version sync at any time with `./scripts/test-sync-version.sh`.
