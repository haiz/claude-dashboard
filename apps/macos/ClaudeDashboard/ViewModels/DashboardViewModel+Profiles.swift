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
/// Auto Switch controls bound to one profile, removal rules and the header warnings.
/// Default's controls (`autoSwitchSettings`, `isActiveClaudeCodeAccount`, `switchAvailability`)
/// are the same objects as its runtime's; every other profile reads its own runtime.
///
///     vm.accountStates(in: profile.id)                  // member cards, burn-rate order
///     vm.setExcludedFromAutoSwitch(id, true, in: profile.id)
///     vm.removalBlock(for: id, from: profile.id)        // nil, or why Remove is disabled
extension DashboardViewModel {

    // MARK: - Members

    /// The profile's member accounts, in `accountStates` order (burn-rate order). Empty for an
    /// unknown profile.
    func accountStates(in profileId: UUID) -> [AccountUsageState] {
        guard let members = profileStore.profile(profileId)?.accountIds else { return [] }
        let ids = Set(members)
        return accountStates.filter { ids.contains($0.id) }
    }

    /// The accounts the "Add account" sheet offers: those not yet in the profile.
    func accountsAvailableToAdd(to profileId: UUID) -> [AccountUsageState] {
        let members = Set(profileStore.profile(profileId)?.accountIds ?? [])
        return accountStates.filter { !members.contains($0.id) }
    }

    func isMember(_ accountId: UUID, of profileId: UUID) -> Bool {
        profileStore.profile(profileId)?.accountIds.contains(accountId) ?? false
    }

    /// Why Remove from profile is disabled; nil when it can run. As of the last refresh (safe in a
    /// view body); `ProfileCoordinator.removeAccount` checks again. The profile's active account
    /// stays until the profile is switched away. Default keeps an account that is in no other
    /// profile: a reconcile would put it straight back.
    func removalBlock(for accountId: UUID, from profileId: UUID) -> String? {
        if profileCoordinator.isActive(accountId, in: profileId) {
            return "Switch this profile to another account first"
        }
        if profileId == Profile.defaultId,
           !profileStore.profiles(containing: accountId).contains(where: { $0.id != profileId }) {
            return "Add this account to another profile first; accounts in no profile stay in Default"
        }
        return nil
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
            members: members, accounts: accountStore.accounts)
    }
}
