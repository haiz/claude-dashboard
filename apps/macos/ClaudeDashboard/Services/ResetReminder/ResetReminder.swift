import Foundation

/// Tells the user, once, that it is time to press an account's free Full reset
/// (`ResetAdvice.useNow`), and takes it back once that is no longer true: the reset was pressed, or
/// it is better kept now. In memory only, so an app restart announces a due reset again.
/// How it is delivered is the caller's closures, so tests never post a notification.
///
///     let reminder = ResetReminder(send: { center.send($0) }, withdraw: { center.withdraw($0) })
///     reminder.update(due: [.init(accountId: id, name: "a@x.com", before: expiry)], notDue: [other])
@MainActor
final class ResetReminder {
    struct Item: Equatable {
        let accountId: UUID
        let name: String
        /// The reset is worth nothing after this date.
        let before: Date
    }

    private let send: (Item) -> Void
    private let withdraw: (UUID) -> Void
    /// Keyed by account alone: the weekly `resets_at` drifts by about a second between fetches.
    private var announced: Set<UUID> = []

    init(send: @escaping (Item) -> Void, withdraw: @escaping (UUID) -> Void) {
        self.send = send
        self.withdraw = withdraw
    }

    /// `due`: every account whose reset should be pressed now. `notDue`: every account known not to
    /// be. An account in neither (its last fetch failed) keeps what it has.
    func update(due: [Item], notDue: [UUID]) {
        for id in notDue where announced.remove(id) != nil { withdraw(id) }
        for item in due where announced.insert(item.accountId).inserted { send(item) }
    }

    /// The shipped reminder posts macOS notifications; under XCTest (the test host is the real app)
    /// it posts nothing.
    static func live(isRunningTests: Bool, openUsagePage: @escaping (UUID) -> Void) -> ResetReminder {
        guard !isRunningTests else { return ResetReminder(send: { _ in }, withdraw: { _ in }) }
        let center = ResetNotificationCenter(openUsagePage: openUsagePage)
        return ResetReminder(send: { center.send($0) }, withdraw: { center.withdraw($0) })
    }
}
