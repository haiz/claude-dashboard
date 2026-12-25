import XCTest
@testable import ClaudeDashboard

/// Every profile's auto switch runs in one evaluation, Default first, then creation order,
/// each seeing the accounts busy in the other profiles (`contract/profiles.md`, "Shared
/// accounts across profiles"). Coordinator over a temp home: Default at `<home>/.claude.json`
/// with transcripts under `<home>/.claude/projects`, P at `<home>/.claude-p`.
@MainActor
final class ProfileAutoSwitchTests: XCTestCase {

    private var suite: String!
    private var home: URL!
    private var pDir: URL!
    private var accountStore: AccountStore!
    private var profileStore: ProfileStore!
    private var p: Profile!
    private var accounts: [String: Account] = [:]
    /// Per account: (5h, 7d) utilization.
    private var usage: [UUID: (Double, Double)] = [:]
    /// Per profile: the accounts its auto switch sees.
    private var members: [UUID: [Account]] = [:]
    private var performed: [(profile: UUID, account: UUID)] = []
    private var evaluated: [UUID] = []

    override func setUp() async throws {
        try await super.setUp()
        suite = StoreFixture.makeSuiteName()
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        home = FileManager.default.temporaryDirectory
            .appendingPathComponent("ProfileAutoSwitchTests-\(UUID().uuidString)")
        pDir = home.appendingPathComponent(".claude-p")
        try FileManager.default.createDirectory(at: pDir, withIntermediateDirectories: true)
        accountStore = AccountStore(defaults: defaults)
        for name in ["a", "b", "c", "d", "e", "f"] {
            let account = Account(id: UUID(), name: name, email: "\(name)@x.com", browserProfilePath: "",
                                  plan: .max5x, status: .active, source: .manual)
            accountStore.addAccount(account)
            accounts[name] = account
        }
        profileStore = ProfileStore(defaults: defaults, home: home.path)
        p = try profileStore.add(name: "P", rawPath: pDir.path)
    }

    override func tearDown() async throws {
        StoreFixture.destroy(suite: suite)
        try? FileManager.default.removeItem(at: home)
        try await super.tearDown()
    }

    // MARK: Fixtures

    private func acc(_ name: String) -> Account { accounts[name]! }

    private func makeCoordinator() -> ProfileCoordinator {
        let log = AutoSwitchLogStore(dbPath: home.appendingPathComponent("log.db").path)
        let defaultController = AutoSwitchController(
            settings: AutoSwitchSettings(profileStore: profileStore, profileId: Profile.defaultId),
            logStore: log, profileId: nil, pickIndex: { _ in 0 })
        return ProfileCoordinator(
            profileStore: profileStore, accountStore: accountStore, keychain: nil, keychainAccount: "me",
            home: home, logStore: log, makeSwitcher: { _, _ in nil }, now: Date.init,
            defaultAutoSwitch: defaultController)
    }

    private func folder(_ profile: Profile) -> URL {
        profile.configDir.map { URL(fileURLWithPath: $0) } ?? home.appendingPathComponent(".claude")
    }

    private func signIn(_ profile: Profile, as account: Account) throws {
        try JSONSerialization.data(withJSONObject: ["oauthAccount": ["emailAddress": account.email!]])
            .write(to: ConfigDirectory.claudeJSONURL(for: profile.configDir, home: home))
    }

    /// A transcript written `minutesAgo` in the profile's `projects/`.
    private func touchTranscript(_ profile: Profile, minutesAgo: Double = 1) throws {
        let file = folder(profile).appendingPathComponent("projects/x/s.jsonl")
        try FileManager.default.createDirectory(at: file.deletingLastPathComponent(), withIntermediateDirectories: true)
        try Data("{}".utf8).write(to: file)
        try FileManager.default.setAttributes([.modificationDate: Date().addingTimeInterval(-minutesAgo * 60)],
                                              ofItemAtPath: file.path)
    }

    private func enable(_ coordinator: ProfileCoordinator, _ profile: Profile, _ on: Bool = true) {
        coordinator.runtimes[profile.id]!.autoSwitch.settings.isEnabled = on
    }

