import XCTest
@testable import ClaudeDashboard

/// The modal a card's login warning icon opens (`LoginPrompt`).
final class LoginPromptTests: XCTestCase {
    private let profileId = UUID()
    private let account = Account(id: UUID(), name: "b", email: "b@x.com", browserProfilePath: "",
                                  accountUuid: "uuid-b", plan: .max5x, status: .active, source: .manual)

    private func prompt(_ availability: SwitchAvailability?) -> LoginPrompt? {
        LoginPrompt.make(account: account, availability: availability, profileId: profileId, profileName: "Work")
    }

    func testNoSavedLoginExplainsAndTargetsTheProfile() throws {
        let p = try XCTUnwrap(prompt(.notCaptured))
        XCTAssertEqual(p.title, "No Saved Claude Code Login")
        XCTAssertEqual(p.accountId, account.id)
        XCTAssertEqual(p.profileId, profileId)
        XCTAssertTrue(p.message.hasPrefix("Profile \"Work\" has no saved Claude Code login for b@x.com"), p.message)
        XCTAssertTrue(p.message.hasSuffix("Claude Code is not switched."), p.message)
    }

    func testExpiredLoginHasItsOwnTitle() throws {
        let p = try XCTUnwrap(prompt(.loginExpired))
        XCTAssertEqual(p.title, "Claude Code Login Expired")
        XCTAssertTrue(p.message.contains("has expired"), p.message)
    }

    func testNoPromptWithoutAWarning() {
        for availability in [SwitchAvailability.active, .ready, .needsLogin] {
            XCTAssertNil(prompt(availability))
            XCTAssertNil(availability.loginWarning, "the icon shows exactly when a prompt exists")
        }
        XCTAssertNil(prompt(nil))
    }
}
