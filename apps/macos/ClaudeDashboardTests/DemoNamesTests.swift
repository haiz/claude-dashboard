import XCTest
@testable import ClaudeDashboard

final class DemoNamesTests: XCTestCase {
    private func account(_ name: String, email: String?, profile: String? = nil) -> Account {
        Account(id: UUID(), name: name, email: email, browserProfilePath: "Default",
                browserProfileName: profile, orgId: nil, plan: .pro, status: .active, source: .browser)
    }

    func testTableGivesEachAccountAFakeInOrder() {
        let table = DemoNames.table(for: [account("a@real.com", email: "a@real.com", profile: "Alice"),
                                          account("Work", email: "b@real.com")])
        XCTAssertEqual(table["a@real.com"], "team.platform@acme.dev")
        XCTAssertEqual(table["Alice"], "Profile 1")
        XCTAssertEqual(table["Work"], "writers@acme.dev")
        XCTAssertEqual(table["b@real.com"], "writers@acme.dev")
    }

    func testTablePastTheListNumbersTheFakes() {
        let accounts = (0..<(DemoNames.fakes.count + 1)).map { account("u\($0)@x.com", email: nil) }
        let table = DemoNames.table(for: accounts)
        XCTAssertEqual(table["u\(DemoNames.fakes.count)@x.com"], "account\(DemoNames.fakes.count + 1)@acme.dev")
    }

    func testMaskHidesEveryAddressItDoesNotKnow() {
        let table = ["a@real.com": "devops@acme.dev"]
        XCTAssertEqual(DemoNames.mask("a@real.com", table: table), "devops@acme.dev")
        XCTAssertEqual(DemoNames.mask("gone@real.com", table: table), DemoNames.unknown)
        XCTAssertEqual(DemoNames.mask("Unknown account", table: table), "Unknown account")
    }

    func testMaskReplacesAddressesInsideText() {
        let table = ["a@real.com": "devops@acme.dev"]
        XCTAssertEqual(DemoNames.mask("a@real.com: 5h 35%, then b.c@x.io's login", table: table),
                       "devops@acme.dev: 5h 35%, then account@acme.dev's login")
    }

    func testShownIsTheIdentityWhenNotEnabled() {
        // Tests never set CLAUDE_DASHBOARD_DEMO_NAMES.
        DemoNames.configure(with: [account("a@real.com", email: "a@real.com")])
        XCTAssertEqual(DemoNames.shown("a@real.com"), "a@real.com")
        XCTAssertNil(DemoNames.shown(nil as String?))
    }
}
