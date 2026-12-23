import SwiftUI

private struct HeaderIconButton: View {
    let systemName: String
    let action: () -> Void
    @State private var isHovered = false

    var body: some View {
        Button(action: action) {
            Image(systemName: systemName)
                .font(.caption)
                .frame(width: 24, height: 24)
                .background(Color.primary.opacity(isHovered ? 0.15 : 0.07))
                .clipShape(RoundedRectangle(cornerRadius: 6))
        }
        .buttonStyle(.borderless)
        .onHover { isHovered = $0 }
    }
}

private struct ScrollItemOffsetKey: PreferenceKey {
    static var defaultValue: [UUID: CGFloat] = [:]
    static func reduce(value: inout [UUID: CGFloat], nextValue: () -> [UUID: CGFloat]) {
        value.merge(nextValue()) { _, new in new }
    }
}

struct MenuBarPopover: View {
    @ObservedObject var viewModel: DashboardViewModel
    @EnvironmentObject var updateViewModel: UpdateViewModel
    let onOpenWindow: () -> Void
    let onOpenSettings: () -> Void
    let onOpenHelp: () -> Void
    let onOpenAccountDetail: (UUID, UsageWindow) -> Void

    @State private var scrollAnchorId: UUID? = nil
    /// Which profile the popover shows; a tab click changes only this, never the selected profile.
    @State private var browser = PopoverProfileBrowser()
    /// Quit sits right under the card list, so a stray click asks first.
    @State private var confirmingQuit = false
    private static let scrollTopID = "cards-top"
    /// Wide enough for a compact card's three gauge groups plus `cardListPadding`
    /// on each side; narrower and the card overflows the scroll view, which
    /// then draws it flush left (`AccountCardLayoutTests` guards this). Sized for
    /// the longest reset labels ("12:49 AM", "Wed 12:50am").
    static let width: CGFloat = 352
    static let cardListPadding: CGFloat = 12

