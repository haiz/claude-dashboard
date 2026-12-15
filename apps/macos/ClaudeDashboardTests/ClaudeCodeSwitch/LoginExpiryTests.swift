import XCTest
@testable import ClaudeDashboard

/// `LoginExpiry`: when a vault login's fixed `refreshTokenExpiresAt` deserves a warning.
final class LoginExpiryTests: XCTestCase {
    private let now = Date(timeIntervalSince1970: 1_800_000_000)
    private let day: TimeInterval = 86_400

    func testNilDeadlineIsOk() {
        XCTAssertEqual(LoginExpiry.state(deadline: nil, now: now), .ok)
    }

    func testBeyondSevenDaysIsOk() {
        XCTAssertEqual(LoginExpiry.state(deadline: now + 7 * day + 1, now: now), .ok)
    }

    func testAtSevenDaysIsExpiring() {
        XCTAssertEqual(LoginExpiry.state(deadline: now + 7 * day, now: now), .expiring(daysLeft: 7))
    }

    func testUnderOneDay() {
        XCTAssertEqual(LoginExpiry.state(deadline: now + 3 * 3600, now: now), .expiring(daysLeft: 0))
    }

    func testDaysAreFloored() {
        XCTAssertEqual(LoginExpiry.state(deadline: now + 2.9 * day, now: now), .expiring(daysLeft: 2))
    }

    func testAtDeadlineIsExpired() {
        XCTAssertEqual(LoginExpiry.state(deadline: now, now: now), .expired)
        XCTAssertEqual(LoginExpiry.state(deadline: now - day, now: now), .expired)
    }

    func testTexts() {
        XCTAssertEqual(LoginExpiry.text(.expiring(daysLeft: 0)), "Login expires in less than a day")
        XCTAssertEqual(LoginExpiry.text(.expiring(daysLeft: 1)), "Login expires in 1 day")
        XCTAssertEqual(LoginExpiry.text(.expiring(daysLeft: 3)), "Login expires in 3 days")
        XCTAssertEqual(LoginExpiry.text(.expired), "Login expired")
        XCTAssertNil(LoginExpiry.text(.ok))
    }
}
