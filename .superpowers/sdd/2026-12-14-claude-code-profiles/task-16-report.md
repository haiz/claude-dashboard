# Task 16 report: profile chips, Switch menu, menu bar and popover

## Implemented
- `menuBarState` (DashboardViewModel.swift) works over the SELECTED profile's members: pinned member with usage, else the profile's active account with usage, else its first by burn rate with usage; with no usage anywhere the same order without the condition. Pinned non-members are ignored; an empty profile has no account. `menuBarSyncFailing` follows it.
- DashboardViewModel forwards `profileStore.objectWillChange`, so selecting a profile refreshes the menu bar label and popover.
- `DashboardViewModel+Profiles.swift`: `activeProfiles(of:)` (chips), `switchTargets(for:)` over the pure `ProfileSwitchTarget.targets(in:availability:)`, `showsAutoSwitchToggle(in:)`, `isAutoSwitchNearLimit(in:)`. The old Default-only `showsAutoSwitchToggle` / `isAutoSwitchNearLimit` delegate to them.
- `AccountCardGrid.profileId` is now `UUID?` (nil = general dashboard, passed by DashboardPane). General dashboard: chips (one per active profile) replace the green dot; Switch is a plain button for one target, a `Menu` of "Switch <profile> to this account" for two or more. Targets are the containing profiles where a Switch is offered (`.active` offers none), so an account active in one of two profiles gets the plain button for the other. Home tick stays Default's there. Profile pages unchanged.
- `AccountCard`: `activeProfileNames`, `switchMenu` (+ `SwitchMenuItem`).
- Popover: lists the selected profile's members (profile-scoped active dot, Switch, home tick), a profile picker row shown when there is more than one profile, "No accounts in this profile" text for an empty selection. Footer toggle reads/writes the selected profile's settings.
- AccountPane: "Profiles: Default, Pipeline" line.
- `contract/profiles.md`: new "Dashboard, menu bar and popover" section.

## Tests
- New `ClaudeDashboardTests/Profiles/MenuBarProfileTests.swift` (11 tests).
- RED 1 (compile): `xcodebuild ... -only-testing:ClaudeDashboardTests/MenuBarProfileTests` failed with "no member 'activeProfiles'", "cannot find 'ProfileSwitchTarget'".
- RED 2 (behavior, after adding the VM API but before changing `menuBarState`): "Executed 11 tests, with 7 failures", e.g. selected profile's active account, top-member fallback, pinned non-member, selection change, empty profile.
- GREEN: same command after the change: "Executed 11 tests, with 0 failures".
- Full: `xcodebuild -project apps/macos/ClaudeDashboard.xcodeproj -scheme ClaudeDashboardTests test` -> "Executed 809 tests, with 2 tests skipped and 0 failures", TEST SUCCEEDED. `-scheme ClaudeDashboard build` succeeds. Helper tests not run (no Shared/Helper change).
- Existing fixtures changed: 5 menu bar tests in DashboardViewModelTests assigned `accountStates` directly; they now register the accounts as Default members (own isolated ProfileStore) via a `setStates` helper, because the menu bar now reads membership.
- Race fix: `accountStore.$accounts` emits on the next main-queue turn and `syncStates` re-sorts `accountStates`. In full runs it landed after the test fixtures (ProfilePaneModelTests failed in 2 full runs, pass alone). Added `try await Task.sleep(50ms)` in setUp of ProfilePaneModelTests and MenuBarProfileTests.
- UI (chips, Menu, picker) is not run-checked: the app was not launched, per instructions.

## Files changed
ViewModels/DashboardViewModel.swift, DashboardViewModel+Profiles.swift, DashboardViewModel+AutoSwitch.swift; Views/AccountCard.swift, DashboardPane.swift, MenuBarPopover.swift, PopoverFooter.swift, AccountPane.swift; tests (MenuBarProfileTests new, DashboardViewModelTests, ProfilePaneModelTests); contract/profiles.md; project.pbxproj (xcodegen).

## Self-review / concerns
- Precedence is pinned member > active > top, keeping today's "pinned wins" behavior; the spec's "pinned overrides only if it belongs to the selected profile" supports it.
- The account page's own Switch button (header) still acts on Default only; the brief did not ask for a menu there.
- Menu bar active/top uses "with usage" preference like the old code, so an active account without usage yet yields to a loaded member.

## Fix: deterministic wait instead of Task.sleep (review finding, Important)

**Cause verified in code:** `DashboardViewModel.init` subscribes `accountStore.$accounts.receive(on: DispatchQueue.main)` (DashboardViewModel.swift ~299), so the first `syncStates` re-sorts `accountStates` one main-queue hop after init. That is the only hop; the profile store publisher is not involved.

**Change:** new `ClaudeDashboardTests/Profiles/MainQueueDrain.swift` with `drainMainQueue()` (`withCheckedContinuation` resumed from `DispatchQueue.main.async`; the serial queue is FIFO, so it returns after the queued hop has run). Both `MenuBarProfileTests.setUp` and `ProfilePaneModelTests.setUp` now `await drainMainQueue()` in place of `Task.sleep(50ms)`. The helper lives in the test bundle only (not TestSupport/). `xcodegen generate` re-run for the new file. The line-96 polling loop in ProfilePaneModelTests (selection wait) is unrelated and untouched.

**Commands and results** (log: each run via `xcodebuild test -project apps/macos/ClaudeDashboard.xcodeproj -scheme ClaudeDashboardTests -only-testing:ClaudeDashboardTests/<Class>`):
- MenuBarProfileTests x5: each "Executed 11 tests, with 0 failures", TEST SUCCEEDED (5/5).
- ProfilePaneModelTests x5: each "Executed 18 tests, with 0 failures", TEST SUCCEEDED (5/5).
- Full `-scheme ClaudeDashboardTests test` x1: "Executed 809 tests, with 2 tests skipped and 0 failures", TEST SUCCEEDED.
