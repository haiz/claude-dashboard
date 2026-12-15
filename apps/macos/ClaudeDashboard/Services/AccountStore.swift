import Foundation
import Combine

final class AccountStore: ObservableObject {
    @Published private(set) var accounts: [Account] = []
    /// True when this launch found the stored blob unreadable and moved it aside
    /// (`AccountStoreQuarantine`): `accounts` is then not the user's real list, so nothing
    /// may be deleted because an account seems gone (`ProfileCoordinator` skips its
    /// destructive reconcile). Stays true until the next launch.
    let loadWasQuarantined: Bool

    private let defaults: UserDefaults
    /// Also the key `ProfileStore` reads to migrate and reconcile.
    static let storageKey = "claude-dashboard.accounts"
    private var storageKey: String { Self.storageKey }

    init(defaults: UserDefaults = AppDefaults.shared) {
        self.defaults = defaults

        // Every mutation on this store calls `persist()`, so reading
        // unparseable bytes as an empty list would write over them on the
        // user's next add. `AccountStoreQuarantine` moves them aside first
        // (`contract/account-schema.md`'s "An unreadable store is not an empty
        // store"). Nothing surfaces this in the UI yet; what this call buys is
        // that the bytes still exist to surface.
        let loaded = AccountStoreQuarantine.decodeForWrite(from: defaults, key: Self.storageKey)
        self.accounts = loaded.accounts
        self.loadWasQuarantined = loaded.quarantined != nil
        DemoNames.configure(with: loaded.accounts)
    }

    func addAccount(_ account: Account) {
        accounts.append(account)
        persist()
    }

    func removeAccount(id: UUID) {
        accounts.removeAll { $0.id == id }
        persist()
    }

    func updateAccount(_ account: Account) {
        guard let index = accounts.firstIndex(where: { $0.id == account.id }) else { return }
        accounts[index] = account
        persist()
    }

    func saveSessionKey(_ key: String, for accountId: UUID) {
        guard let index = accounts.firstIndex(where: { $0.id == accountId }) else { return }
        accounts[index].sessionKey = CryptoService.encrypt(key) ?? key
        persist()
    }

    func loadSessionKey(for accountId: UUID) -> String? {
        guard let encrypted = accounts.first(where: { $0.id == accountId })?.sessionKey else { return nil }
        return CryptoService.decrypt(encrypted) ?? encrypted
    }

    // MARK: - Persistence

    private func persist() {
        let existing = defaults.data(forKey: storageKey)
        guard let data = try? AccountStoreCodec.encode(accounts, over: existing) else { return }
        defaults.set(data, forKey: storageKey)
    }
}
