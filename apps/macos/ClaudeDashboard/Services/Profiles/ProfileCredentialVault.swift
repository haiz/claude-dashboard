import Foundation

/// The app's per-account copies of Claude Code credentials, for one profile.
///
/// Items live under `KeychainCredentialVault.service`. The Default profile keeps the
/// pre-profiles key (the bare account UUID), so existing vault items stay valid; every other
/// profile uses `"<profileId>:<accountId>"`, so one account holds an independent credential
/// chain per profile and a chain is never shared between profiles.
///
///     let vault = ProfileCredentialVault(keychain: keychain, profileId: profile.id,
///                                        onSave: { store.recordVaultKey($0, for: profile.id) })
///     try vault.save(entry, for: account.id)
///     ProfileCredentialVault.deleteAll(of: account.id, profileIds: ids, keychain: keychain)
struct ProfileCredentialVault: CredentialVaulting {
    private let keychain: KeychainStoring
    private let profileId: UUID
    private let onSave: (String) -> Void

    /// `onSave` is called with the Keychain key after every successful save, Default included,
    /// so the caller can record the key (`ProfileStore.recordVaultKey`) for later cleanup.
    init(keychain: KeychainStoring, profileId: UUID, onSave: @escaping (String) -> Void) {
        self.keychain = keychain
        self.profileId = profileId
        self.onSave = onSave
    }

    /// Default: `accountId.uuidString`. Any other profile: `"<profileId>:<accountId>"`.
    static func key(profileId: UUID, accountId: UUID) -> String {
        profileId == Profile.defaultId ? accountId.uuidString : "\(profileId.uuidString):\(accountId.uuidString)"
    }

    func load(_ accountId: UUID) throws -> VaultEntry? {
        try keychain.read(service: KeychainCredentialVault.service, account: key(accountId))
            .flatMap(KeychainCredentialVault.decode)
    }

    func save(_ entry: VaultEntry, for accountId: UUID) throws {
        let key = key(accountId)
        try keychain.write(try KeychainCredentialVault.encode(entry), service: KeychainCredentialVault.service, account: key)
        onSave(key)
    }

    func delete(_ accountId: UUID) throws {
        try keychain.delete(service: KeychainCredentialVault.service, account: key(accountId))
    }

    /// Removes the account's copy under each of `profileIds`. Best effort: one failed delete
    /// does not stop the others, and a missing copy is not an error.
    static func deleteAll(of accountId: UUID, profileIds: [UUID], keychain: KeychainStoring) {
        for profileId in profileIds {
            try? keychain.delete(service: KeychainCredentialVault.service,
                                 account: key(profileId: profileId, accountId: accountId))
        }
    }

    private func key(_ accountId: UUID) -> String {
        Self.key(profileId: profileId, accountId: accountId)
    }
}
