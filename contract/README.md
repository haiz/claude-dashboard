# contract/

This directory is the source of truth for behaviour that must be identical
between the macOS (Swift) app and the Rust implementation (the Windows app and the
Linux helper, over `apps/linux/core`). If a rule lives here, every implementation
must satisfy it. If a rule is *not* here, Linux is free to do it its own way, but the
Windows app still does what the macOS app does, except for the differences `windows.md`
and `profiles.md` name.

To change a rule: change it here first, with its case file, then change macOS and
Windows in the same change.

The executable form of this contract is the JSON case files under
`contract/cases/`. Every case is self-contained — its input is inline in
the case object (`input`, `org`, `projected_seconds`, depending on the
file), so there is **no `contract/fixtures/` directory and none is
coming**. A real captured usage payload was used while writing these
documents and was deliberately withheld from the repository: it carries the
account's real `spend` figure and roughly eight top-level keys that are
unreleased internal codenames, and this repository is public. Nothing in
this contract depends on that payload; if you want a live response beyond
what the cases carry, capture your own. This README, and the sibling `.md`
files in this directory, are the prose that explains *why* those cases say
what they say — every claim below is checked against the current Swift
source, with a citation, so the Rust implementation is built against what
the code actually does rather than against a plausible-sounding description
of it.

## Scope

**Shared (must match):**
- Plan-tier detection logic (`account-schema.md`, this file's "Plan tier"
  section).
