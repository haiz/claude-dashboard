import XCTest
@testable import ClaudeDashboard

final class AutoSwitchPlannerTests: XCTestCase {

    private let now = Date(timeIntervalSince1970: 1_800_000_000)
    private let day: TimeInterval = 86_400
    private let base = AutoSwitchThresholds(fiveHour: 95, sevenDay: 99)

    private func account(_ name: String, five: Double, seven: Double,
                         fiveResets: Date? = nil, sevenResets: Date? = nil,
                         availability: SwitchAvailability? = .ready, usable: Bool = true,
                         active: Bool = false, hasUsage: Bool = true) -> AutoSwitchAccount {
        AutoSwitchAccount(
            id: UUID(), displayName: name,
            usage: hasUsage ? UsageData(fiveHour: UsageLimit(utilization: five, resetsAt: fiveResets),
                                        sevenDay: UsageLimit(utilization: seven, resetsAt: sevenResets)) : nil,
            resetPlan: .week(sevenResets), availability: active ? .active : availability, isUsable: usable, isActive: active)
    }

    private func snapshot(_ accounts: [AutoSwitchAccount], lock: AutoSwitchLock? = nil,
                          hold: AutoSwitchHold? = nil,
                          priority: AutoSwitchPriority? = nil, excluded: Set<UUID> = []) -> AutoSwitchSnapshot {
        AutoSwitchSnapshot(accounts: accounts, thresholds: base, lock: lock, hold: hold,
                           priority: priority, excluded: excluded, now: now)
    }

    private func decide(_ s: AutoSwitchSnapshot, pick: (Int) -> Int = { _ in 0 }) -> AutoSwitchDecision {
        AutoSwitchPlanner.decide(s, pickIndex: pick)
    }

    // MARK: Trigger

    func testStaysBelowThreshold() {
        let active = account("a", five: 94, seven: 98, active: true)
        let other = account("b", five: 0, seven: 10)
        XCTAssertEqual(decide(snapshot([active, other])), .stay(.belowThreshold))
    }

    func testTriggersAtExactFiveHourThreshold() {
        let active = account("a", five: 95, seven: 10, active: true)
        let other = account("b", five: 0, seven: 10)
        XCTAssertEqual(decide(snapshot([active, other])), .switchTo(other.id, .threshold(tier: 1)))
    }

    func testTriggersAtExactSevenDayThreshold() {
        let active = account("a", five: 10, seven: 99, active: true)
        let other = account("b", five: 0, seven: 10)
        XCTAssertEqual(decide(snapshot([active, other])), .switchTo(other.id, .threshold(tier: 1)))
    }

    func testStaysWithoutActiveAccount() {
        let a = account("a", five: 99, seven: 10)
        let b = account("b", five: 0, seven: 10)
        XCTAssertEqual(decide(snapshot([a, b])), .stay(.noActiveAccount))
    }

    func testStaysWhenActiveHasNoUsage() {
        let active = account("a", five: 0, seven: 0, active: true, hasUsage: false)
        let b = account("b", five: 0, seven: 10)
        XCTAssertEqual(decide(snapshot([active, b])), .stay(.noActiveAccount))
    }

    func testStaysWhenActiveUsageIsStale() {
        var active = account("a", five: 99, seven: 10, active: true)
        active.isFresh = false
        let b = account("b", five: 0, seven: 10)
        XCTAssertEqual(decide(snapshot([active, b])), .stay(.noActiveAccount))
    }

    func testStaleCandidateIsSkipped() {
        let active = account("a", five: 96, seven: 10, active: true)
        var stale = account("b", five: 0, seven: 10)
        stale.isFresh = false
        XCTAssertEqual(decide(snapshot([active, stale])), .stay(.noCandidate))
    }

    func testWarningZoneEdges() {
        func usage(_ five: Double, _ seven: Double) -> UsageData {
            UsageData(fiveHour: UsageLimit(utilization: five, resetsAt: nil),
                      sevenDay: UsageLimit(utilization: seven, resetsAt: nil))
        }
        XCTAssertTrue(AutoSwitchPlanner.isInWarningZone(usage(92, 0), thresholds: base))
        XCTAssertFalse(AutoSwitchPlanner.isInWarningZone(usage(91.9, 0), thresholds: base))
        XCTAssertTrue(AutoSwitchPlanner.isInWarningZone(usage(0, 98), thresholds: base))
        XCTAssertFalse(AutoSwitchPlanner.isInWarningZone(usage(0, 97.9), thresholds: base))
    }

    func testToggleZoneEdges() {
        func usage(_ five: Double, _ seven: Double) -> UsageData {
            UsageData(fiveHour: UsageLimit(utilization: five, resetsAt: nil),
                      sevenDay: UsageLimit(utilization: seven, resetsAt: nil))
        }
        XCTAssertTrue(AutoSwitchPlanner.isInToggleZone(usage(80, 0), thresholds: base))
        XCTAssertFalse(AutoSwitchPlanner.isInToggleZone(usage(79.9, 0), thresholds: base))
        XCTAssertTrue(AutoSwitchPlanner.isInToggleZone(usage(0, 96), thresholds: base))
        XCTAssertFalse(AutoSwitchPlanner.isInToggleZone(usage(0, 95.9), thresholds: base))
    }

    // MARK: Candidates

