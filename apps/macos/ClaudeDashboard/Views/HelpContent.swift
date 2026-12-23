import SwiftUI

// The Help pane's content, as data so it can be searched (`HelpSearch`) and drawn
// (`HelpView`). Text is Markdown (`**bold**`, `code`); `{sym:name}` puts an SF Symbol
// inline. Keep the wording in step with the UI labels it names (button titles, Settings
// section names).

/// One piece of a Help topic.
///
///     .row("**Pinned**: always at the top.", .symbol("pin.fill"))
///     .code("{ \"env\": {} }")
enum HelpBlock {
    case text(String)
    case subheading(String)
    case steps([String], color: Color)
    /// A legend row: a small visual on the left, the explanation on the right.
    case row(String, HelpVisual)
    case callout(HelpCallout.Kind, String)
    case faq(question: String, answer: String)
    /// Monospaced text the reader can select or copy, such as a settings snippet.
    case code(String)
    /// The ring demo of "Reading a Card": a live 5h ring beside these paragraphs.
    case ringDemo([String])
    /// A full-width visual with no text of its own.
    case visual(HelpVisual)

    /// What search looks in: the plain text a reader sees.
    var searchText: String {
        switch self {
        case .text(let text), .subheading(let text), .callout(_, let text), .code(let text),
             .row(let text, _):
            return HelpSearch.plain(text)
        case .steps(let steps, _), .ringDemo(let steps):
            return steps.map { HelpSearch.plain($0) }.joined(separator: " ")
        case .faq(let question, let answer):
            return HelpSearch.plain(question) + " " + HelpSearch.plain(answer)
        case .visual:
            return ""
        }
    }
}

/// The small picture of a `HelpBlock.row`, or a full-width `HelpBlock.visual`.
enum HelpVisual {
    case symbol(String, Color = .secondary)
    case badge(String, Color = .secondary)
    case dot(Color)
    case usageGradient
    case fullResetBadge
    case burnRateScale
}

/// Turns Help text into a `Text`: Markdown, plus `{sym:name}` tokens drawn as SF Symbols.
/// Search terms passed in are highlighted, matched like `HelpSearch.matches` (case and
/// accent insensitive), so every block a search keeps shows why it was kept.
///
///     HelpMarkup.text("Click {sym:bolt} to **pin**.")
///     HelpMarkup.text("Click **Switch**", highlighting: ["switch"])   // "Switch" on a yellow background
enum HelpMarkup {
    static let symbolOpen = "{sym:"
    /// The background behind a search match.
    static let highlightColor = Color.yellow.opacity(0.45)

    static func text(_ source: String, highlighting terms: [String] = []) -> Text {
        var result = Text("")
        var rest = Substring(source)
        while let start = rest.range(of: symbolOpen),
              let end = rest[start.upperBound...].firstIndex(of: "}") {
            result = result + markdown(rest[..<start.lowerBound], terms)
                + Text(Image(systemName: String(rest[start.upperBound..<end])))
            rest = rest[rest.index(after: end)...]
        }
        return result + markdown(rest, terms)
    }

    /// Inline Markdown (whitespace kept) with every occurrence of `terms` highlighted.
    /// Text that does not parse as Markdown is shown as is.
    static func attributed(_ markdown: String, highlighting terms: [String]) -> AttributedString {
        let options = AttributedString.MarkdownParsingOptions(interpretedSyntax: .inlineOnlyPreservingWhitespace)
        let parsed = (try? AttributedString(markdown: markdown, options: options)) ?? AttributedString(markdown)
        return highlight(parsed, terms: terms)
    }

    /// `text` with every occurrence of each term on `highlightColor`, ignoring case and accents.
    static func highlight(_ text: AttributedString, terms: [String]) -> AttributedString {
        var out = text
        for term in terms where !term.isEmpty {
            var from = out.startIndex
            while from < out.endIndex,
                  let found = out[from...].range(of: term, options: [.caseInsensitive, .diacriticInsensitive]) {
                out[found].backgroundColor = highlightColor
                from = found.upperBound
            }
        }
        return out
    }

    private static func markdown(_ part: Substring, _ terms: [String]) -> Text {
        part.isEmpty ? Text("") : Text(attributed(String(part), highlighting: terms))
    }
}

