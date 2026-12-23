import XCTest
@testable import ClaudeDashboard

@MainActor
final class AutoSwitchControllerTests: XCTestCase {

    private var suite: String!
    private var settings: AutoSwitchSettings!
    private var clock = Date(timeIntervalSince1970: 1_800_000_000)
    private var controller: AutoSwitchController!
    private var logPath: String!

    override func setUp() async throws {
        try await super.setUp()
        suite = StoreFixture.makeSuiteName()
        let store = ProfileStore(defaults: try XCTUnwrap(UserDefaults(suiteName: suite)), home: NSTemporaryDirectory())
        settings = AutoSwitchSettings(profileStore: store, profileId: Profile.defaultId)
        settings.isEnabled = true
        logPath = NSTemporaryDirectory() + "auto_switch_logs_\(UUID().uuidString).db"
        controller = AutoSwitchController(settings: settings, logStore: AutoSwitchLogStore(dbPath: logPath),
                                          profileId: nil,
                                          now: { [unowned self] in self.clock },
                                          pickIndex: { _ in 0 })
    }

    override func tearDown() async throws {
        StoreFixture.destroy(suite: suite)
        try? FileManager.default.removeItem(atPath: logPath)
        try await super.tearDown()
    }

    private func account(_ name: String, five: Double, seven: Double, fiveResets: Date? = nil,
                         availability: SwitchAvailability = .ready, active: Bool = false) -> AutoSwitchAccount {
        AutoSwitchAccount(id: UUID(), displayName: name,
                          usage: UsageData(fiveHour: UsageLimit(utilization: five, resetsAt: fiveResets),
                                           sevenDay: UsageLimit(utilization: seven, resetsAt: clock + 86_400)),
                          resetPlan: .week(clock + 86_400), availability: active ? .active : availability, isUsable: true, isActive: active)
    }

    func testDisabledDoesNothing() async {
        settings.isEnabled = false
        let accounts = [account("a", five: 99, seven: 10, active: true), account("b", five: 0, seven: 10)]
        var calls = 0
        let result = await controller.evaluate(accounts, pruneStale: true) { _ in calls += 1 }
        XCTAssertNil(result)
        XCTAssertEqual(calls, 0)
    }

    func testSwitchSetsLockAndEvent() async {
        let active = account("a", five: 96, seven: 10, active: true)
        let target = account("b@x.com", five: 10, seven: 99.5)   // tier 3: at the 7d threshold
        var performed: [UUID] = []
        let result = await controller.evaluate([active, target], pruneStale: true) { performed.append($0) }
        XCTAssertEqual(result, target.id)
        XCTAssertEqual(performed, [target.id])
        XCTAssertEqual(controller.lock?.accountId, target.id)
        XCTAssertNotNil(controller.lock?.sevenDay)
        XCTAssertNil(controller.lock?.fiveHour)
        XCTAssertEqual(controller.lastEvent?.kind, .switched(.threshold(tier: 3)))
        XCTAssertEqual(controller.lastEvent?.text, "Auto-switched to b@x.com")
        controller.clearLock()
        XCTAssertNil(controller.lock)
    }

    /// Default's controller (profileId nil) logs a nil profile, and every row carries the account ids.
    func testAutoSwitchInDefaultLogsNilProfileAndIds() async {
        let active = account("a", five: 96, seven: 10, active: true)
        let target = account("b", five: 10, seven: 10)
        _ = await controller.evaluate([active, target], pruneStale: true) { _ in }

        let row = await controller.logStore.fetch(limit: 1).first
        XCTAssertEqual(row?.outcome, .switched)
        XCTAssertNil(row?.profileId)
        XCTAssertEqual(row?.fromId, active.id)
        XCTAssertEqual(row?.toId, target.id)
    }

