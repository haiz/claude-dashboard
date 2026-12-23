import XCTest
@testable import ClaudeDashboard

/// The coordinator over a real store, an `InMemoryKeychain` and a temp home: Default at
/// `<home>/.claude.json` and the bare Keychain service, P at `<home>/.claude-p`.
@MainActor
final class ProfileCoordinatorTests: XCTestCase {

    private var suite: String!
    private var defaults: UserDefaults!
    private var home: URL!
    private var pDir: URL!
    private let kc = InMemoryKeychain()
    private let user = "me"
    private let a = Account(id: UUID(), name: "a", email: "a@x.com", browserProfilePath: "",
                            plan: .max5x, status: .active, source: .manual)
    private let b = Account(id: UUID(), name: "b", email: "b@x.com", browserProfilePath: "",
                            plan: .max5x, status: .active, source: .manual)
    private var accountStore: AccountStore!
    private var profileStore: ProfileStore!
    private var p: Profile!

    override func setUp() async throws {
        try await super.setUp()
        suite = StoreFixture.makeSuiteName()
        defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        home = FileManager.default.temporaryDirectory
            .appendingPathComponent("ProfileCoordinatorTests-\(UUID().uuidString)")
        pDir = home.appendingPathComponent(".claude-p")
        try FileManager.default.createDirectory(at: pDir, withIntermediateDirectories: true)
        accountStore = AccountStore(defaults: defaults)
        accountStore.addAccount(a)
        accountStore.addAccount(b)
        profileStore = ProfileStore(defaults: defaults, home: home.path)
        p = try profileStore.add(name: "P", rawPath: pDir.path)
    }

    override func tearDown() async throws {
        StoreFixture.destroy(suite: suite)
        try? FileManager.default.removeItem(at: home)
        try await super.tearDown()
    }

    // MARK: Fixtures

    private func makeCoordinator(defaultAutoSwitch: AutoSwitchController? = nil) -> ProfileCoordinator {
        let kc = self.kc, user = self.user, home = self.home!
        return ProfileCoordinator(
            profileStore: profileStore, accountStore: accountStore, keychain: kc, keychainAccount: user,
            home: home, logStore: AutoSwitchLogStore(dbPath: home.appendingPathComponent("log.db").path),
            makeSwitcher: { profile, hooks in
                ClaudeCodeSwitcher(
                    slot: KeychainClaudeCodeSlot(keychain: kc, account: user,
                                                 service: ConfigDirectory.keychainService(for: profile.configDir)),
                    vault: ProfileCredentialVault(keychain: kc, profileId: profile.id, onSave: hooks.onVaultSave),
                    config: ClaudeConfigFile(fileURL: ConfigDirectory.claudeJSONURL(for: profile.configDir, home: home)),
                    now: Date.init, sleep: { _ in }, isCopiedChain: hooks.isCopiedChain)
            },
            now: Date.init, defaultAutoSwitch: defaultAutoSwitch)
    }

    private func signIn(_ configDir: String?, as account: Account, token: String) throws {
        try JSONSerialization.data(withJSONObject: ["oauthAccount": ["emailAddress": account.email!]])
            .write(to: ConfigDirectory.claudeJSONURL(for: configDir, home: home))
        let slot = KeychainClaudeCodeSlot(keychain: kc, account: user,
                                          service: ConfigDirectory.keychainService(for: configDir))
        try slot.overwrite(try credential(token))
    }

    private func credential(_ token: String) throws -> OAuthCredential {
        try XCTUnwrap(OAuthCredential(object: ["refreshToken": token]))
    }

    private func vault(_ profileId: UUID) -> ProfileCredentialVault {
        ProfileCredentialVault(keychain: kc, profileId: profileId, onSave: { _ in })
    }

    private func saveCopy(_ account: Account, in profileId: UUID, token: String) throws {
        try vault(profileId).save(VaultEntry(oauth: try credential(token),
                                             oauthAccount: try XCTUnwrap(OAuthAccountJSON.canonical(["emailAddress": account.email!]))),
                                  for: account.id)
        profileStore.recordVaultKey(ProfileCredentialVault.key(profileId: profileId, accountId: account.id))
    }

