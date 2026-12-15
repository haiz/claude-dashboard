import SwiftUI

/// Tools > Ping Log: every ping, newest first, optionally of one account.
///
///     PingLogView(viewModel: pingLogViewModel)
struct PingLogView: View {
    @ObservedObject var viewModel: PingLogViewModel
    @State private var confirmingClear = false

    var body: some View {
        VStack(spacing: 0) {
            header
            Divider()
            if viewModel.entries.isEmpty {
                emptyState
            } else {
                ScrollView {
                    LazyVStack(spacing: 0) {
                        ForEach(viewModel.entries) { entry in
                            PingLogRow(entry: entry, accountName: viewModel.accountName(for: entry.accountId))
                                .padding(.horizontal, 16)
                                .padding(.vertical, 10)
                            Divider()
                        }
                    }
                }
            }
        }
        .task { await viewModel.load() }
        .onChange(of: viewModel.accountFilter) { _ in Task { await viewModel.load() } }
    }

    private var header: some View {
        PaneHeader(title: "Ping Log") {
            Picker("Account", selection: $viewModel.accountFilter) {
                Text("All accounts").tag(UUID?.none)
                ForEach(viewModel.accounts) { account in
                    Text(account.shownName).tag(UUID?.some(account.id))
                }
            }
            .labelsHidden()
            .fixedSize()
            .help("Show the pings of one account")
            Button(action: { Task { await viewModel.load() } }) {
                Label("Refresh", systemImage: "arrow.clockwise")
            }
            .help("Reload the ping log")
            Button(role: .destructive, action: { confirmingClear = true }) {
                Label("Clear All", systemImage: "trash")
            }
            .disabled(viewModel.entries.isEmpty && viewModel.accountFilter == nil)
            .help("Delete every ping log entry")
        }
        .confirmationDialog(viewModel.clearTitle, isPresented: $confirmingClear, titleVisibility: .visible) {
            Button("Clear All", role: .destructive) { Task { await viewModel.clear() } }
            Button("Cancel", role: .cancel) {}
        } message: {
            if let message = viewModel.clearMessage { Text(message) }
        }
    }

    private var emptyState: some View {
        VStack(spacing: 12) {
            Spacer()
            Image(systemName: "dot.radiowaves.left.and.right")
                .font(.system(size: 40))
                .foregroundStyle(.secondary)
            Text(viewModel.accountFilter == nil ? "No pings yet." : "No pings for this account.")
                .foregroundStyle(.secondary)
            Spacer()
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

/// One ping: time, trigger badge, outcome and duration. The Ping Log shows it with the account
/// name; an account page leaves the name out. The caller pads it.
///
///     PingLogRow(entry: entry, accountName: "work@x.com")
///     PingLogRow(entry: entry, accountName: nil)
struct PingLogRow: View {
    let entry: PingLogEntry
    let accountName: String?

    private static let dateFormatter: DateFormatter = {
        let f = DateFormatter()
        f.dateStyle = .medium
        f.timeStyle = .medium
        return f
    }()

    var body: some View {
        HStack(alignment: .top, spacing: 12) {
            VStack(alignment: .leading, spacing: 4) {
                HStack(spacing: 8) {
                    Text(Self.dateFormatter.string(from: entry.startedAt))
                        .font(.caption.monospacedDigit())
                        .foregroundStyle(.secondary)
                    triggerBadge
                    if let accountName {
                        Text(accountName)
                            .font(.caption.weight(.medium))
                    }
                }
                if let detail = entry.detail {
                    Text(detail)
                        .font(.callout)
                        .foregroundStyle(.secondary)
                        .lineLimit(2)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
            }
            Spacer(minLength: 0)
            VStack(alignment: .trailing, spacing: 4) {
                Text(entry.outcome.label)
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(entry.outcome == .ok ? Color.green : Color.red)
                Text(String(format: "%.1fs", max(0, entry.finishedAt.timeIntervalSince(entry.startedAt))))
                    .font(.caption2.monospacedDigit())
                    .foregroundStyle(.secondary)
            }
        }
    }

    private var triggerBadge: some View {
        let color: Color = entry.trigger == .manual ? .blue : .purple
        return Text(entry.trigger.label)
            .font(.caption2.weight(.semibold))
            .padding(.horizontal, 6)
            .padding(.vertical, 2)
            .background(color.opacity(0.18))
            .foregroundStyle(color)
            .clipShape(Capsule())
    }
}
