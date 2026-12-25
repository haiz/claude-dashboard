//! The Help pane's content and search, ported from macOS `HelpContent.swift` and
//! `HelpSearch.swift` with the Windows wording (tray instead of menu bar, extension instead
//! of Keychain). Text is inline Markdown (`**bold**`, `` `code` ``); `{sym:name}` puts an icon
//! inline. The ids are the contract for `tips::Tip::help_topic`. Keep the wording in step with
//! the UI labels it names.

/// A system colour, resolved by `ui::help`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tint {
    Accent,
    Secondary,
    Blue,
    Brown,
    Cyan,
    Gray,
    Green,
    Indigo,
    Mint,
    Orange,
    Pink,
    Purple,
    Red,
    Teal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Callout {
    Tip,
    Note,
    Warning,
}

/// The small picture of a [`Block::Row`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Visual {
    Symbol(&'static str, Tint),
    Badge(&'static str, Tint),
    Dot(Tint),
    UsageGradient,
    FullResetBadge,
}

/// One piece of a Help topic.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Block {
    Text(&'static str),
    Subheading(&'static str),
    Steps(&'static [&'static str], Tint),
    Row(&'static str, Visual),
    Callout(Callout, &'static str),
    Faq(&'static str, &'static str),
    /// Monospaced text with a Copy button.
    Code(&'static str),
    /// A live 5h ring beside these paragraphs.
    RingDemo(&'static [&'static str]),
    BurnRateScale,
}

impl Block {
    /// The plain text a reader sees, for search.
    pub fn search_text(&self) -> String {
        match self {
            Block::Text(t) | Block::Subheading(t) | Block::Callout(_, t) | Block::Code(t) | Block::Row(t, _) => plain(t),
            Block::Steps(s, _) | Block::RingDemo(s) => s.iter().map(|t| plain(t)).collect::<Vec<_>>().join(" "),
            Block::Faq(q, a) => format!("{} {}", plain(q), plain(a)),
            Block::BurnRateScale => String::new(),
        }
    }
}

pub struct Topic {
    pub id: &'static str,
    pub title: &'static str,
    pub subtitle: &'static str,
    pub icon: &'static str,
    pub tint: Tint,
    pub blocks: &'static [Block],
}

/// The settings that keep a running Claude Code session from asking about a switch.
const ACCOUNT_DIALOG_SNIPPET: &str = "{\n  \"env\": {\n    \"CLAUDE_CODE_DISABLE_ACCOUNT_DIALOG\": \"1\"\n  }\n}";

/// Every topic, in display order.
pub const TOPICS: &[Topic] = &[
    Topic {
        id: "getting-started",
        title: "Getting Started",
        subtitle: "Add your first account in under a minute.",
        icon: "sparkles",
        tint: Tint::Blue,
        blocks: &[
            Block::Text("Claude Dashboard reads your claude.ai sessions straight from your browser. No passwords, nothing to type."),
            Block::Steps(&["Sign in to claude.ai in **Chrome, Chrome Dev, Brave or Edge**. Use one Browser profile per account.", "Open **Settings › Accounts** and click **Add Account…**", "On the **Extension** tab, install the extension in each Browser profile; or on **Scan**, pick your browser, check the accounts it finds, then click **Add Selected**."], Tint::Accent),
            Block::Callout(Callout::Tip, "Scan cannot read profiles that use Chrome's app-bound (`v20`) cookies. For those, use the **Extension** tab."),
            Block::Callout(Callout::Note, "No browser session? In the same window, open **Paste a key** and paste the account's claude.ai `sessionKey` cookie."),
        ],
    },
    Topic {
        id: "reading-a-card",
        title: "Reading a Card",
        subtitle: "What the rings, colors, animals and badges mean.",
        icon: "gauge",
        tint: Tint::Purple,
        blocks: &[
            Block::RingDemo(&["**Big ring**: how much of the window you have used, with the percentage inside.", "**Small ring**: time until the window resets. One segment per hour (5h) or per day (7d). It turns green as the reset gets close.", "**Animal**: how fast you are burning (see below). It takes turns with the percentage inside the 5h ring while that usage changed in the last 10 minutes and is below 100%. Off by default; turn on **Show burn-rate animals** in Settings > General."]),
            Block::Subheading("The windows"),
            Block::Row("**5-hour window**: usage in the current 5-hour session.", Visual::Badge("5h", Tint::Secondary)),
            Block::Row("**7-day window**: your weekly usage across all models.", Visual::Badge("7d", Tint::Secondary)),
            Block::Row("**Fable**: weekly Fable usage. Shown only when your plan has a Fable limit; it resets together with 7d.", Visual::Badge("F", Tint::Secondary)),
            Block::Row("**Color** goes from green (plenty left) to red (almost out).", Visual::UsageGradient),
            Block::Subheading("Burn rate: time until you hit 100% at the current pace"),
            Block::BurnRateScale,
            Block::Subheading("Badges on a card"),
            Block::Row("**Active in Claude Code**: the account Claude Code is using right now. With several profiles, a chip on the card names each profile where it is active.", Visual::Dot(Tint::Green)),
            Block::Row("**Plan**: Pro, Max (the API does not say 5x or 20x), Team, Enterprise or Free. An account whose plan cannot be told keeps the last one shown.", Visual::Badge("Pro", Tint::Blue)),
            Block::Row("**Pinned**: always at the top of the list, and the account shown on the tray icon while it belongs to the selected profile.", Visual::Symbol("pin-fill", Tint::Secondary)),
            Block::Row("**Home after reset**: Claude Code comes back here each time this account's 5h limit resets. Set per profile, and shown only while that profile's Auto Switch is on; turning it off keeps your choice.", Visual::Symbol("bolt-fill", Tint::Orange)),
            Block::Row("**Flame**: orange when the account is critical, red when high critical: its weekly quota will go unused. Hover for the numbers.", Visual::Symbol("flame-fill", Tint::Red)),
            Block::Row("**X** (Dashboard header): what a full 5h window costs of the 7d quota. Click for its history.", Visual::Symbol("overview", Tint::Orange)),
            Block::Row("**Session expired**: sign in again in the browser, then **Re-sync**.", Visual::Symbol("warn", Tint::Orange)),
            Block::Row("**In no profile** (dimmed card, last in the list): the account belongs to no Claude Code profile, so Auto Switch never picks it. See **Profiles**.", Visual::Symbol("user-minus", Tint::Secondary)),
            Block::Callout(Callout::Note, "The tray icon shows the 5h usage of the selected profile's pinned account, else its active account, else its top account by burn rate (each preferring an account with usage). Hover it for the time left until reset. When that account's last 3 refreshes all failed, or its session expired, a red sync mark replaces the ring; its tooltip and the flyout say when it last synced."),
        ],
    },
    Topic {
        id: "limit-resets",
        title: "Limit Resets",
        subtitle: "The ↻ badge beside 7d and F.",
        icon: "refresh",
        tint: Tint::Blue,
        blocks: &[
            Block::Row("**Limit resets**: claude.ai sometimes gives an account free resets of its limits. A badge beside **7d** counts Full resets (they clear the 5h and 7d windows); a badge beside **F** counts Fable resets. The account page lists each kind with its expiry. A badge turns red when its resets expire in under 7 days. Resets are used on claude.ai: **Open Usage Page** in that section opens its usage page in the browser the account signs in with. This app only shows resets and never resets a limit.", Visual::FullResetBadge),
            Block::Row("**When to use a Full reset**: it empties 5h and 7d but keeps the weekly reset time, so burn 7d first, then use it while enough of the week is left. In its last 7 days the badge's tooltip and the account page say what to do: **Keep it for now** (the week resets by itself first), **Burn 7d first**, or **Use it now**. When it is time, the badge reads **now** and a Windows notification opens the account's usage page. Auto Switch and the flame count down to the time the reset should be used, which can be earlier than the date shown so the refilled 7d still has time to burn.", Visual::Symbol("hourglass", Tint::Red)),
        ],
    },
    Topic {
        id: "finding-your-way",
        title: "Finding Your Way",
        subtitle: "The tray flyout and the main window.",
        icon: "menubar",
        tint: Tint::Gray,
        blocks: &[
            Block::Subheading("Tray flyout"),
            Block::Row("**Refresh**: fetch the latest usage for every account.", Visual::Symbol("refresh", Tint::Secondary)),
            Block::Row("**Open window**: the full dashboard.", Visual::Symbol("expand", Tint::Secondary)),
            Block::Row("**Help**: this page.", Visual::Symbol("help", Tint::Secondary)),
            Block::Row("**Settings**: profiles, accounts, refresh, Auto Ping, Claude Desktop, updates.", Visual::Symbol("gear", Tint::Secondary)),
            Block::Row("**Quit** (bottom left). The shown profile's **Auto switch** toggle sits bottom right. **Right-click** the tray icon for **Open Dashboard**, **Refresh** and **Quit**.", Visual::Symbol("power", Tint::Secondary)),
            Block::Row("**Profile** tabs (shown once you have more than one profile): choose which profile the cards and the toggle show. A tab click only browses; the star marks the selected profile, the one the tray icon follows.", Visual::Symbol("folder", Tint::Secondary)),
            Block::Subheading("Main window sidebar"),
            Block::Row("**Usage**: Dashboard (all cards) and Overview (all accounts, or one profile's, on one chart).", Visual::Symbol("grid", Tint::Blue)),
            Block::Row("**Profiles**: one page per Claude Code profile, with its launch line, its accounts and its Auto Switch. The **+** beside the heading adds a profile. See **Profiles**.", Visual::Symbol("folder", Tint::Purple)),
            Block::Row("**Accounts**: one page per account, with its current usage next to the name. The **+** beside the heading adds an account.", Visual::Symbol("person", Tint::Teal)),
            Block::Row("**Tools**: Ping Log, Switch Log and Help.", Visual::Symbol("wrench", Tint::Indigo)),
            Block::Row("**Settings**: Profiles, Accounts and General.", Visual::Symbol("gear", Tint::Gray)),
            Block::Callout(Callout::Tip, "Click any ring to open that account's page on that window's chart. **Right-click** a card to pin it to the top."),
            Block::Callout(Callout::Tip, "Looking for something? Type in the search field at the top of Help (**Ctrl+F**). **Esc** clears it."),
        ],
    },
    Topic {
        id: "charts",
        title: "Charts",
        subtitle: "Look back at how each account was used.",
        icon: "overview",
        tint: Tint::Orange,
        blocks: &[
            Block::Text("Each account page has a **History** chart."),
            Block::Row("**Window**: pick 5h, 7d or Fable.", Visual::Symbol("split3", Tint::Secondary)),
            Block::Row("**Range**: the last 5h, 24h, 3d, 7d or 30d.", Visual::Badge("24h", Tint::Secondary)),
            Block::Row("**Pan / zoom**: drag the chart to move through time; the mode button changes what a drag does.", Visual::Symbol("move", Tint::Secondary)),
            Block::Row("**Reset cycles**: click one to show only that cycle; **Show All** brings back the rest.", Visual::Symbol("list", Tint::Secondary)),
            Block::Row("**Measure**: click two points to see how much usage changed between them.", Visual::Symbol("ruler", Tint::Secondary)),
            Block::Row("**Time span**: beside Avg, the start and end of the visible range (\"now\" at the live edge). On the 5h chart over 5h or less, or the 7d chart over 7d or less, with no reset in between, it also shows the usage at each end when they differ, e.g. 14:02 2% → now 9%.", Visual::Symbol("history", Tint::Secondary)),
            Block::Callout(Callout::Tip, "**Overview** puts every account on one chart, or only one profile's: pick it in the menu at the top, or press Overview on a profile's page. Click an account in the legend to show or hide it."),
            Block::Row("**Usage | Speed**: on Overview, Speed shows how fast each shown account and their bold Total use their limit per step (6, 10, 20 or 30 min), in Max-equivalent %/h: a Pro account counts a tenth, Max 20x double.", Visual::Symbol("gauge", Tint::Secondary)),
        ],
    },
    Topic {
        id: "switch-claude-code",
        title: "Switch Claude Code",
        subtitle: "Move Claude Code to another account in one click.",
        icon: "swap",
        tint: Tint::Pink,
        blocks: &[
            Block::Text("Click {sym:swap} on a card, or **Switch** on the account page, then confirm. Claude Code now uses that account. With several profiles, the Switch acts on a profile: pick which one from the menu, or use the button on that profile's page."),
            Block::Subheading("The first time for an account"),
            Block::Steps(&["The app opens **that account's own Browser profile** on Claude's sign-in page.", "Sign in and click **Authorize**.", "The switch finishes by itself. From then on it is instant, no browser, for about 30 days."], Tint::Pink),
            Block::Row("**Switch after reset**: tick {sym:bolt} on a card (or the toggle on its page) to move Claude Code there each time its 5h limit resets. The tick stays until you untick it, and the active account can be ticked too. Only one account per profile can be ticked.", Visual::Symbol("bolt", Tint::Orange)),
            Block::Subheading("Switching while Claude Code is running"),
            Block::Text("A Claude Code session that is already running notices when its account changes and asks you about it. To let a **Switch** or an **Auto Switch** take over without that question, set `CLAUDE_CODE_DISABLE_ACCOUNT_DIALOG` to `\"1\"` in Claude Code's `settings.json`:"),
            Block::Code(ACCOUNT_DIALOG_SNIPPET),
            Block::Steps(&["Open `~/.claude/settings.json` (create it if it is missing). For another profile, use `settings.json` in that profile's folder, for example `~/.claude-work/settings.json`.", "If the file already has an `\"env\"` block, add only the `\"CLAUDE_CODE_DISABLE_ACCOUNT_DIALOG\": \"1\"` line inside it; keep the rest of the file as it is.", "Save the file. Claude Code sessions you start from then on take a switch without asking."], Tint::Pink),
            Block::Callout(Callout::Tip, "Run Claude Code from more than one config folder? See **Profiles**."),
        ],
    },
    Topic {
        id: "profiles",
        title: "Profiles",
        subtitle: "Use several Claude Code folders side by side.",
        icon: "folder",
        tint: Tint::Purple,
        blocks: &[
            Block::Text("A **profile** is one Claude Code folder (`CLAUDE_CONFIG_DIR`). **Default** is `~/.claude`. Add more in **Settings › Profiles**, or let the app find existing `~/.claude-*` folders there."),
            Block::Row("**One login per account, per profile**: the first switch to an account in a new profile opens its Browser profile so you sign in once. After that, one account can be used in several profiles at once.", Visual::Symbol("users", Tint::Purple)),
            Block::Row("**Accounts in no profile**: use **Remove from profile** in a card's menu on the profile's page, even for Default or the profile's active account (Claude Code there first switches to another ready member, named in the dialog: one with room left, else the used-up one that resets soonest, with its reset time; if every other member is excluded or needs a sign-in, it stays signed in and the page warns until you switch it). An account in no profile stays out of every profile, shows dimmed and last, and is never used by Auto Switch. New accounts join Default unless you tick other profiles when adding.", Visual::Symbol("user-minus", Tint::Purple)),
            Block::Row("**An account's profiles**: the **Profiles** box on an account's page lists every profile it belongs to (click one to open it), or says it is in no profile. **Add to Profile** adds it to another one; a profile page can add accounts too.", Visual::Symbol("user-plus", Tint::Purple)),
            Block::Row("**Launch line**: start Claude Code for a profile with the line shown on its page, for example `CLAUDE_CONFIG_DIR=~/.claude-work claude`. Plain `claude` uses Default. A new folder works before Claude Code ever ran in it: the first switch creates its `.claude.json`.", Visual::Symbol("terminal", Tint::Purple)),
            Block::Row("**Tray icon**: shows the selected profile's account. Select a profile with **Set as Selected** on its page, or the star in Settings > Profiles.", Visual::Symbol("menubar", Tint::Gray)),
            Block::Row("**Auto Switch**: set per profile, on each profile's page. Within the same health tier it prefers accounts that are not busy in another profile; critical accounts may be shared.", Visual::Symbol("swap-v", Tint::Teal)),
            Block::Row("**No question on switch**: each profile reads its own `settings.json`, so add `CLAUDE_CODE_DISABLE_ACCOUNT_DIALOG` to every profile folder you use. See **Switch Claude Code**.", Visual::Symbol("bubble", Tint::Pink)),
            Block::Callout(Callout::Warning, "Never copy credentials between folders by hand. Two copies of one login sign each other out."),
        ],
    },
    Topic {
        id: "switch-claude-desktop",
        title: "Switch Claude Desktop",
        subtitle: "Move Claude Desktop along with Claude Code.",
        icon: "window",
        tint: Tint::Mint,
        blocks: &[
            Block::Text("Turn on **Switch Claude Desktop with Switch** in **Settings › General › Claude Desktop** (off by default). **Switch** then moves Claude Desktop to the same account as Claude Code."),
            Block::Row("**Desktop open**: the confirm box gets **Switch Claude Desktop too**, already ticked. Desktop must be closed to switch, so the app asks first: **Close and Switch** quits it (unsaved work in Desktop may be lost). Untick the box to move only Claude Code.", Visual::Symbol("window", Tint::Mint)),
            Block::Row("**Desktop closed**: it is switched straight away, with no question. Open it and it starts on the new account.", Visual::Symbol("moon", Tint::Secondary)),
            Block::Subheading("The first time for an account"),
            Block::Text("Claude Desktop gets **its own login**, separate from Claude Code's, so the two never sign each other out. The first switch to an account opens its Browser profile once more: sign in and click **Authorize**. After that it is instant for about 30 days, and each refresh keeps Desktop's login fresh."),
            Block::Row("**Switch Desktop to this account**: on the page of the account Claude Code uses, shown when Desktop is on another account. Use it to move Desktop later, for example after unticking the box mid-conversation.", Visual::Symbol("swap", Tint::Mint)),
            Block::Row("**Let auto switch move Desktop when it is closed** (off by default): an auto switch also moves Desktop, only while Desktop is closed and only to an account Desktop has signed in to before. A running Desktop is never quit.", Visual::Symbol("swap-v", Tint::Teal)),
            Block::Callout(Callout::Note, "If Desktop is signed in to an account that is not on the dashboard, the switch leaves Desktop alone so that login is not lost. Add that account first."),
            Block::Subheading("Recommended: Claude Code and Claude Desktop"),
            Block::Steps(&["Turn on **Switch Claude Desktop with Switch** and **Let auto switch move Desktop when it is closed**. Keep **Auto Switch** on.", "Once, while you have a few minutes, **Switch** to each account with **Switch Claude Desktop too** ticked and authorize it. Auto switch can then move Desktop to any of them without a browser.", "Quit Desktop when you step away. An auto switch then moves it too, so it opens on the same account as Claude Code.", "Mid-conversation in Desktop? Untick **Switch Claude Desktop too** and move it later with **Switch Desktop to this account**."], Tint::Mint),
            Block::Subheading("Recommended: Claude Desktop only"),
            Block::Steps(&["Turn **Auto Switch** off: it follows Claude Code's account, not Desktop's (see **Auto Switch**). Leave **Let auto switch move Desktop when it is closed** off too.", "Turn on **Switch Claude Desktop with Switch**. **Switch** also moves Claude Code; that does no harm if you don't use it.", "**Pin** the account Desktop uses (right-click its card): the tray icon then shows its 5h usage, so you see a limit coming.", "Switch to each account once ahead of time. The first time asks you to authorize twice, once for Claude Code and once for Desktop; later switches need no browser.", "Before you press **Switch**, finish or save what you are doing in Desktop, then close it yourself."], Tint::Mint),
            Block::Callout(Callout::Tip, "Add accounts from the browser, not with a pasted key: the first switch needs the account's own Browser profile. About once a month an account's login runs out and its next switch opens the browser again; that is expected."),
            Block::Row("**Login expiring**: from 7 days before an account's login runs out, the profile page and the flyout warn about it. Auto Switch skips an account whose login has run out. Click **Renew Login** to sign it in again in its Browser profile without switching Claude Code. An account with no saved login yet shows **Sign In** on its page instead, which does the same. On a card, the orange warning icon of an account with no saved or an expired login is a button: it explains why and offers **Sign In**. In the **no saved login** warning on a profile page or in the flyout, clicking an email opens the same. For the account Claude Code uses now, run **/login** in Claude Code instead.", Visual::Symbol("clock-alert", Tint::Orange)),
        ],
    },
    Topic {
        id: "auto-switch",
        title: "Auto Switch",
        subtitle: "Let the app switch before you hit a limit.",
        icon: "swap-v",
        tint: Tint::Teal,
        blocks: &[
            Block::Text("Auto Switch is **on by default**. When the account Claude Code uses reaches a limit, Claude Code moves to another account without a click."),
            Block::Row("**When**: 5h usage reaches **95%** or 7d usage reaches **99%**. Change both, and turn Auto Switch on or off, on the **profile's page** (sidebar › Profiles).", Visual::Symbol("gauge", Tint::Orange)),
            Block::Row("**Where to**: the account whose weekly quota is closest to going unused, so nothing is wasted. A free Full reset in its last 7 days can bring that date forward (see **Limit Resets**). Near-equal choices are picked at random.", Visual::Symbol("info", Tint::Teal)),
            Block::Row("**First, critical accounts**: a high critical account takes Claude Code from any account that is not high critical, the home account (bolt) included; the home account comes back after its 5h reset; and a critical account takes Claude Code from an ordinary account that is not the home account. See **Critical Accounts**.", Visual::Symbol("flame", Tint::Red)),
            Block::Row("**Near a 5h reset**: on the home account or the most critical account, 5h at 95% with 5 minutes or less to its reset waits for the reset when your pace of the last few minutes would not reach 100%, so Claude Code does not leave and come straight back.", Visual::Symbol("history", Tint::Blue)),
            Block::Row("**Which accounts**: only the profile's own accounts that are already signed in to Claude Code (through Switch or `/login`), so the switch is instant. It never opens a browser.", Visual::Symbol("seal", Tint::Green)),
            Block::Row("**Several profiles**: each profile runs its own Auto Switch and picks only among its own accounts. An account that is active in another profile in the last 30 minutes (Claude Code wrote a transcript there) is used last, so two profiles rarely share one. Critical accounts, and the home account, may still be shared.", Visual::Symbol("folder", Tint::Purple)),
            Block::Row("**Excluded accounts**: turn on **Exclude from Auto Switch** on an account's page and Auto Switch never moves Claude Code there (a manual **Switch** still can). It also stops being the home account. Its card shows {sym:ban} on the Dashboard (the tooltip names the profiles) and in the tray flyout.", Visual::Symbol("ban", Tint::Secondary)),
            Block::Row("**On failure**: that account is skipped for 10 minutes.", Visual::Symbol("history", Tint::Secondary)),
            Block::Row("**Claude Desktop**: follows the Default profile only, moved only with **Let auto switch move Desktop when it is closed** on, and only while Desktop is closed. A running Desktop stays where it is.", Visual::Symbol("window", Tint::Mint)),
            Block::Callout(Callout::Tip, "Set `CLAUDE_CODE_DISABLE_ACCOUNT_DIALOG` in Claude Code's `settings.json` so a running session takes an auto switch without asking. See **Switch Claude Code**."),
            Block::Callout(Callout::Warning, "**Only use Claude Desktop?** Turn Auto Switch off. It watches the account **Claude Code** uses, and Desktop is open while you work, so it never moves Desktop away from a limit. It can still move Claude Code, and a closed Desktop, to an account picked from Claude Code's usage, not yours."),
            Block::Callout(Callout::Tip, "**Switch Log** (Tools) lists every switch and every failed attempt, and why nothing happened when no account was available. Claude Desktop rows carry a **Desktop** tag; manual presses of **Switch** are tagged **Manual**."),
        ],
    },
    Topic {
        id: "critical-accounts",
        title: "Critical Accounts",
        subtitle: "Spend weekly quota before it expires unused.",
        icon: "flame",
        tint: Tint::Red,
        blocks: &[
            Block::Text("An account is **critical** when its weekly (7d) quota will expire unused even if you keep using it steadily. The app marks it with a flame and, with **Auto Switch** on, moves Claude Code to it as soon as its 5h window is free."),
            Block::Subheading("X: what a 5h window costs"),
            Block::Text("**X** (Dashboard header) is the share of the 7d quota one full 5h window uses, measured every hour from the last 3 days of usage across all accounts. Click it for its history. Until enough history exists it shows **16% (default)**."),
            Block::Subheading("The two levels"),
            Block::Row("**Critical** (orange flame): using **Critical pace** (default 50%) of every 5h window from now to the weekly reset, skipping **Quiet hours** (default 00:00 to 07:00, Asia/Ho_Chi_Minh), the account still ends at or under 100% of 7d.", Visual::Symbol("flame", Tint::Orange)),
            Block::Row("**High critical** (red flame): even **High critical pace** (default 80%) around the clock, quiet hours included, ends at or under 100%.", Visual::Symbol("flame-fill", Tint::Red)),
            Block::Callout(Callout::Note, "Formula: 7d now + (usable hours left / 5) x pace x X. Usable hours leave out quiet hours for Critical only."),
            Block::Callout(Callout::Note, "When a free Full reset expires within 7 days, hours count to the time it should be used by, if that comes before the weekly reset. See **Limit Resets**."),
            Block::Subheading("Who wins"),
            Block::Steps(&["**High critical**: takes Claude Code from any account that is not high critical, the home account (bolt) included.", "**Home account**: comes back after its 5h reset, unless Claude Code is on a high critical account.", "**Critical**: takes Claude Code from an ordinary account that is not the home account.", "**Thresholds**: the usual 5h/7d switch."], Tint::Accent),
            Block::Callout(Callout::Note, "After a critical switch or a manual **Switch**, Claude Code stays on that account until its 5h window resets, unless a 5h/7d limit or the home account's reset moves it."),
            Block::Subheading("Examples (X = 16%)"),
            Block::Text("**1.** 7d at 55%, 25 usable hours left (5 windows). Critical pace 50% costs 8% per window: 55 + 40 = **95**, so critical, 5% would go unused."),
            Block::Text("**2.** 7d at 60%, reset in 48 hours from 10:00, quiet 00:00 to 07:00: 34 usable hours (6.8 windows) x 8% = 54.4, so 60 + 54.4 = **114.4**: not critical. At 7d 40% it is 94.4: critical."),
            Block::Text("**3.** 7d at 60%, reset in 10 hours. High critical pace 80% costs 12.8% per window: 60 + 25.6 = **85.6**, so high critical. If Claude Code is on the home account, it moves here when this account's 5h window is free."),
            Block::Callout(Callout::Tip, "Change the paces, quiet hours and time zone in **Settings › General › Critical Accounts**. Each setting's ⓘ shows another example."),
        ],
    },
    Topic {
        id: "ping",
        title: "Ping",
        subtitle: "Start a usage window now so it resets sooner.",
        icon: "radio",
        tint: Tint::Indigo,
        blocks: &[
            Block::Text("A window only starts counting at your first message. Pinging starts it now, so it resets sooner."),
            Block::Row("**Ping** (account page): sends one short message from that account to start its 5h and 7d windows.", Visual::Symbol("tap", Tint::Indigo)),
            Block::Row("**Auto Ping** (Settings › General, off by default): after each refresh, pings every active account whose 5h or 7d window is not running.", Visual::Symbol("cycle", Tint::Indigo)),
            Block::Row("**Ping Log** (Tools): the latest 500 pings and their results.", Visual::Symbol("list-rect", Tint::Indigo)),
        ],
    },
    Topic {
        id: "managing-accounts",
        title: "Managing Accounts",
        subtitle: "Add, re-sync, pin and remove accounts.",
        icon: "users",
        tint: Tint::Green,
        blocks: &[
            Block::Row("**Add**: **Settings › Accounts** → **Add Account…**. With more than one profile, tick the profiles to add it to under **Add to profiles**; with none ticked it joins Default.", Visual::Symbol("plus-circle", Tint::Green)),
            Block::Row("**Re-sync**: read a fresh session key from the browser. One account from its page, or every account with **Re-sync All**.", Visual::Symbol("cycle", Tint::Blue)),
            Block::Row("**Pin to Top**: right-click a card, or the toggle on the account page.", Visual::Symbol("pin", Tint::Secondary)),
            Block::Row("**Profiles**: the account page lists the profiles the account is in; **Add to Profile** adds it to another. See **Profiles**.", Visual::Symbol("folder", Tint::Purple)),
            Block::Row("**Remove**: the trash icon in **Settings › Accounts**, or **Remove Account…** on the account page.", Visual::Symbol("trash", Tint::Red)),
            Block::Callout(Callout::Note, "Account names come from the account's email (or the Browser profile name) and update on each sync. **Settings › Accounts** names the browser and the profile each session key is read from, for example Google Chrome profile \"Profile 1\"."),
        ],
    },
    Topic {
        id: "refresh-updates",
        title: "Refresh & Updates",
        subtitle: "Keep usage and the app up to date.",
        icon: "refresh",
        tint: Tint::Cyan,
        blocks: &[
            Block::Row("**Open at login** (Settings › General): off by default. When on, Windows starts the app in the tray after you sign in. It follows Task Manager › **Startup apps**, so you can change it there too.", Visual::Symbol("power", Tint::Secondary)),
            Block::Row("**Auto Refresh** (Settings › General): keeps usage current, every 1 to 60 minutes.", Visual::Symbol("refresh", Tint::Secondary)),
            Block::Row("**Auto-update daily**: checks GitHub once a day and installs new releases (the MSI installed under `%LOCALAPPDATA%\\Programs\\ClaudeDashboard`). **Check for Updates** checks right now.", Visual::Symbol("arrow-down-circle", Tint::Secondary)),
        ],
    },
    Topic {
        id: "troubleshooting",
        title: "Troubleshooting",
        subtitle: "Common problems and how to fix them.",
        icon: "wrench",
        tint: Tint::Brown,
        blocks: &[
            Block::Faq("\"No Browser profiles found\" when adding", "Make sure you are signed in to claude.ai in that browser, pick the right browser at the top, then click **Retry Scan**. A profile that uses app-bound (`v20`) cookies cannot be read: use the **Extension** tab for it."),
            Block::Faq("A card says \"Session expired\"", "Click **Re-sync**. If the Browser profile named on the card is signed out, Re-sync opens it on claude.ai: sign in there, then click **Re-sync** again. For an extension account, the extension sends the new key once you are signed in. For a pasted key, Re-sync opens **Paste a key**: paste a new one there."),
            Block::Faq("Switch asks me to run /login", "Claude Code lost that login. Run `/login` in Claude Code and sign in with that account."),
            Block::Faq("Switch is refused", "Claude Code is signed in to an account that is not on the dashboard. Add that account first so its login is kept safe."),
            Block::Faq("Claude Code asks about the account after a switch", "A running session saw its account change. Add `\"CLAUDE_CODE_DISABLE_ACCOUNT_DIALOG\": \"1\"` under `\"env\"` in the profile's `settings.json`; see **Switch Claude Code**."),
            Block::Faq("Claude Desktop was not switched", "Desktop must be closed to switch: agree to **Close and Switch**, or close it and use **Switch Desktop to this account**. If Desktop is signed in to an account that is not on the dashboard, add that account first. The switch message says which case it was."),
            Block::Faq("Auto Switch did nothing", "Check **Switch Log**. Usually no account was ready: switch to each account once by hand, or every other account is also at its limit. Within 5 minutes of a 5h reset, the home or most critical account waits for the reset on purpose."),
            Block::Faq("Usage is not updating", "Click **Refresh** and check **Auto Refresh** in Settings › General. Expired accounts are skipped until you re-sync them."),
            Block::Faq("The extension shows a red !", "The bridge (`claude-dashboard-bridge.exe`) is missing or reported an error. Reinstall the app, then reload the extension."),
            Block::Faq("The window is gone after closing it", "Closing the window keeps the app in the tray. Left-click the tray icon, or right-click it and choose **Open Dashboard**."),
        ],
    },
];

/// The text a reader sees: Markdown marks and `{sym:name}` tokens removed, spaces collapsed.
pub fn plain(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(i) = rest.find("{sym:") {
        let Some(end) = rest[i..].find('}') else { break };
        out.push_str(&rest[..i]);
        rest = &rest[i + end + 1..];
    }
    out.push_str(rest);
    out.replace("**", "").replace('`', "").split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The words of a query; an empty list means "show everything".
pub fn terms(query: &str) -> Vec<String> {
    query.split_whitespace().map(fold).collect()
}

/// Lower case without Latin accents, one char in, one char out, so match positions in the
/// folded text are char positions in the original.
pub fn fold(text: &str) -> String {
    text.chars()
        .map(|c| {
            let c = c.to_lowercase().next().unwrap_or(c);
            match c {
                'à'..='å' | 'ā' | 'ă' => 'a',
                'ç' | 'ć' | 'č' => 'c',
                'đ' => 'd',
                'è'..='ë' | 'ē' | 'ě' => 'e',
                'ì'..='ï' | 'ī' | 'ĩ' => 'i',
                'ñ' => 'n',
                'ò'..='ö' | 'ō' | 'ơ' => 'o',
                'ù'..='ü' | 'ū' | 'ũ' | 'ư' => 'u',
                'ý' | 'ÿ' => 'y',
                _ => c,
            }
        })
        .collect()
}

/// Whether every (folded) term appears in `text`, ignoring case and accents.
fn matches(text: &str, terms: &[String]) -> bool {
    let t = fold(text);
    terms.iter().all(|w| t.contains(w.as_str()))
}

/// The blocks of one topic that match. `context` (the topic title) counts toward every block;
/// a matching block brings its subheading, a matching subheading keeps its whole section.
fn filter(blocks: &'static [Block], context: &str, terms: &[String]) -> Vec<&'static Block> {
    let mut kept = Vec::new();
    let (mut heading, mut heading_matched, mut heading_kept) = (None, false, false);
    for b in blocks {
        let hit = matches(&format!("{context} {}", b.search_text()), terms);
        let is_heading = matches!(b, Block::Subheading(_));
        if is_heading {
            (heading, heading_matched, heading_kept) = (Some(b), hit, false);
        }
        if !heading_matched && !hit {
            continue;
        }
        if let Some(h) = heading.filter(|_| !heading_kept) {
            kept.push(h);
            heading_kept = true;
        }
        if !is_heading {
            kept.push(b);
        }
    }
    kept
}

/// The topics to show for `query`, in display order, each with the blocks to show. A topic
/// whose title or subtitle holds every word is shown whole.
pub fn search(query: &str) -> Vec<(&'static Topic, Vec<&'static Block>)> {
    let words = terms(query);
    TOPICS
        .iter()
        .filter_map(|t| {
            if words.is_empty() || matches(&format!("{} {}", t.title, t.subtitle), &words) {
                return Some((t, t.blocks.iter().collect()));
            }
            let blocks = filter(t.blocks, t.title, &words);
            (!blocks.is_empty()).then_some((t, blocks))
        })
        .collect()
}

/// Char ranges of `text` covered by a term, merged, for the highlight.
pub fn highlights(text: &str, terms: &[String]) -> Vec<std::ops::Range<usize>> {
    let hay: Vec<char> = fold(text).chars().collect();
    let mut on = vec![false; hay.len()];
    for t in terms.iter().filter(|t| !t.is_empty()) {
        let needle: Vec<char> = t.chars().collect();
        for i in 0..=hay.len().saturating_sub(needle.len()) {
            if hay[i..].starts_with(&needle) {
                on[i..i + needle.len()].fill(true);
            }
        }
    }
    let mut out: Vec<std::ops::Range<usize>> = Vec::new();
    for (i, _) in on.iter().enumerate().filter(|(_, x)| **x) {
        match out.last_mut() {
            Some(r) if r.end == i => r.end = i + 1,
            _ => out.push(i..i + 1),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_query_shows_every_topic_whole() {
        let r = search("  ");
        assert_eq!(r.len(), TOPICS.len());
        assert!(r.iter().all(|(t, b)| b.len() == t.blocks.len()));
    }

    #[test]
    fn every_word_must_match_in_a_block_or_its_topic_title() {
        let r = search("ping log");
        assert!(r.iter().any(|(t, _)| t.id == "ping"));
        assert!(search("zzqx").is_empty());
        // Title words count toward each block.
        assert!(r.iter().all(|(t, b)| b.iter().all(|b| matches!(b, Block::Subheading(_))
            || ["ping", "log"].iter().all(|w| fold(&format!("{} {} {}", t.title, t.subtitle, b.search_text())).contains(w)))));
    }

    #[test]
    fn a_matching_block_keeps_its_subheading_and_a_heading_its_section() {
        const B: &[Block] = &[Block::Subheading("Alpha part"), Block::Text("one"), Block::Text("two"), Block::Subheading("Beta"), Block::Text("three")];
        assert_eq!(filter(B, "", &terms("two")), [&B[0], &B[2]]);
        assert_eq!(filter(B, "", &terms("alpha")), [&B[0], &B[1], &B[2]]);
    }

    #[test]
    fn matching_ignores_case_and_accents() {
        assert!(matches("Tệp Édition", &terms("EDITION")));
        assert_eq!(highlights("Switch, switch", &terms("switch")), [0..6, 8..14]);
        assert_eq!(highlights("Édit", &terms("ed")).first(), Some(&(0..2)));
    }

    #[test]
    fn plain_drops_markup_and_symbols() {
        assert_eq!(plain("Click {sym:bolt} to **pin** `x`."), "Click to pin x.");
    }

    #[test]
    fn every_symbol_is_an_embedded_icon_and_no_mac_wording_is_left() {
        for t in TOPICS {
            assert!(crate::ui::assets::bytes(&format!("icons/{}.svg", t.icon)).is_some(), "{}", t.icon);
            for b in t.blocks {
                if let Block::Row(_, Visual::Symbol(n, _)) = b {
                    assert!(crate::ui::assets::bytes(&format!("icons/{n}.svg")).is_some(), "{n}");
                }
                let text = format!("{b:?}");
                for part in text.split("{sym:").skip(1) {
                    let n = part.split('}').next().unwrap();
                    assert!(crate::ui::assets::bytes(&format!("icons/{n}.svg")).is_some(), "{n}");
                }
                for word in ["macOS", "Keychain", "menu bar", "\u{2318}", "Finder"] {
                    assert!(!text.contains(word), "{}: {word} in {text}", t.id);
                }
            }
        }
    }

    #[test]
    fn every_settings_tip_links_to_a_topic() {
        for t in crate::tips::TIPS {
            assert!(TOPICS.iter().any(|h| h.id == t.help_topic), "{}", t.id);
        }
    }
}
