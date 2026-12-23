import SwiftUI

struct AccountCard: View {
    let state: AccountUsageState
    let onResync: () -> Void
    let onTogglePin: () -> Void
    var onTap: (() -> Void)? = nil
    var onRefresh: (() -> Void)? = nil
    var onOpenChart: ((UsageWindow) -> Void)? = nil
    var isActiveClaudeCodeAccount: Bool = false
    /// General dashboard: names of the profiles whose Claude Code uses this account. Shown as
    /// chips in place of the green dot.
    var activeProfileNames: [String] = []
    /// nil hides the Switch button (switcher disabled).
    var switchAvailability: SwitchAvailability? = nil
    /// Replaces the Switch button's help (general dashboard: names a non-Default profile).
    var switchButtonHelp: String? = nil
    var onSwitchClaudeCode: (() -> Void)? = nil
    /// Non-nil turns the login warning icon into a button that opens the Sign In modal.
    var onLoginWarning: (() -> Void)? = nil
    /// General dashboard, account in 2+ profiles: Switch becomes a menu with one item per profile
    /// ("Switch <profile> to this account"). Fewer than two keep the plain button above.
    var switchMenu: [SwitchMenuItem] = []
    var isSwitchingClaudeCode: Bool = false
    /// True when this is the home account Claude Code returns to after each 5h reset.
    var isPriorityTarget: Bool = false
    /// nil hides the tick button (account cannot be ticked).
    var onTogglePriority: (() -> Void)? = nil
    /// Profile page only: this account is excluded from that profile's Auto Switch.
    var isExcluded: Bool = false
    /// Profile page only: non-nil adds "Exclude from Auto Switch" to the card menu (and, while
    /// excluded, a marker that includes it again).
    var onToggleExcluded: (() -> Void)? = nil
    /// General dashboard and popover: the tooltip of a read-only `nosign` marker (nil: none).
    /// Ignored when `onToggleExcluded` is set, which draws the clickable one instead.
    ///
    ///     AccountCard(..., excludedNote: "Excluded from Auto Switch in: Default, Work", ...)
    var excludedNote: String? = nil
    /// Profile page only: non-nil adds "Remove from profile" to the card menu.
    var onRemoveFromProfile: (() -> Void)? = nil
    /// General dashboard: the account belongs to no profile. Its name is dimmed and a small
    /// "In no profile" caption follows it.
    var isInNoProfile: Bool = false
    /// Non-nil shows the flame: orange for critical, red for high critical.
    var critical: CriticalBadge? = nil
    /// The 5h ring's animal (`DashboardViewModel.burnAnimalSource(for:)`); no default, so a
    /// caller cannot show animals by accident.
    let burnAnimal: BurnAnimalSource?
    /// The free Full reset's advice at a given time (`UsageGaugeRow.resetAdvice`); no default either.
    let resetAdvice: (Date) -> ResetAdvice?
    var isCompact: Bool = true

    /// The header's icon buttons (priority tick, Switch): hover background, tight padding.
    private static let iconButtonStyle = HoverableButtonStyle(horizontalPadding: 3, verticalPadding: 2, cornerRadius: 4)

