import Foundation

/// The one place that resolves the directory of the app's SQLite logs (`usage_logs.db`,
/// `ping_logs.db`, `auto_switch_logs.db`, `ratio_logs.db`).
///
/// Like `AppDefaults` for UserDefaults: the `ClaudeDashboardTests` scheme is hosted by the real
/// app, so a store built with its default path inside a test would write fixture rows into the
/// developer's own databases. Under XCTest the directory is a per-process folder under
/// `NSTemporaryDirectory()`; a shipped launch keeps `~/Library/Application Support/ClaudeDashboard`.
///
///     LogStoreDirectory.current.appendingPathComponent("ping_logs.db").path
///     LogStoreDirectory.resolve(isRunningTests: true, realDirectory: real, tempRoot: tmp, processId: 42)
///         // tmp/ClaudeDashboardTests-42
enum LogStoreDirectory {

    /// Pure so the decision is testable; `current` supplies the real inputs.
    static func resolve(isRunningTests: Bool, realDirectory: URL, tempRoot: URL, processId: Int32) -> URL {
        isRunningTests
            ? tempRoot.appendingPathComponent("ClaudeDashboardTests-\(processId)", isDirectory: true)
            : realDirectory
    }

    /// Resolved once, so every store built in one launch shares a directory.
    static let current: URL = resolve(
        isRunningTests: AppDefaults.isRunningTests(),
        realDirectory: FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first!
            .appendingPathComponent("ClaudeDashboard"),
        tempRoot: URL(fileURLWithPath: NSTemporaryDirectory(), isDirectory: true),
        processId: ProcessInfo.processInfo.processIdentifier)
}
