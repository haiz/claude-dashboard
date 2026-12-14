import CryptoKit
import Foundation

/// Pure rules for a Claude Code config directory (`CLAUDE_CONFIG_DIR`): canonical path,
/// Keychain service name, file locations, folder-name slug and launch line.
/// Rules and fixture: `contract/profiles.md`, `contract/cases/profile-keychain-service.json`.
///
/// `configDir == nil` always means the Default profile (`~/.claude`, variable unset).
/// Example: `ConfigDirectory.keychainService(for: "/Users/me/.claude-pipeline")`
/// is `"Claude Code-credentials-d8f93b8d"`.
enum ConfigDirectory {

    /// Claude Code's Keychain service when `CLAUDE_CONFIG_DIR` is unset.
    static let defaultService = "Claude Code-credentials"

    /// Trims whitespace, expands a leading `~`, removes trailing `/`. Symlinks and `..`
    /// are left alone: Claude Code hashes the literal string, so `/x/` and `/x` are
    /// different Keychain entries and the canonical form must be one fixed spelling.
    /// Nil for an empty string or a relative path that is not under `~`.
    static func canonical(_ raw: String, home: String) -> String? {
        var path = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        let homeDir = stripTrailingSlashes(home)
        if path == "~" {
            path = homeDir
        } else if path.hasPrefix("~/") {
            path = homeDir + String(path.dropFirst(1))
        }
        guard path.hasPrefix("/") else { return nil }
        let stripped = stripTrailingSlashes(path)
        return stripped.isEmpty ? "/" : stripped
    }

    /// Keychain service Claude Code uses for a config dir: the bare default for nil, else
    /// `Claude Code-credentials-` + first 8 lowercase hex of SHA-256 over the UTF-8 of the
    /// literal string (callers pass canonical paths).
    static func keychainService(for configDir: String?) -> String {
        guard let configDir else { return defaultService }
        let digest = SHA256.hash(data: Data(configDir.utf8))
        let prefix = digest.prefix(4).map { String(format: "%02x", $0) }.joined()
        return "\(defaultService)-\(prefix)"
    }

    /// nil -> `<home>/.claude.json`; else `<configDir>/.claude.json`.
    static func claudeJSONURL(for configDir: String?, home: URL) -> URL {
        guard let configDir else { return home.appendingPathComponent(".claude.json") }
        return URL(fileURLWithPath: configDir).appendingPathComponent(".claude.json")
    }

    /// nil -> `<home>/.claude/projects`; else `<configDir>/projects`.
    static func projectsURL(for configDir: String?, home: URL) -> URL {
        guard let configDir else {
            return home.appendingPathComponent(".claude").appendingPathComponent("projects")
        }
        return URL(fileURLWithPath: configDir).appendingPathComponent("projects")
    }

    /// Lowercases; whitespace and `/` become `-`; every other character outside
    /// `[a-z0-9-]` is dropped; repeated `-` collapse; leading and trailing `-` are trimmed.
    /// `"My Work 2"` -> `"my-work-2"`, `"Caf\u{E9}/Ops!"` -> `"caf-ops"`.
    static func slug(_ name: String) -> String {
        var out = ""
        for ch in name.lowercased() {
            if ch.isWhitespace || ch == "/" || ch == "-" {
                if out.last != "-" { out.append("-") }
            } else if ch.isASCII, ch.isLetter || ch.isNumber {
                out.append(ch)
            }
        }
        while out.hasPrefix("-") { out.removeFirst() }
        while out.hasSuffix("-") { out.removeLast() }
        return out
    }

    /// `<home>/.claude-<slug(name)>`.
    static func suggestedPath(forName name: String, home: String) -> String {
        stripTrailingSlashes(home) + "/.claude-" + slug(name)
    }

    /// `CLAUDE_CONFIG_DIR=<path> claude`, or `claude` for Default. A path with characters
    /// outside `[A-Za-z0-9_/.,:@%+=-]` is single-quoted (embedded `'` as `'\''`).
    static func launchLine(for configDir: String?) -> String {
        guard let configDir else { return "claude" }
        return "CLAUDE_CONFIG_DIR=\(shellQuoted(configDir)) claude"
    }

    private static func stripTrailingSlashes(_ s: String) -> String {
        var t = s
        while t.hasSuffix("/") { t.removeLast() }
        return t
    }

    private static func shellQuoted(_ s: String) -> String {
        let safe = CharacterSet(charactersIn:
            "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789_/.,:@%+=-")
        if !s.isEmpty, s.unicodeScalars.allSatisfy(safe.contains) { return s }
        return "'" + s.replacingOccurrences(of: "'", with: "'\\''") + "'"
    }
}