/// The Help pane's topics, in display order.
enum HelpTopic: String, CaseIterable, Identifiable {
    case gettingStarted, readingCard, limitResets, findingYourWay, charts, switchClaudeCode, profiles, switchClaudeDesktop
    case autoSwitch, criticalAccounts, ping, accounts, refreshUpdates, troubleshooting

    var id: String { rawValue }

    var title: String {
        switch self {
        case .gettingStarted: return "Getting Started"
        case .readingCard: return "Reading a Card"
        case .limitResets: return "Limit Resets"
        case .findingYourWay: return "Finding Your Way"
        case .charts: return "Charts"
        case .switchClaudeCode: return "Switch Claude Code"
        case .profiles: return "Profiles"
        case .switchClaudeDesktop: return "Switch Claude Desktop"
        case .autoSwitch: return "Auto Switch"
        case .criticalAccounts: return "Critical Accounts"
        case .ping: return "Ping"
        case .accounts: return "Managing Accounts"
        case .refreshUpdates: return "Refresh & Updates"
        case .troubleshooting: return "Troubleshooting"
        }
    }

    var subtitle: String {
        switch self {
        case .gettingStarted: return "Add your first account in under a minute."
        case .readingCard: return "What the rings, colors, animals and badges mean."
        case .limitResets: return "The ↻ badge beside 7d and F."
        case .findingYourWay: return "The menu bar popover and the main window."
        case .charts: return "Look back at how each account was used."
        case .switchClaudeCode: return "Move Claude Code to another account in one click."
        case .profiles: return "Use several Claude Code folders side by side."
        case .switchClaudeDesktop: return "Move Claude Desktop along with Claude Code."
        case .autoSwitch: return "Let the app switch before you hit a limit."
        case .criticalAccounts: return "Spend weekly quota before it expires unused."
        case .ping: return "Start a usage window now so it resets sooner."
        case .accounts: return "Add, re-sync, pin and remove accounts."
        case .refreshUpdates: return "Keep usage and the app up to date."
        case .troubleshooting: return "Common problems and how to fix them."
        }
    }

    var icon: String {
        switch self {
        case .gettingStarted: return "sparkles"
        case .readingCard: return "gauge.with.dots.needle.50percent"
        case .limitResets: return "arrow.clockwise.circle"
        case .findingYourWay: return "menubar.rectangle"
        case .charts: return "chart.xyaxis.line"
        case .switchClaudeCode: return "arrow.left.arrow.right"
        case .profiles: return "folder"
        case .switchClaudeDesktop: return "macwindow"
        case .autoSwitch: return "arrow.triangle.swap"
        case .criticalAccounts: return "flame"
        case .ping: return "dot.radiowaves.left.and.right"
        case .accounts: return "person.2"
        case .refreshUpdates: return "arrow.clockwise"
        case .troubleshooting: return "wrench.and.screwdriver"
        }
    }

    var color: Color {
        switch self {
        case .gettingStarted: return .blue
        case .readingCard: return .purple
        case .limitResets: return .blue
        case .findingYourWay: return .gray
        case .charts: return .orange
        case .switchClaudeCode: return .pink
        case .profiles: return .purple
        case .switchClaudeDesktop: return .mint
        case .autoSwitch: return .teal
        case .criticalAccounts: return .red
        case .ping: return .indigo
        case .accounts: return .green
        case .refreshUpdates: return .cyan
        case .troubleshooting: return .brown
        }
    }

    /// The topic's content, top to bottom.
    var blocks: [HelpBlock] {
        switch self {
        case .gettingStarted: return Self.gettingStartedBlocks
        case .readingCard: return Self.readingCardBlocks
        case .limitResets: return Self.limitResetsBlocks
        case .findingYourWay: return Self.findingYourWayBlocks
        case .charts: return Self.chartsBlocks
        case .switchClaudeCode: return Self.switchClaudeCodeBlocks
        case .profiles: return Self.profilesBlocks
        case .switchClaudeDesktop: return Self.switchClaudeDesktopBlocks
        case .autoSwitch: return Self.autoSwitchBlocks
        case .criticalAccounts: return Self.criticalAccountsBlocks
        case .ping: return Self.pingBlocks
        case .accounts: return Self.accountsBlocks
        case .refreshUpdates: return Self.refreshUpdatesBlocks
        case .troubleshooting: return Self.troubleshootingBlocks
        }
    }

    /// The settings that keep a running Claude Code session from asking about a switch.
    static let accountDialogSnippet = """
    {
      "env": {
        "CLAUDE_CODE_DISABLE_ACCOUNT_DIALOG": "1"
      }
    }
    """
}

