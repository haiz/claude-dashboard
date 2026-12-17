import Foundation

/// A problem the profile page shows under its header. Rules and texts: `contract/profiles.md`.
///
///     ProfileWarning.make(configDir: "/Users/me/.claude-p", folderMissing: true, slashVariant: false,
///                         copiedFromName: nil, activeEmail: nil, members: [], accounts: all,
///                         loginDeadlines: [:], notCaptured: [], now: Date())
///     // [.folderMissing(path: "/Users/me/.claude-p")]
enum ProfileWarning: Hashable {
    /// The profile's folder does not exist.
    case folderMissing(path: String)
    /// Claude Code was started with `CLAUDE_CONFIG_DIR` ending in a slash.
    case slashVariant(path: String)
    /// The folder's login is a copy of the one in another profile.
    case copiedChain(fromProfileName: String)
    /// The folder's active login is not a member. `knownAccountId` is set when the email is one
    /// of the app's accounts (the page offers "Add to profile"), nil when it is not.
    case activeNotMember(email: String, knownAccountId: UUID?)
    /// A member's vault login expires within `LoginExpiry.warningWindow` or has expired.
    /// `isActive`: the folder's Claude Code uses it (renewed by /login, not Renew Login).
    case loginExpiring(email: String, accountId: UUID, state: LoginExpiryState, isActive: Bool)
    /// Members Auto Switch cannot move Claude Code to: the profile holds no saved login for them
    /// (`SwitchAvailability.notCaptured`). One Switch press signs each in.
    case notCaptured(emails: [String])

    var message: String {
        switch self {
        case .folderMissing(let path):
            return "Folder not found: \(path)"
        case .slashVariant(let path):
            return "Claude Code may be using '\(path)/' (with a trailing slash). Launch it with the line above."
        case .copiedChain(let name):
            return "This folder's login was copied from \(name). Sign in again in this folder."
        case .activeNotMember(let email, let known):
            return known == nil
                ? "Signed in as \(email), not in your accounts. Add it first."
                : "Claude Code here uses \(email), which is not in this profile."
        case .loginExpiring(let email, _, let state, let isActive):
            let head = state == .expired
                ? "Claude Code login for \(email) has expired."
                : "Claude Code login for \(email) expires in \(Self.days(state))."
            if isActive { return head + " Run /login in Claude Code with it." }
            return head + (state == .expired
                ? " Auto Switch skips it until you renew it."
                : " Renew it so Auto Switch can keep using it.")
        case .notCaptured(let emails):
            return "Auto Switch can't move Claude Code to \(emails.joined(separator: ", ")) yet: no saved login. "
                + "Press Switch on \(emails.count == 1 ? "it" : "each") once to sign in."
        }
    }

    /// The warnings, in display order. Emails are compared case-insensitively.
    static func make(configDir: String?, folderMissing: Bool, slashVariant: Bool, copiedFromName: String?,
                     activeEmail: String?, members: [Account], accounts: [Account],
                     loginDeadlines: [UUID: Date], notCaptured: Set<UUID>, now: Date) -> [ProfileWarning] {
        var list: [ProfileWarning] = []
        if let configDir {
            if folderMissing { list.append(.folderMissing(path: configDir)) }
            if slashVariant { list.append(.slashVariant(path: configDir)) }
        }
        if let copiedFromName { list.append(.copiedChain(fromProfileName: copiedFromName)) }
        if let email = activeEmail {
            func matches(_ account: Account) -> Bool {
                account.email?.caseInsensitiveCompare(email) == .orderedSame
            }
            if !members.contains(where: matches) {
                list.append(.activeNotMember(email: email, knownAccountId: accounts.first(where: matches)?.id))
            }
        }
        for member in members {
            let state = LoginExpiry.state(deadline: loginDeadlines[member.id], now: now)
            guard state != .ok else { continue }
            let email = member.email ?? member.name
            let isActive = activeEmail.map { email.caseInsensitiveCompare($0) == .orderedSame } ?? false
            list.append(.loginExpiring(email: email, accountId: member.id, state: state, isActive: isActive))
        }
        let missing = members.filter { notCaptured.contains($0.id) }.map { $0.email ?? $0.name }
        if !missing.isEmpty { list.append(.notCaptured(emails: missing)) }
        return list
    }

    private static func days(_ state: LoginExpiryState) -> String {
        if case .expiring(let days) = state { return LoginExpiry.dayPhrase(days) }
        return ""
    }
}
