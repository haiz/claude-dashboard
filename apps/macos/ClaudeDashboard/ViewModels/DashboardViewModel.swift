import Foundation
import Combine
import SwiftUI

struct AccountUsageState: Identifiable {
    let id: UUID
    var account: Account
    var usage: UsageData?
    var isLoading: Bool = false
    var error: String?
    var burnRates: BurnRates?
    /// Usage refreshes in a row that ended in an error (each after `fetchWithRetry`'s own
    /// attempts). A successful refresh sets it back to 0. In memory only.
    var consecutiveFailures: Int = 0
}

extension AccountUsageState {
    /// `usage` is from the last refresh, not kept across a failed one or an expired session. A
    /// message a Re-sync left in `error` says nothing about the usage, so it does not count.
    var isFresh: Bool { consecutiveFailures == 0 && account.status != .expired }

    /// The figure the sidebar row shows: the 5h window, unless the 7d window is
    /// exhausted, since then the account is out of tokens whatever 5h says.
    /// Nil until usage loads.
    var sidebarUtilization: Double? {
        guard let usage = usage else { return nil }
        return usage.sevenDay.utilization >= 100 ? usage.sevenDay.utilization : usage.fiveHour.utilization
    }
}

/// What applying a pasted session key did. The view maps this to a message; the
/// key itself never appears in any of them.
enum ManualKeyOutcome: Equatable {
    case added(name: String)
    case updated(name: String)
    /// Repaired, but the account has no organisation with chat access, so usage
    /// will not update. The key is still saved — see `resyncCore`.
    case updatedWithNoChatOrg(name: String)
    case rejectedNoChatOrg
    case keyNotAccepted
    case emptyKey
}

extension ManualKeyOutcome {
    var message: String {
        switch self {
        case .added(let name):
            return "Added \(name)."
        case .updated(let name):
            return "Updated the session key for \(name)."
        case .updatedWithNoChatOrg(let name):
            return "Updated the session key for \(name), but that account has no organization with chat access, so usage will not update."
        case .rejectedNoChatOrg:
            return "That account has no organization with chat access."
        case .keyNotAccepted:
            return "That session key was not accepted. It may have expired, or been copied incompletely."
        case .emptyKey:
            return "Paste a session key first."
        }
    }

    var isFailure: Bool {
        switch self {
        case .added, .updated, .updatedWithNoChatOrg: return false
        case .rejectedNoChatOrg, .keyNotAccepted, .emptyKey: return true
        }
    }

    /// True when the sheet must stay open after a success so the message gets read.
    /// A saved key whose account has no chat org is a warning, not just a receipt.
    var holdsSheetOpen: Bool {
        if case .updatedWithNoChatOrg = self { return true }
        return false
    }
}

/// A Switch held back until the user confirms it: `message` explains why.
struct PendingSwitch: Equatable {
    let targetId: UUID
    var profileId = Profile.defaultId
    let message: String
    /// Claude Desktop was running when the prompt was built.
    var desktopRunning = false
    /// The "Switch Claude Desktop too" box; pre-ticked when the setting is on and Desktop runs.
    var switchDesktop = false
}

/// A Desktop switch held back until the user agrees to close Claude Desktop.
struct PendingDesktopClose: Equatable {
    let targetId: UUID
}

@MainActor
final class DashboardViewModel: ObservableObject {
    @Published var accountStates: [AccountUsageState] = []
    @Published var isRefreshing = false
    @Published var activeClaudeCodeEmail: String?
    /// Per account: what the Claude Code Switch button can do. Empty when the switcher
    /// is disabled (under XCTest).
    @Published private(set) var switchAvailability: [UUID: SwitchAvailability] = [:]
    /// Outcome of the last Switch, shown once as an alert.
    @Published var switchMessage: String?
    /// Bumped when the user dismisses a successful Switch's message; the card lists then
    /// scroll to the top, where the newly-active account now sits.
    @Published private(set) var scrollToTopRequest = 0
    private var scrollToTopOnDismiss = false
    /// True while a manual Switch (any profile) or Default's auto switch runs; the Switch
    /// controls are disabled meanwhile. Per-profile serialization is `ProfileRuntime.isSwitching`.
    @Published private(set) var isSwitchingClaudeCode = false
    /// How many of those switches run now (a manual one in P can overlap Default's auto switch).
    private var claudeCodeSwitchesRunning = 0 {
        didSet { isSwitchingClaudeCode = claudeCodeSwitchesRunning > 0 }
    }
    /// Non-nil while a Switch is waiting for the user to authorize in the browser; the UI
    /// shows a cancellable "waiting" state for this account.
    @Published private(set) var awaitingBrowserAccount: UUID?
    /// Non-nil while a Switch waits for the user to confirm leaving an active account
    /// that still has quota left; the UI shows `message` with Switch / Cancel.
    @Published private(set) var pendingSwitch: PendingSwitch?
    /// Non-nil while a card's login warning modal is open (Sign In / Cancel).
    @Published private(set) var pendingLoginPrompt: LoginPrompt?
    /// Non-nil while a Desktop switch waits for the user to agree to close Claude Desktop.
    @Published private(set) var pendingDesktopClose: PendingDesktopClose?
    /// True while a Desktop switch (quit, capture, write) runs.
    @Published private(set) var isSwitchingDesktop = false
    /// Claude Desktop is signed in as another account than Claude Code. Stored, not computed in a
    /// view body (the read decrypts `config.json`); `refreshDesktopDiffers` updates it after a
    /// refresh and after each Claude Code or Desktop switch.
    @Published private(set) var desktopDiffers = false
    /// Auto switch settings and tick; views bind to them through this model.
    let autoSwitchSettings: AutoSwitchSettings
    let autoSwitch: AutoSwitchController
    /// The Switch Log, shared with `autoSwitch`; Desktop switches are logged here.
    private let switchLogStore: AutoSwitchLogStore
    /// Paces and quiet hours for critical accounts (`DashboardViewModel+Critical`).
    let criticalSettings: CriticalSettings
    /// Fetches the active account every 60 s while it is near a limit (`updateAutoSwitchPoll`).
    var autoSwitchPollTask: Task<Void, Never>?
    /// Fetches cheetah and rocket accounts every 60 s (`updateBurnPoll`).
    var burnPollTask: Task<Void, Never>?
    /// Identifies the running poll loop; a loop whose token no longer matches exits.
    var burnPollToken: UUID?
    /// The poll loop is inside its `refreshAll(only:)`; it must not be cancelled then.
    var burnPollFetching = false

    @Published var autoRefreshEnabled: Bool {
        didSet { AppDefaults.shared.set(autoRefreshEnabled, forKey: "autoRefreshEnabled"); scheduleAutoRefresh() }
    }
    /// Settings > General > Claude Desktop (default off): the manual Switch also moves Desktop.
    @Published var switchDesktopEnabled: Bool {
        didSet { AppDefaults.shared.set(switchDesktopEnabled, forKey: AppDefaults.switchDesktopEnabledKey) }
    }
    /// Settings > General > Display (default off): show the burn-rate animal on each gauge.
    /// Display only: the tracker keeps running either way.
    @Published var showBurnAnimals: Bool {
        didSet {
            AppDefaults.shared.set(showBurnAnimals, forKey: AppDefaults.showBurnAnimalsKey)
            animalClock.reevaluate()
        }
    }
    /// The single shared display clock (views observe it, not this model, so a 12 fps
    /// phase does not re-render everything).
    let animalClock: AnimalDisplayClock
    /// Recent 5h changes per account (`uuidString`); timestamps come from `animalClock.now`.
    private var animalActivity = AnimalActivityTracker()
    /// Settings > General > Claude Desktop (default off): Auto Switch moves Desktop only while it is not running.
    @Published var autoSwitchDesktopEnabled: Bool {
        didSet { AppDefaults.shared.set(autoSwitchDesktopEnabled, forKey: AppDefaults.autoSwitchDesktopEnabledKey) }
    }
    static let defaultAutoRefreshMinutes = 5
    @Published var autoRefreshMinutes: Int {
        didSet { AppDefaults.shared.set(autoRefreshMinutes, forKey: "autoRefreshMinutes"); scheduleAutoRefresh() }
    }

    /// The sidebar row the main window shows.
    @Published var selection: SidebarItem = .dashboard
    /// A Help topic to scroll to when the Help pane opens (set by "More in Help").
    @Published var helpFocus: HelpTopic?
    /// Chart window an account pane opens on. Kept apart from `selection` so the
    /// sidebar row keeps one identity whichever gauge opened it.
    @Published var preselectedWindow: UsageWindow = .fiveHour
    /// Set by Re-sync on a pasted-key account; `MainWindow` opens the paste sheet and clears it.
    @Published var pasteKeyRequested = false
    /// Non-nil while a "Re-sync All" pass runs: (accounts re-synced so far, total).
    @Published private(set) var resyncAllProgress: (done: Int, total: Int)?
    @Published var lastLogsUpdatedAt: Date = .distantPast

