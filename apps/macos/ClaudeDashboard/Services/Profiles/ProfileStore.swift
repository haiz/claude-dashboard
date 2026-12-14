import Foundation

enum ProfileStoreError: Error, Equatable {
    case invalidPath, duplicatePath, reservedPath, emptyName, cannotDeleteDefault
}

/// The persisted list of profiles (one JSON array), the selected profile, the vault keys the
/// app has written and the folders the user declined to adopt. Rules: `contract/profiles.md`.
///
/// On first launch (`profilesKey` absent) it creates Default from the existing accounts and the
/// legacy global Auto Switch keys. Those keys stay in place and Default's settings are written
/// back to them on every change, so an older build keeps running with current values.
///
///     let store = ProfileStore(defaults: AppDefaults.shared, home: NSHomeDirectory())
///     let p = try store.add(name: "Pipeline", rawPath: "~/.claude-pipeline")
///     store.addAccounts([accountId], to: p.id)
///     let stale = store.reconcile(existingAccountIds: accounts.map(\.id))  // vault keys to delete
@MainActor
final class ProfileStore: ObservableObject {
    static let profilesKey = "claude-dashboard.profiles"
    static let selectedKey = "claude-dashboard.selectedProfileId"
    static let vaultKeysKey = "claude-dashboard.profileVaultKeys"
    static let declinedFoldersKey = "claude-dashboard.declinedProfileFolders"
    static let placedKey = "claude-dashboard.placedAccountIds"
    static let foldersOfferedKey = "claude-dashboard.profileFoldersOffered"

    /// Default first, then creation order.
    @Published private(set) var profiles: [Profile] {
        didSet { didChangeProfiles(from: oldValue) }
    }
    @Published private(set) var selectedId: UUID
    /// True when this launch found the stored profile list unreadable, kept its bytes under
    /// `<profilesKey>.unreadable.<time>` and started over with Default only. The other
    /// profiles' vault copies must then survive this launch, so restoring the bytes restores
    /// their logins (`ProfileCoordinator` keeps them).
    let recoveredFromUnreadable: Bool

    private let defaults: UserDefaults
    private let home: String

    init(defaults: UserDefaults, home: String) {
        self.defaults = defaults
        self.home = home
        let data = defaults.data(forKey: Self.profilesKey)
        let stored = data.flatMap { try? JSONDecoder().decode([Profile].self, from: $0) }
        recoveredFromUnreadable = data != nil && stored == nil
        if let data, stored == nil {
            // Keep unreadable bytes, as AccountStoreQuarantine does, then start over.
            defaults.set(data, forKey: "\(Self.profilesKey).unreadable.\(Int(Date().timeIntervalSince1970))")
        }
        var loaded = stored ?? []
        if let index = loaded.firstIndex(where: \.isDefault) {
            loaded.insert(loaded.remove(at: index), at: 0)
        } else {
            loaded.insert(Self.migratedDefault(defaults), at: 0)
        }
        profiles = loaded
        let selected = defaults.string(forKey: Self.selectedKey).flatMap(UUID.init(uuidString:))
        selectedId = selected.flatMap { id in loaded.contains { $0.id == id } ? id : nil } ?? Profile.defaultId
        if loaded != stored { persistProfiles() }
        if selected != selectedId { defaults.set(selectedId.uuidString, forKey: Self.selectedKey) }
    }

    var defaultProfile: Profile { profiles[0] }
    var selected: Profile { profile(selectedId) ?? defaultProfile }

    func profile(_ id: UUID) -> Profile? { profiles.first { $0.id == id } }

    func profiles(containing accountId: UUID) -> [Profile] {
        profiles.filter { $0.accountIds.contains(accountId) }
    }

    // MARK: - CRUD

