import Foundation
import Combine

/// State of the Ping Log pane.
///
///     let vm = PingLogViewModel(store: dashboard.pingController.logStore,
///                               accountStore: dashboard.accountStore)
///     await vm.load()
@MainActor
final class PingLogViewModel: ObservableObject {
    @Published var entries: [PingLogEntry] = []
    /// nil shows every account. Call `load()` after changing it.
    @Published var accountFilter: UUID?

    private let store: PingLogStore
    private let accountStore: AccountStore
    private let limit: Int
    private let onClear: () -> Void

    /// `onClear` runs after the log is cleared (e.g. to empty the account page captions).
    init(store: PingLogStore, accountStore: AccountStore, limit: Int = 500,
         onClear: @escaping () -> Void = {}) {
        self.onClear = onClear
        self.store = store
        self.accountStore = accountStore
        self.limit = limit
    }

    func load() async {
        if let accountFilter {
            entries = await store.fetch(accountId: accountFilter, limit: limit)
        } else {
            entries = await store.fetch(limit: limit)
        }
    }

    func clear() async {
        await store.clear()
        entries = []
        onClear()
    }

    /// The Clear All prompt. Clear All empties the whole log; under an account filter the
    /// prompt says so.
    var clearTitle: String {
        accountFilter == nil ? "Clear the ping log?" : "Clear every account's pings?"
    }

    var clearMessage: String? {
        accountFilter == nil ? nil : "Clear All deletes the pings of every account, not only the one shown."
    }

    /// The accounts the filter offers.
    var accounts: [Account] { accountStore.accounts }

    /// "Removed account" once the account is gone; its rows stay until they age out.
    func accountName(for id: UUID) -> String {
        accountStore.accounts.first(where: { $0.id == id })?.shownName ?? "Removed account"
    }
}
