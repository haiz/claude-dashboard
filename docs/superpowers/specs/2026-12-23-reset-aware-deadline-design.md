# Reset-aware deadlines (macOS)

Date: 2026-12-23
Status: approved 2026-12-23, implemented on macOS, and on Windows since 2026-12-25
Builds on: `2026-10-13-auto-switch-design.md`, `2026-10-16-critical-accounts-design.md`,
`2026-11-12-limit-reset-badges-design.md`.

## Why

claude.ai hands out free Full resets that expire on a fixed date. Used well, one is worth up to a
whole extra week of quota for that account; unused, it is lost. Auto Switch and Critical only look at
the weekly reset, so they burn the wrong account first, and nothing tells the user when to press.

Example: account 1 is at 0%, its week resets Dec 26 07:00, no free reset. Account 2 is at 0%, its week
resets Dec 29 06:00, and its free reset expires Dec 25 12:00. Account 2 must be burnt first (its real
deadline is Dec 25), yet today's score picks account 1 (35 against 17).

## Facts (from `usage_logs.db`, 2026-12-23)

- A Full reset sets 5h and 7d to 0 and **keeps the weekly `resets_at`**. Seen on every mid-week drop
  to 0 checked. The new quota still dies at the old weekly reset.
- X is 15.4, so burning 100% of 7d takes `100 / X * 5` = about 32 usable hours.
- One point burnt on an account whose reset is still to be pressed is given back by the press. One
  point burnt on an account whose week is about to end was going to be lost anyway. They are worth the
  same, so the earlier deadline goes first. Holding a reset is not a priority by itself.

## Goals

- Auto Switch and Critical use the real deadline of the quota an account has now.
- The app says when to press the reset, and when to keep it.

## Non-goals and anti-goals

- **The app never performs a reset** and never calls the reset endpoint (standing decision).
- Fable resets, and planning several Full resets on one account at once: the earliest expiry is
  planned, the next one after a refresh.
- No new setting. No change to rule order, thresholds, lock, hold, home or exclusions.
- Windows and Linux: later, from the same contract cases.

## Approaches

1. **By hand, no code.** Gets most of the gain, but one forgotten press loses up to a week of quota.
2. **Feed a real deadline into the existing rules, plus a reminder (picked).** One pure function; the
   score and the critical formula stay as they are and only stop assuming "deadline = weekly reset".
   Cost: near an expiry more accounts turn critical, so Claude Code is on the home account less.
3. **A new rule "accounts holding a reset go first".** Rejected: wrong as soon as the holder is partly
   used. With account 2 above at 60%, account 1 must go first.
4. **A scheduler over all accounts.** Rejected: hard to explain and test, and the simulation below
   leaves it almost nothing to gain.

Simulation: 9 accounts, 5h caps, 7 days, 220 points of 7d a day (the busiest recent day), ignoring the
home and critical rules. Gain over never pressing; 100 = one account's weekly quota.

| Strategy | all 9 hold a reset | 6 of 9 hold one |
|---|---|---|
| Earliest weekly reset first, press at 100% | +280 | +114 |
| Today's order, press everything before the expiry | +412 | +315 |
| **This design** | **+453** | **+450** |
| Idealised plan | +459 | +459 |

At an average pace (137 a day) every strategy serves all demand; the gain is only spare quota.

## Rules (written to `contract/` first)

Inputs: `u` = 7d %, `D` = weekly reset (may be nil), `E` = earliest expiry of a live Full reset, X, quiet
hours, now. `hours(a, b)` = usable hours outside quiet hours (`CriticalPlanner.activeHours`).
`cap(a, b) = hours(a, b) / 5 * X`. `back(t, n)` = the latest time with `n` usable hours left before `t`.

1. **No plan** when there is no Full reset, or `E` is 7 days away or more (the existing `urgent` rule), or
   X is not positive: deadline = `D`, no advice. Everything behaves as today.