    var body: some View {
        VStack(spacing: 0) {
            // Update banner shown while downloading/installing
            if case .downloading = updateViewModel.state {
                updateBanner
            } else if case .installing = updateViewModel.state {
                updateBanner
            }

            // Header
            HStack {
                Text("Claude Dashboard")
                    .font(.headline)

                Spacer()

                if !viewModel.accountStates.isEmpty {
                    HeaderIconButton(systemName: "arrow.clockwise") {
                        Task { await viewModel.refreshAll() }
                    }
                    .disabled(viewModel.isRefreshing)
                    .help("Refresh usage for all accounts")
                }

                HeaderIconButton(systemName: "rectangle.expand.vertical") {
                    let popover = NSApp.keyWindow
                    onOpenWindow()
                    popover?.close()
                }
                .help("Open the main window")

                HeaderIconButton(systemName: "questionmark.circle") {
                    let popover = NSApp.keyWindow
                    onOpenHelp()
                    popover?.close()
                }
                .help("Help")

                HeaderIconButton(systemName: "gearshape") {
                    let popover = NSApp.keyWindow
                    onOpenSettings()
                    popover?.close()
                }
                .help("Open Settings")
            }
            .padding(.horizontal, 16)
            .padding(.vertical, 12)

            if viewModel.menuBarSyncFailing, let state = viewModel.menuBarState {
                syncErrorBanner(state)
            }
            ForEach(viewModel.loginWarnings(for: viewedId), id: \.self) { warning in
                loginExpiryBanner(warning, profileId: viewedId)
            }

            Divider()

            if viewModel.profileStore.profiles.count > 1 { profilePicker }

            // Account cards: the viewed profile's members
            if viewModel.accountStates.isEmpty {
                emptyState
            } else if members.isEmpty {
                Text("No accounts in this profile")
                    .font(.subheadline)
                    .foregroundStyle(.secondary)
                    .frame(maxWidth: .infinity)
                    .padding(24)
            } else {
                ScrollViewReader { proxy in
                    ScrollView {
                        VStack(spacing: 8) {
                            ForEach(members) { state in
                                AccountCard(
                                    state: state,
                                    onResync: {
                                        let popover = NSApp.keyWindow
                                        Task {
                                            await viewModel.resyncAccount(state.id)
                                            // A pasted key: the paste sheet is in the main window.
                                            guard state.account.source == .manual else { return }
                                            onOpenWindow()
                                            popover?.close()
                                        }
                                    },
                                    onTogglePin: { viewModel.togglePin(for: state.id) },
                                    onRefresh: { Task { await viewModel.refreshAll() } },
                                    onOpenChart: { window in
                                        let popover = NSApp.keyWindow
                                        onOpenAccountDetail(state.id, window)
                                        popover?.close()
                                    },
                                    isActiveClaudeCodeAccount: viewModel.isActive(state, in: viewedId),
                                    switchAvailability: viewModel.switchAvailability(for: state.id, in: viewedId),
                                    onSwitchClaudeCode: {
                                        Task { await viewModel.requestSwitchClaudeCode(to: state.id, in: viewedId) }
                                    },
                                    onLoginWarning: { viewModel.requestLoginPrompt(for: state.id, in: viewedId) },
                                    isSwitchingClaudeCode: viewModel.isSwitchingClaudeCode,
                                    isPriorityTarget: viewModel.isPriorityTarget(state.id, in: viewedId),
                                    onTogglePriority: viewModel.showsPriorityControl(state, in: viewedId)
                                        ? { viewModel.togglePriority(for: state.id, in: viewedId) } : nil,
                                    isExcluded: viewModel.isExcludedFromAutoSwitch(state.id, in: viewedId),
                                    excludedNote: viewModel.isExcludedFromAutoSwitch(state.id, in: viewedId)
                                        ? "Excluded from Auto Switch in this profile" : nil,
                                    critical: viewModel.criticalBadge(for: state),
                                    burnAnimal: viewModel.burnAnimalSource(for: state),
                                    resetAdvice: { viewModel.resetPlan(for: state, now: $0).advice },
                                    isCompact: true
                                )
                            }
                        }
                        .padding(Self.cardListPadding)
                        .id(Self.scrollTopID)
                    }
                    // A legacy (always shown) scroller would take its width from
                    // the right side only, leaving the cards off-center.
                    .scrollIndicators(.never)
                    .scrollsToTopAfterSwitch(viewModel, proxy: proxy, id: Self.scrollTopID)
                }
                .frame(maxHeight: 400)
            }

            Divider()

            PopoverFooter(viewModel: viewModel, profileId: viewedId, onQuit: { confirmingQuit = true })
        }
        .frame(width: Self.width)
        .fixedSize(horizontal: false, vertical: true)
        .onDisappear { browser.reset() }
        .claudeCodeSwitchOverlay(viewModel)
        // Inline, not `.alert`: see `claudeCodeSwitchOverlay` for why the panel can't host one.
        .overlay {
            if confirmingQuit {
                InlinePrompt(title: "Quit Claude Dashboard?",
                             message: "Usage monitoring stops until you open the app again.",
                             button: "Quit",
                             buttonHelp: "Quit the app and stop monitoring usage",
                             onCancel: { confirmingQuit = false }) {
                    NSApplication.shared.terminate(nil)
                }
            }
        }
    }

    private var selectedId: UUID { viewModel.profileStore.selectedId }
    private var viewedId: UUID { browser.viewedId(in: viewModel.profileStore.profiles, selectedId: selectedId) }
    private var members: [AccountUsageState] { viewModel.accountStates(in: viewedId) }

