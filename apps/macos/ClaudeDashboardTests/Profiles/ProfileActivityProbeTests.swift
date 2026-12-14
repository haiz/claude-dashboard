import XCTest
@testable import ClaudeDashboard

final class ProfileActivityProbeTests: XCTestCase {

    private var root: URL!
    private var projects: URL!
    private let now = Date(timeIntervalSince1970: 1_800_000_000)

    override func setUpWithError() throws {
        try super.setUpWithError()
        root = FileManager.default.temporaryDirectory
            .appendingPathComponent("ProfileActivityProbeTests-\(UUID().uuidString)")
        projects = root.appendingPathComponent("projects")
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
    }

    override func tearDownWithError() throws {
        try? FileManager.default.removeItem(at: root)
        try super.tearDownWithError()
    }

    /// Creates `projects/<project>/<name>` with its mtime `minutesAgo` before `now`.
    private func makeFile(_ name: String, project: String = "-Users-me-app", minutesAgo: Double) throws {
        let file = projects.appendingPathComponent(project).appendingPathComponent(name)
        try FileManager.default.createDirectory(
            at: file.deletingLastPathComponent(), withIntermediateDirectories: true)
        try Data("{}".utf8).write(to: file)
        try FileManager.default.setAttributes(
            [.modificationDate: now.addingTimeInterval(-minutesAgo * 60)], ofItemAtPath: file.path)
    }

    private func isInUse() -> Bool {
        ProfileActivityProbe().isInUse(projectsURL: projects, now: now)
    }

    func testRecentTranscriptIsInUse() throws {
        try makeFile("s1.jsonl", minutesAgo: 10)
        XCTAssertTrue(isInUse())
    }

    func testOldTranscriptIsNotInUse() throws {
        try makeFile("s1.jsonl", minutesAgo: 31)
        XCTAssertFalse(isInUse())
    }

    func testMissingProjectsDirectoryIsNotInUse() {
        XCTAssertFalse(isInUse())
    }

    func testRecentNonTranscriptFileIsNotInUse() throws {
        try makeFile("notes.txt", minutesAgo: 1)
        XCTAssertFalse(isInUse())
    }

    func testOneRecentAmongOldTranscriptsIsInUse() throws {
        try makeFile("old.jsonl", project: "a", minutesAgo: 600)
        try makeFile("new.jsonl", project: "b", minutesAgo: 5)
        XCTAssertTrue(isInUse())
    }

    func testDeeperTranscriptIsIgnored() throws {
        try makeFile("sub/deep.jsonl", minutesAgo: 1)
        XCTAssertFalse(isInUse())
    }
}
