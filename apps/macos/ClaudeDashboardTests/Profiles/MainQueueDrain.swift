import Foundation

/// `DashboardViewModel` subscribes to `accountStore.$accounts` with `.receive(on: DispatchQueue.main)`,
/// so its first `syncStates` runs one main-queue hop after init. `drainMainQueue()` resumes from a
/// block enqueued on the same serial queue, so it returns only after every block queued before it
/// (that hop included) has run. No wall-clock wait.
///
///     vm = DashboardViewModel(...)
///     await drainMainQueue()
///     vm.accountStates = [...]   // the store's re-sort can no longer overwrite this
func drainMainQueue() async {
    await withCheckedContinuation { continuation in
        DispatchQueue.main.async { continuation.resume() }
    }
}