    /// A profile's controller stamps its id on switches, failures, no-candidate rows and manual presses.
    func testProfileControllerLogsItsProfileId() async {
        let p = UUID()
        let own = AutoSwitchController(settings: settings, logStore: AutoSwitchLogStore(dbPath: logPath),
                                       profileId: p, now: { [unowned self] in self.clock }, pickIndex: { _ in 0 })
        let active = account("a", five: 96, seven: 10, active: true)
        let target = account("b", five: 10, seven: 10)

        _ = await own.evaluate([active, target], pruneStale: true) { _ in throw SwitchError.loginExpired }
        _ = await own.evaluate([active], pruneStale: true, perform: { _ in })
        await own.logManualSwitch(from: active, to: target, error: nil)

        let rows = await own.logStore.fetch(limit: 10)
        XCTAssertEqual(rows.map(\.outcome), [.switched, .noCandidate, .failed])
        XCTAssertEqual(Set(rows.map(\.profileId)), [p])
        XCTAssertEqual(rows[0].fromId, active.id)
        XCTAssertEqual(rows[0].toId, target.id)
        XCTAssertEqual(rows[1].fromId, active.id)
        XCTAssertNil(rows[1].toId)
        XCTAssertEqual(rows[2].toId, target.id)
    }

    func testFailureStartsCooldown() async {
        let active = account("a", five: 96, seven: 10, active: true)
        let target = account("b", five: 10, seven: 10)
        var calls = 0
        let perform: (UUID) async throws -> Void = { _ in calls += 1; throw SwitchError.loginExpired }

        _ = await controller.evaluate([active, target], pruneStale: true, perform: perform)
        XCTAssertEqual(calls, 1)
        XCTAssertEqual(controller.lastEvent?.isFailure, true)

        clock += 60
        _ = await controller.evaluate([active, target], pruneStale: true, perform: perform)
        XCTAssertEqual(calls, 1, "cooling down: not retried a minute later")
        XCTAssertEqual(controller.lastEvent?.kind, .noCandidate)

        clock += AutoSwitchController.failureCooldown
        _ = await controller.evaluate([active, target], pruneStale: true, perform: perform)
        XCTAssertEqual(calls, 2)
    }

    func testActiveLoginFailurePausesAutoSwitchInsteadOfTryingEachCandidate() async {
        let active = account("a", five: 96, seven: 10, active: true)
        let first = account("b", five: 10, seven: 10)
        let second = account("c", five: 10, seven: 10)
        var tried: [UUID] = []
        let perform: (UUID) async throws -> Void = { tried.append($0); throw SwitchError.activeAccountUnknown }

        _ = await controller.evaluate([active, first, second], pruneStale: true, perform: perform)
        clock += 60
        _ = await controller.evaluate([active, first, second], pruneStale: true, perform: perform)
        XCTAssertEqual(tried, [first.id], "the current login is the problem, not the target")
        XCTAssertEqual(controller.lastEvent?.isFailure, true)

        clock += AutoSwitchController.failureCooldown
        _ = await controller.evaluate([active, first, second], pruneStale: true, perform: perform)
        XCTAssertEqual(tried.count, 2)
    }

    func testShouldFastPollIgnoresStaleActiveUsage() {
        var active = account("a", five: 93, seven: 10, active: true)
        active.isFresh = false
        XCTAssertFalse(controller.shouldFastPoll([active]))
    }

    func testPriorityKeptAfterSwitch() async {
        let active = account("a", five: 10, seven: 10, active: true)
        let ticked = account("t", five: 0, seven: 20, fiveResets: nil)
        settings.setPriority(AutoSwitchPriority(accountId: ticked.id, baseline: clock - 600))
        let result = await controller.evaluate([active, ticked], pruneStale: true) { _ in }
        XCTAssertEqual(result, ticked.id)
        XCTAssertEqual(settings.priority?.accountId, ticked.id)
        XCTAssertEqual(controller.lastEvent?.kind, .switched(.priorityReset))
    }

    func testActiveTickedAccountKeepsTickAndFollowsItsWindowEvenWhileDisabled() async {
        settings.isEnabled = false
        let home = account("h", five: 40, seven: 20, fiveResets: clock + 3600, active: true)
        settings.setPriority(AutoSwitchPriority(accountId: home.id, baseline: clock - 9000))
        _ = await controller.evaluate([home, account("b", five: 0, seven: 10)], pruneStale: true) { _ in }
        XCTAssertEqual(settings.priority, AutoSwitchPriority(accountId: home.id, baseline: clock + 3600))
    }

