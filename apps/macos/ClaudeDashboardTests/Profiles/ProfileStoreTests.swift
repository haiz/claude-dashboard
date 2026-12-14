import XCTest
@testable import ClaudeDashboard

@MainActor
final class ProfileStoreTests: XCTestCase {

    private let home = "/Users/test"
    private var suite: String!
    private var defaults: UserDefaults!

    override func setUp() {
        super.setUp()
        suite = StoreFixture.makeSuiteName()
        defaults = UserDefaults(suiteName: suite)!
    }

    override func tearDown() {
        StoreFixture.destroy(suite: suite)
        super.tearDown()
    }

    private func makeStore() -> ProfileStore { ProfileStore(defaults: defaults, home: home) }

    private func account(_ id: UUID) -> Account {
        Account(id: id, name: "acct", email: nil, browserProfilePath: "Profile 1",
                browserProfileName: nil, orgId: "org", plan: .pro, lastSynced: nil,
                status: .active, source: .browser)
    }

    private func seedAccounts(_ ids: [UUID]) throws {
        defaults.set(try JSONEncoder().encode(ids.map(account)), forKey: AccountStore.storageKey)
    }

    func testFreshInstallCreatesOnlyDefault() {
        let store = makeStore()
        XCTAssertEqual(store.profiles.count, 1)
        XCTAssertEqual(store.defaultProfile.id, Profile.defaultId)
        XCTAssertEqual(store.defaultProfile.name, "Default")
        XCTAssertNil(store.defaultProfile.configDir)
        XCTAssertTrue(store.defaultProfile.isDefault)
        XCTAssertEqual(store.selectedId, Profile.defaultId)
        XCTAssertNotNil(defaults.data(forKey: ProfileStore.profilesKey))
    }

    func testMigrationCopiesLegacyAutoSwitchKeys() throws {
        let a = UUID(), b = UUID()
        try seedAccounts([a, b])
        defaults.set(false, forKey: AutoSwitchSettings.enabledKey)
        defaults.set(80, forKey: AutoSwitchSettings.fiveHourKey)
        defaults.set(97, forKey: AutoSwitchSettings.sevenDayKey)
        defaults.set(false, forKey: AutoSwitchSettings.showWidgetToggleKey)
        defaults.set(a.uuidString, forKey: AutoSwitchSettings.priorityIdKey)
        defaults.set(1_800_000_000.0, forKey: AutoSwitchSettings.priorityBaselineKey)
        defaults.set([b.uuidString], forKey: AutoSwitchSettings.excludedKey)

        let d = makeStore().defaultProfile
        XCTAssertEqual(d.accountIds, [a, b])
        XCTAssertFalse(d.autoSwitch.isEnabled)
        XCTAssertEqual(d.autoSwitch.fiveHourThreshold, 80)
        XCTAssertEqual(d.autoSwitch.sevenDayThreshold, 97)
        XCTAssertFalse(d.autoSwitch.showWidgetToggle)
        XCTAssertEqual(d.autoSwitch.priorityAccountId, a)
        XCTAssertEqual(d.autoSwitch.priorityBaseline, Date(timeIntervalSince1970: 1_800_000_000))
        XCTAssertEqual(d.autoSwitch.excluded, [b])
        // Legacy keys stay for rollback.
        XCTAssertEqual(defaults.object(forKey: AutoSwitchSettings.fiveHourKey) as? Int, 80)
        XCTAssertEqual(defaults.object(forKey: AutoSwitchSettings.enabledKey) as? Bool, false)
        XCTAssertEqual(defaults.stringArray(forKey: AutoSwitchSettings.excludedKey), [b.uuidString])
    }

    func testMigrationOutOfRangeThresholdsUseDefaults() {
        defaults.set(10, forKey: AutoSwitchSettings.fiveHourKey)
        defaults.set(101, forKey: AutoSwitchSettings.sevenDayKey)
        let s = makeStore().defaultProfile.autoSwitch
        XCTAssertEqual(s.fiveHourThreshold, 95)
        XCTAssertEqual(s.sevenDayThreshold, 99)
    }