    /// Over threshold: 5h 96. Scores (7d resets in 3 days): 7d 10 -> 29, 50 -> 16, 80 -> 6,
    /// so with pickIndex 0 or a one-account top group the pick is deterministic.
    private func setUsage(_ name: String, five: Double, seven: Double) { usage[acc(name).id] = (five, seven) }

    private func list(_ coordinator: ProfileCoordinator, _ profile: Profile) -> [AutoSwitchAccount] {
        evaluated.append(profile.id)
        return (members[profile.id] ?? []).map { account in
            let isActive = coordinator.isActive(account.id, in: profile.id)
            let (five, seven) = usage[account.id] ?? (0, 0)
            return AutoSwitchAccount(
                id: account.id, displayName: account.email!,
                usage: UsageData(fiveHour: UsageLimit(utilization: five, resetsAt: Date().addingTimeInterval(3600)),
                                 sevenDay: UsageLimit(utilization: seven, resetsAt: Date().addingTimeInterval(3 * 86_400))),
                resetPlan: .week(Date().addingTimeInterval(3 * 86_400)), availability: isActive ? .active : .ready, isUsable: true, isActive: isActive)
        }
    }

    private func evaluateAll(_ coordinator: ProfileCoordinator) async {
        await coordinator.evaluateAll(accounts: { self.list(coordinator, $0) },
                                      perform: { self.performed.append(($0, $1)) })
    }

    private var performedPairs: [String] {
        performed.map { pair in
            let profile = pair.profile == Profile.defaultId ? "Default" : profileStore.profile(pair.profile)!.name
            let account = accounts.first { $0.value.id == pair.account }!.key
            return "\(profile)->\(account)"
        }
    }

    // MARK: Tests

    func testTwoProfilesNeverPickSameNonCriticalAccount() async throws {
        let defaultProfile = profileStore.defaultProfile
        members = [Profile.defaultId: [acc("a"), acc("c")], p.id: [acc("b"), acc("c"), acc("d")]]
        setUsage("a", five: 96, seven: 40)
        setUsage("b", five: 96, seven: 40)
        setUsage("c", five: 10, seven: 10)
        setUsage("d", five: 10, seven: 50)
        try signIn(defaultProfile, as: acc("a"))
        try signIn(p, as: acc("b"))
        try touchTranscript(defaultProfile)
        try touchTranscript(p)
        let coordinator = makeCoordinator()
        await coordinator.refreshSwitchState()
        enable(coordinator, defaultProfile)
        enable(coordinator, p)

        await evaluateAll(coordinator)

        XCTAssertEqual(performedPairs, ["Default->c", "P->d"])
    }

    func testBusyFallbackWhenNoOtherCandidate() async throws {
        let defaultProfile = profileStore.defaultProfile
        members = [Profile.defaultId: [acc("a"), acc("c")], p.id: [acc("b"), acc("c")]]
        setUsage("a", five: 96, seven: 40)
        setUsage("b", five: 96, seven: 40)
        setUsage("c", five: 10, seven: 10)
        try signIn(defaultProfile, as: acc("a"))
        try signIn(p, as: acc("b"))
        try touchTranscript(defaultProfile)
        try touchTranscript(p)
        let coordinator = makeCoordinator()
        await coordinator.refreshSwitchState()
        enable(coordinator, defaultProfile)
        enable(coordinator, p)

        await evaluateAll(coordinator)

        XCTAssertEqual(performedPairs, ["Default->c", "P->c"])
    }

