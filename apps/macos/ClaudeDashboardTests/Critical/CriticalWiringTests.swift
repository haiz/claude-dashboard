import XCTest
@testable import ClaudeDashboard

@MainActor
final class CriticalWiringTests: XCTestCase {
    private var suite: String!
    private var defaults: UserDefaults!
    private var logPath: String!

    override func setUp() {
        super.setUp()
        suite = StoreFixture.makeSuiteName()
        defaults = UserDefaults(suiteName: suite)
        logPath = NSTemporaryDirectory() + "usage_\(UUID().uuidString).db"
    }

    override func tearDown() {
        StoreFixture.destroy(suite: suite)
        try? FileManager.default.removeItem(atPath: logPath)
        super.tearDown()
    }

    /// An empty usage log keeps X at the default 16 whatever the hourly job does.
    private func makeViewModel() -> DashboardViewModel {
        DashboardViewModel(accountStore: AccountStore(defaults: defaults),
                           logStore: UsageLogStore(dbPath: logPath),
                           criticalSettings: CriticalSettings(defaults: defaults))
    }

    private func state(seven: Double, hoursLeft: Double, error: String? = nil,
                       resetHoursLeft: Double? = nil) -> AccountUsageState {
        let account = Account(id: UUID(), name: "a", email: "a@x.com", browserProfilePath: "Profile 1",
                              browserProfileName: nil, orgId: nil, accountUuid: nil, plan: .max5x,
                              lastSynced: nil, status: .active, isPinned: false, source: .browser)
        var usage = UsageData(fiveHour: UsageLimit(utilization: 0, resetsAt: nil),
                              sevenDay: UsageLimit(utilization: seven, resetsAt: Date().addingTimeInterval(hoursLeft * 3600)))
        if let resetHoursLeft {
            usage.resetGrants = [ResetGrant(kind: .full, resetsLeft: 1, endsAt: Date().addingTimeInterval(resetHoursLeft * 3600))]
        }
        return AccountUsageState(id: account.id, account: account, usage: usage, error: error,
                                 consecutiveFailures: error == nil ? 0 : 1)
    }

    func testTenHoursLeftAtSixtyIsHighCritical() {
        let vm = makeViewModel()
        // X default 16, high pace 80: 2 windows x 12.8 = 25.6 -> 85.6.
        XCTAssertEqual(vm.criticalAssessment(for: state(seven: 60, hoursLeft: 10)).level, .high)
        XCTAssertEqual(vm.criticalBadge(for: state(seven: 60, hoursLeft: 10))?.level, .high)
    }

    func testBusyAccountIsNotCritical() {
        let vm = makeViewModel()
        XCTAssertEqual(vm.criticalAssessment(for: state(seven: 30, hoursLeft: 100)), .none)
        XCTAssertNil(vm.criticalBadge(for: state(seven: 30, hoursLeft: 100)))
    }

    func testStaleUsageIsNotCritical() {
        let vm = makeViewModel()
        XCTAssertEqual(vm.criticalAssessment(for: state(seven: 60, hoursLeft: 10, error: "HTTP 500")), .none)
    }

    /// Rust: `auto_switch_controller::planner_account`.
    func testOnlyAFailedFetchOrAnExpiredSessionMakesUsageStale() throws {
        let vm = makeViewModel()
        var failed = state(seven: 60, hoursLeft: 10, error: "HTTP 500")
        vm.accountStates = [failed]
        XCTAssertEqual(vm.autoSwitchAccounts.first?.isFresh, false)
        // What a failed Re-sync leaves: its message, on usage from a good refresh.
        failed.consecutiveFailures = 0
        vm.accountStates = [failed]
        XCTAssertEqual(vm.autoSwitchAccounts.first?.isFresh, true)
        XCTAssertEqual(vm.autoSwitchAccounts.first?.critical.level, .high)
        failed.error = nil
        failed.account.status = .expired
        vm.accountStates = [failed]
        XCTAssertEqual(vm.autoSwitchAccounts.first?.isFresh, false)
    }

    func testAutoSwitchAccountsCarryTheAssessment() {
        let vm = makeViewModel()
        let s = state(seven: 60, hoursLeft: 10)
        vm.accountStates = [s]
        XCTAssertEqual(vm.autoSwitchAccounts.first?.critical.level, .high)
    }

    // MARK: Free reset

    func testAFreeResetMovesTheDeadlineForwardAndMakesTheAccountCritical() throws {
        let vm = makeViewModel()
        let s = state(seven: 60, hoursLeft: 150, resetHoursLeft: 12)
        vm.accountStates = [s]
        let account = try XCTUnwrap(vm.autoSwitchAccounts.first)
        let deadline = try XCTUnwrap(account.resetPlan.deadline)
        XCTAssertLessThan(deadline, Date().addingTimeInterval(12 * 3600))
        XCTAssertTrue(account.resetPlan.isDueByReset)
        XCTAssertEqual(account.critical.level, .high)
        XCTAssertEqual(vm.criticalBadge(for: s)?.help.contains("before its free reset should be used"), true)
    }

    func testStaleUsageGetsItsWeeklyResetAndNoAdvice() {
        let vm = makeViewModel()
        let s = state(seven: 60, hoursLeft: 150, error: "HTTP 500", resetHoursLeft: 12)
        XCTAssertEqual(vm.resetPlan(for: s), .week(s.usage?.sevenDay.resetsAt))
    }
}