    func testCandidateFiltersLeaveNoCandidate() {
        let active = account("a", five: 96, seven: 10, active: true)
        let notReady = account("b", five: 0, seven: 10, availability: .notCaptured)
        let expiredLogin = account("c", five: 0, seven: 10, availability: .loginExpired)
        let unusable = account("d", five: 0, seven: 10, usable: false)
        let exhausted5h = account("e", five: 100, seven: 10)
        let exhausted7d = account("f", five: 0, seven: 100)
        let noUsage = account("g", five: 0, seven: 0, hasUsage: false)
        let cooling = account("h", five: 0, seven: 10)
        let s = snapshot([active, notReady, expiredLogin, unusable, exhausted5h, exhausted7d, noUsage, cooling],
                         excluded: [cooling.id])
        XCTAssertEqual(decide(s), .stay(.noCandidate))
    }

    // MARK: Tier 1 score and group

    func testScore() {
        func usage(_ seven: Double, resets: Date?) -> UsageData {
            UsageData(fiveHour: UsageLimit(utilization: 0, resetsAt: nil),
                      sevenDay: UsageLimit(utilization: seven, resetsAt: resets))
        }
        func score(_ u: UsageData, now: Date) -> Double {
            AutoSwitchPlanner.score(u, deadline: u.sevenDay.resetsAt, now: now)
        }
        XCTAssertEqual(score(usage(58, resets: now + day), now: now), 40, accuracy: 0.001)
        XCTAssertEqual(score(usage(8, resets: now + 6 * day), now: now), 15, accuracy: 0.001)
        XCTAssertEqual(score(usage(10, resets: nil), now: now), 0)
        XCTAssertEqual(score(usage(10, resets: now + 9 * day), now: now), 88.0 / 7, accuracy: 0.001)
        XCTAssertEqual(score(usage(10, resets: now - day), now: now), 88 / 0.25, accuracy: 0.001)
        XCTAssertEqual(score(usage(10, resets: now + 3600), now: now), 88 / 0.25, accuracy: 0.001)
        XCTAssertEqual(score(usage(98.5, resets: now + day), now: now), 0)
    }

    /// Time left weighs more than percent used: 6 days in at 50% beats 4 days in at 0%,
    /// and by more than the near-top group, so there is no coin flip.
    func testLateHalfUsedClearlyBeatsEarlierUnused() {
        let active = account("a", five: 96, seven: 10, active: true)
        let late = account("late", five: 0, seven: 50, sevenResets: now + day)        // 48
        let unused = account("unused", five: 0, seven: 0, sevenResets: now + 3 * day) // 32.7
        var sizes: [Int] = []
        let d = decide(snapshot([active, unused, late]), pick: { sizes.append($0); return $0 - 1 })
        XCTAssertEqual(d, .switchTo(late.id, .threshold(tier: 1)))
        XCTAssertEqual(sizes, [1])
    }

    func testFarAheadTopIsPicked() {
        let active = account("a", five: 96, seven: 10, active: true)
        let late = account("late", five: 0, seven: 58, sevenResets: now + day)       // 40
        let early = account("early", five: 0, seven: 8, sevenResets: now + 6 * day)  // 15
        var sizes: [Int] = []
        let d = decide(snapshot([active, early, late]), pick: { sizes.append($0); return $0 - 1 })
        XCTAssertEqual(d, .switchTo(late.id, .threshold(tier: 1)))
        XCTAssertEqual(sizes, [1])
    }

    func testRandomWithinNearTopGroup() {
        let active = account("a", five: 96, seven: 10, active: true)
        let top = account("top", five: 0, seven: 58, sevenResets: now + day)         // 40
        let close = account("close", five: 0, seven: 62, sevenResets: now + day)     // 36 >= 34
        let far = account("far", five: 0, seven: 8, sevenResets: now + 6 * day)      // 15
        var sizes: [Int] = []
        let first = decide(snapshot([active, top, close, far]), pick: { sizes.append($0); return 0 })
        let last = decide(snapshot([active, top, close, far]), pick: { $0 - 1 })
        XCTAssertEqual(sizes, [2])
        XCTAssertEqual(first, .switchTo(top.id, .threshold(tier: 1)))
        XCTAssertEqual(last, .switchTo(close.id, .threshold(tier: 1)))
    }

    func testZeroScoresMakeTheWholeTierTheGroup() {
        let active = account("a", five: 96, seven: 10, active: true)
        let fresh1 = account("f1", five: 0, seven: 0)
        let fresh2 = account("f2", five: 0, seven: 0)
        var sizes: [Int] = []
        _ = decide(snapshot([active, fresh1, fresh2]), pick: { sizes.append($0); return 0 })
        XCTAssertEqual(sizes, [2])
    }

    // MARK: Tiers 2 and 3

    func testTierTwoPicksLowestFiveHour() {
        let active = account("a", five: 96, seven: 10, active: true)
        let b = account("b", five: 93, seven: 50)
        let c = account("c", five: 92, seven: 60)
        let d = account("d", five: 10, seven: 99.5)   // tier 3, must lose to tier 2
        XCTAssertEqual(decide(snapshot([active, b, c, d])), .switchTo(c.id, .threshold(tier: 2)))
    }

    func testTierThreeIsTheLastResort() {
        let active = account("a", five: 96, seven: 10, active: true)
        let d = account("d", five: 10, seven: 99.5)
        let e = account("e", five: 50, seven: 99.2)
        let f = account("f", five: 5, seven: 99.2)
        XCTAssertEqual(decide(snapshot([active, d, e, f])), .switchTo(f.id, .threshold(tier: 3)))
    }

    // MARK: Lock

