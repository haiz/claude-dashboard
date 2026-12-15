import Foundation

/// Made-up account names for screenshots of a real dashboard. Debug builds only: launched
/// with `CLAUDE_DASHBOARD_DEMO_NAMES=1`, every account name and email is drawn as a fake one
/// (`team.platform@acme.dev`, ...), so a published screenshot shows no real address.
/// Display only: the stored accounts, the logs and Claude Code switching never see the
/// fakes. In a Release build `shown(_:)` returns its input.
///
///     DemoNames.configure(with: accountStore.accounts)   // once, at launch
///     Text(account.shownName)                            // a view
///     DemoNames.shown(entry.toName)                      // a name read from a log
enum DemoNames {
    static let variable = "CLAUDE_DASHBOARD_DEMO_NAMES"
    /// Stands in for an address that belongs to no current account (a deleted one in a log).
    static let unknown = "account@acme.dev"

    static let fakes = ["team.platform", "writers", "devops", "web.team", "api.team", "research",
                        "design", "data.science", "support", "mobile", "infra", "qa"]

    /// The fake for each real name and email, in account order. Pure.
    static func table(for accounts: [Account]) -> [String: String] {
        var table: [String: String] = [:]
        for (index, account) in accounts.enumerated() {
            let fake = (index < fakes.count ? fakes[index] : "account\(index + 1)") + "@acme.dev"
            table[account.name] = fake
            if let email = account.email { table[email] = fake }
            if let profile = account.browserProfileName { table[profile] = "Profile \(index + 1)" }
        }
        return table
    }

    /// `text` as drawn under `table`: its fake when it is a known name, else the text with
    /// every address in it replaced by its fake, or by `unknown` when no account has it. Pure.
    static func mask(_ text: String, table: [String: String]) -> String {
        if let fake = table[text] { return fake }
        let range = NSRange(text.startIndex..., in: text)
        var out = text
        for match in addressPattern.matches(in: text, range: range).reversed() {
            guard let found = Range(match.range, in: text), let target = Range(match.range, in: out) else { continue }
            let address = String(text[found])
            let fake = table[address] ?? (address.hasSuffix("@acme.dev") ? address : unknown)
            out.replaceSubrange(target, with: fake)
        }
        return out
    }

    private static let addressPattern = try! NSRegularExpression(
        pattern: "[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\\.[A-Za-z]{2,}")

    #if DEBUG
    private static let isEnabled = ProcessInfo.processInfo.environment[variable] == "1"
    private static var current: [String: String] = [:]
    #endif

    /// Builds the fakes from the stored accounts. Does nothing unless enabled in a Debug build.
    static func configure(with accounts: [Account]) {
        #if DEBUG
        if isEnabled { current = table(for: accounts) }
        #endif
    }

    static func shown(_ text: String) -> String {
        #if DEBUG
        return isEnabled ? mask(text, table: current) : text
        #else
        return text
        #endif
    }

    static func shown(_ text: String?) -> String? {
        text.map { shown($0) }
    }
}

extension Account {
    /// `name` as drawn on screen (see `DemoNames`).
    var shownName: String { DemoNames.shown(name) }
    /// `email` as drawn on screen (see `DemoNames`).
    var shownEmail: String? { DemoNames.shown(email) }
}
