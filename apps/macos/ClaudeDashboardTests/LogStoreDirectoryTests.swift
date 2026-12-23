import SQLite3
import XCTest
@testable import ClaudeDashboard

/// The test host is the real app, so a DashboardViewModel built without injected log stores
/// used to open the developer's own `~/Library/Application Support/ClaudeDashboard` databases
/// and write fixture rows into them. Default store paths must divert under XCTest.
@MainActor
final class LogStoreDirectoryTests: XCTestCase {

    private var suite: String!
    private var home: URL!

    override func setUp() async throws {
        try await super.setUp()
        suite = StoreFixture.makeSuiteName()
        home = FileManager.default.temporaryDirectory
            .appendingPathComponent("LogStoreDirectoryTests-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: home, withIntermediateDirectories: true)
    }

    override func tearDown() async throws {
        StoreFixture.destroy(suite: suite)
        try? FileManager.default.removeItem(at: home)
        try await super.tearDown()
    }

    /// Read-only: does the real Switch Log hold a row naming `marker`? A missing file holds none.
    private func realSwitchLogContains(_ marker: String) -> Bool {
        let real = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
            .appendingPathComponent("ClaudeDashboard/auto_switch_logs.db").path
        guard FileManager.default.fileExists(atPath: real) else { return false }
        var db: OpaquePointer?
        guard sqlite3_open_v2(real, &db, SQLITE_OPEN_READONLY, nil) == SQLITE_OK else { return false }
        defer { sqlite3_close(db) }
        var stmt: OpaquePointer?
        guard sqlite3_prepare_v2(db, "SELECT COUNT(*) FROM auto_switch_logs WHERE to_name = ?", -1, &stmt, nil)
            == SQLITE_OK else { return false }
        defer { sqlite3_finalize(stmt) }
        sqlite3_bind_text(stmt, 1, marker, -1, unsafeBitCast(-1, to: sqlite3_destructor_type.self))
        return sqlite3_step(stmt) == SQLITE_ROW && sqlite3_column_int(stmt, 0) > 0
    }

    func testResolveDivertsOnlyUnderXCTest() {
        let real = URL(fileURLWithPath: "/real/ClaudeDashboard")
        let tmp = URL(fileURLWithPath: "/tmp/x", isDirectory: true)

        XCTAssertEqual(LogStoreDirectory.resolve(isRunningTests: false, realDirectory: real, tempRoot: tmp, processId: 7), real)
        XCTAssertEqual(LogStoreDirectory.resolve(isRunningTests: true, realDirectory: real, tempRoot: tmp, processId: 7).path,
                       "/tmp/x/ClaudeDashboardTests-7")
    }

    func testEveryDefaultStorePathIsInsideTheDivertedDirectory() {
        let dir = LogStoreDirectory.current.path
        for path in [UsageLogStore.defaultDBPath(), PingLogStore.defaultDBPath(),
                     AutoSwitchLogStore.defaultDBPath(), UsageRatioStore.defaultDBPath()] {
            XCTAssertTrue(path.hasPrefix(dir + "/"), path)
        }
    }

    func testViewModelWithNoInjectedStoresNeverWritesTheRealSwitchLog() async throws {
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        let vm = DashboardViewModel(
            accountStore: AccountStore(defaults: defaults),
            ccDetector: ClaudeCodeAccountDetector(fileURL: ConfigDirectory.claudeJSONURL(for: nil, home: home)),
            home: home)
        let marker = "guard-\(UUID().uuidString)"
        let target = AutoSwitchAccount(id: UUID(), displayName: marker, usage: nil, resetPlan: .week(nil), availability: nil,
                                       isUsable: true, isActive: false)
        await vm.autoSwitch.logManualSwitch(from: nil, to: target, error: nil)

        XCTAssertFalse(realSwitchLogContains(marker), "a test run wrote into the real Switch Log")
        XCTAssertTrue(LogStoreDirectory.current.path.hasPrefix(NSTemporaryDirectory())
                      || LogStoreDirectory.current.resolvingSymlinksInPath().path
                          .hasPrefix(URL(fileURLWithPath: NSTemporaryDirectory()).resolvingSymlinksInPath().path),
                      "default log directory is \(LogStoreDirectory.current.path)")
    }
}
