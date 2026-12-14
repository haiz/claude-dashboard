import Combine
import Foundation

/// What a profile's switcher needs from the coordinator. Both closures may run off the main actor.
struct ProfileSwitcherHooks {
    /// Pass to `ProfileCredentialVault(onSave:)`: records the key for later cleanup.
    let onVaultSave: (String) -> Void
    /// Pass to `ClaudeCodeSwitcher(isCopiedChain:)`: true when another profile's vault copy
    /// of the same account holds the same refresh token.
    let isCopiedChain: (UUID, OAuthCredential) -> Bool
}

/// Owns one `ProfileRuntime` per profile and keeps them, the profile list and the vault
/// copies in step. Rules: `contract/profiles.md`.
///
/// At launch it records every account's Default vault key, reconciles the store and deletes
/// the vault copies that no longer belong anywhere, then builds the runtimes. On every
/// account change it reconciles again and reloads each runtime's auto switch settings. The
/// destructive part of a reconcile (dropping members, pruning settings, deleting vault copies)
/// never runs on an untrusted account list: a quarantined store, or an empty list while
/// profiles still name accounts. After an unreadable profile list was backed up, only
/// Default's vault copies are deleted that launch. Auto switch evaluations never overlap, and
/// a profile whose switch is running (`ProfileRuntime.isSwitching`) is skipped. A
/// runtime is built when its profile appears and dropped when it goes; an existing one is
/// kept (its controller's lock and hold survive).
///
///     let coordinator = ProfileCoordinator(profileStore: profiles, accountStore: accounts,
///         keychain: SecurityCLIKeychain(), keychainAccount: NSUserName(), home: home,
///         logStore: log, makeSwitcher: { profile, hooks in ... }, now: Date.init)
///     await coordinator.refreshSwitchState()
///     coordinator.isActive(account.id, in: profile.id)
@MainActor
final class ProfileCoordinator: ObservableObject {
    @Published private(set) var runtimes: [UUID: ProfileRuntime] = [:]

    private let profileStore: ProfileStore
    private let accountStore: AccountStore
    /// Nil under XCTest: no direct vault deletes, no slash or copied-chain checks.
    private let keychain: KeychainStoring?
    private let keychainAccount: String
    private let home: URL
    private let logStore: AutoSwitchLogStore
    private let makeSwitcher: (Profile, ProfileSwitcherHooks) -> ClaudeCodeSwitcher?
    private let now: () -> Date
    private let chains: ProfileChainIndex?
    /// Used once, for the Default runtime.
    private var defaultAutoSwitch: AutoSwitchController?
    private var defaultDetector: ClaudeCodeAccountDetector?
    private var cancellables = Set<AnyCancellable>()
    /// An `evaluateAll` is running; later calls wait in `evaluationQueue`, in call order.
    private var isEvaluating = false
    private var evaluationQueue: [CheckedContinuation<Void, Never>] = []

