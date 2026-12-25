import XCTest
@testable import ClaudeDashboard

private final class FakeDesktopConfig: ClaudeDesktopConfigReadingWriting {
    var writes: [String] = []
    func readActiveGrant() throws -> (accountUuid: String, oauth: OAuthCredential)? { nil }
    func writeGrant(_ oauth: OAuthCredential, accountUuid: String, orgUuid: String) throws {
        writes.append(accountUuid)
    }
}

private final class FakeDesktopSession: ClaudeDesktopSessionWriting {
    func readSessionKey() -> String? { nil }
    func writeSession(sessionKey: String, orgUuid: String) throws {}
}

private final class FakeDesktopVault: CredentialVaulting {
    var items: [UUID: VaultEntry] = [:]
    func load(_ accountId: UUID) throws -> VaultEntry? { items[accountId] }
    func save(_ entry: VaultEntry, for accountId: UUID) throws { items[accountId] = entry }
    func delete(_ accountId: UUID) throws { items[accountId] = nil }
}

private final class FakeDesktopProcess: ClaudeDesktopProcessControlling {
    var isRunning = false
    func quit() -> Bool { isRunning = false; return true }
}

/// The browser grant: always for `email`, refresh token "rt-<email>".
private final class FakeExchange: ClaudeCodeTokenExchanging {
    let email: String
    init(email: String) { self.email = email }
    func exchange(code: String, pkce: PKCE, redirectURI: String) async throws -> VaultEntry {
        let future = Int((Date().timeIntervalSince1970 + 30 * 86400) * 1000)
        return VaultEntry(
            oauth: OAuthCredential(object: ["refreshToken": "rt-\(email)", "refreshTokenExpiresAt": future])!,
            oauthAccount: OAuthAccountJSON.canonical(["emailAddress": email])!)
    }
}

private final class FakeListener: OAuthCallbackListening {
    func start() throws -> Int { 4321 }
    func waitForCode(timeout: TimeInterval) async throws -> String { "code" }
    func cancel() {}
}

/// Manual Switch in a profile other than Default (`contract/profiles.md`): it writes only that
/// profile's slot, `.claude.json` and vault copies, holds on that profile's controller, and never
/// moves Claude Desktop. The view model over a temp home: Default signed in as a (all accounts
/// members), P at `<home>/.claude-p` signed in as b with members b, c, d; c is captured in both
/// profiles, d in none. Claude Desktop is closed and faked, with c captured for it.
@MainActor
final class ProfileSwitchTests: XCTestCase {

    private var suite: String!
    private var defaults: UserDefaults!
    private var home: URL!
    private let kc = InMemoryKeychain()
    private let desktopConfig = FakeDesktopConfig()
    private var opened: [URL] = []
    private var vm: DashboardViewModel!
    private var p: Profile!
    private var a: Account!
    private var b: Account!
    private var c: Account!
    private var d: Account!

