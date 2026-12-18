import Foundation

/// One entry of a card's Switch menu on the general dashboard: a profile that contains the
/// account and where Switch is offered.
struct ProfileSwitchTarget: Identifiable, Equatable {
    let profileId: UUID
    let profileName: String
    let availability: SwitchAvailability
    var id: UUID { profileId }

    /// Help of the general dashboard's plain Switch button (the account's only target): the
    /// availability's help, naming the profile unless it is Default.
    ///
    ///     ProfileSwitchTarget(profileId: p.id, profileName: "Work", availability: .ready).buttonHelp
    ///     // "Switch Work to this account. Use this account in Claude Code"
    var buttonHelp: String {
        let help = availability.switchHelp ?? ""
        return profileId == Profile.defaultId ? help : "Switch \(profileName) to this account. \(help)"
    }

    /// The given profiles (the ones containing the account), in order, where `availability` offers
    /// a Switch (`.active` and an unknown availability offer none).
    static func targets(in profiles: [Profile], availability: (Profile) -> SwitchAvailability?) -> [ProfileSwitchTarget] {
        profiles.compactMap { profile in
            guard let found = availability(profile), found.switchHelp != nil else { return nil }
            return ProfileSwitchTarget(profileId: profile.id, profileName: profile.name, availability: found)
        }
    }
}

/// What the sidebar's Profiles section and the profile pane read: a profile's member cards, the
/// Auto Switch controls bound to one profile, removal prompt and the header warnings.
/// Default's controls (`autoSwitchSettings`, `isActiveClaudeCodeAccount`, `switchAvailability`)
/// are the same objects as its runtime's; every other profile reads its own runtime.
///
///     vm.accountStates(in: profile.id)                  // member cards, burn-rate order
///     vm.setExcludedFromAutoSwitch(id, true, in: profile.id)
///     await vm.removalPrompt(for: state, from: profile) // nil, or the confirmation for the active account
extension DashboardViewModel {

    // MARK: - Members

    /// The profile's member accounts, sorted like `sortStates()` but judged inside the profile:
    /// pinned members, then (when no member is pinned) the account Claude Code uses in this
    /// profile, then burn rate; ties keep `accountStates` order. A pin or an active account in
    /// another profile does not count. Empty for an unknown profile.
    ///
    ///     vm.accountStates(in: work.id)   // [active in Work, then by burn rate]
    func accountStates(in profileId: UUID) -> [AccountUsageState] {
        guard let members = profileStore.profile(profileId)?.accountIds else { return [] }
        let ids = Set(members)
        let states = accountStates.filter { ids.contains($0.id) }
        let anyPinned = states.contains { $0.account.isPinned }
        func tier(_ state: AccountUsageState) -> Int {
            if state.account.isPinned { return 0 }
            return !anyPinned && isActive(state, in: profileId) ? 1 : 2
        }
        let now = Date()
        return states.enumerated()
            .map { (index: $0.offset, tier: tier($0.element), rate: Self.burnRate(for: $0.element, now: now), state: $0.element) }
            .sorted { ($0.tier, -$0.rate, $0.index) < ($1.tier, -$1.rate, $1.index) }
            .map(\.state)
    }

    /// The accounts the "Add account" sheet offers: those not yet in the profile.
    func accountsAvailableToAdd(to profileId: UUID) -> [AccountUsageState] {
        let members = Set(profileStore.profile(profileId)?.accountIds ?? [])
        return accountStates.filter { !members.contains($0.id) }
    }

    func isMember(_ accountId: UUID, of profileId: UUID) -> Bool {
        profileStore.profile(profileId)?.accountIds.contains(accountId) ?? false
    }

    /// The account belongs to no profile (the user removed it from each). Still refreshed and
    /// listed in Settings, never an Auto Switch candidate.
    func isInNoProfile(_ accountId: UUID) -> Bool {
        profileStore.profiles(containing: accountId).isEmpty
    }

