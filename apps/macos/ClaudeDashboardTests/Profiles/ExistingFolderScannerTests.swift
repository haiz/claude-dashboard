import XCTest
@testable import ClaudeDashboard

final class ExistingFolderScannerTests: XCTestCase {

    private var home: URL!
    private let fm = FileManager.default

    override func setUpWithError() throws {
        try super.setUpWithError()
        home = fm.temporaryDirectory.appendingPathComponent("ExistingFolderScannerTests-\(UUID().uuidString)")
        try fm.createDirectory(at: home, withIntermediateDirectories: true)
    }

    override func tearDownWithError() throws {
        try? fm.removeItem(at: home)
        try super.tearDownWithError()
    }

    private func folder(_ name: String, withConfig: Bool = true) throws -> String {
        let dir = home.appendingPathComponent(name)
        try fm.createDirectory(at: dir, withIntermediateDirectories: true)
        if withConfig { try Data("{}".utf8).write(to: dir.appendingPathComponent(".claude.json")) }
        return dir.path
    }

    private func scan(known: Set<String> = [], declined: Set<String> = []) -> [String] {
        ExistingFolderScanner(home: home).candidates(excluding: known, declined: declined)
    }

    func testFindsFoldersWithClaudeJSONSorted() throws {
        let b = try folder(".claude-backend")
        let a = try folder(".claude-alpha")
        XCTAssertEqual(scan(), [a, b])
    }

    func testIgnoresFolderWithoutClaudeJSON() throws {
        _ = try folder(".claude-empty", withConfig: false)
        XCTAssertEqual(scan(), [])
    }

    func testIgnoresPlainFile() throws {
        try Data("{}".utf8).write(to: home.appendingPathComponent(".claude-file"))
        XCTAssertEqual(scan(), [])
    }

    func testIgnoresClaudeItselfAndOtherNames() throws {
        _ = try folder(".claude")
        _ = try folder("claude-backend")
        _ = try folder(".other")
        XCTAssertEqual(scan(), [])
    }

    func testIgnoresKnownAndDeclined() throws {
        let known = try folder(".claude-known")
        let declined = try folder(".claude-declined")
        let fresh = try folder(".claude-fresh")
        XCTAssertEqual(scan(known: [known], declined: [declined]), [fresh])
    }

    /// Declining stops only the automatic offer: Settings still lists the folder, after the others.
    func testSettingsListKeepsDeclinedFoldersLast() throws {
        let known = try folder(".claude-known")
        let declined = try folder(".claude-alpha")
        let fresh = try folder(".claude-fresh")
        let rows = ExistingFolderScanner(home: home).settingsCandidates(excluding: [known], declined: [declined])
        XCTAssertEqual(rows.map(\.path), [fresh, declined])
        XCTAssertEqual(rows.map(\.declined), [false, true])
    }

    func testMissingHomeGivesNoCandidates() {
        let scanner = ExistingFolderScanner(home: home.appendingPathComponent("nope"))
        XCTAssertEqual(scanner.candidates(excluding: [], declined: []), [])
    }

    func testProfileNameDropsPrefix() {
        XCTAssertEqual(ExistingFolderScanner.profileName(forFolder: "/Users/me/.claude-backend"), "backend")
        XCTAssertEqual(ExistingFolderScanner.profileName(forFolder: "/Users/me/.claude-"), ".claude-")
        XCTAssertEqual(ExistingFolderScanner.profileName(forFolder: "/Users/me/work"), "work")
    }
}
