import SwiftUI

/// "Renew Login": signs an account in again through its Browser profile and saves the fresh
/// Claude Code login for `profileId`, without switching (`DashboardViewModel.renewClaudeCodeLogin`).
///
///     RenewLoginButton(viewModel: vm, accountId: account.id, profileId: profile.id)
struct RenewLoginButton: View {
    @ObservedObject var viewModel: DashboardViewModel
    let accountId: UUID
    let profileId: UUID

    var body: some View {
        Button {
            Task { await viewModel.renewClaudeCodeLogin(for: accountId, in: profileId) }
        } label: {
            Label("Renew Login", systemImage: "key")
        }
        .disabled(viewModel.isSwitchingClaudeCode)
        .help("Sign this account in again in its Browser profile. Claude Code is not switched.")
    }
}
