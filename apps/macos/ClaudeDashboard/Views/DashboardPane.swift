import SwiftUI

/// Dashboard pane: the account card grid (unchanged cards) or the empty state.
///
///     DashboardPane(viewModel: vm, onAddAccount: { showingSetup = true })
struct DashboardPane: View {
    @ObservedObject var viewModel: DashboardViewModel
    /// Observed so the order and the dimmed names follow membership changes.
    @ObservedObject private var profileStore: ProfileStore
    let onAddAccount: () -> Void
    private static let scrollTopID = "cards-top"

    init(viewModel: DashboardViewModel, onAddAccount: @escaping () -> Void) {
        self.viewModel = viewModel
        profileStore = viewModel.profileStore
        self.onAddAccount = onAddAccount
    }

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
                        AccountCardGrid(viewModel: viewModel, states: viewModel.accountStatesMembersFirst, profileId: nil)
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

/// The grid of account cards, for the general dashboard (`profileId` nil) and for a profile page.
/// On a profile page Switch, the home tick and the active dot act on that profile. On the general
/// dashboard the active dot becomes one chip per profile where the account is active, Switch acts
/// on the profile that contains the account (a menu when there are several), and the home tick
/// stays Default's.
///
///     AccountCardGrid(viewModel: vm, states: vm.accountStates(in: profile.id), profileId: profile.id,
///                     onRemove: { state in ... })
struct AccountCardGrid: View {
    @ObservedObject var viewModel: DashboardViewModel
    let states: [AccountUsageState]
    let profileId: UUID?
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
        let profileId = profileId ?? Profile.defaultId
        // General dashboard only: chips and the Switch menu replace the dot and the single button.
        let isGeneral = self.profileId == nil
        let targets = isGeneral ? viewModel.switchTargets(for: state.id) : []
        let single = targets.count == 1 ? targets[0] : nil
        return AccountCard(
            state: state,
            onResync: { Task { await viewModel.resyncAccount(state.id) } },
            onTogglePin: { viewModel.togglePin(for: state.id) },
            onRefresh: { Task { await viewModel.refreshAll() } },
            onOpenChart: { window in viewModel.openAccount(state.id, window: window) },
            isActiveClaudeCodeAccount: !isGeneral && viewModel.isActive(state, in: profileId),
            activeProfileNames: isGeneral ? viewModel.activeProfiles(of: state).map(\.name) : [],
            switchAvailability: isGeneral ? single?.availability
                : viewModel.switchAvailability(for: state.id, in: profileId),
            switchButtonHelp: single?.buttonHelp,
            onSwitchClaudeCode: {
                let target = single?.profileId ?? profileId
                Task { await viewModel.requestSwitchClaudeCode(to: state.id, in: target) }
            },
            onLoginWarning: { viewModel.requestLoginPrompt(for: state.id, in: single?.profileId ?? profileId) },
            switchMenu: targets.count > 1 ? targets.map { target in
                SwitchMenuItem(id: target.profileId, profileName: target.profileName,
                               help: target.availability.switchHelp ?? "") {
                    Task { await viewModel.requestSwitchClaudeCode(to: state.id, in: target.profileId) }
                }
            } : [],
            isSwitchingClaudeCode: viewModel.isSwitchingClaudeCode,
            isPriorityTarget: viewModel.isPriorityTarget(state.id, in: profileId),
            onTogglePriority: viewModel.showsPriorityControl(state, in: profileId)
                ? { viewModel.togglePriority(for: state.id, in: profileId) } : nil,
            isExcluded: viewModel.isExcludedFromAutoSwitch(state.id, in: profileId),
            onToggleExcluded: isProfilePage ? {
                viewModel.setExcludedFromAutoSwitch(
                    state.id, !viewModel.isExcludedFromAutoSwitch(state.id, in: profileId), in: profileId)
            } : nil,
            excludedNote: isGeneral ? excludedNote(viewModel.autoSwitchExcludedProfiles(of: state.id)) : nil,
            onRemoveFromProfile: onRemove.map { remove in { remove(state) } },
            isInNoProfile: isGeneral && viewModel.isInNoProfile(state.id),
            critical: viewModel.criticalBadge(for: state),
            burnAnimal: viewModel.burnAnimalSource(for: state),
            resetAdvice: { viewModel.resetPlan(for: state, now: $0).advice },
            isCompact: false
        )
    }

    /// The general dashboard's read-only marker: nil when no member profile excludes the account.
    private func excludedNote(_ profiles: [Profile]) -> String? {
        profiles.isEmpty ? nil
            : "Excluded from Auto Switch in: " + profiles.map(\.name).joined(separator: ", ")
    }
}