// MARK: - Topics

private extension HelpTopic {
    static let gettingStartedBlocks: [HelpBlock] = [
        .text("Claude Dashboard reads your claude.ai sessions straight from your browser. No passwords, nothing to type."),
        .steps([
            "Sign in to claude.ai in **Chrome, Chrome Dev, Arc, Brave or Edge**. Use one Browser profile per account.",
            "Open **Settings › Accounts** and click **Add Account…**",
            "Pick your browser, check the accounts it finds, then click **Add Selected**.",
        ], color: .accentColor),
        .callout(.tip, "When macOS asks for Keychain access, choose **Always Allow**. The app needs it to read the browser's cookies."),
        .callout(.note, "No browser session? In the same window, click **Paste a session key instead** and paste the account's claude.ai `sessionKey` cookie."),
    ]

    static let readingCardBlocks: [HelpBlock] = [
        .ringDemo([
            "**Big ring**: how much of the window you have used, with the percentage inside.",
            "**Small ring**: time until the window resets. One segment per hour (5h) or per day (7d). It turns green as the reset gets close.",
            "**Animal**: how fast you are burning (see below). It takes turns with the percentage inside the 5h ring while that usage changed in the last 10 minutes and is below 100%. Off by default; turn on **Show burn-rate animals** in Settings > General.",
        ]),
        .subheading("The windows"),
        .row("**5-hour window**: usage in the current 5-hour session.", .badge("5h")),
        .row("**7-day window**: your weekly usage across all models.", .badge("7d")),
        .row("**Fable**: weekly Fable usage. Shown only when your plan has a Fable limit; it resets together with 7d.", .badge("F")),
        .row("**Color** goes from green (plenty left) to red (almost out).", .usageGradient),
        .subheading("Burn rate: time until you hit 100% at the current pace"),
        .visual(.burnRateScale),
        .subheading("Badges on a card"),
        .row("**Active in Claude Code**: the account Claude Code is using right now. With several profiles, a chip on the card names each profile where it is active.", .dot(.green)),
        .row("**Plan**: Pro, Max (the API does not say 5x or 20x), Team, Enterprise or Free. An account whose plan cannot be told keeps the last one shown.", .badge("Pro", AccountPlan.pro.badgeColor)),
        .row("**Pinned**: always at the top of the list, and the account shown in the menu bar while it belongs to the selected profile.", .symbol("pin.fill")),
        .row("**Home after reset**: Claude Code comes back here each time this account's 5h limit resets. Set per profile, and shown only while that profile's Auto Switch is on; turning it off keeps your choice.", .symbol("bolt.fill", .orange)),
        .row("**Flame**: orange when the account is critical, red when high critical: its weekly quota will go unused. Hover for the numbers.", .symbol("flame.fill", .red)),
        .row("**X** (Dashboard header): what a full 5h window costs of the 7d quota. Click for its history.", .symbol("chart.xyaxis.line", .orange)),
        .row("**Session expired**: sign in again in the browser, then **Re-sync**.", .symbol("exclamationmark.triangle.fill", .orange)),
        .row("**In no profile** (dimmed card, last in the list): the account belongs to no Claude Code profile, so Auto Switch never picks it. See **Profiles**.", .symbol("person.crop.circle.badge.minus", .secondary)),
        .callout(.note, "The menu bar shows the 5h usage and the time left until reset for the selected profile's pinned account, else its active account, else its top account by burn rate (each preferring an account with usage). When that account's last 3 refreshes all failed, or its session expired, a red sync mark replaces the percentage; the popover says when it last synced."),
    ]

    /// Mirrors the badge drawn by `UsageGaugeRow` and the account page's "Limit resets" box.
    static let limitResetsBlocks: [HelpBlock] = [
        .row("**Limit resets**: claude.ai sometimes gives an account free resets of its limits. A badge beside **7d** counts Full resets (they clear the 5h and 7d windows); a badge beside **F** counts Fable resets. The account page lists each kind with its expiry. A badge turns red when its resets expire in under 7 days. Resets are used on claude.ai: **Open Usage Page** in that section opens its usage page in the browser the account signs in with. This app only shows resets and never resets a limit.", .fullResetBadge),
        .row("**When to use a Full reset**: it empties 5h and 7d but keeps the weekly reset time, so burn 7d first, then use it while enough of the week is left. In its last 7 days the badge's tooltip and the account page say what to do: **Keep it for now** (the week resets by itself first), **Burn 7d first**, or **Use it now**. When it is time, the badge reads **now** and a macOS notification opens the account's usage page. Auto Switch and the flame count down to the time the reset should be used, which can be earlier than the date shown so the refilled 7d still has time to burn.", .symbol("hourglass", .red)),
    ]