    func testMigrationRunsOnce() throws {
        let first = makeStore()
        try first.rename(Profile.defaultId, to: "Main")
        defaults.set(50, forKey: AutoSwitchSettings.fiveHourKey)
        let second = makeStore()
        XCTAssertEqual(second.defaultProfile.name, "Main")
        XCTAssertEqual(second.defaultProfile.autoSwitch.fiveHourThreshold, 95)
    }

    func testAddCanonicalizesAndRejects() throws {
        let store = makeStore()
        let p = try store.add(name: "Pipeline", rawPath: "~/.claude-pipeline/")
        XCTAssertEqual(p.configDir, "/Users/test/.claude-pipeline")
        XCTAssertFalse(p.isDefault)
        XCTAssertEqual(store.profiles.map(\.id), [Profile.defaultId, p.id])
        XCTAssertThrowsError(try store.add(name: "Again", rawPath: "/Users/test/.claude-pipeline")) {
            XCTAssertEqual($0 as? ProfileStoreError, .duplicatePath)
        }
        XCTAssertThrowsError(try store.add(name: "X", rawPath: "~/.claude")) {
            XCTAssertEqual($0 as? ProfileStoreError, .reservedPath)
        }
        XCTAssertThrowsError(try store.add(name: "X", rawPath: "")) {
            XCTAssertEqual($0 as? ProfileStoreError, .invalidPath)
        }
        XCTAssertThrowsError(try store.add(name: "  ", rawPath: "~/.claude-x")) {
            XCTAssertEqual($0 as? ProfileStoreError, .emptyName)
        }
        XCTAssertEqual(store.profiles.count, 2)
        XCTAssertEqual(makeStore().profiles.count, 2, "add is persisted")
    }

    func testDeleteDefaultThrows() {
        let store = makeStore()
        XCTAssertThrowsError(try store.delete(Profile.defaultId)) {
            XCTAssertEqual($0 as? ProfileStoreError, .cannotDeleteDefault)
        }
        XCTAssertEqual(store.profiles.count, 1)
    }

    func testDeleteSelectedFallsBackToDefault() throws {
        let store = makeStore()
        let p = try store.add(name: "P", rawPath: "~/.claude-p")
        store.select(p.id)
        XCTAssertEqual(store.selected.id, p.id)
        XCTAssertEqual(makeStore().selectedId, p.id, "selection is persisted")
        try store.delete(p.id)
        XCTAssertEqual(store.selectedId, Profile.defaultId)
        XCTAssertEqual(makeStore().selectedId, Profile.defaultId)
        XCTAssertEqual(store.profiles.count, 1)
    }

    func testRenameAnyProfile() throws {
        let store = makeStore()
        let p = try store.add(name: "P", rawPath: "~/.claude-p")
        try store.rename(p.id, to: "  Backend ")
        try store.rename(Profile.defaultId, to: "Main")
        XCTAssertEqual(store.profile(p.id)?.name, "Backend")
        XCTAssertEqual(store.defaultProfile.name, "Main")
        XCTAssertThrowsError(try store.rename(p.id, to: " ")) {
            XCTAssertEqual($0 as? ProfileStoreError, .emptyName)
        }
    }

    func testAccountMembershipIsPerProfile() throws {
        let a = UUID(), b = UUID()
        let store = makeStore()
        let p = try store.add(name: "P", rawPath: "~/.claude-p")
        store.addAccounts([a, b], to: Profile.defaultId)
        store.addAccounts([b, a, a], to: p.id)
        XCTAssertEqual(store.profile(p.id)?.accountIds, [b, a], "keeps order, ignores duplicates")
        XCTAssertEqual(Set(store.profiles(containing: a).map(\.id)), [Profile.defaultId, p.id])
        store.removeAccount(a, from: p.id)
        XCTAssertEqual(store.profile(p.id)?.accountIds, [b])
        XCTAssertEqual(store.defaultProfile.accountIds, [a, b])
    }

