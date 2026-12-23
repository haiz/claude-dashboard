import SwiftUI

/// Main-window pane for one account, laid out like the Apple ID page in System
/// Settings: identity and usage gauges in one box, the usage chart, then actions.
/// Give it `.id(state.id)` so switching accounts rebuilds the chart state.
///
///     AccountPane(dashboardViewModel: vm, state: state)
///         .id(state.id)
struct AccountPane: View {
    @ObservedObject var dashboardViewModel: DashboardViewModel
    let state: AccountUsageState

    @StateObject private var chartViewModel: AccountDetailViewModel
    @State private var confirmingRemove = false
    /// This account's newest pings (`Self.recentPingCount`), newest first.
    @State private var recentPings: [PingLogEntry] = []

    private static let recentPingCount = 5

    init(dashboardViewModel: DashboardViewModel, state: AccountUsageState) {
        self.dashboardViewModel = dashboardViewModel
        self.state = state
        _chartViewModel = StateObject(wrappedValue: AccountDetailViewModel(
            accountId: state.id,
            logStore: dashboardViewModel.logStore,
            preselectedWindow: dashboardViewModel.preselectedWindow
        ))
    }

    var body: some View {
        VStack(spacing: 0) {
            PaneHeader(title: state.account.shownName) {
                if state.isLoading {
                    ProgressView().controlSize(.small)
                }
                if let availability = dashboardViewModel.switchAvailability[state.id],
                   let help = availability.switchHelp {
                    Button {
                        Task { await dashboardViewModel.requestSwitchClaudeCode(to: state.id) }
                    } label: {
                        Label("Switch", systemImage: "arrow.left.arrow.right")
                    }
                    .disabled(dashboardViewModel.isSwitchingClaudeCode)
                    .help(help)
                }
                if let kind = loginButtonKind {
                    RenewLoginButton(viewModel: dashboardViewModel, accountId: state.id,
                                     profileId: Profile.defaultId, kind: kind)
                }
                if dashboardViewModel.isActiveClaudeCodeAccount(state), dashboardViewModel.desktopDiffers {
                    Button {
                        Task { await dashboardViewModel.switchDesktop(to: state.id) }
                    } label: {
                        Label("Switch Desktop to this account", systemImage: "macwindow")
                    }
                    .disabled(dashboardViewModel.isSwitchingDesktop)
                    .help("Claude Desktop uses another account than Claude Code. Asks before closing Desktop.")
                }
                // Scoped to this account: a whole-fleet pass would re-fetch usage
                // nobody asked for and clear the error other cards are showing.
                // `refreshAll` skips expired accounts, so Re-sync is the way back.
                Button {
                    Task { await dashboardViewModel.refreshAll(only: [state.id]) }
                } label: {
                    Label("Refresh", systemImage: "arrow.clockwise")
                }
                .disabled(dashboardViewModel.isRefreshing || state.account.status == .expired)
                .help(state.account.status == .expired
                      ? "Session expired. Re-sync to read a fresh key from the browser."
                      : "Fetch the latest usage for this account")
            }
            // A grouped Form caps its content width on macOS, leaving wide
            // empty margins; a ScrollView of PaneSections fills the pane.
            ScrollView {
                VStack(alignment: .leading, spacing: 20) {
                    PaneSection { summary }
                    if let usage = state.usage, !usage.resetGrants.isEmpty {
                        LimitResetsSection(grants: usage.resetGrants,
                                           advice: { dashboardViewModel.resetPlan(for: state, now: $0).advice }) {
                            UsagePage.open(state.account)
                        }
                    }
                    PaneSection("Profiles") {
                        AccountProfilesList(viewModel: dashboardViewModel, accountId: state.id)
                    }
                    PaneSection("History") {
                        AccountDetailView(viewModel: chartViewModel, dashboardViewModel: dashboardViewModel)
                    }
                    PaneSection("Actions") { actions }
                    PaneSection("Recent pings") { recentPingsList }
                }
                .padding(.horizontal, 20)
                .padding(.bottom, 20)
            }
        }
        // The one path that moves the chart: this pane's gauges and picker, and
        // a popover gauge tapped while this account's pane is showing, all write
        // preselectedWindow. The picker keeps it equal to the chart's window, so
        // an unchanged value never means a stale chart.
        .onChange(of: dashboardViewModel.preselectedWindow) { window in
            chartViewModel.selectWindow(window)
        }
        .confirmationDialog("Remove \(state.account.shownName)?", isPresented: $confirmingRemove, titleVisibility: .visible) {
            Button("Remove Account", role: .destructive) {
                dashboardViewModel.accountStore.removeAccount(id: state.id)
            }
            Button("Cancel", role: .cancel) {}
        }
        .claudeCodeSwitchAlert(dashboardViewModel)
        .task(id: state.id) { await dashboardViewModel.pingController.loadLatest(for: state.id) }
        // A new ping (or a cleared log) changes `latest`; the list reads the log again.
        .task(id: dashboardViewModel.pingController.latest[state.id]?.id) {
            recentPings = await dashboardViewModel.pingController.logStore
                .fetch(accountId: state.id, limit: Self.recentPingCount)
        }
    }

