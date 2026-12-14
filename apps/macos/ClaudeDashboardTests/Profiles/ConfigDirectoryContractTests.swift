import XCTest
@testable import ClaudeDashboard

/// Drives `ConfigDirectory` from `contract/cases/profile-keychain-service.json`.
final class ConfigDirectoryContractTests: XCTestCase {

    private func fixture() throws -> [String: Any] {
        let data = try ContractFixtures.data("cases/profile-keychain-service.json")
        // A broken contract file must fail the suite, never skip it.
        return try XCTUnwrap(try JSONSerialization.jsonObject(with: data) as? [String: Any],
                             "cases/profile-keychain-service.json must be an object")
    }

    private func cases(_ key: String) throws -> [[String: Any]] {
        let list = try XCTUnwrap(try fixture()[key] as? [[String: Any]], "missing array \(key)")
        XCTAssertFalse(list.isEmpty, "contract case list \(key) is empty")
        return list
    }

    func testKeychainServiceCases() throws {
        for c in try cases("service") {
            let configDir = c["configDir"] as? String   // null -> nil (Default)
            XCTAssertEqual(ConfigDirectory.keychainService(for: configDir),
                           c["expected"] as? String, "configDir: \(configDir ?? "nil")")
        }
    }

    func testCanonicalCases() throws {
        let home = try XCTUnwrap(try fixture()["home"] as? String)
        for c in try cases("canonical") {
            let raw = try XCTUnwrap(c["raw"] as? String)
            XCTAssertEqual(ConfigDirectory.canonical(raw, home: home),
                           c["expected"] as? String, "raw: \(raw.debugDescription)")
        }
    }

    func testSlugCases() throws {
        for c in try cases("slug") {
            let name = try XCTUnwrap(c["name"] as? String)
            XCTAssertEqual(ConfigDirectory.slug(name), c["expected"] as? String,
                           "name: \(name.debugDescription)")
        }
    }

    func testDefaultService() {
        XCTAssertEqual(ConfigDirectory.defaultService, "Claude Code-credentials")
    }

    func testSuggestedPath() {
        XCTAssertEqual(ConfigDirectory.suggestedPath(forName: "Pipeline", home: "/Users/test"),
                       "/Users/test/.claude-pipeline")
    }

    func testClaudeJSONURL() {
        let home = URL(fileURLWithPath: "/Users/test")
        XCTAssertEqual(ConfigDirectory.claudeJSONURL(for: nil, home: home).path, "/Users/test/.claude.json")
        XCTAssertEqual(ConfigDirectory.claudeJSONURL(for: "/a/b", home: home).path, "/a/b/.claude.json")
    }

    func testProjectsURL() {
        let home = URL(fileURLWithPath: "/Users/test")
        XCTAssertEqual(ConfigDirectory.projectsURL(for: nil, home: home).path, "/Users/test/.claude/projects")
        XCTAssertEqual(ConfigDirectory.projectsURL(for: "/a/b", home: home).path, "/a/b/projects")
    }

    func testLaunchLine() {
        XCTAssertEqual(ConfigDirectory.launchLine(for: nil), "claude")
        XCTAssertEqual(ConfigDirectory.launchLine(for: "/Users/test/.claude-x"),
                       "CLAUDE_CONFIG_DIR=/Users/test/.claude-x claude")
        XCTAssertEqual(ConfigDirectory.launchLine(for: "/Users/test/My Work"),
                       "CLAUDE_CONFIG_DIR='/Users/test/My Work' claude")
        XCTAssertEqual(ConfigDirectory.launchLine(for: "/Users/test/it's"),
                       "CLAUDE_CONFIG_DIR='/Users/test/it'\\''s' claude")
    }
}
