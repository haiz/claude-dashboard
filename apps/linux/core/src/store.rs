//! Accounts JSON persistence, at-rest session-key encryption, and the
//! usage-log SQLite time series.
//!
//! Mirrors three macOS sources:
//! - `apps/macos/ClaudeDashboard/Services/AccountStore.swift` (accounts
//!   JSON persistence — see `contract/account-schema.md` for the wire
//!   shape, which lives entirely in `crate::model::Account`'s serde derive;
//!   this module only owns *where* the JSON lives and *when* it's absent).
//! - `apps/macos/Shared/CryptoService.swift` (at-rest session-key
//!   encryption — platform detail, not contract; see "Linux-local at-rest
//!   scheme" below).
//! - `apps/macos/ClaudeDashboard/Services/UsageLogStore.swift` (usage-log
//!   SQLite time series — see `contract/usage-log.md` for the exact schema,
//!   column semantics, and the three-condition compression check this
//!   module reproduces verbatim).

use std::collections::HashMap;
use std::env;
use std::fs;
use std::io::Write;
#[cfg(unix)]
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[cfg(unix)]
use aes_gcm::aead::{Aead, AeadCore, KeyInit, OsRng};
#[cfg(unix)]
use aes_gcm::{Aes256Gcm, Key, Nonce};
use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine as _;
#[cfg(unix)]
use hkdf::Hkdf;
use rusqlite::{params, Connection, OptionalExtension};
#[cfg(unix)]
use sha2::Sha256;

use crate::model::{Account, StoredAccounts};

/// Errors from accounts JSON I/O or usage-log SQLite operations.
#[derive(Debug)]
pub enum StoreError {
    Io(std::io::Error),
    Json(serde_json::Error),
    Sqlite(rusqlite::Error),
}

impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StoreError::Io(e) => write!(f, "I/O error: {e}"),
            StoreError::Json(e) => write!(f, "JSON error: {e}"),
            StoreError::Sqlite(e) => write!(f, "SQLite error: {e}"),
        }
    }
}

impl std::error::Error for StoreError {}

impl From<std::io::Error> for StoreError {
    fn from(e: std::io::Error) -> Self {
        StoreError::Io(e)
    }
}

impl From<serde_json::Error> for StoreError {
    fn from(e: serde_json::Error) -> Self {
        StoreError::Json(e)
    }
}

impl From<rusqlite::Error> for StoreError {
    fn from(e: rusqlite::Error) -> Self {
        StoreError::Sqlite(e)
    }
}

// ---------------------------------------------------------------------
// Accounts JSON
// ---------------------------------------------------------------------

#[cfg(unix)]
fn home_dir() -> PathBuf {
    env::var("HOME").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from("."))
}

#[cfg(unix)]
fn xdg_dir(var: &str, fallback: &[&str]) -> PathBuf {
    match env::var(var) {
        Ok(v) if !v.is_empty() => PathBuf::from(v),
        _ => {
            let mut p = home_dir();
            for part in fallback {
                p.push(part);
            }
            p
        }
    }
}

/// Roaming per-user config dir: `$XDG_CONFIG_HOME` (or `~/.config`) on Unix,
/// `%APPDATA%` on Windows.
#[cfg(unix)]
fn config_dir() -> PathBuf {
    xdg_dir("XDG_CONFIG_HOME", &[".config"])
}

/// Machine-local per-user data dir: `$XDG_DATA_HOME` (or `~/.local/share`) on
/// Unix, `%LOCALAPPDATA%` on Windows.
#[cfg(unix)]
fn data_dir() -> PathBuf {
    xdg_dir("XDG_DATA_HOME", &[".local", "share"])
}

#[cfg(windows)]
fn config_dir() -> PathBuf {
    known_dir("APPDATA")
}

#[cfg(windows)]
fn data_dir() -> PathBuf {
    known_dir("LOCALAPPDATA")
}

/// Windows always sets both variables for an interactive user; the `.`
/// fallback only keeps a broken environment from panicking.
#[cfg(windows)]
fn known_dir(var: &str) -> PathBuf {
    match env::var(var) {
        Ok(v) if !v.is_empty() => PathBuf::from(v),
        _ => PathBuf::from("."),
    }
}

/// `<config dir>/claude-dashboard/accounts.json`.
pub fn accounts_path() -> PathBuf {
    config_dir().join("claude-dashboard").join("accounts.json")
}

/// `<data dir>/claude-dashboard/usage_logs.db`.
pub fn usage_log_path() -> PathBuf {
    data_dir().join("claude-dashboard").join("usage_logs.db")
}

/// `<data dir>/claude-dashboard/ping_logs.db`, beside the usage log.
pub fn ping_log_path() -> PathBuf {
    usage_log_path().with_file_name("ping_logs.db")
}

/// `<data dir>/claude-dashboard/auto_switch_logs.db`, beside the usage log.
pub fn auto_switch_log_path() -> PathBuf {
    usage_log_path().with_file_name("auto_switch_logs.db")
}

/// `<data dir>/claude-dashboard/ratio_logs.db`, beside the usage log.
pub fn ratio_log_path() -> PathBuf {
    usage_log_path().with_file_name("ratio_logs.db")
}

/// Loads the accounts array. A missing file is not an error — it means no
/// accounts have been saved yet, so this returns an empty `Vec`. A record this
/// build cannot read is left out; `save_accounts` puts it back.
pub fn load_accounts() -> Result<Vec<Account>, StoreError> {
    let path = accounts_path();
    match fs::read_to_string(&path) {
        Ok(contents) => Ok(Account::from_json(&contents)?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e.into()),
    }
}

/// The load a writer needs (`contract/account-schema.md`'s "An unreadable
/// store is not an empty store"). Three outcomes, not two: accounts, an
/// absent store, or bytes that will not parse — and the third is moved aside
/// before the caller writes, with the returned path saying where it went so
/// the caller can tell the user.
///
/// An I/O failure is deliberately *not* quarantined: an unreadable directory
/// or a permission error can leave a perfectly good store on disk, which
/// moving it would not fix, so that stays an error and the caller writes
/// nothing.
///
/// Read-only commands keep using `load_accounts`: moving the store aside is a
/// write, and they have nothing to protect by doing it.
pub fn load_accounts_for_write() -> Result<(Vec<Account>, Option<PathBuf>), StoreError> {
    match load_accounts() {
        Ok(accounts) => Ok((accounts, None)),
        // A parse failure is the one case moving the bytes aside fixes: they
        // are there, they are unusable, and the caller is about to write over
        // them. Every other error stays an error.
        Err(StoreError::Json(_)) => Ok((Vec::new(), Some(quarantine_unreadable_store()?))),
        Err(e) => Err(e),
    }
}

/// Moves the unreadable store aside and says where it went. The timestamp is
/// what keeps a second failure from overwriting the copy the first one kept.
/// After this the store is absent rather than corrupt, which is what makes
/// the caller's write safe.
fn quarantine_unreadable_store() -> Result<PathBuf, StoreError> {
    let path = accounts_path();
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let kept = path.with_extension(format!("json.unreadable.{stamp}"));
    fs::rename(&path, &kept)?;
    Ok(kept)
}