    /// Default's login for this account, like the Switch button beside it.
    private var loginButtonKind: LoginButtonKind? {
        let isExpiring = dashboardViewModel.loginWarnings(for: Profile.defaultId).contains {
            if case .loginExpiring(_, state.id, _, false) = $0 { return true }
            return false
        }
        return .make(availability: dashboardViewModel.switchAvailability[state.id], isExpiring: isExpiring)
    }

    /// Identity and the usage gauges in one box: avatar, name and status on
    /// the leading side, the gauges at their natural width on the trailing side.
    private var summary: some View {
        HStack(alignment: .center, spacing: 14) {
            AccountAvatar(account: state.account, size: 56)
            VStack(alignment: .leading, spacing: 3) {
                HStack(spacing: 6) {
                    Text(state.account.shownName)
                        .font(.title3.weight(.semibold))
                    if dashboardViewModel.isActiveClaudeCodeAccount(state) {
                        Circle()
                            .fill(.green)
                            .frame(width: 8, height: 8)
                            .help("Currently active in Claude Code")
                    }
                    Text(state.account.plan.rawValue)
                        .font(.caption.bold())
                        .padding(.horizontal, 6)
                        .padding(.vertical, 2)
                        .background(state.account.plan.badgeColor.opacity(0.15))
                        .clipShape(Capsule())
                }
                if let email = state.account.shownEmail, email != state.account.shownName {
                    Text(email)
                        .foregroundStyle(.secondary)
                }
                statusLine
            }
            Spacer(minLength: 20)
            gauges
        }
        .padding(.vertical, 4)
    }

    /// Same guidance and Re-sync button as `AccountCard.expiredContent`; the
    /// Actions section also keeps a Re-sync row.
    @ViewBuilder private var statusLine: some View {
        if state.account.status == .expired {
            Label("Session expired", systemImage: "exclamationmark.triangle.fill")
                .foregroundStyle(.orange)
                .font(.callout)
            if state.account.source == .manual {
                Text("This key was pasted by hand, so it can't be read again. Press Re-sync to paste a new one.")
                    .font(.caption)
                    .foregroundStyle(.secondary)
            } else if let profileName = state.account.browserProfileName {
                Text("Open \(state.account.browser.displayName) Browser profile \"\(profileName)\" and login to claude.ai, then re-sync.")
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }
            // Why the last Re-sync failed. The account stays `.expired` on every
            // failure path, so without this line the button looks like it did nothing.
            if let error = state.error {
                Text(error)
                    .font(.caption)
                    .foregroundStyle(.red)
                    .fixedSize(horizontal: false, vertical: true)
            }
            Button("Re-sync") {
                Task { await dashboardViewModel.resyncAccount(state.id) }
            }
            .controlSize(.small)
            .help("Read a fresh session key from the browser")
        } else if let error = state.error {
            Text(error)
                .font(.callout)
                .foregroundStyle(.red)
        }
        if !dashboardViewModel.isExcludedFromAutoSwitch(state.id),
           let warning = dashboardViewModel.switchAvailability[state.id]?.loginWarning {
            Label(warning, systemImage: "exclamationmark.triangle.fill")
                .foregroundStyle(.orange)
                .font(.callout)
                .fixedSize(horizontal: false, vertical: true)
        }
    }

    @ViewBuilder private var gauges: some View {
        if let usage = state.usage {
            UsageGaugeRow(usage: usage, burnAnimal: dashboardViewModel.burnAnimalSource(for: state),
                          resetAdvice: { dashboardViewModel.resetPlan(for: state, now: $0).advice }, isCompact: false,
                          onOpenChart: { window in dashboardViewModel.openAccount(state.id, window: window) })
                .fixedSize()
        } else {
            Text(state.isLoading ? "Loading\u{2026}" : "No usage data yet.")
                .foregroundStyle(.secondary)
        }
    }