    func testActiveTickedAccountBeforeItsWindowStartsWaitsFiveHours() async {
        let home = account("h", five: 0, seven: 20, fiveResets: nil, active: true)
        settings.setPriority(AutoSwitchPriority(accountId: home.id, baseline: nil))
        _ = await controller.evaluate([home], pruneStale: true) { _ in }
        XCTAssertEqual(settings.priority?.baseline, clock + 5 * 3600)
    }

    func testStaleActiveTickedAccountKeepsItsBaseline() async {
        var home = account("h", five: 40, seven: 20, fiveResets: clock + 3600, active: true)
        home.isFresh = false
        settings.setPriority(AutoSwitchPriority(accountId: home.id, baseline: clock - 9000))
        _ = await controller.evaluate([home], pruneStale: true) { _ in }
        XCTAssertEqual(settings.priority?.baseline, clock - 9000)
    }

    func testLeavesTheHomeAccountAtItsLimitAndComesBackAfterItsReset() async {
        let homeId = UUID()
        func home(five: Double, resets: Date?, active: Bool) -> AutoSwitchAccount {
            AutoSwitchAccount(id: homeId, displayName: "h",
                              usage: UsageData(fiveHour: UsageLimit(utilization: five, resetsAt: resets),
                                               sevenDay: UsageLimit(utilization: 20, resetsAt: clock + 86_400)),
                              resetPlan: .week(clock + 86_400), availability: active ? .active : .ready, isUsable: true, isActive: active)
        }
        let otherId = UUID()
        func other(active: Bool) -> AutoSwitchAccount {
            AutoSwitchAccount(id: otherId, displayName: "o",
                              usage: UsageData(fiveHour: UsageLimit(utilization: 10, resetsAt: clock + 3600),
                                               sevenDay: UsageLimit(utilization: 20, resetsAt: clock + 86_400)),
                              resetPlan: .week(clock + 86_400), availability: active ? .active : .ready, isUsable: true, isActive: active)
        }
        let resets = clock + 1800
        settings.setPriority(AutoSwitchPriority(accountId: homeId, baseline: nil))

        let left = await controller.evaluate([home(five: 96, resets: resets, active: true), other(active: false)], pruneStale: true) { _ in }
        XCTAssertEqual(left, otherId)
        XCTAssertEqual(settings.priority, AutoSwitchPriority(accountId: homeId, baseline: resets))

        let early = await controller.evaluate([home(five: 96, resets: resets, active: false), other(active: true)], pruneStale: true) { _ in }
        XCTAssertNil(early, "its window has not reset yet")

        clock = resets + 60
        let back = await controller.evaluate([home(five: 0, resets: nil, active: false), other(active: true)], pruneStale: true) { _ in }
        XCTAssertEqual(back, homeId)
        XCTAssertEqual(settings.priority?.accountId, homeId)
    }

    func testPriorityDroppedWhenItsAccountIsGoneEvenWhileDisabled() async {
        settings.isEnabled = false
        settings.setPriority(AutoSwitchPriority(accountId: UUID(), baseline: nil))
        _ = await controller.evaluate([account("a", five: 10, seven: 10, active: true)], pruneStale: true) { _ in }
        XCTAssertNil(settings.priority)
    }

    func testExcludedAccountIsNeverATarget() async {
        let active = account("a", five: 96, seven: 10, active: true)
        let excluded = account("b", five: 0, seven: 10)
        let other = account("c", five: 50, seven: 60)
        settings.setExcluded(excluded.id, true)
        let result = await controller.evaluate([active, excluded, other], pruneStale: true) { _ in }
        XCTAssertEqual(result, other.id)

        let alone = await controller.evaluate([active, excluded], pruneStale: true) { _ in }
        XCTAssertNil(alone)
        XCTAssertEqual(controller.lastEvent?.kind, .noCandidate)
    }

    func testExcludedAccountIsNotACriticalTarget() async {
        let active = account("a", five: 10, seven: 10, active: true)
        var target = account("b", five: 0, seven: 30)
        target.critical = CriticalAssessment(level: .high, waste: 12)
        settings.setExcluded(target.id, true)
        let result = await controller.evaluate([active, target], pruneStale: true) { _ in }
        XCTAssertNil(result)
    }