/// Test-only torn-write seam: with `CLAUDE_DASHBOARD_STORE_FAULT` set to one
/// of the point names below, a save fails there. Both points exist in any
/// implementation shape, which is what lets the tests measure the *property*
/// in `contract/account-schema.md`'s "Store writes replace, never rewrite in
/// place" rather than the mechanism:
///
/// - `after_open` — a file to hold the new bytes exists, nothing written yet.
///   An in-place rewrite has truncated the store itself by now, so this is
///   where "died mid-save" costs every account rather than the last change.
/// - `after_write` — the new bytes are all on disk, the save is not published.
///   An in-place rewrite has already served them to any reader.
///
/// Compiled out of the shipped binary. Callers in tests hold `env_lock()`,
/// because this is process-global state exactly like `XDG_CONFIG_HOME`.
#[cfg(test)]
fn fail_if_fault_injected(point: &str) -> Result<(), StoreError> {
    match env::var("CLAUDE_DASHBOARD_STORE_FAULT") {
        Ok(want) if want == point => {
            Err(std::io::Error::other(format!("injected store fault: {point}")).into())
        }
        _ => Ok(()),
    }
}

/// Saves the accounts array, creating the parent directory if needed. The
/// wire encoding is `Account`'s own serde derive (Task 2) — this function
/// only owns the file path, directory creation, the store's file mode
/// (`contract/account-schema.md`'s "Store file permissions": the store
/// carries `sessionKey`, whose at-rest key is derived from world-readable
/// `/etc/machine-id`, so the mode is the only thing separating two local
/// users), and how the new bytes reach that path ("Store writes replace,
/// never rewrite in place").
pub fn save_accounts(accounts: &[Account]) -> Result<(), StoreError> {
    let path = accounts_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
        // The leaf `claude-dashboard` directory only. `create_dir_all` goes
        // by the umask (0755 under the usual 022), while `$XDG_CONFIG_HOME`
        // itself holds the user's wider configuration and is not ours to
        // narrow. On Windows the file mode has no meaning and `%APPDATA%` is
        // already per-user by ACL, so this step is Unix-only.
        #[cfg(unix)]
        fs::set_permissions(parent, fs::Permissions::from_mode(0o700))?;
    }
    // The records this build cannot read, taken from the bytes about to be
    // replaced. A store that cannot be read at all fails the save: it may hold
    // accounts. One that is not an array was moved aside by the caller's load.
    let kept = match fs::read(&path) {
        Ok(bytes) => StoredAccounts::from_json(&bytes).map(|s| s.unreadable).unwrap_or_default(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(e) => return Err(e.into()),
    };
    let json = Account::to_json_array(accounts, &kept)?;

    // Publish by replacement rather than by rewriting the destination: the
    // bytes go to a sibling temp file that `rename` then swaps in as one
    // step. A sibling and not `$TMPDIR`, because `rename` is atomic only
    // within one filesystem. Pid and nanoseconds in the name so that two
    // concurrent writers never share a temp file and a temp left behind by a
    // hard-killed process can never block a later save; `create_new` below
    // then makes the file provably ours, which is what lets the destination
    // inherit its `0600`. Which of two concurrent writers wins the final
    // `rename` is unchanged by any of this — last writer, as before.
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0);
    let tmp = path.with_extension(format!("json.{}.{unique}.tmp", std::process::id()));
    write_and_publish(&tmp, &path, json.as_bytes()).inspect_err(|_| {
        // Best effort: the save has already failed, and a surviving temp file
        // would be exactly the litter this scheme exists to avoid.
        let _ = fs::remove_file(&tmp);
    })
}

/// The write half of `save_accounts`, split out so that a failure anywhere in
/// it leaves the caller a single temp path to clean up.
fn write_and_publish(tmp: &Path, path: &Path, bytes: &[u8]) -> Result<(), StoreError> {
    // Mode at creation, so the new store never exists world-readable, not
    // even for the moment between the write and a chmod. `rename` carries
    // this mode onto the destination, which is also what repairs a `0644`
    // store left by a version predating the rule — no separate chmod step.
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    // Mode at creation on Unix, so the new store never exists world-readable,
    // not even between the write and a chmod; `rename` then carries this mode
    // onto the destination. Windows has no file mode and `%APPDATA%` is
    // per-user by ACL.
    #[cfg(unix)]
    options.mode(0o600);
    let mut file = options.open(tmp)?;
    #[cfg(test)]
    {
        fail_if_fault_injected("after_open")?;
    }
    file.write_all(bytes)?;
    // Durability, not atomicity: without this, a power loss just after the
    // rename can publish a file whose bytes never reached the disk — the same
    // "lost every account" outcome by another route. The directory is
    // deliberately left unsynced; see the contract section for why.
    file.sync_all()?;
    // Close the handle before the rename: Windows will not reliably rename a
    // file this process still holds open. On Unix the drop is harmless.
    drop(file);
    #[cfg(test)]
    {
        fail_if_fault_injected("after_write")?;
    }
    fs::rename(tmp, path)?;
    Ok(())
}

/// Held for the whole read-modify-write of `accounts.json`. Two processes
/// write the store on Windows (the app and its native-messaging bridge);
/// without this, each can load, change and save, and the second save drops
/// the first's change. Released when dropped. On Unix it is equally valid and
/// used wherever two writers might race.
pub struct StoreLock {
    _file: fs::File,
}

/// Blocks until this process holds the exclusive lock on
/// `accounts.json.lock`, a sibling of the store. A separate lock file, because
/// the store itself is replaced by `rename` on every save, which would drop a
/// lock held on the store inode.
pub fn lock_store() -> Result<StoreLock, StoreError> {
    let path = accounts_path().with_extension("json.lock");
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&path)?;
    // `File::lock` is an advisory exclusive lock: `flock` on Unix,
    // `LockFileEx` on Windows. Blocks until granted; released on drop/close.
    file.lock()?;
    Ok(StoreLock { _file: file })
}

// ---------------------------------------------------------------------
// At-rest session-key encryption — Linux-local scheme
// ---------------------------------------------------------------------
//
// macOS's `CryptoService` (`apps/macos/Shared/CryptoService.swift`) derives
// its AES-GCM key via HKDF-SHA256 seeded from the machine's
// `IOPlatformUUID`, an IOKit-only identifier with no Linux equivalent (see
// `contract/account-schema.md`'s "sessionKey is not portable" section,
// which explicitly defers this choice to each platform port).
//
// This is the Linux analogue, not a byte-compatible reimplementation:
// - Key material: HKDF-SHA256 over the contents of `/etc/machine-id`
//   (falling back to `/var/lib/dbus/machine-id`, the same value on systems
//   that symlink the two, and finally to a fixed constant on a system with
//   neither — e.g. a minimal container — so encryption never panics, it
//   just stops being host-bound in that degenerate case).
// - Sealed box layout: 12-byte GCM nonce prepended to ciphertext+tag,
//   base64-encoded as one string — the AES-GCM "combined representation"
//   CryptoKit also uses, but produced by different key material and a
//   different concrete implementation, so a value encrypted by one
//   platform's scheme cannot be decrypted by the other's. That is
//   intentional: `sessionKey` was never a portable value (see the contract
//   note above) and this port does not need to make it one.

#[cfg(unix)]
const HKDF_SALT: &[u8] = b"com.claude-dashboard.v1";

#[cfg(unix)]
fn machine_id_bytes() -> Vec<u8> {
    for path in ["/etc/machine-id", "/var/lib/dbus/machine-id"] {
        if let Ok(s) = fs::read_to_string(path) {
            let trimmed = s.trim();
            if !trimmed.is_empty() {
                return trimmed.as_bytes().to_vec();
            }
        }
    }
    // No machine id readable (e.g. a minimal container). Encryption still
    // works, it just isn't bound to this specific host.
    b"claude-dashboard-linux-fallback-machine-id".to_vec()
}