    let accountStore: AccountStore
    private let apiService: UsageAPIService
    private let ccDetector: ClaudeCodeAccountDetector
    /// Default's switcher (`ccSwitcher:` in `init`, else the live one; nil under XCTest).
    private var ccSwitcher: ClaudeCodeSwitcher? { profileCoordinator.runtimes[Profile.defaultId]?.switcher }
    /// Nil under XCTest unless a test injects one built on fakes.
    private let desktopSwitcher: ClaudeDesktopSwitcher?
    /// Mints Claude Code logins via the account's browser profile so Switch works without
    /// `/login`. Nil under XCTest (the test host is the real app; its startup must launch no
    /// browser), like the switcher.
    private let ccProvisioner: ClaudeCodeLoginProvisioner?
    /// The in-flight interactive provision, so Cancel can abort the browser wait.
    private var provisionTask: Task<Result<VaultEntry, Error>, Never>?
    /// Reads the browser cookies for one stored account. Injected so `resyncAccount`
    /// can be driven in tests without a real Chromium cookie DB on disk.
    private let cookieProvider: (String, Browser) -> ChromeCookieResult
    /// Opens claude.ai's login page in an account's own browser profile; false when it
    /// could not. Injected so tests never launch a browser.
    private let loginPageOpener: (Account) -> Bool
    /// Opens System Settings at Files & Folders; false when it could not. Injected so
    /// tests never open System Settings.
    private let dataAccessSettingsOpener: () -> Bool
    private var cancellables = Set<AnyCancellable>()
    private var autoRefreshTask: Task<Void, Never>?
    private var resetMonitorTask: Task<Void, Never>?
    /// Manual and auto pings; owns the auto-ping latch (see `PingController`).
    let pingController: PingController
    /// The latest batch of auto pings and the refresh after it. Tests await it.
    var autoPingTask: Task<Void, Never>?
    private let burnRateTracker: BurnRateTracker
    /// Wall clock stamped on burn-rate measurements; injected so tests can space refreshes.
    /// The clock; internal so the profile extension reads it.
    let now: () -> Date
    let logStore: UsageLogStore
    /// X, the 7d cost of a full 5h window; recomputed hourly (`UsageRatioController`).
    let ratioController: UsageRatioController
    /// The Claude Code profiles; Auto Switch settings live in them (`autoSwitchSettings` is Default's).
    let profileStore: ProfileStore
    /// One runtime per profile (switcher, auto switch, switch state); Default's controller is `autoSwitch`.
    let profileCoordinator: ProfileCoordinator
    /// Announces a free reset that should be pressed now (posts nothing under XCTest).
    let resetReminder: ResetReminder
    /// Settings > General "Open at login" (`SMAppService.mainApp`; in memory under XCTest).
    let launchAtLogin: LaunchAtLoginController

    init(
        accountStore: AccountStore = AccountStore(),
        apiService: UsageAPIService = UsageAPIService(),
        logStore: UsageLogStore? = nil,
        ccDetector: ClaudeCodeAccountDetector = ClaudeCodeAccountDetector(),
        cookieProvider: @escaping (String, Browser) -> ChromeCookieResult
            = BrowserCookieService.extractCookies(for:browser:),
        loginPageOpener: @escaping (Account) -> Bool
            = AppDefaults.isRunningTests() ? { _ in false } : { LoginPage.open($0) },
        dataAccessSettingsOpener: @escaping () -> Bool
            = AppDefaults.isRunningTests() ? { false } : { DataAccessSettings.open() },
        ccSwitcher: ClaudeCodeSwitcher? = nil,
        desktopSwitcher: ClaudeDesktopSwitcher? = ClaudeDesktopSwitcher.live(isRunningTests: AppDefaults.isRunningTests()),
        ccProvisioner: ClaudeCodeLoginProvisioner? =
            AppDefaults.isRunningTests() ? nil : ClaudeCodeLoginProvisioner.live(),
        profileStore: ProfileStore? = nil,
        makeProfileSwitcher: ((Profile, ProfileSwitcherHooks) -> ClaudeCodeSwitcher?)? = nil,
        autoSwitchSettings: AutoSwitchSettings? = nil,
        autoSwitchLogStore: AutoSwitchLogStore? = nil,
        pingController: PingController? = nil,
        criticalSettings: CriticalSettings? = nil,
        animalClock: AnimalDisplayClock? = nil,
        launchAtLogin: LaunchAtLoginController? = nil,
        resetReminder: ResetReminder? = nil,
        home homeURL: URL? = nil,
        now: @escaping () -> Date = Date.init
    ) {
        self.now = now
        self.launchAtLogin = launchAtLogin ?? .live(isRunningTests: AppDefaults.isRunningTests())
        self.animalClock = animalClock ?? AnimalDisplayClock()
        self.autoRefreshEnabled = AppDefaults.shared.object(forKey: "autoRefreshEnabled") as? Bool ?? true
        self.switchDesktopEnabled = AppDefaults.shared.bool(forKey: AppDefaults.switchDesktopEnabledKey)
        self.autoSwitchDesktopEnabled = AppDefaults.shared.bool(forKey: AppDefaults.autoSwitchDesktopEnabledKey)
        self.showBurnAnimals = AppDefaults.shared.bool(forKey: AppDefaults.showBurnAnimalsKey)
        self.autoRefreshMinutes = {
            let val = AppDefaults.shared.integer(forKey: "autoRefreshMinutes")
            return val > 0 ? val : Self.defaultAutoRefreshMinutes
        }()
        self.accountStore = accountStore
        self.resetReminder = resetReminder ?? .live(isRunningTests: AppDefaults.isRunningTests()) { id in
            if let account = accountStore.accounts.first(where: { $0.id == id }) { UsagePage.open(account) }
        }
        self.apiService = apiService
        self.ccDetector = ccDetector
        self.cookieProvider = cookieProvider
        self.loginPageOpener = loginPageOpener
        self.dataAccessSettingsOpener = dataAccessSettingsOpener
        self.desktopSwitcher = desktopSwitcher
        self.ccProvisioner = ccProvisioner
        let store = logStore ?? UsageLogStore()
        self.logStore = store
        self.burnRateTracker = BurnRateTracker(logStore: store)
        self.ratioController = UsageRatioController.live(logStore: store, isRunningTests: AppDefaults.isRunningTests())
        let profiles = profileStore ?? ProfileStore(defaults: AppDefaults.shared, home: NSHomeDirectory())
        self.profileStore = profiles
        let switchSettings = autoSwitchSettings
            ?? AutoSwitchSettings(profileStore: profiles, profileId: Profile.defaultId)
        self.autoSwitchSettings = switchSettings
        let switchLog = autoSwitchLogStore ?? AutoSwitchLogStore()
        self.switchLogStore = switchLog
        let defaultAutoSwitch = AutoSwitchController(settings: switchSettings, logStore: switchLog, profileId: nil)
        self.autoSwitch = defaultAutoSwitch
        let home = homeURL ?? FileManager.default.homeDirectoryForCurrentUser
        self.profileCoordinator = ProfileCoordinator(
            profileStore: profiles, accountStore: accountStore,
            keychain: AppDefaults.isRunningTests() ? nil : SecurityCLIKeychain(),
            keychainAccount: NSUserName(), home: home, logStore: switchLog,
            makeSwitcher: { profile, hooks in
                // An injected Default switcher wins; otherwise the test factory, else the live one.
                if profile.isDefault, let ccSwitcher { return ccSwitcher }
                if let makeProfileSwitcher { return makeProfileSwitcher(profile, hooks) }
                return ClaudeCodeSwitcher.live(profile: profile, home: home, onVaultSave: hooks.onVaultSave,
                                               isCopiedChain: hooks.isCopiedChain,
                                               isRunningTests: AppDefaults.isRunningTests())
            },
            now: now, defaultAutoSwitch: defaultAutoSwitch, defaultDetector: ccDetector)
        self.criticalSettings = criticalSettings ?? CriticalSettings(defaults: AppDefaults.shared)
        self.pingController = pingController ?? PingController(
            service: PingService(), logStore: PingLogStore(), defaults: AppDefaults.shared)
        self.activeClaudeCodeEmail = ccDetector.activeEmail()

        // Cleanup old logs on launch
        Task {
            await store.deleteOlderThan(Date().addingTimeInterval(-90 * 24 * 3600))
        }

        accountStore.$accounts
            .receive(on: DispatchQueue.main)
            .sink { [weak self] accounts in
                self?.syncStates(with: accounts)
            }
            .store(in: &cancellables)
        // A deleted profile cannot stay selected in the sidebar.
        profiles.$profiles
            .dropFirst()
            .receive(on: DispatchQueue.main)
            .sink { [weak self] _ in self?.reselectIfProfileGone() }
            .store(in: &cancellables)
        // Views observe this model only; forward the nested objects' changes to them.
        // The selected profile drives the menu bar label and the popover.
        profiles.objectWillChange
            .sink { [weak self] _ in self?.objectWillChange.send() }
            .store(in: &cancellables)
        switchSettings.objectWillChange
            .sink { [weak self] _ in self?.objectWillChange.send() }
            .store(in: &cancellables)
        autoSwitch.objectWillChange
            .sink { [weak self] _ in self?.objectWillChange.send() }
            .store(in: &cancellables)
        self.pingController.objectWillChange
            .sink { [weak self] _ in self?.objectWillChange.send() }
            .store(in: &cancellables)
        self.criticalSettings.objectWillChange
            .sink { [weak self] _ in self?.objectWillChange.send() }
            .store(in: &cancellables)
        ratioController.objectWillChange
            .sink { [weak self] _ in self?.objectWillChange.send() }
            .store(in: &cancellables)
        ratioController.start()
        self.animalClock.shouldRun = { [weak self] in self?.hasEligibleAnimal ?? false }

        scheduleAutoRefresh()
        startResetMonitor()

        // Auto-load data on launch
        Task { await self.refreshAll() }
    }

