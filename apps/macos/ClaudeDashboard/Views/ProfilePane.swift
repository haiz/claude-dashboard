import AppKit
import SwiftUI

/// Main-window pane for one profile: the launch line, warnings, the cards of its member
/// accounts and this profile's Auto Switch settings. Resolves the profile and its runtime, so a
/// profile deleted while selected renders nothing (the view model reselects the dashboard).
/// Give it `.id(profileId)` so switching profiles rebuilds the state.
///
///     ProfilePane(viewModel: vm, profileId: profile.id)
///         .id(profile.id)
struct ProfilePane: View {
    @ObservedObject var viewModel: DashboardViewModel
    @ObservedObject private var profileStore: ProfileStore
    @ObservedObject private var coordinator: ProfileCoordinator
    let profileId: UUID

    init(viewModel: DashboardViewModel, profileId: UUID) {
        self.viewModel = viewModel
        self.profileId = profileId
        profileStore = viewModel.profileStore
        coordinator = viewModel.profileCoordinator
    }

    var body: some View {
        if let profile = profileStore.profile(profileId), let runtime = coordinator.runtimes[profileId] {
            ProfilePaneContent(viewModel: viewModel, profileStore: profileStore, profile: profile, runtime: runtime)
        }
    }
}

/// Observes the runtime and its settings, so a refresh or a changed threshold redraws the page.
private struct ProfilePaneContent: View {
    @ObservedObject var viewModel: DashboardViewModel
    @ObservedObject var profileStore: ProfileStore
    @ObservedObject var runtime: ProfileRuntime
    @ObservedObject var settings: AutoSwitchSettings
    let profile: Profile

    @State private var showingAdd = false
    @State private var copied = false
    /// The active account the user asked to remove, with the prompt the dialog shows.
    @State private var pendingRemoval: PendingRemoval?

    private struct PendingRemoval {
        let state: AccountUsageState
        let prompt: DashboardViewModel.RemovalPrompt
    }

    private static let scrollTopID = "profile-top"

    init(viewModel: DashboardViewModel, profileStore: ProfileStore, profile: Profile, runtime: ProfileRuntime) {
        self.viewModel = viewModel
        self.profileStore = profileStore
        self.profile = profile
        self.runtime = runtime
        settings = runtime.autoSwitch.settings
    }

    private var members: [AccountUsageState] { viewModel.accountStates(in: profile.id) }
    private var launchLine: String { ConfigDirectory.launchLine(for: profile.configDir) }

    var body: some View {
        VStack(spacing: 0) {
            PaneHeader(title: profile.name) {
                if profile.isDefault { DefaultBadge() }
                if profileStore.selectedId == profile.id {
                    Label("Selected", systemImage: "star.fill")
                        .foregroundStyle(.yellow)
                        .help("This profile's usage is shown in the menu bar")
                        .accessibilityLabel("Selected profile")
                } else {
                    Button {
                        profileStore.select(profile.id)
                    } label: {
                        Label("Set as Selected", systemImage: "star")
                    }
                    .help("Show this profile's usage in the menu bar")
                }
                Button {
                    showingAdd = true
                } label: {
                    Label("Add Account", systemImage: "plus")
                }
                .disabled(viewModel.accountsAvailableToAdd(to: profile.id).isEmpty)
                .help(viewModel.accountsAvailableToAdd(to: profile.id).isEmpty
                      ? "Every account is already in this profile" : "Add accounts to this profile")
                if !members.isEmpty {
                    Button {
                        Task { await viewModel.refreshAll(only: Set(members.map(\.id))) }
                    } label: {
                        Label("Refresh", systemImage: "arrow.clockwise")
                    }
                    .disabled(viewModel.isRefreshing)
                    .help("Refresh usage for this profile's accounts")
                }
                Button {
                    AppDefaults.shared.set(OverviewScope.profile(profile.id).stored, forKey: AppDefaults.overviewScopeKey)
                    viewModel.selection = .overview
                } label: {
                    Label("Overview", systemImage: "chart.xyaxis.line")
                }
                .help("Show this profile's accounts on the Overview chart")
            }
            ScrollViewReader { proxy in
                ScrollView {
                    VStack(alignment: .leading, spacing: 16) {
                        launchSection
                        warningsSection
                        cards
                        ProfileAutoSwitchSection(
                            settings: settings,
                            setEnabled: { viewModel.setAutoSwitchEnabled($0, in: profile.id) },
                            openHelp: openHelp)
                    }
                    .padding(.horizontal, 20)
                    .padding(.bottom, 20)
                    .id(Self.scrollTopID)
                }
                .scrollsToTopAfterSwitch(viewModel, proxy: proxy, id: Self.scrollTopID)
            }
        }
        .claudeCodeSwitchAlert(viewModel)
        .sheet(isPresented: $showingAdd) {
            AddAccountsSheet(candidates: viewModel.accountsAvailableToAdd(to: profile.id),
                             onAdd: { addAccounts($0); showingAdd = false },
                             onCancel: { showingAdd = false })
                .buttonStyle(HoverBorderedButtonStyle())
        }
        .confirmationDialog(
            pendingRemoval?.prompt.title ?? "",
            isPresented: Binding(get: { pendingRemoval != nil }, set: { if !$0 { pendingRemoval = nil } }),
            titleVisibility: .visible, presenting: pendingRemoval
        ) { pending in
            Button(pending.prompt.confirmTitle, role: .destructive) {
                Task { await viewModel.confirmRemoval(of: pending.state, from: profile, as: pending.prompt) }
            }
            Button("Cancel", role: .cancel) {}
        } message: { pending in
            Text(pending.prompt.message)
        }
    }

