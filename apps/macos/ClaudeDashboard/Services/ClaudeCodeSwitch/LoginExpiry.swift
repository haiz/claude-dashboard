import Foundation

/// How close a vault login is to its `refreshTokenExpiresAt`. That deadline is fixed per
/// sign-in (a refresh does not move it), so the app can warn days ahead.
enum LoginExpiryState: Equatable {
    case ok
    /// Within `LoginExpiry.warningWindow`; whole days left, floored (0: under a day).
    case expiring(daysLeft: Int)
    /// At or past the deadline: the switcher reports `.loginExpired`.
    case expired
}

/// Pure rules for the login-expiry warning.
///
///     LoginExpiry.state(deadline: now + 3 * 86_400, now: now)   // .expiring(daysLeft: 3)
///     LoginExpiry.text(.expiring(daysLeft: 3))                  // "Login expires in 3 days"
enum LoginExpiry {
    static let warningWindow: TimeInterval = 7 * 86_400

    /// `.ok` for no deadline or one more than `warningWindow` away; `.expired` at or past it.
    static func state(deadline: Date?, now: Date) -> LoginExpiryState {
        guard let deadline else { return .ok }
        let remaining = deadline.timeIntervalSince(now)
        if remaining <= 0 { return .expired }
        if remaining > warningWindow { return .ok }
        return .expiring(daysLeft: Int(floor(remaining / 86_400)))
    }

    /// Short label for a state; nil for `.ok`.
    static func text(_ state: LoginExpiryState) -> String? {
        switch state {
        case .ok: return nil
        case .expired: return "Login expired"
        case .expiring(let days): return "Login expires in \(dayPhrase(days))"
        }
    }

    /// "less than a day", "1 day", "3 days".
    static func dayPhrase(_ days: Int) -> String {
        switch days {
        case ..<1: return "less than a day"
        case 1: return "1 day"
        default: return "\(days) days"
        }
    }
}