    override func setUp() async throws {
        try await super.setUp()
        suite = StoreFixture.makeSuiteName()
        AppDefaults.shared.removeObject(forKey: AppDefaults.switchDesktopEnabledKey)
        defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        home = FileManager.default.temporaryDirectory
            .appendingPathComponent("ProfileSwitchTests-\(UUID().uuidString)")
        let pDir = home.appendingPathComponent(".claude-p")
        try FileManager.default.createDirectory(at: pDir, withIntermediateDirectories: true)

        let store = AccountStore(defaults: defaults)
        func make(_ name: String) -> Account {
            Account(id: UUID(), name: name, email: "\(name)@x.com", browserProfilePath: "Profile \(name)",
                    accountUuid: "uuid-\(name)", browser: .chrome, plan: .max5x, status: .active, source: .manual)
        }
        a = make("a"); b = make("b"); c = make("c"); d = make("d")
        for account in [a!, b!, c!, d!] { store.addAccount(account) }
        let profiles = ProfileStore(defaults: defaults, home: home.path)
        p = try profiles.add(name: "P", rawPath: pDir.path)
        profiles.addAccounts([b.id, c.id, d.id], to: p.id)

        try signIn(nil, a)
        try signIn(p.configDir, b)
        try vault(p.id).save(Self.entry("p-c", c), for: c.id)
        try vault(Profile.defaultId).save(Self.entry("d-c", c), for: c.id)

        let desktopVault = FakeDesktopVault()
        desktopVault.items[c.id] = Self.entry("desktop-c", c)
        let desktop = ClaudeDesktopSwitcher(config: desktopConfig, session: FakeDesktopSession(), vault: desktopVault,
                                            process: FakeDesktopProcess(), plainSessionKey: { $0.sessionKey },
                                            now: Date.init)
        let kc = self.kc, home = self.home!
        let switcher = { (profile: Profile, hooks: ProfileSwitcherHooks) in
            ClaudeCodeSwitcher(slot: Self.slot(kc, profile.configDir),
                               vault: ProfileCredentialVault(keychain: kc, profileId: profile.id, onSave: hooks.onVaultSave),
                               config: ClaudeConfigFile(fileURL: ConfigDirectory.claudeJSONURL(for: profile.configDir, home: home)),
                               now: Date.init, sleep: { _ in }, isCopiedChain: hooks.isCopiedChain)
        }
        let provisioner = ClaudeCodeLoginProvisioner(
            oauthClient: FakeExchange(email: "d@x.com"), makeListener: { _ in FakeListener() },
            openBrowser: { [weak self] _, _, url in self?.opened.append(url) }, browserTimeout: 1)
        vm = DashboardViewModel(
            accountStore: store,
            logStore: UsageLogStore(dbPath: home.appendingPathComponent("usage.db").path),
            ccDetector: ClaudeCodeAccountDetector(fileURL: ConfigDirectory.claudeJSONURL(for: nil, home: home)),
            ccSwitcher: switcher(profiles.defaultProfile, ProfileSwitcherHooks(onVaultSave: { _ in },
                                                                               isCopiedChain: { _, _ in false })),
            desktopSwitcher: desktop, ccProvisioner: provisioner,
            profileStore: profiles, makeProfileSwitcher: switcher,
            autoSwitchLogStore: AutoSwitchLogStore(dbPath: home.appendingPathComponent("switch.db").path),
            home: home)
        await vm.refreshAll()
    }

    override func tearDown() async throws {
        AppDefaults.shared.removeObject(forKey: AppDefaults.switchDesktopEnabledKey)
        StoreFixture.destroy(suite: suite)
        try? FileManager.default.removeItem(at: home)
        try await super.tearDown()
    }

    // MARK: Fixtures

    private static func slot(_ kc: InMemoryKeychain, _ configDir: String?) -> KeychainClaudeCodeSlot {
        KeychainClaudeCodeSlot(keychain: kc, account: "me", service: ConfigDirectory.keychainService(for: configDir))
    }

    private func slot(_ configDir: String?) -> KeychainClaudeCodeSlot { Self.slot(kc, configDir) }

    private func vault(_ profileId: UUID) -> ProfileCredentialVault {
        ProfileCredentialVault(keychain: kc, profileId: profileId, onSave: { _ in })
    }

    private func signIn(_ configDir: String?, _ account: Account) throws {
        try JSONSerialization.data(withJSONObject: ["oauthAccount": ["emailAddress": account.email!]])
            .write(to: ConfigDirectory.claudeJSONURL(for: configDir, home: home))
        try slot(configDir).overwrite(Self.credential("r-\(account.name)"))
    }

    private func signedInEmail(_ configDir: String?) -> String? {
        ClaudeCodeAccountDetector(fileURL: ConfigDirectory.claudeJSONURL(for: configDir, home: home)).activeEmail()
    }

    /// The switcher tells chains apart by `refreshTokenExpiresAt`, so each token gets its own.
    private static var deadlines = 0
    private static func credential(_ token: String) -> OAuthCredential {
        deadlines += 1
        let soon = Int((Date().timeIntervalSince1970 + 8 * 3600) * 1000)
        let later = Int((Date().timeIntervalSince1970 + 20 * 86400) * 1000) + deadlines * 1000
        return OAuthCredential(object: ["refreshToken": token, "expiresAt": soon, "refreshTokenExpiresAt": later])!
    }

    private static func entry(_ token: String, _ account: Account) -> VaultEntry {
        VaultEntry(oauth: credential(token), oauthAccount: OAuthAccountJSON.canonical(["emailAddress": account.email!])!)
    }

