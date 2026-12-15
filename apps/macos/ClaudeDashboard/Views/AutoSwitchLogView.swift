import SwiftUI

/// Tools > Switch Log: every auto switch, failed attempt and no-candidate stretch, and every
/// Switch button press, newest first. Each row is tagged Auto or Manual, and Claude Desktop rows carry a Desktop badge.
///
///     AutoSwitchLogView(viewModel: switchLogViewModel)
struct AutoSwitchLogView: View {
    @ObservedObject var viewModel: AutoSwitchLogViewModel
    @State private var confirmingClear = false

    private static let dateFormatter: DateFormatter = {
        let f = DateFormatter()
        f.dateStyle = .medium
        f.timeStyle = .medium
        return f
    }()

    var body: some View {
        VStack(spacing: 0) {
            header
            Divider()
            if viewModel.filteredEntries.isEmpty {
                emptyState
            } else {
                ScrollView {
                    LazyVStack(spacing: 0) {
                        ForEach(viewModel.filteredEntries) { entry in
                            row(entry)
                            Divider()
                        }
                    }
                }
            }
        }
        .task { await viewModel.load() }
    }

    private var header: some View {
        PaneHeader(title: "Switch Log") {
            Picker("Profile", selection: $viewModel.profileFilter) {
                Text("All profiles").tag(UUID?.none)
                ForEach(viewModel.profiles) { profile in
                    Text(profile.name).tag(UUID?.some(profile.id))
                }
            }
            .labelsHidden()
            .fixedSize()
            .help("Show the switches of one profile")
            Picker("Account", selection: $viewModel.accountFilter) {
                Text("All accounts").tag(UUID?.none)
                ForEach(viewModel.accounts) { account in
                    Text(account.shownName).tag(UUID?.some(account.id))
                }
            }
            .labelsHidden()
            .fixedSize()
            .help("Show the switches from or to one account")
            Button(action: { Task { await viewModel.load() } }) {
                Label("Refresh", systemImage: "arrow.clockwise")
            }
            .help("Reload the switch log")
            Button(role: .destructive, action: { confirmingClear = true }) {
                Label("Clear All", systemImage: "trash")
            }
            .disabled(viewModel.entries.isEmpty)
            .help("Delete every switch log entry")
        }
        .confirmationDialog("Clear the switch log?", isPresented: $confirmingClear, titleVisibility: .visible) {
            Button("Clear All", role: .destructive) { Task { await viewModel.clear() } }
            Button("Cancel", role: .cancel) {}
        }
    }

    private func row(_ entry: AutoSwitchLogEntry) -> some View {
        HStack(alignment: .top, spacing: 12) {
            VStack(alignment: .leading, spacing: 4) {
                HStack(spacing: 8) {
                    Text(Self.dateFormatter.string(from: entry.date))
                        .font(.caption.monospacedDigit())
                        .foregroundStyle(.secondary)
                    triggerBadge(entry.trigger)
                    if entry.target == .claudeDesktop { desktopBadge }
                    Text(accounts(entry))
                        .font(.caption.weight(.medium))
                }
                Text(DemoNames.shown(entry.reason))
                    .font(.callout)
                    .foregroundStyle(.secondary)
                if let detail = entry.detail {
                    Text(DemoNames.shown(detail))
                        .font(.callout)
                        .foregroundStyle(.secondary)
                        .lineLimit(2)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
            }
            Spacer(minLength: 0)
            Text(entry.outcome.label)
                .font(.caption.weight(.semibold))
                .foregroundStyle(color(entry.outcome))
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 10)
    }

    /// Same badge as the Ping Log: Manual blue, Auto purple.
    private func triggerBadge(_ trigger: AutoSwitchTrigger) -> some View {
        let color: Color = trigger == .manual ? .blue : .purple
        return Text(trigger.label)
            .font(.caption2.weight(.semibold))
            .padding(.horizontal, 6)
            .padding(.vertical, 2)
            .background(color.opacity(0.18))
            .foregroundStyle(color)
            .clipShape(Capsule())
    }

    /// Marks a Claude Desktop row; Claude Code rows (the original kind) carry no badge.
    private var desktopBadge: some View {
        Text("Desktop")
            .font(.caption2.weight(.semibold))
            .padding(.horizontal, 6)
            .padding(.vertical, 2)
            .background(Color.teal.opacity(0.18))
            .foregroundStyle(Color.teal)
            .clipShape(Capsule())
    }

    private func accounts(_ entry: AutoSwitchLogEntry) -> String {
        // Desktop rows do not record the account Desktop was on.
        if entry.target == .claudeDesktop, entry.fromName == nil, let to = DemoNames.shown(entry.toName) { return "\u{2192} \(to)" }
        let from = DemoNames.shown(entry.fromName) ?? "Unknown account"
        guard let to = DemoNames.shown(entry.toName) else { return from }
        return "\(from) \u{2192} \(to)"
    }

    private func color(_ outcome: AutoSwitchOutcome) -> Color {
        switch outcome {
        case .switched: return .green
        case .failed: return .red
        case .noCandidate, .skipped: return .orange
        }
    }

    private var emptyState: some View {
        VStack(spacing: 12) {
            Spacer()
            Image(systemName: "arrow.left.arrow.right")
                .font(.system(size: 40))
                .foregroundStyle(.secondary)
            Text(viewModel.entries.isEmpty ? "No switches yet." : "No switches match the filters.")
                .foregroundStyle(.secondary)
            Spacer()
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}