    private var vaultKeys: [String] {
        kc.items.keys.filter { $0.hasPrefix(KeychainCredentialVault.service + "|") }
            .map { String($0.dropFirst(KeychainCredentialVault.service.count + 1)) }.sorted()
    }

    private var recordedKeys: [String] { defaults.stringArray(forKey: ProfileStore.vaultKeysKey) ?? [] }

    private func pKey(_ account: Account) -> String { "\(p.id.uuidString):\(account.id.uuidString)" }

    // MARK: Tests

    func testEachProfileReadsItsOwnClaudeJSONAndSlot() async throws {
        profileStore.addAccounts([b.id], to: p.id)
        try signIn(nil, as: a, token: "ra")
        try signIn(pDir.path, as: b, token: "rb")
        let coordinator = makeCoordinator()

        await coordinator.refreshSwitchState()

        XCTAssertTrue(coordinator.isActive(a.id, in: Profile.defaultId))
        XCTAssertTrue(coordinator.isActive(b.id, in: p.id))
        XCTAssertFalse(coordinator.isActive(a.id, in: p.id))
        XCTAssertFalse(coordinator.isActive(b.id, in: Profile.defaultId))
        XCTAssertEqual(coordinator.activeProfiles(of: a.id).map(\.id), [Profile.defaultId])
        XCTAssertEqual(coordinator.activeProfiles(of: b.id).map(\.id), [p.id])
        XCTAssertEqual(try vault(Profile.defaultId).load(a.id)?.oauth.refreshToken, "ra")
        XCTAssertEqual(try vault(p.id).load(b.id)?.oauth.refreshToken, "rb")
        XCTAssertEqual(coordinator.runtimes[p.id]?.availability[b.id], .active)
        XCTAssertEqual(coordinator.runtimes[Profile.defaultId]?.availability[a.id], .active)
    }

    func testRefreshPublishesLoginDeadlines() async throws {
        profileStore.addAccounts([a.id, b.id], to: p.id)
        try signIn(pDir.path, as: a, token: "ra")
        let deadline = Date(timeIntervalSince1970: 1_900_000_000)
        let oauth = try XCTUnwrap(OAuthCredential(object: ["refreshToken": "rb",
                                                           "refreshTokenExpiresAt": 1_900_000_000_000]))
        try vault(p.id).save(VaultEntry(oauth: oauth,
                                        oauthAccount: try XCTUnwrap(OAuthAccountJSON.canonical(["emailAddress": b.email!]))),
                             for: b.id)
        let coordinator = makeCoordinator()

        await coordinator.refreshSwitchState()

        let runtime = try XCTUnwrap(coordinator.runtimes[p.id])
        XCTAssertEqual(runtime.loginDeadlines[b.id], deadline)
        XCTAssertNil(runtime.loginDeadlines[a.id], "a's login carries no deadline")
        XCTAssertNil(coordinator.runtimes[Profile.defaultId]?.loginDeadlines[b.id])
    }

    func testCaptureOnlyForMemberAccounts() async throws {
        profileStore.addAccounts([b.id], to: p.id)
        try signIn(pDir.path, as: a, token: "ra")
        let coordinator = makeCoordinator()

        await coordinator.refreshSwitchState()

        XCTAssertNil(try vault(p.id).load(a.id))
        XCTAssertNil(coordinator.runtimes[p.id]?.availability[a.id])
        // A non-member signed in to the folder still reads as active there.
        XCTAssertTrue(coordinator.isActive(a.id, in: p.id))
    }

    func testCopiedChainIsNotSaved() async throws {
        profileStore.addAccounts([a.id], to: p.id)
        try saveCopy(a, in: Profile.defaultId, token: "r1")
        try signIn(pDir.path, as: a, token: "r1")
        let coordinator = makeCoordinator()

        await coordinator.refreshSwitchState()

        XCTAssertEqual(coordinator.runtimes[p.id]?.copiedChainFrom, Profile.defaultId)
        XCTAssertNil(try vault(p.id).load(a.id))
        XCTAssertNil(coordinator.runtimes[Profile.defaultId]?.copiedChainFrom)

        // A login of its own in the folder is saved and clears the warning.
        try signIn(pDir.path, as: a, token: "r2")
        await coordinator.refreshSwitchState()
        XCTAssertNil(coordinator.runtimes[p.id]?.copiedChainFrom)
        XCTAssertEqual(try vault(p.id).load(a.id)?.oauth.refreshToken, "r2")
    }

