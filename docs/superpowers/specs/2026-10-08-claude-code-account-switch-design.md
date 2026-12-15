# Claude Code account switch (macOS)

Date: 2026-10-08
Status: approved design, awaiting implementation plan
Scope: `apps/macos/ClaudeDashboard` only. Linux, Windows and the helper CLI are untouched.

## Goal

Let a user who rotates several claude.ai accounts through **one** Claude Code config
directory (`~/.claude`) switch the account Claude Code uses with one click, without a
browser sign-in. Each account signs in with `/login` once; after that the app swaps
credentials. Success: an account needs a browser sign-in only when its refresh token
reaches its fixed expiry (about a month), not every day.

The user keeps a single config directory on purpose: sessions and context
(`~/.claude/projects`) must stay shared across accounts. Per-account
`CLAUDE_CONFIG_DIR` directories are therefore not an option.

## Why the browser step happens today

`/login` replaces the credential in `~/.claude`, discarding the previous account's
refresh token. Switching back needs a new OAuth grant, and claude.ai demands a recent
sign-in for a grant (`/login?reauth=1`, `reason=elevated_auth`,
`auth_kind=session_stale_relogin`; anthropics/claude-code#89812, #93014, #78946). The
freshness window is about 24 hours (not documented; measured from Chrome history, and
reported as "roughly daily" upstream). Refreshing an existing token goes through the
token endpoint, not the browser, so it never meets that check. Keeping every account's
refresh token alive and swapping it in avoids the grant entirely.

## Facts this design rests on

Observed on Claude Code 2.1.294, macOS, 2026-10-08 (spike, all accounts restored):

1. The credential lives in the login Keychain, service `Claude Code-credentials`,
   account `$USER`, as JSON with `claudeAiOauth` (`accessToken`, `refreshToken`,
   `expiresAt`, `refreshTokenExpiresAt`, `scopes`, `subscriptionType`,
   `rateLimitTier`) and, alongside it, `mcpOAuth` (other MCP servers' tokens).
   `~/.claude/.credentials.json` is only a fallback when the Keychain write fails.
2. `~/.claude.json` holds `oauthAccount` (email, org, account UUID): identity metadata,
   not a credential. `ClaudeCodeAccountDetector` already reads it.
3. An account idle for ~17 hours refreshed silently. Every refresh **rotates** the
   refresh token; the access token lives ~8 hours.
4. `refreshTokenExpiresAt` does **not** move on refresh. It is a fixed deadline set by
   the grant.
5. A running `claude` process re-reads the Keychain (30-second read cache). Swapping a
   valid credential of another account into the entry mid-session made the session
   continue on that account, refresh it, and write the rotated token back into the entry.
6. Swapping in an invalid credential made the session fail with `OAuth session expired
   and could not be refreshed`, and Claude Code then **blanked** the entry
   (`accessToken`/`refreshToken` empty, `expiresAt` 0).

Not verified: a session currently blocked by a usage limit (HTTP 429). Fact 5 implies
its next request after the cache window uses the swapped token.

## Risks the design must handle

- **Stale vault copy.** The active account's token keeps rotating inside the Keychain
  entry. Writing an older copy back kills that account (fact 6).
- **Refresh during a switch.** If a session refreshes account A between the app saving
  A and writing B, A's newest token is lost.
- **Two holders of one account.** If the same account is also used through another
  config directory (for example a `claude-backend` alias), both copies share one
  rotating refresh-token chain; whichever refreshes second dies. Documented as a user
  rule, not handled in code.

## Components

All four are protocols with a real implementation and an in-memory fake.

All Keychain access goes through `/usr/bin/security`, the tool Claude Code itself uses:
the entry's access list trusts it, so the app reads and updates the entry without an
access prompt (a `SecItem` call from the app would prompt). Writes pass hex data
(`-X`) on the stdin of `security -i` when the command line fits in 4032 characters;
longer payloads go in argv instead, because `security -i` truncates lines near 4096
bytes and would overwrite the item with a prefix. This is Claude Code's own rule for the
same entry (2.1.294), whose live payload already exceeds the limit.
`security -w` prints non-ASCII data as hex; reads decode it.

1. **`ClaudeCodeKeychain`**: read and write the `Claude Code-credentials` entry.
   Writing replaces only the `claudeAiOauth` key and preserves every other key
   (`mcpOAuth` must survive a switch).
2. **`CredentialVault`**: the app's own store, one Keychain item per account (service
   `ClaudeDashboard.cc-vault`, account = `Account.id`). Each item holds the account's
   `claudeAiOauth` object and its `oauthAccount` object.
3. **`ClaudeConfigAccountWriter`**: replaces only the `oauthAccount` key of
   `~/.claude.json`, writing a temp file in the same directory and renaming it over the
   original. Extends the reading side of `ClaudeCodeAccountDetector`.
4. **`ClaudeCodeSwitcher`**: orchestrates capture and switch. Owned by
   `DashboardViewModel`, injected so tests replace it.

## Data flow

### Capture (every `refreshAll`)

Runs next to the existing `activeClaudeCodeEmail = ccDetector.activeEmail()`.

1. Read the email in `~/.claude.json`; find the `Account` whose `email` matches,
   case-insensitively. No match: stop.
2. Read `claudeAiOauth` from the Keychain entry. If `refreshToken` is empty (blanked by
   Claude Code, fact 6): stop, and mark the account "needs `/login`".
3. If it differs from the vault copy, write it to the vault with the current
   `oauthAccount`.

A user therefore runs `/login` once per account; the next refresh captures it.

### Switch to account B (A active)

1. Refuse if the vault has no copy of B, or B's `refreshTokenExpiresAt` has passed.
   Message: "Run /login once for B".
2. If the email in `~/.claude.json` belongs to no dashboard account while the entry
   holds a live credential, refuse: switching would discard that account's refresh
   token. Message: "Claude Code is signed in as <email>, which is not in the
   dashboard. Add it first, or its login would be lost."
   If A's access token is inside the refresh window (from 1 minute past expiry to 5
   minutes before it), a running session may be refreshing it: poll every 3 seconds,
   up to 30 seconds, until `expiresAt` moves, then continue. On timeout continue too:
   a token further past expiry has no session refreshing it (an idle account), and
   failing would make such an account impossible to switch away from.
   If `~/.claude.json` names no account at all (no `oauthAccount`, or no file) while the
   entry holds a live credential, refuse ("Run /login ... or its login would be lost"),
   **unless** some dashboard account's vault copy equals that credential exactly: then the
   login is already saved and overwriting it loses nothing. That case is the leftover of a
   switch that wrote step 4 but not step 5 (see the missing-file note below).