    /// `makeSwitcher` builds a profile's switcher (nil: no Switch for it); wire `hooks` into it.
    /// `defaultAutoSwitch` / `defaultDetector` let the view model share its Default objects.
    init(profileStore: ProfileStore, accountStore: AccountStore, keychain: KeychainStoring?,
         keychainAccount: String, home: URL, logStore: AutoSwitchLogStore,
         makeSwitcher: @escaping (Profile, ProfileSwitcherHooks) -> ClaudeCodeSwitcher?,
         now: @escaping () -> Date,
         defaultAutoSwitch: AutoSwitchController? = nil,
         defaultDetector: ClaudeCodeAccountDetector? = nil) {
        self.profileStore = profileStore
        self.accountStore = accountStore
        self.keychain = keychain
        self.keychainAccount = keychainAccount
        self.home = home
        self.logStore = logStore
        self.makeSwitcher = makeSwitcher
        self.now = now
        self.chains = keychain.map { ProfileChainIndex(keychain: $0) }
        self.defaultAutoSwitch = defaultAutoSwitch
        self.defaultDetector = defaultDetector

        let accountIds = accountStore.accounts.map(\.id)
        // Pre-profiles builds saved Default copies without recording them.
        for id in accountIds {
            profileStore.recordVaultKey(ProfileCredentialVault.key(profileId: Profile.defaultId, accountId: id))
        }
        reconcile(accountIds)
        syncRuntimes()
        // The injected Default controller read its settings before the reconcile above pruned them.
        for runtime in runtimes.values { runtime.autoSwitch.settings.reload() }

        // After the hop the store's `profiles` already holds the new value (`@Published`
        // emits before the write), so a new runtime's settings read the new profile.
        profileStore.$profiles
            .dropFirst()
            .receive(on: DispatchQueue.main)
            .sink { [weak self] _ in self?.syncRuntimes() }
            .store(in: &cancellables)
        accountStore.$accounts
            .dropFirst()
            .receive(on: DispatchQueue.main)
            // The emitted snapshot can be stale after the hop (several adds in one turn emit one
            // snapshot each, the first before the later accounts and their memberships existed);
            // reconcile against the store's current list, or it would drop the later accounts.
            .sink { [weak self] _ in
                guard let self else { return }
                accountsChanged(accountStore.accounts.map(\.id))
            }
            .store(in: &cancellables)
    }

    // MARK: - Refresh

    /// Per runtime, concurrently: reads the profile's `.claude.json`, captures its active
    /// login (member accounts only) and recomputes availability. Never throws.
    func refreshSwitchState() async {
        let accounts = accountStore.accounts
        // The store publishes asynchronously; a just-added account must be placed first.
        accountsChanged(accounts.map(\.id))
        syncRuntimes()
        let work: [(ProfileRuntime, [Account])] = profileStore.profiles.compactMap { profile in
            runtimes[profile.id].map { runtime in
                (runtime, accounts.filter { profile.accountIds.contains($0.id) })
            }
        }
        await withTaskGroup(of: Void.self) { group in
            for (runtime, members) in work {
                group.addTask { await runtime.refresh(members: members) }
            }
        }
    }

    // MARK: - Import

    /// Adopts an existing config folder as a profile named after it (`ExistingFolderScanner.profileName`).
    /// The account its `.claude.json` names becomes a member when it is in the account list
    /// (email compared case-insensitively); then a refresh captures the folder's login through
    /// the copied-chain guard, so a login copied from another profile leaves no vault copy and
    /// sets the runtime's `copiedChainFrom`.
    /// Throws what `ProfileStore.add` throws (invalid, duplicate or reserved path).
    @discardableResult
    func importFolder(_ path: String) async throws -> Profile {
        let profile = try profileStore.add(name: ExistingFolderScanner.profileName(forFolder: path), rawPath: path)
        let file = ClaudeConfigFile(fileURL: ConfigDirectory.claudeJSONURL(for: profile.configDir, home: home))
        if let email = (try? file.readOAuthAccount()).flatMap(OAuthAccountJSON.email),
           let account = accountStore.accounts.first(where: {
               $0.email?.caseInsensitiveCompare(email) == .orderedSame
           }) {
            profileStore.addAccounts([account.id], to: profile.id)
        }
        await refreshSwitchState()
        return profileStore.profile(profile.id) ?? profile
    }

    // MARK: - Auto switch

