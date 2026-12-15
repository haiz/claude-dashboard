import XCTest
@testable import ClaudeDashboard

/// `OverviewScope`: the stored Overview scope ("" = All, else a profile id) resolved against
/// the profile list, and the account ids it shows (full-list order, so colors stay put).
final class OverviewScopeTests: XCTestCase {
    private let a = UUID(), b = UUID(), c = UUID()

    private func profile(_ members: [UUID]) -> Profile {
        Profile(id: UUID(), name: "Work", configDir: "/tmp/work", accountIds: members,
                autoSwitch: ProfileAutoSwitchSettings())
    }

    func testEmptyReadsAsAll() {
        XCTAssertEqual(OverviewScope(stored: "", profiles: [profile([a])]), .all)
    }

    func testExistingProfile() {
        let p = profile([a])
        XCTAssertEqual(OverviewScope(stored: p.id.uuidString, profiles: [p]), .profile(p.id))
    }

    func testDeletedProfileReadsAsAll() {
        let p = profile([a])
        XCTAssertEqual(OverviewScope(stored: UUID().uuidString, profiles: [p]), .all)
        XCTAssertEqual(OverviewScope(stored: "garbage", profiles: [p]), .all)
    }

    func testStoredRoundTrip() {
        let p = profile([a])
        XCTAssertEqual(OverviewScope.all.stored, "")
        XCTAssertEqual(OverviewScope.profile(p.id).stored, p.id.uuidString)
        XCTAssertEqual(OverviewScope(stored: OverviewScope.profile(p.id).stored, profiles: [p]), .profile(p.id))
    }

    func testAllKeepsOrder() {
        XCTAssertEqual(OverviewScope.all.accountIds(from: [a, b, c], profiles: [profile([c])]), [a, b, c])
    }

    func testProfileKeepsFullListOrder() {
        let p = profile([c, a])
        XCTAssertEqual(OverviewScope.profile(p.id).accountIds(from: [a, b, c], profiles: [p]), [a, c])
    }

    func testStaleMemberDropped() {
        let p = profile([a, UUID()])
        XCTAssertEqual(OverviewScope.profile(p.id).accountIds(from: [a, b], profiles: [p]), [a])
    }

    func testEmptyProfile() {
        let p = profile([])
        XCTAssertEqual(OverviewScope.profile(p.id).accountIds(from: [a, b], profiles: [p]), [])
    }

    func testAccountIdsForMissingProfileIsAll() {
        XCTAssertEqual(OverviewScope.profile(UUID()).accountIds(from: [a, b], profiles: [profile([a])]), [a, b])
    }
}
