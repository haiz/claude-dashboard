import Foundation

/// State of the Switch Log pane: the rows, and the profile and account filters over them.
///
///     let vm = AutoSwitchLogViewModel(store: dashboard.autoSwitch.logStore,
///                                     accountStore: dashboard.accountStore,
///                                     profileStore: dashboard.profileStore)
///     await vm.load()
///     vm.profileFilter = Profile.defaultId   // Default's rows, including the ones with no profile id
///     vm.filteredEntries
@MainActor
final class AutoSwitchLogViewModel: ObservableObject {
    @Published var entries: [AutoSwitchLogEntry] = []
    /// nil shows every profile.
    @Published var profileFilter: UUID?
    /// nil shows every account.
    @Published var accountFilter: UUID?

    private let store: AutoSwitchLogStore
    private let accountStore: AccountStore
    private let profileStore: ProfileStore
    private let limit: Int

    init(store: AutoSwitchLogStore, accountStore: AccountStore, profileStore: ProfileStore, limit: Int = 500) {
        self.store = store
        self.accountStore = accountStore
        self.profileStore = profileStore
        self.limit = limit
    }

    /// What the filters offer.
    var profiles: [Profile] { profileStore.profiles }
    var accounts: [Account] { accountStore.accounts }

    /// `entries` after the filters. A row with no profile id is Default's. An account filter
    /// matches a row's `fromId` / `toId`; a row with neither (logged before the columns
    /// existed) matches when its `fromName` or `toName` is the account's name or email.
    var filteredEntries: [AutoSwitchLogEntry] {
        let account = accountFilter.flatMap { id in accounts.first { $0.id == id } }
        return entries.filter { entry in
            if let profileFilter, (entry.profileId ?? Profile.defaultId) != profileFilter { return false }
            guard let accountFilter else { return true }
            if entry.fromId != nil || entry.toId != nil {
                return entry.fromId == accountFilter || entry.toId == accountFilter
            }
            let names = [account?.name, account?.email].compactMap { $0 }
            return [entry.fromName, entry.toName].compactMap { $0 }.contains { names.contains($0) }
        }
    }

    func load() async {
        entries = await store.fetch(limit: limit)
    }

    func clear() async {
        await store.clear()
        entries = []
    }
}