    func testFolderMissing() async throws {
        profileStore.addAccounts([b.id], to: p.id)
        try signIn(pDir.path, as: b, token: "rb")
        try signIn(nil, as: a, token: "ra")
        let coordinator = makeCoordinator()
        try FileManager.default.removeItem(at: pDir)

        await coordinator.refreshSwitchState()

        let runtime = try XCTUnwrap(coordinator.runtimes[p.id])
        XCTAssertTrue(runtime.folderMissing)
        XCTAssertEqual(runtime.availability, [:])
        XCTAssertNil(runtime.activeEmail)
        XCTAssertNil(try vault(p.id).load(b.id))
        XCTAssertFalse(coordinator.runtimes[Profile.defaultId]?.folderMissing ?? true)
        XCTAssertEqual(coordinator.runtimes[Profile.defaultId]?.activeEmail, "a@x.com")
        XCTAssertEqual(coordinator.runtimes[Profile.defaultId]?.availability[a.id], .active)
    }

    func testSlashVariantWarning() async throws {
        let pipeline = try profileStore.add(name: "Pipeline", rawPath: "/Users/test/.claude-pipeline")
        kc.items["Claude Code-credentials-63d29fe8|\(user)"] = Data("{}".utf8)
        let coordinator = makeCoordinator()

        await coordinator.refreshSwitchState()

        XCTAssertEqual(coordinator.runtimes[pipeline.id]?.slashVariantWarning, true)
        XCTAssertEqual(coordinator.runtimes[p.id]?.slashVariantWarning, false)
        XCTAssertEqual(coordinator.runtimes[Profile.defaultId]?.slashVariantWarning, false)

        // Once the expected entry exists the warning goes away.
        kc.items["\(ConfigDirectory.keychainService(for: "/Users/test/.claude-pipeline"))|\(user)"] = Data("{}".utf8)
        await coordinator.refreshSwitchState()
        XCTAssertEqual(coordinator.runtimes[pipeline.id]?.slashVariantWarning, false)
    }

    func testForgetRemovesAllCopies() async throws {
        profileStore.addAccounts([a.id], to: p.id)
        try saveCopy(a, in: Profile.defaultId, token: "d")
        try saveCopy(a, in: p.id, token: "p")
        try saveCopy(b, in: Profile.defaultId, token: "b")
        let coordinator = makeCoordinator()

        coordinator.forget(accountId: a.id)

        XCTAssertEqual(vaultKeys, [b.id.uuidString])
        XCTAssertFalse(recordedKeys.contains(a.id.uuidString))
        XCTAssertFalse(recordedKeys.contains(pKey(a)))
        XCTAssertTrue(recordedKeys.contains(b.id.uuidString))
    }

    func testRemoveAccountDeletesOnlyThatProfilesCopy() async throws {
        profileStore.addAccounts([a.id, b.id], to: p.id)
        try signIn(pDir.path, as: a, token: "ra")
        try saveCopy(b, in: p.id, token: "pb")
        try saveCopy(b, in: Profile.defaultId, token: "db")
        let coordinator = makeCoordinator()
        await coordinator.refreshSwitchState()

        coordinator.removeAccount(b.id, from: p.id)

        XCTAssertEqual(profileStore.profile(p.id)?.accountIds, [a.id])
        XCTAssertNil(try vault(p.id).load(b.id))
        XCTAssertFalse(recordedKeys.contains(pKey(b)))
        XCTAssertEqual(try vault(Profile.defaultId).load(b.id)?.oauth.refreshToken, "db")
        XCTAssertEqual(try vault(p.id).load(a.id)?.oauth.refreshToken, "ra")
    }

    /// Removal is always possible: the profile's active account too. Claude Code stays signed in
    /// there (the page then warns); only that profile's vault copy goes.
    func testRemoveTheProfilesActiveAccountIsAllowed() async throws {
        profileStore.addAccounts([a.id, b.id], to: p.id)
        try signIn(pDir.path, as: a, token: "ra")
        let coordinator = makeCoordinator()
        await coordinator.refreshSwitchState()
        XCTAssertTrue(coordinator.isActive(a.id, in: p.id))
        XCTAssertNotNil(try vault(p.id).load(a.id))

        coordinator.removeAccount(a.id, from: p.id)

        XCTAssertEqual(profileStore.profile(p.id)?.accountIds, [b.id])
        XCTAssertNil(try vault(p.id).load(a.id))
        XCTAssertTrue(coordinator.isActive(a.id, in: p.id), "Claude Code is still signed in to it")
    }