- The `UsageData` decode shape, including how the Fable window is derived
  (this file's "The Fable window" section).
- Burn-rate levels and thresholds, **and the stateful history rules that
  produce the projected time those thresholds are applied to**, and the
  resulting sort order (this file's "Burn-rate levels", "Burn-rate
  projection", and "Sort order" sections). The thresholds alone are not
  enough: two implementations fed the same poll history but projecting
  differently will display different animals.
- **Session-key refresh, and the mapping of HTTP 401/403 to the `expired`
  account status** (this file's "Session-key refresh and auth expiry"
  section). This is shared because the resulting account status is
  user-visible, not because the transport is; *how* the HTTP request is
  issued remains platform detail.
- The helper CLI's four subcommands — `decrypt`, `usage`, `sync`, `add-key` —
  as externally observable behaviour (input/output shape, exit codes, stderr
  text): `helper-cli.md`.
- The `Account` JSON schema and its three backward-compatibility defaults:
  `account-schema.md`.
- The `usage_logs` SQLite schema and its compression semantics:
  `usage-log.md`.
- **Account identity and org selection** — which account a session belongs to,
  and which org its usage is polled from (this file's "Account identity" and
  "Org selection" sections, `cases/dedupe.json`, `cases/org-selection.json`,
  `cases/manual-key.json`).
- **Which cookie rows count as a session** — this file's "Expired cookie
  rows" section. *How* the rows are decrypted stays platform detail; which
  of them may become an account does not.
- **5-hour animated animal display behavior** — the animation cycle, frame
  selection, stable emoji-to-asset identifiers, eligibility, and the
  account-scoped ten-minute activity window described in
  `cases/animal-display.json`. The visual assets and rendering remain platform
  detail. The `showBurnAnimals` setting defaults to off; when enabled, only
  active 5-hour rows with a recognized burn-rate animal (the cheetah's faster
  neighbour, the rocket, included) may animate (10 s shared phase, 600 s
  activity window). A 5-hour row whose utilization is 100 or more shows its
  percentage only: a full window has nothing left to burn. Seven-day and
  Fable rows show their percentage only, and a missing or unreadable asset
  falls back to the percentage.

**Platform detail (deliberately free to differ):**
- **Cookie decryption.** How a session key is extracted from the browser's
  cookie store is macOS/Chromium-specific (`apps/macos/Shared/BrowserCookieService.swift`
  uses PBKDF2-SHA1 + AES-128-CBC keyed off a Safe Storage password read
  from the Keychain **per browser**, under that browser's own service name —
  `"Chrome Safe Storage"` (shared by Chrome Dev), `"Arc Safe Storage"`, `"Brave Safe Storage"`,
  `"Microsoft Edge Safe Storage"` (`apps/macos/Shared/Browser.swift:38-46`,
  read at `BrowserCookieService.swift:255` / `:261`). A Linux implementation
  reading a different browser's cookie store needs none of this.
- **At-rest session-key encryption.** `apps/macos/Shared/CryptoService.swift`
  derives an AES-GCM key via HKDF-SHA256 seeded from the machine's
  `IOPlatformUUID` (read in `hardwareUUID()`, lines 39–53). This ties
  ciphertext to one specific Mac; a Linux port must pick its own at-rest
  scheme, and the two are not expected to interoperate (see
  `account-schema.md`'s note on `sessionKey`).
- **Storage backend.** The macOS app persists accounts as a JSON blob in
  `UserDefaults` (`apps/macos/ClaudeDashboard/Services/AccountStore.swift:44-55`,
  `apps/macos/Helper/HelperAccountStore.swift:8-23`). The *shape* of that
  JSON is contract (`account-schema.md`); where and how it is stored is
  not.
- **UI.** Menu bar layout, window chrome, colors, charts, and the animal image
  assets/rendering — all platform detail. The optional 5-hour animation's
  timing, eligibility, and activity semantics are shared contract behavior.

## The case-file convention

Each file under `contract/cases/` is a JSON array of
objects. Every object has a `name` field identifying the case; every other
field is specific to that case file and is documented in the matching
section below (or in the `.md` file for that surface). Both test suites —
the Swift `XCTest` suite and the Rust test suite — iterate the array
in order and report the failing case's `name` on failure, so a case name
should be descriptive enough to locate the assertion it's checking without
opening the JSON.

## Timestamps

Every expected instant in a `contract/cases/*.json` file is an **integer
Unix second, truncated toward zero** — not rounded, not fractional.

Rationale: `UsageData.decode(from:)` (`apps/macos/Shared/UsageData.swift:30-54`)
tries `ISO8601DateFormatter` with `.withFractionalSeconds` first (lines
36-40), falling back to a formatter without fractional seconds only if that
fails (lines 42-46). Real API responses do carry fractional seconds — a
decode test's fixture has `"resets_at": "2026-07-03T17:00:00.283013+00:00"`
(`apps/macos/ClaudeDashboardTests/UsageDataTests.swift:84`) — so on the
Swift side the decoded `Date` genuinely carries sub-second precision. A
Rust `i64` epoch field cannot represent that fraction. Truncating to whole
seconds is the one representation both an `NSDate`/`Date` value and an `i64`
can produce identically, so every expected timestamp in a case file must be
computed by truncating (not rounding) to the second.

**This rule governs expected values inside `contract/cases/*.json` and
nothing else.** In particular it is *not* the account store's wire format:
`Account.lastSynced` is serialised by a bare `JSONEncoder()` as a
*fractional Double on the 2001-01-01 epoch*, not an integer Unix second.
See `account-schema.md`'s "Wire encoding of the non-string scalars" before
modelling that field.

## Plan tier

Plan tier is derived **only** from `GET /api/organizations` (specifically
`UsageAPIService.fetchOrganizations`, `apps/macos/Shared/UsageAPIService.swift:49-73`)
— **never** from the usage endpoint. The top-level `CLAUDE.md` *previously*
said plan tier was detected "from `extra_usage` response field". That claim
was false and **has since been corrected on this same branch**: the
`UsageAPIService` entry under `CLAUDE.md`'s "Services Layer" now states that
plan tier comes from the organizations endpoint's `capabilities` and never
from the usage response. This section is where the reasoning behind that
correction lives — and it remains the authoritative record for anyone
reading a fork or an older checkout that still carries the `extra_usage`
wording.

The code's own comment states why (`apps/macos/Shared/UsageAPIService.swift:77-80`):

> The usage endpoint carries no reliable plan-tier signal — `extra_usage` is
> a pay-as-you-go overage toggle (it flips to is_enabled=false when out of
> credits) and has no tier/multiplier field. Plan tier comes solely from the
> organizations endpoint's capabilities (see `detectPlanTier`).

A real `extra_usage` payload, from a test fixture
(`apps/macos/ClaudeDashboardTests/UsageAPIServiceTests.swift:104`):
`{ "is_enabled": false, "disabled_reason": "out_of_credits" }` — confirming
it is a credit toggle, not a plan marker.

The actual derivation, `detectPlanTier` (`apps/macos/Shared/UsageAPIService.swift`,
mirrored by Rust `plan::detect_plan_tier`), checked in this order against one
organization's dict + `capabilities` array (capability matching is
case-insensitive; `contract/cases/plan-detection.json` is the rule):

1. `capabilities` contains `"claude_pro"` → `.pro` ("Pro").
2. Else contains `"claude_max"` → `.max200` (wire value `"Max"`, see the
   naming trap in `account-schema.md`). The API exposes no 5x/20x signal.
3. Else contains `"raven"` (a Team or Enterprise org): the org's `raven_type`
   `"team"` → `.team` ("Team"), `"enterprise"` → `.enterprise`
   ("Enterprise"), anything else or missing → `nil`.
4. Else contains `"chat"`: the org's `analytics_subscription_plan`
   `"claude_free"` → `.free` ("Free"), anything else → `nil`.
5. Else → `nil` (not a plan the dashboard displays, e.g. an API-only org).

`nil` never means a plan: it leaves a stored plan alone (next section).

Evidence, from live responses on 2026-11-13 (five accounts, trimmed copies in
the case file):

- A Team org: `capabilities: ["chat", "raven", "customer_terms:standard",
  "claude_science_no_training"]`, `raven_type: "team"`,
  `analytics_subscription_plan: "claude_team"`, `rate_limit_tier:
  "default_raven"`. Each member's `GET /api/account` membership carries
  `seat_tier: "team_tier_1"`, which is not read (its Standard/Premium meaning
  is unverified).
- A Free org: `capabilities: ["chat"]`, `analytics_subscription_plan:
  "claude_free"`, `rate_limit_tier: "default_claude_ai"`. Its
  `/organizations/{id}/usage` has `five_hour`, `seven_day`, `extra_usage`
  all `null` and `limits: []` (that org had never been used; the usage
  shape is evidence, not a rule).
- API orgs: `capabilities: ["api", ...]`, `analytics_subscription_plan`
  `"api_individual"` / `"api_team"` → `nil`.

Before 2026-11-13 a chat-only org (and so every Team org) resolved to
`"Max"`, and a `max_5x` / `max_20x` substring anywhere in the org JSON
(even its name) won over every capability. Neither marker was ever seen in a
live response; the scan is gone. `"Max 5x"` and `"Max 20x"` stay valid stored
values.

### Refreshing a stored plan

The tier above is derived only when something writes it. Two things make a
*stored* tier wrong: `GET /api/organizations` failing at the moment the
account was added (`helper-cli.md`'s "sync" section defaults that case to
`.pro`), and a real plan change on the account afterwards. One rule corrects
both — `refreshedPlan` (`apps/macos/Shared/UsageAPIService.swift`, mirrored by
`plan::refreshed_plan` in `apps/linux/core/src/plan.rs`) — evaluated against
the stored plan and a freshly fetched hint:

1. The hint is `nil` — the fetch failed, the response has no org matching the
   account's `orgId`, or `detectPlanTier` returned `nil` → **no write**. A
   network blip must never overwrite a known-good tier, and the add-time
   `.pro` default is never re-fabricated on a refresh.
2. The hint equals the stored plan → **no write**.
3. Otherwise → **write the hint**. An upgrade and a downgrade are the same
   case: the freshly fetched org is authoritative.

`contract/cases/plan-refresh.json` is the rule.

Every writer applies it: the macOS app's `DashboardViewModel.refreshAll` on
each refresh cycle, and both helpers' `sync` for a candidate that dedupe
resolved to an account already in the store (see `helper-cli.md`'s "sync"
section). The consequence worth stating plainly: **a wrong tier heals on the
next refresh or the next `sync`**, with no delete-and-re-add. Before this rule
was shared, only the macOS GUI healed — a CLI-only user on either platform
kept a wrong badge until they deleted the account and synced again.

## The Fable window

`fable` is not a top-level field of the usage response. It does not exist
as `seven_day_fable` or any similar key. It is derived from the `limits`
array: the first entry whose `scope.model.display_name == "Fable"`, reading
that entry's `percent` field (not `utilization` — the top-level `five_hour`/
`seven_day` objects use `utilization`, but entries inside `limits[]` use
`percent`; these are two different field names for the same kind of value).

Source: `apps/macos/Shared/UsageData.swift:90-103` (the custom
`init(from:)`). Specifically:
- Line 99: `.first { $0.scope?.model?.displayName == "Fable" }`
- Line 100: `.map { UsageLimit(utilization: $0.percent ?? 0, resetsAt: $0.resetsAt) }`

The bash CLI derives the same window in `cli/claude-dashboard-cli`
(`fable_from_usage_json`) for its third usage row, checked against
`cases/usage-decoding.json` by `scripts/test-cli-usage.sh`.

If a `weekly_scoped` / `Fable` entry exists but its own `percent` is
missing, utilization defaults to `0` (it is *not* treated as "no Fable
window" — that only happens when no matching entry exists at all, or the
`limits` array itself is absent, in which case `fable` decodes to `nil` and
the UI hides the gauge).

**A malformed `limits` is silently swallowed, not surfaced.** Line 97 is
`(try? container.decode([LimitEntry].self, forKey: .limits)) ?? []` — a
`try?`, which discards failure exactly as it discards absence. So if
`limits` is present but is not an array, or contains an element that is not
an object, or an entry whose `percent` is not a number, or **any** entry
(not only the Fable one) whose `resets_at` is present but unparseable by the
two ISO8601 formatters, the array decode throws, the throw is dropped, the
array becomes `[]`, and `fable` ends up `nil` with **no error reported
anywhere**. A Rust port must reproduce that silence: a bad `limits` payload
is not a failed decode of the response, it is simply "no Fable window".

**`five_hour` and `seven_day` are REQUIRED — do not model them as
optional.** `UsageData.swift:92-93` uses `container.decode(...)`, not
`decodeIfPresent`, so a response missing either key, or carrying either with
a missing or non-numeric `utilization`, or with a `resets_at` that is
present but unparseable, throws and fails the entire
`UsageData.decode(from:)`. Note the asymmetry with the paragraph above: an
unparseable `resets_at` inside `limits[]` is swallowed into `fable = nil`,
while an unparseable `resets_at` on `five_hour`/`seven_day` fails the whole
decode. Absent or JSON-`null` is a different case from unparseable —
`UsageLimit.resetsAt` is `Date?` (`UsageData.swift:5`) and `null` is
preserved as `nil`, pinned by `contract/cases/usage-decoding.json`'s case
"null resets_at is preserved, not defaulted".

`seven_day_sonnet` is a field the current API no longer returns. The
decoder's `RootKeys` (`apps/macos/Shared/UsageData.swift:60-64`) declares no
case for it, so if a `seven_day_sonnet` key were ever present in a response
it would be dropped the same way `JSONDecoder` drops any unrecognized key
under a keyed container — there is no explicit skip/guard for it in the
code, it simply isn't looked for. The top-level `CLAUDE.md` *previously*
described `UsageData` as carrying "5-hour, 7-day, and Sonnet windows". That
was false — the third window is Fable, not Sonnet, and has been since the
`fable` field replaced it — and it **has since been corrected on this same
branch**: the `UsageData` entry under `CLAUDE.md`'s "Models" heading now
describes the 5-hour and 7-day windows plus an optional Fable window derived
from `limits`, and calls out `seven_day_sonnet` as a removed field the
decoder ignores. This section is where the reasoning behind that correction
lives.

A third place carried the same stale claim, found while writing this
document: the top-level `README.md`'s "What each row means" section listed a
bar labelled **S** as "7-day Sonnet-specific utilization (Max plans only)".
That wording is gone. The surviving statement in that same section reads:

> The CLI can also print a third bar labelled **S**, but it reads a
> `seven_day_sonnet` field the Claude.ai API no longer returns, so that row
> never appears today.

The row is still coded into the bash CLI (`cli/claude-dashboard-cli`); see
`helper-cli.md` for why it never renders in practice. (Quoted rather than
cited by line number on purpose — this document has already been wrong once
about a line number in a file it does not own.)

## Limit resets

claude.ai hands out free "limit resets" (a Full reset and Fable resets, each with an
expiry). The `/usage` request carries `?<limit-resets field>=1` and the response then has a
top-level limit-resets object (without the parameter the key is `null`). The app never
calls the reset endpoint; the user resets on claude.ai.

Input: the decoded limit-resets object (or its absence).

1. The limit-resets field missing, `null`, not an object, `eligible != true`, or `grants`
   missing / not an array: **no resets** (no badge, no detail block). A malformed
   limit-resets field must never fail the usage decode; it degrades to "no resets", the
   same way a bad `limits` degrades to `fable = nil`.
2. A grant counts only when `resets_left` is a JSON number with an integer value >= 1 (`1` and
   `1.0` both count; `1.5`, booleans and strings are skipped), `paused != true`, and `ends_at` parses and
   is after *now*. A grant whose individual fields are malformed is skipped, not fatal.
   `usable_now` is ignored.
3. Kind: `gives_back_weekly == true` -> **fable**; else `clears` contains both
   `five_hour` and `seven_day` -> **full**; else ignored.
4. Per kind: `count = sum(resets_left)`, `expiresAt = min(ends_at)` over counted grants.
   A kind with count 0 is absent.
5. `urgent = expiresAt - now < 7 days` (strictly less than 604800 s).

The field's real name is an unreleased internal codename. It is never stored raw in the
repository: each implementation keeps it base64-encoded and decodes it at runtime, and
`scripts/test-no-codename.sh` (run in CI) fails if the raw name appears in a tracked file.
Commit messages and docs say "limit resets".

Cases: `cases/limit-resets.json` takes the limit-resets object itself as `input` (no outer
key) plus `now`, and expects `full` / `fable` as `{count, expires_at_epoch, urgent}` or
`null`. `cases/usage-decoding.json` writes the key of a whole usage payload as the
placeholder `"$RESETS"`; each harness replaces it with the decoded name before decoding. Its
optional `expect.reset_grants` is the number of grants kept on the usage model (default 0
when absent).

## Reset plan

Which date an account's current 7d quota should be burnt by when it holds a free **Full** reset, and
when to press that reset. Pressing sets 5h and 7d to 0 but **keeps the weekly `resets_at`** (observed
2026-12-23), so the points burnt before the press come back and must be burnt again before the week ends.

Inputs: `u` = 7d %, `D` = weekly reset (may be absent), `E` = `expiresAt` of the `full` summary above, `X` = the
7d % one full 5h window costs, the quiet hours, *now*. `hours(a, b)` = the hours in `[a, b)` outside the quiet
hours; `cap(a, b) = hours(a, b) / 5 * X`; `back(t, n)` = the latest time with `n` such hours left before `t`.

1. **No plan** when there is no `full` summary, it is not `urgent`, `X <= 0`, or `D` is not after *now*:
   deadline = `D`, no advice.
2. `D < E` and `min(100, cap(D, E)) >= max(0, cap(now, D) - (100 - u))`: **keep**. Deadline = `D`, advice date `D`.
3. `D < E` otherwise: deadline = `back(D, 100 / X * 5)`. **Use now** (before `D`) when `u >= 99`, else **burn first**
   with no date: press at 100% only, since close to `D` rule 2 turns it into keep.
4. `D` absent or `D >= E`: last call = `back(E, 2)`; deadline = the earlier of the last call and
   `back(D, 100 / X * 5)` (the last call alone without `D`). **Use now** (before `E`) when `u >= 99`, or when
   *now* is at or past the last call and `u > 0`. Else **burn first**, by the last call, or by `E` once the last
   call has passed.
5. In rules 3 and 4 a deadline before *now* + 60 s becomes *now* + 60 s.

The deadline replaces the weekly reset in the critical assessment and in Auto Switch's score.

Cases: `cases/reset-plan.json`. Implemented on macOS (`ResetPlanner`) and Windows (`core::reset_plan`); the
Linux helper and the GNOME extension have neither Auto Switch nor critical accounts, so they plan no resets.

## Burn-rate levels

Source: `apps/macos/ClaudeDashboard/Models/UsageLogModels.swift:53-88`
(`BurnRateResult.animals` and `BurnRateResult.fromProjectedTime`).

Given a projected time-to-100%, in hours:

| Condition (hours) | Level | Animal |
|---|---|---|
| `> 5`     | 1 | 🐌 |
| `> 3`     | 2 | 🐢 |
| `> 1.5`   | 3 | 🐇 |
| `> 0.5`   | 4 | 🐎 |
| otherwise | 5 | 🐆 |

Above the ladder sits level 6, the rocket 🚀 (asset id `rocket`). It is
decided from the **rate**, not from the projection, and is checked **first**:
rate `>= 10` %/min, or rate `>= 5` %/min that has been held for at least 180 s
(the streak, see "Burn-rate projection"). When neither holds, the ladder above
applies unchanged. The rocket cases, with the rate and sustained seconds as
inputs, are in `cases/burn-rate-rocket.json` (compare projected seconds with a
1e-9 tolerance); `cases/burn-rate-levels.json` is unchanged.

Every comparison is **strictly greater-than** (`if hours > 5 { level = 1 }
else if hours > 3 { level = 2 } ...`). A projection of *exactly* 5.0 hours
fails `> 5` and falls through to `> 3` (true), so it is **level 2, not
level 1**. The same strict-inequality rule applies at every other
boundary (exactly 3.0h → level 3, exactly 1.5h → level 4, exactly 0.5h →
level 5).

## Burn-rate projection

`fromProjectedTime` above is only the *last* step. The number handed to it —
projected seconds to 100% — is produced by a stateful, in-memory tracker
whose rules a port cannot guess from the thresholds alone. Source:
`apps/macos/ClaudeDashboard/Services/BurnRateTracker.swift` (96 lines;
`record(...)` spans lines 36-95).

### The call

`record(accountId:window:utilization:resetsAt:recordedAt:)` is called once
per window per refresh and returns `BurnRateResult?`. A `nil` return means
"no animal to display yet" — it is not an error. `recordedAt` defaults to
`Date()` (line 41) but is injectable, which is how the Swift tests drive it.

Whether an animal is *shown* is a separate, display-only switch: the setting
`showBurnAnimals` (Settings > General, **default off**, Reset All Settings
turns it off). When off, no gauge or legend shows an animal, but the tracker
still runs on every refresh and its last results stay on the account, so
turning the switch on shows the current animals straight away.

### History key and lifetime

- History is a dictionary keyed by
  `"\(accountId.uuidString)_\(window.rawValue)"` (line 43) — one independent
  history per *(account, window)* pair. `uuidString` is the uppercase
  hyphenated form; `window.rawValue` is the `UsageWindow` **integer**:
  `fiveHour = 0`, `sevenDay = 1`, `fable = 3` (`UsageLogModels.swift:4-9` —
  `2` is deliberately skipped, it belonged to the retired Sonnet window).
- The history lives only in memory, inside an `actor` (lines 4, 30). It is
  never persisted. A process restart wipes it, so the first poll after every
  launch takes rule 1 below.
- Each entry holds up to three measurements, oldest to newest `A`, `B`, `C`
  (`C` is the current one), each a utilization + `recordedAt` + `resetsAt`,
  plus the streak start (below). Rates are in **percent per minute**.

### Unconditional side effect

Before any history logic runs, every call writes one row to the usage log
store (lines 47-50) with `isLimited = utilization >= 100.0` (line 44). This
happens on the `nil`-returning paths too. `isLimited` is a log field only;
it plays no part in the projection.

### The rules, in the order the code evaluates them

1. **First measurement.** No entry for the key: store it as `C`, return `nil`.
2. **Different reset cycle.** `resetsAt` more than `resetTolerance` (**60 s**)
   away from `C.resetsAt`, in either direction (exactly 60 s apart is still the
   same cycle), discards the whole history and the streak: store the new
   measurement alone, return `nil`. The tolerance exists because the API
   reports one window boundary with jitter (`16:59:59.661633` on one call,
   `16:59:59.661657` on the next, sometimes whole seconds apart). A port whose
   reset time is optional treats "one side unknown" as a different cycle and
   "both unknown" as the same one.
3. **Utilization decreased.** `utilization < C.utilization`: the same full
   reset as rule 2, return `nil`.
4. **Minimum gap, 50 s.** `recordedAt - C.recordedAt < 50` (this includes zero
   and negative gaps): the measurement is **not stored** and the key's **last
   result** is returned unchanged. Rules 2 and 3 run first and still reset.
5. **Otherwise store and rate.** Append the measurement as the new `C` (`B`
   and `A` shift down; at most three are kept), then:
   - `ratePerMin(X -> C) = (C.utilization - X.utilization) * 60 /
     (C.recordedAt - X.recordedAt)`, multiplying before dividing so 10 points
     in 60 s is exactly `10.0`.
   - The rate is `B -> C`, or, when `A` exists and `C.recordedAt -
     A.recordedAt <= 300`, the **larger** of `A -> C` and `B -> C`. With only
     two measurements it is `B -> C`.
   - A rate of `0` (flat, no rise) returns `nil` and clears the streak.
   - **Streak.** The first measurement whose rate is `>= 5` starts the streak
     at `B.recordedAt`; a rate `< 5`, a rate of 0, or any history reset clears
     it. `sustainedSeconds = C.recordedAt - streakStart` (0 without a streak).
   - `projectedSeconds = (100 - C.utilization) * 60 / ratePerMin`, then the
     level is `rocket` (level 6) when the rocket rule in "Burn-rate levels"
     holds for `(rate, sustainedSeconds)`, else `fromProjectedTime`.
   - There is **no** `remaining > 0` guard. At `utilization == 100` the
     projection is `0`, and above `100` it is negative; both are level 5
     unless the rocket rule holds.
   - The result is remembered as the key's last result for rule 4. Every
     `nil` return (first measurement, a history reset, a rate of 0) is
     remembered too, so a later measurement under 50 s after `C` returns `nil`.

The stateful cases, as sequences of `(utilization, resets_at, at)` steps with
the expected level and projected seconds (`null` for `nil`), are in
`cases/burn-rate-tracker.json`. The account (`"a"`) and the window (5h) are
fixed by the test; `resets_at` is `100000` unless a step says otherwise.

### Consequence of the macOS caller's `resetsAt` substitution

This is caller behaviour rather than tracker behaviour, but it decides what
a user actually sees, so a port copying the caller must copy it knowingly.
`DashboardViewModel.refreshAll` (its "Record burn rates" block) substitutes a freshly computed
`Date().addingTimeInterval(...)` whenever a window's `resets_at` is `nil` —
`18000` for the 5-hour window, `604800` for 7-day and
for Fable. That substitute is a *new instant on every refresh*,
moving by the time between polls, so polls a minute or more apart fall
outside rule 2's 60 s tolerance and reset the history. Closer polls (a manual
refresh) may stay inside it, but a window with `resets_at: null` has not
started and its utilization stays flat, so its rate is 0 and rule 5 returns `nil` anyway:
**a window whose `resets_at` is `null` never produces a burn rate.** Only
windows with a real `resets_at` ever show an animal. The Fable window is polled at all only when `fable != nil`.
The caller records only a successful fetch (fresh usage, no error): a failed fetch keeps the
old usage on the card, and stamping it with the failed refresh's time would shorten the next
rise's interval and inflate the rate. Windows skips errored rows the same way
(`refresh::apply_projections`).

## Fast refresh

A fast-refresh account is fetched on its own, faster than Auto Refresh, while
it burns at the top levels. The predicate, true only when **all** hold:

- the account's **5-hour** window level is `>= 5` (cheetah or rocket; a 7d or
  Fable result never counts),
