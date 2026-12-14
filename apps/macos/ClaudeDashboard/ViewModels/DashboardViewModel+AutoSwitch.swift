import Foundation

/// Auto switch glue: the snapshot, the footer and tick state, the 60 s poll.
/// Rules live in `AutoSwitchPlanner`; this file only feeds it.
extension DashboardViewModel {

    /// Every account as Default's Claude Code sees it.
    var autoSwitchAccounts: [AutoSwitchAccount] {
        accountStates.map { state in
            autoSwitchAccount(state, availability: switchAvailability[state.id],
                              isActive: isActiveClaudeCodeAccount(state))
        }
    }

    /// A profile's candidates: its member accounts only, with that profile's active account and
    /// Switch availability. Default reads the view model's copies, which every Default switch updates.
    func autoSwitchAccounts(for profile: Profile) -> [AutoSwitchAccount] {
        let members = Set(profile.accountIds)
        if profile.isDefault { return autoSwitchAccounts.filter { members.contains($0.id) } }
        let runtime = profileCoordinator.runtimes[profile.id]
        return accountStates.filter { members.contains($0.id) }.map { state in
            autoSwitchAccount(state, availability: runtime?.availability[state.id],
                              isActive: profileCoordinator.isActive(state.id, in: profile.id))
        }
    }

    private func autoSwitchAccount(_ state: AccountUsageState, availability: SwitchAvailability?,
                                   isActive: Bool) -> AutoSwitchAccount {
        AutoSwitchAccount(id: state.id,
                          displayName: state.account.email ?? state.account.name,
                          usage: state.usage,
                          availability: availability,
                          isUsable: state.account.status == .active,
                          isActive: isActive,
                          isFresh: state.error == nil,
                          critical: criticalAssessment(for: state))
    }

    /// The active accounts of every profile whose auto switch wants the 60 s poll.
    var autoSwitchPollIds: Set<UUID> {
        profileCoordinator.autoSwitchPollIds { autoSwitchAccounts(for: $0) }
    }

    /// The popover footer shows the toggle while auto switch is on, and also while it is off
    /// when the user lets it (`showWidgetToggle`), so it can be turned back on from there.
    /// Outside the toggle zone the footer dims it (`isAutoSwitchNearLimit`).
    var showsAutoSwitchToggle: Bool {
        autoSwitchSettings.isEnabled || autoSwitchSettings.showWidgetToggle
    }

    /// The active account is in the toggle zone. Outside it the footer dims an on toggle.
    var isAutoSwitchNearLimit: Bool {
        guard let usage = accountStates.first(where: isActiveClaudeCodeAccount)?.usage else { return false }
        return AutoSwitchPlanner.isInToggleZone(usage, thresholds: autoSwitchSettings.thresholds)
    }

    /// Turning it on near a limit acts now, not at the next refresh.
    func setAutoSwitchEnabled(_ on: Bool) {
        autoSwitchSettings.isEnabled = on
        Task { await runAutoSwitch() }
    }

    /// The account-page and card controls below are Default's: they apply only to its members,
    /// because Default's controller drops every setting about a non-member.
    func isDefaultMember(_ id: UUID) -> Bool {
        profileStore.profile(Profile.defaultId)?.accountIds.contains(id) ?? false
    }

    func isPriorityTarget(_ id: UUID) -> Bool {
        autoSwitchSettings.priority?.accountId == id
    }

    /// A tick needs the active account or one auto switch could move to, with loaded usage
    /// for the baseline.
    func canTickPriority(_ state: AccountUsageState) -> Bool {
        isDefaultMember(state.id)
            && (switchAvailability[state.id] == .ready || isActiveClaudeCodeAccount(state)) && state.usage != nil
            && !isExcludedFromAutoSwitch(state.id)
    }

    func isExcludedFromAutoSwitch(_ id: UUID) -> Bool {
        autoSwitchSettings.excluded.contains(id)
    }

