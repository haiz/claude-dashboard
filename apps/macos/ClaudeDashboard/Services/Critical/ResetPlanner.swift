import Foundation

/// What to do with an account's free Full reset.
enum ResetAdvice: Equatable {
    /// The week resets by itself on this date, before the reset expires: press it after that.
    case keep(until: Date)
    /// Burn the 7d quota first; press at 100%, or by this date. nil: only at 100%, because the week
    /// resets before the reset expires, so a late press is better kept for after that.
    case burnFirst(by: Date?)
    /// Press now; it is worth nothing after this date.
    case useNow(before: Date)

    var isUseNow: Bool {
        if case .useNow = self { return true }
        return false
    }
}

/// When the 7d quota an account has now should be burnt by. nil: the week has not started.
struct ResetPlan: Equatable {
    let deadline: Date?
    let advice: ResetAdvice?

    /// No free reset to plan for: the weekly reset is the deadline.
    static func week(_ resetsAt: Date?) -> ResetPlan { ResetPlan(deadline: resetsAt, advice: nil) }

    /// The deadline comes from the free reset, not from the weekly one.
    var isDueByReset: Bool {
        switch advice {
        case .burnFirst?, .useNow?: return true
        case .keep?, nil: return false
        }
    }
}

/// Plans an account's free Full reset. Pressing one sets 5h and 7d to 0 but keeps the weekly reset
/// time, so what was burnt before the press comes back and must be burnt again before the week ends.
/// Pure; rules in `contract/README.md` "Reset plan", cases in `contract/cases/reset-plan.json`.
/// The app never presses a reset.
///
///     let plan = ResetPlanner.plan(usage, params: settings.parameters(x: 15.4), now: Date())
///     plan.deadline   // feeds CriticalPlanner.assess and AutoSwitchPlanner.score
///     plan.advice     // .burnFirst(by: Dec 25, 12:59)
enum ResetPlanner {
    /// Usable hours kept before the expiry so the user has time to press.
    static let lastCallHours = 2.0
    /// A deadline already past becomes this far ahead, so it reads as urgent rather than over.
    static let minimumLead: TimeInterval = 60

    static func plan(_ usage: UsageData?, params: CriticalParameters, now: Date) -> ResetPlan {
        let week = usage?.sevenDay.resetsAt
        guard let usage, params.x > 0, week.map({ $0 > now }) ?? true,
              let full = LimitResets.summarize(usage.resetGrants, now: now).full, full.urgent else { return .week(week) }
        let used = usage.sevenDay.utilization
        let expiry = full.expiresAt
        /// The 7d points one account can burn between two dates, using every 5h window fully.
        func capacity(_ from: Date, _ to: Date) -> Double {
            CriticalPlanner.activeHours(from: from, to: to, quiet: params.quiet) / CriticalPlanner.windowHours * params.x
        }
        func latestStart(before end: Date, _ hours: Double) -> Date {
            CriticalPlanner.latestStart(before: end, activeHours: hours, quiet: params.quiet)
        }
        func upcoming(_ date: Date) -> Date { max(date, now + minimumLead) }
        let fullWeekHours = 100 / params.x * CriticalPlanner.windowHours

        if let week, week < expiry {
            let gainAfter = min(100, capacity(week, expiry))
            let gainBefore = max(0, capacity(now, week) - (100 - used))
            if gainAfter >= gainBefore { return ResetPlan(deadline: week, advice: .keep(until: week)) }
            return ResetPlan(deadline: upcoming(latestStart(before: week, fullWeekHours)),
                             advice: used >= CriticalPlanner.sevenDayLimit ? .useNow(before: week) : .burnFirst(by: nil))
        }

        let lastCall = latestStart(before: expiry, lastCallHours)
        let deadline = week.map { min(lastCall, latestStart(before: $0, fullWeekHours)) } ?? lastCall
        let isDue = used >= CriticalPlanner.sevenDayLimit || (now >= lastCall && used > 0)
        return ResetPlan(deadline: upcoming(deadline),
                         advice: isDue ? .useNow(before: expiry) : .burnFirst(by: now >= lastCall ? expiry : lastCall))
    }
}