    /// True when the setting is on and the account's 5h usage changed in the last 600 s.
    func isAnimalActive(accountID: UUID) -> Bool {
        showBurnAnimals && animalActivity.isActive(accountID: accountID.uuidString, at: animalClock.now())
    }

    /// Asset id of the animal to draw on the account's 5h ring now, or nil (setting off,
    /// inactive, no burn-rate animal yet, or the 5h window at 100%).
    func animalAsset(for state: AccountUsageState) -> String? {
        AnimalDisplayModels.eligibleAsset(
            showBurnAnimals: showBurnAnimals, isFiveHour: true,
            emoji: state.burnRates?.fiveHour?.animal,
            isActive: isAnimalActive(accountID: state.id),
            fiveHourUtilization: state.usage?.fiveHour.utilization)
    }

    /// What the account's 5h ring needs to animate its animal, or nil while the setting is
    /// off (so turning it off removes the layer at once; nothing is left frozen). The
    /// closure re-reads eligibility on every clock tick, so the 600 s expiry needs no refresh.
    func burnAnimalSource(for state: AccountUsageState) -> BurnAnimalSource? {
        guard showBurnAnimals else { return nil }
        return BurnAnimalSource(clock: animalClock) { [weak self] in self?.animalAsset(for: state) }
    }

    private var hasEligibleAnimal: Bool {
        accountStates.contains { animalAsset(for: $0) != nil }
    }

    /// Settings > General > Reset All: every setting on that page except Updates (owned by
    /// `UpdateViewModel`) goes back to its default. Accounts, the home account and logs stay.
    func resetSettingsToDefaults() {
        autoRefreshEnabled = true
        autoRefreshMinutes = Self.defaultAutoRefreshMinutes
        switchDesktopEnabled = false
        autoSwitchDesktopEnabled = false
        showBurnAnimals = false
        setAutoPingEnabled(false)
        launchAtLogin.setEnabled(false)
        criticalSettings.resetToDefaults()
        autoSwitchSettings.resetToDefaults()
        Task { await runAutoSwitch() }
    }

    private func scheduleAutoRefresh() {
        autoRefreshTask?.cancel()
        autoRefreshTask = nil
        guard autoRefreshEnabled else {
            stopBurnPoll()
            return
        }
        let interval = UInt64(autoRefreshMinutes) * 60 * 1_000_000_000
        autoRefreshTask = Task { [weak self] in
            while !Task.isCancelled {
                try? await Task.sleep(nanoseconds: interval)
                guard !Task.isCancelled else { break }
                await self?.refreshAll()
            }
        }
    }

    // MARK: - Reset Monitor

    private func startResetMonitor() {
        resetMonitorTask?.cancel()
        resetMonitorTask = Task { [weak self] in
            while !Task.isCancelled {
                try? await Task.sleep(nanoseconds: 5_000_000_000)
                guard !Task.isCancelled else { break }
                await self?.checkResetTriggers()
            }
        }
    }

    /// Once a window's reset time has passed, the next API fetch reports `resets_at:
    /// null`. Refresh promptly so `refreshAll` can auto-ping to restart
    /// the window within seconds, instead of waiting for the next auto-refresh. The
    /// 10s grace avoids reacting to the sub-second jitter `resets_at` shows right at
    /// the boundary. Firing and de-duplication live in `refreshAll`, not here, so
    /// a window is never pinged twice for one reset.
    ///
    /// Also announces a free reset whose last call has come, which happens with no refresh.
    func checkResetTriggers() async {
        remindFreeResets()
        let threshold = Date().addingTimeInterval(-10)
        let circlePassed = accountStates.contains { state in
            guard state.account.status == .active, let usage = state.usage else { return false }
            let five = usage.fiveHour.resetsAt.map { $0 <= threshold } ?? false
            let seven = usage.sevenDay.resetsAt.map { $0 <= threshold } ?? false
            return five || seven
        }
        if circlePassed {
            await refreshAll()
        }
    }

    // MARK: - Refresh

    /// `only` limits the pass to those accounts; `nil` refreshes the whole fleet.
    /// A scoped pass is what lets a re-sync refresh the card it touched without
    /// overwriting the error message another card is showing.
    func refreshAll(only ids: Set<UUID>? = nil) async {
        isRefreshing = true
        defer { isRefreshing = false }
        // The store publishes into `accountStates` asynchronously (`receive(on: .main)`),
        // so a caller that just wrote an account and refreshed in the same turn would
        // read its own stale copy here: a re-synced account would still look `.expired`
        // and be filtered out, a freshly added one would be missing entirely.
        syncStates(with: accountStore.accounts)
        activeClaudeCodeEmail = ccDetector.activeEmail()
        refreshDesktopDiffers()
        await refreshClaudeCodeSwitchState()
        await captureDesktopGrant()

        // Accounts whose fresh usage shows a window not running (see PingController).
        var autoPings: [PingTarget] = []

        await withTaskGroup(of: (UUID, UsageData?, String?, AccountPlan?, AccountInfo?).self) { group in
            for state in accountStates
            where state.account.status != .expired && (ids?.contains(state.id) ?? true) {
                let account = state.account
                guard let sessionKey = accountStore.loadSessionKey(for: account.id),
                      let orgId = account.orgId else {
                    continue
                }

                let needsIdentity = account.accountUuid == nil

                group.addTask { [apiService, accountStore] in
                    do {
                        let (usage, newKey) = try await Self.fetchWithRetry {
                            try await apiService.fetchFullUsage(orgId: orgId, sessionKey: sessionKey)
                        }
                        if let newKey {
                            await MainActor.run { accountStore.saveSessionKey(newKey, for: account.id) }
                        }
                        // Plan tier comes only from org capabilities (the usage endpoint
                        // has no reliable plan signal). Best-effort: a nil result leaves
                        // the stored plan unchanged in the update step below.
                        let planHint = (try? await apiService.fetchOrganizations(sessionKey: sessionKey))?
                            .first(where: { $0.uuid == orgId })?.planHint
                        // Backfill: records written before accountUuid existed
                        // get it on the first successful refresh. Best-effort;
                        // a failure leaves the record as it was.
                        var info: AccountInfo? = nil
                        if needsIdentity {
                            info = try? await apiService.fetchAccount(sessionKey: sessionKey)
                        }
                        return (account.id, usage, nil, planHint, info)
                    } catch UsageAPIError.authExpired {
                        return (account.id, nil, "expired", nil, nil)
                    } catch is DecodingError {
                        return (account.id, nil, "Temporary read error. Try refreshing.", nil, nil)
                    } catch {
                        return (account.id, nil, error.localizedDescription, nil, nil)
                    }
                }
            }

            for await (accountId, usage, error, planHint, info) in group {
                if let index = accountStates.firstIndex(where: { $0.id == accountId }) {
                    accountStates[index].usage = usage ?? accountStates[index].usage
                    // "expired" is a sentinel for the status write below, not a
                    // message: the expired card already says so, and shows `error` raw.
                    accountStates[index].error = error == "expired" ? nil : error
                    accountStates[index].consecutiveFailures =
                        error == nil ? 0 : accountStates[index].consecutiveFailures + 1
                    // Only a successful fetch's 5h value counts as activity.
                    if let usage, error == nil {
                        animalActivity.recordSuccess(
                            accountID: accountId.uuidString,
                            utilization: usage.fiveHour.utilization,
                            resetsAt: usage.fiveHour.resetsAt?.timeIntervalSince1970,
                            at: animalClock.now())
                    }

                    // Auto ping on this refresh's own fetch, never the stored usage:
                    // a failed fetch (usage == nil) must not ping. A successful fetch
                    // marks the account `.active` below (through the store, which
                    // reaches `accountStates` later), so an `.error` account that just
                    // recovered counts as active now.
                    let pingAccount = accountStates[index].account
                    let pingStatus: AccountStatus = error == nil ? .active : pingAccount.status
                    if let target = pingTarget(for: pingAccount),
                       pingController.claimAutoPing(accountId: accountId, status: pingStatus,
                                                    freshUsage: usage) {
                        autoPings.append(target)
                    }

                    if error == "expired" {
                        var account = accountStates[index].account
                        account.status = .expired
                        accountStore.updateAccount(account)
                    } else if error == nil {
                        var account = accountStates[index].account
                        account.status = .active
                        account.lastSynced = Date()
                        // `contract/cases/plan-refresh.json` — the same rule the
                        // helpers' `sync` applies to an already-stored account.
                        if let newPlan = UsageAPIService.refreshedPlan(
                            stored: account.plan, hint: planHint) {
                            account.plan = newPlan
                        }
                        // Identity backfill. Never touches orgId: re-resolving a
                        // stored account's org would silently rewrite a field the
                        // user may have a working value in.
                        if let info {
                            if account.accountUuid == nil { account.accountUuid = info.uuid }
                            if account.email == nil { account.email = info.email }
                        }
                        accountStore.updateAccount(account)
                    }

                    // Record burn rates from this fetch only: a failed fetch keeps the old
                    // usage, and stamping it now would shorten the next rise's interval.
                    if let currentUsage = usage, error == nil {
                        var rates = BurnRates()
                        rates.fiveHour = await burnRateTracker.record(
                            accountId: accountId, window: .fiveHour,
                            utilization: currentUsage.fiveHour.utilization,
                            resetsAt: currentUsage.fiveHour.resetsAt ?? Date().addingTimeInterval(18000),
                            recordedAt: now()
                        )
                        rates.sevenDay = await burnRateTracker.record(
                            accountId: accountId, window: .sevenDay,
                            utilization: currentUsage.sevenDay.utilization,
                            resetsAt: currentUsage.sevenDay.resetsAt ?? Date().addingTimeInterval(604800),
                            recordedAt: now()
                        )
                        if let fable = currentUsage.fable {
                            rates.fable = await burnRateTracker.record(
                                accountId: accountId, window: .fable,
                                utilization: fable.utilization,
                                resetsAt: fable.resetsAt ?? Date().addingTimeInterval(604800),
                                recordedAt: now()
                            )
                        }
                        accountStates[index].burnRates = rates
                    }
                }
            }
        }

        animalClock.reevaluate()
        // Fire auto pings without blocking the refresh spinner.
        runAutoPings(autoPings)

        // Sort: pinned > (active Claude Code if no pin) > burn rate
        sortStates()
        lastLogsUpdatedAt = Date()
        remindFreeResets()
        await runAutoSwitch()
        updateBurnPoll(afterFullRefresh: ids == nil)
    }

