import SwiftUI

/// The main window's sidebar, grouped like System Settings: Usage, Profiles, Accounts, Tools, Settings. Selecting a row
/// goes through `DashboardViewModel.selectFromSidebar`; `MainWindow` renders the matching pane. The Profiles and
/// Accounts headers carry a + button that opens the Add Profile sheet and the Add Account wizard.
///
///     NavigationSplitView {
///         SidebarView(viewModel: vm, onAddProfile: { addingProfile = true }, onAddAccount: { showingSetup = true })
///     } detail: { ... }
struct SidebarView: View {
    @ObservedObject var viewModel: DashboardViewModel
    @ObservedObject private var profileStore: ProfileStore
    let onAddProfile: () -> Void
    let onAddAccount: () -> Void

    init(viewModel: DashboardViewModel, onAddProfile: @escaping () -> Void, onAddAccount: @escaping () -> Void) {
        self.viewModel = viewModel
        profileStore = viewModel.profileStore
        self.onAddProfile = onAddProfile
        self.onAddAccount = onAddAccount
    }

    var body: some View {
        List(selection: selectionBinding) {
            Section("Usage") {
                ForEach(SidebarItem.usageItems, id: \.self) { staticRow($0) }
            }
            Section {
                ForEach(profileStore.profiles) { profile in
                    profileRow(profile).tag(SidebarItem.profile(profile.id))
                }
            } header: {
                sectionHeader("Profiles", addHelp: "Add Profile", action: onAddProfile)
            }
            // Always shown, even with no accounts, so its + can add the first one.
            Section {
                ForEach(viewModel.accountStatesMembersFirst) { state in
                    accountRow(state).tag(SidebarItem.account(state.id))
                }
            } header: {
                sectionHeader("Accounts", addHelp: "Add Account", action: onAddAccount)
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

    /// A section title with a borderless + button at its trailing edge.
    private func sectionHeader(_ title: String, addHelp: String, action: @escaping () -> Void) -> some View {
        HStack {
            Text(title)
            Spacer()
            Button(action: action) {
                Image(systemName: "plus")
                    .font(.system(size: 11, weight: .semibold))
                    .frame(width: 18, height: 18)
                    .contentShape(Rectangle())
            }
            // MainWindow sets a bordered style for everything; a header button stays plain.
            .buttonStyle(.borderless)
            .help(addHelp)
            .accessibilityLabel(addHelp)
        }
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