    var body: some View {
        GroupBox {
            VStack(alignment: .leading, spacing: 12) {
                // Header
                HStack {
                    VStack(alignment: .leading, spacing: 2) {
                        HStack(spacing: 6) {
                            Text(state.account.shownName)
                                .font(.title3)
                                .foregroundStyle(isInNoProfile ? .secondary : .primary)
                            if isInNoProfile {
                                Text("In no profile")
                                    .font(.caption2)
                                    .foregroundStyle(.secondary)
                            }
                            ForEach(activeProfileNames, id: \.self) { name in
                                Text(name)
                                    .font(.caption2.weight(.semibold))
                                    .foregroundStyle(.green)
                                    .padding(.horizontal, 6)
                                    .padding(.vertical, 1)
                                    .background(Color.green.opacity(0.15))
                                    .clipShape(Capsule())
                                    .help("Claude Code in profile \(name) uses this account")
                            }
                            if isActiveClaudeCodeAccount {
                                Circle()
                                    .fill(.green)
                                    .frame(width: 8, height: 8)
                                    .help("Currently active in Claude Code")
                            }
                        }
                        if let email = state.account.shownEmail, email != state.account.shownName {
                            Text(email)
                                .font(.subheadline)
                                .foregroundStyle(.secondary)
                        }
                    }

                    if state.account.isPinned {
                        Image(systemName: "pin.fill")
                            .font(.caption)
                            .foregroundStyle(.secondary)
                    }

                    Spacer(minLength: 0)

                    HStack(spacing: 2) {
                        if !isExcluded, let warning = switchAvailability?.loginWarning {
                            if let onLoginWarning {
                                Button {
                                    onLoginWarning()
                                } label: {
                                    Image(systemName: "exclamationmark.triangle.fill")
                                        .font(.callout)
                                        .foregroundStyle(.orange)
                                }
                                .buttonStyle(Self.iconButtonStyle)
                                .help(warning + " Click to sign in.")
                                .accessibilityLabel(warning)
                            } else {
                                Image(systemName: "exclamationmark.triangle.fill")
                                    .font(.callout)
                                    .foregroundStyle(.orange)
                                    .padding(.horizontal, 3)
                                    .help(warning)
                                    .accessibilityLabel(warning)
                            }
                        }
                        if let critical {
                            Image(systemName: critical.level == .high ? "flame.fill" : "flame")
                                .font(.callout)
                                .foregroundStyle(critical.level == .high ? Color.red : Color.orange)
                                .padding(.horizontal, 3)
                                .help(critical.help)
                                .accessibilityLabel(critical.level.label)
                        }
                        if isExcluded, let onToggleExcluded {
                            Button {
                                onToggleExcluded()
                            } label: {
                                Image(systemName: "nosign")
                                    .font(.callout)
                                    .foregroundStyle(.secondary)
                            }
                            .buttonStyle(Self.iconButtonStyle)
                            .help("Excluded from Auto Switch in this profile. Click to include it again")
                            .accessibilityLabel("Excluded from Auto Switch")
                        } else if onToggleExcluded == nil, let excludedNote {
                            Image(systemName: "nosign")
                                .font(.callout)
                                .foregroundStyle(.secondary)
                                .padding(.horizontal, 3)
                                .help(excludedNote)
                                .accessibilityLabel("Excluded from Auto Switch")
                        }
                        if let onTogglePriority {
                            Button {
                                onTogglePriority()
                            } label: {
                                Image(systemName: isPriorityTarget ? "bolt.fill" : "bolt")
                                    .font(.callout)
                                    .foregroundStyle(isPriorityTarget ? Color.orange : Color.secondary)
                            }
                            .buttonStyle(Self.iconButtonStyle)
                            .help(isPriorityTarget
                                  ? "Ticked: Claude Code comes back here each time its 5h limit resets. Click to cancel"
                                  : "Switch Claude Code here each time its 5h limit resets")
                            .accessibilityLabel("Switch here after 5h reset")
                        }
                        if switchMenu.count > 1 {
                            Menu {
                                ForEach(switchMenu) { item in
                                    Button("Switch \(item.profileName) to this account") { item.action() }
                                        .help(item.help)
                                }
                            } label: {
                                Image(systemName: "arrow.left.arrow.right")
                                    .font(.callout)
                                    .foregroundStyle(.secondary)
                            }
                            .menuStyle(.borderlessButton)
                            .menuIndicator(.hidden)
                            .fixedSize()
                            .disabled(isSwitchingClaudeCode)
                            .help("Switch Claude Code in one of these profiles to this account")
                            .accessibilityLabel("Switch Claude Code to this account")
                        } else if let switchAvailability, let help = switchAvailability.switchHelp {
                            Button {
                                onSwitchClaudeCode?()
                            } label: {
                                Image(systemName: "arrow.left.arrow.right")
                                    .font(.callout)
                                    .foregroundStyle(.secondary)
                            }
                            .buttonStyle(Self.iconButtonStyle)
                            .disabled(isSwitchingClaudeCode)
                            .help(switchButtonHelp ?? help)
                            .accessibilityLabel("Switch Claude Code to this account")
                        }

                        if onRemoveFromProfile != nil {
                            Menu {
                                cardMenuItems
                            } label: {
                                Image(systemName: "ellipsis.circle")
                                    .font(.callout)
                                    .foregroundStyle(.secondary)
                            }
                            .menuStyle(.borderlessButton)
                            .menuIndicator(.hidden)
                            .fixedSize()
                            .help("More actions")
                            .accessibilityLabel("More actions")
                        }

                        // Plan badge
                        Text(state.account.plan.rawValue)
                            .font(.caption.bold())
                            .padding(.horizontal, 6)
                            .padding(.vertical, 2)
                            .background(state.account.plan.badgeColor.opacity(0.15))
                            .clipShape(Capsule())
                    }

                    if state.isLoading {
                        ProgressView()
                            .controlSize(.small)
                    } else if state.account.status == .expired {
                        Image(systemName: "exclamationmark.triangle.fill")
                            .foregroundStyle(.orange)
                            .help("Session expired. Re-sync to read a fresh key from the browser.")
                    }
                    // Dots temporarily hidden
                    // else if let usage = state.usage {
                    //     Circle()
                    //         .fill(DashboardViewModel.usageColor(for: usage.fiveHour.utilization))
                    //         .frame(width: 14, height: 14)
                    //     Circle()
                    //         .fill(DashboardViewModel.usageColor(for: usage.sevenDay.utilization))
                    //         .frame(width: 10, height: 10)
                    // }
                }

                if state.account.status == .expired {
                    expiredContent
                } else if let usage = state.usage {
                    usageContent(usage)
                } else if let error = state.error {
                    Text(error)
                        .font(.subheadline)
                        .foregroundStyle(.red)
                }
            }
            .padding(.horizontal, 8)
            .padding(.vertical, 4)
        }
        .contextMenu { cardMenuItems }
        .contentShape(Rectangle())
        .onTapGesture {
            onTap?()
        }
    }

