import Foundation

/// Display copy for `ResetAdvice`: the account page's line, and the end of the 7d badge's tooltip.
///
///     ResetAdviceText.text(.burnFirst(by: d), now: now, calendar: .current, locale: .current)
///     // "Burn 7d first. Use it at 100%, or by Dec 25, 12:59."
enum ResetAdviceText {
    static func text(_ advice: ResetAdvice, now: Date, calendar: Calendar, locale: Locale) -> String {
        func shown(_ date: Date) -> String {
            LimitResetsText.expiryDate(date, now: now, calendar: calendar, locale: locale)
        }
        switch advice {
        case .keep(let week): return "Keep it for now: the week resets by itself on \(shown(week))."
        case .burnFirst(let by?): return "Burn 7d first. Use it at 100%, or by \(shown(by))."
        case .burnFirst(nil): return "Burn 7d first. Use it at 100%."
        case .useNow(let before): return "Use it now, before \(shown(before))."
        }
    }
}
