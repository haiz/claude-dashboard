import Foundation

/// A problem the profile page shows under its header. Rules and texts: `contract/profiles.md`.
///
///     ProfileWarning.make(configDir: "/Users/me/.claude-p", folderMissing: true, slashVariant: false,
///                         copiedFromName: nil, activeEmail: nil, members: [], accounts: all)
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
        }
    }

    /// The warnings, in display order. Emails are compared case-insensitively.
    static func make(configDir: String?, folderMissing: Bool, slashVariant: Bool, copiedFromName: String?,
                     activeEmail: String?, members: [Account], accounts: [Account]) -> [ProfileWarning] {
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
        return list
    }
}