#[cfg(unix)]
fn derive_key() -> [u8; 32] {
    let ikm = machine_id_bytes();
    let hk = Hkdf::<Sha256>::new(Some(HKDF_SALT), &ikm);
    let mut okm = [0u8; 32];
    hk.expand(&[], &mut okm)
        .expect("32 bytes is a valid HKDF-SHA256 output length");
    okm
}

/// Seals `plain` with AES-256-GCM, keyed by [`derive_key`], and returns
/// `base64(nonce || ciphertext || tag)`.
#[cfg(unix)]
pub fn encrypt_session_key(plain: &str) -> String {
    let key_bytes = derive_key();
    let key = Key::<Aes256Gcm>::from_slice(&key_bytes);
    let cipher = Aes256Gcm::new(key);
    let nonce = Aes256Gcm::generate_nonce(&mut OsRng);
    let ciphertext = cipher
        .encrypt(&nonce, plain.as_bytes())
        .expect("AES-GCM encryption with a freshly generated nonce does not fail");

    let mut combined = Vec::with_capacity(nonce.len() + ciphertext.len());
    combined.extend_from_slice(&nonce);
    combined.extend_from_slice(&ciphertext);
    BASE64.encode(combined)
}

/// Reverses [`encrypt_session_key`]. Returns `None` on any malformed input
/// or decryption failure (wrong host, corrupted value, truncated data) —
/// there is no partial result to salvage.
#[cfg(unix)]
pub fn decrypt_session_key(cipher_b64: &str) -> Option<String> {
    let combined = BASE64.decode(cipher_b64).ok()?;
    if combined.len() < 12 {
        return None;
    }
    let (nonce_bytes, ciphertext) = combined.split_at(12);

    let key_bytes = derive_key();
    let key = Key::<Aes256Gcm>::from_slice(&key_bytes);
    let cipher = Aes256Gcm::new(key);
    let nonce = Nonce::from_slice(nonce_bytes);

    let plaintext = cipher.decrypt(nonce, ciphertext).ok()?;
    String::from_utf8(plaintext).ok()
}

// ---------------------------------------------------------------------
// At-rest session-key encryption — Windows scheme (DPAPI)
// ---------------------------------------------------------------------
//
// DPAPI, current-user scope: only this Windows user on this machine can open
// the value. Same wire shape as the Unix scheme (one base64 string), not the
// same bytes — `sessionKey` was never portable between machines or platforms.

/// Seals `plain` with DPAPI (current user) and returns `base64(blob)`.
#[cfg(windows)]
pub fn encrypt_session_key(plain: &str) -> String {
    let sealed = crate::userprotect::protect(plain.as_bytes())
        .expect("DPAPI CryptProtectData does not fail for the logged-in user");
    BASE64.encode(sealed)
}

/// Reverses [`encrypt_session_key`]. `None` on malformed base64 or any DPAPI
/// failure (another user's blob, corrupted or truncated data).
#[cfg(windows)]
pub fn decrypt_session_key(cipher_b64: &str) -> Option<String> {
    let sealed = BASE64.decode(cipher_b64).ok()?;
    String::from_utf8(crate::userprotect::unprotect(&sealed)?).ok()
}

// ---------------------------------------------------------------------
// Usage log — SQLite time series with compression
// ---------------------------------------------------------------------

const SCHEMA_SQL: &str = "
    CREATE TABLE IF NOT EXISTS accounts_map (
        aid INTEGER PRIMARY KEY AUTOINCREMENT,
        account_id TEXT NOT NULL UNIQUE
    );
    CREATE TABLE IF NOT EXISTS usage_logs (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        aid INTEGER NOT NULL,
        w INTEGER NOT NULL,
        rat INTEGER NOT NULL,
        t INTEGER NOT NULL,
        u INTEGER NOT NULL,
        lim INTEGER DEFAULT 0
    );
    CREATE INDEX IF NOT EXISTS idx_logs_lookup ON usage_logs(aid, w, rat, t);
";

/// A local time-series log of polled usage percentages. See
/// `contract/usage-log.md` for the schema and compression policy this type
/// reproduces exactly; the SQLite file layout itself is not contract.
pub struct UsageLogStore {
    conn: Connection,
    /// Caches `account_id -> aid` lookups/inserts against `accounts_map`
    /// within this store's lifetime, avoiding a round trip on every
    /// `record_at` call for the common case of repeatedly logging the same
    /// account.
    aid_cache: HashMap<String, i64>,
}

/// One chart sample: Unix-seconds time and utilization in percent
/// (`u / 100`, the inverse of the `round(utilization * 100)` stored form).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SeriesPoint {
    pub t_unix: f64,
    pub utilization: f64,
    /// The `rat` column (Unix seconds): when this window was due to reset.
    pub resets_at_unix: f64,
    /// The `lim` column: the API reported this window as limited.
    pub is_limited: bool,
}

/// One reset cycle of a window (see [`UsageLogStore::reset_cycles`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResetCycle {
    pub resets_at_unix: f64,
    pub first_unix: f64,
    pub last_unix: f64,
    pub peak: f64,
    pub points: usize,
}

impl UsageLogStore {
    /// Opens an in-memory database — for tests only (a fresh, empty store
    /// with no on-disk footprint).
    pub fn open_in_memory() -> Result<Self, StoreError> {
        let conn = Connection::open_in_memory()?;
        Self::from_connection(conn)
    }

