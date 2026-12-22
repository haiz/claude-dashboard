# Claude Code profiles

Platform-neutral rules for Claude Code **profiles**: one Claude Code config directory
(`CLAUDE_CONFIG_DIR`) plus the accounts the dashboard may put in it. Implemented on macOS
(`apps/macos/ClaudeDashboard/Services/Profiles/`) and, for the Windows app, in the shared Rust crate
(`apps/linux/core/src/profiles/`, `config_dir.rs`, `auto_switch_controller.rs`; see "Profiles on
Windows" below). Fixture: `cases/profile-keychain-service.json`
(`service`, `canonical`, `slug` arrays, with a shared `home`).

## Model

```
Profile {
  id: UUID                 // Default uses the fixed id 00000000-0000-0000-0000-00000000DEF0
  name: String             // user-editable at any time
  configDir: String?       // nil = Default (~/.claude, CLAUDE_CONFIG_DIR unset); else canonical absolute path
  accountIds: [UUID]       // ordered as the user added them
  autoSwitch: ProfileAutoSwitchSettings
}
selectedProfileId: UUID    // independent of Default; its active account drives the menu bar label
```

- A **Default** profile always exists. It cannot be deleted; it can be renamed.
- One account may belong to several profiles. Adding or removing an account changes only that profile.
- An account may belong to **no** profile. Only an account the app has never seen before joins Default
  automatically (see "Placed accounts" below); one the user removed from every profile stays in none.
  Such an account is still refreshed and still listed in Settings > Accounts, but is never an Auto
  Switch candidate and has no Switch button.
- The `Account` schema (`account-schema.md`) does not change. `chromeProfilePath` and
  `chromeProfileName` keep their JSON names.

## Canonical path

`configDir` is stored canonical:

1. Trim surrounding whitespace.
2. A leading `~` (alone, or `~/...`) is replaced by the home directory.
3. Remove trailing `/` (all of them).
4. Symlinks and `..` are **not** resolved: Claude Code hashes the literal string, so `/x/` and
   `/x` are **different** Keychain entries.
5. Empty, or relative and not under `~`: invalid (no canonical form).

Two profiles cannot share a canonical path. A non-default profile cannot be `~/.claude` (that is
Default). A new profile whose folder does not exist: the app creates it on save. A folder that
disappears later: the profile shows "Folder not found"; Switch and Auto Switch are off for it.

## Claude Code locations

| | Default (`configDir` nil) | Other profile |
|---|---|---|
| Keychain service | `Claude Code-credentials` | `Claude Code-credentials-<h>` |
| `.claude.json` | `~/.claude.json` | `<configDir>/.claude.json` |
| Transcripts | `~/.claude/projects/` | `<configDir>/projects/` |

`<h>` is the first 8 lowercase hex characters of SHA-256 over the UTF-8 bytes of the literal
`configDir` string (callers pass the canonical path). Verified 2026-12-14 against six real
directories.

## Folder suggestion and launch line

- Suggested folder for a profile name: `<home>/.claude-<slug>`.
- **Slug:** lowercase; runs of whitespace and `/` are separators (`-`); every other character
  outside `[a-z0-9-]` is dropped (non-ASCII letters included); repeated `-` collapse; leading and
  trailing `-` are trimmed. `"My Work 2"` -> `my-work-2`, `"Café/Ops!"` -> `caf-ops`, blank -> empty.
- **Launch line:** `CLAUDE_CONFIG_DIR=<path> claude`, plain `claude` for Default. A path with a
  character outside `[A-Za-z0-9_/.,:@%+=-]` is single-quoted (an embedded `'` becomes `'\''`).

## Login model

One login per (profile, account). Each profile holds its **own** grant for each of its accounts, so
no refresh-token chain is ever copied across profiles (a refresh rotates the token; the second copy
gets `invalid_grant` and Claude Code clears the login).

- **Vault key** (`ClaudeDashboard.cc-vault`, the Keychain `account` attribute): Default is the bare
  `accountId` UUID (today's key, so no Keychain migration and older builds keep working); every
  other profile is `<profileId>:<accountId>`.
- Capture (each refresh) runs per profile, reads that profile's slot and `.claude.json`, saves into
  that profile's vault copy, only for accounts that belong to the profile. The mismatch check
  compares against the same profile's vault.
- **Copied-chain guard:** an imported or captured refresh token that equals the same account's vault
  copy in another profile means the login was copied between folders. An import still creates the
  profile, with a warning (`copiedChainFrom`, "This folder's login was copied from ..."), but the login
  is not captured; a capture saves nothing; a Switch away from that login overwrites the slot without
  saving the copy into this profile's vault. The user is told to sign in again in that folder.
- A Switch to an account with no usable vault copy for that profile runs the browser authorization
  flow and stores the new grant under that profile's key.
- Copying credentials between directories by hand stays unsafe; the app never does it.
- Deleting a profile removes its vault copies only; never its folder, Keychain entry or `.claude.json`.
  An account that was only in that profile is then in no profile (it is already placed).
- A non-member signed in to a profile: switching away captures its chain into that profile's vault,
  and the next reconcile deletes that copy as a non-member key. (Known; whether to keep it is open.)

## Migration

Trigger: the `profiles` key is absent. Automatic on the first launch of the new build, idempotent
(a failure before `profiles` is written reruns next launch):

1. Create Default: `configDir` nil, every existing account in `accountIds` (store order).
2. Copy the global Auto Switch keys (`autoSwitchEnabled`, thresholds, `autoSwitchShowWidgetToggle`,
   `autoSwitchPriorityAccountId` / `Baseline`, `autoSwitchExcludedAccountIds`) into Default's settings.
   The old keys stay in place for rollback, and Default's settings are written back to them on every
   change so an older build runs with current values.
3. `selectedProfileId` = Default.
4. Vault: nothing to do (Default keeps bare UUID keys).
5. Switch Log: columns added on open; old rows read as Default.

Downgrade then upgrade: Auto Switch settings changed in the older build (it writes only the legacy
keys) are not read back; the stored Default settings win and their next write-back overwrites the
legacy keys. (Known; whether to re-import them is open.)

**Reconcile** on every launch and account-store change: drop account ids that no longer exist from
every profile; delete vault items (bare and `<profileId>:<accountId>` keys) whose account no longer
exists; an account that is new (not yet **placed**, below) and in no profile joins Default; then mark
every current account placed and forget the placed ids of accounts that no longer exist. Reconcile
runs against the account store's current list, not the snapshot an earlier change emitted (several
adds in one turn emit one snapshot each, and a stale one would drop the later accounts).

**Placed accounts.** `claude-dashboard.placedAccountIds` (a string array of account UUIDs, in the
same defaults as the other profile keys) records the accounts reconcile has already seen. An
account not in it is new: wizard with nothing ticked, helper CLI add, Re-sync creating one, an older
build adding one. A new account that no profile names joins Default; a new account a profile already
names (the wizard's ticked profiles) joins nothing more. An account in the set that no profile names
stays in none: removing it from every profile is the user's choice, and reconcile never undoes it.
Migration: while the key is absent (first run of this build), reconcile keeps the old behaviour for
that run (every account in no profile joins Default, so existing users see no change) and writes the
key with every current account. The set is never changed from an untrusted account list.

Reconcile is destructive (it drops members, prunes excluded and home ticks, which Default writes back
over the legacy keys, and deletes vault copies), so it never runs on an untrusted account list:

- The account store was quarantined this launch (its bytes were unreadable and moved aside), or
- the list is empty while some profile still names accounts (for example a newer schema this build
  cannot read).

Then only the safe half runs: a new account in no profile joins Default (while the placed key is
absent, any account in no profile does); nothing is dropped or deleted, and nothing is marked placed.
The same rule (`ProfileCoordinator.isTrusted`) gates auto switch's own prune: while the list is untrusted,
an evaluation never drops a home tick or excluded id for a missing account (the other rules run as usual).
After an unreadable `profiles` blob was backed up and the list started over (Default only), that
launch deletes only Default's (bare-UUID) vault keys; the other profiles' copies stay, so restoring
the backup restores their logins.

**Adding accounts** (Add Account wizard, scan and pasted key): an "Add to profiles" checklist, one
toggle per profile, shown when more than one profile exists. The profile the wizard was opened from
is ticked (the open profile page, else the selected profile). The ticked profiles receive the new
accounts in the same turn the accounts are stored, so reconcile never also puts them in Default.
Nothing ticked, or an account added outside the wizard (helper CLI), joins Default through
reconcile (it is new, so not placed). A pasted key that repairs a stored account changes no profile.

## Shared accounts across profiles (Auto Switch)

- The snapshot carries `busyElsewhere`: accounts that are the active account of **another** profile
  that is **in use**. In use = a `*.jsonl` under that profile's `projects/` folder was modified in the
  last 30 minutes; a profile with a missing folder is never in use; Auto Switch on or off does not matter.
- High critical and critical targets ignore `busyElsewhere`. Home (priority reset) ignores it too.
- Threshold tiers: tried healthiest first (1 to 3); within each tier, candidates not in
  `busyElsewhere` come before busy ones (idle tier 1, busy tier 1, idle tier 2, busy tier 2, idle
  tier 3, busy tier 3). A healthier account always wins; at equal tier an idle account wins.
- Candidates of a profile are only its own accounts, so an account in no profile is never a candidate
  (any tier, home included).
- Each evaluation runs every profile's controller sequentially (Default first, then creation order)
  on the latest usage, each seeing `busyElsewhere` updated by the decisions before it, so two
  profiles never pick the same non-critical account in one evaluation.
- Evaluations are serial: one that starts while another runs waits for it, then reads the state its
  switch left, so overlapping evaluations never switch a profile twice.
- A switch (manual or auto) claims its profile for its duration; an evaluation skips a profile whose
  switch is running, and a second switch into it does not start. A manual Switch waiting on a
  browser sign-in in one profile does not hold up the other profiles' auto switch.
- Claude Desktop switching applies to Default only.

## Existing folders

- Candidates: direct children of home named `.claude-*` that are directories holding a `.claude.json`,
  sorted by path. `~/.claude` never matches. Paths already used by a profile (canonical compare) are
  left out. Declining a folder ("Not now") removes it from the automatic offer only; Settings >
  Profiles still lists it, dimmed, after the others.
- Import names the profile after the folder with the leading `.claude-` removed (`.claude-backend` is
  `backend`); an empty remainder keeps the folder name.
- The account whose email (case-insensitive) matches `oauthAccount.emailAddress` in the folder's
  `.claude.json` becomes a member when it is in the account list; otherwise the profile starts empty.
- Import then runs a refresh, so capture goes through the copied-chain guard: a login that is a copy of
  another profile's vault chain saves nothing and sets `copiedChainFrom`.

## Profile page

- The page lists the profile's member accounts only (dashboard order). Switch, the home tick and the
  Exclude control act on that profile; Auto Switch (on/off, 5h and 7d thresholds, popover toggle) is
  that profile's own, Default's included. Home and Exclude exist for members only, on the page and
  on the account page (the account page shows them for Default members only).
- Warnings, in this order: `Folder not found: <path>`; `Claude Code may be using '<path>/' (with a
  trailing slash). Launch it with the line above.`; `This folder's login was copied from <profile
  name>. Sign in again in this folder.`; the folder's active email is not a member: `Claude Code here
  uses <email>, which is not in this profile.` plus an "Add to profile" action when the email is a
  known account (case-insensitive), else `Signed in as <email>, not in your accounts. Add it first.`;
  last, one per member (member order) whose vault copy's `refreshTokenExpiresAt` is at most 7 days
  away or past: `Claude Code login for <email> expires in <N days | 1 day | less than a day>.` or
  `Claude Code login for <email> has expired.`, followed by ` Renew it so Auto Switch can keep using
  it.` (expiring) or ` Auto Switch skips it until you renew it.` (expired), or, for the folder's active
  account, ` Run /login in Claude Code with it.`. Days are whole days left, floored. Non-active rows
  offer "Renew Login": a sign-in in the account's browser profile that saves a fresh vault copy for
  this profile and does not switch Claude Code. After those, while the profile's Auto Switch is on, one
  row for the members the profile holds no saved login for (`notCaptured`, not excluded from Auto
  Switch, member order): `Auto Switch can't move Claude Code to <email, email> yet: no saved login.
  Press Switch on <it | each> once to sign in.` On macOS each email in that row is a link that opens the
  account's login warning modal (the same as the card's warning icon: why, plus "Sign In"). The popover
  shows the same rows for the viewed profile.
  On macOS the account page (Default's login) offers "Sign In" for a `notCaptured` account, Auto Switch
  on or off: the same sign-in as "Renew Login", saved without switching.
- A "No candidate" Switch Log row carries a detail `Skipped: <name> (<reason>), ...` naming every other
  account Auto Switch rejected: `no saved login`, `login expired`, `needs /login`, `excluded or cooling
  down`, `account expired`, `usage not fresh`, `5h at 100%`, `7d at 100%` (first match, in that order).
- Remove from profile is **always** possible, Default and the profile's active account included. It
  deletes only that (profile, account) vault copy. For the profile's active account the app asks
  first, and switches that profile's Claude Code away before removing:
  - **Replacement**, in order. Implemented as `AutoSwitchPlanner.replacementTarget`, deterministic.
    1. A member of that profile other than the removed account, not excluded from Auto Switch in
       that profile, that is an Auto Switch candidate there (switch availability `ready`, so a
       vault login exists and no browser opens; usable, fresh usage below 100% in both windows),
       ranked by the threshold tiers Auto Switch uses (idle before busy within each tier,
       `busyElsewhere` as in "Shared accounts across profiles"). Tier 1's random pick is replaced by
       the first account in dashboard order, so the dialog names the account that is then used.
    2. Else the **used-up fallback**: among the other members that are ready (availability `ready`),
       usable and not excluded, but not candidates (5h or 7d at 100%, or stale or missing usage),
       the one whose blocking window resets soonest. Its blocking reset is the latest `resetsAt`
       among its windows at 100%; a window with no `resetsAt`, no window at 100% (stale usage) and
       missing usage give no time and count as soonest. Ties go to the lower 7d, then dashboard
       order. Candidates always beat this fallback.
    3. Else none: every other member is excluded or not ready (see "Without one").
  - **With a replacement.** Title "Remove <email> from <profile>?", message "Claude Code in this
    folder will switch to <target email> first.", and for the used-up fallback this is followed by
    "<target email> is used up until <time>." (<time> is "HH:mm" when the reset is today, else
    "d MMM HH:mm"; with no reset time known: "<target email> is used up or its usage is unknown."),
    button "Switch and Remove". On confirm the app
    switches the profile to the target (the per-profile manual Switch: Switch Log row tagged Manual,
    the profile's in-progress flag) and only after that succeeds removes the account. A failed or
    refused switch removes nothing and shows the switch's error alert.
  - **Without one.** Message "No other account can take over: the others are excluded or need a
    sign-in. Claude Code in this folder stays signed in to this account and the profile page will warn.", button
    "Remove". Removal then only deletes the vault copy; the profile page warns until Claude Code
    there uses a member (the "not a member" warning above).
  - **Recheck at confirm.** The replacement is computed again when the user confirms. A dialog that
    named a target and now finds a different one, or none, removes nothing and shows "The account to
    switch to is no longer available. Try again." A dialog that showed the no-replacement message
    still removes without switching, even if a candidate has appeared since. If the account is no
    longer the profile's active one, it is removed at once.

## Dashboard, menu bar and popover

- **Accounts in no profile:** their name is dimmed (secondary instead of primary) and they sort last,
  in the sidebar Accounts list and on the general dashboard (burn-rate order inside each group). The
  general dashboard card also shows a small caption "In no profile" beside the name.
- **General dashboard:** each card shows one chip per profile where the account is active (a profile
  where Claude Code's `.claude.json` names its email, member or not). Switch acts on the profiles that
  contain the account and offer a Switch (`.active` offers none): one is a plain button (its help
  names the profile, "Switch <profile> to this account", unless it is Default), two or more a menu
  with an item "Switch <profile> to this account" each. The home tick stays Default's.
- **Menu bar label** (and the red sync-failing mark) follows the selected profile, among its members
  only: the pinned account with usage, else the profile's active account with usage, else its first
  account by burn rate with usage; with no usage anywhere the same order without that condition. A
  pinned account that is not a member is ignored. A profile with no members has no account.
- **Popover:** one tab per profile (shown while there is more than one profile). A tab click only
  changes which profile the popover **views**; it never changes the selected profile or the menu
  bar. The viewed profile starts as the selected one each time the popover opens, and falls back to
  the selected one if it is deleted. The cards, their Switch / home / Exclude actions and the footer
  toggle act on the viewed profile (the toggle is its Auto Switch on/off; it shows while that
  profile's auto switch is on, or off with `showWidgetToggle`). The selected profile's tab carries a
  star; the viewed tab is highlighted.
- **Selecting a profile** (the one the menu bar follows) happens only from the profile's own page
  (header button "Set as Selected", a "Selected" star label once it is) and from Settings >
  Profiles (a star button per row; the selected row shows a filled star).
- **Account page:** lists the profiles the account belongs to ("Profiles: Default, Pipeline").

## Profiles on Windows

The rules above hold, with these differences. Paths and storage: `windows.md`, "Profiles".

- **Locations.** There is no Keychain: a profile's login is `<configDir>\.credentials.json`, its
  identity `<configDir>\.claude.json`, its transcripts `<configDir>\projects\`. Default is
  `%USERPROFILE%\.claude\.credentials.json` and `%USERPROFILE%\.claude.json`; with `CLAUDE_CONFIG_DIR`
  set for the user, Default is that folder, and both it and `%USERPROFILE%\.claude` are reserved.
- **Canonical path.** `/` becomes `\` and repeated separators collapse; a drive root keeps its `\`;
  `C:x` and `\x` are invalid. Two paths are the same folder when they match case-insensitively.
  Nothing hashes the string, so the trailing-slash warning does not exist.
- **Launch line** (PowerShell): `$env:CLAUDE_CONFIG_DIR = '<path>'; claude`, always quoted, an embedded
  `'` doubled; plain `claude` for Default.
- **Vault files** (DPAPI, one per profile and account): `cc-vault\<account id>.bin` for Default, where they
  were before profiles; `cc-vault\<profile id>\<account id>.bin` for any other profile. The recorded keys
  are the macOS ones (`<accountId>`, `<profileId>:<accountId>`). At launch Default's keys are recorded
  for every account, since older builds saved copies without recording them.
- **Storage.** One file, `profiles.json`. Migration runs when the file or its `profiles` key is absent.
  An unreadable one is kept as `profiles.json.unreadable.<Unix seconds>`; one that cannot be read at all
  is never written over.
- **Untrusted account list.** The browser bridge can quarantine `accounts.json` too, so the quarantine is
  detected by its file: an `accounts.json.unreadable.*` no earlier launch has seen makes the list
  untrusted until the next launch. A failed read of the store changes nothing at all.
- Auto switch does not prune settings itself; only reconcile drops a gone account's home tick and
  exclusion, so `isTrusted` gates that one place.

## Controller rulings

Decisions made while building, kept here so a port follows them (R1 slug and R6 vault bookkeeping are
written in their sections above).

- **R8.** A profile's switch target is treated as busy for the profiles evaluated after it in the same
  evaluation, even if that profile is idle.
- **R9.** The menu bar prefers the selected profile's active account when it has usage; otherwise the
  first member with usage. (A pinned member with usage still comes first; see "Menu bar label".)