    func testAnAccountRemovedFromEveryProfileStaysInNoneAcrossChangesAndLaunches() async throws {
        let coordinator = makeCoordinator()
        XCTAssertEqual(profileStore.profiles(containing: a.id).map(\.id), [Profile.defaultId])

        coordinator.removeAccount(a.id, from: Profile.defaultId)   // Default, active nowhere
        let c = Account(id: UUID(), name: "c", email: "c@x.com", browserProfilePath: "",
                        plan: .max5x, status: .active, source: .manual)
        accountStore.addAccount(c)
        // AccountStore.$accounts reaches the coordinator via .receive(on: .main).
        await drainMainQueue()
        await coordinator.refreshSwitchState()

        XCTAssertTrue(profileStore.profiles(containing: a.id).isEmpty, "a stays in no profile")
        XCTAssertEqual(profileStore.profiles(containing: c.id).map(\.id), [Profile.defaultId],
                       "a never-seen account joins Default")

        profileStore = ProfileStore(defaults: defaults, home: home.path)
        _ = makeCoordinator()
        XCTAssertTrue(profileStore.profiles(containing: a.id).isEmpty, "and across a relaunch")
    }

    func testDeleteProfileKeepsFolderAndClaudeEntry() async throws {
        profileStore.addAccounts([a.id], to: p.id)
        try signIn(pDir.path, as: a, token: "ra")
        try saveCopy(b, in: Profile.defaultId, token: "db")
        let coordinator = makeCoordinator()
        await coordinator.refreshSwitchState()
        XCTAssertNotNil(try vault(p.id).load(a.id))

        try coordinator.deleteProfile(p.id)

        XCTAssertNil(profileStore.profile(p.id))
        XCTAssertNil(coordinator.runtimes[p.id])
        XCTAssertTrue(FileManager.default.fileExists(atPath: pDir.path))
        XCTAssertTrue(FileManager.default.fileExists(atPath: pDir.appendingPathComponent(".claude.json").path))
        XCTAssertNotNil(kc.items["\(ConfigDirectory.keychainService(for: pDir.path))|\(user)"])
        XCTAssertNil(try vault(p.id).load(a.id))
        XCTAssertEqual(vaultKeys, [b.id.uuidString])
        XCTAssertThrowsError(try coordinator.deleteProfile(Profile.defaultId))
    }

    func testLaunchDeletesOrphanCopiesBeforeBuildingRuntimes() throws {
        let gone = UUID()
        try saveCopy(b, in: p.id, token: "orphan")   // b is not a member of P
        let goneKey = "\(p.id.uuidString):\(gone.uuidString)"
        kc.items["\(KeychainCredentialVault.service)|\(goneKey)"] = Data("{}".utf8)
        profileStore.recordVaultKey(goneKey)

        _ = makeCoordinator()

        XCTAssertEqual(vaultKeys, [])
        XCTAssertFalse(recordedKeys.contains(pKey(b)))
        XCTAssertFalse(recordedKeys.contains(goneKey))
        // Every current account's Default key is recorded, so a later orphan is found.
        XCTAssertTrue(recordedKeys.contains(a.id.uuidString))
        XCTAssertTrue(recordedKeys.contains(b.id.uuidString))
    }

    func testAccountRemovalPrunesEveryRuntimesSettings() async throws {
        profileStore.addAccounts([a.id], to: p.id)
        let coordinator = makeCoordinator()
        let pSettings = try XCTUnwrap(coordinator.runtimes[p.id]?.autoSwitch.settings)
        pSettings.setExcluded(a.id, true)
        let defaultSettings = try XCTUnwrap(coordinator.runtimes[Profile.defaultId]?.autoSwitch.settings)
        defaultSettings.setPriority(AutoSwitchPriority(accountId: a.id, baseline: nil))
        try saveCopy(a, in: p.id, token: "pa")

        accountStore.removeAccount(id: a.id)
        // AccountStore.$accounts reaches the coordinator via .receive(on: .main).
        for _ in 0..<200 where pSettings.excluded.contains(a.id) { await Task.yield() }

        XCTAssertEqual(pSettings.excluded, [])
        XCTAssertNil(defaultSettings.priority)
        XCTAssertNil(try vault(p.id).load(a.id))
    }

