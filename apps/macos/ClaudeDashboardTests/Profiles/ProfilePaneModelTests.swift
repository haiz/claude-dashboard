import XCTest
@testable import ClaudeDashboard

/// What the sidebar's Profiles section and the profile pane read from the view model: a
/// profile's member cards, the Auto Switch controls bound to that profile (not Default's),
/// removal rules and the warnings under the header. Over temp dirs and a suite of its own;
/// no switcher exists under XCTest.
@MainActor
final class ProfilePaneModelTests: XCTestCase {

    private var suite: String!
    private var home: URL!
    private var pDir: URL!
    private var vm: DashboardViewModel!
    private var p: Profile!
    private var a: Account!
    private var b: Account!
    private var c: Account!

    override func setUp() async throws {
        try await super.setUp()
        suite = StoreFixture.makeSuiteName()
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        home = FileManager.default.temporaryDirectory
            .appendingPathComponent("ProfilePaneModelTests-\(UUID().uuidString)")
        pDir = home.appendingPathComponent(".claude-p")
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
        profiles.addAccounts([c.id, b.id], to: p.id)
        vm = DashboardViewModel(
            accountStore: store,
            logStore: UsageLogStore(dbPath: home.appendingPathComponent("usage.db").path),
            ccDetector: ClaudeCodeAccountDetector(fileURL: ConfigDirectory.claudeJSONURL(for: nil, home: home)),
            profileStore: profiles,
            autoSwitchLogStore: AutoSwitchLogStore(dbPath: home.appendingPathComponent("switch.db").path),
            home: home)
        // The store's first emission re-syncs the states on the next main-queue turn; let it land first.
        try await Task.sleep(nanoseconds: 50_000_000)
        // Burn-rate order as the dashboard shows it: c, a, b.
        vm.accountStates = [c, a, b].map { AccountUsageState(id: $0.id, account: $0) }
    }

    override func tearDown() async throws {
        StoreFixture.destroy(suite: suite)
        try? FileManager.default.removeItem(at: home)
        try await super.tearDown()
    }

    private func signIn(_ account: Account) throws {
        try JSONSerialization.data(withJSONObject: ["oauthAccount": ["emailAddress": account.email!]])
            .write(to: ConfigDirectory.claudeJSONURL(for: p.configDir, home: home))
        try XCTUnwrap(vm.profileCoordinator.runtimes[p.id]).refreshActiveEmail()
    }

    private func setUsage(_ account: Account) throws {
        let index = try XCTUnwrap(vm.accountStates.firstIndex { $0.id == account.id })
        vm.accountStates[index].usage = UsageData(
            fiveHour: UsageLimit(utilization: 10, resetsAt: Date().addingTimeInterval(3600)),
            sevenDay: UsageLimit(utilization: 10, resetsAt: Date().addingTimeInterval(86_400)))
    }

    private func pSettings() throws -> AutoSwitchSettings {
        try XCTUnwrap(vm.autoSwitchSettings(for: p.id))
    }

    // MARK: Members

    func testAccountStatesInProfileAreMembersOnlyInDashboardOrder() {
        XCTAssertEqual(vm.accountStates(in: p.id).map(\.id), [c.id, b.id],
                       "members only, ordered like accountStates, not like the profile's list")
        XCTAssertEqual(vm.accountStates(in: Profile.defaultId).map(\.id), [c.id, a.id, b.id])
        XCTAssertEqual(vm.accountStates(in: UUID()).map(\.id), [], "an unknown profile has no cards")
    }

    func testAccountsAvailableToAddAreTheNonMembers() {
        XCTAssertEqual(vm.accountsAvailableToAdd(to: p.id).map(\.id), [a.id])
        XCTAssertEqual(vm.accountsAvailableToAdd(to: Profile.defaultId).map(\.id), [])
    }

    func testLaunchOpensOnTheDashboard() {
        XCTAssertEqual(vm.selection, .dashboard)
    }

    func testSelectionFallsBackToDashboardWhenItsProfileIsDeleted() async throws {
        vm.selectFromSidebar(.profile(p.id))
        XCTAssertEqual(vm.selection, .profile(p.id))
        try vm.profileCoordinator.deleteProfile(p.id)
        for _ in 0..<100 where vm.selection != .dashboard { try await Task.sleep(nanoseconds: 20_000_000) }
        XCTAssertEqual(vm.selection, .dashboard)
    }

    func testProfileRowHasNoStaticStyle() {
        XCTAssertNil(SidebarItem.profile(p.id).style)
    }

    // MARK: Auto Switch controls bound to the profile

    func testExcludeWritesThatProfilesSettingsOnly() throws {
        vm.setExcludedFromAutoSwitch(b.id, true, in: p.id)
        XCTAssertTrue(vm.isExcludedFromAutoSwitch(b.id, in: p.id))
        XCTAssertEqual(try pSettings().excluded, [b.id])
        XCTAssertTrue(vm.autoSwitchSettings.excluded.isEmpty, "Default's settings are untouched")
        XCTAssertFalse(vm.isExcludedFromAutoSwitch(b.id))
    }

    func testExcludeIgnoresAnAccountThatIsNotAMember() throws {
        vm.setExcludedFromAutoSwitch(a.id, true, in: p.id)
        XCTAssertTrue(try pSettings().excluded.isEmpty)
    }