    /// Name is trimmed; the path is made canonical. A new profile has no accounts.
    @discardableResult
    func add(name: String, rawPath: String) throws -> Profile {
        let (trimmed, path) = try checked(name: name, rawPath: rawPath).get()
        let profile = Profile(id: UUID(), name: trimmed, configDir: path,
                              accountIds: [], autoSwitch: ProfileAutoSwitchSettings())
        profiles.append(profile)
        return profile
    }

    /// The error `add` would throw for these inputs, without adding anything; nil when valid.
    func validate(name: String, rawPath: String) -> ProfileStoreError? {
        if case .failure(let error) = checked(name: name, rawPath: rawPath) { return error }
        return nil
    }

    private func checked(name: String, rawPath: String) -> Result<(name: String, path: String), ProfileStoreError> {
        let trimmed = name.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return .failure(.emptyName) }
        guard let path = ConfigDirectory.canonical(rawPath, home: home) else { return .failure(.invalidPath) }
        guard path != ConfigDirectory.canonical("~/.claude", home: home) else { return .failure(.reservedPath) }
        guard !profiles.contains(where: { $0.configDir == path }) else { return .failure(.duplicatePath) }
        return .success((trimmed, path))
    }

    func rename(_ id: UUID, to name: String) throws {
        let trimmed = name.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { throw ProfileStoreError.emptyName }
        mutate(id) { $0.name = trimmed }
    }

    /// Removes the profile only; its vault copies are deleted by the caller
    /// (`reconcile` lists them) and its folder is never touched.
    func delete(_ id: UUID) throws {
        guard id != Profile.defaultId else { throw ProfileStoreError.cannotDeleteDefault }
        profiles.removeAll { $0.id == id }
        if selectedId == id { select(Profile.defaultId) }
    }

    func select(_ id: UUID) {
        guard profile(id) != nil, id != selectedId else { return }
        selectedId = id
        defaults.set(id.uuidString, forKey: Self.selectedKey)
    }

    // MARK: - Membership and settings

    /// Appends the ids not already in the profile, keeping the given order.
    func addAccounts(_ ids: [UUID], to profileId: UUID) {
        mutate(profileId) { profile in
            for id in ids where !profile.accountIds.contains(id) { profile.accountIds.append(id) }
        }
    }

    /// Also drops the account from the profile's excluded set and home tick.
    func removeAccount(_ id: UUID, from profileId: UUID) {
        mutate(profileId) { profile in
            profile.accountIds.removeAll { $0 == id }
            Self.prune(&profile)
        }
    }

    func updateAutoSwitch(_ profileId: UUID, _ change: (inout ProfileAutoSwitchSettings) -> Void) {
        mutate(profileId) { change(&$0.autoSwitch) }
    }

    // MARK: - Reconcile

    /// Destructive: call it only with a trusted account list (`ProfileCoordinator` guards it).
    /// Drops unknown account ids everywhere, adds new accounts that no profile names to Default
    /// (an account may belong to no profile: one already placed stays where the user left it),
    /// marks every current account placed, prunes excluded/priority ids that left their profile. Returns the recorded vault keys that no
    /// longer belong anywhere (their account is gone, or is not a member of that profile, or the
    /// profile is gone); the caller deletes them and then calls `forgetVaultKey`.
    func reconcile(existingAccountIds: [UUID]) -> [String] {
        let existing = Set(existingAccountIds)
        var next = profiles
        for i in next.indices {
            next[i].accountIds.removeAll { !existing.contains($0) }
        }
        placeNew(existingAccountIds, in: &next)
        for i in next.indices { Self.prune(&next[i]) }
        if next != profiles { profiles = next }
        storePlaced(existing)

        return vaultKeys.filter { key in
            guard let (profileId, accountId) = Self.parseVaultKey(key) else { return false }
            guard let owner = profile(profileId) else { return true }
            return !existing.contains(accountId) || !owner.accountIds.contains(accountId)
        }.sorted()
    }

    /// The safe half of `reconcile` for an account list that cannot be trusted (unreadable or
    /// empty store): adds new accounts that no profile names to Default, removes nothing and
    /// marks nothing placed.
    func placeUnplaced(existingAccountIds: [UUID]) {
        var next = profiles
        placeNew(existingAccountIds, in: &next)
        if next != profiles { profiles = next }
    }

    /// Adds to Default each account that is new (not in `placedIds`) and in no profile. Until the
    /// placed key exists (first run of the build that added it) every account counts as new, so an
    /// account in no profile joins Default as before.
    private func placeNew(_ ids: [UUID], in profiles: inout [Profile]) {
        let placed = placedIds ?? []
        let named = Set(profiles.flatMap(\.accountIds))
        for id in ids where !placed.contains(id) && !named.contains(id) {
            profiles[0].accountIds.append(id)
        }
    }

    // MARK: - Placed accounts

    /// The accounts reconcile has already seen; nil while the key is absent (migration).
    private var placedIds: Set<UUID>? {
        defaults.object(forKey: Self.placedKey) == nil
            ? nil
            : Set((defaults.stringArray(forKey: Self.placedKey) ?? []).compactMap(UUID.init(uuidString:)))
    }

    /// Marks exactly the current accounts placed (accounts that are gone drop out).
    private func storePlaced(_ ids: Set<UUID>) {
        defaults.set(ids.map(\.uuidString).sorted(), forKey: Self.placedKey)
    }

    // MARK: - Vault keys the app has written

    private var vaultKeys: Set<String> {
        Set(defaults.stringArray(forKey: Self.vaultKeysKey) ?? [])
    }

    func recordVaultKey(_ key: String) { storeVaultKeys(vaultKeys.union([key])) }
    func forgetVaultKey(_ key: String) { storeVaultKeys(vaultKeys.subtracting([key])) }

    private func storeVaultKeys(_ keys: Set<String>) {
        if keys.isEmpty {
            defaults.removeObject(forKey: Self.vaultKeysKey)
        } else {
            defaults.set(keys.sorted(), forKey: Self.vaultKeysKey)
        }
    }

    /// Default keys are the bare account UUID; others are `<profileId>:<accountId>`.
    private static func parseVaultKey(_ key: String) -> (profile: UUID, account: UUID)? {
        let parts = key.split(separator: ":", omittingEmptySubsequences: false).map(String.init)
        switch parts.count {
        case 1:
            return UUID(uuidString: parts[0]).map { (Profile.defaultId, $0) }
        case 2:
            guard let p = UUID(uuidString: parts[0]), let a = UUID(uuidString: parts[1]) else { return nil }
            return (p, a)
        default:
            return nil
        }
    }

    // MARK: - Declined folders

    var declinedFolders: Set<String> {
        Set(defaults.stringArray(forKey: Self.declinedFoldersKey) ?? [])
    }

    func decline(folder: String) {
        defaults.set(declinedFolders.union([folder]).sorted(), forKey: Self.declinedFoldersKey)
    }

    /// True once Settings > Profiles was opened by itself to show found folders (once only).
    var foldersOffered: Bool { defaults.bool(forKey: Self.foldersOfferedKey) }

    func markFoldersOffered() { defaults.set(true, forKey: Self.foldersOfferedKey) }

    /// The rule: open the pane only on the first evaluation, and only when folders were found.
    static func shouldOpenPane(foldersOffered: Bool, hasCandidates: Bool) -> Bool {
        !foldersOffered && hasCandidates
    }

    /// Runs the one-time offer check: marks it evaluated on the first call whether or not
    /// folders were found (so a folder created later never reopens the pane), and returns
    /// whether the pane should open now.
    func evaluateFolderOffer(hasCandidates: Bool) -> Bool {
        let open = Self.shouldOpenPane(foldersOffered: foldersOffered, hasCandidates: hasCandidates)
        markFoldersOffered()
        return open
    }

    // MARK: - Persistence

    private func mutate(_ id: UUID, _ body: (inout Profile) -> Void) {
        guard let index = profiles.firstIndex(where: { $0.id == id }) else { return }
        var next = profiles
        body(&next[index])
        if next != profiles { profiles = next }
    }

    private static func prune(_ profile: inout Profile) {
        let members = Set(profile.accountIds)
        profile.autoSwitch.excluded.formIntersection(members)
        if let home = profile.autoSwitch.priorityAccountId, !members.contains(home) {
            profile.autoSwitch.priorityAccountId = nil
            profile.autoSwitch.priorityBaseline = nil
        }
    }

    private func didChangeProfiles(from old: [Profile]) {
        persistProfiles()
        if let before = old.first?.autoSwitch, before != profiles[0].autoSwitch {
            writeBackLegacy(profiles[0].autoSwitch)
        }
    }

    private func persistProfiles() {
        guard let data = try? JSONEncoder().encode(profiles) else { return }
        defaults.set(data, forKey: Self.profilesKey)
    }

    // MARK: - Legacy global Auto Switch keys

    private static func migratedDefault(_ defaults: UserDefaults) -> Profile {
        var settings = ProfileAutoSwitchSettings()
        settings.isEnabled = defaults.object(forKey: AutoSwitchSettings.enabledKey) as? Bool ?? true
        settings.fiveHourThreshold = AutoSwitchSettings.stored(
            defaults, AutoSwitchSettings.fiveHourKey,
            in: AutoSwitchSettings.fiveHourRange, default: AutoSwitchSettings.defaultFiveHour)
        settings.sevenDayThreshold = AutoSwitchSettings.stored(
            defaults, AutoSwitchSettings.sevenDayKey,
            in: AutoSwitchSettings.sevenDayRange, default: AutoSwitchSettings.defaultSevenDay)
        settings.showWidgetToggle = defaults.object(forKey: AutoSwitchSettings.showWidgetToggleKey) as? Bool ?? true
        settings.priorityAccountId = defaults.string(forKey: AutoSwitchSettings.priorityIdKey)
            .flatMap(UUID.init(uuidString:))
        if settings.priorityAccountId != nil {
            settings.priorityBaseline = (defaults.object(forKey: AutoSwitchSettings.priorityBaselineKey) as? Double)
                .map(Date.init(timeIntervalSince1970:))
        }
        settings.excluded = Set((defaults.stringArray(forKey: AutoSwitchSettings.excludedKey) ?? [])
            .compactMap(UUID.init(uuidString:)))
        let accountIds = defaults.data(forKey: AccountStore.storageKey)
            .flatMap(AccountStoreCodec.decode)?.accounts.map(\.id) ?? []
        return Profile(id: Profile.defaultId, name: "Default", configDir: nil,
                       accountIds: accountIds, autoSwitch: settings)
    }

    private func writeBackLegacy(_ s: ProfileAutoSwitchSettings) {
        defaults.set(s.isEnabled, forKey: AutoSwitchSettings.enabledKey)
        defaults.set(s.fiveHourThreshold, forKey: AutoSwitchSettings.fiveHourKey)
        defaults.set(s.sevenDayThreshold, forKey: AutoSwitchSettings.sevenDayKey)
        defaults.set(s.showWidgetToggle, forKey: AutoSwitchSettings.showWidgetToggleKey)
        if let id = s.priorityAccountId {
            defaults.set(id.uuidString, forKey: AutoSwitchSettings.priorityIdKey)
        } else {
            defaults.removeObject(forKey: AutoSwitchSettings.priorityIdKey)
        }
        if let baseline = s.priorityBaseline {
            defaults.set(baseline.timeIntervalSince1970, forKey: AutoSwitchSettings.priorityBaselineKey)
        } else {
            defaults.removeObject(forKey: AutoSwitchSettings.priorityBaselineKey)
        }
        if s.excluded.isEmpty {
            defaults.removeObject(forKey: AutoSwitchSettings.excludedKey)
        } else {
            defaults.set(s.excluded.map(\.uuidString).sorted(), forKey: AutoSwitchSettings.excludedKey)
        }
    }
}