    /// One tab per profile; a click shows that profile's cards and footer toggle. It does not
    /// select the profile: the menu bar keeps following the star. Scrolls sideways when the
    /// names do not fit.
    private var profilePicker: some View {
        let tabs = ProfileTab.tabs(for: viewModel.profileStore.profiles, selectedId: selectedId, viewedId: viewedId)
        return ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 4) {
                ForEach(tabs) { tab in
                    Button { browser.view(tab.id) } label: {
                        HStack(spacing: 4) {
                            if tab.isSelected {
                                Image(systemName: "star.fill")
                                    .font(.caption2)
                                    .foregroundStyle(.yellow)
                            }
                            Text(tab.name)
                                .font(.caption.weight(tab.isViewed ? .bold : .regular))
                                .lineLimit(1)
                        }
                    }
                    .buttonStyle(HoverableButtonStyle(isSelected: tab.isViewed, horizontalPadding: 8, verticalPadding: 4))
                    .help(tab.isSelected ? "\(tab.path) (selected profile)" : tab.path)
                    .accessibilityLabel("\(tab.name) profile")
                    .accessibilityAddTraits(tab.isViewed ? .isSelected : [])
                }
            }
            .padding(.horizontal, 12)
            .padding(.vertical, 6)
        }
    }

    /// Why the menu bar shows the red sync mark instead of a percentage.
    private func syncErrorBanner(_ state: AccountUsageState) -> some View {
        HStack(spacing: 6) {
            Image(systemName: MenuBarLabelRenderer.syncErrorSymbol)
                .foregroundStyle(.red)
            Text(Self.syncErrorText(name: state.account.shownName, lastSuccess: state.account.lastSynced))
                .font(.caption)
                .foregroundStyle(.secondary)
                .lineLimit(2)
        }
        .frame(maxWidth: .infinity)
        .padding(.horizontal, 12)
        .padding(.vertical, 6)
        .background(.red.opacity(0.12))
    }

    /// One login-expiry row (`ProfileWarning.loginExpiring`) for the viewed profile.
    private func loginExpiryBanner(_ warning: ProfileWarning, profileId: UUID) -> some View {
        HStack(spacing: 6) {
            Image(systemName: "clock.badge.exclamationmark")
                .foregroundStyle(.orange)
            Text(warning.linkedMessage)
                .font(.caption)
                .foregroundStyle(.secondary)
                .lineLimit(3)
                .signInLinks(viewModel, profileId: profileId)
                .fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: 0)
            if case .loginExpiring(_, let accountId, _, false) = warning {
                RenewLoginButton(viewModel: viewModel, accountId: accountId, profileId: profileId, kind: .renew)
                    .controlSize(.small)
            }
        }
        .frame(maxWidth: .infinity)
        .padding(.horizontal, 12)
        .padding(.vertical, 6)
        .background(.orange.opacity(0.12))
    }

    /// "Sync failing for alice · last success 14:02" (a date is added when not today;
    /// no clause at all when the account never synced).
    static func syncErrorText(name: String, lastSuccess: Date?, now: Date = Date()) -> String {
        let head = "Sync failing for \(name)"
        guard let lastSuccess else { return head }
        let when = Calendar.current.isDate(lastSuccess, inSameDayAs: now)
            ? lastSuccess.formatted(date: .omitted, time: .shortened)
            : lastSuccess.formatted(date: .abbreviated, time: .shortened)
        return "\(head) · last success \(when)"
    }

    private var updateBanner: some View {
        HStack(spacing: 6) {
            ProgressView()
                .controlSize(.small)
            Text(updateViewModel.state.statusLabel)
                .font(.caption)
                .foregroundStyle(.secondary)
        }
        .frame(maxWidth: .infinity)
        .padding(.vertical, 6)
        .background(.yellow.opacity(0.15))
    }

    private var emptyState: some View {
        VStack(spacing: 12) {
            Image(systemName: "person.crop.circle.badge.plus")
                .font(.largeTitle)
                .foregroundStyle(.secondary)

            Text("No accounts configured")
                .font(.subheadline)
                .foregroundStyle(.secondary)

            Button(action: {
                let popover = NSApp.keyWindow
                onOpenWindow()
                popover?.close()
            }) {
                Text("Add Account")
                    .font(.subheadline.weight(.medium))
            }
            .buttonStyle(.borderedProminent)
            .help("Open the main window to add a Claude account")
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .padding(24)
    }
}

/// One profile tab in the popover: the profiles in store order; the selected one (the menu bar
/// follows it) carries the star, the viewed one (the cards below) is highlighted.
///
///     ProfileTab.tabs(for: store.profiles, selectedId: store.selectedId, viewedId: viewed)
///     // [Default (path "~/.claude", selected, viewed), Work (path "/Users/me/.claude-work")]
struct ProfileTab: Identifiable, Equatable {
    let id: UUID
    let name: String
    /// The config folder, shown as the tab's tooltip.
    let path: String
    let isSelected: Bool
    let isViewed: Bool

    static let defaultPath = "~/.claude"

    static func tabs(for profiles: [Profile], selectedId: UUID, viewedId: UUID) -> [ProfileTab] {
        profiles.map {
            ProfileTab(id: $0.id, name: $0.name, path: $0.configDir ?? defaultPath,
                       isSelected: $0.id == selectedId, isViewed: $0.id == viewedId)
        }
    }
}

/// The popover's own "which profile am I showing" state. Nothing here touches the profile store:
/// browsing never changes the selected profile.
///
///     var browser = PopoverProfileBrowser()
///     browser.view(workId)                       // tab click
///     browser.viewedId(in: profiles, selectedId: sel)   // workId, or sel if work was deleted
///     browser.reset()                            // popover closed: next open starts on sel
struct PopoverProfileBrowser: Equatable {
    private var requested: UUID?

    mutating func view(_ id: UUID) { requested = id }
    mutating func reset() { requested = nil }

    func viewedId(in profiles: [Profile], selectedId: UUID) -> UUID {
        guard let requested, profiles.contains(where: { $0.id == requested }) else { return selectedId }
        return requested
    }
}
