# Reset-aware deadlines Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: superpowers:executing-plans (native, chosen by the user's
> "plan, then code right away"). Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Auto Switch and Critical use the real deadline of an account's 7d quota when it holds a free Full
reset, and the app says when to press that reset.

**Architecture:** One pure function, `ResetPlanner.plan`, turns usage + X + quiet hours into a deadline and an
advice. `CriticalPlanner.assess` and `AutoSwitchPlanner.score` take that deadline instead of reading the weekly
reset. Views and a small notifier read the advice.

**Tech Stack:** Swift 5, SwiftUI, UserNotifications, XCTest.

**Spec:** `docs/superpowers/specs/2026-12-23-reset-aware-deadline-design.md`

## Global Constraints

- macOS 13.0, Swift 5.0, no dependencies; `xcodegen generate` after adding files.
- The app never performs a reset and never calls the reset endpoint.
- The limit-resets field name never appears in plain text (`bash scripts/test-no-codename.sh`).
- No new setting. Rule order, thresholds, lock, hold, home and exclusions are unchanged.
- No default value for the new planner inputs.
- Branch `feat/reset-aware-deadline`. **No commit until the user asks.**

## Review Focus

1. Weekly `resets_at` drifts by a second between fetches: the notification must not repeat.
2. Auto Refresh off: the badge must still turn to "now" by itself.
3. An expiry inside or just after quiet hours: the last call must land before the user sleeps.
4. The last call passes with 7d at 0%: no "use it by <a time already past>".
5. Several accounts turn "use now" in one refresh: each gets its own notification.

---

### Task 1: The rule (`ResetPlanner`) and its contract

**Files:** create `contract/cases/reset-plan.json`, `Services/Critical/ResetPlanner.swift`,
`ClaudeDashboardTests/Critical/ResetPlanContractTests.swift`; modify `contract/README.md`,
`Services/Critical/CriticalPlanner.swift`, `CriticalPlannerTests.swift`.

**Produces:**
- `CriticalPlanner.latestStart(before: Date, activeHours: Double, quiet: QuietHours?) -> Date`
- `enum ResetAdvice { keep(until: Date), burnFirst(by: Date), useNow(before: Date) }`
- `struct ResetPlan { deadline: Date?; advice: ResetAdvice? }`, `ResetPlan.week(_: Date?)`, `isDueByReset: Bool`
- `ResetPlanner.plan(_: UsageData?, params: CriticalParameters, now: Date) -> ResetPlan`

- [ ] Contract cases with hand-computed values (X 16, so 31.25 usable hours for a full week), one per rule and
  boundary in the spec's Testing section. A deadline already past becomes now + 60 s.
- [ ] `latestStart` tests: no quiet hours; across one quiet block; end inside a quiet block; round trip with
  `activeHours`.
- [ ] Run, see them fail; implement; run, see them pass.

### Task 2: Feed the deadline to Critical and Auto Switch

**Files:** modify `CriticalPlanner.swift`, `AutoSwitchPlanner.swift`, `AutoSwitchController.swift`,
`DashboardViewModel+Critical.swift`, `DashboardViewModel+AutoSwitch.swift` and the tests building
`AutoSwitchAccount`.

**Produces:** `assess(_:deadline:params:now:)`, `badge(for:params:plan:)`, `score(_:deadline:now:)`,
`AutoSwitchAccount.resetPlan: ResetPlan` (no default), `DashboardViewModel.resetPlan(for:now:)`.

- [ ] Planner tests: account 2 (0%, week Dec 29 06:00, reset until Dec 25 12:00) is picked before account 1
  (0%, week Dec 26 07:00); with account 2 at 60% account 1 is picked.
- [ ] Wiring tests: a state with a grant gets the earlier deadline; a stale one gets its weekly reset, no advice.
- [ ] Copy tests: flame and Switch Log say "before its free reset should be used" when `isDueByReset`.
- [ ] Every other existing test passes with its expected values unchanged.

### Task 3: Badge, tooltip and account page

**Files:** create `Services/Critical/ResetAdviceText.swift` and its test; modify `LimitResetsText.swift`
(`expiryDate` internal), `LimitResetBadge`, `UsageBar`, `UsageGaugeRow`, `AccountCard`, `LimitResetsSection`,
`AccountPane`, `DashboardPane`, `MenuBarPopover`, `HelpView`.

**Produces:** `ResetAdviceText.text(_:now:calendar:locale:) -> String`; views take
`resetAdvice: (Date) -> ResetAdvice?`, evaluated inside their existing one-minute `TimelineView`.

- [ ] Text tests with the spec's exact copy; the layout test also covers the "now" badge.
- [ ] Render card, popover card and page box to PNG and look at them.

### Task 4: Notification

**Files:** create `Services/ResetReminder/ResetReminder.swift` (when), `ResetNotificationCenter.swift` (how) and
`ResetReminderTests.swift`; modify `DashboardViewModel.swift` (init, end of `refreshAll`).

**Produces:** `ResetReminder(send: (ResetReminder.Item) -> Void)`, `update(_: [Item])`,
`Item { accountId; name; before }`.

- [ ] Tests: sent once; not again on refresh or 1 s drift; two accounts give two; a stale account gives none.
- [ ] Nothing is sent under XCTest.

### Task 5: Docs and verification

- [ ] Help topics (Limit Resets, Critical Accounts, Auto Switch), `CLAUDE.md`.
- [ ] Full app tests, helper tests, `scripts/test-no-codename.sh`; Debug build into `build/DerivedData`.
- [ ] Dry run of the real planner on today's numbers against the simulation.