    func testOrderIsDefaultThenCreation() async throws {
        let defaultProfile = profileStore.defaultProfile
        let qDir = home.appendingPathComponent(".claude-q")
        try FileManager.default.createDirectory(at: qDir, withIntermediateDirectories: true)
        let q = try profileStore.add(name: "Q", rawPath: qDir.path)
        let pool = [acc("c"), acc("d"), acc("f")]
        members = [Profile.defaultId: [acc("a")] + pool, p.id: [acc("b")] + pool, q.id: [acc("e")] + pool]
        for name in ["a", "b", "e"] { setUsage(name, five: 96, seven: 40) }
        setUsage("c", five: 10, seven: 10)
        setUsage("d", five: 10, seven: 50)
        setUsage("f", five: 10, seven: 80)
        try signIn(defaultProfile, as: acc("a"))
        try signIn(p, as: acc("b"))
        try signIn(q, as: acc("e"))
        let coordinator = makeCoordinator()
        await coordinator.refreshSwitchState()
        for profile in [defaultProfile, p!, q] { enable(coordinator, profile) }

        await evaluateAll(coordinator)

        XCTAssertEqual(evaluated, [Profile.defaultId, p.id, q.id])
        // Each decision makes its target busy for the profiles after it.
        XCTAssertEqual(performedPairs, ["Default->c", "P->d", "Q->f"])
    }

    func testBusyOnlyWhenOtherProfileInUse() async throws {
        let defaultProfile = profileStore.defaultProfile
        members = [Profile.defaultId: [acc("a"), acc("c"), acc("d")], p.id: [acc("c")]]
        setUsage("a", five: 96, seven: 40)
        setUsage("c", five: 10, seven: 10)
        setUsage("d", five: 10, seven: 50)
        try signIn(defaultProfile, as: acc("a"))
        try signIn(p, as: acc("c"))
        try touchTranscript(p, minutesAgo: 120)
        let coordinator = makeCoordinator()
        await coordinator.refreshSwitchState()
        enable(coordinator, defaultProfile)

        await evaluateAll(coordinator)
        XCTAssertEqual(performedPairs, ["Default->c"], "P is idle: its active account is not busy")

        // The same state with P in use: c is busy, Default takes d.
        performed = []
        try touchTranscript(p)
        let second = makeCoordinator()
        await second.refreshSwitchState()
        enable(second, defaultProfile)
        await evaluateAll(second)
        XCTAssertEqual(performedPairs, ["Default->d"])
    }

    func testOverlappingEvaluationsSwitchAProfileOnce() async throws {
        members = [Profile.defaultId: [acc("a")], p.id: [acc("b"), acc("c")]]
        setUsage("a", five: 10, seven: 10)
        setUsage("b", five: 96, seven: 40)
        setUsage("c", five: 10, seven: 10)
        try signIn(p, as: acc("b"))
        let coordinator = makeCoordinator()
        await coordinator.refreshSwitchState()
        enable(coordinator, p)
        let gate = Gate()
        // Like a real switch: the profile's `.claude.json` names the target once it returns.
        let pausing: (UUID, UUID) async throws -> Void = { profile, account in
            self.performed.append((profile, account))
            await gate.wait()
            try self.signIn(self.p, as: self.accounts.values.first { $0.id == account }!)
        }

        let first = Task { await coordinator.evaluateAll(accounts: { self.list(coordinator, $0) }, perform: pausing) }
        for _ in 0..<1000 where performed.isEmpty { await Task.yield() }
        XCTAssertEqual(performedPairs, ["P->c"], "the first evaluation is inside P's switch")
        let second = Task { await coordinator.evaluateAll(accounts: { self.list(coordinator, $0) }, perform: pausing) }
        for _ in 0..<200 { await Task.yield() }
        gate.open()
        await first.value
        await second.value

        XCTAssertEqual(performedPairs, ["P->c"], "an overlapping evaluation must not switch P again")
    }

    /// A profile whose switch is running (a manual Switch waiting on a browser sign-in, say) is
    /// skipped; the other profiles still switch.
    func testProfileWithSwitchInProgressIsSkipped() async throws {
        let defaultProfile = profileStore.defaultProfile
        members = [Profile.defaultId: [acc("a"), acc("c")], p.id: [acc("b"), acc("d")]]
        setUsage("a", five: 96, seven: 40)
        setUsage("b", five: 96, seven: 40)
        setUsage("c", five: 10, seven: 10)
        setUsage("d", five: 10, seven: 10)
        try signIn(defaultProfile, as: acc("a"))
        try signIn(p, as: acc("b"))
        let coordinator = makeCoordinator()
        await coordinator.refreshSwitchState()
        enable(coordinator, defaultProfile)
        enable(coordinator, p)
        let pRuntime = try XCTUnwrap(coordinator.runtimes[p.id])
        XCTAssertTrue(pRuntime.beginSwitch())
        XCTAssertFalse(pRuntime.beginSwitch(), "one switch at a time per profile")

        await evaluateAll(coordinator)
        XCTAssertEqual(performedPairs, ["Default->c"])

        pRuntime.endSwitch()
        enable(coordinator, defaultProfile, false)
        await evaluateAll(coordinator)
        XCTAssertEqual(performedPairs, ["Default->c", "P->d"])
    }