    func testLaunchReconcileReloadsInjectedDefaultSettings() throws {
        let gone = UUID()
        profileStore.updateAutoSwitch(Profile.defaultId) {
            $0.excluded = [a.id, gone]
            $0.priorityAccountId = gone
        }
        // Built (and read) before the coordinator's launch reconcile prunes `gone`.
        let controller = AutoSwitchController(
            settings: AutoSwitchSettings(profileStore: profileStore, profileId: Profile.defaultId),
            logStore: AutoSwitchLogStore(dbPath: home.appendingPathComponent("default-log.db").path),
            profileId: nil)
        XCTAssertEqual(controller.settings.excluded, [a.id, gone])

        let coordinator = makeCoordinator(defaultAutoSwitch: controller)

        XCTAssertTrue(coordinator.runtimes[Profile.defaultId]?.autoSwitch === controller)
        XCTAssertEqual(controller.settings.excluded, [a.id])
        XCTAssertNil(controller.settings.priority)
        // A later write does not bring the pruned id back.
        controller.settings.setExcluded(b.id, true)
        XCTAssertEqual(profileStore.profile(Profile.defaultId)?.autoSwitch.excluded, [a.id, b.id])
    }

    // MARK: Untrusted account list (an unreadable or empty store never drives a destructive reconcile)

    /// b in Default and P with vault copies under both keys; Default excludes b and ticks a as
    /// home, P excludes b.
    private func seedMemberships() throws {
        profileStore.addAccounts([b.id], to: p.id)
        try saveCopy(b, in: Profile.defaultId, token: "db")
        try saveCopy(b, in: p.id, token: "pb")
        profileStore.updateAutoSwitch(Profile.defaultId) {
            $0.excluded = [b.id]
            $0.priorityAccountId = a.id
        }
        profileStore.updateAutoSwitch(p.id) { $0.excluded = [b.id] }
    }

    /// A relaunch over an unreadable account blob: the quarantine leaves `accounts` empty.
    private func relaunchOverUnreadableAccounts() {
        defaults.set(Data("not json".utf8), forKey: AccountStore.storageKey)
        accountStore = AccountStore(defaults: defaults)
        profileStore = ProfileStore(defaults: defaults, home: home.path)
    }

    private func assertNothingDropped(file: StaticString = #filePath, line: UInt = #line) {
        XCTAssertEqual(profileStore.profile(p.id)?.accountIds, [b.id], "P keeps b", file: file, line: line)
        XCTAssertTrue(Set(profileStore.profile(Profile.defaultId)?.accountIds ?? []).isSuperset(of: [a.id, b.id]),
                      "Default keeps a and b", file: file, line: line)
        XCTAssertEqual(profileStore.profile(Profile.defaultId)?.autoSwitch.excluded, [b.id], file: file, line: line)
        XCTAssertEqual(profileStore.profile(Profile.defaultId)?.autoSwitch.priorityAccountId, a.id, file: file, line: line)
        XCTAssertEqual(profileStore.profile(p.id)?.autoSwitch.excluded, [b.id], file: file, line: line)
        XCTAssertEqual(defaults.stringArray(forKey: AutoSwitchSettings.excludedKey), [b.id.uuidString],
                       "legacy keys not overwritten", file: file, line: line)
        XCTAssertEqual(defaults.string(forKey: AutoSwitchSettings.priorityIdKey), a.id.uuidString, file: file, line: line)
        XCTAssertEqual(vaultKeys, [b.id.uuidString, pKey(b)].sorted(), "no vault copy deleted", file: file, line: line)
        XCTAssertTrue(recordedKeys.contains(pKey(b)), file: file, line: line)
    }

    func testQuarantinedStoreLaunchKeepsMembershipsAndVault() throws {
        try seedMemberships()
        relaunchOverUnreadableAccounts()
        XCTAssertTrue(accountStore.accounts.isEmpty)

        _ = makeCoordinator()

        assertNothingDropped()
    }