    /// What `resyncCore` left the account ready for. On anything but `.ready` the
    /// reason is already on the card as an error message.
    private enum ResyncResult {
        case ready
        case failed
        /// The profile has no live claude.ai session (no cookie, or one claude.ai
        /// rejects): only signing in again in that browser profile fixes it.
        case needsLogin
        /// macOS refused to let the app read the browser's data: only the user's
        /// Files & Folders switch fixes it, and signing in again would not.
        case needsDataAccess
        /// A pasted key: there is no browser profile to read, the user pastes a new one.
        case needsKey
    }

    /// Re-reads one account's browser cookies and writes the new session key, the
    /// identity backfill and the resolved org. Runs no refresh itself, so a caller
    /// re-syncing several accounts pays for one refresh pass instead of one per account.
    private func resyncCore(_ accountId: UUID) async -> ResyncResult {
        guard let account = accountStore.accounts.first(where: { $0.id == accountId }) else { return .failed }

        // A pasted-key account has no browser profile to re-read. Falling through
        // would ask the cookie provider for the profile named "" and report
        // "Open ... Browser profile \"\" and login", about the one account type a cookie
        // re-read cannot fix. `applyManualKey` is its recovery path.
        guard account.source == .browser else {
            setError("This account's session key was pasted by hand. Paste a new one to re-sync it.",
                     for: accountId)
            return .needsKey
        }

        let cookies = cookieProvider(account.browserProfilePath, account.browser)

        // No cookie could be read at all. Not a signed-out profile, so the login
        // page would not help (the loop seen on macOS 27 before this branch).
        switch cookies.readFailure {
        case .accessDenied?:
            setError(Self.dataAccessMessage(account.browser, opened: false), for: accountId)
            return .needsDataAccess
        case .keychainUnavailable?:
            setError("ClaudeDashboard could not read \"\(account.browser.keychainService)\" from the Keychain. Press Re-sync and choose Always Allow when macOS asks.",
                     for: accountId)
            return .failed
        case nil:
            break
        }

        let profileName = account.browserProfileName ?? account.browserProfilePath
        guard let sessionKey = cookies.sessionKey else {
            // Re-sync failed — keep expired status, update error message
            setError("Re-sync failed. Open \(account.browser.displayName) Browser profile \"\(profileName)\" and login to claude.ai first.",
                     for: accountId)
            return .needsLogin
        }

        // Who the profile is signed in as now, and which orgs that session may be
        // polled against. An unreachable endpoint is not fatal (see the org write
        // below); a rejected key is: saving it would only expire again on the refresh.
        let info: AccountInfo?
        do {
            info = try await apiService.fetchAccount(sessionKey: sessionKey)
        } catch UsageAPIError.authExpired {
            setError("Re-sync read a session key, but claude.ai rejected it. Log in to claude.ai again in \(account.browser.displayName) Browser profile \"\(profileName)\", then re-sync.",
                     for: accountId)
            return .needsLogin
        } catch {
            info = nil
        }

        // The profile has been switched to a different Claude account. Writing its
        // session key onto this record would point two cards at one account, the
        // corruption the dedupe rule exists to prevent. A legacy record (no
        // accountUuid) has nothing to compare against and is backfilled instead.
        if let info, let storedUuid = account.accountUuid, info.uuid != storedUuid {
            setError(Self.differentAccountMessage(account.browser, profileName: profileName,
                                                  signedInEmail: info.email, expectedEmail: account.email),
                     for: accountId)
            return .failed
        }

        var updated = account
        updated.sessionKey = CryptoService.encrypt(sessionKey) ?? sessionKey
        updated.status = .active

        // orgId follows the org-selection rule (contract/cases/org-selection.json),
        // never the raw cookie: `lastActiveOrg` may name an api-only org, or one this
        // account is not a member of, and writing it blind overwrites an orgId that
        // was resolved correctly. Without a usable cookie org the stored one stays, as long
        // as the account still chats in it. When /api/account is unreachable the stored orgId is
        // left untouched — the new key is still worth saving, and `.active` is what
        // lets `refreshAll` (which skips `.expired`) retry at all.
        var orgUnresolved = false
        if let info {
            if updated.accountUuid == nil { updated.accountUuid = info.uuid }
            if updated.email == nil { updated.email = info.email }
            if let orgId = AccountIdentity.resolveOrgId(
                lastActiveOrg: cookies.orgId, storedOrgId: account.orgId, memberships: info.memberships) {
                updated.orgId = orgId
            } else {
                orgUnresolved = true
            }
        }
        accountStore.updateAccount(updated)

        guard !orgUnresolved else {
            // No chat org left to poll. Report it and skip the refresh, which would
            // clear the message a second later.
            setError("Re-sync incomplete. This account has no organization with chat access.",
                     for: accountId)
            return .failed
        }

        return .ready
    }

    func resyncAccount(_ accountId: UUID) async {
        switch await resyncCore(accountId) {
        case .ready:
            // Refresh just this card. A whole-fleet pass would re-fetch usage nobody
            // asked for and clear the error message any other card is showing.
            await refreshAll(only: [accountId])
            reportRejectedKeys([accountId])
        case .failed:
            return
        case .needsLogin:
            openLoginPage(accountId)
        case .needsKey:
            // Re-sync All opens no sheet; one click here does.
            pasteKeyRequested = true
        case .needsDataAccess:
            // Re-sync All opens nothing; one click here opens the switch to turn on.
            if let account = accountStore.accounts.first(where: { $0.id == accountId }),
               dataAccessSettingsOpener() {
                setError(Self.dataAccessMessage(account.browser, opened: true), for: accountId)
            }
        }
    }

    /// Why Re-sync refused the profile's session: it belongs to another Claude
    /// account. Names both accounts when known and the two ways out, so the card's
    /// standing "login, then re-sync" line is not followed in a loop.
    /// Windows `resync::different_account_message` has the same text except that it says
    /// "profile" where macOS says "Browser profile".
    ///
    ///     differentAccountMessage(.chrome, profileName: "Work",
    ///                             signedInEmail: "b@x.com", expectedEmail: "a@x.com")
    ///     // "Re-sync stopped. Google Chrome Browser profile "Work" is now signed in as b@x.com.
    ///     //  Sign it back in as a@x.com, or remove this account and add b@x.com
    ///     //  from Settings > Accounts."
    static func differentAccountMessage(_ browser: Browser, profileName: String,
                                        signedInEmail: String?, expectedEmail: String?) -> String {
        let who = signedInEmail.map { "as \($0)" } ?? "to a different Claude account"
        let back = expectedEmail.map { "Sign it back in as \($0)" } ?? "Sign it back in to this account"
        let add = signedInEmail.map { "add \($0)" } ?? "add that account"
        return "Re-sync stopped. \(browser.displayName) Browser profile \"\(profileName)\" is now signed in \(who). "
            + "\(back), or remove this account and \(add) from Settings > Accounts."
    }

    static func dataAccessMessage(_ browser: Browser, opened: Bool) -> String {
        let blocked = "macOS blocked ClaudeDashboard from reading \(browser.displayName)'s data."
        return opened
            ? "\(blocked) Opened Files & Folders in System Settings: turn on \(browser.displayName) under ClaudeDashboard, then press Re-sync."
            : "\(blocked) In System Settings > Privacy & Security > Files & Folders, turn on \(browser.displayName) under ClaudeDashboard, then press Re-sync."
    }

    /// One click on Re-sync opens the profile that must sign in again (never Re-sync
    /// All: that would open a window per expired account). If the browser cannot be
    /// launched, the card keeps the reason and its manual steps.
    private func openLoginPage(_ accountId: UUID) {
        guard let account = accountStore.accounts.first(where: { $0.id == accountId }),
              loginPageOpener(account) else { return }
        let profileName = account.browserProfileName ?? account.browserProfilePath
        setError("Opened \(account.browser.displayName) Browser profile \"\(profileName)\" on claude.ai. Log in there, then press Re-sync.",
                 for: accountId)
    }

    /// A re-sync that saved a key the refresh then got a 401 for leaves the account
    /// `.expired` with the internal "expired" sentinel as its error, which no card
    /// shows. Say why instead: the browser still has a cookie claude.ai has revoked.
    private func reportRejectedKeys(_ ids: Set<UUID>) {
        for account in accountStore.accounts where ids.contains(account.id) && account.status == .expired {
            let profileName = account.browserProfileName ?? account.browserProfilePath
            setError("Re-sync read a session key, but claude.ai rejected it. Log in to claude.ai again in \(account.browser.displayName) Browser profile \"\(profileName)\", then re-sync.",
                     for: account.id)
        }
    }