    func testReconcilePrunesAndAdoptsOrphans() throws {
        let a = UUID(), x = UUID(), c = UUID()
        let store = makeStore()
        let p = try store.add(name: "P", rawPath: "~/.claude-p")
        store.addAccounts([a, x], to: Profile.defaultId)
        store.addAccounts([a, x], to: p.id)
        store.updateAutoSwitch(p.id) {
            $0.excluded = [x, a]
            $0.priorityAccountId = x
            $0.priorityBaseline = Date(timeIntervalSince1970: 5)
        }
        store.recordVaultKey(a.uuidString)                      // Default, still member: kept
        store.recordVaultKey(x.uuidString)                      // Default, account gone
        store.recordVaultKey("\(p.id.uuidString):\(x.uuidString)")  // P, account gone
        store.recordVaultKey("\(p.id.uuidString):\(a.uuidString)")  // P, still member: kept
        store.recordVaultKey("\(p.id.uuidString):\(c.uuidString)")  // P, c not a member
        store.recordVaultKey("\(UUID().uuidString):\(a.uuidString)") // profile gone

        let stale = store.reconcile(existingAccountIds: [a, c])

        XCTAssertEqual(store.defaultProfile.accountIds, [a, c])
        XCTAssertEqual(store.profile(p.id)?.accountIds, [a], "c joins Default only")
        let ps = try XCTUnwrap(store.profile(p.id)).autoSwitch
        XCTAssertEqual(ps.excluded, [a])
        XCTAssertNil(ps.priorityAccountId)
        XCTAssertNil(ps.priorityBaseline)
        XCTAssertEqual(stale.count, 4)
        XCTAssertTrue(stale.contains(x.uuidString))
        XCTAssertTrue(stale.contains("\(p.id.uuidString):\(x.uuidString)"))
        XCTAssertTrue(stale.contains("\(p.id.uuidString):\(c.uuidString)"))
        XCTAssertFalse(stale.contains(a.uuidString))
        XCTAssertFalse(stale.contains("\(p.id.uuidString):\(a.uuidString)"))
        XCTAssertEqual(store.reconcile(existingAccountIds: [a, c]).count, 4, "keys stay until forgotten")
        stale.forEach(store.forgetVaultKey)
        XCTAssertEqual(store.reconcile(existingAccountIds: [a, c]), [])
    }

    // MARK: Placed accounts (an account may belong to no profile)

    private var placedIds: [String]? { defaults.stringArray(forKey: ProfileStore.placedKey) }

    func testNewAccountJoinsDefaultButOneRemovedFromEveryProfileStaysInNone() {
        let a = UUID(), b = UUID()
        let store = makeStore()
        _ = store.reconcile(existingAccountIds: [a])
        XCTAssertEqual(store.defaultProfile.accountIds, [a])

        store.removeAccount(a, from: Profile.defaultId)
        _ = store.reconcile(existingAccountIds: [a, b])

        XCTAssertEqual(store.defaultProfile.accountIds, [b], "b is new; a was taken out by the user")
        XCTAssertTrue(store.profiles(containing: a).isEmpty)
    }

    func testFirstRunWithoutPlacedKeyPutsEveryOrphanInDefaultAndMarksAllPlaced() throws {
        let a = UUID(), b = UUID()
        let store = makeStore()
        let p = try store.add(name: "P", rawPath: "~/.claude-p")
        store.addAccounts([b], to: p.id)
        XCTAssertNil(defaults.object(forKey: ProfileStore.placedKey))

        _ = store.reconcile(existingAccountIds: [a, b])

        XCTAssertEqual(store.defaultProfile.accountIds, [a], "today's behaviour for the first run")
        XCTAssertEqual(Set(placedIds ?? []), [a.uuidString, b.uuidString])
    }

    func testPlacedSetForgetsDeletedAccounts() {
        let a = UUID(), b = UUID()
        let store = makeStore()
        _ = store.reconcile(existingAccountIds: [a, b])
        _ = store.reconcile(existingAccountIds: [a])
        XCTAssertEqual(placedIds, [a.uuidString])
    }

