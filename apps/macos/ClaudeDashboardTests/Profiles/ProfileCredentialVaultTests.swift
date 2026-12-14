import XCTest
@testable import ClaudeDashboard

final class ProfileCredentialVaultTests: XCTestCase {

    private let account = UUID(uuidString: "A0000000-0000-0000-0000-000000000001")!
    private let other = UUID(uuidString: "B0000000-0000-0000-0000-000000000002")!
    private let profile = UUID(uuidString: "11111111-1111-1111-1111-111111111111")!
    private let kc = InMemoryKeychain()

    private func entry(_ token: String) throws -> VaultEntry {
        VaultEntry(oauth: try XCTUnwrap(OAuthCredential(json: Data("{\"refreshToken\":\"\(token)\"}".utf8))),
                   oauthAccount: try XCTUnwrap(OAuthAccountJSON.canonical(["emailAddress": "a@x.com"])))
    }

    private func vault(_ id: UUID, onSave: @escaping (String) -> Void = { _ in }) -> ProfileCredentialVault {
        ProfileCredentialVault(keychain: kc, profileId: id, onSave: onSave)
    }

    func testDefaultUsesBareUUIDKey() throws {
        var saved: [String] = []
        try vault(Profile.defaultId, onSave: { saved.append($0) }).save(try entry("d"), for: account)
        XCTAssertEqual(Array(kc.items.keys), ["ClaudeDashboard.cc-vault|\(account.uuidString)"])
        XCTAssertEqual(saved, [account.uuidString])
        XCTAssertEqual(ProfileCredentialVault.key(profileId: Profile.defaultId, accountId: account), account.uuidString)
        XCTAssertEqual(try KeychainCredentialVault(keychain: kc).load(account), try entry("d"))
    }

    func testOtherProfileUsesPrefixedKey() throws {
        var saved: [String] = []
        try vault(profile, onSave: { saved.append($0) }).save(try entry("p"), for: account)
        let key = "\(profile.uuidString):\(account.uuidString)"
        XCTAssertEqual(Array(kc.items.keys), ["ClaudeDashboard.cc-vault|\(key)"])
        XCTAssertEqual(saved, [key])
        XCTAssertEqual(ProfileCredentialVault.key(profileId: profile, accountId: account), key)
        XCTAssertEqual(try vault(profile).load(account), try entry("p"))
    }

    func testProfilesDoNotSeeEachOther() throws {
        try vault(profile).save(try entry("p"), for: account)
        XCTAssertNil(try vault(Profile.defaultId).load(account))
        try vault(Profile.defaultId).save(try entry("d"), for: account)
        XCTAssertEqual(try vault(profile).load(account), try entry("p"))
        XCTAssertEqual(try vault(Profile.defaultId).load(account), try entry("d"))
    }

    func testDeleteRemovesOnlyThisProfilesCopy() throws {
        try vault(profile).save(try entry("p"), for: account)
        try vault(Profile.defaultId).save(try entry("d"), for: account)
        try vault(profile).delete(account)
        XCTAssertNil(try vault(profile).load(account))
        XCTAssertNotNil(try vault(Profile.defaultId).load(account))
    }

    func testDeleteAllRemovesEveryCopyOfThatAccountOnly() throws {
        let ids = [Profile.defaultId, profile]
        for id in ids {
            try vault(id).save(try entry("x"), for: account)
            try vault(id).save(try entry("y"), for: other)
        }
        ProfileCredentialVault.deleteAll(of: account, profileIds: ids, keychain: kc)
        for id in ids {
            XCTAssertNil(try vault(id).load(account))
            XCTAssertNotNil(try vault(id).load(other))
        }
    }
}