    static let findingYourWayBlocks: [HelpBlock] = [
        .subheading("Menu bar popover"),
        .row("**Refresh**: fetch the latest usage for every account.", .symbol("arrow.clockwise")),
        .row("**Open window**: the full dashboard.", .symbol("rectangle.expand.vertical")),
        .row("**Help**: this page.", .symbol("questionmark.circle")),
        .row("**Settings**: profiles, accounts, refresh, Auto Ping, Claude Desktop, updates.", .symbol("gearshape")),
        .row("**Quit** (bottom left). The shown profile's **Auto switch** toggle sits bottom right.", .symbol("power")),
        .row("**Profile** tabs (shown once you have more than one profile): choose which profile the cards and the toggle show. A tab click only browses; the star marks the selected profile, the one the menu bar follows.", .symbol("folder")),
        .subheading("Main window sidebar"),
        .row("**Usage**: Dashboard (all cards) and Overview (all accounts, or one profile's, on one chart).", .symbol("square.grid.2x2", .blue)),
        .row("**Profiles**: one page per Claude Code profile, with its launch line, its accounts and its Auto Switch. The **+** beside the heading adds a profile. See **Profiles**.", .symbol("folder", .purple)),
        .row("**Accounts**: one page per account, with its current usage next to the name. The **+** beside the heading adds an account.", .symbol("person.crop.circle", .teal)),
        .row("**Tools**: Ping Log, Switch Log and Help.", .symbol("wrench.and.screwdriver", .indigo)),
        .row("**Settings**: Profiles, Accounts and General.", .symbol("gearshape", .gray)),
        .callout(.tip, "Click any ring to open that account's page on that window's chart. **Right-click** a card to pin it to the top."),
        .callout(.tip, "Looking for something? Type in the search field at the top of Help (**⌘F**). **Esc** clears it."),
    ]

    static let chartsBlocks: [HelpBlock] = [
        .text("Each account page has a **History** chart."),
        .row("**Window**: pick 5h, 7d or Fable.", .symbol("rectangle.split.3x1")),
        .row("**Range**: the last 5h, 24h, 3d, 7d or 30d.", .badge("24h")),
        .row("**Pan / zoom**: drag the chart to move through time; the mode button changes what a drag does.", .symbol("arrow.up.and.down.and.arrow.left.and.right")),
        .row("**Reset cycles**: click one to show only that cycle; **Show All** brings back the rest.", .symbol("list.bullet")),
        .row("**Measure**: click two points to see how much usage changed between them.", .symbol("ruler")),
        .row("**Time span**: beside Avg, the start and end of the visible range (\"now\" at the live edge). On the 5h chart over 5h or less, or the 7d chart over 7d or less, with no reset in between, it also shows the usage at each end when they differ, e.g. 14:02 2% → now 9%.", .symbol("clock")),
        .callout(.tip, "**Overview** puts every account on one chart, or only one profile's: pick it in the menu at the top, or press Overview on a profile's page. Click an account in the legend to show or hide it."),
        .row("**Usage | Speed**: on Overview, Speed shows how fast each shown account and their bold Total use their limit per step (6, 10, 20 or 30 min), in Max-equivalent %/h: a Pro account counts a tenth, Max 20x double.", .symbol("speedometer")),
    ]