    /// The active account may be excluded: auto switch still moves Claude Code off it.
    func testExcludedActiveAccountIsStillLeft() async {
        let active = account("a", five: 96, seven: 10, active: true)
        let target = account("b", five: 0, seven: 10)
        settings.setExcluded(active.id, true)
        let result = await controller.evaluate([active, target], pruneStale: true) { _ in }
        XCTAssertEqual(result, target.id)
    }

    func testExcludedIdDroppedWhenItsAccountIsGoneEvenWhileDisabled() async {
        settings.isEnabled = false
        let kept = account("a", five: 10, seven: 10, active: true)
        settings.setExcluded(kept.id, true)
        settings.setExcluded(UUID(), true)
        _ = await controller.evaluate([kept], pruneStale: true) { _ in }
        XCTAssertEqual(settings.excluded, [kept.id])
    }

    func testNoCandidateEvent() async {
        let active = account("a", five: 96, seven: 10, active: true)
        let notReady = account("b", five: 0, seven: 10, availability: .notCaptured)
        var calls = 0
        _ = await controller.evaluate([active, notReady], pruneStale: true) { _ in calls += 1 }
        XCTAssertEqual(calls, 0)
        XCTAssertEqual(controller.lastEvent?.text, "No account to switch to")
    }

    func testShouldFastPollFollowsEnabled() {
        let accounts = [account("a", five: 92, seven: 10, active: true)]
        XCTAssertTrue(controller.shouldFastPoll(accounts))
        settings.isEnabled = false
        XCTAssertFalse(controller.shouldFastPoll(accounts))
        settings.isEnabled = true
        XCTAssertFalse(controller.shouldFastPoll([account("a", five: 50, seven: 10, active: true)]))
    }

    // MARK: - Switch Log

    private func logged() async -> [AutoSwitchLogEntry] {
        await controller.logStore.fetch(limit: 50).reversed()
    }

    func testSwitchIsLoggedWithTriggerTierAndTargetUsage() async {
        let active = account("a@x.com", five: 96, seven: 10, active: true)
        let target = account("b@x.com", five: 10, seven: 99.5)
        _ = await controller.evaluate([active, target], pruneStale: true) { _ in }

        let rows = await logged()
        XCTAssertEqual(rows.count, 1)
        XCTAssertEqual(rows.first?.outcome, .switched)
        XCTAssertEqual(rows.first?.date, clock)
        XCTAssertEqual(rows.first?.fromName, "a@x.com")
        XCTAssertEqual(rows.first?.toName, "b@x.com")
        XCTAssertEqual(rows.first?.reason, "5h 96% >= 95%, tier 3")
        XCTAssertEqual(rows.first?.detail, "b@x.com: 5h 10%, 7d 100%")
    }

    func testFailureIsLoggedWithTheError() async {
        let active = account("a", five: 96, seven: 99, active: true)
        let target = account("b", five: 10, seven: 10)
        _ = await controller.evaluate([active, target], pruneStale: true) { _ in throw SwitchError.loginExpired }

        let rows = await logged()
        XCTAssertEqual(rows.map(\.outcome), [.failed])
        XCTAssertEqual(rows.first?.reason, "5h 96% >= 95%, 7d 99% >= 99%, tier 1")
        XCTAssertEqual(rows.first?.detail, "it needs a browser sign-in first")
    }

    func testPrioritySwitchIsLoggedAsTheReset() async {
        let active = account("a", five: 10, seven: 10, active: true)
        let ticked = account("t", five: 0, seven: 20, fiveResets: nil)
        settings.setPriority(AutoSwitchPriority(accountId: ticked.id, baseline: clock - 600))
        _ = await controller.evaluate([active, ticked], pruneStale: true) { _ in }

        let rows = await logged()
        XCTAssertEqual(rows.first?.reason, "Ticked account's 5h window reset")
    }