    // MARK: - Sections

    private var launchSection: some View {
        PaneSection("Launch") {
            VStack(alignment: .leading, spacing: 6) {
                HStack {
                    Text(launchLine)
                        .font(.system(.body, design: .monospaced))
                        .textSelection(.enabled)
                        .lineLimit(2)
                    Spacer(minLength: 12)
                    Button(copied ? "Copied" : "Copy", action: copyLaunchLine)
                        .help("Copy the launch line")
                }
                Text(profile.isDefault
                     ? "Run this in a terminal to start Claude Code with the default config folder, ~/.claude."
                     : "Run this in a terminal to start Claude Code in this profile's folder.")
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }
        }
    }

    @ViewBuilder private var warningsSection: some View {
        let warnings = viewModel.profileWarnings(for: profile)
        if !warnings.isEmpty {
            VStack(alignment: .leading, spacing: 8) {
                ForEach(warnings, id: \.self) { warning in
                    HStack(alignment: .firstTextBaseline, spacing: 8) {
                        Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(.orange)
                        Text(warning.linkedMessage)
                            .fixedSize(horizontal: false, vertical: true)
                            .signInLinks(viewModel, profileId: profile.id)
                        Spacer(minLength: 8)
                        if case .activeNotMember(_, let accountId?) = warning {
                            Button("Add to profile") { addAccounts([accountId]) }
                                .help("Make this account a member of the profile")
                        }
                        if case .loginExpiring(_, let accountId, _, false) = warning {
                            RenewLoginButton(viewModel: viewModel, accountId: accountId, profileId: profile.id, kind: .renew)
                        }
                    }
                }
            }
            .padding(12)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(Color.orange.opacity(0.1), in: RoundedRectangle(cornerRadius: 10, style: .continuous))
        }
    }

    @ViewBuilder private var cards: some View {
        if members.isEmpty {
            VStack(spacing: 10) {
                Text("No accounts in this profile")
                    .font(.title3.bold())
                Text("Add accounts to switch Claude Code between them here.")
                    .foregroundStyle(.secondary)
                Button("Add Account") { showingAdd = true }
                    .disabled(viewModel.accountsAvailableToAdd(to: profile.id).isEmpty)
                    .help(viewModel.accountsAvailableToAdd(to: profile.id).isEmpty
                          ? "Every account is already in this profile" : "Add accounts to this profile")
            }
            .frame(maxWidth: .infinity)
            .padding(.vertical, 30)
        } else {
            AccountCardGrid(viewModel: viewModel, states: members, profileId: profile.id,
                            onRemove: requestRemove)
        }
    }

    // MARK: - Actions

    private func copyLaunchLine() {
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(launchLine, forType: .string)
        copied = true
        Task {
            try? await Task.sleep(nanoseconds: 1_500_000_000)
            copied = false
        }
    }