    static let switchClaudeCodeBlocks: [HelpBlock] = [
        .text("Click {sym:arrow.left.arrow.right} on a card, or **Switch** on the account page, then confirm. Claude Code now uses that account. With several profiles, the Switch acts on a profile: pick which one from the menu, or use the button on that profile's page."),
        .subheading("The first time for an account"),
        .steps([
            "The app opens **that account's own Browser profile** on Claude's sign-in page.",
            "Sign in and click **Authorize**.",
            "The switch finishes by itself. From then on it is instant, no browser, for about 30 days.",
        ], color: .pink),
        .row("**Switch after reset**: tick {sym:bolt} on a card (or the toggle on its page) to move Claude Code there each time its 5h limit resets. The tick stays until you untick it, and the active account can be ticked too. Only one account per profile can be ticked.", .symbol("bolt", .orange)),
        .subheading("Switching while Claude Code is running"),
        .text("A Claude Code session that is already running notices when its account changes and asks you about it. To let a **Switch** or an **Auto Switch** take over without that question, set `CLAUDE_CODE_DISABLE_ACCOUNT_DIALOG` to `\"1\"` in Claude Code's `settings.json`:"),
        .code(HelpTopic.accountDialogSnippet),
        .steps([
            "Open `~/.claude/settings.json` (create it if it is missing). For another profile, use `settings.json` in that profile's folder, for example `~/.claude-work/settings.json`.",
            "If the file already has an `\"env\"` block, add only the `\"CLAUDE_CODE_DISABLE_ACCOUNT_DIALOG\": \"1\"` line inside it; keep the rest of the file as it is.",
            "Save the file. Claude Code sessions you start from then on take a switch without asking.",
        ], color: .pink),
        .callout(.tip, "Run Claude Code from more than one config folder? See **Profiles**."),
    ]

    static let profilesBlocks: [HelpBlock] = [
        .text("A **profile** is one Claude Code folder (`CLAUDE_CONFIG_DIR`). **Default** is `~/.claude`. Add more in **Settings › Profiles**, or let the app find existing `~/.claude-*` folders there."),
        .row("**One login per account, per profile**: the first switch to an account in a new profile opens its Browser profile so you sign in once. After that, one account can be used in several profiles at once.", .symbol("person.2", .purple)),
        .row("**Accounts in no profile**: use **Remove from profile** in a card's menu on the profile's page, even for Default or the profile's active account (Claude Code there first switches to another ready member, named in the dialog: one with room left, else the used-up one that resets soonest, with its reset time; if every other member is excluded or needs a sign-in, it stays signed in and the page warns until you switch it). An account in no profile stays out of every profile, shows dimmed and last, and is never used by Auto Switch. New accounts join Default unless you tick other profiles when adding.", .symbol("person.crop.circle.badge.minus", .purple)),
        .row("**An account's profiles**: the **Profiles** box on an account's page lists every profile it belongs to (click one to open it), or says it is in no profile. **Add to Profile** adds it to another one; a profile page can add accounts too.", .symbol("person.crop.circle.badge.plus", .purple)),
        .row("**Launch line**: start Claude Code for a profile with the line shown on its page, for example `CLAUDE_CONFIG_DIR=~/.claude-work claude`. Plain `claude` uses Default. A new folder works before Claude Code ever ran in it: the first switch creates its `.claude.json`.", .symbol("terminal", .purple)),
        .row("**Menu bar**: shows the selected profile's account. Select a profile with **Set as Selected** on its page, or the star in Settings > Profiles.", .symbol("menubar.rectangle", .gray)),
        .row("**Auto Switch**: set per profile, on each profile's page. Within the same health tier it prefers accounts that are not busy in another profile; critical accounts may be shared.", .symbol("arrow.triangle.swap", .teal)),
        .row("**No question on switch**: each profile reads its own `settings.json`, so add `CLAUDE_CODE_DISABLE_ACCOUNT_DIALOG` to every profile folder you use. See **Switch Claude Code**.", .symbol("text.bubble", .pink)),
        .callout(.warning, "Never copy credentials between folders by hand. Two copies of one login sign each other out."),
    ]

