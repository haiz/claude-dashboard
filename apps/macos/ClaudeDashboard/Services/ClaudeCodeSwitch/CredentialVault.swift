import Foundation

/// The app's per-account copies of Claude Code credentials.
protocol CredentialVaulting {
    func load(_ accountId: UUID) throws -> VaultEntry?
    func save(_ entry: VaultEntry, for accountId: UUID) throws
    /// Removes the account's copy; a missing copy is not an error.
    func delete(_ accountId: UUID) throws
}

/// One Keychain item per dashboard account, holding
/// `{"claudeAiOauth": {...}, "oauthAccount": {...}}`.
///
///     let vault = KeychainCredentialVault(keychain: SecurityCLIKeychain())
///     try vault.save(entry, for: account.id)
///     try vault.delete(account.id)   // when the account is removed
struct KeychainCredentialVault: CredentialVaulting {
    static let service = "ClaudeDashboard.cc-vault"

    private let keychain: KeychainStoring

    init(keychain: KeychainStoring) {
        self.keychain = keychain
    }

    func load(_ accountId: UUID) throws -> VaultEntry? {
        try keychain.read(service: Self.service, account: accountId.uuidString).flatMap(Self.decode)
    }

    func save(_ entry: VaultEntry, for accountId: UUID) throws {
        try keychain.write(try Self.encode(entry), service: Self.service, account: accountId.uuidString)
    }

    func delete(_ accountId: UUID) throws {
        try keychain.delete(service: Self.service, account: accountId.uuidString)
    }

    /// The item's JSON, shared with `ProfileCredentialVault`. Nil when it is not a vault entry.
    static func decode(_ data: Data) -> VaultEntry? {
        guard let root = OAuthAccountJSON.object(data),
              let oauthObject = root["claudeAiOauth"] as? [String: Any],
              let oauth = OAuthCredential(object: oauthObject),
              let accountObject = root["oauthAccount"],
              let oauthAccount = OAuthAccountJSON.canonical(accountObject) else { return nil }
        return VaultEntry(oauth: oauth, oauthAccount: oauthAccount)
    }

    static func encode(_ entry: VaultEntry) throws -> Data {
        let root: [String: Any] = [
            "claudeAiOauth": entry.oauth.object,
            "oauthAccount": OAuthAccountJSON.object(entry.oauthAccount) ?? [:],
        ]
        return try JSONSerialization.data(withJSONObject: root, options: [.sortedKeys, .withoutEscapingSlashes])
    }
}
