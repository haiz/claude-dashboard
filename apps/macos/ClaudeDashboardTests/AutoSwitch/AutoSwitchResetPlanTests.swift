import XCTest
@testable import ClaudeDashboard

/// Auto Switch against the two-account example of the reset-aware deadline spec.
final class AutoSwitchResetPlanTests: XCTestCase {
    private let now = AutoSwitchResetPlanTests.date("2026-12-23T11:00:00+07:00")
    private let params = CriticalParameters(
        x: 16, pace: 50, highPace: 80,
        quiet: QuietHours(startHour: 0, endHour: 7, timeZone: TimeZone(identifier: "Asia/Ho_Chi_Minh")!))

    private static func date(_ text: String) -> Date { ISO8601DateFormatter().date(from: text)! }

    private func account(_ name: String, seven: Double, week: String, resetUntil: String? = nil,
                         five: Double = 0, active: Bool = false) -> AutoSwitchAccount {
        var usage = UsageData(fiveHour: UsageLimit(utilization: five, resetsAt: nil),
                              sevenDay: UsageLimit(utilization: seven, resetsAt: Self.date(week)))
        if let resetUntil {
            usage.resetGrants = [ResetGrant(kind: .full, resetsLeft: 1, endsAt: Self.date(resetUntil))]
        }
        return AutoSwitchAccount(id: UUID(), displayName: name, usage: usage,
                                 resetPlan: ResetPlanner.plan(usage, params: params, now: now),
                                 availability: active ? .active : .ready, isUsable: true, isActive: active)
    }

    /// The account the threshold tiers pick once the active one is at its 5h limit.
    private func pick(_ candidates: [AutoSwitchAccount]) -> String? {
        let active = account("active", seven: 50, week: "2026-12-28T07:00:00+07:00", five: 96, active: true)
        let s = AutoSwitchSnapshot(accounts: [active] + candidates,
                                   thresholds: AutoSwitchThresholds(fiveHour: 95, sevenDay: 99),
                                   excluded: [], now: now)
        guard case .switchTo(let id, .threshold(tier: 1)) = AutoSwitchPlanner.decide(s, pickIndex: { _ in 0 }) else { return nil }
        return candidates.first { $0.id == id }?.displayName
    }

    func testTheEarlierRealDeadlineGoesFirst() {
        let one = account("one", seven: 0, week: "2026-12-26T07:00:00+07:00")
        let two = account("two", seven: 0, week: "2026-12-29T06:00:00+07:00", resetUntil: "2026-12-25T12:00:00+07:00")
        XCTAssertEqual(pick([one, two]), "two")
    }

    func testHoldingAResetIsNotAPriorityByItself() {
        let one = account("one", seven: 0, week: "2026-12-26T07:00:00+07:00")
        let two = account("two", seven: 60, week: "2026-12-29T06:00:00+07:00", resetUntil: "2026-12-25T12:00:00+07:00")
        XCTAssertEqual(pick([two, one]), "one")
    }

    func testWithoutAResetTheWeeklyResetDecidesAsBefore() {
        let one = account("one", seven: 0, week: "2026-12-26T07:00:00+07:00")
        let two = account("two", seven: 0, week: "2026-12-29T06:00:00+07:00")
        XCTAssertEqual(pick([two, one]), "one")
    }
}
