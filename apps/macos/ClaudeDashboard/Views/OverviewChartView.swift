import SwiftUI
import Charts

struct OverviewChartView: View {
    @ObservedObject var viewModel: DashboardViewModel
    /// Observed so a renamed, added or deleted profile redraws the scope menu and the scope.
    @ObservedObject private var profileStore: ProfileStore

    @State private var selectedWindow: UsageWindow = .fiveHour
    @State private var visibleRange: ClosedRange<Date> = TimeRangePreset.fiveHour.range(endingAt: Date())
    @State private var selectedAccounts: Set<UUID> = []
    @State private var logs: [UsageLogEntry] = []
    @State private var loadTask: Task<Void, Never>?
    @State private var speedTask: Task<Void, Never>?
    @State private var isLoading = false
    @State private var hasLoaded = false
    @State private var hoverDate: Date?
    @State private var hoverX: CGFloat = 0
    @State private var chartWidth: CGFloat = 1
    @State private var speedLines: OverviewSpeedLines = .empty
    @AppStorage(AppDefaults.overviewChartModeKey, store: AppDefaults.shared) private var mode = ChartMode.usage.rawValue
    @AppStorage(AppDefaults.overviewSpeedStepKey, store: AppDefaults.shared) private var stepMinutes = SpeedStep.six.rawValue
    /// `OverviewScope.stored`; also written by a profile page's Overview button.
    @AppStorage(AppDefaults.overviewScopeKey, store: AppDefaults.shared) private var scopeRaw = ""

    init(viewModel: DashboardViewModel) {
        self.viewModel = viewModel
        profileStore = viewModel.profileStore
    }

    /// Resolved every render, so a deleted profile falls back to All.
    private var scope: OverviewScope { OverviewScope(stored: scopeRaw, profiles: profileStore.profiles) }

    private var scopedIds: [UUID] {
        scope.accountIds(from: viewModel.accountStates.map(\.id), profiles: profileStore.profiles)
    }

    /// The accounts the pane shows (lines, tooltip, legend, Avg, Total), in `accountStates` order.
    private var scopedStates: [AccountUsageState] {
        let ids = Set(scopedIds)
        return viewModel.accountStates.filter { ids.contains($0.id) }
    }

    /// The chart the pane shows; stored by raw value under `overviewChartModeKey`.
    private enum ChartMode: String, CaseIterable {
        case usage, speed
        var label: String { rawValue.capitalized }
    }

    private var isSpeed: Bool { mode == ChartMode.speed.rawValue }
    /// An unknown stored step falls back to 6 minutes.
    private var speedStep: SpeedStep { SpeedStep(rawValue: stepMinutes) ?? .six }

    private static let lineColors: [Color] = [
        .orange, .cyan, .green, .purple, .pink, .blue, .yellow, .mint, .indigo, .red
    ]