- the account is `.active`,
- the account has no fetch error, and
- Auto Refresh is on (off means "no background fetches").

While true, the account is fetched every **60 s**. The first poll comes 60 s
after the account enters the fast set, and any full Auto Refresh that fetched
it re-arms the timer (60 s from then), so it is never fetched twice in a row.
It is independent of `showBurnAnimals`. The Linux GNOME extension has no fast
refresh. Truth table: `cases/fast-refresh.json` (`five_hour_level`,
`is_active`, `has_error`, `auto_refresh_enabled` -> `expect`).

## Sort order

Source: `DashboardViewModel.sortStates()`
(`apps/macos/ClaudeDashboard/ViewModels/DashboardViewModel.swift`)
and `DashboardViewModel.burnRate(for:)`.

This is a **three-tier** ordering, not a flat sort by burn rate:

1. **Pinned first.** Any account with `isPinned == true` sorts above any
   account with `isPinned == false`, unconditionally.
2. **Active Claude Code account next, but only if no account anywhere is
   pinned.** `anyPinned` is computed once per sort from the
   *entire* list, not the pair being compared. If it's `false`, the account
   matching `activeClaudeCodeEmail` (`isActiveClaudeCodeAccount`,
   matched by `account.email`) sorts above accounts that don't
   match. If any account anywhere is pinned, this tier is
   skipped entirely — an unpinned "active Claude Code" account does **not**
   outrank other unpinned accounts once something is pinned.
