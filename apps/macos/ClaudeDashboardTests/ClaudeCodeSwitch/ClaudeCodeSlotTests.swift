import XCTest
@testable import ClaudeDashboard

final class ClaudeCodeSlotTests: XCTestCase {

    private let entryKey = "Claude Code-credentials|me"

    func testSlotUsesGivenService() throws {
        let kc = InMemoryKeychain()
        let service = ConfigDirectory.keychainService(for: "/Users/test/.claude-pipeline")
        XCTAssertEqual(service, "Claude Code-credentials-d8f93b8d")
        let slot = KeychainClaudeCodeSlot(keychain: kc, account: "me", service: service)
        let c = try XCTUnwrap(OAuthCredential(json: Data(#"{"refreshToken":"r"}"#.utf8)))
        try slot.writeOAuth(c, expecting: nil)
        XCTAssertEqual(Array(kc.items.keys), ["Claude Code-credentials-d8f93b8d|me"])
        XCTAssertEqual(try slot.readOAuth(), c)
        let bare = KeychainClaudeCodeSlot(keychain: kc, account: "me", service: ConfigDirectory.defaultService)
        XCTAssertNil(try bare.readOAuth())
    }

    func testReadReturnsNilWhenEntryMissing() throws {
        let slot = KeychainClaudeCodeSlot(keychain: InMemoryKeychain(), account: "me", service: ConfigDirectory.defaultService)
        XCTAssertNil(try slot.readOAuth())
    }

    func testWriteReplacesOnlyClaudeAiOauthAndKeepsMcpOAuth() throws {
        let kc = InMemoryKeychain()
        kc.items[entryKey] = Data(#"{"claudeAiOauth":{"refreshToken":"old"},"mcpOAuth":{"figma":{"accessToken":"f"}},"other":{"k":1}}"#.utf8)
        let slot = KeychainClaudeCodeSlot(keychain: kc, account: "me", service: ConfigDirectory.defaultService)
        let new = try XCTUnwrap(OAuthCredential(json: Data(#"{"refreshToken":"new","expiresAt":5}"#.utf8)))

        try slot.writeOAuth(new, expecting: try slot.readOAuth())

        let root = try XCTUnwrap(OAuthAccountJSON.object(try XCTUnwrap(kc.items[entryKey])))
        XCTAssertEqual((root["mcpOAuth"] as? [String: Any])?.keys.sorted(), ["figma"])
        let figma = (root["mcpOAuth"] as? [String: Any])?["figma"] as? [String: Any]
        XCTAssertEqual(figma?["accessToken"] as? String, "f")
        XCTAssertEqual((root["other"] as? [String: Any])?["k"] as? Int, 1)
        XCTAssertEqual(try slot.readOAuth(), new)
    }

    func testWriteCreatesEntryWhenMissing() throws {
        let kc = InMemoryKeychain()
        let slot = KeychainClaudeCodeSlot(keychain: kc, account: "me", service: ConfigDirectory.defaultService)
        let c = try XCTUnwrap(OAuthCredential(json: Data(#"{"refreshToken":"r"}"#.utf8)))
        try slot.writeOAuth(c, expecting: nil)
        XCTAssertEqual(try slot.readOAuth(), c)
    }

    func testWriteThrowsChangedSinceReadAndKeepsBytesWhenEntryMovedOn() throws {
        let kc = InMemoryKeychain()
        let slot = KeychainClaudeCodeSlot(keychain: kc, account: "me", service: ConfigDirectory.defaultService)
        let seen = try XCTUnwrap(OAuthCredential(json: Data(#"{"refreshToken":"r1"}"#.utf8)))
        let refreshed = try XCTUnwrap(OAuthCredential(json: Data(#"{"refreshToken":"r2"}"#.utf8)))
        let target = try XCTUnwrap(OAuthCredential(json: Data(#"{"refreshToken":"t"}"#.utf8)))
        try slot.writeOAuth(refreshed, expecting: nil)
        let bytes = kc.items[entryKey]

        for expecting in [seen, nil] {
            XCTAssertThrowsError(try slot.writeOAuth(target, expecting: expecting)) {
                XCTAssertEqual($0 as? ClaudeCodeSlotError, .changedSinceRead)
            }
            XCTAssertEqual(kc.items[entryKey], bytes)
        }
        try slot.writeOAuth(target, expecting: refreshed)
        XCTAssertEqual(try slot.readOAuth(), target)
    }

    func testWriteExpectingACredentialThrowsWhenEntryMissing() throws {
        let kc = InMemoryKeychain()
        let slot = KeychainClaudeCodeSlot(keychain: kc, account: "me", service: ConfigDirectory.defaultService)
        let c = try XCTUnwrap(OAuthCredential(json: Data(#"{"refreshToken":"r"}"#.utf8)))
        XCTAssertThrowsError(try slot.writeOAuth(c, expecting: c)) {
            XCTAssertEqual($0 as? ClaudeCodeSlotError, .changedSinceRead)
        }
        XCTAssertNil(kc.items[entryKey])
    }

    func testVaultRoundTripKeyedByAccountId() throws {
        let kc = InMemoryKeychain()
        let vault = KeychainCredentialVault(keychain: kc)
        let id = UUID()
        let entry = VaultEntry(
            oauth: try XCTUnwrap(OAuthCredential(json: Data(#"{"refreshToken":"r"}"#.utf8))),
            oauthAccount: try XCTUnwrap(OAuthAccountJSON.canonical(["emailAddress": "a@b.co", "displayName": "Việt"])))

        XCTAssertNil(try vault.load(id))
        try vault.save(entry, for: id)

        XCTAssertNotNil(kc.items["ClaudeDashboard.cc-vault|\(id.uuidString)"])
        XCTAssertEqual(try vault.load(id), entry)
        XCTAssertNil(try vault.load(UUID()))
    }

    func testVaultDeleteRemovesOnlyThatAccountsItem() throws {
        let kc = InMemoryKeychain()
        let vault = KeychainCredentialVault(keychain: kc)
        let entry = VaultEntry(
            oauth: try XCTUnwrap(OAuthCredential(json: Data(#"{"refreshToken":"r"}"#.utf8))),
            oauthAccount: try XCTUnwrap(OAuthAccountJSON.canonical(["emailAddress": "a@b.co"])))
        let (gone, kept) = (UUID(), UUID())
        try vault.save(entry, for: gone)
        try vault.save(entry, for: kept)

        try vault.delete(gone)
        try vault.delete(gone)   // already gone: not an error

        XCTAssertNil(kc.items["ClaudeDashboard.cc-vault|\(gone.uuidString)"])
        XCTAssertNil(try vault.load(gone))
        XCTAssertEqual(try vault.load(kept), entry)
    }

    func testWriteThrowsAndKeepsBytesWhenEntryCorrupt() throws {
        let c = try XCTUnwrap(OAuthCredential(json: Data(#"{"refreshToken":"r"}"#.utf8)))
        for bytes in ["not json", "[1,2]"] {
            let kc = InMemoryKeychain()
            kc.items[entryKey] = Data(bytes.utf8)
            let slot = KeychainClaudeCodeSlot(keychain: kc, account: "me", service: ConfigDirectory.defaultService)
            XCTAssertThrowsError(try slot.writeOAuth(c, expecting: nil)) {
                XCTAssertEqual($0 as? ClaudeCodeSlotError, .unreadableEntry)
            }
            XCTAssertEqual(kc.items[entryKey], Data(bytes.utf8))
        }
    }

    func testReadThrowsWhenEntryCorrupt() {
        let kc = InMemoryKeychain()
        kc.items[entryKey] = Data("not json".utf8)
        let slot = KeychainClaudeCodeSlot(keychain: kc, account: "me", service: ConfigDirectory.defaultService)
        XCTAssertThrowsError(try slot.readOAuth()) {
            XCTAssertEqual($0 as? ClaudeCodeSlotError, .unreadableEntry)
        }
    }
}

extension ClaudeCodeCredentialSlot {
    /// Test setup and simulated Claude Code refreshes: replace whatever the entry holds.
    func overwrite(_ credential: OAuthCredential) throws {
        try writeOAuth(credential, expecting: try readOAuth())
    }
}
