# Excluded Marker on Dashboard and Popover Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Show a read-only `nosign` marker on general Dashboard and popover cards whose account is excluded from Auto Switch.

**Architecture:** One view-model query lists the member profiles that exclude an account; `AccountCard` gains an optional read-only tooltip note; the Dashboard grid and the popover feed it.

**Tech Stack:** Swift, SwiftUI, XCTest (macOS app, `apps/macos`).

**Spec:** `docs/superpowers/specs/2026-12-18-excluded-marker-general-dashboard-design.md`

## Global Constraints

- Symbol `nosign`, `.font(.callout)`, `.foregroundStyle(.secondary)`, `.padding(.horizontal, 3)` (as the flame).
- Read-only on the general Dashboard and the popover; the profile page's clickable icon is unchanged.
- Tooltips, exact: `Excluded from Auto Switch in: <names joined by ", ">` (Dashboard), `Excluded from Auto Switch in this profile` (popover). Accessibility label `Excluded from Auto Switch`.
- No new symbol (no minus).

## Review Focus

- Account excluded in a profile it no longer belongs to (stale id): no marker. Pinned by `testExcludedProfilesIgnoresNonMember` (Task 1).
- Account in no profile: no marker. Pinned by `testExcludedProfilesEmptyWhenNotExcluded` (Task 1, account excluded nowhere) and by the non-member rule.
- Profile page card must not show two icons (clickable + read-only): grid passes the note only when `profileId == nil`; checked in Task 2 Step 4.
- Popover tab of another profile: the marker follows the viewed tab, not the selected profile; checked in Task 2 Step 4.
- Excluded popover card hides the login warning (spec-accepted, as the profile page).

---

### Task 1: View model query

**Files:**
- Modify: `apps/macos/ClaudeDashboard/ViewModels/DashboardViewModel+Profiles.swift` (next to `isExcludedFromAutoSwitch(_:in:)`, ~line 218)
- Test: `apps/macos/ClaudeDashboardTests/Profiles/ProfilePaneModelTests.swift`

**Interfaces:**
- Produces: `func autoSwitchExcludedProfiles(of accountId: UUID) -> [Profile]` on `DashboardViewModel`: `profileStore.profiles(containing:)` filtered by `isExcludedFromAutoSwitch(accountId, in: $0.id)`, profile order.

Fixture already there: Default holds a, b, c; profile P holds c, b.

- [ ] **Step 1: Write the failing tests** (in a new `// MARK: Excluded marker` section)

```swift
func testExcludedProfilesEmptyWhenNotExcluded() {
    XCTAssertEqual(vm.autoSwitchExcludedProfiles(of: b.id).map(\.id), [])
}
func testExcludedProfilesDefaultOnly() {
    vm.setExcludedFromAutoSwitch(b.id, true, in: Profile.defaultId)
    XCTAssertEqual(vm.autoSwitchExcludedProfiles(of: b.id).map(\.id), [Profile.defaultId])
}
func testExcludedProfilesOtherProfileOnly() {
    vm.setExcludedFromAutoSwitch(b.id, true, in: p.id)
    XCTAssertEqual(vm.autoSwitchExcludedProfiles(of: b.id).map(\.id), [p.id])
}
func testExcludedProfilesBothInProfileOrder() {
    vm.setExcludedFromAutoSwitch(b.id, true, in: p.id)
    vm.setExcludedFromAutoSwitch(b.id, true, in: Profile.defaultId)
    XCTAssertEqual(vm.autoSwitchExcludedProfiles(of: b.id).map(\.id), [Profile.defaultId, p.id])
}
func testExcludedProfilesIgnoresNonMember() {
    vm.setExcludedFromAutoSwitch(a.id, true, in: p.id)   // a is not in P
    XCTAssertEqual(vm.autoSwitchExcludedProfiles(of: a.id).map(\.id), [])
}
```

If `setExcludedFromAutoSwitch` refuses a non-member, write the stale id straight into P's `AutoSwitchSettings.excluded` (via `vm.autoSwitchSettings(for: p.id)`) instead.

- [ ] **Step 2: Run, expect FAIL** (compile error: no member `autoSwitchExcludedProfiles`)

Run: `xcodebuild test -project apps/macos/ClaudeDashboard.xcodeproj -scheme ClaudeDashboardTests -only-testing:ClaudeDashboardTests/ProfilePaneModelTests`

- [ ] **Step 3: Implement `autoSwitchExcludedProfiles(of:)`** with a doc comment (usage + example).

- [ ] **Step 4: Run the same command, expect all ProfilePaneModelTests PASS.**

- [ ] **Step 5: Commit** `feat(macos): list the profiles that exclude an account from Auto Switch`

### Task 2: Card marker, Dashboard grid, popover, Help

**Files:**
- Modify: `apps/macos/ClaudeDashboard/Views/AccountCard.swift` (params ~line 29-33; icon block ~line 126-137)
- Modify: `apps/macos/ClaudeDashboard/Views/DashboardPane.swift` (`AccountCardGrid.card`, ~line 139)
- Modify: `apps/macos/ClaudeDashboard/Views/MenuBarPopover.swift` (`AccountCard(...)`, ~line 122-145)
- Modify: `apps/macos/ClaudeDashboard/Views/HelpContent.swift` ("Excluded accounts" row, ~line 358)

**Interfaces:**
- Consumes: `autoSwitchExcludedProfiles(of:)` (Task 1), `isExcludedFromAutoSwitch(_:in:)`.
- Produces: `AccountCard.excludedNote: String? = nil`, placed right after `onToggleExcluded`.

- [ ] **Step 1: AccountCard.** Add `excludedNote` (doc: read-only marker's tooltip; ignored when `onToggleExcluded` is set). Turn the existing `if isExcluded, let onToggleExcluded` into `if/else if`: the clickable button stays; `else if onToggleExcluded == nil, let excludedNote` draws the read-only `Image(systemName: "nosign")` per Global Constraints with `.help(excludedNote)`.

- [ ] **Step 2: Wire callers.**
  - `AccountCardGrid.card`: `excludedNote: isGeneral ? note(viewModel.autoSwitchExcludedProfiles(of: state.id)) : nil`, where an empty list gives nil, else `"Excluded from Auto Switch in: " + names.joined(separator: ", ")`.
  - `MenuBarPopover`: compute `let excluded = viewModel.isExcludedFromAutoSwitch(state.id, in: viewedId)`; pass `isExcluded: excluded`, `excludedNote: excluded ? "Excluded from Auto Switch in this profile" : nil`.
  - Help row: append " The card shows {sym:nosign} on the Dashboard and in the menu bar popover; on the Dashboard its tooltip names the profiles." (check how existing rows write inline symbols and match it).

- [ ] **Step 3: Build and run the full suite.**

Run: `xcodebuild -project apps/macos/ClaudeDashboard.xcodeproj -scheme ClaudeDashboardTests test`
Expected: `** TEST SUCCEEDED **` (HelpSearch / Help tests included).

- [ ] **Step 4: Visual check** in a Debug build in `build/DerivedData`: exclude an account in one profile; confirm (a) Dashboard card shows one `nosign`, tooltip names that profile; (b) profile page card shows only the clickable one; (c) popover shows it on that profile's tab, not on another profile's tab where the account is included. Screenshot window only.

- [ ] **Step 5: Commit** `feat(macos): mark excluded accounts on the Dashboard and in the popover`
