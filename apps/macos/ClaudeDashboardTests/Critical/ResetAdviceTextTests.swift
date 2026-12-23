import XCTest
@testable import ClaudeDashboard

/// Copy for what to do with a free Full reset.
final class ResetAdviceTextTests: XCTestCase {
    private static func date(_ text: String) -> Date { ISO8601DateFormatter().date(from: text)! }
    private let now = ResetAdviceTextTests.date("2026-12-23T11:00:00+07:00")

    private func text(_ advice: ResetAdvice) -> String {
        var cal = Calendar(identifier: .gregorian)
        cal.timeZone = TimeZone(identifier: "Asia/Ho_Chi_Minh")!
        return ResetAdviceText.text(advice, now: now, calendar: cal, locale: Locale(identifier: "en_US"))
    }

    func testKeep() {
        XCTAssertEqual(text(.keep(until: Self.date("2026-12-24T07:00:00+07:00"))),
                       "Keep it for now: the week resets by itself on Dec 24, 07:00.")
    }

    func testBurnFirst() {
        XCTAssertEqual(text(.burnFirst(by: Self.date("2026-12-25T12:59:00+07:00"))),
                       "Burn 7d first. Use it at 100%, or by Dec 25, 12:59.")
        XCTAssertEqual(text(.burnFirst(by: nil)), "Burn 7d first. Use it at 100%.")
    }

    func testUseNowShowsTheYearWhenItIsNotThisOne() {
        XCTAssertEqual(text(.useNow(before: Self.date("2026-12-25T14:59:00+07:00"))), "Use it now, before Dec 25, 14:59.")
        XCTAssertEqual(text(.useNow(before: Self.date("2027-01-02T14:59:00+07:00"))), "Use it now, before Jan 2, 2027, 14:59.")
    }
}