    func testLockRaisesOnlyTheLockedWindow() {
        let active = account("a", five: 10, seven: 99.5, sevenResets: now + day, active: true)
        let other = account("b", five: 0, seven: 10)
        let lock = AutoSwitchLock(accountId: active.id, fiveHour: nil,
                                  sevenDay: .init(resetsAt: now + day))
        XCTAssertEqual(decide(snapshot([active, other], lock: lock)), .stay(.belowThreshold))

        let hot = account("a", five: 95, seven: 99.5, sevenResets: now + day, active: true)
        let hotLock = AutoSwitchLock(accountId: hot.id, fiveHour: nil, sevenDay: .init(resetsAt: now + day))
        XCTAssertEqual(decide(snapshot([hot, other], lock: hotLock)), .switchTo(other.id, .threshold(tier: 1)))
    }

    func testMakeLockCoversOnlyWindowsAtThreshold() {
        let usage = UsageData(fiveHour: UsageLimit(utilization: 93, resetsAt: now + 3600),
                              sevenDay: UsageLimit(utilization: 99.4, resetsAt: now + day))
        let id = UUID()
        XCTAssertEqual(AutoSwitchPlanner.makeLock(for: id, usage: usage, thresholds: base),
                       AutoSwitchLock(accountId: id, fiveHour: nil, sevenDay: .init(resetsAt: now + day)))
        let calm = UsageData(fiveHour: UsageLimit(utilization: 10, resetsAt: nil),
                             sevenDay: UsageLimit(utilization: 10, resetsAt: nil))
        XCTAssertNil(AutoSwitchPlanner.makeLock(for: id, usage: calm, thresholds: base))
    }

    func testUpdatedLockClearsWhenUsedUp() {
        let active = account("a", five: 10, seven: 100, sevenResets: now + day, active: true)
        let lock = AutoSwitchLock(accountId: active.id, fiveHour: nil, sevenDay: .init(resetsAt: now + day))
        XCTAssertNil(AutoSwitchPlanner.updatedLock(lock, active: active))
    }

    func testUpdatedLockClearsOnReset() {
        let active = account("a", five: 10, seven: 2, sevenResets: now + 7 * day, active: true)
        let lock = AutoSwitchLock(accountId: active.id, fiveHour: nil, sevenDay: .init(resetsAt: now + day))
        XCTAssertNil(AutoSwitchPlanner.updatedLock(lock, active: active))
    }

    func testUpdatedLockKeepsWithinJitter() {
        let active = account("a", five: 10, seven: 99.6, sevenResets: now + day + 0.4, active: true)
        let lock = AutoSwitchLock(accountId: active.id, fiveHour: nil, sevenDay: .init(resetsAt: now + day))
        XCTAssertEqual(AutoSwitchPlanner.updatedLock(lock, active: active), lock)
    }

    func testUpdatedLockClearsWhenActiveChanges() {
        let other = account("b", five: 10, seven: 99.6, active: true)
        let lock = AutoSwitchLock(accountId: UUID(), fiveHour: nil, sevenDay: .init(resetsAt: now + day))
        XCTAssertNil(AutoSwitchPlanner.updatedLock(lock, active: other))
        XCTAssertNil(AutoSwitchPlanner.updatedLock(lock, active: nil))
    }

    // MARK: Priority tick

    func testPrioritySwitchesAfterResetEvenBelowThreshold() {
        let active = account("a", five: 10, seven: 10, active: true)
        let ticked = account("t", five: 0, seven: 40, fiveResets: nil)
        let p = AutoSwitchPriority(accountId: ticked.id, baseline: now - 600)
        XCTAssertEqual(decide(snapshot([active, ticked], priority: p)), .switchTo(ticked.id, .priorityReset))
    }

    func testPriorityFiresOnLaterResetsAt() {
        let active = account("a", five: 10, seven: 10, active: true)
        let ticked = account("t", five: 2, seven: 40, fiveResets: now + 5 * 3600)
        let p = AutoSwitchPriority(accountId: ticked.id, baseline: now - 600)
        XCTAssertEqual(decide(snapshot([active, ticked], priority: p)), .switchTo(ticked.id, .priorityReset))
    }

    func testPriorityWaitsBeforeReset() {
        let active = account("a", five: 10, seven: 10, active: true)
        let ticked = account("t", five: 80, seven: 40, fiveResets: now + 600)
        let p = AutoSwitchPriority(accountId: ticked.id, baseline: now + 600)
        XCTAssertEqual(decide(snapshot([active, ticked], priority: p)), .stay(.belowThreshold))
    }

    func testPriorityIgnoresSubSecondDrift() {
        let active = account("a", five: 10, seven: 10, active: true)
        let ticked = account("t", five: 80, seven: 40, fiveResets: now + 600.4)
        let p = AutoSwitchPriority(accountId: ticked.id, baseline: now + 600)
        XCTAssertEqual(decide(snapshot([active, ticked], priority: p)), .stay(.belowThreshold))
    }

    func testPriorityWithNilBaselineSwitchesNow() {
        let active = account("a", five: 10, seven: 10, active: true)
        let ticked = account("t", five: 0, seven: 40, fiveResets: nil)
        let p = AutoSwitchPriority(accountId: ticked.id, baseline: nil)
        XCTAssertEqual(decide(snapshot([active, ticked], priority: p)), .switchTo(ticked.id, .priorityReset))
    }

    func testPriorityWaitsWhileABaselineAheadHasNoWindow() {
        let active = account("a", five: 10, seven: 10, active: true)
        let ticked = account("t", five: 0, seven: 40, fiveResets: nil)
        let p = AutoSwitchPriority(accountId: ticked.id, baseline: now + 3600)
        XCTAssertEqual(decide(snapshot([active, ticked], priority: p)), .stay(.belowThreshold))
    }

