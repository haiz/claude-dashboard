import SwiftUI

/// Building blocks for the Help pane. Every text argument goes through `HelpMarkup.text`,
/// so `**bold**` and `` `code` `` render as Markdown and `{sym:name}` as an SF Symbol.
/// Words in the `helpHighlight` environment value (the Help search terms) are highlighted.
///
///     HelpCard(title: "Ping", subtitle: "Start a window now", icon: "bolt", color: .indigo) {
///         HelpSteps(["Open the account page.", "Click **Ping**."])
///         HelpCallout(.tip, "Turn on **Auto Ping** to do this for you.")
///     }
extension EnvironmentValues {
    /// The Help search terms to highlight; empty when nothing is searched.
    ///
    ///     ScrollView { ... }.environment(\.helpHighlight, HelpSearch.terms(query))
    var helpHighlight: [String] {
        get { self[HelpHighlightKey.self] }
        set { self[HelpHighlightKey.self] = newValue }
    }
}

private struct HelpHighlightKey: EnvironmentKey {
    static let defaultValue: [String] = []
}

struct HelpCard<Content: View>: View {
    let title: String
    let subtitle: String
    let icon: String
    let color: Color
    @ViewBuilder let content: Content
    @Environment(\.helpHighlight) var highlight

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack(spacing: 10) {
                SettingsIcon(systemImage: icon, color: color, size: 30)
                VStack(alignment: .leading, spacing: 1) {
                    Text(HelpMarkup.highlight(AttributedString(title), terms: highlight))
                        .font(.headline)
                    Text(HelpMarkup.highlight(AttributedString(subtitle), terms: highlight))
                        .font(.callout)
                        .foregroundStyle(.secondary)
                }
            }
            Divider()
            content
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(16)
        .background(
            RoundedRectangle(cornerRadius: 12, style: .continuous)
                .fill(Color(nsColor: .controlBackgroundColor))
        )
        .overlay(
            RoundedRectangle(cornerRadius: 12, style: .continuous)
                .strokeBorder(Color.primary.opacity(0.06))
        )
    }
}

/// A small sub-heading inside a `HelpCard`.
///
///     HelpSubheading("In the menu bar")
struct HelpSubheading: View {
    @Environment(\.helpHighlight) private var highlight
    let text: String
    init(_ text: String) { self.text = text }

    var body: some View {
        HelpMarkup.text(text, highlighting: highlight)
            .font(.subheadline.weight(.semibold))
            .foregroundStyle(.secondary)
            .padding(.top, 2)
    }
}

/// A paragraph of body text that wraps.
///
///     HelpText("Usage refreshes every few minutes.")
struct HelpText: View {
    @Environment(\.helpHighlight) private var highlight
    let text: String
    init(_ text: String) { self.text = text }

    var body: some View {
        HelpMarkup.text(text, highlighting: highlight)
            .fixedSize(horizontal: false, vertical: true)
    }
}

/// Numbered steps in a colored badge.
///
///     HelpSteps(["Sign in.", "Click **Add Account…**."])
struct HelpSteps: View {
    @Environment(\.helpHighlight) private var highlight
    let steps: [String]
    var color: Color = .accentColor
    init(_ steps: [String], color: Color = .accentColor) {
        self.steps = steps
        self.color = color
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            ForEach(steps.indices, id: \.self) { index in
                HStack(alignment: .firstTextBaseline, spacing: 10) {
                    Text("\(index + 1)")
                        .font(.caption.bold().monospacedDigit())
                        .foregroundStyle(.white)
                        .frame(width: 18, height: 18)
                        .background(Circle().fill(color))
                        .alignmentGuide(.firstTextBaseline) { $0[.bottom] - 5 }
                    HelpMarkup.text(steps[index], highlighting: highlight)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
        }
    }
}

/// One row of a legend: a fixed-width visual on the left, the explanation on the right.
///
///     HelpRow(symbol: "pin.fill", "**Pinned**: kept at the top of the list.")
///     HelpRow("Plan badge") { Text("Max").font(.caption.bold()) }
struct HelpRow<Visual: View>: View {
    @Environment(\.helpHighlight) private var highlight
    let text: String
    let visual: Visual