    /// Excluding also unticks the home account; including may make `id` a target now.
    func setExcludedFromAutoSwitch(_ id: UUID, _ on: Bool) {
        guard isDefaultMember(id) else { return }
        autoSwitchSettings.setExcluded(id, on)
        Task { await runAutoSwitch() }
    }

    /// The home (bolt) control shows only while auto switch is on, the only thing that reads the
    /// tick. Turning auto switch off hides it but keeps the tick for when it comes back on.
    func showsPriorityControl(_ state: AccountUsageState) -> Bool {
        isDefaultMember(state.id) && autoSwitchSettings.isEnabled
            && (canTickPriority(state) || isPriorityTarget(state.id))
    }

    /// Ticks `id` (moving the tick off any other account) or unticks it.
    func togglePriority(for id: UUID) {
        guard isDefaultMember(id) else { return }
        if isPriorityTarget(id) {
            autoSwitchSettings.setPriority(nil)
            return
        }
        let state = accountStates.first { $0.id == id }
        let baseline = state.flatMap { state in
            isActiveClaudeCodeAccount(state)
                ? state.usage.map { AutoSwitchPlanner.priorityBaseline($0, now: Date()) }
                : state.usage?.fiveHour.resetsAt
        }
        autoSwitchSettings.setPriority(AutoSwitchPriority(accountId: id, baseline: baseline))
        Task { await runAutoSwitch() }
    }

    /// Runs every profile's auto switch (`ProfileCoordinator.evaluateAll`). Only Default's
    /// switch goes through `performAutoSwitch(to:)` and so may move Claude Desktop.
    func runAutoSwitch() async {
        let logs = await activeFiveHourLogs()
        if !isSwitchingClaudeCode {
            await profileCoordinator.evaluateAll(
                accounts: { profile in
                    self.autoSwitchAccounts(for: profile).map { account in
                        var account = account
                        if account.isActive { account.fiveHourLog = logs[account.id] ?? [] }
                        return account
                    }
                },
                perform: { profileId, accountId in
                    if profileId == Profile.defaultId {
                        try await self.performAutoSwitch(to: accountId)
                    } else {
                        try await self.profileCoordinator.performAutoSwitch(in: profileId, to: accountId)
                    }
                })
        }
        updateAutoSwitchPoll()
    }

    /// The newest 5h log rows of each profile's Claude Code account, for the near-reset rule.
    /// 20 rows span well over the rule's 6 minutes at the 60 s poll; equal values are
    /// compressed anyway.
    private func activeFiveHourLogs() async -> [UUID: [UsageLogEntry]] {
        let ids = accountStates.filter {
            isActiveClaudeCodeAccount($0) || !profileCoordinator.activeProfiles(of: $0.id).isEmpty
        }.map(\.id)
        var logs: [UUID: [UsageLogEntry]] = [:]
        for id in ids {
            logs[id] = await logStore.logsBefore(accountId: id, window: .fiveHour,
                                                 before: Date().addingTimeInterval(1), limit: 20)
        }
        return logs
    }

    /// Starts the 60 s poll of every profile's active account near a limit
    /// (`autoSwitchPollIds`), stops it when there is none. Each poll runs `refreshAll(only:)`,
    /// which evaluates and calls back here.
    func updateAutoSwitchPoll() {
        guard !autoSwitchPollIds.isEmpty else {
            autoSwitchPollTask?.cancel()
            autoSwitchPollTask = nil
            return
        }
        guard autoSwitchPollTask == nil else { return }
        autoSwitchPollTask = Task { [weak self] in
            while !Task.isCancelled {
                try? await Task.sleep(nanoseconds: 60_000_000_000)
                guard !Task.isCancelled, let self else { return }
                let ids = self.autoSwitchPollIds
                guard !ids.isEmpty else {
                    self.autoSwitchPollTask = nil
                    return
                }
                await self.refreshAll(only: ids)
            }
        }
    }
}
