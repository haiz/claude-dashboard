import XCTest
@testable import ClaudeDashboard

/// Removing a profile's ACTIVE account: Claude Code there switches to another member first
/// (`contract/profiles.md`, "Remove from profile"). The view model over a temp home and an
/// in-memory Keychain: P at `<home>/.claude-p` is signed in as b with members b, c, d; c has a login
/// vault copy in P (ready), d has none. Nothing touches the real Keychain, folders or defaults.
@MainActor
final class ProfileRemovalSwitchTests: XCTestCase {

    private var suite: String!
    private var home: URL!
    private let kc = InMemoryKeychain()
    private var vm: DashboardViewModel!
    private var p: Profile!
    private var b: Account!
    private var c: Account!
    private var d: Account!

    override func setUp() async throws {
        try await super.setUp()
        suite = StoreFixture.makeSuiteName()
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        home = FileManager.default.temporaryDirectory
            .appendingPathComponent("ProfileRemovalSwitchTests-\(UUID().uuidString)")
        let pDir = home.appendingPathComponent(".claude-p")
        try FileManager.default.createDirectory(at: pDir, withIntermediateDirectories: true)

        let store = AccountStore(defaults: defaults)
        func make(_ name: String) -> Account {
            Account(id: UUID(), name: name, email: "\(name)@x.com", browserProfilePath: "Profile \(name)",
                    accountUuid: "uuid-\(name)", browser: .chrome, plan: .max5x, status: .active, source: .manual)
        }
        b = make("b"); c = make("c"); d = make("d")
        for account in [b!, c!, d!] { store.addAccount(account) }
        let profiles = ProfileStore(defaults: defaults, home: home.path)
        p = try profiles.add(name: "P", rawPath: pDir.path)
        profiles.addAccounts([b.id, c.id, d.id], to: p.id)

        try JSONSerialization.data(withJSONObject: ["oauthAccount": ["emailAddress": b.email!]])
            .write(to: ConfigDirectory.claudeJSONURL(for: p.configDir, home: home))
        try slot.overwrite(Self.credential("r-b"))
        try vault.save(Self.entry("p-c", c), for: c.id)

        let kc = self.kc, home = self.home!
        let switcher = { (profile: Profile, hooks: ProfileSwitcherHooks) in
            ClaudeCodeSwitcher(slot: KeychainClaudeCodeSlot(keychain: kc, account: "me",
                                                            service: ConfigDirectory.keychainService(for: profile.configDir)),
                               vault: ProfileCredentialVault(keychain: kc, profileId: profile.id, onSave: hooks.onVaultSave),
                               config: ClaudeConfigFile(fileURL: ConfigDirectory.claudeJSONURL(for: profile.configDir, home: home)),
                               now: Date.init, sleep: { _ in }, isCopiedChain: hooks.isCopiedChain)
        }
        vm = DashboardViewModel(
            accountStore: store,
            logStore: UsageLogStore(dbPath: home.appendingPathComponent("usage.db").path),
            ccDetector: ClaudeCodeAccountDetector(fileURL: ConfigDirectory.claudeJSONURL(for: nil, home: home)),
            desktopSwitcher: nil, ccProvisioner: nil,
            profileStore: profiles, makeProfileSwitcher: switcher,
            autoSwitchLogStore: AutoSwitchLogStore(dbPath: home.appendingPathComponent("switch.db").path),
            home: home)
        await vm.refreshAll()
        for account in [b!, c!, d!] { try setUsage(account, five: 10, seven: 10) }
    }

    override func tearDown() async throws {
        StoreFixture.destroy(suite: suite)
        try? FileManager.default.removeItem(at: home)
        try await super.tearDown()
    }

    // MARK: Fixtures

    private var slot: KeychainClaudeCodeSlot {
        KeychainClaudeCodeSlot(keychain: kc, account: "me", service: ConfigDirectory.keychainService(for: p.configDir))
    }