    func testNoCandidateIsLoggedOncePerStretch() async {
        let active = account("a", five: 96, seven: 10, active: true)
        let notReady = account("b", five: 0, seven: 10, availability: .notCaptured)
        _ = await controller.evaluate([active, notReady], pruneStale: true) { _ in }
        clock += 60
        _ = await controller.evaluate([active, notReady], pruneStale: true) { _ in }
        let first = await logged()
        XCTAssertEqual(first.map(\.outcome), [.noCandidate], "a repeat is not logged again")

        clock += 60
        _ = await controller.evaluate([account("a", five: 50, seven: 10, active: true), notReady], pruneStale: true) { _ in }
        clock += 60
        _ = await controller.evaluate([active, notReady], pruneStale: true) { _ in }
        let rows = await logged()
        XCTAssertEqual(rows.map(\.outcome), [.noCandidate, .noCandidate], "a new stretch is logged")
        XCTAssertEqual(rows.first?.reason, "5h 96% >= 95%")
        XCTAssertNil(rows.first?.toName)
    }

    func testNoCandidateDetailNamesWhoWasSkipped() async {
        let active = account("a", five: 96, seven: 10, active: true)
        let notReady = account("b@x.com", five: 0, seven: 10, availability: .notCaptured)
        _ = await controller.evaluate([active, notReady], pruneStale: true) { _ in }
        let rows = await logged()
        XCTAssertEqual(rows.first?.detail, "Skipped: b@x.com (no saved login)")
    }

    func testNothingIsLoggedBelowThresholdOrWhileDisabled() async {
        let target = account("b", five: 10, seven: 10)
        _ = await controller.evaluate([account("a", five: 50, seven: 10, active: true), target], pruneStale: true) { _ in }
        settings.isEnabled = false
        _ = await controller.evaluate([account("a", five: 99, seven: 10, active: true), target], pruneStale: true) { _ in }
        let rows = await logged()
        XCTAssertEqual(rows, [])
    }

    func testCriticalSwitchTextInFooterAndLog() async {
        let active = account("a@x.com", five: 10, seven: 10, active: true)
        var target = account("b@x.com", five: 0, seven: 30)
        target.critical = CriticalAssessment(level: .high, waste: 12.4)

        let result = await controller.evaluate([active, target], pruneStale: true) { _ in }

        XCTAssertEqual(result, target.id)
        XCTAssertEqual(controller.lastEvent?.kind, .switched(.critical(.high)))
        XCTAssertEqual(controller.lastEvent?.text, "Switched to b@x.com: high critical account")
        let row = await AutoSwitchLogStore(dbPath: logPath).fetch(limit: 1).first
        XCTAssertEqual(row?.reason, "High critical account's 5h window is free, 12% of 7d would go unused")
    }

    func testCriticalSwitchLogNamesTheFreeReset() async {
        let active = account("a@x.com", five: 10, seven: 10, active: true)
        var target = account("b@x.com", five: 0, seven: 30)
        target.critical = CriticalAssessment(level: .critical, waste: 5)
        target.resetPlan = ResetPlan(deadline: clock + 3600, advice: .burnFirst(by: clock + 3600))

        _ = await controller.evaluate([active, target], pruneStale: true) { _ in }

        let row = await AutoSwitchLogStore(dbPath: logPath).fetch(limit: 1).first
        XCTAssertEqual(row?.reason, "Critical account's 5h window is free, 5% of 7d would be left before its free reset should be used")
    }

    // MARK: Hold

    private func with(_ a: AutoSwitchAccount, five: Double, seven: Double, fiveResets: Date? = nil,
                      active: Bool, level: CriticalLevel = .none) -> AutoSwitchAccount {
        var copy = AutoSwitchAccount(id: a.id, displayName: a.displayName,
                                     usage: UsageData(fiveHour: UsageLimit(utilization: five, resetsAt: fiveResets),
                                                      sevenDay: UsageLimit(utilization: seven, resetsAt: clock + 86_400)),
                                     resetPlan: .week(clock + 86_400), availability: active ? .active : .ready, isUsable: true, isActive: active)
        copy.critical = CriticalAssessment(level: level, waste: 10)
        return copy
    }

