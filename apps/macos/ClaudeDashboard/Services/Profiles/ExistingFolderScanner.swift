import Foundation

/// Finds Claude Code config folders the user made by hand (`~/.claude-*`) that the app can
/// offer as profiles. Rules: `contract/profiles.md`, "Existing folders".
///
///     let scanner = ExistingFolderScanner(home: URL(fileURLWithPath: NSHomeDirectory()))
///     scanner.candidates(excluding: Set(profiles.compactMap(\.configDir)),
///                        declined: profileStore.declinedFolders)
///     // ["/Users/me/.claude-backend"]
///     ExistingFolderScanner.profileName(forFolder: "/Users/me/.claude-backend")  // "backend"
struct ExistingFolderScanner {
    private let home: URL
    private let fileManager: FileManager

    init(home: URL, fileManager: FileManager = .default) {
        self.home = home
        self.fileManager = fileManager
    }

    /// Paths of the direct children of home named `.claude-*` that are directories holding a
    /// `.claude.json`, minus the canonical paths in `known` and `declined`. Sorted.
    /// `~/.claude` itself never matches (no dash). Empty when home cannot be listed.
    func candidates(excluding known: Set<String>, declined: Set<String>) -> [String] {
        let names = (try? fileManager.contentsOfDirectory(atPath: home.path)) ?? []
        return names
            .filter { $0.hasPrefix(Self.folderPrefix) }
            .map { home.appendingPathComponent($0).path }
            .filter { !known.contains($0) && !declined.contains($0) }
            .filter { path in
                var isDirectory: ObjCBool = false
                guard fileManager.fileExists(atPath: path, isDirectory: &isDirectory), isDirectory.boolValue else {
                    return false
                }
                return fileManager.fileExists(atPath: path + "/.claude.json")
            }
            .sorted()
    }

    /// The folder name without the leading `.claude-`; the whole folder name when nothing is left.
    /// `"/Users/me/.claude-backend"` -> `"backend"`, `"/Users/me/.claude-"` -> `".claude-"`.
    static func profileName(forFolder path: String) -> String {
        let folder = URL(fileURLWithPath: path).lastPathComponent
        let name = folder.hasPrefix(folderPrefix) ? String(folder.dropFirst(folderPrefix.count)) : folder
        return name.isEmpty ? folder : name
    }

    private static let folderPrefix = ".claude-"
}