    static let switchClaudeDesktopBlocks: [HelpBlock] = [
        .text("Turn on **Switch Claude Desktop with Switch** in **Settings › General › Claude Desktop** (off by default). **Switch** then moves Claude Desktop to the same account as Claude Code."),
        .row("**Desktop open**: the confirm box gets **Switch Claude Desktop too**, already ticked. Desktop must be closed to switch, so the app asks first: **Close and Switch** quits it (unsaved work in Desktop may be lost). Untick the box to move only Claude Code.", .symbol("macwindow", .mint)),
        .row("**Desktop closed**: it is switched straight away, with no question. Open it and it starts on the new account.", .symbol("moon.zzz")),
        .subheading("The first time for an account"),
        .text("Claude Desktop gets **its own login**, separate from Claude Code's, so the two never sign each other out. The first switch to an account opens its Browser profile once more: sign in and click **Authorize**. After that it is instant for about 30 days, and each refresh keeps Desktop's login fresh."),
        .row("**Switch Desktop to this account**: on the page of the account Claude Code uses, shown when Desktop is on another account. Use it to move Desktop later, for example after unticking the box mid-conversation.", .symbol("arrow.left.arrow.right", .mint)),
        .row("**Let auto switch move Desktop when it is closed** (off by default): an auto switch also moves Desktop, only while Desktop is closed and only to an account Desktop has signed in to before. A running Desktop is never quit.", .symbol("arrow.triangle.swap", .teal)),
        .callout(.note, "If Desktop is signed in to an account that is not on the dashboard, the switch leaves Desktop alone so that login is not lost. Add that account first."),
        .subheading("Recommended: Claude Code and Claude Desktop"),
        .steps([
            "Turn on **Switch Claude Desktop with Switch** and **Let auto switch move Desktop when it is closed**. Keep **Auto Switch** on.",
            "Once, while you have a few minutes, **Switch** to each account with **Switch Claude Desktop too** ticked and authorize it. Auto switch can then move Desktop to any of them without a browser.",
            "Quit Desktop when you step away. An auto switch then moves it too, so it opens on the same account as Claude Code.",
            "Mid-conversation in Desktop? Untick **Switch Claude Desktop too** and move it later with **Switch Desktop to this account**.",
        ], color: .mint),
        .subheading("Recommended: Claude Desktop only"),
        .steps([
            "Turn **Auto Switch** off: it follows Claude Code's account, not Desktop's (see **Auto Switch**). Leave **Let auto switch move Desktop when it is closed** off too.",
            "Turn on **Switch Claude Desktop with Switch**. **Switch** also moves Claude Code; that does no harm if you don't use it.",
            "**Pin** the account Desktop uses (right-click its card): the menu bar then shows its 5h usage, so you see a limit coming.",
            "Switch to each account once ahead of time. The first time asks you to authorize twice, once for Claude Code and once for Desktop; later switches need no browser.",
            "Before you press **Switch**, finish or save what you are doing in Desktop, then close it yourself.",
        ], color: .mint),
        .callout(.tip, "Add accounts from the browser, not with a pasted key: the first switch needs the account's own Browser profile. About once a month an account's login runs out and its next switch opens the browser again; that is expected."),
        .row("**Login expiring**: from 7 days before an account's login runs out, the profile page and the popover warn about it. Auto Switch skips an account whose login has run out. Click **Renew Login** to sign it in again in its Browser profile without switching Claude Code. An account with no saved login yet shows **Sign In** on its page instead, which does the same. On a card, the orange warning icon of an account with no saved or an expired login is a button: it explains why and offers **Sign In**. In the **no saved login** warning on a profile page or in the popover, clicking an email opens the same. For the account Claude Code uses now, run **/login** in Claude Code instead.", .symbol("clock.badge.exclamationmark", .orange)),
    ]

    static let autoSwitchBlocks: [HelpBlock] = [
        .text("Auto Switch is **on by default**. When the account Claude Code uses reaches a limit, Claude Code moves to another account without a click."),
        .row("**When**: 5h usage reaches **95%** or 7d usage reaches **99%**. Change both, and turn Auto Switch on or off, on the **profile's page** (sidebar › Profiles).", .symbol("gauge.with.dots.needle.67percent", .orange)),
        .row("**Where to**: the account whose weekly quota is closest to going unused, so nothing is wasted. A free Full reset in its last 7 days can bring that date forward (see **Limit Resets**). Near-equal choices are picked at random.", .symbol("target", .teal)),
        .row("**First, critical accounts**: a high critical account takes Claude Code from any account that is not high critical, the home account (bolt) included; the home account comes back after its 5h reset; and a critical account takes Claude Code from an ordinary account that is not the home account. See **Critical Accounts**.", .symbol("flame", .red)),
        .row("**Near a 5h reset**: on the home account or the most critical account, 5h at 95% with 5 minutes or less to its reset waits for the reset when your pace of the last few minutes would not reach 100%, so Claude Code does not leave and come straight back.", .symbol("timer", .blue)),
        .row("**Which accounts**: only the profile's own accounts that are already signed in to Claude Code (through Switch or `/login`), so the switch is instant. It never opens a browser.", .symbol("checkmark.seal", .green)),
        .row("**Several profiles**: each profile runs its own Auto Switch and picks only among its own accounts. An account that is active in another profile in the last 30 minutes (Claude Code wrote a transcript there) is used last, so two profiles rarely share one. Critical accounts, and the home account, may still be shared.", .symbol("folder", .purple)),
        .row("**Excluded accounts**: turn on **Exclude from Auto Switch** on an account's page and Auto Switch never moves Claude Code there (a manual **Switch** still can). It also stops being the home account. Its card shows {sym:nosign} on the Dashboard (the tooltip names the profiles) and in the menu bar popover.", .symbol("nosign")),
        .row("**On failure**: that account is skipped for 10 minutes.", .symbol("clock.arrow.circlepath")),
        .row("**Claude Desktop**: follows the Default profile only, moved only with **Let auto switch move Desktop when it is closed** on, and only while Desktop is closed. A running Desktop stays where it is.", .symbol("macwindow", .mint)),
        .callout(.tip, "Set `CLAUDE_CODE_DISABLE_ACCOUNT_DIALOG` in Claude Code's `settings.json` so a running session takes an auto switch without asking. See **Switch Claude Code**."),
        .callout(.warning, "**Only use Claude Desktop?** Turn Auto Switch off. It watches the account **Claude Code** uses, and Desktop is open while you work, so it never moves Desktop away from a limit. It can still move Claude Code, and a closed Desktop, to an account picked from Claude Code's usage, not yours."),
        .callout(.tip, "**Switch Log** (Tools) lists every switch and every failed attempt, and why nothing happened when no account was available. Claude Desktop rows carry a **Desktop** tag; manual presses of **Switch** are tagged **Manual**."),
    ]