    func testPriorityFiresOnceABaselineAheadHasPassed() {
        let active = account("a", five: 10, seven: 10, active: true)
        let ticked = account("t", five: 0, seven: 40, fiveResets: nil)
        let p = AutoSwitchPriority(accountId: ticked.id, baseline: now - 1)
        XCTAssertEqual(decide(snapshot([active, ticked], priority: p)), .switchTo(ticked.id, .priorityReset))
    }

    func testPriorityBaselineIsTheWindowResetOrFiveHoursAhead() {
        let started = UsageData(fiveHour: UsageLimit(utilization: 5, resetsAt: now + 600),
                                sevenDay: UsageLimit(utilization: 5, resetsAt: nil))
        let unstarted = UsageData(fiveHour: UsageLimit(utilization: 0, resetsAt: nil),
                                  sevenDay: UsageLimit(utilization: 5, resetsAt: nil))
        XCTAssertEqual(AutoSwitchPlanner.priorityBaseline(started, now: now), now + 600)
        XCTAssertEqual(AutoSwitchPlanner.priorityBaseline(unstarted, now: now), now + 5 * 3600)
    }

    func testPriorityBlockedBySevenDay99() {
        let active = account("a", five: 10, seven: 10, active: true)
        let ticked = account("t", five: 0, seven: 99, fiveResets: nil)
        let p = AutoSwitchPriority(accountId: ticked.id, baseline: now - 600)
        XCTAssertEqual(decide(snapshot([active, ticked], priority: p)), .stay(.belowThreshold))
    }

    func testPriorityIgnoredWhenNotReady() {
        let active = account("a", five: 10, seven: 10, active: true)
        let ticked = account("t", five: 0, seven: 40, availability: .loginExpired)
        let p = AutoSwitchPriority(accountId: ticked.id, baseline: now - 600)
        XCTAssertEqual(decide(snapshot([active, ticked], priority: p)), .stay(.belowThreshold))
    }

    // MARK: Critical

    private func critical(_ a: AutoSwitchAccount, _ level: CriticalLevel, waste: Double = 10) -> AutoSwitchAccount {
        var a = a
        a.critical = CriticalAssessment(level: level, waste: waste)
        return a
    }

    func testHighCriticalPullsFromAnOrdinaryAccountBelowThreshold() {
        let active = account("a", five: 10, seven: 10, active: true)
        let target = critical(account("b", five: 0, seven: 30), .high)
        XCTAssertEqual(decide(snapshot([active, target])), .switchTo(target.id, .critical(.high)))
    }

    func testHighCriticalPullsFromHome() {
        let active = account("home", five: 10, seven: 10, active: true)
        let target = critical(account("b", five: 0, seven: 30), .high)
        let s = snapshot([active, target], priority: AutoSwitchPriority(accountId: active.id, baseline: nil))
        XCTAssertEqual(decide(s), .switchTo(target.id, .critical(.high)))
    }

    func testCriticalDoesNotPullFromHome() {
        let active = account("home", five: 10, seven: 10, active: true)
        let target = critical(account("b", five: 0, seven: 30), .critical)
        let s = snapshot([active, target], priority: AutoSwitchPriority(accountId: active.id, baseline: nil))
        XCTAssertEqual(decide(s), .stay(.belowThreshold))
    }

    func testCriticalPullsFromAnOrdinaryAccount() {
        let active = account("a", five: 10, seven: 10, active: true)
        let target = critical(account("b", five: 0, seven: 30), .critical)
        XCTAssertEqual(decide(snapshot([active, target])), .switchTo(target.id, .critical(.critical)))
    }

    func testCriticalDoesNotPullFromAnotherCritical() {
        let active = critical(account("a", five: 10, seven: 10, active: true), .critical)
        let target = critical(account("b", five: 0, seven: 30), .critical, waste: 50)
        XCTAssertEqual(decide(snapshot([active, target])), .stay(.belowThreshold))
    }

    func testHighCriticalDoesNotPullFromAnotherHighCritical() {
        let active = critical(account("a", five: 10, seven: 10, active: true), .high)
        let target = critical(account("b", five: 0, seven: 30), .high, waste: 50)
        XCTAssertEqual(decide(snapshot([active, target])), .stay(.belowThreshold))
    }

    func testHighCriticalPullsFromCritical() {
        let active = critical(account("a", five: 10, seven: 10, active: true), .critical)
        let target = critical(account("b", five: 0, seven: 30), .high)
        XCTAssertEqual(decide(snapshot([active, target])), .switchTo(target.id, .critical(.high)))
    }

    func testHomeResetPullsFromCritical() {
        let active = critical(account("a", five: 10, seven: 10, active: true), .critical)
        let home = account("home", five: 0, seven: 10)
        let s = snapshot([active, home], priority: AutoSwitchPriority(accountId: home.id, baseline: nil))
        XCTAssertEqual(decide(s), .switchTo(home.id, .priorityReset))
    }

    func testHomeResetDoesNotPullFromHighCritical() {
        let active = critical(account("a", five: 10, seven: 10, active: true), .high)
        let home = account("home", five: 0, seven: 10)
        let s = snapshot([active, home], priority: AutoSwitchPriority(accountId: home.id, baseline: nil))
        XCTAssertEqual(decide(s), .stay(.belowThreshold))
    }

    func testHighCriticalBeatsAHomeResetAtTheSameTime() {
        let active = account("a", five: 10, seven: 10, active: true)
        let home = account("home", five: 0, seven: 10)
        let target = critical(account("b", five: 0, seven: 30), .high)
        let s = snapshot([active, home, target], priority: AutoSwitchPriority(accountId: home.id, baseline: nil))
        XCTAssertEqual(decide(s), .switchTo(target.id, .critical(.high)))
    }