    /// Adds accounts to the store and to the profiles the user ticked in the Add Account wizard.
    ///
    /// Membership is written in the same main-actor turn as the accounts. The profile reconcile
    /// that follows an account-store change runs one main-queue hop later and puts any account
    /// that is new and in no profile into Default, so writing membership afterwards would leave a
    /// ticked-P account in Default too. An empty set (or only unknown ids) leaves the accounts
    /// to that reconcile, which places them in Default (they are new, so not yet placed).
    ///
    ///     vm.addAccounts([account], toProfiles: [pipeline.id])   // in Pipeline only
    ///     vm.addAccounts([account], toProfiles: [])              // in Default only
    func addAccounts(_ accounts: [Account], toProfiles profileIds: Set<UUID>) {
        for account in accounts { accountStore.addAccount(account) }
        let ids = accounts.map(\.id)
        for profile in profileStore.profiles where profileIds.contains(profile.id) {
            profileStore.addAccounts(ids, to: profile.id)
        }
    }

    /// Adds or repairs an account from a session key the user pasted.
    ///
    /// `toProfiles` applies to the add branch only (see `addAccounts`); a repair keeps the
    /// account's profiles. It defaults to none because a new account in no profile joins Default,
    /// which is the right outcome for a caller with no checklist.
    ///
    /// Which of the two happens is decided by the dedupe rule, not by the user:
    /// `contract/cases/dedupe.json` says whether this key names a stored account.
    /// What the repair branch may write is `contract/cases/manual-key.json`.
    func applyManualKey(_ raw: String, toProfiles profileIds: Set<UUID> = []) async -> ManualKeyOutcome {
        guard let sessionKey = ManualKeyInput.trimmedKey(from: raw) else { return .emptyKey }

        let stored = accountStore.accounts
        guard let candidate = await SessionCandidate.validate(
            sessionKey: sessionKey,
            against: stored.map(StoredIdentity.init),
            apiService: apiService
        ) else { return .keyNotAccepted }

        let target = candidate.duplicateIndex.map { StoredManualTarget(stored[$0]) }
        let decision = ManualKey.decision(
            stored: target,
            fetchedUuid: candidate.identity.uuid,
            fetchedEmail: candidate.identity.email,
            memberships: candidate.identity.memberships)

        switch decision {
        case .rejectNoChatOrg:
            return .rejectedNoChatOrg

        case .add(let orgId):
            let email = candidate.identity.email
            let name = email ?? "Account \(candidate.identity.uuid.prefix(8))"
            let plan = candidate.orgs?.first(where: { $0.uuid == orgId })?.planHint ?? .pro
            let account = Account(
                id: UUID(),
                name: name,
                email: email,
                browserProfilePath: "",
                browserProfileName: nil,
                orgId: orgId,
                accountUuid: candidate.identity.uuid,
                sessionKey: CryptoService.encrypt(sessionKey) ?? sessionKey,
                browser: .chrome,
                plan: plan,
                lastSynced: Date(),
                status: .active,
                source: .manual
            )
            addAccounts([account], toProfiles: profileIds)
            await refreshAll(only: [account.id])
            return .added(name: name)

        case .repair(let writes, let warnNoChatOrg):
            guard let index = candidate.duplicateIndex else { return .keyNotAccepted }
            var updated = stored[index]
            updated.sessionKey = CryptoService.encrypt(sessionKey) ?? sessionKey
            updated.status = .active
            updated.lastSynced = Date()
            if let orgId = writes.orgId { updated.orgId = orgId }
            if let uuid = writes.accountUuid { updated.accountUuid = uuid }
            if let email = writes.email { updated.email = email }
            // The plan is matched against the orgId as it stands *after* the
            // writes above: a stored nil that was just filled in would otherwise
            // match no org and leave the plan at its fallback forever.
            if let plan = UsageAPIService.refreshedPlan(for: updated, orgs: candidate.orgs) {
                updated.plan = plan
            }
            accountStore.updateAccount(updated)

            // Scoped for the same reason re-sync's is: an unscoped pass re-fetches
            // usage nobody asked for and wipes the message another card is showing.
            await refreshAll(only: [updated.id])

            // The resolve result, not the stored value: an account that kept a
            // stored orgId but lost chat access still polls a dead org.
            let name = updated.email ?? updated.name
            return warnNoChatOrg
                ? .updatedWithNoChatOrg(name: name)
                : .updated(name: name)
        }
    }

    /// Re-syncs every stored account, then refreshes the ones that succeeded in a
    /// single pass. Looping over `resyncAccount` instead would run N refresh passes
    /// over the whole fleet (N x N usage fetches), and each pass would wipe the
    /// message left by an account that failed to re-sync.
    func resyncAll() async {
        // Set synchronously, before any await: a re-entrant call (double click on
        // the settings button) must see it and bail out here rather than start a
        // second overlapping pass.
        guard resyncAllProgress == nil else { return }
        let accounts = accountStore.accounts
        resyncAllProgress = (done: 0, total: accounts.count)
        defer { resyncAllProgress = nil }

        var refreshable: Set<UUID> = []
        for (index, account) in accounts.enumerated() {
            if await resyncCore(account.id) == .ready { refreshable.insert(account.id) }
            resyncAllProgress = (done: index + 1, total: accounts.count)
        }
        guard !refreshable.isEmpty else { return }
        await refreshAll(only: refreshable)
        reportRejectedKeys(refreshable)
    }

    private func setError(_ message: String, for accountId: UUID) {
        guard let index = accountStates.firstIndex(where: { $0.id == accountId }) else { return }
        accountStates[index].error = message
    }

    // MARK: - Active Claude Code Account

    func isActiveClaudeCodeAccount(_ state: AccountUsageState) -> Bool {
        guard let active = activeClaudeCodeEmail, let email = state.account.email else { return false }
        return email.caseInsensitiveCompare(active) == .orderedSame
    }

    // MARK: - Claude Code Switch

    /// Each profile copies its active Claude Code login into its vault and recomputes what
    /// each member's Switch button can do (`ProfileCoordinator`); `switchAvailability` is Default's.
    func refreshClaudeCodeSwitchState() async {
        await profileCoordinator.refreshSwitchState()
        guard let runtime = profileCoordinator.runtimes[Profile.defaultId], runtime.switcher != nil else { return }
        switchAvailability = runtime.availability
    }

    /// Keeps the Desktop vault's copy of the account Desktop is signed in as fresh, so a later
    /// Desktop switch stays browserless. A failure only logs. Off the main actor (file and
    /// Keychain reads).
    private func captureDesktopGrant() async {
        guard let desktopSwitcher else { return }
        let accounts = accountStore.accounts
        await Task.detached {
            do { try desktopSwitcher.captureActive(accounts: accounts) }
            catch { print("[ClaudeDesktopSwitcher] capture failed: \(error)") }
        }.value
    }

    /// Every removal path (Settings, the account pane) goes through `AccountStore`, whose
    /// publisher lands in `syncStates`; the vault copies of removed accounts are dropped
    /// there, in every profile, and Claude Desktop's copy with them.
    private func forgetLogins(of removed: Set<UUID>) {
        for id in removed {
            profileCoordinator.forget(accountId: id)
            desktopSwitcher?.forget(accountId: id)
        }
    }

    /// What every Switch button calls. While the account Claude Code uses now still has
    /// quota left (see `hasQuotaLeft`), it parks the switch in `pendingSwitch` for the user
    /// to confirm or cancel; otherwise it switches straight away.
    func requestSwitchClaudeCode(to accountId: UUID) async {
        await requestSwitchClaudeCode(to: accountId, in: Profile.defaultId)
    }

    /// The Switch button of a profile's card: as above, against that profile's active account.
    /// Claude Desktop follows Default only, so another profile never offers or runs its switch.
    func requestSwitchClaudeCode(to accountId: UUID, in profileId: UUID) async {
        let isDefault = profileId == Profile.defaultId
        let desktopRunning = isDefault && (desktopSwitcher?.isDesktopRunning ?? false)
        let ticked = switchDesktopEnabled && desktopRunning
        if let active = accountStates.first(where: { isActive($0, in: profileId) }),
           active.id != accountId,
           let usage = active.usage,
           Self.hasQuotaLeft(usage),
           let target = accountStates.first(where: { $0.id == accountId }) {
            let activeName = active.account.email ?? active.account.name
            pendingSwitch = PendingSwitch(
                targetId: accountId, profileId: profileId,
                message: "\(activeName) still has quota left "
                    + "(5h \(Int(usage.fiveHour.utilization))%, 7d \(Int(usage.sevenDay.utilization))%). "
                    + "Switch Claude Code to \(target.account.email ?? target.account.name) anyway?",
                desktopRunning: desktopRunning, switchDesktop: ticked)
            return
        }
        await switchClaudeCodeThenDesktop(to: accountId, in: profileId, desktopRunning: desktopRunning,
                                          switchDesktop: ticked)
    }

    /// Runs the switch the confirm prompt showed. Takes `pending` from the prompt, not from
    /// `pendingSwitch`: tapping a button in an `.alert` dismisses it, and the dismissal calls
    /// `cancelPendingSwitch` before any Task the button starts.
    ///
    ///     Button("Switch") { Task { await viewModel.confirmSwitch(pending) } }
    func confirmSwitch(_ pending: PendingSwitch) async {
        pendingSwitch = nil
        await switchClaudeCodeThenDesktop(to: pending.targetId, in: pending.profileId,
                                          desktopRunning: pending.desktopRunning,
                                          switchDesktop: pending.switchDesktop)
    }