    /// Runs every profile's auto switch once, in profile order (Default, then creation order),
    /// skipping a profile whose folder is missing. Each sees as `busyElsewhere` the active
    /// accounts of the other profiles in use, updated by the decisions before it: a profile
    /// that switches makes its target busy for the ones after it. `accounts` gives a profile's
    /// candidates (its members), `perform` switches (profile id, account id).
    ///
    ///     await coordinator.evaluateAll(accounts: { vm.autoSwitchAccounts(for: $0) },
    ///                                   perform: { profileId, accountId in ... })
    ///
    /// Serial: a call made while one runs waits for it, then evaluates against the state that
    /// switch left (the new active login), so two evaluations never switch one profile twice.
    /// A profile whose switch is running (`ProfileRuntime.isSwitching`) is skipped.
    func evaluateAll(accounts: (Profile) -> [AutoSwitchAccount],
                     perform: (UUID, UUID) async throws -> Void) async {
        await beginEvaluation()
        defer { endEvaluation() }
        // A manual switch since the last refresh moved a login: read every `.claude.json` again.
        for runtime in runtimes.values { await runtime.reloadActiveEmail() }
        let profiles = profileStore.profiles
        // An untrusted list (see `isTrusted`) is a missing view of the accounts, not a deletion
        // of them: evaluate as usual, but never prune home ticks or excluded ids against it.
        let pruneStale = isTrusted(accountStore.accounts.map(\.id))
        var busy = await busyAccounts()   // profile id -> the account it runs, while in use
        for profile in profiles {
            guard let runtime = runtimes[profile.id], !runtime.folderMissing, !runtime.isSwitching else { continue }
            let elsewhere = Set(busy.filter { $0.key != profile.id }.values)
            if let target = await runtime.autoSwitch.evaluate(accounts(profile), busyElsewhere: elsewhere,
                                                              pruneStale: pruneStale,
                                                              perform: { try await perform(profile.id, $0) }) {
                busy[profile.id] = target
            }
        }
    }

    /// Profile id -> the active account of each profile that is in use (folder present, a transcript
    /// written in the last 30 minutes). Alone, Default has no other profile to avoid: no transcript scans.
    private func busyAccounts() async -> [UUID: UUID] {
        var busy: [UUID: UUID] = [:]
        let profiles = profileStore.profiles
        for profile in profiles where profiles.count > 1 {
            guard let runtime = runtimes[profile.id], !runtime.folderMissing, await runtime.inUse(),
                  let active = activeAccountId(in: profile.id) else { continue }
            busy[profile.id] = active
        }
        return busy
    }

    /// The accounts active in the profiles in use other than `profileId`: what Auto Switch passes
    /// as `busyElsewhere` for that profile.
    func busyElsewhere(for profileId: UUID) async -> Set<UUID> {
        Set(await busyAccounts().filter { $0.key != profileId }.values)
    }

    /// Waits until no evaluation runs, then owns the turn.
    private func beginEvaluation() async {
        guard isEvaluating else {
            isEvaluating = true
            return
        }
        // Resumed by `endEvaluation`, which hands the turn over with `isEvaluating` still set.
        await withCheckedContinuation { evaluationQueue.append($0) }
    }

    private func endEvaluation() {
        if evaluationQueue.isEmpty {
            isEvaluating = false
        } else {
            evaluationQueue.removeFirst().resume()
        }
    }

    /// The accounts to fetch every 60 s: each profile's active account while its controller
    /// asks for the fast poll (auto switch on, active account in the warning zone).
    func autoSwitchPollIds(accounts: (Profile) -> [AutoSwitchAccount]) -> Set<UUID> {
        var ids = Set<UUID>()
        for profile in profileStore.profiles {
            guard let runtime = runtimes[profile.id], !runtime.folderMissing else { continue }
            let list = accounts(profile)
            if runtime.autoSwitch.shouldFastPoll(list), let active = list.first(where: \.isActive) {
                ids.insert(active.id)
            }
        }
        return ids
    }

    /// Auto switch's path for a profile other than Default: swaps in the target's captured
    /// login, then refreshes the runtime. Never opens a browser, never touches Claude Desktop.
    /// Throws what the switcher throws, `SwitchError.notCaptured` without a switcher or while
    /// another switch runs in the profile.
    func performAutoSwitch(in profileId: UUID, to accountId: UUID) async throws {
        guard let runtime = runtimes[profileId], let switcher = runtime.switcher,
              let profile = profileStore.profile(profileId),
              let target = accountStore.accounts.first(where: { $0.id == accountId }),
              runtime.beginSwitch() else {
            throw SwitchError.notCaptured
        }
        defer { runtime.endSwitch() }
        let accounts = accountStore.accounts
        try await Task.detached { try await switcher.switchTo(target, accounts: accounts) }.value
        await runtime.refresh(members: accounts.filter { profile.accountIds.contains($0.id) })
    }