    func testAccountAlreadyInAProfileIsNotAlsoPutInDefault() throws {
        let a = UUID()
        let store = makeStore()
        let p = try store.add(name: "P", rawPath: "~/.claude-p")
        _ = store.reconcile(existingAccountIds: [])      // the first run is over
        store.addAccounts([a], to: p.id)                 // the wizard's ticked profile, same turn

        _ = store.reconcile(existingAccountIds: [a])

        XCTAssertEqual(store.profile(p.id)?.accountIds, [a])
        XCTAssertEqual(store.defaultProfile.accountIds, [])
    }

    func testUntrustedPlacementAddsNewAccountsButMarksNothingPlaced() {
        let a = UUID(), b = UUID()
        let store = makeStore()
        _ = store.reconcile(existingAccountIds: [a])
        store.removeAccount(a, from: Profile.defaultId)

        store.placeUnplaced(existingAccountIds: [a, b])

        XCTAssertEqual(store.defaultProfile.accountIds, [b], "a stays in none, b is new")
        XCTAssertEqual(placedIds, [a.uuidString], "b is not marked placed from an untrusted list")
    }

    func testUntrustedPlacementBeforeTheFirstReconcileLeavesTheKeyAbsent() {
        let a = UUID()
        let store = makeStore()
        store.placeUnplaced(existingAccountIds: [a])
        XCTAssertEqual(store.defaultProfile.accountIds, [a])
        XCTAssertNil(defaults.object(forKey: ProfileStore.placedKey))
    }

    func testDefaultSettingsWriteBackToLegacyKeys() throws {
        let store = makeStore()
        let p = try store.add(name: "P", rawPath: "~/.claude-p")
        let a = UUID()
        store.addAccounts([a], to: Profile.defaultId)
        store.updateAutoSwitch(p.id) { $0.fiveHourThreshold = 60 }
        XCTAssertNil(defaults.object(forKey: AutoSwitchSettings.fiveHourKey), "other profiles leave legacy keys alone")

        store.updateAutoSwitch(Profile.defaultId) {
            $0.fiveHourThreshold = 70
            $0.isEnabled = false
            $0.priorityAccountId = a
            $0.priorityBaseline = Date(timeIntervalSince1970: 1_800_000_000)
            $0.excluded = [a]
        }
        XCTAssertEqual(defaults.object(forKey: AutoSwitchSettings.fiveHourKey) as? Int, 70)
        XCTAssertEqual(defaults.object(forKey: AutoSwitchSettings.enabledKey) as? Bool, false)
        XCTAssertEqual(defaults.string(forKey: AutoSwitchSettings.priorityIdKey), a.uuidString)
        XCTAssertEqual(defaults.object(forKey: AutoSwitchSettings.priorityBaselineKey) as? Double, 1_800_000_000)
        XCTAssertEqual(defaults.stringArray(forKey: AutoSwitchSettings.excludedKey), [a.uuidString])

        store.updateAutoSwitch(Profile.defaultId) { $0.priorityAccountId = nil; $0.priorityBaseline = nil; $0.excluded = [] }
        XCTAssertNil(defaults.string(forKey: AutoSwitchSettings.priorityIdKey))
        XCTAssertNil(defaults.object(forKey: AutoSwitchSettings.priorityBaselineKey))
        XCTAssertNil(defaults.stringArray(forKey: AutoSwitchSettings.excludedKey))
    }

    func testDeclinedFoldersPersist() {
        let store = makeStore()
        store.decline(folder: "/Users/test/.claude-old")
        store.decline(folder: "/Users/test/.claude-old")
        XCTAssertEqual(makeStore().declinedFolders, ["/Users/test/.claude-old"])
    }

    func testUnreadableProfilesAreKeptAndReplacedByDefault() {
        defaults.set(Data("not json".utf8), forKey: ProfileStore.profilesKey)
        let store = makeStore()
        XCTAssertEqual(store.profiles.map(\.id), [Profile.defaultId])
        let kept = defaults.dictionaryRepresentation().keys.filter { $0.hasPrefix("\(ProfileStore.profilesKey).unreadable.") }
        XCTAssertEqual(kept.count, 1)
    }
}
