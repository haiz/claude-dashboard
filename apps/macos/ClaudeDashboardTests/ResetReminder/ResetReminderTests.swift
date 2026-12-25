import XCTest
@testable import ClaudeDashboard

@MainActor
final class ResetReminderTests: XCTestCase {
    private var sent: [ResetReminder.Item] = []
    private var withdrawn: [UUID] = []
    private lazy var reminder = ResetReminder(send: { [unowned self] in self.sent.append($0) },
                                              withdraw: { [unowned self] in self.withdrawn.append($0) })
    private let expiry = Date(timeIntervalSince1970: 1_798_182_000)

    private func item(_ id: UUID, _ before: Date) -> ResetReminder.Item {
        ResetReminder.Item(accountId: id, name: "a@x.com", before: before)
    }

    /// The weekly `resets_at` drifts by about a second between fetches.
    func testSentOnceWhileItStaysDue() {
        let id = UUID()
        reminder.update(due: [item(id, expiry)], notDue: [])
        reminder.update(due: [item(id, expiry - 1)], notDue: [])
        reminder.update(due: [item(id, expiry + 1)], notDue: [])
        XCTAssertEqual(sent, [item(id, expiry)])
        XCTAssertEqual(withdrawn, [])
    }

    func testEachAccountGetsItsOwn() {
        let a = UUID(), b = UUID()
        reminder.update(due: [item(a, expiry), item(b, expiry)], notDue: [])
        XCTAssertEqual(sent.map(\.accountId), [a, b])
    }

    /// Pressed, or better kept now: the old notification must not go on saying "use it".
    func testWithdrawnOnceItIsNoLongerDueThenAnnouncedAgain() {
        let id = UUID(), other = UUID()
        reminder.update(due: [item(id, expiry)], notDue: [other])
        reminder.update(due: [], notDue: [id, other])
        reminder.update(due: [], notDue: [id, other])
        XCTAssertEqual(withdrawn, [id])
        reminder.update(due: [item(id, expiry)], notDue: [])     // a second reset, 7d at 100% again
        XCTAssertEqual(sent.count, 2)
    }

    /// A failed fetch says nothing about the reset: neither withdrawn nor repeated.
    func testAnUnknownAccountIsLeftAlone() {
        let id = UUID()
        reminder.update(due: [item(id, expiry)], notDue: [])
        reminder.update(due: [], notDue: [])
        reminder.update(due: [item(id, expiry)], notDue: [])
        XCTAssertEqual(sent.count, 1)
        XCTAssertEqual(withdrawn, [])
    }

    // MARK: View model

    private var suite: String!
    private var logPath: String!

    override func setUp() async throws {
        try await super.setUp()
        suite = StoreFixture.makeSuiteName()
        logPath = NSTemporaryDirectory() + "usage_\(UUID().uuidString).db"
        sent = []
        withdrawn = []
    }

    override func tearDown() async throws {
        StoreFixture.destroy(suite: suite)
        try? FileManager.default.removeItem(atPath: logPath)
        try await super.tearDown()
    }

    private func makeViewModel() throws -> DashboardViewModel {
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        return DashboardViewModel(accountStore: AccountStore(defaults: defaults), logStore: UsageLogStore(dbPath: logPath),
                                  criticalSettings: CriticalSettings(defaults: defaults), resetReminder: reminder)
    }

    private func state(_ email: String, seven: Double, error: String? = nil, status: AccountStatus = .active) -> AccountUsageState {
        let account = Account(id: UUID(), name: "n", email: email, browserProfilePath: "Profile 1",
                              browserProfileName: nil, orgId: nil, accountUuid: nil, plan: .team,
                              lastSynced: nil, status: status, isPinned: false, source: .browser)
        var usage = UsageData(fiveHour: UsageLimit(utilization: 0, resetsAt: nil),
                              sevenDay: UsageLimit(utilization: seven, resetsAt: Date() + 5 * 86_400))
        usage.resetGrants = [ResetGrant(kind: .full, resetsLeft: 1, endsAt: Date() + 3 * 86_400)]
        return AccountUsageState(id: account.id, account: account, usage: usage, error: error,
                                 consecutiveFailures: error == nil ? 0 : 1)
    }

    func testOnlyFreshActiveAccountsThatAreDueAreAnnounced() throws {
        let vm = try makeViewModel()
        vm.accountStates = [state("due@x.com", seven: 100), state("early@x.com", seven: 40),
                            state("stale@x.com", seven: 100, error: "HTTP 500"),
                            state("expired@x.com", seven: 100, status: .expired)]
        vm.remindFreeResets()
        XCTAssertEqual(sent.map(\.name), ["due@x.com"])

        // A failed refresh keeps it; the press (7d back at 0) withdraws it.
        vm.accountStates[0].consecutiveFailures = 1
        vm.remindFreeResets()
        XCTAssertEqual(withdrawn, [])
        vm.accountStates[0].consecutiveFailures = 0
        vm.accountStates[0].usage?.resetGrants = []
        vm.remindFreeResets()
        XCTAssertEqual(withdrawn, [vm.accountStates[0].id])
    }

    /// Auto Refresh off: the last call comes with no refresh, from the 10 s reset monitor.
    func testTheResetMonitorAnnouncesWithoutARefresh() async throws {
        let vm = try makeViewModel()
        vm.accountStates = [state("due@x.com", seven: 100)]
        await vm.checkResetTriggers()
        XCTAssertEqual(sent.map(\.name), ["due@x.com"])
    }

    func testARefreshAnnounces() async throws {
        let vm = try makeViewModel()
        let due = state("due@x.com", seven: 100)
        vm.accountStore.addAccount(due.account)     // no session key: the refresh fetches nothing
        await vm.refreshAll()
        vm.accountStates[0].usage = due.usage
        await vm.refreshAll()
        XCTAssertEqual(sent.map(\.name), ["due@x.com"])
    }
}
