import SwiftUI

/// Tools > Help: a search field, a topic grid that scrolls to a topic, and one card per
/// topic. Content lives in `HelpContent.swift`; search rules in `HelpSearch`.
/// While a search is typed, the grid hides, each card shows only its matching blocks and
/// the matching words are highlighted (`helpHighlight`).
///
///     HelpView(focus: $vm.helpFocus)
struct HelpView: View {
    @Binding var focus: HelpTopic?
    @State private var query = ""
    @FocusState private var searchFocused: Bool

    var body: some View {
        let results = HelpSearch.results(for: query)
        let searching = !HelpSearch.terms(query).isEmpty
        VStack(spacing: 0) {
            PaneHeader(title: "Help") { searchField }
            ScrollViewReader { proxy in
                ScrollView {
                    VStack(alignment: .leading, spacing: 16) {
                        if !searching {
                            topicGrid(proxy)
                        } else if results.isEmpty {
                            noResults
                        }
                        ForEach(results, id: \.topic) { result in
                            HelpCard(title: result.topic.title, subtitle: result.topic.subtitle,
                                     icon: result.topic.icon, color: result.topic.color) {
                                ForEach(Array(result.blocks.enumerated()), id: \.offset) { _, block in
                                    HelpBlockView(block: block)
                                }
                            }
                            .id(result.topic)
                        }
                    }
                    .padding(.horizontal, 20)
                    .padding(.bottom, 20)
                    .environment(\.helpHighlight, HelpSearch.terms(query))
                }
                .onAppear { scrollToFocus(proxy) }
                .onChange(of: focus) { _ in scrollToFocus(proxy) }
            }
        }
        .background(
            Button("Search Help") { searchFocused = true }
                .keyboardShortcut("f", modifiers: .command)
                .opacity(0)
                .accessibilityHidden(true)
        )
    }

    private var searchField: some View {
        HStack(spacing: 4) {
            Image(systemName: "magnifyingglass")
                .foregroundStyle(.secondary)
            TextField("Search Help", text: $query)
                .textFieldStyle(.plain)
                .focused($searchFocused)
                .onExitCommand { query = "" }
            if !query.isEmpty {
                Button {
                    query = ""
                } label: {
                    Image(systemName: "xmark.circle.fill")
                        .foregroundStyle(.secondary)
                }
                .buttonStyle(.plain)
                .help("Clear the search")
            }
        }
        .padding(.horizontal, 8)
        .padding(.vertical, 5)
        .frame(width: 240)
        .background(Color.primary.opacity(0.06), in: RoundedRectangle(cornerRadius: 7, style: .continuous))
        .help("Search every Help topic (⌘F)")
    }

    private var noResults: some View {
        VStack(spacing: 6) {
            Image(systemName: "magnifyingglass")
                .font(.largeTitle)
                .foregroundStyle(.tertiary)
            Text("No results for “\(query.trimmingCharacters(in: .whitespaces))”")
                .font(.headline)
            Text("Try fewer or other words.")
                .foregroundStyle(.secondary)
        }
        .frame(maxWidth: .infinity)
        .padding(.top, 40)
    }

    /// A focus set from elsewhere (an ⓘ in Settings) clears the search so its topic is shown.
    private func scrollToFocus(_ proxy: ScrollViewProxy) {
        guard let topic = focus else { return }
        query = ""
        DispatchQueue.main.async {
            withAnimation { proxy.scrollTo(topic, anchor: .top) }
            focus = nil
        }
    }

    // MARK: - Topic grid

    private func topicGrid(_ proxy: ScrollViewProxy) -> some View {
        LazyVGrid(columns: [GridItem(.adaptive(minimum: 170), spacing: 8)], spacing: 8) {
            ForEach(HelpTopic.allCases) { topic in
                TopicChip(topic: topic) {
                    withAnimation { proxy.scrollTo(topic, anchor: .top) }
                }
            }
        }
    }
}