3. Capture A (the capture steps above, run now).
4. Write B's `claudeAiOauth` into the Keychain entry, preserving other keys.
5. Write B's `oauthAccount` into `~/.claude.json`. If the file does not exist (a profile
   folder Claude Code never ran in), create it holding only `oauthAccount` (mode 0600,
   created with `RENAME_EXCL` so a file Claude Code created meanwhile is never replaced).
   Verified 2026-12-15 with Claude Code: such a file is accepted, `claude auth status` reports
   the account, and Claude Code adds its own keys on first run. A file that exists but is not
   a JSON object is still refused and left untouched.
6. Read both back to verify, update the active badge, and show "Switched to B. Running
   sessions pick it up within ~30 s."

## Error handling

- Step 4 fails: nothing has changed; report the error, A stays active.
- Step 5 fails: write A's `claudeAiOauth` back into the Keychain entry (rollback), then
  report. Token and identity never disagree. When the entry was empty before step 4 there is
  nothing to restore: the entry keeps B's credential (already in B's vault copy), and the
  next switch proceeds by the vault-copy exception in step 2.
- History: before 2026-12-15 step 5 refused a missing `.claude.json`. A new profile's first
  switch then failed with `rollbackFailed`, and every later one with `activeAccountUnknown`
  ("Claude Code is signed in to an account that ... does not name").
- Step 6 verification fails: report it; do not retry automatically.
- `~/.claude.json` is also written by running Claude Code processes. The
  read-modify-rename window is kept short; losing one concurrent Claude Code write is a
  known, accepted risk.
