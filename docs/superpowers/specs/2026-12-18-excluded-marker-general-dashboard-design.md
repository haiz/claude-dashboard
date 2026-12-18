# Excluded marker on the general dashboard and the popover

Date: 2026-12-18. Size: small change.

## Intent
On the general Dashboard, a card gives no sign that its account is excluded from Auto Switch, so
the user cannot tell why Auto Switch never moves there. The profile page already shows a `nosign`
icon (click to include again); the general Dashboard and the popover show nothing. In the popover
this misleads most: the user sees a profile's accounts with room left, expects Auto Switch to move
there, and Claude Code stops at the limit instead.

## Goals / non-goals
- Goal: the popover card shows the `nosign` icon when the account is excluded in the viewed
  profile (the popover tab), tooltip "Excluded from Auto Switch in this profile".
- Goal: the general Dashboard card shows the same `nosign` icon when the account is excluded in
  at least one profile that contains it; its tooltip names those profiles.
- Non-goal: toggling from the general Dashboard (no single profile to act on) or the popover
  (compact, easy to misclick). The icon is read-only in both; the profile page keeps its clickable icon unchanged.
- Anti-goal: a second icon or symbol (a minus) for the same state.

## Approaches
1. **Chosen:** read-only `nosign` on the general Dashboard, tooltip
   "Excluded from Auto Switch in: Default, Work". Same symbol and place as the profile page.
2. Mark each profile chip. Rejected: chips only show profiles where the account is active, so
   most exclusions would have no chip to mark.
3. Move the icon beside the name and dim the name. Rejected: dimming already means "In no profile".

## Design
- `DashboardViewModel.autoSwitchExcludedProfiles(of accountId:) -> [Profile]`: the profiles
  containing the account (`profileStore.profiles(containing:)`) where
  `isExcludedFromAutoSwitch(_:in:)` is true, in profile order. A stale id in a non-member
  profile's excluded set is ignored.
- `AccountCard` gets `excludedNote: String? = nil` (the read-only marker's tooltip). When
  `onToggleExcluded` is nil and the note is non-nil, it draws `nosign` (callout, secondary, horizontal padding 3, as the
  flame) in the same slot, with the note as help and accessibility label "Excluded from Auto Switch".
- `AccountCardGrid` passes the note only on the general Dashboard (`profileId == nil`):
  "Excluded from Auto Switch in: Default, Work", nil when the list is empty.
- `MenuBarPopover` passes `isExcluded: isExcludedFromAutoSwitch(id, in: viewedId)` and, when true,
  the note "Excluded from Auto Switch in this profile". Passing `isExcluded` also hides the login
  warning on that card, as the profile page already does (an excluded account is never a target).
- Help (`HelpContent.swift`, "Excluded accounts" row): add that the Dashboard card and the
  popover show the icon, with the profiles in its tooltip.

## Left unchanged
- The general Dashboard still computes `isExcluded` against Default (it hides the login warning
  there). Separate behaviour, out of scope.

## Tests
- View model: account excluded in Default only, in another profile only, in both, in none, and an
  excluded id in a profile that does not contain the account -> expected profile lists.