    /// The card's actions, shared by the right-click menu and the profile page's "more" button.
    /// A disabled item's tooltip does not show in a menu, so the Remove block reason is a line
    /// of its own under the button.
    @ViewBuilder private var cardMenuItems: some View {
        Button {
            onTogglePin()
        } label: {
            Label(
                state.account.isPinned ? "Unpin" : "Pin to Top",
                systemImage: state.account.isPinned ? "pin.slash" : "pin"
            )
        }
        if let onToggleExcluded {
            Toggle("Exclude from Auto Switch", isOn: Binding(get: { isExcluded }, set: { _ in onToggleExcluded() }))
                .help("Auto Switch never moves Claude Code in this profile to this account; a manual Switch still can")
        }
        if let onRemoveFromProfile {
            Divider()
            Button(role: .destructive) {
                onRemoveFromProfile()
            } label: {
                Label("Remove from profile", systemImage: "minus.circle")
            }
            .help("Take this account out of this profile; its login copy here is deleted")
        }
    }

    private func usageContent(_ usage: UsageData) -> some View {
        UsageGaugeRow(usage: usage, burnAnimal: burnAnimal, resetAdvice: resetAdvice, isCompact: isCompact, onOpenChart: onOpenChart)
    }

    private var expiredContent: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text("Session expired.")
                .font(.caption)
                .foregroundStyle(.secondary)

            // A manual record has no profile to open: Re-sync opens the paste sheet instead.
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
                onResync()
            }
            .controlSize(.small)
            .help("Read a fresh session key from the browser")
        }
    }
}

/// One item of the card's Switch menu.
struct SwitchMenuItem: Identifiable {
    let id: UUID
    let profileName: String
    let help: String
    let action: () -> Void
}

extension SwitchAvailability {
    /// Warning for an account Auto Switch cannot move Claude Code to (card and account page);
    /// nil when the login is usable.
    var loginWarning: String? {
        switch self {
        case .notCaptured: return "No saved Claude Code login. Auto Switch can't move here until you sign in."
        case .loginExpired: return "The saved Claude Code login has expired. Auto Switch skips this account until you sign in again."
        case .active, .ready, .needsLogin: return nil
        }
    }

