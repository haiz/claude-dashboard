import Foundation

/// Tells whether a Claude Code config directory is in use right now: Claude Code writes
/// a transcript at `<configDir>/projects/<project>/<session>.jsonl` on every turn, so a
/// recently modified one means a session is live (or just ended).
///
/// Looks at modification dates only, two levels deep (`projects/*/*.jsonl`).
/// Example: `ProfileActivityProbe().isInUse(projectsURL: url, now: Date())`, with the URL
/// from `ConfigDirectory.projectsURL(for:home:)`.
struct ProfileActivityProbe {

    /// A transcript modified within this many seconds counts as in use (30 minutes).
    static let window: TimeInterval = 1800

    private let fileManager: FileManager

    init(fileManager: FileManager = .default) {
        self.fileManager = fileManager
    }

    func isInUse(projectsURL: URL, now: Date) -> Bool {
        let keys: [URLResourceKey] = [.contentModificationDateKey]
        guard let projects = try? fileManager.contentsOfDirectory(
            at: projectsURL, includingPropertiesForKeys: nil) else { return false }
        for project in projects {
            guard let files = try? fileManager.contentsOfDirectory(
                at: project, includingPropertiesForKeys: keys) else { continue }
            for file in files where file.pathExtension == "jsonl" {
                guard let modified = try? file.resourceValues(forKeys: Set(keys))
                    .contentModificationDate else { continue }
                if now.timeIntervalSince(modified) <= Self.window { return true }
            }
        }
        return false
    }
}
