import Foundation
import SwiftUI

@MainActor
final class AccountDetailViewModel: ObservableObject {
    let accountId: UUID
    private let logStore: UsageLogStore

    @Published var selectedWindow: UsageWindow = .fiveHour
    @Published var logs: [UsageLogEntry] = []
    @Published var resetCycles: [ResetCycle] = []
    @Published var selectedCycle: ResetCycle?
    /// The last order to the chart to move its window: a picked cycle's range, or back to the preset.
    @Published private(set) var rangeRequest: ChartRangeRequest?
    @Published var fiveHourResetMarkers: [Date] = []
    @Published var visibleRange: ClosedRange<Date> = {
        let now = Date()
        return now.addingTimeInterval(-86400)...now
    }()

    init(accountId: UUID, logStore: UsageLogStore, preselectedWindow: UsageWindow = .fiveHour) {
        self.accountId = accountId
        self.logStore = logStore
        self.selectedWindow = preselectedWindow
    }

    func loadData(keepRange: Bool = false) async {
        let cycles = await logStore.resetCycles(accountId: accountId, window: selectedWindow)
        resetCycles = cycles
        // The newest cycle still grows and its reset time moves: it is known by its first sample.
        if let picked = selectedCycle,
           let current = cycles.first(where: { $0.firstRecordedAt == picked.firstRecordedAt }) {
            selectedCycle = current
        }

        if let cycle = selectedCycle {
            let cycleLogs = await logStore.logs(
                accountId: accountId, window: selectedWindow,
                from: cycle.firstRecordedAt.addingTimeInterval(-1),
                to: cycle.resetsAt
            )
            logs = cycleLogs.withResetTransitions()
        } else {
            if !keepRange {
                // Refresh range to current time so we always include the latest data
                let duration = visibleRange.upperBound.timeIntervalSince(visibleRange.lowerBound)
                let now = Date()
                visibleRange = now.addingTimeInterval(-duration)...now
            }

            let allLogs = await logStore.logs(
                accountId: accountId, window: selectedWindow,
                from: visibleRange.lowerBound, to: visibleRange.upperBound
            )
            let bufferBefore = await logStore.logsBefore(accountId: accountId, window: selectedWindow, before: visibleRange.lowerBound, limit: 2)
            let bufferAfter = await logStore.logsAfter(accountId: accountId, window: selectedWindow, after: visibleRange.upperBound, limit: 2)
            logs = (bufferBefore + allLogs + bufferAfter).withResetTransitions()
        }

        if selectedWindow == .sevenDay {
            let fiveHourCycles = await logStore.resetCycles(accountId: accountId, window: .fiveHour)
            fiveHourResetMarkers = fiveHourCycles
                .map { $0.resetsAt }
                .filter { visibleRange.contains($0) }
                .sorted()
        } else {
            fiveHourResetMarkers = []
        }
    }

    func updateRange(_ range: ClosedRange<Date>) {
        visibleRange = range
        Task { await loadData(keepRange: true) }
    }

    func selectWindow(_ window: UsageWindow) {
        selectedWindow = window
        selectedCycle = nil
        Task { await loadData(keepRange: true) }
    }

    /// Shows one cycle and moves the chart to it; nil shows them all, back on the last preset.
    func selectCycle(_ cycle: ResetCycle?) {
        selectedCycle = cycle
        rangeRequest = ChartRangeRequest(range: cycle?.chartRange)
        Task { await loadData(keepRange: true) }
    }
}