    private var actions: some View {
        VStack(spacing: 10) {
            actionRow("Pin to Top") {
                Toggle("", isOn: Binding(
                    get: { state.account.isPinned },
                    set: { _ in dashboardViewModel.togglePin(for: state.id) }
                ))
                .toggleStyle(.switch)
                .labelsHidden()
                .controlSize(.small)
            }
            // Default's controls: an account outside Default gets them on its profile's page.
            if dashboardViewModel.isDefaultMember(state.id) {
                Divider()
                actionRow("Exclude from Auto Switch") {
                    Toggle("", isOn: Binding(
                        get: { dashboardViewModel.isExcludedFromAutoSwitch(state.id) },
                        set: { dashboardViewModel.setExcludedFromAutoSwitch(state.id, $0) }
                    ))
                    .toggleStyle(.switch)
                    .labelsHidden()
                    .controlSize(.small)
                    .help("Auto Switch never moves Claude Code to this account; a manual Switch still can")
                }
            }
            if dashboardViewModel.showsPriorityControl(state) {
                Divider()
                actionRow("Switch here after 5h reset") {
                    Toggle("", isOn: Binding(
                        get: { dashboardViewModel.isPriorityTarget(state.id) },
                        set: { _ in dashboardViewModel.togglePriority(for: state.id) }
                    ))
                    .toggleStyle(.switch)
                    .labelsHidden()
                    .controlSize(.small)
                    .help("Switch Claude Code back to this account each time its 5h limit resets")
                }
            }
            Divider()
            actionRow("Start the 5h window now") {
                VStack(alignment: .trailing, spacing: 2) {
                    HStack(spacing: 6) {
                        if dashboardViewModel.pingController.inFlight.contains(state.id) {
                            ProgressView().controlSize(.small)
                        }
                        Button("Ping") {
                            Task { await dashboardViewModel.pingNow(state.id) }
                        }
                        .disabled(!dashboardViewModel.canPing(state))
                        .help("Send one short message from this account to start its 5h and 7d windows")
                    }
                    if let entry = dashboardViewModel.pingController.latest[state.id] {
                        Text(entry.caption(time: { $0.formatted(date: .omitted, time: .shortened) }))
                            .font(.caption)
                            .foregroundStyle(entry.outcome == .ok ? Color.secondary : Color.red)
                    }
                }
            }
            Divider()
            actionRow("Read a fresh session key from the browser") {
                Button("Re-sync") {
                    Task { await dashboardViewModel.resyncAccount(state.id) }
                }
                .help("Read a fresh session key from the browser")
            }
            Divider()
            actionRow("Remove this account from the dashboard") {
                Button("Remove Account\u{2026}", role: .destructive) {
                    confirmingRemove = true
                }
                .help("Remove this account from the dashboard")
            }
        }
    }

    @ViewBuilder private var recentPingsList: some View {
        if recentPings.isEmpty {
            Text("No pings yet.")
                .foregroundStyle(.secondary)
        } else {
            VStack(spacing: 0) {
                ForEach(Array(recentPings.enumerated()), id: \.element.id) { index, entry in
                    if index > 0 { Divider() }
                    PingLogRow(entry: entry, accountName: nil)
                        .padding(.vertical, 6)
                }
            }
        }
    }

    private func actionRow<Control: View>(_ title: String, @ViewBuilder control: () -> Control) -> some View {
        HStack {
            Text(title)
            Spacer()
            control()
        }
    }
}

/// The Claude Code profiles an account belongs to, each a link to its profile page, plus an
/// "Add to Profile" menu of the profiles it is not in yet (hidden once it is in all of them).
/// Observes `ProfileStore` itself, so a membership change made anywhere redraws it.
///
///     AccountProfilesList(viewModel: vm, accountId: state.id)
private struct AccountProfilesList: View {
    @ObservedObject var viewModel: DashboardViewModel
    @ObservedObject private var profileStore: ProfileStore
    let accountId: UUID

    init(viewModel: DashboardViewModel, accountId: UUID) {
        self.viewModel = viewModel
        self.profileStore = viewModel.profileStore
        self.accountId = accountId
    }

    var body: some View {
        let members = profileStore.profiles(containing: accountId)
        let others = profileStore.profiles.filter { !$0.accountIds.contains(accountId) }
        HStack(alignment: .center, spacing: 8) {
            if members.isEmpty {
                Text("In no profile. Auto Switch never picks it.")
                    .foregroundStyle(.secondary)
            } else {
                ForEach(members) { profile in
                    Button {
                        viewModel.selection = .profile(profile.id)
                    } label: {
                        Label(profile.name, systemImage: "folder")
                    }
                    .help("Open the \(profile.name) profile")
                }
            }
            Spacer(minLength: 8)
            if !others.isEmpty {
                Menu("Add to Profile") {
                    ForEach(others) { profile in
                        Button(profile.name) { add(to: profile.id) }
                    }
                }
                .fixedSize()
                .help("Add this account to another Claude Code profile")
            }
        }
    }

    /// Same as adding from the profile page: the login is captured and Switch state computed now.
    private func add(to profileId: UUID) {
        profileStore.addAccounts([accountId], to: profileId)
        Task { await viewModel.refreshClaudeCodeSwitchState() }
    }
}

/// A titled, rounded box standing in for a grouped `Form` section, without
/// the Form's width cap.
///
///     PaneSection("Actions") { actions }
///     PaneSection { summary }
struct PaneSection<Content: View>: View {
    let title: String?
    let content: Content

    init(_ title: String? = nil, @ViewBuilder content: () -> Content) {
        self.title = title
        self.content = content()
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            if let title {
                Text(title)
                    .font(.headline)
                    .padding(.leading, 4)
            }
            content
                .padding(12)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(Color.primary.opacity(0.04), in: RoundedRectangle(cornerRadius: 10, style: .continuous))
                .overlay(
                    RoundedRectangle(cornerRadius: 10, style: .continuous)
                        .strokeBorder(Color.primary.opacity(0.08))
                )
        }
    }
}