    // MARK: - Queries

    /// The profiles whose Claude Code uses `accountId` now, in profile order.
    func activeProfiles(of accountId: UUID) -> [Profile] {
        profileStore.profiles.filter { isActive(accountId, in: $0.id) }
    }

    /// The profile's `.claude.json` (as of the last refresh) names the account's email, matched
    /// case-insensitively against every account: a non-member signed in there is active too.
    func isActive(_ accountId: UUID, in profileId: UUID) -> Bool {
        guard let active = runtimes[profileId]?.activeEmail,
              let email = accountStore.accounts.first(where: { $0.id == accountId })?.email else { return false }
        return email.caseInsensitiveCompare(active) == .orderedSame
    }

    // MARK: - Removal

    /// The account left the app: deletes its vault copy in every profile.
    func forget(accountId: UUID) {
        for profile in profileStore.profiles { deleteCopy(of: accountId, in: profile.id) }
    }

    /// Takes the account out of one profile and deletes only that profile's vault copy. Always
    /// allowed: Default and the profile's active account included (the account may then belong to
    /// no profile; Claude Code there stays signed in and the profile page warns).
    func removeAccount(_ accountId: UUID, from profileId: UUID) {
        deleteCopy(of: accountId, in: profileId)
        profileStore.removeAccount(accountId, from: profileId)
        runtimes[profileId]?.autoSwitch.settings.reload()
    }

    /// Deletes the profile's vault copies, then the profile. Never touches its folder, its
    /// `.claude.json` or Claude Code's Keychain entry. Throws for Default.
    func deleteProfile(_ id: UUID) throws {
        guard let profile = profileStore.profile(id) else { return }
        guard !profile.isDefault else { throw ProfileStoreError.cannotDeleteDefault }
        for accountId in profile.accountIds { deleteCopy(of: accountId, in: id) }
        try profileStore.delete(id)
        syncRuntimes()
        // Recorded copies of former members.
        reconcile(accountStore.accounts.map(\.id))
    }

    // MARK: - Private

    private func activeAccountId(in profileId: UUID) -> UUID? {
        accountStore.accounts.first { isActive($0.id, in: profileId) }?.id
    }

    private func accountsChanged(_ accountIds: [UUID]) {
        reconcile(accountIds)
        for runtime in runtimes.values { runtime.autoSwitch.settings.reload() }
    }

    /// Whether `accountIds` can be treated as every account that exists: false when the account
    /// store was quarantined this launch, or the list is empty while some profile still names
    /// accounts. Every destructive step on profile data (reconcile, auto switch's prune of home
    /// and excluded) is gated on this one rule.
    func isTrusted(_ accountIds: [UUID]) -> Bool {
        !accountStore.loadWasQuarantined
            && !(accountIds.isEmpty && profileStore.profiles.contains { !$0.accountIds.isEmpty })
    }

    /// The only way into `ProfileStore.reconcile`. An untrusted list (the account store was
    /// quarantined this launch, or it is empty while profiles still name accounts: a newer
    /// schema this build cannot read, say) only places new accounts in Default; it never drops
    /// members, prunes settings or deletes vault copies. After an unreadable profile list was
    /// backed up this launch, only Default's (bare-UUID) keys are deleted.
    private func reconcile(_ accountIds: [UUID]) {
        guard isTrusted(accountIds) else {
            profileStore.placeUnplaced(existingAccountIds: accountIds)
            return
        }
        let stale = profileStore.reconcile(existingAccountIds: accountIds)
        deleteVaultKeys(profileStore.recoveredFromUnreadable ? stale.filter { !$0.contains(":") } : stale)
    }