3. **Burn rate, descending**, as the final tiebreaker:
   `burnRate(for:) = utilization / timeRemaining`, using the **5-hour**
   window's `utilization` — not 7-day, not Fable. `timeRemaining`
   is `max(resetsAt.timeIntervalSinceNow, 60)` when `resetsAt` is present
   (a 60-second floor prevents division blow-up near a reset), or a
   hardcoded `18000` seconds (5 hours) when `resetsAt` is `nil`. An account that is not `.active`, or has no usage data yet,
   gets a sentinel burn rate of `-1` — guaranteed to sort
   below every account with a real rate (since a real rate is always
   `>= 0`), i.e. expired/error/no-data accounts sink to the bottom within
   whatever tier they're in.

**Per-profile views.** A profile's cards (the popover tab and the profile
page, `DashboardViewModel.accountStates(in:)`) run the same three tiers over
that profile's members only: `anyPinned` looks at the members, and tier 2
lifts the account Claude Code uses in *that* profile (`isActive(_:in:)`),
not Default's. Ties keep the dashboard order. The general dashboard keeps the
global rule above.

## Session-key refresh and auth expiry

Classified as **Shared** in the Scope section above, because the account
status it produces is user-visible. Source:
`apps/macos/Shared/UsageAPIService.swift`.