- Every switch attempt (from, to, outcome) is logged with the codebase's existing
  `print("[ClaudeCodeSwitcher] ...")` diagnostic convention, never including token
  values. The Command Log is not used: its schema models process runs (exit code,
  timeout), not switches.

## UI

- `AccountCard` and `AccountPane` gain a **Switch** button. It is hidden on the account
  that is already active (the existing badge marks it).
- When the vault has a usable copy, a tap swaps the credential in: one click, no login. It
  is disabled only while a switch runs.
- When the vault has no copy or the copy is past `refreshTokenExpiresAt` (~30 days), a tap
  opens that account's **browser profile** on Claude's consent page (see First login), then
  switches once the login lands. A "Finish signing in" alert with Cancel shows meanwhile.
- `needsLogin` (active account whose credential Claude Code blanked) keeps the "Run /login"
  message: the switcher's `store` writes the vault, not the active slot, so only a real
  `/login` in Claude Code restores it.
- The four intentional `AccountCard` gauge details stay unchanged.

## First login (the once-per-~30-days cost)

Switching uses a stored **refresh token**, which the token endpoint renews without any
browser — so a captured account switches with no login for ~30 days. The browser gate
(`session_stale_for_elevated_grant` / 24 h freshness) applies **only to issuing the first
grant**, never to refreshing an existing one. So the only login needed is the first per
account per grant lifetime.

- **How it is done.** A Switch on an uncaptured/expired account opens the account's exact
  browser profile (`BrowserProfileOpener`) on Claude's own OAuth consent page, with a
  loopback redirect caught by `OAuthCallbackListener`. Opening the **specific profile** means
  the consent runs under the right claude.ai session, so the minted login is unambiguously
  that account's — unlike a shared default browser, which could grant the wrong account. The
  user completes whatever sign-in Claude asks for (email magic link / SSO) in that tab; the
  code returns to the listener, `ClaudeCodeOAuthClient` exchanges it for the credential, the
  email is verified against the account, and `ClaudeCodeSwitcher.store` saves it to the vault
  before the switch. `ClaudeCodeLoginProvisioner` orchestrates this.
- **Why not mint it silently.** An earlier build asked claude.ai for the grant directly with
  the account's `sessionKey` (`ClaudeAIGrantClient`), and another handed off to
  `claude auth login` in a terminal. The silent path was dropped (undocumented
  `/v1/oauth/{org}/authorize`, and it only worked within ~24 h of a browser login anyway);
  the terminal path was dropped because it uses the default browser, so it cannot target the
  per-account profile. See git history for both.
- **The ~30-day ceiling is Anthropic's, verified.** `refreshTokenExpiresAt` is a fixed
  absolute deadline. A live refresh (2026-10-09) showed the token endpoint returns
  `refresh_token_expires_in` as *seconds remaining to that fixed deadline*, so `now +
  that` yields the same timestamp before and after — refreshing renews the access token and
  rotates the refresh token but never extends the deadline. After it passes, one more browser
  login. `claude setup-token` exists but issues an API key (different billing), not used.

## Testing

- Unit tests in `ClaudeDashboardTests` drive the switcher's components through fakes and a
  temp `~/.claude.json`: `mcpOAuth` preserved; no capture from a blanked entry; wait
  then proceed when the token is near expiry; rollback when the config write fails;
  refusal for a missing or expired vault copy; case-insensitive email match. The first-login
  flow is tested through fakes: a fake `OAuthCallbackListening` + token exchanger prove a
  Switch on an uncaptured account opens the right profile, exchanges the callback code, and
  rejects a minted login whose email does not match.
- The test host is the real app and runs `refreshAll` at startup. Under XCTest the
  real Keychain-backed components must be replaced by no-ops, the way `AppDefaults`
  diverts defaults. A test proves the real Keychain is not touched.
- Manual check after build: repeat spike test 3 through the button. A running `claude`
  session moves to the other account, and both accounts still work afterwards.

## Out of scope

- Linux and Windows (`.credentials.json`); a `contract/` section can follow when a port
  needs it.
- Config directories other than `~/.claude`.
- The app refreshing idle accounts itself.
- Detecting the same account in another config directory.
