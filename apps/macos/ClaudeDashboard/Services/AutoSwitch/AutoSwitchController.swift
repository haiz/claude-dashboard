import Foundation

/// The footer's report of the last evaluation that did something.
struct AutoSwitchEvent: Equatable {
    enum Kind: Equatable {
        case switched(AutoSwitchReason)
        case failed(String)
        case noCandidate
    }
    let kind: Kind
    let accountName: String?
    let date: Date

    var text: String {
        let name = accountName ?? "account"
        switch kind {
        case .switched(.priorityReset): return "Switched to \(name) after its 5h reset"
        case .switched(.critical(let level)): return "Switched to \(name): \(level.label) account"
        case .switched: return "Auto-switched to \(name)"
        case .failed(let reason): return "Could not switch to \(name): \(reason)"
        case .noCandidate: return "No account to switch to"
        }
    }

    var isFailure: Bool {
        if case .failed = kind { return true }
        return false
    }
}

/// Runs `AutoSwitchPlanner` against each refresh and performs its decision. Holds what the
/// planner must not: the lock (in memory only), the 10-minute failure cooldown, the
/// footer event and the Switch Log rows. The switch itself is the caller's closure, so
/// this never touches the Keychain and never opens a browser.
///
///     let controller = AutoSwitchController(settings: settings, logStore: AutoSwitchLogStore(), profileId: nil)
///     await controller.evaluate(accounts, pruneStale: true) { id in try await vm.performAutoSwitch(to: id) }
@MainActor
final class AutoSwitchController: ObservableObject {
    static let failureCooldown: TimeInterval = 600

    let settings: AutoSwitchSettings
    let logStore: AutoSwitchLogStore
    /// The profile this controller serves, stamped on its Switch Log rows. nil is Default.
    let profileId: UUID?
    @Published private(set) var lastEvent: AutoSwitchEvent?
    private(set) var lock: AutoSwitchLock?
    private(set) var hold: AutoSwitchHold?
    private var cooldownUntil: [UUID: Date] = [:]
    /// Set when a switch fails because of Claude Code's current login, not the target:
    /// every target would fail the same way, so auto switch pauses as a whole.
    private var pausedUntil: Date?
    /// "No candidate" repeats on every refresh until something changes; it is logged once.
    private var loggedNoCandidate = false
    private let now: () -> Date
    private let pickIndex: (Int) -> Int

    init(settings: AutoSwitchSettings,
         logStore: AutoSwitchLogStore,
         profileId: UUID?,
         now: @escaping () -> Date = Date.init,
         pickIndex: @escaping (Int) -> Int = { Int.random(in: 0..<$0) }) {
        self.settings = settings
        self.logStore = logStore
        self.profileId = profileId
        self.now = now
        self.pickIndex = pickIndex
    }

    /// A manual switch ends the lock at once.
    func clearLock() { lock = nil }

    /// A manual Switch to `id`: ends the lock and holds Claude Code there until its 5h window
    /// resets, so the critical rules do not undo the user's choice on the next refresh.
    ///
    ///     autoSwitch.noteManualSwitch(to: target.id, usage: state?.usage)
    func noteManualSwitch(to id: UUID, usage: UsageData?) {
        clearLock()
        hold = Self.makeHold(for: id, usage: usage, now: now())
    }

    /// Logs a Switch button press: `error` is the alert the user saw, nil for a switch that
    /// went through. Logged whether auto switch is on or not.
    ///
    ///     await autoSwitch.logManualSwitch(from: active, to: target, error: nil)
    func logManualSwitch(from active: AutoSwitchAccount?, to target: AutoSwitchAccount?, error: String?) async {
        await logStore.insert(date: now(), trigger: .manual, outcome: error == nil ? .switched : .failed,
                              fromName: active?.displayName, toName: target?.displayName,
                              reason: "Manual switch",
                              detail: error ?? target.map { "\($0.displayName): \(Self.usageText($0))" },
                              profileId: profileId, fromId: active?.id, toId: target?.id)
    }

    /// True while auto switch is on and the active account is in the warning zone.
    func shouldFastPoll(_ accounts: [AutoSwitchAccount]) -> Bool {
        guard settings.isEnabled, let active = accounts.first(where: \.isActive), active.isFresh,
              let usage = active.usage else { return false }
        return AutoSwitchPlanner.isInWarningZone(usage, thresholds: settings.thresholds)
    }