2. **Keep** when `D < E` and `min(100, cap(D, E)) >= max(0, cap(now, D) - (100 - u))`: waiting for the
   free weekly reset and pressing after it gains at least as much. Deadline = `D`.
3. Otherwise **burn first** (when `D < E` with no date shown: press at 100% only, since close to `D` rule 2
   turns it into keep). Deadline, never earlier than now:
   - `D < E`: `back(D, 100 / X * 5)`;
   - else the earlier of `back(E, 2)` and `back(D, 100 / X * 5)` (the second only when `D` is known), so
     the new quota can still be burnt before the week ends.
4. **Use now** replaces burn first when `u >= 99`, or when `now >= back(E, 2)` and `u > 0`. The two usable
   hours give the user time to press, and never fall in the quiet hours.

"Keep" is stable: its right-hand side never grows as time passes.

Checked on the example: account 1 scores 34.6 and account 2 scores 50.0, so 2 goes first; with account 2
at 60% it scores 19.4, so 1 goes first.

## Where it goes

- `Services/Critical/ResetPlanner.swift` (new, pure):
  `plan(_ usage:, params: CriticalParameters, now:) -> ResetPlan`, with
  `ResetPlan { deadline: Date?; advice: ResetAdvice? }` and
  `ResetAdvice { keep(until:), burnFirst(by:), useNow(before:) }`.
- `CriticalPlanner.assess` and `AutoSwitchPlanner.score` take `deadline: Date?` in place of reading
  `sevenDay.resetsAt`. `AutoSwitchAccount` gains `resetPlan` (deadline and advice; the Switch Log needs to
  know where the deadline comes from). None has a default value: forgetting it would silently bring the
  old behaviour back.
- `DashboardViewModel+Critical.swift` builds the plan once per account. A stale or inactive account gets
  its weekly reset and no advice.
- `contract/cases/reset-plan.json` and a "Reset plan" section in `contract/README.md`.

## What the user sees

```
Card and popover    7d ↻1      as today; the tooltip adds the advice
                    7d ↻ now   red, when it is time to press

Account page        Full reset · 1 — Expires Dec 25, 14:59 (in 2 days)
  keep              Keep it for now: the week resets by itself on Dec 24, 07:00.
  burn first        Burn 7d first. Use it at 100%, or by Dec 25, 12:59.
  use now           Use it now, before Dec 25, 14:59.        [Open Usage Page]
```

- **macOS notification** when an account turns "use now": "Use the free reset on {name}", with the expiry.
  Once while it stays due, also checked with no refresh (the last call comes with time alone), and taken
  back when it is no longer due (pressed, or better kept). Clicking it opens that account's usage page. Permission is
  asked the first time one is needed, never at launch. If denied, the badge and page still show it.
- Flame tooltip and Switch Log say "before its free reset should be used" instead of "by its reset" when
  the deadline comes from a reset.
- Help: Limit Resets, Critical Accounts and Auto Switch topics follow.

## Testing

- Contract cases: every rule and boundary (`D` nil, `D == E`, `E` exactly 7 days away, `u` 0 / 98.9 / 99,
  exactly `back(E, 2)`, an expiry just after quiet hours, a deadline already past) and the examples above.
- Planner: account 2 before account 1, reversed at 60%; no Full reset gives the same decisions as today.
- Notification: sent once, not repeated on refresh, never for a stale account (injected sender; none is
  sent under XCTest).
- By hand: the three page texts and the "now" badge with seeded grants, and one real notification from
  the self-signed build. Notifications are new to this app, so this is checked first.

## Calls made by the designer

1. macOS first; Windows followed on 2026-12-25 (`contract/windows.md`, "Reset plan").
2. A system notification, since a forgotten press is the biggest loss. Easy to drop.
3. Two usable hours of lead time, fixed.
4. `100 / X * 5` assumes every 5h window is filled: the latest start that still works.
