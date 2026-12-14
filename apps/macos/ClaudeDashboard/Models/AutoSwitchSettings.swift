import Foundation

/// One profile's auto switch settings and priority tick, persisted as soon as they change.
/// A view over `ProfileStore`: every change is written to the profile's
/// `ProfileAutoSwitchSettings` (Default's are also written back to the legacy global keys
/// by the store). Tests pass a store on a suite of their own.
///
///     let settings = AutoSwitchSettings(profileStore: store, profileId: Profile.defaultId)
///     settings.isEnabled = true
///     settings.thresholds   // AutoSwitchThresholds(fiveHour: 95, sevenDay: 99)
///     settings.setPriority(AutoSwitchPriority(accountId: id, baseline: resetsAt))
///     settings.setExcluded(id, true)   // auto switch never moves Claude Code to `id`
@MainActor
final class AutoSwitchSettings: ObservableObject {
    static let enabledKey = "autoSwitchEnabled"
    static let fiveHourKey = "autoSwitchFiveHourThreshold"
    static let sevenDayKey = "autoSwitchSevenDayThreshold"
    static let showWidgetToggleKey = "autoSwitchShowWidgetToggle"
    static let priorityIdKey = "autoSwitchPriorityAccountId"
    static let priorityBaselineKey = "autoSwitchPriorityBaseline"
    static let excludedKey = "autoSwitchExcludedAccountIds"
    static let fiveHourRange = 50...99
    static let sevenDayRange = 50...100
    static let defaultFiveHour = 95
    static let defaultSevenDay = 99

    private let profileStore: ProfileStore
    private let profileId: UUID

    @Published var isEnabled: Bool {
        didSet { update { $0.isEnabled = isEnabled } }
    }
    @Published var fiveHourThreshold: Int {
        didSet { update { $0.fiveHourThreshold = fiveHourThreshold } }
    }
    @Published var sevenDayThreshold: Int {
        didSet { update { $0.sevenDayThreshold = sevenDayThreshold } }
    }
    /// Lets the popover footer show the toggle when the active account nears a limit.
    @Published var showWidgetToggle: Bool {
        didSet { update { $0.showWidgetToggle = showWidgetToggle } }
    }
    @Published private(set) var priority: AutoSwitchPriority?
    /// Accounts auto switch never moves Claude Code to (a manual Switch still can).
    @Published private(set) var excluded: Set<UUID>

    var thresholds: AutoSwitchThresholds {
        AutoSwitchThresholds(fiveHour: Double(fiveHourThreshold), sevenDay: Double(sevenDayThreshold))
    }

    /// A profile the store no longer has reads as the defaults, and writes to it are dropped.
    init(profileStore: ProfileStore, profileId: UUID) {
        self.profileStore = profileStore
        self.profileId = profileId
        let stored = Self.read(profileStore, profileId)
        isEnabled = stored.isEnabled
        fiveHourThreshold = stored.fiveHourThreshold
        sevenDayThreshold = stored.sevenDayThreshold
        showWidgetToggle = stored.showWidgetToggle
        priority = Self.priority(of: stored)
        excluded = stored.excluded
    }

    /// Re-reads every field from the store, e.g. after `ProfileStore.reconcile` or
    /// `removeAccount` pruned the excluded set or the home tick, so a stale value here is
    /// never written back. Only changed fields are assigned.
    func reload() {
        let stored = Self.read(profileStore, profileId)
        if isEnabled != stored.isEnabled { isEnabled = stored.isEnabled }
        if fiveHourThreshold != stored.fiveHourThreshold { fiveHourThreshold = stored.fiveHourThreshold }
        if sevenDayThreshold != stored.sevenDayThreshold { sevenDayThreshold = stored.sevenDayThreshold }
        if showWidgetToggle != stored.showWidgetToggle { showWidgetToggle = stored.showWidgetToggle }
        let storedPriority = Self.priority(of: stored)
        if priority != storedPriority { priority = storedPriority }
        if excluded != stored.excluded { excluded = stored.excluded }
    }

    /// The profile's stored settings with out-of-range thresholds replaced by the defaults.
    private static func read(_ store: ProfileStore, _ profileId: UUID) -> ProfileAutoSwitchSettings {
        var stored = store.profile(profileId)?.autoSwitch ?? ProfileAutoSwitchSettings()
        if !fiveHourRange.contains(stored.fiveHourThreshold) { stored.fiveHourThreshold = defaultFiveHour }
        if !sevenDayRange.contains(stored.sevenDayThreshold) { stored.sevenDayThreshold = defaultSevenDay }
        return stored
    }

    private static func priority(of stored: ProfileAutoSwitchSettings) -> AutoSwitchPriority? {
        stored.priorityAccountId.map { AutoSwitchPriority(accountId: $0, baseline: stored.priorityBaseline) }
    }

    /// Restores every setting to its default; the home account (`priority`) and the
    /// excluded accounts are per-account choices and are kept.
    func resetToDefaults() {
        isEnabled = true
        fiveHourThreshold = Self.defaultFiveHour
        sevenDayThreshold = Self.defaultSevenDay
        showWidgetToggle = true
    }

    /// Clearing the home account clears its baseline too, so a baseline never outlives it.
    func setPriority(_ priority: AutoSwitchPriority?) {
        self.priority = priority
        update {
            $0.priorityAccountId = priority?.accountId
            $0.priorityBaseline = priority?.baseline
        }
    }

    /// Excluding the home account unticks it: auto switch can't move there any more.
    func setExcluded(_ id: UUID, _ on: Bool) {
        var ids = excluded
        if on { ids.insert(id) } else { ids.remove(id) }
        excluded = ids
        let unticks = on && priority?.accountId == id
        if unticks { priority = nil }
        update {
            $0.excluded = ids
            if unticks {
                $0.priorityAccountId = nil
                $0.priorityBaseline = nil
            }
        }
    }

    /// Drops the ids of accounts that no longer exist.
    func pruneExcluded(keeping ids: Set<UUID>) {
        let kept = excluded.intersection(ids)
        guard kept != excluded else { return }
        excluded = kept
        update { $0.excluded = kept }
    }

    private func update(_ change: (inout ProfileAutoSwitchSettings) -> Void) {
        profileStore.updateAutoSwitch(profileId, change)
    }

    /// Also used by `ProfileStore` to read the legacy global keys.
    static func stored(_ defaults: UserDefaults, _ key: String,
                               in range: ClosedRange<Int>, default value: Int) -> Int {
        guard let stored = defaults.object(forKey: key) as? Int, range.contains(stored) else { return value }
        return stored
    }
}
