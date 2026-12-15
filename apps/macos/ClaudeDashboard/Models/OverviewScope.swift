import Foundation

/// Which accounts the Overview pane shows: every account, or one profile's members. Stored
/// under `AppDefaults.overviewScopeKey` as `stored` ("" = All, else the profile's id). A
/// stored id no profile has (a deleted profile) reads as All, so the pane never goes blank.
///
///     let scope = OverviewScope(stored: raw, profiles: store.profiles)   // .profile(work.id)
///     scope.accountIds(from: [a, b, c], profiles: store.profiles)        // [a, c]: Work's, in full-list order
enum OverviewScope: Equatable {
    case all
    case profile(UUID)

    init(stored: String, profiles: [Profile]) {
        if let id = UUID(uuidString: stored), profiles.contains(where: { $0.id == id }) {
            self = .profile(id)
        } else {
            self = .all
        }
    }

    var stored: String {
        switch self {
        case .all: return ""
        case .profile(let id): return id.uuidString
        }
    }

    /// `allIds` filtered to the scope's members, keeping `allIds` order (so an account keeps
    /// its line color across scopes). A member with no entry in `allIds` is dropped; a profile
    /// not in `profiles` gives `allIds`.
    func accountIds(from allIds: [UUID], profiles: [Profile]) -> [UUID] {
        guard case .profile(let id) = self,
              let members = profiles.first(where: { $0.id == id })?.accountIds else { return allIds }
        let memberSet = Set(members)
        return allIds.filter { memberSet.contains($0) }
    }
}