    /// `accountStates` with the accounts in no profile moved last; burn-rate order is kept
    /// inside each group. The sidebar's Accounts list and the general dashboard grid use it.
    var accountStatesMembersFirst: [AccountUsageState] {
        let placed = accountStates.filter { !isInNoProfile($0.id) }
        return placed + accountStates.filter { isInNoProfile($0.id) }
    }

    /// What the profile page asks before removing an account. `replacementId`: the member Claude
    /// Code there switches to first (nil: every other member is excluded or needs a sign-in, so the
    /// removal leaves it signed in).
    struct RemovalPrompt: Equatable {
        let title: String
        let message: String
        let confirmTitle: String
        let replacementId: UUID?
    }

    static let removalReplacementGoneMessage = "The account to switch to is no longer available. Try again."

    /// Removal is never refused; the profile's active account needs a confirmation that names the
    /// member Claude Code switches to first (`AutoSwitchPlanner.replacementTarget`: a candidate, else the
    /// used-up ready member that resets soonest, which the message says), or says no one can take over.
    /// Nil: not the active account, remove at once. As of the last refresh.
    ///
    ///     await vm.removalPrompt(for: state, from: profile)?.title   // "Remove a@x.com from Work?"
    func removalPrompt(for state: AccountUsageState, from profile: Profile) async -> RemovalPrompt? {
        guard isActive(state, in: profile.id) else { return nil }
        let title = "Remove \(state.account.email ?? state.account.name) from \(profile.name)?"
        guard let replacement = await replacement(for: state, in: profile),
              let target = accountStates.first(where: { $0.id == replacement.id }) else {
            return RemovalPrompt(
                title: title,
                message: "No other account can take over: the others are excluded or need a sign-in. "
                    + "Claude Code in this folder stays signed in to this account and the profile page will warn.",
                confirmTitle: "Remove", replacementId: nil)
        }
        let name = target.account.email ?? target.account.name
        var message = "Claude Code in this folder will switch to \(name) first."
        if replacement.isUsedUp {
            message += " \(name) is used up "
                + (replacement.resetsAt.map { "until \(Self.resetStamp($0, now: now(), calendar: .current))." }
                   ?? "or its usage is unknown.")
        }
        return RemovalPrompt(title: title, message: message,
                             confirmTitle: "Switch and Remove", replacementId: replacement.id)
    }

    /// A reset time for the removal dialog: "14:02" on the day of `now`, else "7 Nov 14:02".
    ///
    ///     DashboardViewModel.resetStamp(date, now: Date(), calendar: .current)
    static func resetStamp(_ date: Date, now: Date, calendar: Calendar) -> String {
        let df = DateFormatter()
        df.locale = Locale(identifier: "en_US_POSIX")
        df.calendar = calendar
        df.timeZone = calendar.timeZone
        df.dateFormat = calendar.isDate(date, inSameDayAs: now) ? "HH:mm" : "d MMM HH:mm"
        return df.string(from: date)
    }

    /// The member that takes over the profile's Claude Code when `state` leaves it. Reads the
    /// profile's current members from the store, not from the (possibly older) value passed in.
    private func replacement(for state: AccountUsageState, in profile: Profile) async -> ReplacementTarget? {
        guard let current = profileStore.profile(profile.id) else { return nil }
        let busy = await profileCoordinator.busyElsewhere(for: current.id)
        return AutoSwitchPlanner.replacementTarget(
            replacing: state.id, in: autoSwitchAccounts(for: current),
            excluded: autoSwitchSettings(for: profile.id)?.excluded ?? [], busyElsewhere: busy, now: now())
    }