    /// The Claude Code switch, then (only if it succeeded, and only in Default) the Desktop part.
    /// A Desktop failure never undoes the Claude Code switch. Desktop running + ticked only parks
    /// a close confirmation: nothing is quit or written until the user agrees.
    private func switchClaudeCodeThenDesktop(to accountId: UUID, in profileId: UUID, desktopRunning: Bool,
                                             switchDesktop: Bool) async {
        guard await switchClaudeCode(to: accountId, in: profileId), profileId == Profile.defaultId else { return }
        if switchDesktop {
            pendingDesktopClose = PendingDesktopClose(targetId: accountId)
        } else if switchDesktopEnabled, !desktopRunning,
                  let target = accountStore.accounts.first(where: { $0.id == accountId }) {
            // Look-ahead: Desktop is closed, so no close step. If it launched meanwhile,
            // the switcher refuses (`desktopRunning`) and nothing is written.
            await runDesktopSwitch(to: target, quitFirst: false)
        }
    }

    /// Claude Code in the profile uses the account now: Default's view model copy, else the
    /// profile's runtime (as of its last refresh).
    func isActive(_ state: AccountUsageState, in profileId: UUID) -> Bool {
        profileId == Profile.defaultId
            ? isActiveClaudeCodeAccount(state)
            : profileCoordinator.isActive(state.id, in: profileId)
    }

    /// The sheet's "Switch Claude Desktop too" box.
    func setPendingSwitchDesktop(_ on: Bool) {
        pendingSwitch?.switchDesktop = on
    }

    static let desktopCloseMessage = "Claude Desktop must be closed to switch it. Close it now and switch? "
        + "Unsaved work in Desktop may be lost."

    func cancelPendingSwitch() {
        pendingSwitch = nil
    }

    /// Opens the login warning modal for `accountId` in `profileId`; does nothing when that
    /// account's login there is usable.
    func requestLoginPrompt(for accountId: UUID, in profileId: UUID) {
        guard let account = accountStore.accounts.first(where: { $0.id == accountId }),
              let profile = profileStore.profile(profileId) else { return }
        pendingLoginPrompt = LoginPrompt.make(account: account,
                                              availability: switchAvailability(for: accountId, in: profileId),
                                              profileId: profileId, profileName: profile.name)
    }

    func cancelLoginPrompt() {
        pendingLoginPrompt = nil
    }

    /// The modal's Sign In: closes it, then runs the browser sign-in (`renewClaudeCodeLogin`).
    func confirmLoginPrompt(_ prompt: LoginPrompt) async {
        pendingLoginPrompt = nil
        await renewClaudeCodeLogin(for: prompt.accountId, in: prompt.profileId)
    }

    /// True while an account is below both limits that make a switch worth it:
    /// 5h under 95% and 7d under 99%.
    static func hasQuotaLeft(_ usage: UsageData) -> Bool {
        usage.fiveHour.utilization < 95 && usage.sevenDay.utilization < 99
    }

    /// True when Claude Code now uses the target.
    @discardableResult
    func switchClaudeCode(to accountId: UUID) async -> Bool {
        await switchClaudeCode(to: accountId, in: Profile.defaultId)
    }

    /// True when the profile's Claude Code now uses the target. Everything goes through that
    /// profile's runtime: its availability, its switcher (slot, `.claude.json`, vault copies,
    /// so a provisioned login is stored as (profile, account)) and its controller's hold.
    @discardableResult
    func switchClaudeCode(to accountId: UUID, in profileId: UUID) async -> Bool {
        let isDefault = profileId == Profile.defaultId
        guard let runtime = profileCoordinator.runtimes[profileId], let switcher = runtime.switcher,
              let profile = profileStore.profile(profileId),
              let target = accountStore.accounts.first(where: { $0.id == accountId }) else { return false }
        // The Switch Log row: names and usage as they were before the switch.
        let before = isDefault ? autoSwitchAccounts : autoSwitchAccounts(for: profile)
        let log = { (error: String?) in
            await runtime.autoSwitch.logManualSwitch(from: before.first(where: \.isActive),
                                                     to: before.first { $0.id == accountId }, error: error)
        }
        let availability = (isDefault ? switchAvailability : runtime.availability)[accountId]
        // Active but Claude Code blanked the credential: only a fresh /login in Claude Code
        // restores the active slot (the switcher's `store` writes the vault, not the slot).
        if availability == .needsLogin {
            switchMessage = "Claude Code lost the login for \(target.email ?? target.name). Run /login once with it."
            await log(switchMessage)
            return false
        }
        // One manual Switch at a time, and never into a profile whose (auto) switch runs. A browser
        // sign-in here claims only this profile: the other profiles' auto switch goes on.
        guard !isSwitchingClaudeCode, runtime.beginSwitch() else { return false }
        claudeCodeSwitchesRunning += 1
        defer { claudeCodeSwitchesRunning -= 1; runtime.endSwitch(); awaitingBrowserAccount = nil }
        let accounts = accountStore.accounts

        // No usable vault copy (never captured, or expired past its ~30-day deadline): mint one
        // by opening the account's browser profile on Claude's consent page, then switch.
        // Switching to an already-captured account never reaches this: it just swaps the token.
        if availability == .notCaptured || availability == .loginExpired {
            guard await provisionLogin(for: target, into: switcher, renewing: false) == .stored else {
                // No message: the user cancelled the browser wait, which is not logged.
                if let switchMessage { await log(switchMessage) }
                return false
            }
        }

        var switched = false
        do {
            try await Task.detached { try await switcher.switchTo(target, accounts: accounts) }.value
            switchMessage = "Claude Code now uses \(target.email ?? target.name). "
                + "Running sessions pick it up within about 30 seconds."
            scrollToTopOnDismiss = true
            runtime.autoSwitch.noteManualSwitch(to: accountId,
                                                usage: accountStates.first { $0.id == accountId }?.usage)
            await log(nil)
            switched = true
        } catch let error as SwitchError {
            switchMessage = Self.message(for: error, target: target)
            await log(switchMessage)
        } catch {
            switchMessage = "Switch failed: \(error.localizedDescription)"
            await log(switchMessage)
        }
        let members = accounts.filter { profile.accountIds.contains($0.id) }
        guard isDefault else {
            await runtime.refresh(members: members)
            return switched
        }
        activeClaudeCodeEmail = ccDetector.activeEmail()
        refreshDesktopDiffers()
        // Re-sort so the newly-active account floats to the top now, not only after a refresh.
        sortStates()
        // Default members only, as a refresh computes it.
        switchAvailability = await Task.detached { switcher.availability(for: members) }.value
        return switched
    }

    // MARK: - Claude Desktop Switch

    /// Recomputes `desktopDiffers`. Never call from a view body.
    func refreshDesktopDiffers() {
        desktopDiffers = desktopDiffersFromClaudeCode()
    }

    /// True when Claude Desktop is signed in as a different account than Claude Code.
    func desktopDiffersFromClaudeCode() -> Bool {
        guard let desktopUuid = desktopSwitcher?.activeAccountUuid(),
              let codeUuid = accountStates.first(where: isActiveClaudeCodeAccount)?.account.accountUuid
        else { return false }
        return desktopUuid != codeUuid
    }

    /// The account page's "Switch Desktop to this account". Quits nothing by itself: a running
    /// Desktop parks a close confirmation, a closed one is switched straight away.
    func switchDesktop(to accountId: UUID) async {
        guard let desktopSwitcher, !isSwitchingDesktop,
              let target = accountStore.accounts.first(where: { $0.id == accountId }) else { return }
        if desktopSwitcher.isDesktopRunning {
            pendingDesktopClose = PendingDesktopClose(targetId: accountId)
        } else {
            await runDesktopSwitch(to: target, quitFirst: false)
        }
    }

    /// The user agreed to close Claude Desktop: the only place a Desktop quit is requested.
    /// Takes `pending` from the prompt for the same reason as `confirmSwitch`.
    func confirmDesktopClose(_ pending: PendingDesktopClose) async {
        pendingDesktopClose = nil
        guard let target = accountStore.accounts.first(where: { $0.id == pending.targetId }) else { return }
        await runDesktopSwitch(to: target, quitFirst: true)
    }

    func cancelDesktopClose() {
        pendingDesktopClose = nil
    }