    /// Builds runtimes for new profiles and drops those of deleted ones; keeps the rest.
    private func syncRuntimes() {
        let profiles = profileStore.profiles
        chains?.profileIds = profiles.map(\.id)
        var next = runtimes.filter { id, _ in profiles.contains { $0.id == id } }
        for profile in profiles where next[profile.id] == nil {
            next[profile.id] = makeRuntime(profile)
        }
        if Set(next.keys) != Set(runtimes.keys) { runtimes = next }
    }

    private func makeRuntime(_ profile: Profile) -> ProfileRuntime {
        var controller: AutoSwitchController?
        var detector: ClaudeCodeAccountDetector?
        if profile.isDefault {
            controller = defaultAutoSwitch
            detector = defaultDetector
            defaultAutoSwitch = nil
            defaultDetector = nil
        }
        return ProfileRuntime(
            profile: profile, home: home,
            switcher: makeSwitcher(profile, hooks(for: profile.id)),
            autoSwitch: controller ?? AutoSwitchController(
                settings: AutoSwitchSettings(profileStore: profileStore, profileId: profile.id),
                logStore: logStore, profileId: profile.isDefault ? nil : profile.id),
            detector: detector ?? ClaudeCodeAccountDetector(
                fileURL: ConfigDirectory.claudeJSONURL(for: profile.configDir, home: home)),
            keychain: keychain, keychainAccount: keychainAccount, chains: chains, now: now)
    }

    private func hooks(for profileId: UUID) -> ProfileSwitcherHooks {
        let chains = self.chains
        return ProfileSwitcherHooks(
            onVaultSave: { [weak profileStore] key in
                Task { @MainActor in profileStore?.recordVaultKey(key) }
            },
            isCopiedChain: { accountId, oauth in
                chains?.owner(of: accountId, refreshToken: oauth.refreshToken, excluding: profileId) != nil
            })
    }

    /// Deletes one (profile, account) vault copy and forgets its key. Without a Keychain
    /// (tests) the profile's own switcher deletes it.
    private func deleteCopy(of accountId: UUID, in profileId: UUID) {
        let key = ProfileCredentialVault.key(profileId: profileId, accountId: accountId)
        if keychain != nil {
            deleteVaultKeys([key])
        } else {
            runtimes[profileId]?.switcher?.forget(accountId: accountId)
            profileStore.forgetVaultKey(key)
        }
    }

    /// A key whose delete fails stays recorded, so a later reconcile retries it.
    private func deleteVaultKeys(_ keys: [String]) {
        guard let keychain else { return }
        for key in keys {
            do {
                try keychain.delete(service: KeychainCredentialVault.service, account: key)
                profileStore.forgetVaultKey(key)
            } catch {
                print("[ProfileCoordinator] vault delete failed: \(error)")
            }
        }
    }
}

/// Finds an account's refresh-token chain in another profile's vault copy: the copied-chain
/// guard (`contract/profiles.md`). Thread safe: switchers ask it during capture, off the main
/// actor; the coordinator keeps `profileIds` current.
///
///     index.owner(of: account.id, refreshToken: oauth.refreshToken, excluding: profile.id)
final class ProfileChainIndex: @unchecked Sendable {
    private let keychain: KeychainStoring
    private let lock = NSLock()
    private var ids: [UUID] = []

    init(keychain: KeychainStoring) {
        self.keychain = keychain
    }

    var profileIds: [UUID] {
        get { lock.lock(); defer { lock.unlock() }; return ids }
        set { lock.lock(); defer { lock.unlock() }; ids = newValue }
    }

    /// The first profile other than `excluding` whose copy of `accountId` holds `refreshToken`.
    /// Read only. A blank token matches nothing.
    func owner(of accountId: UUID, refreshToken: String, excluding: UUID) -> UUID? {
        guard !refreshToken.isEmpty else { return nil }
        for id in profileIds where id != excluding {
            let vault = ProfileCredentialVault(keychain: keychain, profileId: id, onSave: { _ in })
            if (try? vault.load(accountId))?.oauth.refreshToken == refreshToken { return id }
        }
        return nil
    }
}