    func testHomeTickIsPerProfile() throws {
        try setUsage(b)
        try signIn(b)
        try pSettings().isEnabled = true
        let state = try XCTUnwrap(vm.accountStates.first { $0.id == b.id })

        XCTAssertTrue(vm.showsPriorityControl(state, in: p.id), "b is active in P, so it can be ticked")
        vm.togglePriority(for: b.id, in: p.id)
        XCTAssertTrue(vm.isPriorityTarget(b.id, in: p.id))
        XCTAssertEqual(try pSettings().priority?.accountId, b.id)
        XCTAssertNil(vm.autoSwitchSettings.priority, "Default's home tick is untouched")
        vm.togglePriority(for: b.id, in: p.id)
        XCTAssertNil(try pSettings().priority)
    }

    func testHomeTickIsHiddenWhileThatProfilesAutoSwitchIsOff() throws {
        try setUsage(b)
        try signIn(b)
        try pSettings().isEnabled = false
        let state = try XCTUnwrap(vm.accountStates.first { $0.id == b.id })
        XCTAssertFalse(vm.showsPriorityControl(state, in: p.id))
    }

    func testHomeTickIsRefusedForANonMember() throws {
        let stateA = try XCTUnwrap(vm.accountStates.first { $0.id == a.id })
        try pSettings().isEnabled = true
        XCTAssertFalse(vm.showsPriorityControl(stateA, in: p.id))
        vm.togglePriority(for: a.id, in: p.id)
        XCTAssertNil(try pSettings().priority)
    }

    // MARK: Removal

    func testRemovalIsBlockedWhileTheAccountIsActiveInThatProfile() throws {
        try signIn(b)
        XCTAssertEqual(vm.removalBlock(for: b.id, from: p.id), "Switch this profile to another account first")
        XCTAssertNil(vm.removalBlock(for: c.id, from: p.id))
    }

    func testDefaultKeepsAnAccountThatIsInNoOtherProfile() {
        // a is only in Default: it would come back at the next reconcile.
        XCTAssertNotNil(vm.removalBlock(for: a.id, from: Profile.defaultId))
        // b is in P too.
        XCTAssertNil(vm.removalBlock(for: b.id, from: Profile.defaultId))
    }

    // MARK: Warnings

    private func warnings(configDir: String? = "/Users/me/.claude-p", folderMissing: Bool = false,
                          slashVariant: Bool = false, copiedFrom: String? = nil, activeEmail: String? = nil,
                          members: [Account]? = nil) -> [ProfileWarning] {
        ProfileWarning.make(configDir: configDir, folderMissing: folderMissing, slashVariant: slashVariant,
                            copiedFromName: copiedFrom, activeEmail: activeEmail,
                            members: members ?? [b], accounts: [a, b, c])
    }

    func testNoWarningsForAHealthyProfile() {
        XCTAssertEqual(warnings(activeEmail: "B@X.com"), [], "a member matches case-insensitively")
        XCTAssertEqual(warnings(activeEmail: nil), [])
    }

    func testWarningTexts() {
        XCTAssertEqual(warnings(folderMissing: true).map(\.message), ["Folder not found: /Users/me/.claude-p"])
        XCTAssertEqual(warnings(slashVariant: true).map(\.message), [
            "Claude Code may be using '/Users/me/.claude-p/' (with a trailing slash). Launch it with the line above."])
        XCTAssertEqual(warnings(copiedFrom: "Default").map(\.message), [
            "This folder's login was copied from Default. Sign in again in this folder."])
    }

    func testActiveAccountNotInTheProfile() {
        let known = warnings(activeEmail: "a@x.com")
        XCTAssertEqual(known, [.activeNotMember(email: "a@x.com", knownAccountId: a.id)])
        XCTAssertEqual(known.map(\.message), ["Claude Code here uses a@x.com, which is not in this profile."])
        let unknown = warnings(activeEmail: "z@x.com")
        XCTAssertEqual(unknown, [.activeNotMember(email: "z@x.com", knownAccountId: nil)])
        XCTAssertEqual(unknown.map(\.message), ["Signed in as z@x.com, not in your accounts. Add it first."])
    }

    func testWarningsKeepTheirOrder() {
        let list = warnings(slashVariant: true, copiedFrom: "Default", activeEmail: "a@x.com")
        XCTAssertEqual(list.count, 3)
        XCTAssertEqual(list.first, .slashVariant(path: "/Users/me/.claude-p"))
    }

    func testViewModelWarnsAboutASignedInNonMember() throws {
        try signIn(a)
        XCTAssertEqual(vm.profileWarnings(for: p), [.activeNotMember(email: "a@x.com", knownAccountId: a.id)])
        try signIn(b)
        XCTAssertEqual(vm.profileWarnings(for: p), [])
    }

    func testViewModelReportsAMissingFolder() async throws {
        try FileManager.default.removeItem(at: pDir)
        let runtime = try XCTUnwrap(vm.profileCoordinator.runtimes[p.id])
        await runtime.refresh(members: [])
        XCTAssertEqual(vm.profileWarnings(for: p), [.folderMissing(path: pDir.path)])
    }
}