    /// Tooltip for the Switch control; nil when the control is hidden.
    var switchHelp: String? {
        switch self {
        case .active: return nil
        case .ready: return "Use this account in Claude Code"
        case .notCaptured: return "Sign this account in (opens its Browser profile), then switch"
        case .loginExpired: return "Login expired (~30 days); sign in again in the browser, then switch"
        case .needsLogin: return "Claude Code lost this login. Run /login with this account"
        }
    }
}

extension View {
    /// Opens the login warning modal (`requestLoginPrompt`) when a `ProfileWarning.linkedMessage`
    /// email is clicked; other links open as usual.
    func signInLinks(_ viewModel: DashboardViewModel, profileId: UUID) -> some View {
        environment(\.openURL, OpenURLAction { url in
            guard let accountId = ProfileWarning.signInAccountId(from: url) else { return .systemAction }
            viewModel.requestLoginPrompt(for: accountId, in: profileId)
            return .handled
        })
    }

    /// Shows `viewModel.switchMessage` once, then clears it, and — while a Switch is
    /// waiting on a browser sign-in — a cancellable "finish in your browser" prompt.
    /// Also asks to confirm a `viewModel.pendingSwitch`.
    func claudeCodeSwitchAlert(_ viewModel: DashboardViewModel) -> some View {
        alert("Claude Code", isPresented: Binding(
            get: { viewModel.switchMessage != nil },
            set: { if !$0 { viewModel.dismissSwitchMessage() } }
        )) {
            Button("OK", role: .cancel) {}
        } message: {
            Text(viewModel.switchMessage ?? "")
        }
        .alert("Finish signing in", isPresented: Binding(
            get: { viewModel.awaitingBrowserAccount != nil },
            set: { if !$0 { viewModel.cancelClaudeCodeProvisioning() } }
        )) {
            Button("Cancel", role: .cancel) { viewModel.cancelClaudeCodeProvisioning() }
        } message: {
            Text("Claude Dashboard opened your Browser profile for this account. Sign in and "
                + "click Authorize to finish, then it switches automatically.")
        }
        .alert(viewModel.pendingLoginPrompt?.title ?? "", isPresented: Binding(
            get: { viewModel.pendingLoginPrompt != nil },
            set: { if !$0 { viewModel.cancelLoginPrompt() } }
        ), presenting: viewModel.pendingLoginPrompt) { prompt in
            Button("Sign In") { Task { await viewModel.confirmLoginPrompt(prompt) } }
                .help(LoginPrompt.signInHelp)
            Button("Cancel", role: .cancel) {}
        } message: { prompt in
            Text(prompt.message)
        }
        // `presenting` hands the button its own copy of the pending switch (see `confirmSwitch`).
        // With Desktop running a checkbox is needed, which an `.alert` cannot hold: a sheet instead.
        .alert("Switch Claude Code?", isPresented: Binding(
            get: { viewModel.pendingSwitch?.desktopRunning == false },
            set: { if !$0 { viewModel.cancelPendingSwitch() } }
        ), presenting: viewModel.pendingSwitch) { pending in
            Button("Switch") { Task { await viewModel.confirmSwitch(pending) } }
            Button("Cancel", role: .cancel) {}
        } message: { pending in
            Text(pending.message)
        }
        .sheet(isPresented: Binding(
            get: { viewModel.pendingSwitch?.desktopRunning == true },
            set: { if !$0 { viewModel.cancelPendingSwitch() } }
        )) {
            DesktopSwitchConfirmSheet(viewModel: viewModel)
        }
        // Shown after the Claude Code message is dismissed, so two prompts never stack.
        .alert("Close Claude Desktop?", isPresented: Binding(
            get: { viewModel.pendingDesktopClose != nil && viewModel.switchMessage == nil
                && viewModel.pendingSwitch == nil },
            set: { if !$0 { viewModel.cancelDesktopClose() } }
        ), presenting: viewModel.pendingDesktopClose) { pending in
            Button("Close and Switch") { Task { await viewModel.confirmDesktopClose(pending) } }
            Button("Not Now", role: .cancel) {}
        } message: { _ in
            Text(DashboardViewModel.desktopCloseMessage)
        }
    }