    /// Runs the removal the user confirmed in `prompt` (what the dialog showed). The replacement is
    /// computed again: a named target that changed or vanished stops with an alert and removes
    /// nothing; the no-replacement message still removes without switching. A named target is
    /// switched to first (the profile's manual Switch), and the account is removed only if that
    /// worked; a failure shows the switch's alert. An account no longer active there is just removed.
    ///
    ///     await vm.confirmRemoval(of: state, from: profile, as: prompt)
    func confirmRemoval(of state: AccountUsageState, from profile: Profile, as prompt: RemovalPrompt) async {
        if let seen = prompt.replacementId {
            guard let fresh = await removalPrompt(for: state, from: profile) else {
                profileCoordinator.removeAccount(state.id, from: profile.id)
                return
            }
            guard fresh.replacementId == seen else {
                switchMessage = Self.removalReplacementGoneMessage
                return
            }
            guard await switchClaudeCode(to: seen, in: profile.id) else {
                // A refused switch (another one running) sets no message of its own.
                if switchMessage == nil {
                    switchMessage = "Could not switch Claude Code in \(profile.name). The account was not removed."
                }
                return
            }
        }
        profileCoordinator.removeAccount(state.id, from: profile.id)
    }

    /// Drops a `.profile` selection whose profile was deleted.
    func reselectIfProfileGone() {
        if case .profile(let id) = selection, profileStore.profile(id) == nil { selection = .dashboard }
    }

    // MARK: - General dashboard

    /// The profiles whose Claude Code uses the account now (the card's chips), in profile order.
    func activeProfiles(of state: AccountUsageState) -> [Profile] {
        profileStore.profiles.filter { isActive(state, in: $0.id) }
    }

    /// Where the general dashboard's Switch can act for the account: the profiles that contain it
    /// and offer a Switch. Two or more make the button a menu.
    func switchTargets(for accountId: UUID) -> [ProfileSwitchTarget] {
        ProfileSwitchTarget.targets(in: profileStore.profiles(containing: accountId)) {
            switchAvailability(for: accountId, in: $0.id)
        }
    }

    // MARK: - Profile-scoped controls

    /// The profile's Auto Switch settings: Default's own object, else its runtime's.
    func autoSwitchSettings(for profileId: UUID) -> AutoSwitchSettings? {
        profileId == Profile.defaultId
            ? autoSwitchSettings
            : profileCoordinator.runtimes[profileId]?.autoSwitch.settings
    }

    /// What the card's Switch button can do in the profile (nil: no button).
    func switchAvailability(for accountId: UUID, in profileId: UUID) -> SwitchAvailability? {
        profileId == Profile.defaultId
            ? switchAvailability[accountId]
            : profileCoordinator.runtimes[profileId]?.availability[accountId]
    }

    func isPriorityTarget(_ id: UUID, in profileId: UUID) -> Bool {
        autoSwitchSettings(for: profileId)?.priority?.accountId == id
    }

    func isExcludedFromAutoSwitch(_ id: UUID, in profileId: UUID) -> Bool {
        autoSwitchSettings(for: profileId)?.excluded.contains(id) ?? false
    }

    /// The profiles holding the account whose Auto Switch excludes it, in profile order: what the
    /// general dashboard's read-only `nosign` marker names. A stale id left in the excluded set of a
    /// profile the account no longer belongs to does not count.
    ///
    ///     vm.autoSwitchExcludedProfiles(of: id).map(\.name)   // ["Default", "Work"]
    func autoSwitchExcludedProfiles(of accountId: UUID) -> [Profile] {
        profileStore.profiles(containing: accountId).filter { isExcludedFromAutoSwitch(accountId, in: $0.id) }
    }

    /// A tick needs a member that is active in the profile or one auto switch could move to,
    /// with loaded usage for the baseline.
    func canTickPriority(_ state: AccountUsageState, in profileId: UUID) -> Bool {
        isMember(state.id, of: profileId)
            && (switchAvailability(for: state.id, in: profileId) == .ready || isActive(state, in: profileId))
            && state.usage != nil
            && !isExcludedFromAutoSwitch(state.id, in: profileId)
    }

    /// The home (bolt) control shows only while that profile's auto switch is on.
    func showsPriorityControl(_ state: AccountUsageState, in profileId: UUID) -> Bool {
        guard let settings = autoSwitchSettings(for: profileId) else { return false }
        return isMember(state.id, of: profileId) && settings.isEnabled
            && (canTickPriority(state, in: profileId) || isPriorityTarget(state.id, in: profileId))
    }