    func testHomeBeatsCriticalAtTheSameTime() {
        let active = account("a", five: 10, seven: 10, active: true)
        let home = account("home", five: 0, seven: 10)
        let target = critical(account("b", five: 0, seven: 30), .critical)
        let s = snapshot([active, home, target], priority: AutoSwitchPriority(accountId: home.id, baseline: nil))
        XCTAssertEqual(decide(s), .switchTo(home.id, .priorityReset))
    }

    func testFiveHourAtTwoIsFreeAndAtThreeIsNot() {
        let active = account("a", five: 10, seven: 10, active: true)
        let two = critical(account("b", five: 2, seven: 30, fiveResets: now.addingTimeInterval(3600)), .critical)
        XCTAssertEqual(decide(snapshot([active, two])), .switchTo(two.id, .critical(.critical)))
        let three = critical(account("c", five: 3, seven: 30, fiveResets: now.addingTimeInterval(3600)), .critical)
        XCTAssertEqual(decide(snapshot([active, three])), .stay(.belowThreshold))
    }

    func testLargestWasteWins() {
        let active = account("a", five: 10, seven: 10, active: true)
        let small = critical(account("b", five: 0, seven: 30), .critical, waste: 3)
        let large = critical(account("c", five: 0, seven: 30), .critical, waste: 9)
        XCTAssertEqual(decide(snapshot([active, small, large])), .switchTo(large.id, .critical(.critical)))
    }

    func testCriticalTargetMustBeACandidate() {
        let active = account("a", five: 10, seven: 10, active: true)
        let notReady = critical(account("b", five: 0, seven: 30, availability: .notCaptured), .high)
        var stale = critical(account("c", five: 0, seven: 30), .high)
        stale.isFresh = false
        let cooling = critical(account("d", five: 0, seven: 30), .high)
        XCTAssertEqual(decide(snapshot([active, notReady, stale, cooling], excluded: [cooling.id])), .stay(.belowThreshold))
    }

    // MARK: Hold

    private func hold(_ a: AutoSwitchAccount, for interval: TimeInterval = 2 * 3600) -> AutoSwitchHold {
        AutoSwitchHold(accountId: a.id, until: now.addingTimeInterval(interval))
    }

    /// The reviewer's reproduction: Claude Code was moved to critical A, using it dropped
    /// A to `.none` mid window, and C is a free critical target.
    func testHeldAccountThatStoppedBeingCriticalStays() {
        let a = account("a", five: 70, seven: 66.2, fiveResets: now.addingTimeInterval(2 * 3600), active: true)
        let c = critical(account("c", five: 0, seven: 30), .critical)
        XCTAssertEqual(decide(snapshot([a, c], hold: hold(a))), .stay(.belowThreshold))
        XCTAssertEqual(decide(snapshot([a, c])), .switchTo(c.id, .critical(.critical)),
                       "without the hold rule 3 moves Claude Code mid window")
    }

    func testHeldHighAccountThatDroppedToCriticalStays() {
        let a = critical(account("a", five: 40, seven: 50, active: true), .critical)
        let b = critical(account("b", five: 0, seven: 30), .high)
        XCTAssertEqual(decide(snapshot([a, b], hold: hold(a))), .stay(.belowThreshold))
        XCTAssertEqual(decide(snapshot([a, b])), .switchTo(b.id, .critical(.high)))
    }

    func testExpiredHoldIsIgnored() {
        let a = account("a", five: 70, seven: 60, active: true)
        let c = critical(account("c", five: 0, seven: 30), .critical)
        XCTAssertEqual(decide(snapshot([a, c], hold: hold(a, for: 0))), .switchTo(c.id, .critical(.critical)))
        XCTAssertEqual(decide(snapshot([a, c], hold: hold(a, for: -60))), .switchTo(c.id, .critical(.critical)))
    }

    func testHoldOnAnotherAccountIsIgnored() {
        let a = account("a", five: 70, seven: 60, active: true)
        let b = account("b", five: 0, seven: 10)
        let c = critical(account("c", five: 0, seven: 30), .high)
        XCTAssertEqual(decide(snapshot([a, b, c], hold: hold(b))), .switchTo(c.id, .critical(.high)))
    }

    func testThresholdStillFiresWhileHeld() {
        let a = account("a", five: 96, seven: 60, active: true)
        let b = account("b", five: 0, seven: 10)
        XCTAssertEqual(decide(snapshot([a, b], hold: hold(a))), .switchTo(b.id, .threshold(tier: 1)))
    }

    func testHomeResetStillFiresWhileHeld() {
        let a = account("a", five: 40, seven: 60, active: true)
        let home = account("home", five: 0, seven: 10)
        let s = snapshot([a, home], hold: hold(a), priority: AutoSwitchPriority(accountId: home.id, baseline: nil))
        XCTAssertEqual(decide(s), .switchTo(home.id, .priorityReset))
    }

    func testThresholdTiersStillRunWhenNoCriticalTarget() {
        let active = account("a", five: 96, seven: 10, active: true)
        let other = account("b", five: 0, seven: 10)
        XCTAssertEqual(decide(snapshot([active, other])), .switchTo(other.id, .threshold(tier: 1)))
    }

    // MARK: Near reset

    private let minute: TimeInterval = 60