    func testCriticalSwitchHoldsClaudeCodeOnTheTargetUntilIts5hReset() async {
        let a = account("a", five: 10, seven: 10, active: true)
        let b = with(account("b", five: 0, seven: 30), five: 0, seven: 30, active: false, level: .critical)
        let c = account("c", five: 0, seven: 20)
        let switched = await controller.evaluate([a, b, c], pruneStale: true) { _ in }
        XCTAssertEqual(switched, b.id)
        XCTAssertEqual(controller.hold, AutoSwitchHold(accountId: b.id, until: clock + AutoSwitchPlanner.fiveHourWindow))

        // An hour later B is active, no longer critical, and C has become a free critical target.
        clock += 3600
        let resets = clock + 4 * 3600
        let accounts = [with(a, five: 10, seven: 10, active: false),
                        with(b, five: 60, seven: 45, fiveResets: resets, active: true),
                        with(c, five: 0, seven: 20, active: false, level: .critical)]
        var performed: [UUID] = []
        let next = await controller.evaluate(accounts, pruneStale: true) { performed.append($0) }
        XCTAssertNil(next)
        XCTAssertEqual(performed, [])
        XCTAssertEqual(controller.hold?.until, resets, "the hold follows B's real 5h reset")

        // After B's 5h reset the hold has ended and rule 3 applies again.
        clock = resets
        let after = await controller.evaluate(accounts, pruneStale: true) { _ in }
        XCTAssertEqual(after, c.id)
    }

    func testManualSwitchHoldsAgainstCriticalRule() async {
        let a = account("a", five: 10, seven: 10, active: true)
        let c = with(account("c", five: 0, seven: 20), five: 0, seven: 20, active: false, level: .critical)
        controller.noteManualSwitch(to: a.id, usage: a.usage)
        XCTAssertEqual(controller.hold, AutoSwitchHold(accountId: a.id, until: clock + AutoSwitchPlanner.fiveHourWindow))
        var performed: [UUID] = []
        let result = await controller.evaluate([a, c], pruneStale: true) { performed.append($0) }
        XCTAssertNil(result)
        XCTAssertEqual(performed, [])
    }

    func testManualSwitchClearsTheLockAndHoldsUntilTheKnownReset() async {
        let active = account("a", five: 96, seven: 10, active: true)
        let target = account("b", five: 10, seven: 99.5)
        _ = await controller.evaluate([active, target], pruneStale: true) { _ in }
        XCTAssertNotNil(controller.lock)
        let resets = clock + 3 * 3600
        controller.noteManualSwitch(to: active.id, usage: with(active, five: 50, seven: 10, fiveResets: resets, active: true).usage)
        XCTAssertNil(controller.lock)
        XCTAssertEqual(controller.hold, AutoSwitchHold(accountId: active.id, until: resets))
    }

    func testHoldDroppedWhenTheActiveAccountChanges() async {
        let a = account("a", five: 10, seven: 10, active: true)
        let b = account("b", five: 10, seven: 10)
        controller.noteManualSwitch(to: a.id, usage: a.usage)
        let c = with(account("c", five: 0, seven: 20), five: 0, seven: 20, active: false, level: .critical)
        // Claude Code moved to B outside the dashboard: A's hold no longer applies.
        let accounts = [with(a, five: 10, seven: 10, active: false), with(b, five: 10, seven: 10, active: true), c]
        let result = await controller.evaluate(accounts, pruneStale: true) { _ in }
        XCTAssertEqual(result, c.id)
        XCTAssertEqual(controller.hold?.accountId, c.id, "the critical switch to C holds C")
    }

    func testThresholdSwitchClearsTheHold() async {
        let a = account("a", five: 96, seven: 10, active: true)
        let b = account("b", five: 0, seven: 10)
        controller.noteManualSwitch(to: a.id, usage: a.usage)
        let result = await controller.evaluate([a, b], pruneStale: true) { _ in }
        XCTAssertEqual(result, b.id)
        XCTAssertNil(controller.hold)
    }

