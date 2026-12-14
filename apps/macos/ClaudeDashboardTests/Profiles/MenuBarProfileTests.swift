import Combine
import XCTest
@testable import ClaudeDashboard

/// What the menu bar label, the popover and the general dashboard read once profiles exist
/// (`contract/profiles.md`): the label follows the SELECTED profile's active account, else its
/// top account by burn rate; a pinned account wins only inside the selected profile; chips name
/// the profiles an account is active in; Switch targets are the profiles that contain it.
/// Over temp dirs and a suite of its own; no switcher exists under XCTest.
@MainActor
final class MenuBarProfileTests: XCTestCase {

    private var suite: String!
    private var home: URL!
    private var pDir: URL!
    private var vm: DashboardViewModel!
    private var p: Profile!
    private var a: Account!
    private var b: Account!
    private var c: Account!
    private var cancellables = Set<AnyCancellable>()

    override func setUp() async throws {
        try await super.setUp()
        suite = StoreFixture.makeSuiteName()
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        home = FileManager.default.temporaryDirectory
            .appendingPathComponent("MenuBarProfileTests-\(UUID().uuidString)")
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
        profiles.addAccounts([c.id, b.id], to: p.id)   // Default holds a, b, c
        vm = DashboardViewModel(
            accountStore: store,
            logStore: UsageLogStore(dbPath: home.appendingPathComponent("usage.db").path),
            ccDetector: ClaudeCodeAccountDetector(fileURL: ConfigDirectory.claudeJSONURL(for: nil, home: home)),
            profileStore: profiles,
            autoSwitchLogStore: AutoSwitchLogStore(dbPath: home.appendingPathComponent("switch.db").path),
            home: home)
        // Burn-rate order as the dashboard shows it: a, c, b; every account has usage.
        // The store's first emission re-syncs the states on the next main-queue turn; let it land first.
        await drainMainQueue()
        vm.accountStates = [a, c, b].map { AccountUsageState(id: $0.id, account: $0, usage: Self.usage()) }
    }

    override func tearDown() async throws {
        cancellables.removeAll()
        StoreFixture.destroy(suite: suite)
        try? FileManager.default.removeItem(at: home)
        try await super.tearDown()
    }

    private static func usage() -> UsageData {
        UsageData(fiveHour: UsageLimit(utilization: 10, resetsAt: Date().addingTimeInterval(3600)),
                  sevenDay: UsageLimit(utilization: 10, resetsAt: Date().addingTimeInterval(86_400)))
    }

    /// Claude Code in P is signed in as `account`.
    private func signInP(_ account: Account) throws {
        try JSONSerialization.data(withJSONObject: ["oauthAccount": ["emailAddress": account.email!]])
            .write(to: ConfigDirectory.claudeJSONURL(for: p.configDir, home: home))
        try XCTUnwrap(vm.profileCoordinator.runtimes[p.id]).refreshActiveEmail()
    }

    private func pin(_ account: Account) throws {
        let index = try XCTUnwrap(vm.accountStates.firstIndex { $0.id == account.id })
        vm.accountStates[index].account.isPinned = true
    }

    // MARK: Menu bar state

    func testSelectedProfilesActiveAccountIsTheMenuBarAccount() throws {
        try signInP(b)
        vm.profileStore.select(p.id)
        XCTAssertEqual(vm.menuBarState?.id, b.id, "b is active in P, though c leads P's burn-rate order")
    }

    func testSelectedProfileWithoutActiveAccountFallsBackToItsTopAccount() {
        vm.profileStore.select(p.id)
        XCTAssertEqual(vm.menuBarState?.id, c.id, "no login in P: its top member, not the dashboard's a")
    }

    func testPinnedNonMemberIsIgnored() throws {
        try pin(a)
        try signInP(b)
        vm.profileStore.select(p.id)
        XCTAssertEqual(vm.menuBarState?.id, b.id, "a is pinned but is not in P")
    }

    func testPinnedMemberWinsOverTheActiveAccount() throws {
        try signInP(b)
        try pin(c)
        vm.profileStore.select(p.id)
        XCTAssertEqual(vm.menuBarState?.id, c.id)
    }

    func testChangingTheSelectedProfileMovesTheMenuBar() throws {
        try signInP(b)
        XCTAssertEqual(vm.menuBarState?.id, a.id, "Default has no login here: its top account")
        var changes = 0
        vm.objectWillChange.sink { changes += 1 }.store(in: &cancellables)
        vm.profileStore.select(p.id)
        XCTAssertEqual(vm.menuBarState?.id, b.id)
        XCTAssertGreaterThan(changes, 0, "views observe the view model only; the selection must reach them")
        vm.profileStore.select(Profile.defaultId)
        XCTAssertEqual(vm.menuBarState?.id, a.id)
    }

    func testSyncFailingFollowsTheSelectedProfilesAccount() throws {
        try signInP(b)
        let index = try XCTUnwrap(vm.accountStates.firstIndex { $0.id == b.id })
        vm.accountStates[index].consecutiveFailures = DashboardViewModel.menuBarSyncFailureThreshold
        XCTAssertFalse(vm.menuBarSyncFailing, "Default shows a")
        vm.profileStore.select(p.id)
        XCTAssertTrue(vm.menuBarSyncFailing, "P shows b")
    }