`validateResponse` (lines 135-149) is applied to every response, from both
the usage and the organizations endpoint:

1. Not an HTTP response → `UsageAPIError.invalidResponse` (lines 136-138).
2. Status is exactly `401` **or** `403` → `UsageAPIError.authExpired`
   (lines 140-142). No other status reaches this case.
3. Status outside `200...299` → `UsageAPIError.httpError(statusCode:)`
   (lines 144-146).
4. Otherwise the response is returned unchanged.

`parseSessionKey` (lines 151-165) runs on the successful responses of
`fetchUsage` (line 42) and `fetchFullUsage` (line 91) — but **not** on
`fetchOrganizations`, which discards its validated response (line 56):

1. Read the `Set-Cookie` response header. Absent → `nil` (lines 152-154).
2. Split that header value on `;`, trim whitespace from each component, and
   return the first component beginning with the literal prefix
   `sessionKey=`, with the prefix removed (lines 156-162). The value is
   taken verbatim — not URL-decoded, not unquoted, no length or format
   check.
3. No such component → `nil` (line 164).

Note that step 1 reads *one* header value and step 2 splits only on `;`;
the code has no handling for a server sending several separate `Set-Cookie`
headers. A port must make sure it still finds the `sessionKey` cookie in
that case, since HTTP clients differ in how they surface repeated headers.