    /// Switches to a critical B whose 5h window has not started, then plays B as active:
    /// idle for `idle` seconds, then its window starts and runs. Returns B, C and the
    /// window's reset time, with the clock 1.5h before that reset and B no longer critical.
    private func switchToIdleCriticalThenUse(idle: TimeInterval) async -> (b: AutoSwitchAccount, c: AutoSwitchAccount, resets: Date) {
        let start = clock
        let a = account("a", five: 10, seven: 10, active: true)
        let b = with(account("b", five: 0, seven: 30), five: 0, seven: 30, active: false, level: .critical)
        let c = account("c", five: 0, seven: 20)
        let switched = await controller.evaluate([a, b, c], pruneStale: true) { _ in }
        XCTAssertEqual(switched, b.id)

        // B sits idle, refreshed every hour: its window has not started, it is still critical.
        let idleAccounts = [with(a, five: 10, seven: 10, active: false),
                            with(b, five: 0, seven: 30, active: true, level: .critical), c]
        while clock < start + idle {
            clock = min(clock + 3600, start + idle)
            let idleResult = await controller.evaluate(idleAccounts, pruneStale: true) { _ in }
            XCTAssertNil(idleResult)
        }

        // The window starts now; 3.5h in, heavy use has made B not critical, and C is a free target.
        let resets = clock + AutoSwitchPlanner.fiveHourWindow
        clock += 60
        _ = await controller.evaluate([with(a, five: 10, seven: 10, active: false),
                                       with(b, five: 1, seven: 30, fiveResets: resets, active: true, level: .critical), c], pruneStale: true) { _ in }
        clock = resets - 1.5 * 3600
        return (b, c, resets)
    }

    func testHoldFollowsAWindowThatStartsAfterAnIdleGap() async {
        let (b, c, resets) = await switchToIdleCriticalThenUse(idle: 3 * 3600)
        let accounts = [with(b, five: 70, seven: 66, fiveResets: resets, active: true),
                        with(c, five: 0, seven: 20, active: false, level: .critical)]
        var performed: [UUID] = []
        let result = await controller.evaluate(accounts, pruneStale: true) { performed.append($0) }
        XCTAssertNil(result, "B's window started inside the hold, so the hold lasts until that window resets")
        XCTAssertEqual(performed, [])
        XCTAssertEqual(controller.hold?.until, resets)

        clock = resets
        let after = await controller.evaluate(accounts, pruneStale: true) { _ in }
        XCTAssertEqual(after, c.id)
    }

    func testHoldOutlastsAnIdleSpellLongerThanAWindow() async {
        let (b, c, resets) = await switchToIdleCriticalThenUse(idle: 6 * 3600)
        let accounts = [with(b, five: 70, seven: 66, fiveResets: resets, active: true),
                        with(c, five: 0, seven: 20, active: false, level: .critical)]
        let result = await controller.evaluate(accounts, pruneStale: true) { _ in }
        XCTAssertNil(result)
        XCTAssertEqual(controller.hold?.until, resets)
    }

    /// A failed read of Claude Code's login shows no active account for one refresh.
    func testHoldKeptWhenNoActiveAccountIsDetected() async {
        let a = account("a", five: 10, seven: 10, active: true)
        let c = with(account("c", five: 0, seven: 20), five: 0, seven: 20, active: false, level: .critical)
        controller.noteManualSwitch(to: a.id, usage: a.usage)
        let held = controller.hold
        _ = await controller.evaluate([with(a, five: 10, seven: 10, active: false), c], pruneStale: true) { _ in }
        XCTAssertEqual(controller.hold, held)

        let result = await controller.evaluate([a, c], pruneStale: true) { _ in }
        XCTAssertNil(result)
    }

    /// Once the held window has reset, an idle account does not get a new hold.
    func testHoldIsNotRenewedAfterTheHeldWindowResets() async {
        let (b, c, resets) = await switchToIdleCriticalThenUse(idle: 0)
        clock = resets + 600
        let idleAgain = [with(b, five: 0, seven: 70, active: true),
                         with(c, five: 0, seven: 20, active: false, level: .critical)]
        let result = await controller.evaluate(idleAgain, pruneStale: true) { _ in }
        XCTAssertEqual(result, c.id)
    }
}