    /// Quits Desktop first when `quitFirst` (consent already given), then switches it. Reports
    /// through `switchMessage`; never touches the Claude Code switch.
    private func runDesktopSwitch(to target: Account, quitFirst: Bool) async {
        guard let desktopSwitcher, !isSwitchingDesktop else { return }
        isSwitchingDesktop = true
        defer { isSwitchingDesktop = false; awaitingBrowserAccount = nil; refreshDesktopDiffers() }
        let name = target.email ?? target.name
        if quitFirst, desktopSwitcher.isDesktopRunning {
            // Blocks up to ~6 s: off the main actor.
            let closed = await Task.detached { desktopSwitcher.quitDesktop() }.value
            guard closed else {
                noteDesktop("Claude Desktop did not close, so it was not switched to \(name).")
                return
            }
        }
        let accounts = accountStore.accounts
        let input = provisionInput(for: target)
        var provision: ((ProvisionInput) async throws -> VaultEntry)?
        if let ccProvisioner, input != nil {
            provision = { [weak self] input in
                guard let self else { throw OAuthCallbackError.cancelled }
                return try await self.runProvision(ccProvisioner, input: input, target: target).get()
            }
        }
        do {
            try await desktopSwitcher.switchTo(target, accounts: accounts, provision: provision)
            noteDesktop("Claude Desktop now uses \(name). Open it to continue.")
            await logDesktopSwitch(trigger: .manual, outcome: .switched, to: target, reason: "Manual switch", detail: nil)
        } catch let error as DesktopSwitchError {
            noteDesktop(Self.desktopMessage(for: error, target: target, hasProfile: input != nil))
            await logDesktopSwitch(trigger: .manual, outcome: .failed, to: target, reason: "Manual switch",
                             detail: error.logName)
        } catch {
            // No text: the user cancelled the browser wait, which is not logged.
            guard let text = Self.provisionMessage(for: error, target: target) else { return }
            noteDesktop(text)
            await logDesktopSwitch(trigger: .manual, outcome: .failed, to: target, reason: "Manual switch",
                             detail: text)
        }
    }

    /// Records a Claude Desktop switch in the Switch Log (Claude Code rows are logged by
    /// `AutoSwitchController`). The insert is a quick local write and never throws.
    private func logDesktopSwitch(trigger: AutoSwitchTrigger, outcome: AutoSwitchOutcome, to target: Account,
                                  reason: String, detail: String?) async {
        // Desktop belongs to no profile (profileId nil).
        await switchLogStore.insert(date: Date(), trigger: trigger, outcome: outcome, fromName: nil,
                                    toName: target.email ?? target.name, reason: reason, detail: detail,
                                    target: .claudeDesktop, profileId: nil, fromId: nil, toId: target.id)
    }

    /// Adds a Desktop outcome to `switchMessage` without hiding the Claude Code one.
    private func noteDesktop(_ text: String) {
        switchMessage = [switchMessage, text].compactMap { $0 }.joined(separator: "\n")
    }

    static func desktopMessage(for error: DesktopSwitchError, target: Account, hasProfile: Bool) -> String {
        let name = target.email ?? target.name
        switch error {
        case .desktopRunning:
            return "Claude Desktop is running, so it was not switched to \(name). Close it and try again."
        case .notCaptured, .loginExpired:
            return hasProfile
                ? "Could not sign Claude Desktop in as \(name). Try the Desktop switch again."
                : "Re-sync \(name) first so the dashboard knows its Browser profile."
        case .noSessionKey:
            return "Re-sync \(name) first so the dashboard has its claude.ai session for Claude Desktop."
        case .unknownOutgoingAccount(let email):
            return "Claude Desktop is signed in as \(email ?? "an account the dashboard does not know"), "
                + "whose login cannot be saved, so it was left alone."
        case .config, .verifyFailed:
            return "Could not write Claude Desktop's login for \(name). Claude Desktop was left as it was."
        }
    }

    /// Auto switch's path: swaps in a captured login only. Unlike `switchClaudeCode` it never
    /// opens a browser and never sets `switchMessage` (the footer reports instead); it
    /// throws what the switcher throws, so the controller can start its cooldown.
    func performAutoSwitch(to accountId: UUID) async throws {
        guard let ccSwitcher, let runtime = profileCoordinator.runtimes[Profile.defaultId],
              let target = accountStore.accounts.first(where: { $0.id == accountId }),
              runtime.beginSwitch() else {
            throw SwitchError.notCaptured
        }
        claudeCodeSwitchesRunning += 1
        defer { claudeCodeSwitchesRunning -= 1; runtime.endSwitch() }
        let accounts = accountStore.accounts
        try await Task.detached { try await ccSwitcher.switchTo(target, accounts: accounts) }.value
        activeClaudeCodeEmail = ccDetector.activeEmail()
        refreshDesktopDiffers()
        sortStates()
        // Default members only, as a refresh and the manual path compute it.
        let defaultMembers = profileStore.profile(Profile.defaultId)?.accountIds ?? []
        let members = accounts.filter { defaultMembers.contains($0.id) }
        switchAvailability = await Task.detached { ccSwitcher.availability(for: members) }.value
        await desktopLookAhead(to: target, accounts: accounts)
    }

    /// After an auto switch moved Claude Code: with Desktop closed, the setting on and the target
    /// captured for Desktop, also write Desktop so its next launch lands on the same account.
    /// A running Desktop is left alone (never quit here), nothing opens a browser (`provision:
    /// nil`), and a failure is only logged: the CLI switch already succeeded.
    private func desktopLookAhead(to target: Account, accounts: [Account]) async {
        guard autoSwitchDesktopEnabled, let desktopSwitcher, !desktopSwitcher.isDesktopRunning else { return }
        let avail = await Task.detached { desktopSwitcher.availability(for: accounts) }.value
        guard avail[target.id] == .ready else {
            await logDesktopSwitch(trigger: .auto, outcome: .skipped, to: target,
                             reason: "Desktop look-ahead", detail: "Not captured for Desktop")
            return
        }
        do {
            try await desktopSwitcher.switchTo(target, accounts: accounts, provision: nil)
            await logDesktopSwitch(trigger: .auto, outcome: .switched, to: target,
                             reason: "Desktop look-ahead", detail: nil)
        } catch {
            await logDesktopSwitch(trigger: .auto, outcome: .failed, to: target,
                             reason: "Desktop look-ahead", detail: (error as? DesktopSwitchError)?.logName ?? "\(error)")
        }
        refreshDesktopDiffers()
    }

    /// Clears `switchMessage` (its alert was dismissed) and, after a successful Switch,
    /// requests one scroll to the top.
    func dismissSwitchMessage() {
        switchMessage = nil
        if scrollToTopOnDismiss {
            scrollToTopOnDismiss = false
            scrollToTopRequest += 1
        }
    }

    /// Renew Login / Sign In: signs `accountId` in through its browser profile and saves the fresh login
    /// as the profile's vault copy, without switching Claude Code. False (nothing done) for the
    /// profile's active account (only /login in Claude Code renews that one), while a switch runs,
    /// or when the sign-in fails or is cancelled (`switchMessage` says why, except on cancel).
    ///
    ///     await vm.renewClaudeCodeLogin(for: account.id, in: profile.id)   // true: vault renewed
    @discardableResult
    func renewClaudeCodeLogin(for accountId: UUID, in profileId: UUID) async -> Bool {
        guard let runtime = profileCoordinator.runtimes[profileId], let switcher = runtime.switcher,
              let profile = profileStore.profile(profileId),
              let target = accountStore.accounts.first(where: { $0.id == accountId }) else { return false }
        let activeMessage = "\(target.email ?? target.name) is the account Claude Code uses now. "
            + "Run /login in Claude Code with it to renew its login."
        // Fresh read: a switch since the last refresh leaves `runtime.availability` stale.
        runtime.refreshActiveEmail()
        if let email = target.email, runtime.activeEmail?.caseInsensitiveCompare(email) == .orderedSame {
            switchMessage = activeMessage
            return false
        }
        guard !isSwitchingClaudeCode, runtime.beginSwitch() else { return false }
        claudeCodeSwitchesRunning += 1
        defer { claudeCodeSwitchesRunning -= 1; runtime.endSwitch(); awaitingBrowserAccount = nil }

        switch await provisionLogin(for: target, into: switcher, renewing: true) {
        case .stored: break
        case .targetActive: switchMessage = activeMessage; return false
        case .failed: return false
        }
        switchMessage = "Saved a new Claude Code login for \(target.email ?? target.name). Claude Code was not switched."
        await runtime.refresh(members: accountStore.accounts.filter { profile.accountIds.contains($0.id) })
        if profileId == Profile.defaultId { switchAvailability = runtime.availability }
        return true
    }

    /// Cancels an in-flight browser authorization (the "waiting for browser" Cancel).
    func cancelClaudeCodeProvisioning() {
        provisionTask?.cancel()
    }

    /// Mints and stores a Claude Code login for an account whose vault copy is missing or
    /// expired, by opening its browser profile on Claude's consent page. Returns false (and
    /// sets `switchMessage`, unless the user cancelled) when it could not, so the caller
    /// skips the switch. `switcher` is the profile's: the login is stored as (profile, account).
    /// `renewing`: Renew Login stores only while `target` is not the folder's active account
    /// (`storeIfInactive`); `.targetActive` sets no message (the caller words it).
    private func provisionLogin(for target: Account, into switcher: ClaudeCodeSwitcher,
                                renewing: Bool) async -> ProvisionOutcome {
        guard let ccProvisioner else { return .failed }
        guard let input = provisionInput(for: target) else {
            switchMessage = "Re-sync \(target.email ?? target.name) first so the dashboard knows its Browser profile."
            return .failed
        }
        let result = await runProvision(ccProvisioner, input: input, target: target)

        switch result {
        case .success(let entry):
            do {
                if renewing {
                    return try switcher.storeIfInactive(entry, for: target) ? .stored : .targetActive
                }
                try switcher.store(entry, for: target.id)
                return .stored
            } catch {
                switchMessage = "Could not save the new Claude Code login for \(target.email ?? target.name)."
                return .failed
            }
        case .failure(let error):
            switchMessage = Self.provisionMessage(for: error, target: target)
            return .failed
        }
    }

    private enum ProvisionOutcome { case stored, targetActive, failed }