    private func setUsage(_ account: Account, five: Double, seven: Double) throws {
        let index = try XCTUnwrap(vm.accountStates.firstIndex { $0.id == account.id })
        vm.accountStates[index].usage = UsageData(
            fiveHour: UsageLimit(utilization: five, resetsAt: Date().addingTimeInterval(3600)),
            sevenDay: UsageLimit(utilization: seven, resetsAt: Date().addingTimeInterval(86_400)))
        vm.accountStates[index].error = nil
        vm.accountStates[index].consecutiveFailures = 0
    }

    private func pRuntime() throws -> ProfileRuntime {
        try XCTUnwrap(vm.profileCoordinator.runtimes[p.id])
    }

    // MARK: Tests

    func testRenewInProfileStoresProfileKey() async throws {
        await vm.refreshAll()
        let slotBefore = try Self.slot(kc, p.configDir).readOAuth()?.refreshToken

        let renewed = await vm.renewClaudeCodeLogin(for: d.id, in: p.id)

        XCTAssertTrue(renewed)
        XCTAssertEqual(try vault(p.id).load(d.id)?.oauth.refreshToken, "rt-d@x.com")
        XCTAssertNil(try vault(Profile.defaultId).load(d.id), "never stored under Default's key")
        XCTAssertEqual(try Self.slot(kc, p.configDir).readOAuth()?.refreshToken, slotBefore, "P's Claude Code is not switched")
    }

    func testSwitchInProfileWritesOnlyItsSlotAndJSON() async throws {
        let switched = await vm.switchClaudeCode(to: c.id, in: p.id)

        XCTAssertTrue(switched)
        XCTAssertEqual(try slot(p.configDir).readOAuth()?.refreshToken, "p-c", "P runs its own copy of c")
        XCTAssertEqual(signedInEmail(p.configDir), "c@x.com")
        XCTAssertEqual(try slot(nil).readOAuth()?.refreshToken, "r-a", "Default's slot is untouched")
        XCTAssertEqual(signedInEmail(nil), "a@x.com", "Default's .claude.json is untouched")
        XCTAssertEqual(vm.activeClaudeCodeEmail, "a@x.com")
        XCTAssertTrue(vm.profileCoordinator.isActive(c.id, in: p.id), "P's runtime was refreshed")
        XCTAssertEqual(try pRuntime().availability[c.id], .active)
        XCTAssertFalse(vm.isSwitchingClaudeCode)
    }

    func testProvisionStoresUnderProfileKey() async throws {
        XCTAssertEqual(try pRuntime().availability[d.id], .notCaptured)

        let switched = await vm.switchClaudeCode(to: d.id, in: p.id)

        XCTAssertTrue(switched)
        XCTAssertEqual(opened.count, 1, "d's browser profile opened once")
        let key = ProfileCredentialVault.key(profileId: p.id, accountId: d.id)
        XCTAssertEqual(key, "\(p.id.uuidString):\(d.id.uuidString)")
        XCTAssertNotNil(try kc.read(service: KeychainCredentialVault.service, account: key), "stored as (P, d)")
        XCTAssertNil(try kc.read(service: KeychainCredentialVault.service, account: d.id.uuidString),
                     "nothing stored under Default's key")
        XCTAssertEqual(try slot(p.configDir).readOAuth()?.refreshToken, "rt-d@x.com")
        XCTAssertEqual(try slot(nil).readOAuth()?.refreshToken, "r-a")
        // The hook records the key on the main actor, after the save.
        for _ in 0..<20 where !(defaults.stringArray(forKey: ProfileStore.vaultKeysKey) ?? []).contains(key) {
            await Task.yield()
        }
        XCTAssertTrue((defaults.stringArray(forKey: ProfileStore.vaultKeysKey) ?? []).contains(key),
                      "the save went through the profile's hooks")
    }

    /// The Switch Log row of a manual switch in P names P and both account ids; the row of a
    /// manual switch in Default has a nil profile.
    func testSwitchInProfileLogsProfileAndIds() async throws {
        try setUsage(c, five: 10, seven: 10)

        await vm.switchClaudeCode(to: c.id, in: p.id)
        await vm.switchClaudeCode(to: c.id)

        let inP = await (try pRuntime()).autoSwitch.logStore.fetch(limit: 10)
        XCTAssertEqual(inP.count, 2)
        XCTAssertEqual(inP[1].profileId, p.id)
        XCTAssertEqual(inP[1].fromId, b.id)
        XCTAssertEqual(inP[1].toId, c.id)
        XCTAssertEqual(inP[1].trigger, .manual)
        XCTAssertNil(inP[0].profileId, "Default rows carry no profile id")
        XCTAssertEqual(inP[0].fromId, a.id)
        XCTAssertEqual(inP[0].toId, c.id)
    }

