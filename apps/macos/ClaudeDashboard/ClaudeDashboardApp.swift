import SwiftUI
import AppKit

enum MenuBarLabelRenderer {
    private static let barH: CGFloat = 22

    /// Symbol of the sync-error mark, and the one drawn if this macOS lacks it.
    static let syncErrorSymbol = "exclamationmark.arrow.triangle.2.circlepath"
    static let syncErrorFallbackSymbol = "exclamationmark.circle.fill"

    /// The menu bar label while the menu bar account cannot sync
    /// (`DashboardViewModel.menuBarSyncFailing`): the usual bar icon, then a red sync-error
    /// mark in place of the percentage and time. Not a template image, so the red survives;
    /// the bar icon is drawn in `labelColor`, resolved when the menu bar draws it.
    static func renderSyncError() -> NSImage {
        let iconCfg = NSImage.SymbolConfiguration(pointSize: 20, weight: .regular)
            .applying(NSImage.SymbolConfiguration(paletteColors: [.labelColor]))
        let iconImg = (NSImage(systemSymbolName: "chart.bar.fill", accessibilityDescription: nil)?
            .withSymbolConfiguration(iconCfg))!
        let iconSz = iconImg.size
        let iconDrawW = ceil(iconSz.width * 2.0 / 3.0)

        let markCfg = NSImage.SymbolConfiguration(pointSize: 15, weight: .bold)
            .applying(NSImage.SymbolConfiguration(paletteColors: [.systemRed]))
        let markImg = (NSImage(systemSymbolName: syncErrorSymbol, accessibilityDescription: "Sync failing")
            ?? NSImage(systemSymbolName: syncErrorFallbackSymbol, accessibilityDescription: "Sync failing"))!
            .withSymbolConfiguration(markCfg)!
        let markSz = markImg.size

        let gap: CGFloat = 3
        let totalW = iconDrawW + gap + ceil(markSz.width)
        let image = NSImage(size: NSSize(width: totalW, height: barH), flipped: false) { _ in
            iconImg.draw(in: NSRect(x: 0, y: (barH - iconSz.height) / 2,
                                    width: iconDrawW, height: iconSz.height))
            markImg.draw(in: NSRect(x: iconDrawW + gap, y: (barH - markSz.height) / 2,
                                    width: markSz.width, height: markSz.height))
            return true
        }
        image.isTemplate = false
        image.accessibilityDescription = "Claude Dashboard: sync failing"
        return image
    }

    static func render(percent: String, time: String?) -> NSImage {
        let pctFont = NSFont.monospacedDigitSystemFont(ofSize: 14, weight: .bold)
        let timeFont = NSFont.monospacedDigitSystemFont(ofSize: 8, weight: .bold)
        let col = NSColor.black

        let pctStr = NSAttributedString(string: percent,
                                        attributes: [.font: pctFont, .foregroundColor: col])
        let pctSz = pctStr.size()

        var textW = ceil(pctSz.width)
        var timeSz = CGSize.zero
        var timeStr: NSAttributedString?
        if let t = time {
            let ts = NSAttributedString(string: t,
                                        attributes: [.font: timeFont, .foregroundColor: col])
            timeSz = ts.size()
            timeStr = ts
            textW = max(textW, ceil(timeSz.width))
        }

        let iconCfg = NSImage.SymbolConfiguration(pointSize: 20, weight: .regular)
        let iconImg = (NSImage(systemSymbolName: "chart.bar.fill", accessibilityDescription: nil)?
            .withSymbolConfiguration(iconCfg))!
        let iconSz = iconImg.size

        // Squeeze the 3-bar icon horizontally to 2/3 of its natural width, keep height.
        let iconDrawW = ceil(iconSz.width * 2.0 / 3.0)
        let iconGap: CGFloat = 3
        let totalW = iconDrawW + iconGap + textW
        let sz = NSSize(width: totalW, height: barH)

        let lineGap: CGFloat = 0.5

        let image = NSImage(size: sz, flipped: false) { _ in
            iconImg.draw(in: NSRect(x: 0, y: (barH - iconSz.height) / 2,
                                    width: iconDrawW, height: iconSz.height))
            if let ts = timeStr {
                // Bottom-align time so its descender tip sits at image bottom (y=0),
                // then stack pct directly above time's cap top.
                let timeCapTop = abs(timeFont.descender) + timeFont.capHeight
                let timeOriginY: CGFloat = 0
                let pctOriginY = timeCapTop + lineGap
                pctStr.draw(at: NSPoint(x: totalW - pctSz.width, y: pctOriginY))
                ts.draw(at: NSPoint(x: totalW - timeSz.width, y: timeOriginY))
            } else {
                let pctVisualH = abs(pctFont.descender) + pctFont.capHeight
                let originY = (barH - pctVisualH) / 2
                pctStr.draw(at: NSPoint(x: iconDrawW + iconGap, y: originY))
            }
            return true
        }
        image.isTemplate = true
        return image
    }
}

@main
struct ClaudeDashboardApp: App {
    @StateObject private var viewModel = DashboardViewModel()
    @StateObject private var updateViewModel = UpdateViewModel()
    @NSApplicationDelegateAdaptor(AppDelegate.self) var appDelegate

    init() {
        // AppKit reads this key (ms) from the standard domain when a `.help` tooltip is about to show;
        // register-only, nothing is written to disk. Measured by hand: about 3 s by default, 2 s at
        // 1000, so roughly 1 s is added on top; 10 (not 0, which may read as unset) targets ~1 s total.
        UserDefaults.standard.register(defaults: ["NSInitialToolTipDelay": 10])
        // The test host is the real app; its launch must not delete files on disk.
        if !AppDefaults.isRunningTests() {
            PingMigration.run(defaults: AppDefaults.shared, logsDirectory: LogStoreDirectory.current)
        }
    }