    func testFolderMissingProfileSkipped() async throws {
        let defaultProfile = profileStore.defaultProfile
        members = [Profile.defaultId: [acc("a"), acc("c"), acc("d")], p.id: [acc("b"), acc("d")]]
        setUsage("a", five: 96, seven: 40)
        setUsage("b", five: 96, seven: 40)
        setUsage("c", five: 10, seven: 10)
        setUsage("d", five: 10, seven: 50)
        try signIn(defaultProfile, as: acc("a"))
        try signIn(p, as: acc("c"))
        try touchTranscript(p)
        let coordinator = makeCoordinator()
        enable(coordinator, p)
        enable(coordinator, defaultProfile)
        try FileManager.default.removeItem(at: pDir)
        await coordinator.refreshSwitchState()
        XCTAssertEqual(coordinator.runtimes[p.id]?.folderMissing, true)

        await evaluateAll(coordinator)

        XCTAssertEqual(evaluated, [Profile.defaultId])
        XCTAssertEqual(performedPairs, ["Default->c"], "a missing folder is never in use")
    }
}

/// Holds every `wait()` until `open()`.
@MainActor
private final class Gate {
    private var waiters: [CheckedContinuation<Void, Never>] = []
    private var isOpen = false

    func wait() async {
        guard !isOpen else { return }
        await withCheckedContinuation { waiters.append($0) }
    }

    func open() {
        isOpen = true
        waiters.forEach { $0.resume() }
        waiters = []
    }
}

// MARK: - View model wiring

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

/// The view model over a temp home: Default (a active) through the injected switcher, P
/// (b active, c captured) through `makeProfileSwitcher`, Claude Desktop closed and faked.
@MainActor
final class ProfileAutoSwitchViewModelTests: XCTestCase {

    private var suite: String!
    private var home: URL!
    private let kc = InMemoryKeychain()
    private let desktopConfig = FakeDesktopConfig()
    private var vm: DashboardViewModel!
    private var p: Profile!
    private var a: Account!
    private var b: Account!
    private var c: Account!

