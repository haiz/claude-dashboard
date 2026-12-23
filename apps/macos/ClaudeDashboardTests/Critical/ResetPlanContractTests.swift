import XCTest
@testable import ClaudeDashboard

/// Drives `ResetPlanner` from `contract/cases/reset-plan.json`.
final class ResetPlanContractTests: XCTestCase {

    private func date(_ raw: Any?, _ name: String) throws -> Date? {
        guard let text = raw as? String else { return nil }
        return try XCTUnwrap(ISO8601DateFormatter().date(from: text), name)
    }

    func testCases() throws {
        let data = try ContractFixtures.data("cases/reset-plan.json")
        let cases = try XCTUnwrap(JSONSerialization.jsonObject(with: data) as? [[String: Any]])
        XCTAssertEqual(cases.count, 23)

        for c in cases {
            let name = try XCTUnwrap(c["name"] as? String)
            let now = try XCTUnwrap(date(c["now"], name))
            var usage = UsageData(
                fiveHour: UsageLimit(utilization: 0, resetsAt: nil),
                sevenDay: UsageLimit(utilization: try XCTUnwrap(c["seven_day"] as? NSNumber, name).doubleValue,
                                     resetsAt: try date(c["week_resets_at"], name)))
            if let reset = c["reset"] as? [String: Any] {
                usage.resetGrants = [ResetGrant(kind: reset["kind"] as? String == "fable" ? .fable : .full,
                                                resetsLeft: 1,
                                                endsAt: try XCTUnwrap(date(reset["expires_at"], name)))]
            }
            var quiet: QuietHours?
            if let q = c["quiet"] as? [String: Any] {
                quiet = QuietHours(startHour: try XCTUnwrap(q["start"] as? Int, name),
                                   endHour: try XCTUnwrap(q["end"] as? Int, name),
                                   timeZone: try XCTUnwrap(TimeZone(identifier: q["zone"] as? String ?? ""), name))
            }
            let params = CriticalParameters(x: try XCTUnwrap(c["x"] as? NSNumber, name).doubleValue,
                                            pace: 50, highPace: 80, quiet: quiet)
            let expect = try XCTUnwrap(c["expect"] as? [String: Any], name)

            let plan = ResetPlanner.plan(usage, params: params, now: now)

            XCTAssertEqual(plan.deadline, try date(expect["deadline"], name), "deadline - \(name)")
            let (kind, when) = Self.pack(plan.advice)
            XCTAssertEqual(kind, expect["advice"] as? String, "advice - \(name)")
            XCTAssertEqual(when, try date(expect["advice_date"], name), "advice date - \(name)")
            XCTAssertEqual(plan.isDueByReset, kind == "burn-first" || kind == "use-now", name)
        }
    }

    func testMissingUsageHasNoPlan() {
        let params = CriticalParameters(x: 16, pace: 50, highPace: 80, quiet: nil)
        XCTAssertEqual(ResetPlanner.plan(nil, params: params, now: Date()), .week(nil))
    }

    private static func pack(_ advice: ResetAdvice?) -> (String?, Date?) {
        switch advice {
        case .keep(let d)?: return ("keep", d)
        case .burnFirst(let d)?: return ("burn-first", d)
        case .useNow(let d)?: return ("use-now", d)
        case nil: return (nil, nil)
        }
    }
}