    /// Popover variant of `claudeCodeSwitchAlert`. In the `MenuBarExtra` panel an `.alert` is a
    /// separate sheet window: clicking it while the app is not frontmost takes key from the
    /// panel, which closes and swallows the click, so the alert returns on reopen. This draws
    /// the same prompts inside the panel instead.
    func claudeCodeSwitchOverlay(_ viewModel: DashboardViewModel) -> some View {
        overlay {
            if let pending = viewModel.pendingSwitch {
                InlinePrompt(title: "Switch Claude Code?", message: pending.message, button: "Switch",
                             buttonHelp: "Switch Claude Code to this account",
                             toggle: pending.desktopRunning
                                ? ("Switch Claude Desktop too", Binding(
                                    get: { viewModel.pendingSwitch?.switchDesktop ?? false },
                                    set: { viewModel.setPendingSwitchDesktop($0) }))
                                : nil,
                             onCancel: { viewModel.cancelPendingSwitch() }) {
                    Task { await viewModel.confirmSwitch(pending) }
                }
            } else if let prompt = viewModel.pendingLoginPrompt {
                InlinePrompt(title: prompt.title, message: prompt.message, button: "Sign In",
                             buttonHelp: LoginPrompt.signInHelp,
                             onCancel: { viewModel.cancelLoginPrompt() }) {
                    Task { await viewModel.confirmLoginPrompt(prompt) }
                }
            } else if let message = viewModel.switchMessage {
                InlinePrompt(title: "Claude Code", message: message, button: "OK",
                             buttonHelp: "Dismiss this message") {
                    viewModel.dismissSwitchMessage()
                }
            } else if let close = viewModel.pendingDesktopClose {
                InlinePrompt(title: "Close Claude Desktop?", message: DashboardViewModel.desktopCloseMessage,
                             button: "Close and Switch", buttonHelp: "Quit Claude Desktop and switch it",
                             onCancel: { viewModel.cancelDesktopClose() }) {
                    Task { await viewModel.confirmDesktopClose(close) }
                }
            } else if viewModel.awaitingBrowserAccount != nil {
                InlinePrompt(title: "Finish signing in",
                             message: "Claude Dashboard opened your Browser profile for this account. Sign in and "
                                + "click Authorize to finish, then it switches automatically.",
                             button: "Cancel",
                             buttonHelp: "Stop waiting for the browser sign-in") {
                    viewModel.cancelClaudeCodeProvisioning()
                }
            }
        }
    }

    /// Scrolls `proxy` to the view tagged `id` whenever `viewModel.scrollToTopRequest` bumps.
    func scrollsToTopAfterSwitch(_ viewModel: DashboardViewModel, proxy: ScrollViewProxy, id: some Hashable) -> some View {
        onChange(of: viewModel.scrollToTopRequest) { _ in
            withAnimation { proxy.scrollTo(id, anchor: .top) }
        }
    }
}

/// The manual Switch confirmation when Claude Desktop is running: the message, the
/// "Switch Claude Desktop too" box (pre-ticked from the setting), Switch and Cancel.
private struct DesktopSwitchConfirmSheet: View {
    @ObservedObject var viewModel: DashboardViewModel

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text("Switch Claude Code?").font(.headline)
            Text(viewModel.pendingSwitch?.message ?? "").fixedSize(horizontal: false, vertical: true)
            Toggle("Switch Claude Desktop too", isOn: Binding(
                get: { viewModel.pendingSwitch?.switchDesktop ?? false },
                set: { viewModel.setPendingSwitchDesktop($0) }))
                .help("Claude Desktop is running. It is closed only after you confirm.")
            HStack {
                Spacer()
                Button("Cancel") { viewModel.cancelPendingSwitch() }
                    .keyboardShortcut(.cancelAction)
                Button("Switch") {
                    // Read before the sheet's dismissal clears `pendingSwitch`.
                    if let pending = viewModel.pendingSwitch {
                        Task { await viewModel.confirmSwitch(pending) }
                    }
                }
                .keyboardShortcut(.defaultAction)
            }
        }
        .padding(20)
        .frame(width: 380)
    }
}
