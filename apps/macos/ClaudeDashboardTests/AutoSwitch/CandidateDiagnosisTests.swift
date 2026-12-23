import XCTest
@testable import ClaudeDashboard

final class CandidateDiagnosisTests: XCTestCase {

    private let now = Date(timeIntervalSince1970: 1_800_000_000)

    private func account(_ name: String, five: Double = 10, seven: Double = 10,
                         availability: SwitchAvailability = .ready, active: Bool = false,
                         usable: Bool = true, fresh: Bool = true) -> AutoSwitchAccount {
        var a = AutoSwitchAccount(
            id: UUID(), displayName: name,
            usage: UsageData(fiveHour: UsageLimit(utilization: five, resetsAt: nil),
                             sevenDay: UsageLimit(utilization: seven, resetsAt: now + 86_400)),
            resetPlan: .week(now + 86_400), availability: active ? .active : availability, isUsable: usable, isActive: active)
        a.isFresh = fresh
        return a
    }

    func testNamesEachSkippedAccountWithItsReason() {
        let list = [
            account("a@x.com", active: true),
            account("b@x.com", availability: .notCaptured),
            account("c@x.com", availability: .loginExpired),
            account("d@x.com", availability: .needsLogin),
            account("e@x.com", seven: 100),
            account("f@x.com", five: 100),
            account("g@x.com", usable: false),
            account("h@x.com", fresh: false),
        ]
        XCTAssertEqual(CandidateDiagnosis.skipped(list, excluded: []),
                       "Skipped: b@x.com (no saved login), c@x.com (login expired), d@x.com (needs /login), "
                       + "e@x.com (7d at 100%), f@x.com (5h at 100%), g@x.com (account expired), "
                       + "h@x.com (usage not fresh)")
    }

    func testExcludedAndCooldownAreNamed() {
        let b = account("b@x.com")
        XCTAssertEqual(CandidateDiagnosis.skipped([account("a@x.com", active: true), b], excluded: [b.id]),
                       "Skipped: b@x.com (excluded or cooling down)")
    }

    func testNotReadyWinsOverExcluded() {
        let b = account("b@x.com", availability: .notCaptured)
        XCTAssertEqual(CandidateDiagnosis.skipped([b], excluded: [b.id]), "Skipped: b@x.com (no saved login)")
    }

    func testNilWhenNothingIsSkipped() {
        XCTAssertNil(CandidateDiagnosis.skipped([account("a@x.com", active: true), account("b@x.com")], excluded: []))
        XCTAssertNil(CandidateDiagnosis.skipped([], excluded: []))
    }
}
