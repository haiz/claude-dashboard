import XCTest
@testable import ClaudeDashboard

@MainActor
final class AutoSwitchLogViewModelTests: XCTestCase {
    private var dbPath: String!
    private var suite: String!
    private var store: AutoSwitchLogStore!
    private var accountStore: AccountStore!
    private var profileStore: ProfileStore!
    private var work: Account!
    private var home: Account!
    private var vm: AutoSwitchLogViewModel!
    private let t0 = Date(timeIntervalSince1970: 1_800_000_000)

    override func setUp() async throws {
        try await super.setUp()
        dbPath = NSTemporaryDirectory() + "switch_log_vm_\(UUID().uuidString).db"
        suite = StoreFixture.makeSuiteName()
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        accountStore = AccountStore(defaults: defaults)
        profileStore = ProfileStore(defaults: defaults, home: NSTemporaryDirectory())
        func make(_ name: String) -> Account {
            Account(id: UUID(), name: name, email: "\(name)@x.com", browserProfilePath: "Profile \(name)",
                    browserProfileName: nil, orgId: "org-\(name)", plan: .pro, lastSynced: nil,
                    status: .active, source: .browser)
        }
        work = make("work")
        home = make("home")
        accountStore.addAccount(work)
        accountStore.addAccount(home)
        store = AutoSwitchLogStore(dbPath: dbPath)
        vm = AutoSwitchLogViewModel(store: store, accountStore: accountStore, profileStore: profileStore)
    }

    override func tearDown() async throws {
        vm = nil
        store = nil
        StoreFixture.destroy(suite: suite)
        try? FileManager.default.removeItem(atPath: dbPath)
        try await super.tearDown()
    }

    private func log(_ reason: String, profile: UUID? = nil, from: Account? = nil, to: Account? = nil,
                     withIds: Bool = true, fromName: String? = nil, toName: String? = nil) async {
        await store.insert(date: t0, trigger: .auto, outcome: .switched, fromName: fromName ?? from?.name,
                           toName: toName ?? to?.name, reason: reason, detail: nil, profileId: profile,
                           fromId: withIds ? from?.id : nil, toId: withIds ? to?.id : nil)
    }

    func testNoFilterShowsEveryRow() async {
        await log("a")
        await log("b", profile: UUID())
        await vm.load()
        XCTAssertEqual(vm.filteredEntries.map(\.reason), ["b", "a"])
    }

    /// A nil profile id is Default, so Default's filter keeps the old rows too.
    func testFilterByProfile() async {
        let p = UUID()
        await log("default")
        await log("in-p", profile: p)
        await vm.load()

        vm.profileFilter = Profile.defaultId
        XCTAssertEqual(vm.filteredEntries.map(\.reason), ["default"])

        vm.profileFilter = p
        XCTAssertEqual(vm.filteredEntries.map(\.reason), ["in-p"])
    }

    func testFilterByAccountMatchesFromOrToId() async {
        await log("from", from: work, to: home)
        await log("to", from: home, to: work)
        await log("other", from: home, to: home)
        await vm.load()

        vm.accountFilter = work.id

        XCTAssertEqual(vm.filteredEntries.map(\.reason), ["to", "from"])
    }

    /// Rows without ids (written before the columns existed) match by the logged name.
    func testFilterByAccountFallsBackToName() async {
        await log("old-from", withIds: false, fromName: "work", toName: "home")
        await log("old-email", withIds: false, fromName: "home@x.com", toName: "work@x.com")
        await log("old-other", withIds: false, fromName: "home", toName: "home")
        // A row with ids is matched by id only, never by a coincidental name.
        await log("with-ids", from: home, to: home, fromName: "work")
        await vm.load()

        vm.accountFilter = work.id

        XCTAssertEqual(vm.filteredEntries.map(\.reason), ["old-email", "old-from"])
    }

    func testProfileAndAccountFiltersCombine() async {
        let p = UUID()
        await log("default-work", from: work, to: home)
        await log("p-work", profile: p, from: work, to: home)
        await log("p-home", profile: p, from: home, to: home)
        await vm.load()

        vm.profileFilter = p
        vm.accountFilter = work.id

        XCTAssertEqual(vm.filteredEntries.map(\.reason), ["p-work"])
    }
}