    var body: some Scene {
        MenuBarExtra {
            MenuBarPopover(
                viewModel: viewModel,
                onOpenWindow: {
                    appDelegate.openDashboardWindow(viewModel: viewModel, updateViewModel: updateViewModel)
                },
                onOpenSettings: {
                    viewModel.selection = .settingsGeneral
                    appDelegate.openDashboardWindow(viewModel: viewModel, updateViewModel: updateViewModel)
                },
                onOpenHelp: {
                    viewModel.selection = .help
                    appDelegate.openDashboardWindow(viewModel: viewModel, updateViewModel: updateViewModel)
                },
                onOpenAccountDetail: { accountId, window in
                    viewModel.openAccount(accountId, window: window)
                    appDelegate.openDashboardWindow(viewModel: viewModel, updateViewModel: updateViewModel)
                }
            )
            .buttonStyle(HoverBorderedButtonStyle())
            .environmentObject(updateViewModel)
            .onAppear {
                appDelegate.updateViewModel = updateViewModel
                updateViewModel.startBackgroundChecks()
                let key = "claude-dashboard.hasLaunchedBefore"
                if !AppDefaults.shared.bool(forKey: key) {
                    AppDefaults.shared.set(true, forKey: key)
                    appDelegate.openDashboardWindow(viewModel: viewModel, updateViewModel: updateViewModel)
                }
            }
        } label: {
            Image(nsImage: viewModel.menuBarSyncFailing
                ? MenuBarLabelRenderer.renderSyncError()
                : MenuBarLabelRenderer.render(
                    percent: viewModel.menuBarPercentText,
                    time: viewModel.menuBarTimeText
                ))
        }
        .menuBarExtraStyle(.window)
    }
}

final class AppDelegate: NSObject, NSApplicationDelegate, NSWindowDelegate {
    private var dashboardWindow: NSWindow?
    private weak var currentViewModel: DashboardViewModel?
    weak var updateViewModel: UpdateViewModel?

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool {
        return false
    }

    // Intercept the red-X close: hide the window instead of closing it.
    // Keeping the NSWindow instance alive prevents SwiftUI/AppKit from treating
    // this as "last window closed" and terminating the menu-bar-only app.
    func windowShouldClose(_ sender: NSWindow) -> Bool {
        guard sender === dashboardWindow else { return true }
        // Dismiss any presented sheet (Setup) so AppKit
        // removes the dimming overlay before we hide the window.
        while let sheet = sender.attachedSheet {
            sender.endSheet(sheet)
        }
        // Reset the sidebar selection so chart/detail subviews are released.
        currentViewModel?.selection = .dashboard
        // Drop the SwiftUI view hierarchy to free memory while hidden.
        sender.contentView = nil
        sender.orderOut(nil)
        return false
    }

    // Re-raise the dashboard when the user clicks the dock icon or re-launches the app
    func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows flag: Bool) -> Bool {
        if let window = dashboardWindow, window.isVisible {
            window.makeKeyAndOrderFront(nil)
            NSApp.activate(ignoringOtherApps: true)
        } else if let viewModel = currentViewModel {
            openDashboardWindow(viewModel: viewModel, updateViewModel: updateViewModel)
        }
        return false
    }

    @MainActor func openDashboardWindow(viewModel: DashboardViewModel, updateViewModel: UpdateViewModel? = nil) {
        currentViewModel = viewModel
        if let uvm = updateViewModel { self.updateViewModel = uvm }

        // A live window (closing it sets contentView = nil) already renders
        // `viewModel.selection`, which the caller has set. Raise it as is:
        // ending its sheets or swapping its content would dismiss an open Setup
        // sheet mid-scan.
        if let window = dashboardWindow, window.contentView != nil {
            if window.isMiniaturized { window.deminiaturize(nil) }
            window.makeKeyAndOrderFront(nil)
            NSApp.activate(ignoringOtherApps: true)
            return
        }

        let showSetup = viewModel.accountStore.accounts.isEmpty
        let uvm = self.updateViewModel ?? UpdateViewModel()
        let contentView = MainWindow(viewModel: viewModel, showSetupOnAppear: showSetup)
            .environmentObject(uvm)

        let window: NSWindow
        if let existing = dashboardWindow {
            // Hidden by windowShouldClose: rebuild the content it dropped.
            window = existing
            // Dismiss any lingering sheets from a previous session.
            while let sheet = window.attachedSheet {
                window.endSheet(sheet)
            }
        } else {
            window = NSWindow(
                contentRect: NSRect(x: 0, y: 0, width: 1200, height: 800),
                styleMask: [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView],
                backing: .buffered,
                defer: false
            )
            // Mission Control and the Window menu still read the title; it is
            // hidden in the bar so the sidebar runs to the top like System Settings.
            window.title = "Claude Dashboard"
            window.titleVisibility = .hidden
            window.titlebarAppearsTransparent = true
            window.center()
            window.minSize = NSSize(width: 900, height: 560)
            window.isReleasedWhenClosed = false
            window.delegate = self
            dashboardWindow = window
        }

        window.contentView = NSHostingView(rootView: contentView)
        // The app stays .accessory (no Dock icon) while this window shows. As .regular, a
        // window opened over another app's full-screen Space shows, but every menu and
        // tooltip it opens is placed off screen there (Pickers "do nothing"); measured on
        // macOS 27.2, and deferring the policy switch does not help.
        window.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
    }
}