    /// Returns the account switched to, or nil. `busyElsewhere`: the accounts other profiles
    /// in use run now (`AutoSwitchSnapshot.busyElsewhere`). `pruneStale` is required: false (the account
    /// list is untrusted, `ProfileCoordinator.isTrusted`) keeps a home tick and excluded ids
    /// whose account is missing from `accounts`; the home baseline still updates.
    @discardableResult
    func evaluate(_ accounts: [AutoSwitchAccount],
                  busyElsewhere: Set<UUID> = [],
                  pruneStale: Bool,
                  perform: (UUID) async throws -> Void) async -> UUID? {
        updatePriority(accounts, dropMissing: pruneStale)
        if pruneStale { settings.pruneExcluded(keeping: Set(accounts.map(\.id))) }
        guard settings.isEnabled else { return nil }

        let t = now()
        if let pausedUntil, pausedUntil > t { return nil }
        pausedUntil = nil
        cooldownUntil = cooldownUntil.filter { $0.value > t }
        lock = AutoSwitchPlanner.updatedLock(lock, active: accounts.first(where: \.isActive))
        hold = Self.updatedHold(hold, active: accounts.first(where: \.isActive), now: t)
        let snapshot = AutoSwitchSnapshot(accounts: accounts, thresholds: settings.thresholds, lock: lock, hold: hold,
                                          priority: settings.priority,
                                          excluded: settings.excluded.union(cooldownUntil.keys), now: t,
                                          busyElsewhere: busyElsewhere)

        let decision = AutoSwitchPlanner.decide(snapshot, pickIndex: pickIndex)
        let active = accounts.first(where: \.isActive)
        if decision != .stay(.noCandidate) { loggedNoCandidate = false }
        switch decision {
        case .stay(.noCandidate):
            lastEvent = AutoSwitchEvent(kind: .noCandidate, accountName: nil, date: t)
            if !loggedNoCandidate {
                loggedNoCandidate = true
                await logStore.insert(date: t, trigger: .auto, outcome: .noCandidate, fromName: active?.displayName,
                                      toName: nil, reason: triggerText(active),
                                      detail: CandidateDiagnosis.skipped(accounts, excluded: snapshot.excluded),
                                      profileId: profileId, fromId: active?.id, toId: nil)
            }
            return nil
        case .stay:
            return nil
        case .switchTo(let id, let reason):
            let target = accounts.first { $0.id == id }
            let reasonText: String
            switch reason {
            case .priorityReset: reasonText = "Ticked account's 5h window reset"
            case .critical(let level):
                let kind = level == .high ? "High critical" : "Critical"
                let waste = Self.percent(target?.critical.waste ?? 0)
                let loss = target?.resetPlan.isDueByReset == true
                    ? "would be left before its free reset should be used" : "would go unused"
                reasonText = "\(kind) account's 5h window is free, \(waste) of 7d \(loss)"
            case .threshold(let tier): reasonText = "\(triggerText(active)), tier \(tier)"
            }
            do {
                try await perform(id)
            } catch {
                if Self.isActiveLoginError(error) {
                    pausedUntil = t.addingTimeInterval(Self.failureCooldown)
                } else {
                    cooldownUntil[id] = t.addingTimeInterval(Self.failureCooldown)
                }
                lastEvent = AutoSwitchEvent(kind: .failed(Self.describe(error)),
                                            accountName: target?.displayName, date: t)
                await logStore.insert(date: t, trigger: .auto, outcome: .failed, fromName: active?.displayName,
                                      toName: target?.displayName, reason: reasonText,
                                      detail: Self.describe(error),
                                      profileId: profileId, fromId: active?.id, toId: id)
                return nil
            }
            lock = target?.usage.flatMap {
                AutoSwitchPlanner.makeLock(for: id, usage: $0, thresholds: settings.thresholds)
            }
            if case .critical = reason {
                hold = Self.makeHold(for: id, usage: target?.usage, now: t)
            } else {
                hold = nil
            }
            lastEvent = AutoSwitchEvent(kind: .switched(reason), accountName: target?.displayName, date: t)
            await logStore.insert(date: t, trigger: .auto, outcome: .switched, fromName: active?.displayName,
                                  toName: target?.displayName, reason: reasonText,
                                  detail: target.map { "\($0.displayName): \(Self.usageText($0))" },
                                  profileId: profileId, fromId: active?.id, toId: id)
            return id
        }
    }