/// Draws one `HelpBlock` with the components in `HelpBlocks.swift`.
private struct HelpBlockView: View {
    let block: HelpBlock

    var body: some View {
        switch block {
        case .text(let text): HelpText(text)
        case .subheading(let text): HelpSubheading(text)
        case .steps(let steps, let color): HelpSteps(steps, color: color)
        case .row(let text, let visual): HelpRow(text) { HelpVisualView(visual: visual) }
        case .callout(let kind, let text): HelpCallout(kind, text)
        case .faq(let question, let answer): HelpFAQ(question, answer)
        case .code(let code): HelpCode(code)
        case .ringDemo(let lines): ringDemo(lines)
        case .visual(let visual): HelpVisualView(visual: visual)
        }
    }

    private func ringDemo(_ lines: [String]) -> some View {
        HStack(alignment: .center, spacing: 20) {
            UsageBar(label: "5h", utilization: 62, resetsAt: Date().addingTimeInterval(8_100),
                     totalSeconds: 18_000, isCompact: false)
                .allowsHitTesting(false)
            VStack(alignment: .leading, spacing: 8) {
                ForEach(lines, id: \.self) { HelpText($0) }
            }
        }
    }
}

/// Draws a `HelpVisual`.
private struct HelpVisualView: View {
    let visual: HelpVisual

    var body: some View {
        switch visual {
        case .symbol(let name, let color):
            HelpSymbol(name: name, color: color)
        case .badge(let text, let color):
            HelpBadge(text, color: color)
        case .dot(let color):
            Circle().fill(color).frame(width: 8, height: 8)
        case .usageGradient:
            Capsule()
                .fill(LinearGradient(colors: [0, 50, 100].map { DashboardViewModel.usageColor(for: $0) },
                                     startPoint: .leading, endPoint: .trailing))
                .frame(width: 40, height: 8)
        case .fullResetBadge:
            // Mirrors the badge drawn by `UsageGaugeRow`.
            LimitResetBadge(summary: ResetSummary(count: 1, expiresAt: .distantFuture, urgent: false),
                            tooltip: "Full reset", isUseNow: false, isCompact: false)
        case .burnRateScale:
            burnRateScale
        }
    }

    /// Mirrors `BurnRateResult.from(ratePerMinute:sustainedSeconds:utilization:)`.
    private var burnRateScale: some View {
        HStack(spacing: 6) {
            ForEach(Self.burnRateLevels, id: \.level) { item in
                VStack(spacing: 2) {
                    Text(BurnRateResult.animals[item.level] ?? "")
                        .font(.title2)
                    Text(item.range)
                        .font(.caption.monospacedDigit())
                        .foregroundStyle(.secondary)
                }
                .frame(maxWidth: .infinity)
                .padding(.vertical, 6)
                .background(Color.primary.opacity(0.04), in: RoundedRectangle(cornerRadius: 8, style: .continuous))
            }
        }
    }

    private static let burnRateLevels: [(level: Int, range: String)] = [
        (1, "over 5h"), (2, "3-5h"), (3, "1.5-3h"), (4, "30m-1.5h"), (5, "under 30m"),
        (6, "5%/min for 3 min, or 10%/min"),
    ]
}

/// A tile in the Help pane's topic grid; clicking it scrolls to that topic's card.
private struct TopicChip: View {
    let topic: HelpTopic
    let action: () -> Void
    @State private var isHovered = false

    var body: some View {
        Button(action: action) {
            HStack(spacing: 8) {
                SettingsIcon(systemImage: topic.icon, color: topic.color, size: 20)
                Text(topic.title)
                    .lineLimit(1)
                Spacer(minLength: 0)
            }
            .padding(.horizontal, 8)
            .padding(.vertical, 6)
            .frame(maxWidth: .infinity)
            .background(Color.primary.opacity(isHovered ? 0.10 : 0.04),
                        in: RoundedRectangle(cornerRadius: 8, style: .continuous))
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .onHover { isHovered = $0 }
        .help("Jump to \(topic.title)")
    }
}