    /// Claude Code's account at `five`, its 5h window resetting in `left` seconds, with one
    /// usage log row per `(seconds ago, utilization)` in that window.
    private func nearReset(five: Double, seven: Double = 10, left: TimeInterval,
                           log: [(TimeInterval, Double)]) -> AutoSwitchAccount {
        let resetsAt = now.addingTimeInterval(left)
        var a = account("a", five: five, seven: seven, fiveResets: resetsAt, active: true)
        a.fiveHourLog = log.enumerated().map { i, row in
            UsageLogEntry(id: Int64(i), accountId: a.id, window: .fiveHour, resetsAt: resetsAt,
                          recordedAt: now.addingTimeInterval(-row.0), utilization: row.1, isLimited: false)
        }
        return a
    }

    private func home(_ a: AutoSwitchAccount) -> AutoSwitchPriority {
        AutoSwitchPriority(accountId: a.id, baseline: a.usage?.fiveHour.resetsAt)
    }

    /// The user's example: 5 minutes left at 95%, 4% used in the 6 minutes before.
    func testHomeWaitsForResetWhenThePaceFits() {
        let a = nearReset(five: 95, left: 5 * minute, log: [(6 * minute, 91), (0, 95)])
        let b = account("b", five: 0, seven: 10)
        XCTAssertEqual(decide(snapshot([a, b], priority: home(a))), .stay(.nearReset))
    }

    func testHomeSwitchesWhenThePaceWouldHitTheLimit() {
        let a = nearReset(five: 95, left: 5 * minute, log: [(6 * minute, 90), (0, 95)])
        let b = account("b", five: 0, seven: 10)
        XCTAssertEqual(decide(snapshot([a, b], priority: home(a))), .switchTo(b.id, .threshold(tier: 1)))
    }

    func testHomeSwitchesWhenTheResetIsMoreThanFiveMinutesAway() {
        let a = nearReset(five: 95, left: 5 * minute + 1, log: [(7 * minute, 95), (0, 95)])
        let b = account("b", five: 0, seven: 10)
        XCTAssertEqual(decide(snapshot([a, b], priority: home(a))), .switchTo(b.id, .threshold(tier: 1)))
    }

    /// N+1 minutes back from now, not a fixed 6: with 2 minutes left the row 3 minutes back counts.
    func testLookbackIsMinutesLeftPlusOne() {
        let fits = nearReset(five: 95, left: 2 * minute, log: [(10 * minute, 80), (3 * minute, 91), (0, 95)])
        let b = account("b", five: 0, seven: 10)
        XCTAssertEqual(decide(snapshot([fits, b], priority: home(fits))), .stay(.nearReset))
        let tooFast = nearReset(five: 95, left: 2 * minute, log: [(10 * minute, 85), (2.5 * minute, 94), (0, 95)])
        XCTAssertEqual(decide(snapshot([tooFast, b], priority: home(tooFast))), .switchTo(b.id, .threshold(tier: 1)),
                       "the newest row at or before the cutoff is 10 minutes back: 10% used")
    }

    func testHomeSwitchesWithoutALogRowBeforeTheCutoff() {
        let none = nearReset(five: 95, left: 5 * minute, log: [])
        let tooRecent = nearReset(five: 95, left: 5 * minute, log: [(3 * minute, 95), (0, 95)])
        let b = account("b", five: 0, seven: 10)
        XCTAssertEqual(decide(snapshot([none, b], priority: home(none))), .switchTo(b.id, .threshold(tier: 1)))
        XCTAssertEqual(decide(snapshot([tooRecent, b], priority: home(tooRecent))), .switchTo(b.id, .threshold(tier: 1)))
    }

    func testLogRowFromAnotherWindowDoesNotCount() {
        var a = nearReset(five: 95, left: 5 * minute, log: [])
        a.fiveHourLog = [UsageLogEntry(id: 1, accountId: a.id, window: .fiveHour,
                                       resetsAt: now.addingTimeInterval(-3 * 3600),
                                       recordedAt: now.addingTimeInterval(-6 * minute), utilization: 95, isLimited: false)]
        let b = account("b", five: 0, seven: 10)
        XCTAssertEqual(decide(snapshot([a, b], priority: home(a))), .switchTo(b.id, .threshold(tier: 1)))
    }

    func testHomeWaitsDespiteANormalCriticalTarget() {
        let a = nearReset(five: 95, left: 5 * minute, log: [(6 * minute, 93), (0, 95)])
        let c = critical(account("c", five: 0, seven: 30), .critical)
        XCTAssertEqual(decide(snapshot([a, c], priority: home(a))), .stay(.nearReset))
    }

    /// Rule 1 normally takes a high critical target first; under a hold it reaches the thresholds.
    func testHeldHomeDoesNotWaitWhenAHighCriticalTargetExists() {
        let a = nearReset(five: 95, left: 5 * minute, log: [(6 * minute, 93), (0, 95)])
        let c = critical(account("c", five: 0, seven: 30), .high)
        XCTAssertEqual(decide(snapshot([a, c], hold: hold(a), priority: home(a))), .switchTo(c.id, .threshold(tier: 1)))
        XCTAssertEqual(decide(snapshot([a, c], priority: home(a))), .switchTo(c.id, .critical(.high)))
    }

    func testMostCriticalAccountWaitsForReset() {
        let a = critical(nearReset(five: 95, left: 5 * minute, log: [(6 * minute, 93), (0, 95)]), .critical, waste: 20)
        let c = critical(account("c", five: 0, seven: 30), .critical, waste: 10)
        XCTAssertEqual(decide(snapshot([a, c], hold: hold(a))), .stay(.nearReset))
    }