    func testManualHoldIsPerProfile() async throws {
        try setUsage(c, five: 10, seven: 10)

        await vm.switchClaudeCode(to: c.id, in: p.id)

        XCTAssertEqual(try pRuntime().autoSwitch.hold?.accountId, c.id)
        XCTAssertNil(vm.autoSwitch.hold, "Default's controller holds nothing")
    }

    func testDesktopOnlyForDefault() async throws {
        // Claude Desktop needs c's claude.ai session. Set after setUp's refresh: no fetch.
        var withSession = try XCTUnwrap(c)
        withSession.orgId = "org-c"
        withSession.sessionKey = "sk-c"
        vm.accountStore.updateAccount(withSession)
        vm.switchDesktopEnabled = true

        await vm.requestSwitchClaudeCode(to: c.id, in: p.id)

        XCTAssertTrue(vm.profileCoordinator.isActive(c.id, in: p.id))
        XCTAssertNil(vm.pendingDesktopClose)
        XCTAssertTrue(desktopConfig.writes.isEmpty, "a switch in P never moves Claude Desktop")

        // The same request in Default does move it: the fixture can see a Desktop switch.
        await vm.requestSwitchClaudeCode(to: c.id)
        XCTAssertEqual(desktopConfig.writes, ["uuid-c"])
    }

    func testQuotaConfirmUsesProfilesActiveAccount() async throws {
        try setUsage(a, five: 10, seven: 10)
        try setUsage(b, five: 10, seven: 10)
        vm.switchDesktopEnabled = true

        await vm.requestSwitchClaudeCode(to: c.id, in: p.id)

        let pending = try XCTUnwrap(vm.pendingSwitch)
        XCTAssertEqual(pending.profileId, p.id)
        XCTAssertEqual(pending.message.contains("b@x.com"), true, "names P's active account, not Default's")
        XCTAssertFalse(pending.switchDesktop)

        await vm.confirmSwitch(pending)
        XCTAssertTrue(vm.profileCoordinator.isActive(c.id, in: p.id))
        XCTAssertEqual(vm.activeClaudeCodeEmail, "a@x.com")
        XCTAssertTrue(desktopConfig.writes.isEmpty)
    }

    /// Matches what a refresh produces: Default's Switch state covers its members only.
    func testDefaultSwitchKeepsAvailabilityToDefaultMembers() async throws {
        vm.profileStore.removeAccount(d.id, from: Profile.defaultId)
        await vm.refreshAll()
        XCTAssertNil(vm.switchAvailability[d.id])

        await vm.switchClaudeCode(to: c.id)

        XCTAssertEqual(vm.switchAvailability[c.id], .active)
        XCTAssertNil(vm.switchAvailability[d.id])
    }

    /// The auto path agrees with the manual one: availability covers Default's members only.
    func testDefaultAutoSwitchKeepsAvailabilityToDefaultMembers() async throws {
        vm.profileStore.removeAccount(d.id, from: Profile.defaultId)
        await vm.refreshAll()
        XCTAssertNil(vm.switchAvailability[d.id])

        try await vm.performAutoSwitch(to: c.id)

        XCTAssertEqual(vm.switchAvailability[c.id], .active)
        XCTAssertNil(vm.switchAvailability[d.id])
    }
}

/// The general dashboard's plain Switch button names the profile it acts in, unless Default.
final class ProfileSwitchTargetTests: XCTestCase {

    func testButtonHelpNamesANonDefaultProfile() {
        let work = ProfileSwitchTarget(profileId: UUID(), profileName: "Work", availability: .ready)
        XCTAssertEqual(work.buttonHelp, "Switch Work to this account. Use this account in Claude Code")

        let main = ProfileSwitchTarget(profileId: Profile.defaultId, profileName: "Default", availability: .ready)
        XCTAssertEqual(main.buttonHelp, "Use this account in Claude Code")
    }
}
