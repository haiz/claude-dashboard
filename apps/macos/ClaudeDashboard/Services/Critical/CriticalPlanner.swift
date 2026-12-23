import Foundation

/// Daily hours not counted as usable time, as whole hours in `timeZone`. A start after the
/// end crosses midnight (22 to 6).
struct QuietHours: Equatable {
    let startHour: Int
    let endHour: Int
    let timeZone: TimeZone
}

enum CriticalLevel: Equatable {
    case none, critical, high

    var label: String {
        switch self {
        case .none: return "not critical"
        case .critical: return "critical"
        case .high: return "high critical"
        }
    }
}

/// `waste`: the 7d percent still unused at the deadline under the level's own pace.
struct CriticalAssessment: Equatable {
    let level: CriticalLevel
    let waste: Double
    static let none = CriticalAssessment(level: .none, waste: 0)
}

struct CriticalParameters: Equatable {
    let x: Double
    let pace: Double
    let highPace: Double
    let quiet: QuietHours?
}

struct CriticalBadge: Equatable {
    let level: CriticalLevel
    let help: String
}

/// Whether an account's 7d quota will go unused. Pure; spec
/// `docs/superpowers/specs/2026-10-16-critical-accounts-design.md`, "Assessment".
///
///     let params = settings.parameters(x: 16.3)
///     let plan = ResetPlanner.plan(usage, params: params, now: Date())
///     let a = CriticalPlanner.assess(usage, deadline: plan.deadline, params: params, now: Date())
///     a.level   // .critical
enum CriticalPlanner {
    static let windowHours = 5.0
    /// A week at or above this has nothing meaningful left; matches auto switch's 7d tier limit.
    static let sevenDayLimit = 99.0

    /// Hours in `[from, to)` outside the quiet hours.
    static func activeHours(from start: Date, to end: Date, quiet: QuietHours?) -> Double {
        guard end > start else { return 0 }
        var seconds = end.timeIntervalSince(start)
        guard let quiet, quiet.startHour != quiet.endHour else { return seconds / 3600 }
        let cal = calendar(for: quiet)
        // Start a day early: a block that began yesterday evening may still run.
        var day = cal.date(byAdding: .day, value: -1, to: cal.startOfDay(for: start))!
        while day < end {
            let block = quietBlock(startingOn: day, quiet, cal)
            let overlap = min(block.end, end).timeIntervalSince(max(block.start, start))
            if overlap > 0 { seconds -= overlap }
            day = cal.date(byAdding: .day, value: 1, to: day)!
        }
        return max(seconds, 0) / 3600
    }

    /// The latest time that still has `hours` usable hours before `end`: the inverse of `activeHours`.
    ///
    ///     // Quiet 00:00 to 07:00: 6 usable hours before 12:00 start at 23:00 the evening before.
    static func latestStart(before end: Date, activeHours hours: Double, quiet: QuietHours?) -> Date {
        var left = max(hours, 0) * 3600
        guard left > 0, let quiet, quiet.startHour != quiet.endHour else { return end - left }
        let cal = calendar(for: quiet)
        var cursor = end
        var day = cal.startOfDay(for: end)
        // Walk back one quiet block at a time. Every day has usable time, so this ends.
        while true {
            let block = quietBlock(startingOn: day, quiet, cal)
            let usable = cursor.timeIntervalSince(block.end)
            if usable >= left { return cursor - left }
            if usable > 0 { left -= usable }
            cursor = min(cursor, block.start)
            day = cal.date(byAdding: .day, value: -1, to: day)!
        }
    }

    private static func calendar(for quiet: QuietHours) -> Calendar {
        var cal = Calendar(identifier: .gregorian)
        cal.timeZone = quiet.timeZone
        return cal
    }

    /// The quiet block that starts on `day` (midnight in `cal`); it may end the next day.
    private static func quietBlock(startingOn day: Date, _ quiet: QuietHours, _ cal: Calendar) -> (start: Date, end: Date) {
        let endDay = quiet.endHour > quiet.startHour ? day : cal.date(byAdding: .day, value: 1, to: day)!
        return (cal.date(bySettingHour: quiet.startHour, minute: 0, second: 0, of: day)!,
                cal.date(bySettingHour: quiet.endHour, minute: 0, second: 0, of: endDay)!)
    }

    /// 7d at the deadline if each 5h window from now uses `pace`% of its limit.
    static func projected(sevenDay: Double, activeHours: Double, pace: Double, x: Double) -> Double {
        sevenDay + activeHours / windowHours * pace / 100 * x
    }

    /// `deadline`: when the 7d quota left now should be burnt by (`ResetPlan.deadline`), the weekly
    /// reset unless a free reset has to be used first. No default: passing the wrong one is silent.
    static func assess(_ usage: UsageData?, deadline: Date?, params: CriticalParameters, now: Date) -> CriticalAssessment {
        guard let usage, let deadline, deadline > now, params.x > 0,
              usage.sevenDay.utilization < sevenDayLimit else { return .none }
        let seven = usage.sevenDay.utilization
        let high = projected(sevenDay: seven, activeHours: activeHours(from: now, to: deadline, quiet: nil),
                             pace: params.highPace, x: params.x)
        if high <= 100 { return CriticalAssessment(level: .high, waste: 100 - high) }
        let normal = projected(sevenDay: seven, activeHours: activeHours(from: now, to: deadline, quiet: params.quiet),
                               pace: params.pace, x: params.x)
        if normal <= 100 { return CriticalAssessment(level: .critical, waste: 100 - normal) }
        return .none
    }

    static func badge(for assessment: CriticalAssessment, params: CriticalParameters, plan: ResetPlan) -> CriticalBadge? {
        let when = plan.isDueByReset ? "before its free reset should be used" : "by its reset"
        let reach = Int((100 - assessment.waste).rounded())
        let unused = Int(assessment.waste.rounded())
        switch assessment.level {
        case .none:
            return nil
        case .high:
            return CriticalBadge(level: .high, help: "High critical: at \(Int(params.highPace))% of 5h per window around the clock, 7d reaches \(reach)% \(when) (\(unused)% unused)")
        case .critical:
            let quiet = params.quiet.map { String(format: " outside quiet hours (%02d:00 to %02d:00)", $0.startHour, $0.endHour) } ?? " around the clock"
            return CriticalBadge(level: .critical, help: "Critical: at \(Int(params.pace))% of 5h per window\(quiet), 7d reaches \(reach)% \(when) (\(unused)% unused)")
        }
    }
}