    static let criticalAccountsBlocks: [HelpBlock] = [
        .text("An account is **critical** when its weekly (7d) quota will expire unused even if you keep using it steadily. The app marks it with a flame and, with **Auto Switch** on, moves Claude Code to it as soon as its 5h window is free."),
        .subheading("X: what a 5h window costs"),
        .text("**X** (Dashboard header) is the share of the 7d quota one full 5h window uses, measured every hour from the last 3 days of usage across all accounts. Click it for its history. Until enough history exists it shows **16% (default)**."),
        .subheading("The two levels"),
        .row("**Critical** (orange flame): using **Critical pace** (default 50%) of every 5h window from now to the weekly reset, skipping **Quiet hours** (default 00:00 to 07:00, Asia/Ho_Chi_Minh), the account still ends at or under 100% of 7d.", .symbol("flame", .orange)),
        .row("**High critical** (red flame): even **High critical pace** (default 80%) around the clock, quiet hours included, ends at or under 100%.", .symbol("flame.fill", .red)),
        .callout(.note, "Formula: 7d now + (usable hours left / 5) x pace x X. Usable hours leave out quiet hours for Critical only."),
        .callout(.note, "When a free Full reset expires within 7 days, hours count to the time it should be used by, if that comes before the weekly reset. See **Limit Resets**."),
        .subheading("Who wins"),
        .steps([
            "**High critical**: takes Claude Code from any account that is not high critical, the home account (bolt) included.",
            "**Home account**: comes back after its 5h reset, unless Claude Code is on a high critical account.",
            "**Critical**: takes Claude Code from an ordinary account that is not the home account.",
            "**Thresholds**: the usual 5h/7d switch.",
        ], color: .accentColor),
        .callout(.note, "After a critical switch or a manual **Switch**, Claude Code stays on that account until its 5h window resets, unless a 5h/7d limit or the home account's reset moves it."),
        .subheading("Examples (X = 16%)"),
        .text("**1.** 7d at 55%, 25 usable hours left (5 windows). Critical pace 50% costs 8% per window: 55 + 40 = **95**, so critical, 5% would go unused."),
        .text("**2.** 7d at 60%, reset in 48 hours from 10:00, quiet 00:00 to 07:00: 34 usable hours (6.8 windows) x 8% = 54.4, so 60 + 54.4 = **114.4**: not critical. At 7d 40% it is 94.4: critical."),
        .text("**3.** 7d at 60%, reset in 10 hours. High critical pace 80% costs 12.8% per window: 60 + 25.6 = **85.6**, so high critical. If Claude Code is on the home account, it moves here when this account's 5h window is free."),
        .callout(.tip, "Change the paces, quiet hours and time zone in **Settings › General › Critical Accounts**. Each setting's ⓘ shows another example."),
    ]