    var body: some View {
        VStack(spacing: 0) {
            PaneHeader(title: "Overview") {
                if isLoading {
                    ProgressView().controlSize(.small)
                }
                Picker("Scope", selection: Binding(get: { scope.stored }, set: { scopeRaw = $0 })) {
                    Text("All accounts").tag("")
                    ForEach(profileStore.profiles) { Text($0.name).tag($0.id.uuidString) }
                }
                .pickerStyle(.menu)
                .labelsHidden()
                .fixedSize()
                .help("Show every account, or one profile's accounts")
                Picker("Chart", selection: $mode) {
                    ForEach(ChartMode.allCases, id: \.self) { Text($0.label).tag($0.rawValue) }
                }
                .pickerStyle(.segmented)
                .labelsHidden()
                .fixedSize()
                .help("Show usage, or the speed of use per time step")
            }

            Divider()

            // Interactive chart
            if scope != .all && scopedIds.isEmpty {
                emptyState("No accounts in this profile")
            } else if logs.isEmpty && !hasLoaded {
                ProgressView()
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else if logs.isEmpty {
                emptyState("No data yet")
            } else {
                InteractiveChartContainer(
                    initialPreset: .fiveHour,
                    dataPoints: logs,
                    chartHeight: 300,
                    liveTick: viewModel.lastLogsUpdatedAt,
                    autoFollowsLiveEdge: true,
                    showsAverageRate: !isSpeed,
                    averageRateProvider: isSpeed ? nil : { range, _ in
                        weightedAverageRate(in: range)
                    },
                    onRangeChanged: { range in
                        visibleRange = range
                        loadLogs(range: range)
                    },
                    chartContent: { range in
                        if isSpeed {
                            OverviewSpeedChart(lines: speedLines, range: range, step: speedStep,
                                               names: accountNames, colors: accountColors)
                        } else {
                            overviewChart(range: range)
                        }
                    },
                    toolbarExtra: {
                        UsageWindowPicker(selection: $selectedWindow)
                            .frame(width: 180)
                        if isSpeed {
                            Picker("Step", selection: $stepMinutes) {
                                ForEach(SpeedStep.allCases) { Text($0.label).tag($0.rawValue) }
                            }
                            .pickerStyle(.segmented)
                            .labelsHidden()
                            .fixedSize()
                            .help("Width of each speed step")
                        }
                    }
                )
            }

            Divider()

            // Legend with toggles
            legendView
        }
        .onAppear { loadLogs() }
        .onDisappear { loadTask?.cancel(); speedTask?.cancel() }
        .onChange(of: selectedWindow) { _ in loadLogs(range: visibleRange) }
        .onChange(of: mode) { _ in rebuildSpeedLines() }
        .onChange(of: stepMinutes) { _ in rebuildSpeedLines() }
        // A new scope, or a member added to or removed from it: show all of its accounts. A Set,
        // so a refresh that only reorders `accountStates` keeps the legend toggles.
        .onChange(of: Set(scopedIds)) { ids in
            selectedAccounts = ids
            if ids.isEmpty {
                // The chart container leaves the tree and comes back at its initial 5h preset.
                visibleRange = TimeRangePreset.fiveHour.range(endingAt: Date())
            }
            // Back from an empty scope: slide that 5h window to now, as the container shows it.
            if logs.isEmpty { loadLogs() } else { loadLogs(range: visibleRange) }
        }
        // While the chart is on screen, InteractiveChartContainer drives the per-refresh
        // reload (advancing the live window as needed). Only bootstrap the empty state here,
        // since the container isn't in the tree until there's data to show.
        .onChange(of: viewModel.lastLogsUpdatedAt) { _ in
            if logs.isEmpty { loadLogs() }
        }
    }

    private func emptyState(_ text: String) -> some View {
        VStack(spacing: 8) {
            Spacer()
            Image(systemName: "chart.line.downtrend.xyaxis")
                .font(.system(size: 36))
                .foregroundStyle(.secondary)
            Text(text)
                .font(.subheadline)
                .foregroundStyle(.secondary)
            Spacer()
        }
        .frame(maxWidth: .infinity)
    }

    // MARK: - Chart

    private func overviewChart(range: ClosedRange<Date>) -> some View {
        ZStack(alignment: hoverX > chartWidth / 2 ? .topLeading : .topTrailing) {
            Chart {
                // Per-account lines
                ForEach(scopedStates.filter { selectedAccounts.contains($0.id) }) { state in
                    let accountLogs = logs.filter { $0.accountId == state.id }
                    ForEach(accountLogs) { log in
                        LineMark(
                            x: .value("Time", log.recordedAt),
                            y: .value("Usage", log.utilization),
                            series: .value("Account", state.account.shownName)
                        )
                        .foregroundStyle(by: .value("Account", state.account.shownName))
                        .lineStyle(StrokeStyle(lineWidth: 1.5))
                        .interpolationMethod(.monotone)
                    }
                }

                // Limit markers
                ForEach(logs.filter { $0.isLimited && selectedAccounts.contains($0.accountId) }) { log in
                    PointMark(
                        x: .value("Time", log.recordedAt),
                        y: .value("Usage", log.utilization)
                    )
                    .foregroundStyle(.red)
                    .annotation(position: .top) {
                        Text("⚠").font(.caption2)
                    }
                }

                ForEach(Self.noonMarkers(in: range), id: \.self) { noon in
                    RuleMark(x: .value("Noon", noon))
                        .foregroundStyle(.secondary.opacity(0.15))
                        .lineStyle(StrokeStyle(lineWidth: 1, dash: [3, 4]))
                }

                // Hover vertical line
                if let hoverDate {
                    RuleMark(x: .value("Hover", hoverDate))
                        .foregroundStyle(.secondary.opacity(0.5))
                        .lineStyle(StrokeStyle(lineWidth: 1, dash: [4, 4]))
                }
            }
            .chartXScale(domain: range.lowerBound...range.upperBound)
            .clipsToPlotArea()
            .chartXAxis {
                let marks = Self.axisMarkDates(for: range)
                AxisMarks(values: marks) { value in
                    AxisGridLine()
                    if let date = value.as(Date.self) {
                        AxisValueLabel {
                            Text(Self.axisLabel(for: date, in: range))
                                .font(.caption2)
                        }
                    }
                }
            }
            .chartForegroundStyleScale(domain: chartColorDomain, range: chartColorRange)
            .chartYScale(domain: 0...105)
            .chartYAxis {
                AxisMarks(values: [0, 25, 50, 75, 100]) { value in
                    AxisGridLine()
                    AxisValueLabel {
                        if let v = value.as(Int.self) { Text("\(v)%") }
                    }
                }
            }
            .chartLegend(.hidden)
            .chartOverlay { proxy in
                GeometryReader { geo in
                    Rectangle().fill(.clear).contentShape(Rectangle())
                        .onContinuousHover { phase in
                            switch phase {
                            case .active(let location):
                                hoverDate = proxy.value(atX: location.x)
                                hoverX = location.x
                                chartWidth = geo.size.width
                            case .ended:
                                hoverDate = nil
                            }
                        }
                }
            }

            // Hover tooltip (auto-flips side based on cursor position)
            if let hoverDate {
                hoverTooltip(for: hoverDate)
                    .padding(8)
                    .allowsHitTesting(false)
            }
        }
    }

    // MARK: - Hover Tooltip

    @ViewBuilder
    private func hoverTooltip(for date: Date) -> some View {
        let visibleStates = scopedStates.filter { selectedAccounts.contains($0.id) }

        VStack(alignment: .leading, spacing: 3) {
            Text(formatHoverTime(date))
                .font(.caption2.bold())
                .foregroundStyle(.secondary)

            ForEach(Array(visibleStates.enumerated()), id: \.element.id) { _, state in
                let accountLogs = logs.filter { $0.accountId == state.id }
                    .sorted { $0.recordedAt < $1.recordedAt }
                let util = interpolate(at: date, in: accountLogs)
                let rate = computeRate(at: date, in: accountLogs)

                HStack(spacing: 4) {
                    Circle()
                        .fill(colorForAccount(state))
                        .frame(width: 6, height: 6)
                    Text(state.account.shownName)
                        .font(.caption2)
                        .lineLimit(1)
                    Spacer(minLength: 8)
                    if let util {
                        Text(String(format: "%.0f%%", util))
                            .font(.caption2.monospacedDigit())
                    }
                    if let rate {
                        Text(String(format: "%+.1f%%/h", rate))
                            .font(.caption2.monospacedDigit())
                            .foregroundStyle(rate > 0 ? .orange : .green)
                    } else {
                        Text("--")
                            .font(.caption2.monospacedDigit())
                            .foregroundStyle(.tertiary)
                    }
                }
            }
        }
        .padding(8)
        .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 6))
        .fixedSize()
    }

    private func formatHoverTime(_ date: Date) -> String {
        let df = DateFormatter()
        df.dateFormat = "d MMM HH:mm"
        return df.string(from: date)
    }

    private func computeRate(at date: Date, in sortedLogs: [UsageLogEntry]) -> Double? {
        guard sortedLogs.count >= 2 else { return nil }

        let before = sortedLogs.last(where: { $0.recordedAt <= date })
        let after = sortedLogs.first(where: { $0.recordedAt > date })

        if let b = before, let a = after {
            let dt = a.recordedAt.timeIntervalSince(b.recordedAt) / 3600
            guard dt > 0.01 else { return nil }
            return (a.utilization - b.utilization) / dt
        }

        // At edges, use nearest two consecutive points
        if before != nil, after == nil, sortedLogs.count >= 2 {
            let b = sortedLogs[sortedLogs.count - 2]
            let a = sortedLogs[sortedLogs.count - 1]
            let dt = a.recordedAt.timeIntervalSince(b.recordedAt) / 3600
            guard dt > 0.01 else { return nil }
            return (a.utilization - b.utilization) / dt
        }

        if before == nil, after != nil, sortedLogs.count >= 2 {
            let b = sortedLogs[0]
            let a = sortedLogs[1]
            let dt = a.recordedAt.timeIntervalSince(b.recordedAt) / 3600
            guard dt > 0.01 else { return nil }
            return (a.utilization - b.utilization) / dt
        }

        return nil
    }

    // MARK: - Colors

    private func colorForAccount(_ state: AccountUsageState) -> Color {
        guard let index = viewModel.accountStates.firstIndex(where: { $0.id == state.id }) else {
            return .blue
        }
        return Self.lineColors[index % Self.lineColors.count]
    }

    private var chartColorDomain: [String] {
        viewModel.accountStates.map { $0.account.shownName }
    }

    private var chartColorRange: [Color] {
        viewModel.accountStates.indices.map { Self.lineColors[$0 % Self.lineColors.count] }
    }

    private var accountNames: [UUID: String] {
        Dictionary(uniqueKeysWithValues: viewModel.accountStates.map { ($0.id, $0.account.shownName) })
    }

    private var accountColors: [UUID: Color] {
        Dictionary(uniqueKeysWithValues: viewModel.accountStates.enumerated().map { index, state in
            (state.id, Self.lineColors[index % Self.lineColors.count])
        })
    }

    // MARK: - Legend

    private var legendView: some View {
        ScrollView {
            VStack(spacing: 4) {
                ForEach(scopedStates) { state in
                    let color = colorForAccount(state)
                    let isSelected = selectedAccounts.contains(state.id)

                    Button {
                        if isSelected {
                            selectedAccounts.remove(state.id)
                        } else {
                            selectedAccounts.insert(state.id)
                        }
                        loadLogs(range: visibleRange)
                    } label: {
                        HStack {
                            Circle()
                                .fill(isSelected ? color : Color.secondary.opacity(0.3))
                                .frame(width: 8, height: 8)
                            Text(state.account.shownName)
                                .font(.caption)
                                .foregroundStyle(isSelected ? .primary : .secondary)
                            if let email = state.account.shownEmail, email != state.account.shownName {
                                Text(email)
                                    .font(.caption2)
                                    .foregroundStyle(.tertiary)
                            }
                            Spacer()
                        }
                        .padding(.horizontal)
                        .padding(.vertical, 4)
                    }
                    .buttonStyle(HoverableRowStyle(selected: isSelected))
                    .help(isSelected ? "Hide this account on the chart" : "Show this account on the chart")
                }
            }
        }
        .frame(maxHeight: .infinity)
    }

    // MARK: - Data Helpers

    /// Plan-weighted mean of each selected account's burn rate over `range`: the sum
    /// of its positive utilization deltas (resets are drops, so they are skipped) per
    /// hour. One pass over `logs`, which are sorted by `recordedAt`.
    private func weightedAverageRate(in range: ClosedRange<Date>) -> Double? {
        let totalHours = range.upperBound.timeIntervalSince(range.lowerBound) / 3600
        guard totalHours > 0.01 else { return nil }

        var lastUtilization: [UUID: Double] = [:]
        var positiveDeltas: [UUID: Double] = [:]
        for log in logs where selectedAccounts.contains(log.accountId) && range.contains(log.recordedAt) {
            if let previous = lastUtilization[log.accountId] {
                positiveDeltas[log.accountId, default: 0] += max(0, log.utilization - previous)
            }
            lastUtilization[log.accountId] = log.utilization
        }

        var weightedSum = 0.0
        var totalWeight = 0.0
        for state in scopedStates where positiveDeltas[state.id] != nil {
            let w = PlanWeight.weight(state.account.plan)
            weightedSum += positiveDeltas[state.id, default: 0] * w
            totalWeight += w
        }
        guard totalWeight > 0 else { return nil }
        return weightedSum / totalWeight / totalHours
    }

    private func interpolate(at time: Date, in logs: [UsageLogEntry]) -> Double? {
        guard !logs.isEmpty else { return nil }

        if let exact = logs.first(where: { $0.recordedAt == time }) {
            return exact.utilization
        }

        let before = logs.last(where: { $0.recordedAt <= time })
        let after = logs.first(where: { $0.recordedAt >= time })

        if let b = before, let a = after, b.recordedAt != a.recordedAt {
            let fraction = time.timeIntervalSince(b.recordedAt) / a.recordedAt.timeIntervalSince(b.recordedAt)
            return b.utilization + (a.utilization - b.utilization) * fraction
        }

        return before?.utilization ?? after?.utilization
    }

    // Static so `OverviewSpeedChart` draws the same x axis and noon rules.
    static func axisMarkDates(for range: ClosedRange<Date>) -> [Date] {
        let duration = range.upperBound.timeIntervalSince(range.lowerBound)
        let cal = Calendar.current
        var dates: [Date] = []
        if duration <= 6 * 3600 {
            var comps = cal.dateComponents([.year, .month, .day, .hour], from: range.lowerBound)
            comps.minute = 0
            var t = cal.date(from: comps)!
            if t < range.lowerBound { t = cal.date(byAdding: .hour, value: 1, to: t)! }
            while t <= range.upperBound {
                dates.append(t)
                t = cal.date(byAdding: .hour, value: 1, to: t)!
            }
        } else {
            let includeNoon = duration <= 7 * 86400
            var day = cal.startOfDay(for: range.lowerBound)
            while day <= range.upperBound {
                if day >= range.lowerBound { dates.append(day) }
                if includeNoon,
                   let noon = cal.date(bySettingHour: 12, minute: 0, second: 0, of: day),
                   noon >= range.lowerBound, noon <= range.upperBound {
                    dates.append(noon)
                }
                day = cal.date(byAdding: .day, value: 1, to: day)!
            }
        }
        return dates.sorted()
    }

    static func axisLabel(for date: Date, in range: ClosedRange<Date>) -> String {
        let duration = range.upperBound.timeIntervalSince(range.lowerBound)
        let df = DateFormatter()
        if duration <= 6 * 3600 {
            df.dateFormat = "ha"
            return df.string(from: date)
        }
        let hour = Calendar.current.component(.hour, from: date)
        df.dateFormat = hour == 0 ? "MMM d" : "MMM d ha"
        return df.string(from: date)
    }

    static func noonMarkers(in range: ClosedRange<Date>) -> [Date] {
        let cal = Calendar.current
        var result: [Date] = []
        var day = cal.startOfDay(for: range.lowerBound)
        while day <= range.upperBound {
            if let noon = cal.date(bySettingHour: 12, minute: 0, second: 0, of: day),
               range.contains(noon) {
                result.append(noon)
            }
            day = cal.date(byAdding: .day, value: 1, to: day)!
        }
        return result
    }

    /// Rebuilds the Speed chart's lines from `logs` for `visibleRange`; only while Speed shows
    /// (a mode switch rebuilds), so the Usage chart pays nothing. Called per data, selection,
    /// step or range change, never per hover: a range or selection change reloads `logs`.
    /// The computation runs off the main actor on a snapshot of the inputs; a newer rebuild
    /// cancels this one, so a stale result never overwrites a newer one.
    private func rebuildSpeedLines() {
        guard isSpeed else { return }
        speedTask?.cancel()
        let input = speedInput()
        speedTask = Task { @MainActor in
            let lines = await Self.makeSpeedLines(input)
            if Task.isCancelled { return }
            speedLines = lines
        }
    }

    /// Every input of `OverviewSpeedLines.make` as plain values, so the pass can leave the main actor.
    private struct SpeedInput {
        let logs: [UsageLogEntry]
        let plans: [UUID: AccountPlan]
        let order: [UUID]
        let selected: Set<UUID>
        let step: SpeedStep
        let range: ClosedRange<Date>
        let now: Date
        let utcOffset: TimeInterval
    }

    private func speedInput() -> SpeedInput {
        let states = scopedStates
        return SpeedInput(
            logs: logs,
            plans: Dictionary(uniqueKeysWithValues: states.map { ($0.id, $0.account.plan) }),
            order: states.map(\.id),
            selected: selectedAccounts,
            step: speedStep,
            range: visibleRange,
            now: Date(),
            utcOffset: TimeInterval(TimeZone.current.secondsFromGMT(for: visibleRange.upperBound))
        )
    }

    nonisolated private static func makeSpeedLines(_ input: SpeedInput) async -> OverviewSpeedLines {
        OverviewSpeedLines.make(logs: input.logs, plans: input.plans, order: input.order,
                                selected: input.selected, step: input.step, range: input.range,
                                now: input.now, utcOffset: input.utcOffset)
    }

    /// Starts a load for `range` (or the current window slid to now), cancelling any
    /// load still in flight so a stale result never overwrites a newer one. The fetch
    /// runs off the main actor; the header spinner appears only if it takes > 200 ms,
    /// so quick reloads (live ticks, pan steps) do not flicker it.
    private func loadLogs(range: ClosedRange<Date>? = nil) {
        if selectedAccounts.isEmpty {
            selectedAccounts = Set(scopedIds)
        }

        let effectiveRange: ClosedRange<Date>
        if let range {
            effectiveRange = range
        } else {
            // Refresh to current time so we always include the latest data
            let duration = visibleRange.upperBound.timeIntervalSince(visibleRange.lowerBound)
            let now = Date()
            visibleRange = now.addingTimeInterval(-duration)...now
            effectiveRange = visibleRange
        }

        let store = viewModel.logStore
        let window = selectedWindow
        let accountIds = scopedIds

        loadTask?.cancel()
        loadTask = Task { @MainActor in
            let spinner = Task {
                try? await Task.sleep(nanoseconds: 200_000_000)
                if !Task.isCancelled { isLoading = true }
            }
            defer { spinner.cancel() }

            guard let fetched = await Self.fetchLogs(
                store: store, window: window, range: effectiveRange, accountIds: accountIds
            ) else { return }
            logs = fetched
            if isSpeed {
                // Same task as the fetch, so the next load's cancel also drops this pass.
                speedTask?.cancel()
                let lines = await Self.makeSpeedLines(speedInput())
                if Task.isCancelled { return }
                speedLines = lines
            }
            hasLoaded = true
            isLoading = false
        }
    }

    /// Fetches `range` plus the two points either side of it per account, so lines
    /// run to the chart edges. One indexed query per account: measured faster than
    /// `allLogs`, which scans the whole index. Runs off the main actor, as does the
    /// reset-transition pass. Returns nil once cancelled.
    nonisolated private static func fetchLogs(
        store: UsageLogStore,
        window: UsageWindow,
        range: ClosedRange<Date>,
        accountIds: [UUID]
    ) async -> [UsageLogEntry]? {
        var fetched: [UsageLogEntry] = []
        for accountId in accountIds {
            if Task.isCancelled { return nil }
            fetched += await store.logsBefore(accountId: accountId, window: window, before: range.lowerBound, limit: 2)
            fetched += await store.logs(accountId: accountId, window: window, from: range.lowerBound, to: range.upperBound)
            fetched += await store.logsAfter(accountId: accountId, window: window, after: range.upperBound, limit: 2)
        }
        if Task.isCancelled { return nil }
        return fetched.withResetTransitions()
    }
}
