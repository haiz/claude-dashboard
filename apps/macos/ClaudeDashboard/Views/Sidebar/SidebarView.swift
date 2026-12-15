import SwiftUI

/// The main window's sidebar, grouped like System Settings: Usage, Profiles, Accounts, Tools, Settings. Selecting a row
/// goes through `DashboardViewModel.selectFromSidebar`; `MainWindow` renders the matching pane.
///
///     NavigationSplitView { SidebarView(viewModel: vm) } detail: { ... }
struct SidebarView: View {
    @ObservedObject var viewModel: DashboardViewModel
    @ObservedObject private var profileStore: ProfileStore

    init(viewModel: DashboardViewModel) {
        self.viewModel = viewModel
        profileStore = viewModel.profileStore
    }

    var body: some View {
        List(selection: selectionBinding) {
            Section("Usage") {
                ForEach(SidebarItem.usageItems, id: \.self) { staticRow($0) }
            }
            Section("Profiles") {
                ForEach(profileStore.profiles) { profile in
                    profileRow(profile).tag(SidebarItem.profile(profile.id))
                }
            }
            if !viewModel.accountStates.isEmpty {
                Section("Accounts") {
                    ForEach(viewModel.accountStatesMembersFirst) { state in
                        accountRow(state).tag(SidebarItem.account(state.id))
                    }
                }
            }
            Section("Tools") {
                ForEach(SidebarItem.toolItems, id: \.self) { staticRow($0) }
            }
            Section("Settings") {
                ForEach(SidebarItem.settingsItems, id: \.self) { staticRow($0) }
            }
        }
        .listStyle(.sidebar)
        .navigationSplitViewColumnWidth(min: 200, ideal: 230, max: 300)
    }

    /// `List` selection is optional and a click on empty space clears it; keep the
    /// current pane instead of rendering nothing.
    private var selectionBinding: Binding<SidebarItem?> {
        Binding(
            get: { viewModel.selection },
            set: { if let item = $0 { viewModel.selectFromSidebar(item) } }
        )
    }

    private func staticRow(_ item: SidebarItem) -> some View {
        Label {
            Text(item.style?.title ?? "")
        } icon: {
            if let style = item.style {
                SettingsIcon(systemImage: style.systemImage, color: style.tileColor)
            }
        }
        .tag(item)
    }

    /// Name, a "Default" badge on Default, and a star on the selected profile.
    private func profileRow(_ profile: Profile) -> some View {
        HStack(spacing: 8) {
            SettingsIcon(systemImage: "terminal", color: .purple)
            Text(profile.name)
                .lineLimit(1)
                .truncationMode(.middle)
            if profile.isDefault {
                Text("Default")
                    .font(.caption2.bold())
                    .padding(.horizontal, 5)
                    .padding(.vertical, 1)
                    .background(Color.secondary.opacity(0.18), in: Capsule())
            }
            Spacer(minLength: 4)
            if profileStore.selectedId == profile.id {
                Image(systemName: "star.fill")
                    .font(.caption)
                    .foregroundStyle(.yellow)
                    .help("Selected profile")
                    .accessibilityLabel("Selected profile")
            }
        }
    }

    private func accountRow(_ state: AccountUsageState) -> some View {
        HStack(spacing: 8) {
            AccountAvatar(account: state.account, size: 20)
            Text(state.account.shownName)
                .foregroundStyle(viewModel.isInNoProfile(state.id) ? .secondary : .primary)
                .lineLimit(1)
                .truncationMode(.middle)
            Spacer(minLength: 4)
            if state.account.status == .expired {
                Image(systemName: "exclamationmark.triangle.fill")
                    .foregroundStyle(.orange)
            } else if let utilization = state.sidebarUtilization {
                Text("\(Int(utilization))%")
                    .monospacedDigit()
                    .foregroundStyle(DashboardViewModel.usageColor(for: utilization))
            }
        }
    }
}