    override func setUp() async throws {
        try await super.setUp()
        suite = StoreFixture.makeSuiteName()
        AppDefaults.shared.removeObject(forKey: AppDefaults.autoSwitchDesktopEnabledKey)
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        home = FileManager.default.temporaryDirectory
            .appendingPathComponent("ProfileAutoSwitchViewModelTests-\(UUID().uuidString)")
        let pDir = home.appendingPathComponent(".claude-p")
        try FileManager.default.createDirectory(at: pDir, withIntermediateDirectories: true)

        let store = AccountStore(defaults: defaults)
        func make(_ name: String) -> Account {
            Account(id: UUID(), name: name, email: "\(name)@x.com", browserProfilePath: "",
                    accountUuid: "uuid-\(name)", plan: .max5x, status: .active, source: .manual)
        }
        a = make("a"); b = make("b"); c = make("c")
        for account in [a!, b!, c!] { store.addAccount(account) }
        let profiles = ProfileStore(defaults: defaults, home: home.path)
        p = try profiles.add(name: "P", rawPath: pDir.path)
        profiles.addAccounts([b.id, c.id], to: p.id)

        let kc = self.kc, home = self.home!
        func slot(_ configDir: String?) -> KeychainClaudeCodeSlot {
            KeychainClaudeCodeSlot(keychain: kc, account: "me", service: ConfigDirectory.keychainService(for: configDir))
        }
        func signIn(_ configDir: String?, _ account: Account) throws {
            try JSONSerialization.data(withJSONObject: ["oauthAccount": ["emailAddress": account.email!]])
                .write(to: ConfigDirectory.claudeJSONURL(for: configDir, home: home))
            try slot(configDir).overwrite(Self.credential("r-\(account.name)"))
        }
        try signIn(nil, a)
        try signIn(pDir.path, b)
        try ProfileCredentialVault(keychain: kc, profileId: p.id, onSave: { _ in })
            .save(VaultEntry(oauth: Self.credential("p-c"),
                             oauthAccount: XCTUnwrap(OAuthAccountJSON.canonical(["emailAddress": "c@x.com"]))),
                  for: c.id)
        // Default could switch to c too: a P switch routed through Default's path would show.
        try ProfileCredentialVault(keychain: kc, profileId: Profile.defaultId, onSave: { _ in })
            .save(VaultEntry(oauth: Self.credential("d-c"),
                             oauthAccount: XCTUnwrap(OAuthAccountJSON.canonical(["emailAddress": "c@x.com"]))),
                  for: c.id)

        let desktopVault = FakeDesktopVault()
        desktopVault.items[c.id] = try VaultEntry(oauth: Self.credential("desktop-c"),
                                              oauthAccount: XCTUnwrap(OAuthAccountJSON.canonical(["emailAddress": "c@x.com"])))
        let desktop = ClaudeDesktopSwitcher(config: desktopConfig, session: FakeDesktopSession(), vault: desktopVault,
                                            process: FakeDesktopProcess(), plainSessionKey: { $0.sessionKey },
                                            now: Date.init)
        let defaultConfig = ConfigDirectory.claudeJSONURL(for: nil, home: home)
        let switcher = { (profile: Profile, hooks: ProfileSwitcherHooks) in
            ClaudeCodeSwitcher(slot: slot(profile.configDir),
                               vault: ProfileCredentialVault(keychain: kc, profileId: profile.id, onSave: hooks.onVaultSave),
                               config: ClaudeConfigFile(fileURL: ConfigDirectory.claudeJSONURL(for: profile.configDir, home: home)),
                               now: Date.init, sleep: { _ in }, isCopiedChain: hooks.isCopiedChain)
        }
        vm = DashboardViewModel(
            accountStore: store,
            logStore: UsageLogStore(dbPath: home.appendingPathComponent("usage.db").path),
            ccDetector: ClaudeCodeAccountDetector(fileURL: defaultConfig),
            ccSwitcher: switcher(profiles.defaultProfile, ProfileSwitcherHooks(onVaultSave: { _ in },
                                                                               isCopiedChain: { _, _ in false })),
            desktopSwitcher: desktop, profileStore: profiles, makeProfileSwitcher: switcher,
            autoSwitchLogStore: AutoSwitchLogStore(dbPath: home.appendingPathComponent("switch.db").path),
            home: home)
        await vm.refreshAll()
        vm.autoSwitchDesktopEnabled = true
    }

    override func tearDown() async throws {
        AppDefaults.shared.removeObject(forKey: AppDefaults.autoSwitchDesktopEnabledKey)
        StoreFixture.destroy(suite: suite)
        try? FileManager.default.removeItem(at: home)
        try await super.tearDown()
    }

    /// The switcher tells chains apart by `refreshTokenExpiresAt`, so each token gets its own.
    private static var deadlines = 0
    private static func credential(_ token: String) -> OAuthCredential {
        deadlines += 1
        let soon = Int((Date().timeIntervalSince1970 + 8 * 3600) * 1000)
        let later = Int((Date().timeIntervalSince1970 + 20 * 86400) * 1000) + deadlines * 1000
        return OAuthCredential(object: ["refreshToken": token, "expiresAt": soon, "refreshTokenExpiresAt": later])!
    }

