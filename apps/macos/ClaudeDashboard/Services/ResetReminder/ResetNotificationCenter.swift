import Foundation
import UserNotifications

/// Posts `ResetReminder` items as macOS notifications. Clicking one calls `openUsagePage` with its
/// account. Permission is asked when the first one is posted, never at launch; if it is denied
/// nothing is posted, and the card's badge and the account page still say it.
///
///     let center = ResetNotificationCenter(openUsagePage: { id in ... })   // keep it: the system's reference is weak
///     center.send(item)
@MainActor
final class ResetNotificationCenter: NSObject, UNUserNotificationCenterDelegate {
    private nonisolated static let accountIdKey = "accountId"
    private let openUsagePage: (UUID) -> Void
    private let center = UNUserNotificationCenter.current()

    init(openUsagePage: @escaping (UUID) -> Void) {
        self.openUsagePage = openUsagePage
        super.init()
        center.delegate = self
    }

    func send(_ item: ResetReminder.Item) {
        let content = UNMutableNotificationContent()
        content.title = "Use the free reset on \(item.name)"
        let before = LimitResetsText.expiryDate(item.before, now: Date(), calendar: .current, locale: .current)
        content.body = "Use it before \(before). Click to open the usage page."
        content.sound = .default
        content.userInfo = [Self.accountIdKey: item.accountId.uuidString]
        let request = UNNotificationRequest(identifier: Self.identifier(item.accountId), content: content, trigger: nil)
        Task {
            do {
                guard try await center.requestAuthorization(options: [.alert, .sound]) else { return }
                try await center.add(request)
            } catch {
                NSLog("Free reset notification not posted: %@", error.localizedDescription)
            }
        }
    }

    func withdraw(_ accountId: UUID) {
        center.removeDeliveredNotifications(withIdentifiers: [Self.identifier(accountId)])
    }

    private static func identifier(_ accountId: UUID) -> String { "free-reset-\(accountId.uuidString)" }

    /// Without this, nothing shows while the app's own window is in front.
    nonisolated func userNotificationCenter(_ center: UNUserNotificationCenter, willPresent notification: UNNotification,
                                            withCompletionHandler completionHandler: @escaping (UNNotificationPresentationOptions) -> Void) {
        completionHandler([.banner, .list, .sound])
    }

    nonisolated func userNotificationCenter(_ center: UNUserNotificationCenter, didReceive response: UNNotificationResponse,
                                            withCompletionHandler completionHandler: @escaping () -> Void) {
        let isClick = response.actionIdentifier == UNNotificationDefaultActionIdentifier
        let id = (response.notification.request.content.userInfo[Self.accountIdKey] as? String).flatMap(UUID.init(uuidString:))
        Task { @MainActor in
            if isClick, let id { self.openUsagePage(id) }
            completionHandler()
        }
    }
}