The user-visible consequences, which are the reason this is contract:

- A non-`nil` parse result is persisted as the account's new session key
  (`DashboardViewModel.refreshAll`, the `accountStore.saveSessionKey` call after `fetchFullUsage`), replacing the one just sent.
  Requests carry it as the raw header `Cookie: sessionKey=<value>`
  (`UsageAPIService.swift:131`).
- `authExpired` becomes the account status `expired`, written back to the
  store (`DashboardViewModel.refreshAll`, the `catch UsageAPIError.authExpired` result and the `error == "expired"` branch), and an
  `expired` account is skipped by subsequent refreshes
  (`DashboardViewModel.refreshAll`, the `.expired` skip). Every other error leaves `status`
  untouched and surfaces only as a transient per-card message
  (`DashboardViewModel.refreshAll`, the `DecodingError` and generic `catch` results). A Linux implementation that also mapped, say, `429` or a
  network failure onto `expired` would silently retire accounts that the
  macOS app keeps refreshing.

## Expired cookie rows

A `sessionKey` row whose expiry has passed is **not** a session. Both
implementations skip it, and a profile left with no other `sessionKey` row
reads as "no Claude session in this profile" — the same outcome as a profile
the user has logged out of.

The rule, on Chromium's own clock (`expires_utc`, microseconds since
1601-01-01):

- `expires_utc == 0` — a session cookie with no expiry at all. **Valid.**
- `expires_utc` in the past — **skipped.**
- otherwise — valid.

Chromium keeps expired rows in the database until its own housekeeping
removes them, so this is not a rare state: a profile abandoned months ago
still carries the row it had on the last day it was used.

Reading such a row is not a harmless extra request. It cannot succeed —
every call made with it is a 401/403 — and the setup scan counts that as
"could not validate this profile", which is the message it shows the user
instead of "you are logged out here". One long-dead row is enough to make
the scan's summary wrong for every profile in the list.

`lastActiveOrg` follows the same rule, for consistency; it is only a
preference, so an expired one costs nothing but is still not current
information.

## Account identity

An account is identified by its own uuid, from `GET /api/account`'s `uuid`
field (`fetchAccount`, `apps/macos/Shared/UsageAPIService.swift:86-113`),
stored as `accountUuid` (`apps/macos/Shared/Account.swift:38`,
`apps/linux/core/src/model.rs:66`). Dedupe compares that and nothing else, except
for one legacy fallback: a stored record written before `accountUuid` existed
has none, and matches on `email` compared after Unicode lowercasing: both
strings are lowercased (`lowercased()` in Swift, `to_lowercase()` in Rust) and
then compared with each language's string equality. Those equalities are not the
same primitive either — Swift's `==` is canonical-equivalence-aware, Rust's
compares bytes — which is exactly the normalization limit below.

Both sides must run that same operation, not merely agree on today's inputs. An
earlier revision paired Swift's `caseInsensitiveCompare` with Rust's
`eq_ignore_ascii_case`: one folds Unicode, the other only ASCII, and every case
in `cases/dedupe.json` was ASCII, so both suites stayed green while the two
platforms answered differently for the first accented address. The accented case
in that file pins the fold.

Normalization is **not** part of the rule and is a known limit. Swift's `==`
treats NFC and NFD as equal where Rust's compares bytes, so the same accented
address written in two normal forms still resolves differently on the two
platforms. Every address the rule sees arrives from one place, `/api/account`'s
`email_address`, in one form; the case file keeps both of its strings in NFC.

`orgId` is **not** an identity. Every member of a company organisation shares
its uuid, so keying dedupe on it rejects the second and every later colleague.
The rule is implemented at `apps/macos/Shared/AccountIdentity.swift:74-97`
(`duplicateIndex`/`isDuplicate`) and `apps/linux/core/src/identity.rs:64-84`
(`duplicate_index`/`is_duplicate`), and driven by `cases/dedupe.json`.