    private func setUsage(_ account: Account, five: Double, seven: Double) throws {
        let index = try XCTUnwrap(vm.accountStates.firstIndex { $0.id == account.id })
        vm.accountStates[index].usage = UsageData(
            fiveHour: UsageLimit(utilization: five, resetsAt: Date().addingTimeInterval(3600)),
            sevenDay: UsageLimit(utilization: seven, resetsAt: Date().addingTimeInterval(86_400)))
        vm.accountStates[index].error = nil
        vm.accountStates[index].consecutiveFailures = 0
    }

    private func pSettings() throws -> AutoSwitchSettings {
        try XCTUnwrap(vm.profileCoordinator.runtimes[p.id]?.autoSwitch.settings)
    }

    func testFastPollCoversEveryActiveAccount() async throws {
        XCTAssertTrue(vm.profileCoordinator.isActive(b.id, in: p.id))
        // Warning zone (5h >= 92 with the 95 default), below the threshold.
        try setUsage(a, five: 93, seven: 10)
        try setUsage(b, five: 93, seven: 10)
        try setUsage(c, five: 10, seven: 10)
        vm.autoSwitchSettings.isEnabled = true
        try pSettings().isEnabled = true

        XCTAssertEqual(vm.autoSwitchPollIds, [a.id, b.id])

        try pSettings().isEnabled = false
        XCTAssertEqual(vm.autoSwitchPollIds, [a.id], "a profile with auto switch off is not polled")
    }

    /// The account-page controls are Default's: an account that is only in P gets none, and
    /// nothing they write would survive Default's member-only pruning.
    func testAccountPageControlsIgnoreNonDefaultMembers() async throws {
        vm.profileStore.removeAccount(b.id, from: Profile.defaultId)
        try setUsage(a, five: 10, seven: 10)
        try setUsage(b, five: 10, seven: 10)
        vm.autoSwitchSettings.isEnabled = true
        let stateB = try XCTUnwrap(vm.accountStates.first { $0.id == b.id })
        let excludedBefore = vm.autoSwitchSettings.excluded

        XCTAssertFalse(vm.canTickPriority(stateB))
        XCTAssertFalse(vm.showsPriorityControl(stateB))
        vm.togglePriority(for: b.id)
        XCTAssertNil(vm.autoSwitchSettings.priority)
        vm.setExcludedFromAutoSwitch(b.id, true)
        XCTAssertEqual(vm.autoSwitchSettings.excluded, excludedBefore)
        XCTAssertFalse(vm.isExcludedFromAutoSwitch(b.id))
    }

    func testAccountPageControlsWorkForDefaultMembers() async throws {
        try setUsage(a, five: 10, seven: 10)
        vm.autoSwitchSettings.isEnabled = true
        let stateA = try XCTUnwrap(vm.accountStates.first { $0.id == a.id })

        XCTAssertTrue(vm.canTickPriority(stateA))
        XCTAssertTrue(vm.showsPriorityControl(stateA))
        vm.togglePriority(for: a.id)
        XCTAssertEqual(vm.autoSwitchSettings.priority?.accountId, a.id)
        vm.setExcludedFromAutoSwitch(a.id, true)
        XCTAssertTrue(vm.isExcludedFromAutoSwitch(a.id))
    }

    func testDesktopFollowsDefaultOnly() async throws {
        try setUsage(a, five: 10, seven: 10)
        try setUsage(b, five: 96, seven: 40)
        try setUsage(c, five: 10, seven: 10)
        try pSettings().isEnabled = true

        await vm.runAutoSwitch()

        let pSlot = KeychainClaudeCodeSlot(keychain: kc, account: "me",
                                           service: ConfigDirectory.keychainService(for: p.configDir))
        XCTAssertEqual(try pSlot.readOAuth()?.refreshToken, "p-c", "P moved to c")
        XCTAssertTrue(vm.profileCoordinator.isActive(c.id, in: p.id))
        XCTAssertEqual(vm.activeClaudeCodeEmail, "a@x.com", "Default did not move")
        XCTAssertTrue(desktopConfig.writes.isEmpty)
        let logged = await vm.autoSwitch.logStore.fetch(limit: 20)
        XCTAssertFalse(logged.contains { $0.reason == "Desktop look-ahead" }, "no Desktop look-ahead for P")
    }
}
