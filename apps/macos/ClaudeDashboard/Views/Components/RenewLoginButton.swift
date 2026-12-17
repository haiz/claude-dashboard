import SwiftUI

/// Which sign-in button an account gets: "Sign In" when the profile holds no login for it yet,
/// "Renew Login" when the saved one is expiring or expired, none otherwise.
///
///     LoginButtonKind.make(availability: .notCaptured, isExpiring: false)   // .signIn
///     LoginButtonKind.make(availability: .ready, isExpiring: true)          // .renew
enum LoginButtonKind: String {
    case signIn = "Sign In"
    case renew = "Renew Login"

    /// `isExpiring`: the account has a `ProfileWarning.loginExpiring` and is not the active one.
    static func make(availability: SwitchAvailability?, isExpiring: Bool) -> LoginButtonKind? {
        if availability == .notCaptured { return .signIn }
        return isExpiring ? .renew : nil
    }

    var help: String {
        switch self {
        case .signIn: return "Sign this account in in its Browser profile and save the login. Claude Code is not switched."
        case .renew: return "Sign this account in again in its Browser profile. Claude Code is not switched."
        }
    }
}

/// Signs an account in through its Browser profile and saves the fresh Claude Code login for
/// `profileId`, without switching (`DashboardViewModel.renewClaudeCodeLogin`).
///
///     RenewLoginButton(viewModel: vm, accountId: account.id, profileId: profile.id, kind: .renew)
struct RenewLoginButton: View {
    @ObservedObject var viewModel: DashboardViewModel
    let accountId: UUID
    let profileId: UUID
    let kind: LoginButtonKind

    var body: some View {
        Button {
            Task { await viewModel.renewClaudeCodeLogin(for: accountId, in: profileId) }
        } label: {
            Label(kind.rawValue, systemImage: "key")
        }
        .disabled(viewModel.isSwitchingClaudeCode)
        .help(kind.help)
    }
}