E-mail comes from `/api/account`'s `email_address`. It is never recovered by
parsing an organisation's name: observed live data includes orgs named
`<Name>‘s Individual Org` with U+2018, which no `"'s Organization"` pattern
matches.

## Org selection

`orgId` is the org whose `/usage` an account is polled against, and nothing
else. It is resolved as:

1. the cookie's `lastActiveOrg`, if that uuid is a chat org in the account's
   memberships
2. otherwise the first chat org, in the order `/api/account` returned them
3. otherwise none — the account is not configurable and must be reported to the
   user rather than persisted

**Re-sync** has one more preference between rules 1 and 2: the `orgId` the record
already has, if it is still a chat org in the memberships. A cookie that is missing,
or names an org the account cannot chat in, says nothing against the org chosen
earlier, while rule 2 could move an account with several chat orgs to another one
(a personal org whose `/usage` is empty, say). An org switched on claude.ai still
wins, because the cookie then names it. The cases of this preference carry
`stored_org`; adding an account has no stored org.

A "chat org" is one whose `capabilities` contain `"chat"`, compared with the
same Unicode lowercasing the dedupe rule above uses, for the same reason
(`isChatOrg`, `apps/macos/Shared/AccountIdentity.swift:10-12`; `is_chat_org`,
`apps/linux/core/src/identity.rs:17-19`). The gate excludes
API-console orgs, whose capabilities are `["api", "api_individual"]` and whose
`/usage` is not meaningful.

The organisation's *name* is never inspected. An earlier revision preferred the
org whose name ended in `"'s Organization"`; on an account that belongs to both
a company org and its own personal org, that selects the personal org, whose
`/usage` returns every window as `null`. A personal org remains eligible on its
own merits — for a personal Pro or Max account it is the correct answer.

Implemented at `apps/macos/Shared/AccountIdentity.swift:51-59` (`resolveOrgId`) and
`apps/linux/core/src/identity.rs:31-42` (`resolve_org_id`), driven by
`cases/org-selection.json`.

`resyncCore` obeys the same rule. It re-reads one stored account's browser
cookies and resolves `orgId` through `resolveOrgId`, passing the stored `orgId`, against the
memberships `/api/account` returns for that session, never from the cookie alone —
`DashboardViewModel.resyncCore` in `apps/macos/ClaudeDashboard/ViewModels/DashboardViewModel.swift`. It is
the single writer behind both re-sync entry points: `resyncAccount`, used by each
account card's individual resync action
(`apps/macos/ClaudeDashboard/Views/DashboardPane.swift:41`,
`apps/macos/ClaudeDashboard/Views/MenuBarPopover.swift:110`) and by the account
pane's two Re-sync buttons
(`apps/macos/ClaudeDashboard/Views/AccountPane.swift:109` and `:140`), and
`resyncAll`, used by the "Re-sync All" button
(`apps/macos/ClaudeDashboard/Views/Settings/AccountsSettingsPane.swift:28`).
A record whose `source` is `manual` never reaches that rule: `resyncCore` stops
before the cookie lookup and reports that the key has to be pasted again. A
single account's Re-sync (`resyncAccount`) then opens the "Paste a session key"
sheet in the main window, from the popover too; `resyncAll` opens nothing.
Falling through would ask the cookie provider for the profile named `""` and
tell the user to sign in to a profile that never existed, about the one account
type a cookie re-read cannot fix.

The refresh that follows a re-sync is scoped to the accounts that re-synced
successfully (`refreshAll(only:)`, called by `resyncAccount` and `resyncAll`). An unscoped pass would
overwrite the message left on a card whose re-sync failed, and re-syncing N
accounts would cost N whole-fleet refresh passes instead of one.

Resync updates a record that already holds a working `orgId`, so three outcomes
differ from the add-an-account path:

- `/api/account` unreachable. The new session key is saved and the account is
  marked `active`, while `orgId`, `accountUuid` and `email` keep their stored
  values (`resyncCore`, the `try? await apiService.fetchAccount` read). `refreshAll` skips `expired` accounts, so marking it
  active is what makes any later retry possible; leaving `orgId` alone is what
  keeps an unreadable session from erasing a correct one.
- No chat org among the memberships. The stored `orgId` is kept and the card
  reports it (`resyncCore`, after `resolveOrgId`). Rule 3's "never persisted" governs adding an
  account; an existing one is reported rather than repointed or blanked.
- The session identifies a different account than the stored `accountUuid`.
  Nothing is written and the card reports it (`resyncCore`, the `accountUuid` comparison) — a profile signed
  in to another Claude login must not have its session key copied onto this
  record, which is the same collision `isDuplicate` exists to prevent. A legacy
  record without `accountUuid` has nothing to compare and is backfilled instead.
- No live session in the profile: no `sessionKey` cookie, or one `/api/account`
  answers `401`/`403` for (claude.ai revoked it). Nothing is written and the
  card reports it. A single account's Re-sync (`resyncAccount`) then opens that
  profile at `https://claude.ai/login` (`LoginPage`, never the default browser:
  signing in elsewhere gives this profile no session) and the card says
  `Opened <browser> profile "<profile>" on claude.ai. Log in there, then press Re-sync.`;
  when the browser won't launch it keeps the reason. `resyncAll` opens nothing.

A **pasted session key** obeys a narrower rule than either. It carries no
`lastActiveOrg`, so on the add path rule 2 applies: the first chat org. On the
repair path the stored `orgId` is **not** rewritten at all — re-resolving would
run rule 2 and demote an `orgId` that rule 1 had resolved correctly from the
cookie, on an account belonging to more than one chat org. The single exception
is a stored `orgId` of `nil`: there is nothing to demote, and it is the same
backfill semantics `accountUuid` has. Implemented at
`apps/macos/Shared/ManualKey.swift` and `apps/linux/core/src/manual_key.rs`,
driven by `cases/manual-key.json`.

Windows re-syncs by the same rules (`apps/windows/app/src/resync.rs`). The Linux side
has no resync. `sync` and `add-key` are its two writers, and
`add-key` obeys the pasted-key rule above rather than the resync one.