    static let pingBlocks: [HelpBlock] = [
        .text("A window only starts counting at your first message. Pinging starts it now, so it resets sooner."),
        .row("**Ping** (account page): sends one short message from that account to start its 5h and 7d windows.", .symbol("hand.tap", .indigo)),
        .row("**Auto Ping** (Settings › General, off by default): after each refresh, pings every active account whose 5h or 7d window is not running.", .symbol("repeat", .indigo)),
        .row("**Ping Log** (Tools): the latest 500 pings and their results.", .symbol("list.bullet.rectangle", .indigo)),
    ]

    static let accountsBlocks: [HelpBlock] = [
        .row("**Add**: **Settings › Accounts** → **Add Account…**. With more than one profile, tick the profiles to add it to under **Add to profiles**; with none ticked it joins Default.", .symbol("plus.circle", .green)),
        .row("**Re-sync**: read a fresh session key from the browser. One account from its page, or every account with **Re-sync All**.", .symbol("arrow.triangle.2.circlepath", .blue)),
        .row("**Pin to Top**: right-click a card, or the toggle on the account page.", .symbol("pin")),
        .row("**Profiles**: the account page lists the profiles the account is in; **Add to Profile** adds it to another. See **Profiles**.", .symbol("folder", .purple)),
        .row("**Remove**: the trash icon in **Settings › Accounts**, or **Remove Account…** on the account page.", .symbol("trash", .red)),
        .callout(.note, "Account names come from the account's email (or the Browser profile name) and update on each sync. **Settings › Accounts** names the browser and the profile each session key is read from, for example Google Chrome profile \"Profile 1\"."),
    ]

    static let refreshUpdatesBlocks: [HelpBlock] = [
        .row("**Open at login** (Settings › General): off by default. When on, macOS starts the app in the menu bar after you log in. It follows System Settings › General › **Login Items**, so you can change it there too.", .symbol("power")),
        .row("**Auto Refresh** (Settings › General): keeps usage current, every 1 to 60 minutes.", .symbol("arrow.clockwise")),
        .row("**Auto-update daily**: checks GitHub once a day and installs new releases. **Check for Updates** checks right now.", .symbol("arrow.down.circle")),
    ]

    static let troubleshootingBlocks: [HelpBlock] = [
        .faq(question: "\"No Browser profiles found\" when adding",
             answer: "Make sure you are signed in to claude.ai in that browser, pick the right browser at the top, then click **Retry Scan**."),
        .faq(question: "A card says \"Session expired\"",
             answer: "Click **Re-sync**. If the Browser profile named on the card is signed out, Re-sync opens it on claude.ai: sign in there, then click **Re-sync** again. For a pasted key, Re-sync opens **Paste a session key**: paste a new one there."),
        .faq(question: "Re-sync says macOS blocked the app",
             answer: "macOS 27 blocks apps from reading a browser's data until you allow it, and shows a \"Data Access Blocked\" notice. Re-sync opens System Settings › Privacy & Security › **Files & Folders**: under ClaudeDashboard, turn on the browser (for example Google Chrome), then click **Re-sync** again. Adding accounts by scanning needs the same switch. **Full Disk Access** works too, but allows far more."),
        .faq(question: "Switch asks me to run /login",
             answer: "Claude Code lost that login. Run `/login` in Claude Code and sign in with that account."),
        .faq(question: "Switch is refused",
             answer: "Claude Code is signed in to an account that is not on the dashboard. Add that account first so its login is kept safe."),
        .faq(question: "Claude Code asks about the account after a switch",
             answer: "A running session saw its account change. Add `\"CLAUDE_CODE_DISABLE_ACCOUNT_DIALOG\": \"1\"` under `\"env\"` in the profile's `settings.json`; see **Switch Claude Code**."),
        .faq(question: "Claude Desktop was not switched",
             answer: "Desktop must be closed to switch: agree to **Close and Switch**, or close it and use **Switch Desktop to this account**. If Desktop is signed in to an account that is not on the dashboard, add that account first. The switch message says which case it was."),
        .faq(question: "Auto Switch did nothing",
             answer: "Check **Switch Log**. Usually no account was ready: switch to each account once by hand, or every other account is also at its limit. Within 5 minutes of a 5h reset, the home or most critical account waits for the reset on purpose."),
        .faq(question: "Usage is not updating",
             answer: "Click **Refresh** and check **Auto Refresh** in Settings › General. Expired accounts are skipped until you re-sync them."),
        .faq(question: "macOS blocks the app on first launch",
             answer: "Open **System Settings › Privacy & Security**, scroll down and click **Open Anyway**. Or right-click the app in Finder and choose **Open**."),
    ]
}