    init(_ text: String, @ViewBuilder visual: () -> Visual) {
        self.text = text
        self.visual = visual()
    }

    var body: some View {
        HStack(alignment: .center, spacing: 12) {
            visual
                .frame(width: 44, alignment: .center)
            HelpMarkup.text(text, highlighting: highlight)
                .fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: 0)
        }
    }
}

extension HelpRow where Visual == HelpSymbol {
    init(symbol: String, color: Color = .secondary, _ text: String) {
        self.init(text) { HelpSymbol(name: symbol, color: color) }
    }
}

/// An SF Symbol sized for a `HelpRow`.
struct HelpSymbol: View {
    let name: String
    let color: Color

    var body: some View {
        Image(systemName: name)
            .font(.body)
            .foregroundStyle(color)
    }
}

/// A short label in a rounded box, mimicking the app's small text badges ("5h", "Max").
///
///     HelpBadge("5h")
struct HelpBadge: View {
    let text: String
    var color: Color = .secondary
    init(_ text: String, color: Color = .secondary) {
        self.text = text
        self.color = color
    }

    var body: some View {
        Text(text)
            .font(.caption.bold().monospaced())
            .padding(.horizontal, 6)
            .padding(.vertical, 2)
            .background(color.opacity(0.15))
            .clipShape(Capsule())
    }
}

/// A tinted note box: a tip, a warning, or a plain note.
///
///     HelpCallout(.warning, "Don't sign the same account in twice.")
struct HelpCallout: View {
    @Environment(\.helpHighlight) private var highlight
    enum Kind {
        case tip, note, warning

        var icon: String {
            switch self {
            case .tip: return "lightbulb.fill"
            case .note: return "info.circle.fill"
            case .warning: return "exclamationmark.triangle.fill"
            }
        }

        var color: Color {
            switch self {
            case .tip: return .yellow
            case .note: return .blue
            case .warning: return .orange
            }
        }
    }

    let kind: Kind
    let text: String
    init(_ kind: Kind, _ text: String) {
        self.kind = kind
        self.text = text
    }

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            Image(systemName: kind.icon)
                .foregroundStyle(kind.color)
            HelpMarkup.text(text, highlighting: highlight)
                .font(.callout)
                .fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: 0)
        }
        .padding(10)
        .background(kind.color.opacity(0.1), in: RoundedRectangle(cornerRadius: 8, style: .continuous))
    }
}

/// A question with its answer, for Troubleshooting.
///
///     HelpFAQ("Usage is not updating", "Click **Refresh**.")
struct HelpFAQ: View {
    @Environment(\.helpHighlight) private var highlight
    let question: String
    let answer: String
    init(_ question: String, _ answer: String) {
        self.question = question
        self.answer = answer
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Label {
                HelpMarkup.text(question, highlighting: highlight).font(.body.weight(.semibold))
            } icon: {
                Image(systemName: "questionmark.circle.fill").foregroundStyle(.secondary)
            }
            HelpMarkup.text(answer, highlighting: highlight)
                .font(.callout)
                .foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
                .padding(.leading, 26)
        }
    }
}

/// A monospaced snippet the reader can select, with a Copy button.
///
///     HelpCode("{ \"env\": {} }")
struct HelpCode: View {
    let code: String
    init(_ code: String) { self.code = code }
    @State private var copied = false
    @Environment(\.helpHighlight) private var highlight

    var body: some View {
        HStack(alignment: .top, spacing: 8) {
            Text(HelpMarkup.highlight(AttributedString(code), terms: highlight))
                .font(.system(.callout, design: .monospaced))
                .textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: 0)
            Button {
                NSPasteboard.general.clearContents()
                NSPasteboard.general.setString(code, forType: .string)
                copied = true
            } label: {
                Label(copied ? "Copied" : "Copy", systemImage: copied ? "checkmark" : "doc.on.doc")
            }
            .controlSize(.small)
            .help("Copy to the clipboard")
        }
        .padding(10)
        .background(Color.primary.opacity(0.05), in: RoundedRectangle(cornerRadius: 8, style: .continuous))
    }
}
