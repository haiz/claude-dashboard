import XCTest
@testable import ClaudeDashboard

/// Drives `AutoSwitchPlanner.decide` from `contract/cases/auto-switch-shared.json`: how an account
/// that is active in another profile ("busy elsewhere") is ranked.
final class AutoSwitchSharedContractTests: XCTestCase {

    private let now = Date(timeIntervalSince1970: 1_800_000_000)
    private let thresholds = AutoSwitchThresholds(fiveHour: 95, sevenDay: 99)

    private struct Case {
        let name: String
        let accounts: [[String: Any]]
        let expected: [String: String]
    }

    private func cases() throws -> [Case] {
        let data = try ContractFixtures.data("cases/auto-switch-shared.json")
        let list = try XCTUnwrap(try JSONSerialization.jsonObject(with: data) as? [[String: Any]])
        XCTAssertFalse(list.isEmpty, "auto-switch-shared.json is empty")
        return try list.map {
            Case(name: try XCTUnwrap($0["name"] as? String),
                 accounts: try XCTUnwrap($0["accounts"] as? [[String: Any]]),
                 expected: try XCTUnwrap($0["expected"] as? [String: String]))
        }
    }

    private func number(_ any: Any?) -> Double { (any as? NSNumber)?.doubleValue ?? 0 }

    private func critical(_ account: [String: Any]) -> CriticalAssessment {
        let waste = number(account["waste"])
        switch account["critical"] as? String {
        case "high": return CriticalAssessment(level: .high, waste: waste)
        case "critical": return CriticalAssessment(level: .critical, waste: waste)
        default: return .none
        }
    }

    private func reasonKey(_ reason: AutoSwitchReason) -> String {
        switch reason {
        case .priorityReset: return "priority-reset"
        case .critical(.high): return "critical-high"
        case .critical: return "critical"
        case .threshold(let tier): return "threshold-\(tier)"
        }
    }

    func testSharedAccountCases() throws {
        for c in try cases() {
            var ids: [String: UUID] = [:]
            var names: [UUID: String] = [:]
            var busy: Set<UUID> = []
            var excluded: Set<UUID> = []
            var priority: AutoSwitchPriority?
            var accounts: [AutoSwitchAccount] = []
            for a in c.accounts {
                let key = try XCTUnwrap(a["id"] as? String, c.name)
                let id = UUID()
                ids[key] = id
                names[id] = key
                let active = a["active"] as? Bool ?? false
                let sevenResets = (a["sevenResetsInDays"] as? NSNumber).map { now.addingTimeInterval($0.doubleValue * 86_400) }
                if a["busy"] as? Bool == true { busy.insert(id) }
                if a["excluded"] as? Bool == true { excluded.insert(id) }
                // A due home reset: the window reset since the baseline an hour ago.
                if a["home"] as? Bool == true {
                    priority = AutoSwitchPriority(accountId: id, baseline: now.addingTimeInterval(-3600))
                }
                accounts.append(AutoSwitchAccount(
                    id: id, displayName: key,
                    usage: UsageData(fiveHour: UsageLimit(utilization: number(a["five"]), resetsAt: nil),
                                     sevenDay: UsageLimit(utilization: number(a["seven"]), resetsAt: sevenResets)),
                    resetPlan: .week(sevenResets), availability: active ? .active : .ready, isUsable: true, isActive: active,
                    critical: critical(a)))
            }
            let snapshot = AutoSwitchSnapshot(accounts: accounts, thresholds: thresholds, priority: priority,
                                              excluded: excluded, now: now, busyElsewhere: busy)
            let decision = AutoSwitchPlanner.decide(snapshot, pickIndex: { _ in 0 })
            guard case .switchTo(let id, let reason) = decision else {
                XCTFail("\(c.name): expected a switch, got \(decision)")
                continue
            }
            XCTAssertEqual(names[id], c.expected["account"], c.name)
            XCTAssertEqual(reasonKey(reason), c.expected["reason"], c.name)
        }
    }
}