    func testQuarantinedStoreAccountChangeKeepsMembershipsAndVault() async throws {
        try seedMemberships()
        relaunchOverUnreadableAccounts()
        let coordinator = makeCoordinator()
        let c = Account(id: UUID(), name: "c", email: "c@x.com", browserProfilePath: "",
                        plan: .max5x, status: .active, source: .manual)

        accountStore.addAccount(c)
        // AccountStore.$accounts reaches the coordinator via .receive(on: .main).
        await drainMainQueue()

        XCTAssertTrue(profileStore.profile(Profile.defaultId)?.accountIds.contains(c.id) ?? false,
                      "a new account is still placed in Default")
        assertNothingDropped()
        _ = coordinator
    }

    func testQuarantinedStoreRefreshKeepsMembershipsAndVault() async throws {
        try seedMemberships()
        relaunchOverUnreadableAccounts()
        let coordinator = makeCoordinator()

        await coordinator.refreshSwitchState()

        assertNothingDropped()
    }

    /// Auto switch's evaluation prunes a profile's home tick and excluded ids against the accounts
    /// it is given. Over an unreadable account blob the view model gives it none, so it must not
    /// prune, and Default must not write the empty values back over the legacy keys.
    func testQuarantinedStoreEvaluateAllKeepsHomeAndExclude() async throws {
        try seedMemberships()
        profileStore.updateAutoSwitch(p.id) { $0.priorityAccountId = b.id }
        try FileManager.default.createDirectory(at: home.appendingPathComponent(".claude"), withIntermediateDirectories: true)
        relaunchOverUnreadableAccounts()
        XCTAssertTrue(accountStore.loadWasQuarantined)
        let coordinator = makeCoordinator()
        await coordinator.refreshSwitchState()

        await coordinator.evaluateAll(accounts: { _ in [] }, perform: { _, _ in })

        assertNothingDropped()
        XCTAssertEqual(profileStore.profile(p.id)?.autoSwitch.priorityAccountId, b.id, "P keeps its home tick")
    }

    /// A trusted list still prunes: a stale home tick and excluded id (their account is gone)
    /// are dropped by the evaluation, the other profile's settings are untouched.
    func testTrustedListEvaluateAllPrunesGoneAccounts() async throws {
        try seedMemberships()
        try FileManager.default.createDirectory(at: home.appendingPathComponent(".claude"), withIntermediateDirectories: true)
        let coordinator = makeCoordinator()
        let gone = UUID()
        profileStore.updateAutoSwitch(Profile.defaultId) {
            $0.excluded = [b.id, gone]
            $0.priorityAccountId = gone
        }
        coordinator.runtimes[Profile.defaultId]?.autoSwitch.settings.reload()
        let list = { (profile: Profile) -> [AutoSwitchAccount] in
            [AutoSwitchAccount(id: self.b.id, displayName: "b", usage: nil, resetPlan: .week(nil), availability: .ready, isUsable: true,
                               isActive: false)]
        }

        await coordinator.evaluateAll(accounts: list, perform: { _, _ in })

        XCTAssertEqual(profileStore.profile(Profile.defaultId)?.autoSwitch.excluded, [b.id])
        XCTAssertNil(profileStore.profile(Profile.defaultId)?.autoSwitch.priorityAccountId)
        XCTAssertEqual(profileStore.profile(p.id)?.autoSwitch.excluded, [b.id])
    }

    /// A store of records this build cannot read (a newer schema, say): an empty list that was
    /// not quarantined. Profiles still reference accounts, so nothing is dropped.
    func testEmptyAccountListKeepsMembershipsAndVault() async throws {
        try seedMemberships()
        defaults.set(try JSONSerialization.data(withJSONObject: [["future": true]]), forKey: AccountStore.storageKey)
        accountStore = AccountStore(defaults: defaults)
        profileStore = ProfileStore(defaults: defaults, home: home.path)
        XCTAssertTrue(accountStore.accounts.isEmpty)

        let coordinator = makeCoordinator()
        await coordinator.refreshSwitchState()

        assertNothingDropped()
    }