    /// Until the account's 5h reset, or a full window from now when its window has not
    /// started (or the card still shows a reset already past).
    private static func makeHold(for id: UUID, usage: UsageData?, now: Date) -> AutoSwitchHold {
        let resetsAt = usage?.fiveHour.resetsAt.flatMap { $0 > now ? $0 : nil }
        return AutoSwitchHold(accountId: id, until: resetsAt ?? now + AutoSwitchPlanner.fiveHourWindow)
    }

    /// The hold covers the first 5h window the held account runs after the switch. While that
    /// window has not started, `until` slides a full window ahead; once it starts before
    /// `until`, `until` becomes its real reset (earlier or later). A window starting after
    /// `until` is a later one and gets no hold. Dropped once Claude Code uses another account;
    /// kept when no active account is detected (a failed read of Claude Code's login).
    private static func updatedHold(_ hold: AutoSwitchHold?, active: AutoSwitchAccount?, now: Date) -> AutoSwitchHold? {
        guard var hold else { return nil }
        guard let active else { return hold }
        guard active.id == hold.accountId else { return nil }
        guard active.isFresh, let usage = active.usage, now < hold.until else { return hold }
        if let resetsAt = usage.fiveHour.resetsAt {
            if resetsAt - AutoSwitchPlanner.fiveHourWindow < hold.until { hold.until = resetsAt }
        } else {
            hold.until = max(hold.until, now + AutoSwitchPlanner.fiveHourWindow)
        }
        return hold
    }

    /// Drops a tick on a removed account. While the ticked account is active, moves its
    /// baseline to the window Claude Code uses, so leaving it waits for that window's reset.
    private func updatePriority(_ accounts: [AutoSwitchAccount], dropMissing: Bool) {
        guard let priority = settings.priority else { return }
        guard let home = accounts.first(where: { $0.id == priority.accountId }) else {
            if dropMissing { settings.setPriority(nil) }
            return
        }
        guard home.isActive, home.isFresh, let usage = home.usage else { return }
        let baseline = AutoSwitchPlanner.priorityBaseline(usage, now: now())
        if baseline != priority.baseline {
            settings.setPriority(AutoSwitchPriority(accountId: home.id, baseline: baseline))
        }
    }

    /// The active account's windows at or over their limit (the lock's 100 included), e.g.
    /// "5h 96% >= 95%". Falls back to both windows' usage when none is over.
    private func triggerText(_ active: AutoSwitchAccount?) -> String {
        guard let active, let usage = active.usage else { return "Claude Code's account has no usage" }
        let limits = AutoSwitchPlanner.effectiveThresholds(for: active.id, base: settings.thresholds, lock: lock)
        let over = [("5h", usage.fiveHour.utilization, limits.fiveHour),
                    ("7d", usage.sevenDay.utilization, limits.sevenDay)]
            .filter { $0.1 >= $0.2 }
            .map { "\($0.0) \(Self.percent($0.1)) >= \(Self.percent($0.2))" }
        return over.isEmpty ? Self.usageText(active) : over.joined(separator: ", ")
    }

    private static func usageText(_ account: AutoSwitchAccount) -> String {
        "5h \(percent(account.fiveHour)), 7d \(percent(account.sevenDay))"
    }

    private static func percent(_ value: Double) -> String { "\(Int(value.rounded()))%" }

    private static func isActiveLoginError(_ error: Error) -> Bool {
        switch error as? SwitchError {
        case .activeAccountNotInDashboard?, .activeAccountUnknown?: return true
        default: return false
        }
    }

    private static func describe(_ error: Error) -> String {
        switch error as? SwitchError {
        case .notCaptured?, .loginExpired?:
            return "it needs a browser sign-in first"
        case .activeAccountNotInDashboard?, .activeAccountUnknown?:
            return "Claude Code's current login is not a dashboard account"
        case let switchError?:
            return switchError.logName
        case nil:
            return error.localizedDescription
        }
    }
}