    /// Opens (creating if needed) the real on-disk database at
    /// [`usage_log_path`].
    pub fn open() -> Result<Self, StoreError> {
        let path = usage_log_path();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path)?;
        Self::from_connection(conn)
    }

    fn from_connection(conn: Connection) -> Result<Self, StoreError> {
        conn.execute_batch(SCHEMA_SQL)?;
        Ok(Self { conn, aid_cache: HashMap::new() })
    }

    /// Looks up `account_id`'s `aid` in `accounts_map`, inserting a new row
    /// if none exists yet. Mirrors `resolveAccountId`
    /// (`UsageLogStore.swift:278-290`). Returns `None` only if the
    /// underlying SQLite operations fail, which `record_at` treats as "skip
    /// this poll" — the same silent-failure behaviour as the Swift source's
    /// `guard let aid = resolveAccountId(accountId) else { return }`.
    fn resolve_aid(&mut self, account_id: &str) -> Option<i64> {
        if let Some(&aid) = self.aid_cache.get(account_id) {
            return Some(aid);
        }
        let existing: Option<i64> = self
            .conn
            .query_row(
                "SELECT aid FROM accounts_map WHERE account_id = ?1",
                params![account_id],
                |row| row.get(0),
            )
            .optional()
            .ok()?;
        let aid = match existing {
            Some(aid) => aid,
            None => {
                self.conn
                    .execute("INSERT INTO accounts_map (account_id) VALUES (?1)", params![account_id])
                    .ok()?;
                self.conn.last_insert_rowid()
            }
        };
        self.aid_cache.insert(account_id.to_string(), aid);
        Some(aid)
    }

    /// The two most recent existing rows for the exact `(aid, w, rat)`
    /// triple, ordered by `t DESC` (most recent first) — the compression
    /// check's input.
    fn recent_two(&self, aid: i64, w: i64, rat: i64) -> rusqlite::Result<Vec<(i64, i64)>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, u FROM usage_logs WHERE aid = ?1 AND w = ?2 AND rat = ?3 \
             ORDER BY t DESC LIMIT 2",
        )?;
        let rows = stmt
            .query_map(params![aid, w, rat], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect();
        rows
    }

    /// `applyCompression` (`UsageLogStore.swift:248-274` /
    /// `contract/usage-log.md` "Compression policy"), applied before every
    /// insert. The exact three-condition check, scoped to `(aid, w, rat)`:
    /// if at least 2 rows exist, their `u` values are equal to each other,
    /// AND that shared value equals the incoming `u`, delete the
    /// more-recent of the two existing rows (it becomes the run's middle
    /// entry once the new row lands, and middle entries of a plateau don't
    /// survive). A SQLite failure here is swallowed — same effect as the
    /// Swift `guard ... else { return }` chain: no compression happens, the
    /// insert proceeds normally.
    fn apply_compression(&mut self, aid: i64, w: i64, rat: i64, u: i64) {
        let Ok(recent) = self.recent_two(aid, w, rat) else { return };
        if recent.len() >= 2 && recent[0].1 == recent[1].1 && recent[0].1 == u {
            let _ = self.conn.execute("DELETE FROM usage_logs WHERE id = ?1", params![recent[0].0]);
        }
    }

    /// Records one poll, using the current wall-clock time as `t`. See
    /// [`Self::record_at`] for the full column semantics.
    pub fn record(&mut self, account_id: &str, window: i64, resets_at: f64, utilization: f64, is_limited: bool) {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs_f64())
            .unwrap_or(0.0);
        self.record_at(account_id, window, resets_at, utilization, is_limited, now);
    }

    /// Records one poll with an injectable `now` (Unix seconds, fractional)
    /// so tests can control `t` precisely. Column semantics
    /// (`contract/usage-log.md`):
    /// - `rat` = `resets_at as i64` — truncated toward zero.
    /// - `t` = `now as i64` — truncated toward zero.
    /// - `u` = `(utilization * 100.0).round() as i64` — **rounded**,
    ///   round-half-away-from-zero (Rust's `f64::round`, matching Swift's
    ///   `round()`), not truncated.
    /// - `lim` = `1` if `is_limited` else `0`.
    ///
    /// Compression (see [`Self::apply_compression`]) runs before the insert,
    /// exactly as in the Swift source. Any SQLite failure — resolving the
    /// account's `aid`, or the insert itself — causes this poll to be
    /// silently skipped, mirroring the Swift source's guard-and-return
    /// error handling rather than propagating a `Result` callers would have
    /// to decide how to react to for what is, in both apps, a best-effort
    /// background log.
    pub fn record_at(
        &mut self,
        account_id: &str,
        window: i64,
        resets_at: f64,
        utilization: f64,
        is_limited: bool,
        now: f64,
    ) {
        let Some(aid) = self.resolve_aid(account_id) else { return };
        let rat = resets_at as i64;
        let t = now as i64;
        let u = (utilization * 100.0).round() as i64;
        let lim: i64 = if is_limited { 1 } else { 0 };

        self.apply_compression(aid, window, rat, u);

        let _ = self.conn.execute(
            "INSERT INTO usage_logs (aid, w, rat, t, u, lim) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![aid, window, rat, t, u, lim],
        );
    }

    /// Runs `f`'s records as one transaction (one disk sync, not one each). For bulk writes.
    pub fn batch(&mut self, f: impl FnOnce(&mut Self)) {
        let _ = self.conn.execute_batch("BEGIN");
        f(self);
        let _ = self.conn.execute_batch("COMMIT");
    }

    /// Deletes every row logged before `cutoff_unix` (macOS `deleteOlderThan`, run at
    /// launch with now - 90 days). Best-effort: a SQLite failure deletes nothing.
    pub fn delete_older_than(&mut self, cutoff_unix: f64) {
        let _ = self.conn.execute("DELETE FROM usage_logs WHERE t < ?1", params![cutoff_unix as i64]);
    }

    /// Test helper: total row count in `usage_logs` for `account_id` in
    /// `window`, across all `rat` values. Returns `0` if the account has no
    /// mapped `aid` yet or the query fails.
    pub fn count(&self, account_id: &str, window: i64) -> i64 {
        self.conn
            .query_row(
                "SELECT COUNT(*) FROM usage_logs l JOIN accounts_map m ON m.aid = l.aid \
                 WHERE m.account_id = ?1 AND l.w = ?2",
                params![account_id, window],
                |row| row.get(0),
            )
            .unwrap_or(0)
    }

    /// Test helper: the stored `u` (raw, still `* 100`) of the most
    /// recently recorded row for `account_id` in `window`. Returns `0` if
    /// no such row exists.
    pub fn raw_u(&self, account_id: &str, window: i64) -> i64 {
        self.conn
            .query_row(
                "SELECT l.u FROM usage_logs l JOIN accounts_map m ON m.aid = l.aid \
                 WHERE m.account_id = ?1 AND l.w = ?2 ORDER BY l.t DESC, l.id DESC LIMIT 1",
                params![account_id, window],
                |row| row.get(0),
            )
            .unwrap_or(0)
    }

    /// Points for one account + window within `[from_unix, to_unix]`
    /// (inclusive, truncated toward zero like `record_at`'s `t`), ascending
    /// by `t`. Read-only; any query error yields an empty vec.
    pub fn series(&self, account_id: &str, window: i64, from_unix: f64, to_unix: f64) -> Vec<SeriesPoint> {
        let run = || -> rusqlite::Result<Vec<SeriesPoint>> {
            let mut stmt = self.conn.prepare(
                "SELECT l.t, l.u, l.lim, l.rat FROM usage_logs l JOIN accounts_map m ON m.aid = l.aid \
                 WHERE m.account_id = ?1 AND l.w = ?2 AND l.t BETWEEN ?3 AND ?4 \
                 ORDER BY l.t ASC, l.id ASC",
            )?;
            let rows = stmt.query_map(params![account_id, window, from_unix as i64, to_unix as i64], |row| {
                Ok(SeriesPoint { t_unix: row.get::<_, i64>(0)? as f64, utilization: row.get::<_, i64>(1)? as f64 / 100.0, is_limited: row.get::<_, i64>(2)? != 0, resets_at_unix: row.get::<_, i64>(3)? as f64 })
            })?;
            rows.collect()
        };
        run().unwrap_or_default()
    }

    /// The newest `limit` rows before `before_unix`, oldest first (macOS `logsBefore`).
    pub fn series_before(&self, account_id: &str, window: i64, before_unix: f64, limit: usize) -> Vec<SeriesPoint> {
        let run = || -> rusqlite::Result<Vec<SeriesPoint>> {
            let mut stmt = self.conn.prepare(
                "SELECT l.t, l.u, l.lim, l.rat FROM usage_logs l JOIN accounts_map m ON m.aid = l.aid \
                 WHERE m.account_id = ?1 AND l.w = ?2 AND l.t < ?3 ORDER BY l.t DESC, l.id DESC LIMIT ?4",
            )?;
            let rows = stmt.query_map(params![account_id, window, before_unix as i64, limit as i64], |row| {
                Ok(SeriesPoint { t_unix: row.get::<_, i64>(0)? as f64, utilization: row.get::<_, i64>(1)? as f64 / 100.0, is_limited: row.get::<_, i64>(2)? != 0, resets_at_unix: row.get::<_, i64>(3)? as f64 })
            })?;
            rows.collect()
        };
        let mut rows = run().unwrap_or_default();
        rows.reverse();
        rows
    }

    /// Like [`Self::series`] but for every account, grouped by `account_id`
    /// (for the Overview chart).
    pub fn series_all(&self, window: i64, from_unix: f64, to_unix: f64) -> HashMap<String, Vec<SeriesPoint>> {
        let run = || -> rusqlite::Result<HashMap<String, Vec<SeriesPoint>>> {
            let mut stmt = self.conn.prepare(
                "SELECT m.account_id, l.t, l.u, l.lim, l.rat FROM usage_logs l JOIN accounts_map m ON m.aid = l.aid \
                 WHERE l.w = ?1 AND l.t BETWEEN ?2 AND ?3 \
                 ORDER BY m.account_id, l.t ASC, l.id ASC",
            )?;
            let rows = stmt.query_map(params![window, from_unix as i64, to_unix as i64], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    SeriesPoint { t_unix: row.get::<_, i64>(1)? as f64, utilization: row.get::<_, i64>(2)? as f64 / 100.0, is_limited: row.get::<_, i64>(3)? != 0, resets_at_unix: row.get::<_, i64>(4)? as f64 },
                ))
            })?;
            let mut map: HashMap<String, Vec<SeriesPoint>> = HashMap::new();
            for r in rows {
                let (id, p) = r?;
                map.entry(id).or_default().push(p);
            }
            Ok(map)
        };
        run().unwrap_or_default()
    }

    /// Reset cycles for one account + window, newest first. Port of macOS
    /// `UsageLogStore.resetCycles`: `rat` is a rolling `now + 5h`, so cycles are
    /// detected by `u` dropping from > 0 to 0; the reset row is not counted in
    /// either cycle; the last cycle's reset is its last row's `rat`.
    pub fn reset_cycles(&self, account_id: &str, window: i64) -> Vec<ResetCycle> {
        let run = || -> rusqlite::Result<Vec<(i64, i64, i64)>> {
            let mut stmt = self.conn.prepare(
                "SELECT l.t, l.u, l.rat FROM usage_logs l JOIN accounts_map m ON m.aid = l.aid \
                 WHERE m.account_id = ?1 AND l.w = ?2 ORDER BY l.t ASC, l.id ASC",
            )?;
            let rows = stmt.query_map(params![account_id, window], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
            rows.collect()
        };
        let rows = run().unwrap_or_default();
        if rows.is_empty() {
            return Vec::new();
        }
        let mut cycles: Vec<ResetCycle> = Vec::new();
        let mut start = rows[0].0;
        let mut peak = rows[0].1;
        let mut count = 1usize;
        for i in 1..rows.len() {
            let (prev, curr) = (rows[i - 1], rows[i]);
            if prev.1 > 0 && curr.1 == 0 {
                cycles.push(ResetCycle {
                    resets_at_unix: curr.0 as f64,
                    first_unix: start as f64,
                    last_unix: prev.0 as f64,
                    peak: peak as f64 / 100.0,
                    points: count,
                });
                start = curr.0;
                peak = 0;
                count = 0;
            } else {
                peak = peak.max(curr.1);
                count += 1;
            }
        }
        let last = rows[rows.len() - 1];
        cycles.push(ResetCycle {
            resets_at_unix: last.2 as f64,
            first_unix: start as f64,
            last_unix: last.0 as f64,
            peak: peak as f64 / 100.0,
            points: count,
        });
        cycles.reverse();
        cycles
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    fn mem_store() -> UsageLogStore {
        UsageLogStore::open_in_memory().unwrap()
    }

    #[test]
    fn delete_older_than_keeps_rows_at_or_after_the_cutoff() {
        let mut s = mem_store();
        s.record_at("a", 0, 9_000.0, 10.0, false, 1_000.0);
        s.record_at("a", 0, 9_000.0, 20.0, false, 2_000.0);
        s.record_at("a", 0, 9_000.0, 30.0, false, 3_000.0);
        s.delete_older_than(2_000.0);
        assert_eq!(s.count("a", 0), 2);
        assert_eq!(s.raw_u("a", 0), 3_000);
    }

    /// `accounts_path()` reads the process-global `XDG_CONFIG_HOME` env var,
    /// which `cargo test`'s default multi-threaded runner shares across
    /// every test in this binary. Any test that sets it must hold this lock
    /// for its whole body so two such tests never interleave their
    /// set-var/save/load sequences.
    static ENV_LOCK: Mutex<()> = Mutex::new(());

    fn env_lock() -> std::sync::MutexGuard<'static, ()> {
        ENV_LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Points every store path at `dir`, whichever platform's variables the
    /// path functions read (XDG on Unix, APPDATA/LOCALAPPDATA on Windows).
    /// Callers hold `env_lock()`.
    fn point_store_at(dir: &Path) {
        for var in ["XDG_CONFIG_HOME", "XDG_DATA_HOME", "APPDATA", "LOCALAPPDATA"] {
            env::set_var(var, dir);
        }
    }

    #[cfg(windows)]
    #[test]
    fn windows_store_lives_under_appdata_and_localappdata() {
        let _guard = env_lock();
        env::set_var("APPDATA", r"C:\Users\u\AppData\Roaming");
        env::set_var("LOCALAPPDATA", r"C:\Users\u\AppData\Local");
        assert_eq!(
            accounts_path(),
            PathBuf::from(r"C:\Users\u\AppData\Roaming\claude-dashboard\accounts.json")
        );
        assert_eq!(
            usage_log_path(),
            PathBuf::from(r"C:\Users\u\AppData\Local\claude-dashboard\usage_logs.db")
        );
    }

    #[test]
    fn three_identical_values_keep_first_and_last() {
        let mut s = mem_store();
        for t in [10.0, 20.0, 30.0] {
            s.record_at("ACC", 0, 1000.0, 42.0, false, t);
        }
        assert_eq!(s.count("ACC", 0), 2);
    }

    #[test]
    fn four_identical_values_still_two_rows() {
        let mut s = mem_store();
        for t in [10.0, 20.0, 30.0, 40.0] {
            s.record_at("ACC", 0, 1000.0, 42.0, false, t);
        }
        assert_eq!(s.count("ACC", 0), 2);
    }

    #[test]
    fn value_changes_no_compression() {
        let mut s = mem_store();
        s.record_at("ACC", 0, 1000.0, 10.0, false, 10.0);
        s.record_at("ACC", 0, 1000.0, 20.0, false, 20.0);
        s.record_at("ACC", 0, 1000.0, 30.0, false, 30.0);
        assert_eq!(s.count("ACC", 0), 3);
    }

    #[test]
    fn plateau_then_change_keeps_three() {
        // Mirrors testSmartCompression_plateauThenChange: three identical
        // then one different -> 3 rows (first+last of the plateau, plus
        // the new value).
        let mut s = mem_store();
        s.record_at("ACC", 0, 1000.0, 42.0, false, 10.0);
        s.record_at("ACC", 0, 1000.0, 42.0, false, 20.0);
        s.record_at("ACC", 0, 1000.0, 42.0, false, 30.0);
        s.record_at("ACC", 0, 1000.0, 99.0, false, 40.0);
        assert_eq!(s.count("ACC", 0), 3);
    }

    #[test]
    fn compression_is_scoped_to_exact_rat() {
        // A new `rat` starts a fresh run even if `u` repeats — compression
        // must not fire across a reset-at change.
        let mut s = mem_store();
        s.record_at("ACC", 0, 1000.0, 42.0, false, 10.0);
        s.record_at("ACC", 0, 1000.0, 42.0, false, 20.0);
        s.record_at("ACC", 0, 2000.0, 42.0, false, 30.0);
        assert_eq!(s.count("ACC", 0), 3);
    }

    #[test]
    fn series_returns_points_ascending_with_rounded_utilization() {
        let mut s = mem_store();
        s.record_at("ACC", 0, 1000.0, 42.0, false, 10.0);
        s.record_at("ACC", 0, 1000.0, 45.005, false, 20.0);
        s.record_at("ACC", 0, 1000.0, 10.0, false, 30.0);
        let pts = s.series("ACC", 0, 0.0, 1e12);
        assert_eq!(
            pts,
            vec![
                SeriesPoint { t_unix: 10.0, utilization: 42.0, is_limited: false, resets_at_unix: 1000.0 },
                SeriesPoint { t_unix: 20.0, utilization: 45.01, is_limited: false, resets_at_unix: 1000.0 },
                SeriesPoint { t_unix: 30.0, utilization: 10.0, is_limited: false, resets_at_unix: 1000.0 },
            ]
        );
    }

    #[test]
    fn series_range_is_inclusive() {
        let mut s = mem_store();
        s.record_at("ACC", 0, 1000.0, 42.0, false, 20.0);
        assert_eq!(s.series("ACC", 0, 20.0, 20.0).len(), 1);
        assert!(s.series("ACC", 0, 0.0, 19.0).is_empty());
    }

    #[test]
    fn series_filters_by_window_and_account() {
        let mut s = mem_store();
        s.record_at("ACC", 0, 1000.0, 1.0, false, 10.0);
        s.record_at("ACC", 1, 1000.0, 2.0, false, 10.0);
        s.record_at("OTHER", 0, 1000.0, 3.0, false, 10.0);
        let pts = s.series("ACC", 0, 0.0, 1e12);
        assert_eq!(pts, vec![SeriesPoint { t_unix: 10.0, utilization: 1.0, is_limited: false, resets_at_unix: 1000.0 }]);
    }

    #[test]
    fn series_before_returns_the_newest_rows_oldest_first_whatever_their_age() {
        let mut s = mem_store();
        for (u, t) in [(1.0, 10.0), (2.0, 20.0), (3.0, 30.0), (4.0, 40.0)] {
            s.record_at("ACC", 0, 1000.0, u, false, t);
        }
        s.record_at("OTHER", 0, 1000.0, 9.0, false, 25.0);
        s.record_at("ACC", 1, 1000.0, 9.0, false, 25.0);
        let at = |before, limit| s.series_before("ACC", 0, before, limit).iter().map(|p| p.t_unix).collect::<Vec<_>>();
        assert_eq!(at(40.0, 2), [20.0, 30.0]);
        assert_eq!(at(1e9, 20), [10.0, 20.0, 30.0, 40.0]);
    }

    #[test]
    fn series_unknown_account_is_empty() {
        let s = mem_store();
        assert!(s.series("NOPE", 0, 0.0, 1e12).is_empty());
    }

    #[test]
    fn series_all_groups_by_account() {
        let mut s = mem_store();
        s.record_at("A", 0, 1000.0, 1.0, false, 10.0);
        s.record_at("A", 0, 1000.0, 2.0, false, 20.0);
        s.record_at("B", 0, 1000.0, 3.0, false, 10.0);
        s.record_at("B", 1, 1000.0, 4.0, false, 10.0);
        let all = s.series_all(0, 0.0, 1e12);
        assert_eq!(all.len(), 2);
        assert_eq!(all["A"].len(), 2);
        assert_eq!(all["B"].len(), 1);
        assert_eq!(all["A"][0].t_unix, 10.0);
    }

    #[test]
    fn u_is_rounded_not_truncated() {
        let mut s = mem_store();
        s.record_at("ACC", 0, 1000.0, 45.005, false, 10.0);
        assert_eq!(s.raw_u("ACC", 0), 4501); // round, not 4500
    }

    #[test]
    fn rat_and_t_are_truncated_toward_zero() {
        let mut s = mem_store();
        s.record_at("ACC", 0, 1000.9, 1.0, false, 10.9);
        let (rat, t): (i64, i64) = s
            .conn
            .query_row("SELECT rat, t FROM usage_logs LIMIT 1", [], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap();
        assert_eq!(rat, 1000);
        assert_eq!(t, 10);
    }

    #[test]
    fn lim_is_stored_as_boolean_int() {
        let mut s = mem_store();
        s.record_at("ACC", 0, 1000.0, 1.0, true, 10.0);
        let lim: i64 = s.conn.query_row("SELECT lim FROM usage_logs LIMIT 1", [], |r| r.get(0)).unwrap();
        assert_eq!(lim, 1);
    }

    #[test]
    fn window_raw_values_are_distinct_and_never_two() {
        // fiveHour=0, sevenDay=1, fable=3 -- 2 is retired Sonnet and must
        // never be produced by this store.
        let mut s = mem_store();
        s.record_at("ACC", 0, 1000.0, 1.0, false, 10.0);
        s.record_at("ACC", 1, 1000.0, 1.0, false, 10.0);
        s.record_at("ACC", 3, 1000.0, 1.0, false, 10.0);
        assert_eq!(s.count("ACC", 0), 1);
        assert_eq!(s.count("ACC", 1), 1);
        assert_eq!(s.count("ACC", 3), 1);
        assert_eq!(s.count("ACC", 2), 0);
    }

    #[test]
    fn missing_accounts_file_loads_empty() {
        let _guard = env_lock();
        let dir = tempfile::tempdir().unwrap();
        point_store_at(dir.path());
        let accounts = load_accounts().unwrap();
        assert!(accounts.is_empty());
    }

    #[test]
    fn lock_store_serialises_writers() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::Arc;
        use std::time::Duration;

        let _guard = env_lock();
        let dir = tempfile::tempdir().unwrap();
        point_store_at(dir.path());

        let first = lock_store().unwrap();
        let released = Arc::new(AtomicBool::new(false));
        let seen = Arc::clone(&released);
        let second = std::thread::spawn(move || {
            // Blocks until `first` is dropped; must observe `released` set.
            let _lock = lock_store().unwrap();
            seen.load(Ordering::SeqCst)
        });

        std::thread::sleep(Duration::from_millis(200));
        released.store(true, Ordering::SeqCst);
        drop(first);

        assert!(
            second.join().unwrap(),
            "the second lock was granted while the first was still held"
        );
        assert!(dir
            .path()
            .join("claude-dashboard")
            .join("accounts.json.lock")
            .is_file());
    }

    #[test]
    fn accounts_roundtrip_reference_epoch_and_uuid() {
        let _guard = env_lock();
        let dir = tempfile::tempdir().unwrap();
        point_store_at(dir.path());
        let a: Vec<Account> = serde_json::from_str(
            r#"[{"id":"3B8C3678-3A00-425C-8D22-22BCA37AE65B","name":"x",
                 "chromeProfilePath":"/p","plan":"Pro","status":"active","lastSynced":0.0}]"#,
        )
        .unwrap();
        save_accounts(&a).unwrap();
        let back = load_accounts().unwrap();
        assert_eq!(back[0].id, "3B8C3678-3A00-425C-8D22-22BCA37AE65B");
        assert_eq!(back[0].last_synced, Some(0.0));
    }

    #[test]
    fn accounts_array_roundtrip_multi_account() {
        // Exercises Account::from_json/to_json_array's array round-trip
        // (deferred from Task 2) with more than one account.
        let _guard = env_lock();
        let dir = tempfile::tempdir().unwrap();
        point_store_at(dir.path());
        let a: Vec<Account> = serde_json::from_str(
            r#"[
                {"id":"3B8C3678-3A00-425C-8D22-22BCA37AE65B","name":"one",
                 "chromeProfilePath":"/p1","plan":"Pro","status":"active"},
                {"id":"4C9D4789-4B11-536D-9E33-33CDB48BF76C","name":"two",
                 "email":"two@example.com","chromeProfilePath":"/p2",
                 "orgId":"org-2","plan":"Max 20x","status":"expired","isPinned":true}
            ]"#,
        )
        .unwrap();
        save_accounts(&a).unwrap();
        let back = load_accounts().unwrap();
        assert_eq!(back.len(), 2);
        assert_eq!(back[0].name, "one");
        assert_eq!(back[1].name, "two");
        assert_eq!(back[1].email.as_deref(), Some("two@example.com"));
        assert_eq!(back[1].org_id.as_deref(), Some("org-2"));
        assert!(back[1].is_pinned);
    }

    #[test]
    fn session_key_encrypt_decrypt_roundtrip() {
        let plain = "sk-ant-sid01-super-secret-value";
        let cipher = encrypt_session_key(plain);
        assert_ne!(cipher, plain);
        assert_eq!(decrypt_session_key(&cipher).as_deref(), Some(plain));
    }

    #[test]
    fn session_key_decrypt_rejects_garbage() {
        assert_eq!(decrypt_session_key("not-valid-base64!!"), None);
        assert_eq!(decrypt_session_key(&BASE64.encode(b"too short")), None);
    }

    // -----------------------------------------------------------------
    // Store file permissions — `contract/account-schema.md`'s "Store file
    // permissions" section. The store carries `sessionKey`, whose at-rest
    // key is derived from world-readable `/etc/machine-id`, so the file
    // mode is the only thing separating two local users.
    // -----------------------------------------------------------------

    #[cfg(unix)]
    fn mode_of(p: &std::path::Path) -> u32 {
        fs::metadata(p).unwrap().permissions().mode() & 0o777
    }

    fn one_account() -> Vec<Account> {
        serde_json::from_str(
            r#"[{"id":"3B8C3678-3A00-425C-8D22-22BCA37AE65B","name":"x",
                 "chromeProfilePath":"/p","plan":"Pro","status":"active",
                 "sessionKey":"ciphertext"}]"#,
        )
        .unwrap()
    }

    // Unix-only: asserts the store's permission bits (PermissionsExt).
    #[cfg(unix)]
    #[test]
    fn save_accounts_writes_the_store_mode_600() {
        let _guard = env_lock();
        let dir = tempfile::tempdir().unwrap();
        point_store_at(dir.path());
        save_accounts(&one_account()).unwrap();
        assert_eq!(mode_of(&accounts_path()), 0o600);
    }

    // Unix-only: asserts the leaf directory's permission bits.
    #[cfg(unix)]
    #[test]
    fn save_accounts_creates_the_leaf_dir_mode_700() {
        let _guard = env_lock();
        let dir = tempfile::tempdir().unwrap();
        point_store_at(dir.path());
        save_accounts(&one_account()).unwrap();
        let leaf = accounts_path().parent().unwrap().to_path_buf();
        assert_eq!(mode_of(&leaf), 0o700);
        // Only the leaf: `$XDG_CONFIG_HOME` is the user's wider config dir.
        assert_ne!(leaf, dir.path());
    }

    /// The one assertion here that does not depend on the runner's umask: a
    /// store written before this rule is `644`. Nothing chmods it back —
    /// `rename` carries the temp file's own `0600` onto the destination, and
    /// this is the test that holds that property down.
    // Unix-only: creates a 0644 store and asserts it is repaired to 0600
    // (PermissionsExt / from_mode).
    #[cfg(unix)]
    #[test]
    fn save_accounts_repairs_a_pre_existing_644_store() {
        let _guard = env_lock();
        let dir = tempfile::tempdir().unwrap();
        point_store_at(dir.path());
        let path = accounts_path();
        let leaf = path.parent().unwrap().to_path_buf();
        fs::create_dir_all(&leaf).unwrap();
        fs::write(&path, "[]").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        fs::set_permissions(&leaf, fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(mode_of(&path), 0o644, "precondition");
        assert_eq!(mode_of(&leaf), 0o755, "precondition");

        save_accounts(&one_account()).unwrap();

        assert_eq!(mode_of(&path), 0o600);
        assert_eq!(mode_of(&leaf), 0o700);
    }

    // -----------------------------------------------------------------
    // `contract/account-schema.md` — "Store writes replace, never rewrite
    // in place"
    // -----------------------------------------------------------------

    #[cfg(unix)]
    fn inode_of(p: &std::path::Path) -> u64 {
        use std::os::unix::fs::MetadataExt;
        fs::metadata(p).unwrap().ino()
    }

    fn store_dir_entries() -> Vec<String> {
        let leaf = accounts_path().parent().unwrap().to_path_buf();
        let mut names: Vec<String> = fs::read_dir(&leaf)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    fn two_accounts() -> Vec<Account> {
        serde_json::from_str(
            r#"[{"id":"3B8C3678-3A00-425C-8D22-22BCA37AE65B","name":"x",
                 "chromeProfilePath":"/p","plan":"Pro","status":"active",
                 "sessionKey":"ciphertext"},
                {"id":"4C9D4789-4B11-536D-9E33-33CDB48BF76C","name":"y",
                 "chromeProfilePath":"/q","plan":"Max 20x","status":"active",
                 "sessionKey":"ciphertext2"}]"#,
        )
        .unwrap()
    }

    /// Removes the fault variable however the test ends. `env_lock()`
    /// deliberately tolerates a poisoned mutex, so a panic mid-test would
    /// otherwise leak the variable into every later test in this process.
    struct FaultGuard;

    impl Drop for FaultGuard {
        fn drop(&mut self) {
            std::env::remove_var("CLAUDE_DASHBOARD_STORE_FAULT");
        }
    }

    /// A proxy, and only a proxy: it shows the destination is *replaced*
    /// rather than rewritten in place. Atomicity itself is `rename(2)`'s
    /// guarantee, not something a test inside one process can watch. So this
    /// pairs with `a_failed_save_leaves_the_previous_store_intact`, which is
    /// what stops unlink-then-create from passing here as well.
    // Unix-only: identifies the store by inode (MetadataExt::ino) to prove
    // replacement. The "replace, not rewrite" property is also covered on all
    // platforms by the fault tests below.
    #[cfg(unix)]
    #[test]
    fn the_store_is_replaced_not_rewritten_in_place() {
        let _guard = env_lock();
        let dir = tempfile::tempdir().unwrap();
        point_store_at(dir.path());
        save_accounts(&one_account()).unwrap();
        let first = inode_of(&accounts_path());

        save_accounts(&two_accounts()).unwrap();

        assert_ne!(inode_of(&accounts_path()), first);
    }

    /// The torn-write claim itself: the store is the only record of every
    /// account's `accountUuid`, `orgId` and `sessionKey`, so a save that dies
    /// halfway must cost the last change, never the whole set.
    fn the_store_survives_a_fault_at(point: &str) {
        let _guard = env_lock();
        let dir = tempfile::tempdir().unwrap();
        point_store_at(dir.path());
        save_accounts(&one_account()).unwrap();
        let before = fs::read_to_string(accounts_path()).unwrap();

        let _fault = FaultGuard;
        std::env::set_var("CLAUDE_DASHBOARD_STORE_FAULT", point);
        let result = save_accounts(&two_accounts());

        assert!(result.is_err(), "the injected fault must surface as an error");
        assert_eq!(fs::read_to_string(accounts_path()).unwrap(), before);
        // And the file it was filling does not survive as litter.
        assert_eq!(store_dir_entries(), vec!["accounts.json".to_string()]);
    }

    /// Dying here is what used to empty the store outright: an in-place
    /// rewrite truncates the destination before it has a single new byte to
    /// put there.
    #[test]
    fn a_fault_before_the_new_bytes_are_written_keeps_the_store() {
        the_store_survives_a_fault_at("after_open");
    }

    /// Dying here must not publish either: a complete set of new bytes on
    /// disk is still not a completed save.
    #[test]
    fn a_fault_after_the_new_bytes_are_written_keeps_the_store() {
        the_store_survives_a_fault_at("after_write");
    }

    #[test]
    fn a_successful_save_leaves_no_temp_file_behind() {
        let _guard = env_lock();
        let dir = tempfile::tempdir().unwrap();
        point_store_at(dir.path());

        save_accounts(&one_account()).unwrap();

        assert_eq!(store_dir_entries(), vec!["accounts.json".to_string()]);
    }

    // -----------------------------------------------------------------
    // `contract/account-schema.md` — "An unreadable store is not an empty
    // store"
    // -----------------------------------------------------------------

    fn quarantined_copies() -> Vec<PathBuf> {
        let leaf = accounts_path().parent().unwrap().to_path_buf();
        let mut kept: Vec<PathBuf> = fs::read_dir(&leaf)
            .map(|entries| {
                entries
                    .map(|e| e.unwrap().path())
                    .filter(|p| p.to_string_lossy().contains(".unreadable."))
                    .collect()
            })
            .unwrap_or_default();
        kept.sort();
        kept
    }

    #[test]
    fn an_absent_store_is_no_accounts_and_quarantines_nothing() {
        let _guard = env_lock();
        let dir = tempfile::tempdir().unwrap();
        point_store_at(dir.path());

        let (accounts, kept) = load_accounts_for_write().unwrap();

        assert!(accounts.is_empty());
        assert_eq!(kept, None, "there was nothing unreadable to keep");
    }

    #[test]
    fn a_readable_store_is_returned_untouched() {
        let _guard = env_lock();
        let dir = tempfile::tempdir().unwrap();
        point_store_at(dir.path());
        save_accounts(&two_accounts()).unwrap();

        let (accounts, kept) = load_accounts_for_write().unwrap();

        assert_eq!(accounts.len(), 2);
        assert_eq!(kept, None);
        assert_eq!(store_dir_entries(), vec!["accounts.json".to_string()]);
    }

    /// The whole point: the bytes survive somewhere, and the store is left
    /// absent rather than corrupt, so the caller's write cannot destroy them.
    #[test]
    fn an_unparseable_store_is_moved_aside_and_reported() {
        let _guard = env_lock();
        let dir = tempfile::tempdir().unwrap();
        point_store_at(dir.path());
        let path = accounts_path();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let garbage = r#"[{"id":"3B8C3678-3A00-425C-8D22-22BCA37AE65B","name":"tru"#;
        fs::write(&path, garbage).unwrap();

        let (accounts, kept) = load_accounts_for_write().unwrap();

        assert!(accounts.is_empty(), "unparseable bytes are not accounts");
        let kept = kept.expect("the unreadable bytes must be kept somewhere");
        assert_eq!(fs::read_to_string(&kept).unwrap(), garbage, "byte for byte");
        assert!(!path.exists(), "the store is absent now, not corrupt");
        assert_eq!(quarantined_copies(), vec![kept]);
    }

    /// `contract/account-schema.md` — "A record this build cannot read": it costs only
    /// that record, quarantines nothing, and every write puts it back byte for byte.
    #[test]
    fn a_record_this_build_cannot_read_is_left_out_and_written_back() {
        let _guard = env_lock();
        let dir = tempfile::tempdir().unwrap();
        point_store_at(dir.path());
        let path = accounts_path();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let newer = r#"{"name":"new","id":"n","chromeProfilePath":"/n", "browser":"someFutureBrowser","plan":"Pro","status":"active","lastSynced":813456789.12345671}"#;
        let known = serde_json::to_string(&one_account()[0]).unwrap();
        fs::write(&path, format!("[{newer}, 42, {known}]")).unwrap();

        let (mut accounts, kept) = load_accounts_for_write().unwrap();
        assert_eq!(accounts.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), ["x"]);
        assert_eq!(kept, None, "one bad record is not an unreadable store");

        for name in ["first write", "second write"] {
            accounts[0].name = name.into();
            save_accounts(&accounts).unwrap();
            let known = serde_json::to_string(&accounts[0]).unwrap();
            assert_eq!(fs::read_to_string(&path).unwrap(), format!("[{known},{newer},42]"));
        }
        save_accounts(&[]).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), format!("[{newer},42]"));
        assert!(load_accounts().unwrap().is_empty());
        assert!(quarantined_copies().is_empty());
    }

    /// An I/O failure is not a parse failure. `accounts.json` as a directory
    /// is the portable way to produce one: the read fails with something
    /// other than `NotFound`, and the store may be fine for all we know.
    #[test]
    fn an_unreadable_store_is_an_error_and_is_not_quarantined() {
        let _guard = env_lock();
        let dir = tempfile::tempdir().unwrap();
        point_store_at(dir.path());
        fs::create_dir_all(accounts_path()).unwrap();

        let result = load_accounts_for_write();

        assert!(result.is_err(), "an I/O failure must not be served as no accounts");
        assert!(quarantined_copies().is_empty(), "nothing may be moved aside");
    }

    #[test]
    fn reset_cycles_split_on_drop_to_zero() {
        let mut s = mem_store();
        for (t, u, rat) in [(10.0, 10.0, 100.0), (20.0, 40.0, 100.0), (30.0, 0.0, 200.0), (40.0, 5.0, 200.0), (50.0, 20.0, 300.0)] {
            s.record_at("ACC", 0, rat, u, false, t);
        }
        let c = s.reset_cycles("ACC", 0);
        assert_eq!(c.len(), 2);
        assert_eq!(c[0], ResetCycle { resets_at_unix: 300.0, first_unix: 30.0, last_unix: 50.0, peak: 20.0, points: 2 });
        assert_eq!(c[1], ResetCycle { resets_at_unix: 30.0, first_unix: 10.0, last_unix: 20.0, peak: 40.0, points: 2 });
    }

    #[test]
    fn reset_cycles_empty_log_is_empty() {
        assert!(mem_store().reset_cycles("ACC", 0).is_empty());
    }

    #[test]
    fn series_carries_is_limited() {
        let mut s = mem_store();
        s.record_at("ACC", 0, 1000.0, 50.0, false, 10.0);
        s.record_at("ACC", 0, 1000.0, 100.0, true, 20.0);
        let pts = s.series("ACC", 0, 0.0, 1e12);
        assert_eq!(pts.iter().map(|p| p.is_limited).collect::<Vec<_>>(), vec![false, true]);
        assert!(s.series_all(0, 0.0, 1e12)["ACC"][1].is_limited);
    }
}