    /// New members get their login captured and their Switch state computed now, not at the
    /// next refresh.
    private func addAccounts(_ ids: [UUID]) {
        profileStore.addAccounts(ids, to: profile.id)
        Task { await viewModel.refreshClaudeCodeSwitchState() }
    }

    /// The profile's active account is confirmed first (the dialog names who takes over); any
    /// other account goes at once.
    private func requestRemove(_ state: AccountUsageState) {
        Task {
            if let prompt = await viewModel.removalPrompt(for: state, from: profile) {
                pendingRemoval = PendingRemoval(state: state, prompt: prompt)
            } else {
                viewModel.profileCoordinator.removeAccount(state.id, from: profile.id)
            }
        }
    }

    private func openHelp(_ topic: HelpTopic) {
        viewModel.helpFocus = topic
        viewModel.selection = .help
    }
}

/// The small "Default" capsule shared by the sidebar row and the pane header.
private struct DefaultBadge: View {
    var body: some View {
        Text("Default")
            .font(.caption.bold())
            .padding(.horizontal, 6)
            .padding(.vertical, 2)
            .background(Color.secondary.opacity(0.18), in: Capsule())
    }
}

/// Auto Switch for one profile: on/off, the 5h and 7d thresholds and the popover toggle, bound
/// to that profile's `AutoSwitchSettings` (Default's included).
private struct ProfileAutoSwitchSection: View {
    @ObservedObject var settings: AutoSwitchSettings
    let setEnabled: (Bool) -> Void
    let openHelp: (HelpTopic) -> Void

    var body: some View {
        PaneSection("Auto Switch") {
            VStack(spacing: 10) {
                row("Enable auto switch", SettingsTips.autoSwitch) {
                    Toggle("", isOn: Binding(get: { settings.isEnabled }, set: setEnabled))
                        .toggleStyle(.switch).labelsHidden().controlSize(.small)
                }
                Divider()
                row("Switch at 5h usage", SettingsTips.fiveHourThreshold) {
                    Stepper("\(settings.fiveHourThreshold)%", value: $settings.fiveHourThreshold,
                            in: AutoSwitchSettings.fiveHourRange)
                }
                Divider()
                row("Switch at 7d usage", SettingsTips.sevenDayThreshold) {
                    Stepper("\(settings.sevenDayThreshold)%", value: $settings.sevenDayThreshold,
                            in: AutoSwitchSettings.sevenDayRange)
                }
                Divider()
                row("Show toggle in menu bar popover", SettingsTips.menuBarToggle) {
                    Toggle("", isOn: $settings.showWidgetToggle)
                        .toggleStyle(.switch).labelsHidden().controlSize(.small)
                }
                Text("Moves Claude Code in this profile only, between the accounts listed above. Tick a card's bolt for its home account; use its menu to exclude an account.")
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
        }
    }

    private func row<Control: View>(_ title: String, _ tip: SettingTip,
                                    @ViewBuilder control: () -> Control) -> some View {
        HStack(spacing: 4) {
            Text(title)
            InfoTip(tip) { openHelp(tip.topic) }
            Spacer()
            control()
        }
    }
}

/// Multi-select of the accounts not yet in the profile.
private struct AddAccountsSheet: View {
    let candidates: [AccountUsageState]
    let onAdd: ([UUID]) -> Void
    let onCancel: () -> Void
    @State private var selected: Set<UUID> = []

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text("Add accounts to this profile").font(.headline)
            ScrollView {
                VStack(alignment: .leading, spacing: 8) {
                    ForEach(candidates) { state in
                        Toggle(isOn: Binding(
                            get: { selected.contains(state.id) },
                            set: { if $0 { selected.insert(state.id) } else { selected.remove(state.id) } })) {
                            HStack(spacing: 8) {
                                AccountAvatar(account: state.account, size: 20)
                                Text(state.account.shownEmail ?? state.account.shownName)
                                    .lineLimit(1)
                                    .truncationMode(.middle)
                            }
                        }
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            .frame(maxHeight: 240)
            HStack {
                Spacer()
                Button("Cancel", action: onCancel)
                    .keyboardShortcut(.cancelAction)
                Button("Add") { onAdd(candidates.map(\.id).filter(selected.contains)) }
                    .keyboardShortcut(.defaultAction)
                    .disabled(selected.isEmpty)
            }
        }
        .padding(20)
        .frame(width: 380)
    }
}
