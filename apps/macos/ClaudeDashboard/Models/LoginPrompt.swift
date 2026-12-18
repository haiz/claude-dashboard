import Foundation

/// The modal behind a card's login warning icon: why the account has no usable Claude Code
/// login in `profileId`, and a Sign In button (`DashboardViewModel.confirmLoginPrompt`).
/// nil when the availability carries no warning (`SwitchAvailability.loginWarning`).
///
///     LoginPrompt.make(account: b, availability: .notCaptured, profileId: p.id, profileName: "Work")
///     // title "No Saved Claude Code Login", message names b's email and profile "Work"
struct LoginPrompt: Equatable {
    let accountId: UUID
    let profileId: UUID
    let title: String
    let message: String

    static let signInHelp = "Sign this account in in its Browser profile and save the login. Claude Code is not switched."

    static func make(account: Account, availability: SwitchAvailability?, profileId: UUID,
                     profileName: String) -> LoginPrompt? {
        let who = account.email ?? account.name
        let title: String
        let reason: String
        switch availability {
        case .notCaptured?:
            title = "No Saved Claude Code Login"
            reason = "Profile \"\(profileName)\" has no saved Claude Code login for \(who), "
                + "so Auto Switch can't move Claude Code to this account."
        case .loginExpired?:
            title = "Claude Code Login Expired"
            reason = "The saved Claude Code login for \(who) in profile \"\(profileName)\" has expired "
                + "(a login lasts about 30 days), so Auto Switch skips this account."
        case .active?, .ready?, .needsLogin?, nil:
            return nil
        }
        let browserProfile = account.browserProfileName.map { " (\(account.browser.displayName) profile \"\($0)\")" } ?? ""
        let steps = "Sign In opens this account's Browser profile\(browserProfile) on Claude's sign-in page. "
            + "Sign in there and click Authorize: the login is saved for this profile. Claude Code is not switched."
        return LoginPrompt(accountId: account.id, profileId: profileId, title: title,
                           message: reason + "\n\n" + steps)
    }
}