    func testEmptySelectedProfileHasNoMenuBarAccount() throws {
        let empty = try vm.profileStore.add(name: "Empty", rawPath: home.appendingPathComponent(".claude-e").path)
        vm.profileStore.select(empty.id)
        XCTAssertNil(vm.menuBarState)
    }

    // MARK: Chips and Switch targets

    func testActiveProfilesNameEveryProfileTheAccountIsActiveIn() throws {
        try signInP(b)
        let state = try XCTUnwrap(vm.accountStates.first { $0.id == b.id })
        XCTAssertEqual(vm.activeProfiles(of: state).map(\.id), [p.id])
        let other = try XCTUnwrap(vm.accountStates.first { $0.id == a.id })
        XCTAssertEqual(vm.activeProfiles(of: other).map(\.id), [])
    }

    func testSwitchTargetsAreTheContainingProfilesWhereSwitchIsOffered() {
        let def = vm.profileStore.defaultProfile
        let availability: [UUID: SwitchAvailability] = [def.id: .ready, p.id: .active]
        let both = ProfileSwitchTarget.targets(in: [def, p]) { availability[$0.id] }
        XCTAssertEqual(both.map(\.profileId), [def.id], ".active offers no Switch")
        let ready = ProfileSwitchTarget.targets(in: [def, p]) { _ in .ready }
        XCTAssertEqual(ready.map(\.profileName), ["Default", "P"])
        XCTAssertEqual(ProfileSwitchTarget.targets(in: [def]) { _ in nil }.count, 0, "no switcher, no button")
    }

    func testProfilesContainingAnAccountIncludeDefaultInProfileOrder() {
        XCTAssertEqual(vm.profileStore.profiles(containing: b.id).map(\.name), ["Default", "P"])
        XCTAssertEqual(vm.profileStore.profiles(containing: a.id).map(\.name), ["Default"])
    }

    // MARK: Popover footer

    func testFooterToggleBelongsToTheSelectedProfile() throws {
        vm.profileStore.select(p.id)
        let settings = try XCTUnwrap(vm.autoSwitchSettings(for: p.id))
        settings.isEnabled = true
        vm.setAutoSwitchEnabled(false, in: p.id)
        XCTAssertFalse(try XCTUnwrap(vm.autoSwitchSettings(for: p.id)).isEnabled)
        XCTAssertEqual(vm.autoSwitchSettings.isEnabled, true, "Default's own setting is untouched")
        XCTAssertEqual(vm.showsAutoSwitchToggle(in: p.id), settings.showWidgetToggle)
        settings.isEnabled = true
        XCTAssertTrue(vm.showsAutoSwitchToggle(in: p.id), "an on toggle always shows")
    }

    // MARK: Popover profile tabs

    func testProfileTabsFollowStoreOrderAndMarkSelectedAndViewedSeparately() {
        let profiles = vm.profileStore.profiles
        var tabs = ProfileTab.tabs(for: profiles, selectedId: p.id, viewedId: Profile.defaultId)
        XCTAssertEqual(tabs.map(\.name), ["Default", "P"])
        XCTAssertEqual(tabs.map(\.isSelected), [false, true], "the star follows the selected profile")
        XCTAssertEqual(tabs.map(\.isViewed), [true, false], "the highlight follows the viewed profile")
        XCTAssertEqual(tabs.map(\.path), ["~/.claude", p.configDir])
        tabs = ProfileTab.tabs(for: profiles, selectedId: Profile.defaultId, viewedId: Profile.defaultId)
        XCTAssertEqual(tabs.map(\.isSelected), [true, false])
        XCTAssertEqual(tabs.map(\.isViewed), [true, false], "one tab can be both")
    }

    func testViewingATabNeverChangesTheSelectedProfile() {
        var browser = PopoverProfileBrowser()
        XCTAssertEqual(browser.viewedId(in: vm.profileStore.profiles, selectedId: Profile.defaultId), Profile.defaultId,
                       "a fresh popover shows the selected profile")
        browser.view(p.id)
        XCTAssertEqual(vm.profileStore.selectedId, Profile.defaultId, "a tab click only browses")
        XCTAssertEqual(browser.viewedId(in: vm.profileStore.profiles, selectedId: vm.profileStore.selectedId), p.id)
        XCTAssertEqual(vm.menuBarState?.id, a.id, "the menu bar still follows the selected profile")
    }

    func testViewedProfileFallsBackToSelectedWhenDeletedAndResetsOnReopen() throws {
        var browser = PopoverProfileBrowser()
        browser.view(p.id)
        vm.profileStore.select(p.id)
        XCTAssertEqual(browser.viewedId(in: vm.profileStore.profiles, selectedId: p.id), p.id)
        let other = try vm.profileStore.add(name: "Other", rawPath: home.appendingPathComponent(".claude-o").path)
        browser.view(other.id)
        try vm.profileStore.delete(other.id)
        XCTAssertEqual(browser.viewedId(in: vm.profileStore.profiles, selectedId: vm.profileStore.selectedId),
                       vm.profileStore.selectedId, "a deleted viewed profile falls back to the selected one")
        browser.view(Profile.defaultId)
        browser.reset()
        XCTAssertEqual(browser.viewedId(in: vm.profileStore.profiles, selectedId: p.id), p.id, "reopening starts on the selected profile")
    }
}
