import Foundation

/// Why Auto Switch had nowhere to go: names every other account `AutoSwitchPlanner.isCandidate`
/// rejects, with its first reason. Pure; its text fills the `detail` of a "No candidate" log row.
///
///     CandidateDiagnosis.skipped(accounts, excluded: [])
///     // "Skipped: b@x.com (no saved login), c@x.com (7d at 100%)"; nil when nothing was skipped
enum CandidateDiagnosis {
    static func skipped(_ accounts: [AutoSwitchAccount], excluded: Set<UUID>) -> String? {
        let items = accounts.compactMap { a in reason(a, excluded: excluded).map { "\(a.displayName) (\($0))" } }
        return items.isEmpty ? nil : "Skipped: " + items.joined(separator: ", ")
    }

    private static func reason(_ a: AutoSwitchAccount, excluded: Set<UUID>) -> String? {
        guard !a.isActive else { return nil }
        switch a.availability {
        case .notCaptured?: return "no saved login"
        case .loginExpired?: return "login expired"
        case .needsLogin?: return "needs /login"
        default: break
        }
        if excluded.contains(a.id) { return "excluded or cooling down" }
        if !a.isUsable { return "account expired" }
        if !a.isFresh || a.usage == nil { return "usage not fresh" }
        if a.fiveHour >= 100 { return "5h at 100%" }
        if a.sevenDay >= 100 { return "7d at 100%" }
        return nil
    }
}
