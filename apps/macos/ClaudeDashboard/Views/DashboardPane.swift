import SwiftUI

/// Dashboard pane: the account card grid (unchanged cards) or the empty state.
///
///     DashboardPane(viewModel: vm, onAddAccount: { showingSetup = true })
struct DashboardPane: View {
    @ObservedObject var viewModel: DashboardViewModel
    let onAddAccount: () -> Void
    private static let scrollTopID = "cards-top"

    var body: some View {
        VStack(spacing: 0) {
            PaneHeader(title: "Dashboard") {
                UsageRatioButton(controller: viewModel.ratioController)
                if !viewModel.accountStates.isEmpty {
                    Button {
                        Task { await viewModel.refreshAll() }
                    } label: {
                        Label("Refresh", systemImage: "arrow.clockwise")
                    }
                    .disabled(viewModel.isRefreshing)
                    .help("Refresh usage for all accounts")
                }
            }
            if viewModel.accountStates.isEmpty {
                emptyStateView
            } else {
                ScrollViewReader { proxy in
                    ScrollView {
                        AccountCardGrid(viewModel: viewModel, states: viewModel.accountStates,
                                        profileId: Profile.defaultId)
                        .padding(.horizontal, 20)
                        .padding(.bottom, 20)
                        .id(Self.scrollTopID)
                    }
                    .scrollsToTopAfterSwitch(viewModel, proxy: proxy, id: Self.scrollTopID)
                }
            }
        }
        .claudeCodeSwitchAlert(viewModel)
    }

    private var emptyStateView: some View {
        VStack(spacing: 16) {
            Spacer()
            Image(systemName: "person.crop.circle.badge.plus")
                .font(.system(size: 48))
                .foregroundStyle(.secondary)
            Text("No Accounts")
                .font(.title3.bold())
            Text("Sync your Claude accounts from your browser to get started.")
                .font(.body)
                .foregroundStyle(.secondary)
                .multilineTextAlignment(.center)
            Button(action: onAddAccount) {
                Text("Add Account")
                    .font(.body.weight(.medium))
            }
            .buttonStyle(.borderedProminent)
            .help("Add a Claude account from your browser or a pasted session key")
            Spacer()
        }
        .padding()
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

/// The grid of account cards, for the general dashboard and for a profile page. Switch, the
/// home tick and the active dot act on `profileId`; the general dashboard passes Default.
///
///     AccountCardGrid(viewModel: vm, states: vm.accountStates(in: profile.id), profileId: profile.id,
///                     onRemove: { state in ... })
struct AccountCardGrid: View {
    @ObservedObject var viewModel: DashboardViewModel
    let states: [AccountUsageState]
    let profileId: UUID
    /// Non-nil on a profile page: the card menu gets Exclude from Auto Switch (bound to that
    /// profile) and Remove from profile.
    var onRemove: ((AccountUsageState) -> Void)? = nil

    var body: some View {
        LazyVGrid(
            // Cards can show up to three gauges (5h, 7d, and the
            // Fable model window when present). Size the column to fit
            // three and cap the max so cards don't stretch and leave a
            // blank band on the right. Two-gauge cards center their
            // gauges within the same width.
            columns: [GridItem(.adaptive(minimum: 420, maximum: 480), spacing: 12, alignment: .top)],
            alignment: .leading,
            spacing: 12
        ) {
            ForEach(states) { state in card(state) }
        }
    }

    private func card(_ state: AccountUsageState) -> some View {
        let isProfilePage = onRemove != nil
        return AccountCard(
            state: state,
            onResync: { Task { await viewModel.resyncAccount(state.id) } },
            onTogglePin: { viewModel.togglePin(for: state.id) },
            onRefresh: { Task { await viewModel.refreshAll() } },
            onOpenChart: { window in viewModel.openAccount(state.id, window: window) },
            isActiveClaudeCodeAccount: viewModel.isActive(state, in: profileId),
            switchAvailability: viewModel.switchAvailability(for: state.id, in: profileId),
            onSwitchClaudeCode: { Task { await viewModel.requestSwitchClaudeCode(to: state.id, in: profileId) } },
            isSwitchingClaudeCode: viewModel.isSwitchingClaudeCode,
            isPriorityTarget: viewModel.isPriorityTarget(state.id, in: profileId),
            onTogglePriority: viewModel.showsPriorityControl(state, in: profileId)
                ? { viewModel.togglePriority(for: state.id, in: profileId) } : nil,
            isExcluded: viewModel.isExcludedFromAutoSwitch(state.id, in: profileId),
            onToggleExcluded: isProfilePage ? {
                viewModel.setExcludedFromAutoSwitch(
                    state.id, !viewModel.isExcludedFromAutoSwitch(state.id, in: profileId), in: profileId)
            } : nil,
            onRemoveFromProfile: onRemove.map { remove in { remove(state) } },
            removeBlock: isProfilePage ? viewModel.removalBlock(for: state.id, from: profileId) : nil,
            critical: viewModel.criticalBadge(for: state),
            burnAnimal: viewModel.burnAnimalSource(for: state),
            isCompact: false
        )
    }
}