    /// An unreadable profiles blob is backed up and the list starts over (Default only): the
    /// other profiles' vault copies stay, so restoring the backup restores their logins.
    func testUnreadableProfilesKeepOtherProfilesVaultCopies() async throws {
        profileStore.addAccounts([b.id], to: p.id)
        try saveCopy(b, in: p.id, token: "pb")
        try saveCopy(a, in: Profile.defaultId, token: "da")
        defaults.set(Data("not json".utf8), forKey: ProfileStore.profilesKey)
        profileStore = ProfileStore(defaults: defaults, home: home.path)
        XCTAssertNil(profileStore.profile(p.id))

        let coordinator = makeCoordinator()
        await coordinator.refreshSwitchState()

        XCTAssertEqual(try vault(p.id).load(b.id)?.oauth.refreshToken, "pb")
        XCTAssertTrue(recordedKeys.contains(pKey(b)))
        XCTAssertEqual(try vault(Profile.defaultId).load(a.id)?.oauth.refreshToken, "da")
    }

    // MARK: Import

    private func makeFolder(_ name: String, email: String?) throws -> URL {
        let dir = home.appendingPathComponent(name)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let json: [String: Any] = email.map { ["oauthAccount": ["emailAddress": $0]] } ?? [:]
        try JSONSerialization.data(withJSONObject: json).write(to: dir.appendingPathComponent(".claude.json"))
        return dir
    }

    func testImportNamesAndAddsKnownAccount() async throws {
        let dir = try makeFolder(".claude-backend", email: "A@X.com")
        try signIn(dir.path, as: a, token: "ra")
        let coordinator = makeCoordinator()

        let imported = try await coordinator.importFolder(dir.path)

        XCTAssertEqual(imported.name, "backend")
        XCTAssertEqual(imported.configDir, dir.path)
        XCTAssertEqual(imported.accountIds, [a.id])
        XCTAssertEqual(profileStore.profile(imported.id)?.accountIds, [a.id])
        XCTAssertEqual(try vault(imported.id).load(a.id)?.oauth.refreshToken, "ra")
        XCTAssertTrue(coordinator.isActive(a.id, in: imported.id))
        XCTAssertNil(coordinator.runtimes[imported.id]?.copiedChainFrom)
    }

    func testImportUnknownAccountCreatesEmptyProfile() async throws {
        let dir = try makeFolder(".claude-ops", email: "stranger@x.com")
        let coordinator = makeCoordinator()

        let imported = try await coordinator.importFolder(dir.path)

        XCTAssertEqual(imported.name, "ops")
        XCTAssertEqual(imported.accountIds, [])
        XCTAssertNotNil(coordinator.runtimes[imported.id])
    }

    func testImportCopiedChainRefused() async throws {
        let dir = try makeFolder(".claude-copy", email: "a@x.com")
        try saveCopy(a, in: Profile.defaultId, token: "r1")
        try signIn(dir.path, as: a, token: "r1")
        let coordinator = makeCoordinator()

        let imported = try await coordinator.importFolder(dir.path)

        XCTAssertEqual(imported.accountIds, [a.id])
        XCTAssertNil(try vault(imported.id).load(a.id))
        XCTAssertEqual(coordinator.runtimes[imported.id]?.copiedChainFrom, Profile.defaultId)
        XCTAssertEqual(try vault(Profile.defaultId).load(a.id)?.oauth.refreshToken, "r1")
    }

    func testImportRefusesAnAlreadyUsedFolder() async throws {
        let coordinator = makeCoordinator()
        do {
            _ = try await coordinator.importFolder(pDir.path)
            XCTFail("expected duplicatePath")
        } catch {
            XCTAssertEqual(error as? ProfileStoreError, .duplicatePath)
        }
    }

    func testRuntimesFollowTheProfileList() async throws {
        let coordinator = makeCoordinator()
        let defaultRuntime = try XCTUnwrap(coordinator.runtimes[Profile.defaultId])
        let q = try profileStore.add(name: "Q", rawPath: home.appendingPathComponent(".claude-q").path)

        await coordinator.refreshSwitchState()

        XCTAssertNotNil(coordinator.runtimes[q.id])
        XCTAssertTrue(coordinator.runtimes[Profile.defaultId] === defaultRuntime)
        XCTAssertEqual(coordinator.runtimes[q.id]?.folderMissing, true)
    }
}