    /// Ticks `id` (moving the tick off any other account) or unticks it. Members only.
    func togglePriority(for id: UUID, in profileId: UUID) {
        guard isMember(id, of: profileId), let settings = autoSwitchSettings(for: profileId) else { return }
        if isPriorityTarget(id, in: profileId) {
            settings.setPriority(nil)
            return
        }
        let state = accountStates.first { $0.id == id }
        let baseline = state.flatMap { state in
            isActive(state, in: profileId)
                ? state.usage.map { AutoSwitchPlanner.priorityBaseline($0, now: Date()) }
                : state.usage?.fiveHour.resetsAt
        }
        settings.setPriority(AutoSwitchPriority(accountId: id, baseline: baseline))
        Task { await runAutoSwitch() }
    }

    /// Excluding also unticks the home account; including may make `id` a target now. Members only.
    func setExcludedFromAutoSwitch(_ id: UUID, _ on: Bool, in profileId: UUID) {
        guard isMember(id, of: profileId), let settings = autoSwitchSettings(for: profileId) else { return }
        settings.setExcluded(id, on)
        Task { await runAutoSwitch() }
    }

    /// The popover footer shows the profile's toggle while its auto switch is on, and also while
    /// it is off when the user lets it (`showWidgetToggle`).
    func showsAutoSwitchToggle(in profileId: UUID) -> Bool {
        guard let settings = autoSwitchSettings(for: profileId) else { return false }
        return settings.isEnabled || settings.showWidgetToggle
    }

    /// The profile's active account is in the toggle zone. Outside it the footer dims an on toggle.
    func isAutoSwitchNearLimit(in profileId: UUID) -> Bool {
        guard let settings = autoSwitchSettings(for: profileId),
              let usage = accountStates.first(where: { isActive($0, in: profileId) })?.usage else { return false }
        return AutoSwitchPlanner.isInToggleZone(usage, thresholds: settings.thresholds)
    }

    /// Turning it on near a limit acts now, not at the next refresh.
    func setAutoSwitchEnabled(_ on: Bool, in profileId: UUID) {
        guard let settings = autoSwitchSettings(for: profileId) else { return }
        settings.isEnabled = on
        Task { await runAutoSwitch() }
    }

    // MARK: - Warnings

    /// The warnings under the profile page's header (see `ProfileWarning`).
    func profileWarnings(for profile: Profile) -> [ProfileWarning] {
        let runtime = profileCoordinator.runtimes[profile.id]
        let members = accountStates(in: profile.id).map(\.account)
        return ProfileWarning.make(
            configDir: profile.configDir,
            folderMissing: runtime?.folderMissing ?? false,
            slashVariant: runtime?.slashVariantWarning ?? false,
            copiedFromName: runtime?.copiedChainFrom.map { profileStore.profile($0)?.name ?? "another profile" },
            activeEmail: runtime?.activeEmail,
            members: members, accounts: accountStore.accounts,
            loginDeadlines: runtime?.loginDeadlines ?? [:],
            notCaptured: autoSwitchUnreachable(in: profile.id, members: members), now: Date())
    }

    /// Members Auto Switch would use but cannot: no saved login in this profile. Empty while the
    /// profile's Auto Switch is off; an account excluded from it is not wanted, so not reported.
    private func autoSwitchUnreachable(in profileId: UUID, members: [Account]) -> Set<UUID> {
        guard let settings = autoSwitchSettings(for: profileId), settings.isEnabled,
              let availability = profileCoordinator.runtimes[profileId]?.availability else { return [] }
        return Set(members.map(\.id).filter { availability[$0] == .notCaptured && !settings.excluded.contains($0) })
    }

    /// The profile's login warnings only (expiring or missing), for the popover banner.
    func loginWarnings(for profileId: UUID) -> [ProfileWarning] {
        guard let profile = profileStore.profile(profileId) else { return [] }
        return profileWarnings(for: profile).filter {
            switch $0 {
            case .loginExpiring, .notCaptured: return true
            default: return false
            }
        }
    }
}