    func testCriticalAccountSwitchesWhenAnotherIsMoreCritical() {
        let a = critical(nearReset(five: 95, left: 5 * minute, log: [(6 * minute, 93), (0, 95)]), .critical, waste: 5)
        let c = critical(account("c", five: 0, seven: 30), .critical, waste: 10)
        XCTAssertEqual(decide(snapshot([a, c], hold: hold(a))), .switchTo(c.id, .threshold(tier: 1)))
    }

    func testOrdinaryAccountStillSwitchesNearReset() {
        let a = nearReset(five: 95, left: 5 * minute, log: [(6 * minute, 95), (0, 95)])
        let b = account("b", five: 0, seven: 10)
        XCTAssertEqual(decide(snapshot([a, b])), .switchTo(b.id, .threshold(tier: 1)))
    }

    func testSevenDayThresholdStillSwitchesNearFiveHourReset() {
        let a = nearReset(five: 95, seven: 99, left: 5 * minute, log: [(6 * minute, 95), (0, 95)])
        let b = account("b", five: 0, seven: 10)
        XCTAssertEqual(decide(snapshot([a, b], priority: home(a))), .switchTo(b.id, .threshold(tier: 1)))
    }

    // MARK: Replacement when the active account is removed from a profile

    private func replacementTarget(_ removed: AutoSwitchAccount, _ accounts: [AutoSwitchAccount],
                                   excluded: Set<UUID> = [], busy: Set<UUID> = []) -> ReplacementTarget? {
        AutoSwitchPlanner.replacementTarget(replacing: removed.id, in: [removed] + accounts,
                                            excluded: excluded, busyElsewhere: busy, now: now)
    }

    private func replacement(_ removed: AutoSwitchAccount, _ accounts: [AutoSwitchAccount],
                             excluded: Set<UUID> = [], busy: Set<UUID> = []) -> UUID? {
        replacementTarget(removed, accounts, excluded: excluded, busy: busy)?.id
    }

    func testReplacementPicksTheBestTier() {
        let removed = account("a", five: 10, seven: 10, active: true)
        let tier3 = account("b", five: 10, seven: 99.5)
        let tier2 = account("c", five: 92, seven: 10)
        let tier1 = account("d", five: 10, seven: 10)
        XCTAssertEqual(replacement(removed, [tier3, tier2, tier1]), tier1.id)
        XCTAssertEqual(replacement(removed, [tier3, tier2]), tier2.id)
        XCTAssertEqual(replacement(removed, [tier3]), tier3.id)
    }

    func testReplacementSkipsExcludedAccounts() {
        let removed = account("a", five: 10, seven: 10, active: true)
        let b = account("b", five: 0, seven: 5)
        let c = account("c", five: 50, seven: 50)
        XCTAssertEqual(replacement(removed, [b, c], excluded: [b.id]), c.id)
        XCTAssertNil(replacement(removed, [b, c], excluded: [b.id, c.id]))
    }

    func testReplacementSkipsAccountsThatAreNotReady() {
        let removed = account("a", five: 10, seven: 10, active: true)
        let notCaptured = account("b", five: 0, seven: 5, availability: .notCaptured)
        let expired = account("c", five: 0, seven: 5, availability: .loginExpired)
        let unknown = account("d", five: 0, seven: 5, availability: nil)
        let ready = account("e", five: 60, seven: 60)
        XCTAssertEqual(replacement(removed, [notCaptured, expired, unknown, ready]), ready.id)
        XCTAssertNil(replacement(removed, [notCaptured, expired, unknown]))
    }

    func testReplacementNeverReturnsTheRemovedAccount() {
        // Even if the list marks it as an ordinary ready account, and it is the healthiest.
        let removed = account("a", five: 0, seven: 0, availability: .ready)
        let other = account("b", five: 80, seven: 80)
        XCTAssertEqual(replacement(removed, [other]), other.id)
        XCTAssertNil(replacement(removed, []))
    }

    func testReplacementPrefersIdleOverBusyInTheSameTier() {
        let removed = account("a", five: 10, seven: 10, active: true)
        let busyOne = account("b", five: 0, seven: 5)
        let idleOne = account("c", five: 40, seven: 40)
        XCTAssertEqual(replacement(removed, [busyOne, idleOne], busy: [busyOne.id]), idleOne.id)
    }

    func testReplacementHealthierTierBeatsIdle() {
        let removed = account("a", five: 10, seven: 10, active: true)
        let busyTier1 = account("b", five: 0, seven: 5)
        let idleTier2 = account("c", five: 92, seven: 10)
        XCTAssertEqual(replacement(removed, [busyTier1, idleTier2], busy: [busyTier1.id]), busyTier1.id)
        XCTAssertEqual(replacement(removed, [busyTier1], busy: [busyTier1.id]), busyTier1.id,
                       "a busy account is still the answer when nothing else exists")
    }

    func testReplacementIsDeterministicWithinTierOne() {
        let removed = account("a", five: 10, seven: 10, active: true)
        let first = account("b", five: 10, seven: 10)
        let second = account("c", five: 10, seven: 10)
        XCTAssertEqual(replacement(removed, [first, second]), first.id)
        XCTAssertEqual(replacement(removed, [second, first]), second.id, "first of the group, in list order")
    }

    func testReplacementIsNilWhenNoMemberIsReadyAndUsable() {
        let removed = account("a", five: 10, seven: 10, active: true)
        let unusable = account("d", five: 0, seven: 0, usable: false)
        let notReady = account("e", five: 100, seven: 10, availability: .notCaptured)
        let excludedFull = account("f", five: 100, seven: 10)
        XCTAssertNil(replacement(removed, [unusable, notReady, excludedFull], excluded: [excludedFull.id]))
    }