    /// One interactive provision, registered in `provisionTask` so Cancel can abort the wait.
    private func runProvision(_ provisioner: ClaudeCodeLoginProvisioner, input: ProvisionInput,
                              target: Account) async -> Result<VaultEntry, Error> {
        let task = Task { () -> Result<VaultEntry, Error> in
            do {
                let entry = try await provisioner.provision(input) {
                    self.awaitingBrowserAccount = target.id
                }
                return .success(entry)
            } catch {
                return .failure(error)
            }
        }
        provisionTask = task
        let result = await task.value
        provisionTask = nil
        awaitingBrowserAccount = nil
        return result
    }

    /// Everything the provisioner needs for one account, or nil for a record with no browser
    /// profile behind it (a manual add has an empty `browserProfilePath`).
    private func provisionInput(for account: Account) -> ProvisionInput? {
        guard let email = account.email, !account.browserProfilePath.isEmpty else { return nil }
        return ProvisionInput(email: email, browser: account.browser, profilePath: account.browserProfilePath)
    }

    /// Alert text for a failed provision; nil when the user cancelled (no alert).
    static func provisionMessage(for error: Error, target: Account) -> String? {
        let name = target.email ?? target.name
        // A Cancel after the redirect ends the code exchange instead of the wait.
        if error is CancellationError || (error as? URLError)?.code == .cancelled { return nil }
        if let callback = error as? OAuthCallbackError {
            switch callback {
            case .cancelled: return nil
            case .timedOut: return "Timed out waiting for the browser. Try again for \(name)."
            case .listenerFailed: return "Could not open a local callback for \(name). Try again."
            }
        }
        if case ProvisionError.emailMismatch(_, let got) = error {
            return "The browser signed in as \(got), not \(name). Nothing was changed."
        }
        return "Could not sign \(name) in to Claude Code. Make sure the Browser profile is "
            + "logged in to claude.ai as \(name), then try again."
    }

    static func message(for error: SwitchError, target: Account) -> String {
        let name = target.email ?? target.name
        switch error {
        case .notCaptured:
            return "Run /login once in Claude Code with \(name) so the dashboard can keep its login."
        case .loginExpired:
            return "The saved Claude Code login for \(name) has expired. Run /login once with it."
        case .activeAccountNotInDashboard(let email):
            return "Claude Code is signed in as \(email), which is not in the dashboard. "
                + "Add it first, or its login would be lost."
        case .keychain:
            return "Could not update Claude Code's Keychain entry. Nothing was changed."
        case .config:
            return "Could not update Claude Code's .claude.json. The previous account was restored."
        case .verifyFailed:
            return "The switch could not be confirmed. Check /status in Claude Code."
        case .activeAccountUnknown:
            return "Claude Code is signed in to an account that its .claude.json does not name. "
                + "Run /login in Claude Code with that account first, or its login would be lost."
        case .rollbackFailed:
            return "Claude Code's Keychain may now hold \(name)'s login, but its .claude.json still names the previous account. "
                + "Run /login in Claude Code to fix it."
        }
    }

    // MARK: - Pin

    func togglePin(for accountId: UUID) {
        let wasPinned = accountStore.accounts.first(where: { $0.id == accountId })?.isPinned ?? false

        // Unpin all accounts
        for account in accountStore.accounts where account.isPinned {
            var updated = account
            updated.isPinned = false
            accountStore.updateAccount(updated)
        }

        // If it wasn't pinned before, pin it now
        if !wasPinned, var target = accountStore.accounts.first(where: { $0.id == accountId }) {
            target.isPinned = true
            accountStore.updateAccount(target)
        }
    }

    // MARK: - Navigation

    func openAccount(_ id: UUID, window: UsageWindow) {
        preselectedWindow = window
        selection = .account(id)
    }

    /// A row the user clicked in the sidebar. Moving to another row resets the
    /// chart window, so account B never opens on the window last chosen for A;
    /// `openAccount` (a gauge tap) sets the window instead and does not come here.
    ///
    ///     vm.selectFromSidebar(.account(id))   // pane opens on the 5h chart
    func selectFromSidebar(_ item: SidebarItem) {
        guard item != selection else { return }
        preselectedWindow = .fiveHour
        selection = item
    }

    // MARK: - Menubar Label

    /// Refreshes in a row that must fail before the menu bar shows a sync error.
    static let menuBarSyncFailureThreshold = 3

    /// The account the menu bar stands for, among the SELECTED profile's members: the pinned one
    /// with usage, else the profile's active account with usage, else its first (burn-rate order)
    /// with usage; with no usage anywhere, the same order without the usage condition. A pinned
    /// account outside the profile is ignored; a profile with no members has none.
    var menuBarState: AccountUsageState? {
        let selectedId = profileStore.selectedId
        let members = accountStates(in: selectedId)
        let pinned = members.first { $0.account.isPinned }
        let active = members.first { isActive($0, in: selectedId) }
        if let pinned, pinned.usage != nil { return pinned }
        if let active, active.usage != nil { return active }
        return members.first { $0.usage != nil } ?? pinned ?? active ?? members.first
    }

    /// True when the menu bar account's usage cannot be synced: its last
    /// `menuBarSyncFailureThreshold` refreshes all failed, or its session expired.
    /// The label then drops the stale percentage for a sync-error mark.
    ///
    ///     state.consecutiveFailures = 3   // -> menuBarSyncFailing == true
    var menuBarSyncFailing: Bool {
        guard let state = menuBarState else { return false }
        return state.account.status == .expired
            || state.consecutiveFailures >= Self.menuBarSyncFailureThreshold
    }

    private var menuBarSource: UsageLimit? {
        menuBarState?.usage?.fiveHour
    }

    var menuBarPercentText: String {
        guard let limit = menuBarSource else { return "--" }
        return "\(Int(limit.utilization))%"
    }

    var menuBarTimeText: String? {
        guard let limit = menuBarSource,
              let reset = limit.resetsAt else { return nil }
        let remaining = reset.timeIntervalSinceNow
        guard remaining > 0 else { return nil }
        let h = Int(remaining) / 3600
        let m = (Int(remaining) % 3600) / 60
        return "\(h)h\(String(format: "%02d", m))m"
    }

    // MARK: - Color

    static func usageColor(for utilization: Double) -> Color {
        // HSB interpolation: hue 120° (green) → 0° (red)
        let hue = max(0, min(120, 120 * (1 - utilization / 100))) / 360
        return Color(hue: hue, saturation: 0.7, brightness: 0.85)
    }

    /// Burn rate = utilization / time remaining. Higher = consuming faster = shown first.
    static func burnRate(for state: AccountUsageState) -> Double {
        burnRate(for: state, now: Date())
    }

    /// The same rate measured at one fixed `now`, so a whole list compares on one clock.
    static func burnRate(for state: AccountUsageState, now: Date) -> Double {
        guard state.account.status == .active,
              let usage = state.usage else {
            return -1  // expired/error/no-data go to bottom
        }

        let utilization = usage.fiveHour.utilization
        let timeRemaining: TimeInterval
        if let resetsAt = usage.fiveHour.resetsAt {
            timeRemaining = max(resetsAt.timeIntervalSince(now), 60)
        } else {
            timeRemaining = 18000  // assume full 5h if no reset time
        }

        return utilization / timeRemaining
    }

    // MARK: - Private

    private func syncStates(with accounts: [Account]) {
        let existingMap = Dictionary(uniqueKeysWithValues: accountStates.map { ($0.id, $0) })
        forgetLogins(of: Set(existingMap.keys).subtracting(accounts.map(\.id)))
        accountStates = accounts.map { account in
            if let existing = existingMap[account.id] {
                return AccountUsageState(
                    id: account.id,
                    account: account,
                    usage: existing.usage,
                    isLoading: existing.isLoading,
                    error: existing.error,
                    burnRates: existing.burnRates,
                    consecutiveFailures: existing.consecutiveFailures
                )
            }
            return AccountUsageState(id: account.id, account: account)
        }
        // Sort: pinned > (active Claude Code if no pin) > burn rate
        sortStates()
        // A removed account cannot stay selected: fall back to the dashboard.
        if case .account(let id) = selection, !accounts.contains(where: { $0.id == id }) {
            selection = .dashboard
        }
    }

    private static func fetchWithRetry<T>(
        maxAttempts: Int = 3,
        delay: TimeInterval = 1.0,
        operation: () async throws -> T
    ) async throws -> T {
        var lastError: Error?
        for attempt in 0..<maxAttempts {
            do {
                return try await operation()
            } catch UsageAPIError.authExpired {
                throw UsageAPIError.authExpired
            } catch {
                lastError = error
                if attempt < maxAttempts - 1 {
                    try? await Task.sleep(nanoseconds: UInt64(delay * 1_000_000_000))
                }
            }
        }
        throw lastError!
    }

    func sortStates() {
        let anyPinned = accountStates.contains { $0.account.isPinned }
        accountStates.sort { lhs, rhs in
            // 1. Pinned first
            if lhs.account.isPinned != rhs.account.isPinned {
                return lhs.account.isPinned
            }
            // 2. If no account is pinned anywhere, active Claude Code account next
            if !anyPinned {
                let lhsActive = isActiveClaudeCodeAccount(lhs)
                let rhsActive = isActiveClaudeCodeAccount(rhs)
                if lhsActive != rhsActive { return lhsActive }
            }
            // 3. Burn rate (unchanged)
            return DashboardViewModel.burnRate(for: lhs) > DashboardViewModel.burnRate(for: rhs)
        }
    }
}