## Chart range label

The account History chart's toolbar shows the visible range beside Avg, e.g.
`14:02 → now · 2% → 9%`: the time span, then the usage at its two ends, drawn in
different styles (time secondary, usage primary semibold). Cases: `cases/chart-window-summary.json` (`window` is
`5h`, `7d` or `F`; `from`, `to`, `now` and each `points` entry's time are Unix
seconds; `points` are `[t, utilization]`, ascending, already through the reset
transitions, including the context points outside `[from, to]` the chart
loads). Swift `ChartWindowSummary`, Rust `core::chart::window_summary`.

- The end reads `now` when `to` is within 60 s of `now`.
- `value_at(t)`: none when no point is at or before `t`; otherwise linear
  between the points around `t`, or the last value when no point is after it.
- The start and end percentages show only when all hold: the window is 5h and
  the range spans at most 5 h, or 7d and at most 7 d (never F); no point `b`
  with `from < b.t <= to` has value 0 right after a point above 0 (a reset);
  both values exist; and their rounded values (half away from zero) differ.

Formatting is platform detail, but both apps print `HH:mm`, or `d MMM HH:mm`
for a time on another local day than now, and the Overview shows no label.

## Speed series

The Overview's "Speed" chart draws how fast usage rose, per time bucket, in
Max-equivalent percent per hour. Cases: `cases/speed-series.json` (`factors`,
`series`, `total`; times are Unix seconds, `expect` holds `[end, value]` pairs,
compared within 1e-9; each fixture is the source of truth). Rust
`core::speed_series`; macOS follows the same rules.

Per account, from entries `(t, u)` ascending and already through the reset
transitions, a step `S` (6, 10, 20 or 30 minutes), the local UTC offset, the
visible range `[from, to]` and `factor`:

- Buckets are aligned to the local clock: `start(t) = floor((t + offset) / S) * S - offset`.
  Candidates are the buckets overlapping the range (`end > from` and `start < to`).
- A bucket gets a point only when `first.t <= start` and `last.t >= end`
  (partly covered buckets get none).
- For each consecutive pair `(a, b)` with `b.u > a.u`: when `b.t > a.t` the rise
  is spread linearly over `[a.t, b.t]`, so a bucket gets
  `(b.u - a.u) * overlap / (b.t - a.t)`; when `b.t == a.t` the whole rise goes to
  the bucket containing `b.t`. Pairs that fall or stay level add 0.
- `value = sum / (S / 3600) * factor`, stamped at the bucket end. No smoothing.

Every drawn value is Max-equivalent: `factor = weight / 10`, with the plan
weights below (also the Avg overlay's weights; an unknown label weighs 1).

| Plan | Weight | Factor |
|---|---|---|
| Pro | 1 | 0.1 |
| Max 5x | 5 | 0.5 |
| Max 20x | 20 | 2.0 |
| Max | 10 | 1.0 |
| Team | 1 | 0.1 |
| Enterprise | 1 | 0.1 |
| Free | 1 | 0.1 |

Total: sum the accounts' points per bucket end, over the accounts that have a
point at that end. An account is live when `now - last_entry <= 900` s. If any
live account has points, drop the Total points after the smallest last point end
among the live accounts that have at least one point; stale accounts never hold
the Total back.

## Ping

Starting an account's usage windows without Claude Code: one short claude.ai message sent
with the account's `sessionKey` cookie and the usual `anthropic-client-platform: web_claude_ai`
header. Implemented on macOS (`apps/macos/Shared/PingService.swift`) and Windows (`core::ping`). The endpoints are
undocumented claude.ai internals and may change; every outcome is logged so a change shows up.

1. `POST /api/organizations/{orgId}/chat_conversations` with `{"uuid": <new lowercase UUID>, "name": ""}`.
2. `POST /api/organizations/{orgId}/chat_conversations/{uuid}/completion` with
   `{"prompt": "Reply with just: ok", "timezone": <IANA zone>, "attachments": [], "files": [],
   "rendering_mode": "messages"}`. The reply is SSE; an `event: message_start` means the
   message was accepted and the windows started. No `model` field: the account default is used.
3. `DELETE /api/organizations/{orgId}/chat_conversations/{uuid}`, best effort, also after a
   failed step 2.

| Response | Outcome |
|---|---|
| `message_start` seen | ok (a failed DELETE only adds a note) |
| 401, or 403 with a JSON body | expired |
| 403 with a `cf-mitigated` header or an HTML body | blocked |
| anything else (429, timeout, network error, no `message_start`) | failed |

Observed 2026-10-14: before a ping `five_hour.resets_at` was `null`; right after, it was the
ping time plus 5 h rounded down to a 10-minute boundary, while utilization stayed 0.

## Shared accounts across profiles

Claude Code profiles (see `profiles.md`, which holds the full rules) can share one dashboard account. An account that is
active in another profile that is currently in use is "busy elsewhere" (`busyElsewhere` in the
macOS planner snapshot). Auto Switch treats it as follows:

- High critical, critical and home (priority reset) targets **ignore** busy: a busy account is
  still switched to by those rules.
- Threshold tiers (1 to 3, definitions unchanged) are tried healthiest first, and within each tier
  the candidates that are **not** busy come before the busy ones: idle tier 1, busy tier 1, idle
  tier 2, busy tier 2, idle tier 3, busy tier 3. A healthier account always wins, so a busy tier 1
  candidate beats an idle tier 3 one; at equal tier an idle account wins.

Case file: `cases/auto-switch-shared.json`, driven by
`AutoSwitchSharedContractTests` (macOS). Each case has `accounts` (`id`, `five`, `seven`
utilization; optional `active`, `busy`, `home` for a due priority reset, `critical` of
`critical` or `high` with `waste`, `sevenResetsInDays`) and `expected` (`account` and
`reason`: `threshold-1`, `threshold-2`, `threshold-3`, `critical`, `critical-high` or
`priority-reset`). Decided with the first pick of a tied group.