    func testReplacementOfACandidateIsNotMarkedUsedUp() {
        let removed = account("a", five: 10, seven: 10, active: true)
        let b = account("b", five: 10, seven: 10)
        XCTAssertEqual(replacementTarget(removed, [b]), ReplacementTarget(id: b.id, isUsedUp: false, resetsAt: nil))
    }

    // MARK: Used-up fallback (no candidate: every other ready member is at 100% or stale)

    private func at(_ hours: Double) -> Date { now.addingTimeInterval(hours * 3600) }

    func testFallbackPicksTheSoonestResettingUsedUpAccount() {
        let removed = account("a", five: 10, seven: 10, active: true)
        let late = account("b", five: 100, seven: 20, fiveResets: at(4))
        let soon = account("c", five: 100, seven: 20, fiveResets: at(1))
        XCTAssertEqual(replacementTarget(removed, [late, soon]),
                       ReplacementTarget(id: soon.id, isUsedUp: true, resetsAt: at(1)))
    }

    func testFallbackUsesTheLatestResetAmongWindowsAtOneHundred() {
        let removed = account("a", five: 10, seven: 10, active: true)
        // Both windows full: blocked until the later one, the week (day 3). The other is blocked
        // only by its 5h window (2 h) although its 7d reset (day 6) is later but not at 100%.
        let bothFull = account("b", five: 100, seven: 100, fiveResets: at(1), sevenResets: at(72))
        let fiveOnly = account("c", five: 100, seven: 40, fiveResets: at(2), sevenResets: at(144))
        XCTAssertEqual(replacementTarget(removed, [bothFull, fiveOnly]),
                       ReplacementTarget(id: fiveOnly.id, isUsedUp: true, resetsAt: at(2)))
    }

    func testFallbackTreatsAnUnknownResetAsSoonest() {
        let removed = account("a", five: 10, seven: 10, active: true)
        let dated = account("b", five: 100, seven: 20, fiveResets: at(1))
        let unknown = account("c", five: 100, seven: 20, fiveResets: nil)
        XCTAssertEqual(replacementTarget(removed, [dated, unknown]),
                       ReplacementTarget(id: unknown.id, isUsedUp: true, resetsAt: nil))
    }

    func testFallbackIgnoresAnUnknownResetOfAWindowWhenTheOtherIsDated() {
        let removed = account("a", five: 10, seven: 10, active: true)
        let mixed = account("b", five: 100, seven: 100, fiveResets: nil, sevenResets: at(5))
        XCTAssertEqual(replacementTarget(removed, [mixed]),
                       ReplacementTarget(id: mixed.id, isUsedUp: true, resetsAt: at(5)))
    }

    func testFallbackBreaksResetTiesByLowerSevenDayThenListOrder() {
        let removed = account("a", five: 10, seven: 10, active: true)
        let higherWeek = account("b", five: 100, seven: 60, fiveResets: at(1))
        let lowerWeek = account("c", five: 100, seven: 30, fiveResets: at(1))
        XCTAssertEqual(replacement(removed, [higherWeek, lowerWeek]), lowerWeek.id)
        let first = account("d", five: 100, seven: 30, fiveResets: at(1))
        let second = account("e", five: 100, seven: 30, fiveResets: at(1))
        XCTAssertEqual(replacement(removed, [first, second]), first.id)
        XCTAssertEqual(replacement(removed, [second, first]), second.id)
    }

    func testFallbackCoversStaleAndUnknownUsage() {
        let removed = account("a", five: 10, seven: 10, active: true)
        var stale = account("b", five: 20, seven: 20)
        stale.isFresh = false
        let noUsage = account("c", five: 0, seven: 0, hasUsage: false)
        // Both have an unknown reset (soonest); no usage reads as 7d 100, so the stale one wins the tie.
        XCTAssertEqual(replacementTarget(removed, [noUsage, stale]),
                       ReplacementTarget(id: stale.id, isUsedUp: true, resetsAt: nil))
        XCTAssertEqual(replacementTarget(removed, [noUsage]),
                       ReplacementTarget(id: noUsage.id, isUsedUp: true, resetsAt: nil))
    }

    func testFallbackSkipsExcludedNotReadyAndUnusableAccounts() {
        let removed = account("a", five: 10, seven: 10, active: true)
        let excluded = account("b", five: 100, seven: 20, fiveResets: at(1))
        let notReady = account("c", five: 100, seven: 20, fiveResets: at(1), availability: .loginExpired)
        let unusable = account("d", five: 100, seven: 20, fiveResets: at(1), usable: false)
        let ok = account("e", five: 100, seven: 20, fiveResets: at(9))
        XCTAssertEqual(replacement(removed, [excluded, notReady, unusable, ok], excluded: [excluded.id]), ok.id)
    }

    func testACandidateAlwaysBeatsTheFallback() {
        let removed = account("a", five: 10, seven: 10, active: true)
        let usedUp = account("b", five: 100, seven: 20, fiveResets: at(0.1))
        let candidate = account("c", five: 99, seven: 99)
        XCTAssertEqual(replacementTarget(removed, [usedUp, candidate]),
                       ReplacementTarget(id: candidate.id, isUsedUp: false, resetsAt: nil))
    }

    func testFallbackNeverReturnsTheRemovedAccount() {
        let removed = account("a", five: 100, seven: 100, fiveResets: at(1), availability: .ready)
        XCTAssertNil(replacement(removed, []))
    }
}