    private var vault: ProfileCredentialVault {
        ProfileCredentialVault(keychain: kc, profileId: p.id, onSave: { _ in })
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

    /// c is used up (5h at 100%, resetting at `resetsAt`).
    private func fillUp(_ account: Account, resetsAt: Date?) throws {
        let index = try XCTUnwrap(vm.accountStates.firstIndex { $0.id == account.id })
        vm.accountStates[index].usage = UsageData(
            fiveHour: UsageLimit(utilization: 100, resetsAt: resetsAt),
            sevenDay: UsageLimit(utilization: 10, resetsAt: Date().addingTimeInterval(86_400)))
    }

    /// The dialog's time rule: "HH:mm" on today's date, else "d MMM HH:mm".
    private func stamp(_ date: Date) -> String {
        let df = DateFormatter()
        df.locale = Locale(identifier: "en_US_POSIX")
        df.dateFormat = Calendar.current.isDateInToday(date) ? "HH:mm" : "d MMM HH:mm"
        return df.string(from: date)
    }

    private func state(_ account: Account) throws -> AccountUsageState {
        try XCTUnwrap(vm.accountStates.first { $0.id == account.id })
    }

    private func members() -> [UUID] { vm.profileStore.profile(p.id)?.accountIds ?? [] }

    private func signedInEmail() -> String? {
        ClaudeCodeAccountDetector(fileURL: ConfigDirectory.claudeJSONURL(for: p.configDir, home: home)).activeEmail()
    }

    private func prompt() async throws -> DashboardViewModel.RemovalPrompt {
        let found = await vm.removalPrompt(for: try state(b), from: p)
        return try XCTUnwrap(found)
    }

    // MARK: Dialog

    func testDialogNamesTheReadyMemberThatTakesOver() async throws {
        XCTAssertEqual(vm.profileCoordinator.runtimes[p.id]?.availability[d.id], .notCaptured, "d is not a candidate")

        let prompt = try await prompt()
        XCTAssertEqual(prompt.title, "Remove b@x.com from P?")
        XCTAssertEqual(prompt.message, "Claude Code in this folder will switch to c@x.com first.")
        XCTAssertEqual(prompt.confirmTitle, "Switch and Remove")
        XCTAssertEqual(prompt.replacementId, c.id)
    }

    func testDialogWithoutCandidateSaysSoAndOffersRemove() async throws {
        vm.setExcludedFromAutoSwitch(c.id, true, in: p.id)

        let prompt = try await prompt()

        XCTAssertEqual(prompt.message, "No other account can take over: the others are excluded or need a sign-in. "
                       + "Claude Code in this folder stays signed in to this account and the profile page will warn.")
        XCTAssertEqual(prompt.confirmTitle, "Remove")
        XCTAssertNil(prompt.replacementId)
    }

    func testDialogFallsBackToTheUsedUpMemberAndSaysWhenItResets() async throws {
        let resets = Date().addingTimeInterval(3 * 3600)
        try fillUp(c, resetsAt: resets)

        let prompt = try await prompt()

        XCTAssertEqual(prompt.message, "Claude Code in this folder will switch to c@x.com first. "
                       + "c@x.com is used up until \(stamp(resets)).")
        XCTAssertEqual(prompt.confirmTitle, "Switch and Remove")
        XCTAssertEqual(prompt.replacementId, c.id)
    }

    func testDialogFallbackWithoutAResetTimeStillSaysUsedUp() async throws {
        try fillUp(c, resetsAt: nil)

        let prompt = try await prompt()

        XCTAssertEqual(prompt.message, "Claude Code in this folder will switch to c@x.com first. "
                       + "c@x.com is used up or its usage is unknown.")
        XCTAssertEqual(prompt.replacementId, c.id)
    }

    func testDialogWithAnExcludedUsedUpMemberOffersNoSwitch() async throws {
        try fillUp(c, resetsAt: Date().addingTimeInterval(3600))
        vm.setExcludedFromAutoSwitch(c.id, true, in: p.id)

        let prompt = try await prompt()

        XCTAssertNil(prompt.replacementId)
        XCTAssertEqual(prompt.confirmTitle, "Remove")
    }

    func testDialogPrefersAHealthyMemberOverAUsedUpOne() async throws {
        try fillUp(c, resetsAt: Date().addingTimeInterval(60))
        let usedUp = try await prompt()
        XCTAssertEqual(usedUp.replacementId, c.id, "c is the only ready member")
        try setUsage(c, five: 10, seven: 10)
        let healthy = try await prompt()
        XCTAssertEqual(healthy.message, "Claude Code in this folder will switch to c@x.com first.")
    }

    // MARK: Confirm

    func testConfirmSwitchesToTheUsedUpFallbackThenRemoves() async throws {
        try fillUp(c, resetsAt: Date().addingTimeInterval(3600))
        let prompt = try await prompt()

        await vm.confirmRemoval(of: try state(b), from: p, as: prompt)

        XCTAssertEqual(members(), [c.id, d.id])
        XCTAssertEqual(signedInEmail(), "c@x.com")
        XCTAssertEqual(try slot.readOAuth()?.refreshToken, "p-c")
    }

    func testConfirmSwitchesThenRemoves() async throws {
        let prompt = try await prompt()

        await vm.confirmRemoval(of: try state(b), from: p, as: prompt)

        XCTAssertEqual(members(), [c.id, d.id], "b left the profile")
        XCTAssertEqual(signedInEmail(), "c@x.com", "Claude Code in P switched to c")
        XCTAssertEqual(try slot.readOAuth()?.refreshToken, "p-c")
        XCTAssertNil(try kc.read(service: KeychainCredentialVault.service,
                                 account: ProfileCredentialVault.key(profileId: p.id, accountId: b.id)),
                     "b's vault copy in P is gone")
        let rows = await vm.profileCoordinator.runtimes[p.id]!.autoSwitch.logStore.fetch(limit: 10)
        XCTAssertEqual(rows.count, 1)
        XCTAssertEqual(rows[0].profileId, p.id)
        XCTAssertEqual(rows[0].trigger, .manual)
        XCTAssertEqual(rows[0].fromId, b.id)
        XCTAssertEqual(rows[0].toId, c.id)
        XCTAssertFalse(vm.profileCoordinator.runtimes[p.id]!.isSwitching)
    }

    func testFailedSwitchKeepsTheAccountAndShowsTheSwitchError() async throws {
        let prompt = try await prompt()
        // c's login vanishes after the dialog opened: the cached availability still says ready.
        let key = ProfileCredentialVault.key(profileId: p.id, accountId: c.id)
        kc.items = kc.items.filter { !$0.key.hasSuffix("|\(key)") }

        await vm.confirmRemoval(of: try state(b), from: p, as: prompt)

        XCTAssertEqual(members(), [b.id, c.id, d.id], "nothing removed")
        XCTAssertEqual(signedInEmail(), "b@x.com")
        let message = try XCTUnwrap(vm.switchMessage)
        XCTAssertTrue(message.contains("c@x.com"), "the switch's own error: \(message)")
        XCTAssertNotEqual(message, DashboardViewModel.removalReplacementGoneMessage)
    }

    func testRefusedSwitchKeepsTheAccountAndStillExplains() async throws {
        let prompt = try await prompt()
        let runtime = try XCTUnwrap(vm.profileCoordinator.runtimes[p.id])
        XCTAssertTrue(runtime.beginSwitch(), "another switch is running in P")

        await vm.confirmRemoval(of: try state(b), from: p, as: prompt)

        XCTAssertEqual(members(), [b.id, c.id, d.id])
        XCTAssertEqual(vm.switchMessage, "Could not switch Claude Code in P. The account was not removed.")
        runtime.endSwitch()
    }

    func testTargetThatChangedAfterTheDialogStopsWithAnError() async throws {
        let prompt = try await prompt()
        XCTAssertEqual(prompt.replacementId, c.id)
        vm.setExcludedFromAutoSwitch(c.id, true, in: p.id)

        await vm.confirmRemoval(of: try state(b), from: p, as: prompt)

        XCTAssertEqual(vm.switchMessage, "The account to switch to is no longer available. Try again.")
        XCTAssertEqual(members(), [b.id, c.id, d.id])
        XCTAssertEqual(signedInEmail(), "b@x.com", "no switch happened")
    }

    func testNoCandidateConfirmRemovesWithoutSwitching() async throws {
        vm.setExcludedFromAutoSwitch(c.id, true, in: p.id)
        let prompt = try await prompt()
        XCTAssertNil(prompt.replacementId)

        await vm.confirmRemoval(of: try state(b), from: p, as: prompt)

        XCTAssertEqual(members(), [c.id, d.id])
        XCTAssertEqual(signedInEmail(), "b@x.com", "Claude Code there stays signed in to b")
        XCTAssertNil(vm.switchMessage)
    }

    func testNoCandidateDialogStillRemovesWhenACandidateAppearedSince() async throws {
        vm.setExcludedFromAutoSwitch(c.id, true, in: p.id)
        let prompt = try await prompt()
        vm.setExcludedFromAutoSwitch(c.id, false, in: p.id)

        await vm.confirmRemoval(of: try state(b), from: p, as: prompt)

        XCTAssertEqual(members(), [c.id, d.id], "the user agreed to the no-switch removal")
        XCTAssertEqual(signedInEmail(), "b@x.com")
        XCTAssertNil(vm.switchMessage)
    }

    func testAccountNoLongerActiveIsJustRemoved() async throws {
        let prompt = try await prompt()
        try JSONSerialization.data(withJSONObject: ["oauthAccount": ["emailAddress": "d@x.com"]])
            .write(to: ConfigDirectory.claudeJSONURL(for: p.configDir, home: home))
        try XCTUnwrap(vm.profileCoordinator.runtimes[p.id]).refreshActiveEmail()

        await vm.confirmRemoval(of: try state(b), from: p, as: prompt)

        XCTAssertEqual(members(), [c.id, d.id])
        XCTAssertEqual(signedInEmail(), "d@x.com")
        XCTAssertNil(vm.switchMessage)
    }
}
