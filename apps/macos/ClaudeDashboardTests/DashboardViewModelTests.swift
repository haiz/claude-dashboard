import XCTest
@testable import ClaudeDashboard

@MainActor
final class DashboardViewModelTests: XCTestCase {

    private var tempDir: URL!
    private var defaultsSuiteName: String!
    private var defaults: UserDefaults!

    override func setUp() {
        super.setUp()
        tempDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("DashboardViewModelTests-\(UUID().uuidString)")
        try? FileManager.default.createDirectory(at: tempDir, withIntermediateDirectories: true)
        defaultsSuiteName = StoreFixture.makeSuiteName()
        defaults = UserDefaults(suiteName: defaultsSuiteName)!
    }

    override func tearDown() {
        try? FileManager.default.removeItem(at: tempDir)
        // `removePersistentDomain` is what left a 42-byte plist per test in
        // ~/Library/Preferences; `StoreFixture.destroy` is the cleanup that
        // actually holds. See its doc comment.
        StoreFixture.destroy(suite: defaultsSuiteName)
        MockURLProtocol.requestHandler = nil
        super.tearDown()
    }

    // MARK: - Helpers

    private func makeAccount(orgId: String? = nil, pinned: Bool = false, name: String = "Test", email: String? = nil, accountUuid: String? = nil, profilePath: String = "Profile 1") -> Account {
        Account(
            id: UUID(),
            name: name,
            email: email,
            browserProfilePath: profilePath,
            browserProfileName: nil,
            orgId: orgId,
            accountUuid: accountUuid,
            plan: .max5x,
            lastSynced: nil,
            status: .active,
            isPinned: pinned,
            source: .browser
        )
    }

    private func makeViewModel(detectorEmail: String? = nil) throws -> DashboardViewModel {
        let detectorFile = tempDir.appendingPathComponent(".claude.json-\(UUID().uuidString)")
        if let email = detectorEmail {
            let body = """
            {"oauthAccount":{"emailAddress":"\(email)"}}
            """
            try body.write(to: detectorFile, atomically: true, encoding: .utf8)
        }
        let detector = ClaudeCodeAccountDetector(fileURL: detectorFile)
        let store = AccountStore(defaults: defaults)
        // Its own profile store: the menu bar reads the selected profile's members.
        return DashboardViewModel(accountStore: store, ccDetector: detector,
                                  profileStore: ProfileStore(defaults: defaults, home: tempDir.path))
    }

    /// Shows the states on the dashboard as members of Default, as a refresh of stored accounts would.
    private func setStates(_ vm: DashboardViewModel, _ states: [AccountUsageState]) {
        vm.profileStore.addAccounts(states.map(\.id), to: Profile.defaultId)
        vm.accountStates = states
    }

    // MARK: - isActiveClaudeCodeAccount

    func testIsActiveClaudeCodeAccount_matchesByEmail() throws {
        let vm = try makeViewModel(detectorEmail: "user@example.com")
        let state = AccountUsageState(id: UUID(), account: makeAccount(email: "user@example.com"))
        XCTAssertTrue(vm.isActiveClaudeCodeAccount(state))
    }

    func testIsActiveClaudeCodeAccount_falseWhenEmailsDiffer() throws {
        let vm = try makeViewModel(detectorEmail: "user@example.com")
        let state = AccountUsageState(id: UUID(), account: makeAccount(email: "other@example.com"))
        XCTAssertFalse(vm.isActiveClaudeCodeAccount(state))
    }

    func testIsActiveClaudeCodeAccount_falseWhenDetectorReturnsNil() throws {
        let vm = try makeViewModel(detectorEmail: nil)
        let state = AccountUsageState(id: UUID(), account: makeAccount(email: "user@example.com"))
        XCTAssertFalse(vm.isActiveClaudeCodeAccount(state))
    }

    func testIsActiveClaudeCodeAccount_falseWhenAccountEmailNil() throws {
        let vm = try makeViewModel(detectorEmail: "user@example.com")
        let state = AccountUsageState(id: UUID(), account: makeAccount(email: nil))
        XCTAssertFalse(vm.isActiveClaudeCodeAccount(state))
    }

    // MARK: - sortStates

    /// Builds a state whose burn rate resolves to `utilization / timeRemaining`.
    /// Higher burn rate sorts earlier under the existing logic.
    private func makeState(account: Account, utilization: Double, resetsIn: TimeInterval) -> AccountUsageState {
        let fiveHour = UsageLimit(
            utilization: utilization,
            resetsAt: Date().addingTimeInterval(resetsIn)
        )
        let sevenDay = UsageLimit(utilization: 0, resetsAt: nil)
        let usage = UsageData(
            fiveHour: fiveHour,
            sevenDay: sevenDay
        )
        return AccountUsageState(id: account.id, account: account, usage: usage)
    }

    func testSortStates_pinnedRespectedOverActiveCC() throws {
        let vm = try makeViewModel(detectorEmail: "active@x.com")
        // A is pinned but NOT the active CC account.
        // B matches the active CC account but is not pinned.
        // Expected order: A (pinned), then B (active).
        let a = makeAccount(pinned: true, name: "A", email: "other@x.com")
        let b = makeAccount(pinned: false, name: "B", email: "active@x.com")
        vm.accountStates = [
            makeState(account: b, utilization: 10, resetsIn: 3600),
            makeState(account: a, utilization: 10, resetsIn: 3600),
        ]
        vm.sortStates()
        XCTAssertEqual(vm.accountStates.map(\.account.name), ["A", "B"])
    }

    func testSortStates_activeCCBoostedWhenNoPin() throws {
        let vm = try makeViewModel(detectorEmail: "active@x.com")
        // No pins. A has HIGHER burn rate than B. B matches active CC.
        // Expected order: B (active CC) first, A second.
        let a = makeAccount(pinned: false, name: "A", email: "other@x.com")
        let b = makeAccount(pinned: false, name: "B", email: "active@x.com")
        vm.accountStates = [
            makeState(account: a, utilization: 90, resetsIn: 3600),  // high burn rate
            makeState(account: b, utilization: 10, resetsIn: 3600),  // low burn rate but active
        ]
        vm.sortStates()
        XCTAssertEqual(vm.accountStates.map(\.account.name), ["B", "A"])
    }

    func testSortStates_fallsBackToBurnRate_whenNoMatch() throws {
        let vm = try makeViewModel(detectorEmail: "nonexistent@x.com")
        // No pins. No account matches active CC email.
        // Expected: sorted by burn rate alone (A before B).
        let a = makeAccount(pinned: false, name: "A", email: "a@x.com")
        let b = makeAccount(pinned: false, name: "B", email: "b@x.com")
        vm.accountStates = [
            makeState(account: b, utilization: 10, resetsIn: 3600),
            makeState(account: a, utilization: 90, resetsIn: 3600),
        ]
        vm.sortStates()
        XCTAssertEqual(vm.accountStates.map(\.account.name), ["A", "B"])
    }

    func testSortStates_fallsBackToBurnRate_whenDetectorHasNoEmail() throws {
        let vm = try makeViewModel(detectorEmail: nil)
        // Detector returned nil, so active-CC layer is inert.
        let a = makeAccount(pinned: false, name: "A", email: "a@x.com")
        let b = makeAccount(pinned: false, name: "B", email: "b@x.com")
        vm.accountStates = [
            makeState(account: b, utilization: 10, resetsIn: 3600),
            makeState(account: a, utilization: 90, resetsIn: 3600),
        ]
        vm.sortStates()
        XCTAssertEqual(vm.accountStates.map(\.account.name), ["A", "B"])
    }

    // MARK: - menuBarLabel

    func testMenuBarLabel_showsPinnedAccount() throws {
        let vm = try makeViewModel(detectorEmail: nil)
        let a = makeAccount(pinned: true, name: "A")
        let b = makeAccount(pinned: false, name: "B")
        setStates(vm, [
            makeState(account: a, utilization: 30, resetsIn: 3600),
            makeState(account: b, utilization: 90, resetsIn: 3600),
        ])
        vm.sortStates()
        // Menu bar should show pinned account A (30%), not B (90%)
        XCTAssertTrue(vm.menuBarPercentText.hasPrefix("30%"))
    }

    func testMenuBarLabel_showsFirstSortedAccount_whenNoPinned() throws {
        let vm = try makeViewModel(detectorEmail: "active@x.com")
        // B is active CC account with low utilization.
        // A has higher utilization but is not the active CC account.
        // After sort: B first (active CC), then A.
        // Menu bar should show B's data (first sorted), not A's (highest utilization).
        let a = makeAccount(pinned: false, name: "A", email: "other@x.com")
        let b = makeAccount(pinned: false, name: "B", email: "active@x.com")
        setStates(vm, [
            makeState(account: a, utilization: 90, resetsIn: 3600),
            makeState(account: b, utilization: 10, resetsIn: 3600),
        ])
        vm.sortStates()
        // Before fix: would show "90%" (max utilization = A)
        // After fix: shows "10%" (first sorted = B, the active CC account)
        XCTAssertTrue(vm.menuBarPercentText.hasPrefix("10%"))
    }

    // MARK: - menu bar sync error

    func testMenuBarSyncFailing_needsThreeFailedRefreshesOfTheMenuBarAccount() throws {
        let vm = try makeViewModel(detectorEmail: nil)
        let a = makeAccount(pinned: true, name: "A")
        var stateA = makeState(account: a, utilization: 30, resetsIn: 3600)
        stateA.consecutiveFailures = 2
        setStates(vm, [stateA])
        XCTAssertFalse(vm.menuBarSyncFailing, "two failures are not enough")
        vm.accountStates[0].consecutiveFailures = 3
        XCTAssertTrue(vm.menuBarSyncFailing)
    }

    func testMenuBarSyncFailing_ignoresAccountsNotOnTheMenuBar() throws {
        let vm = try makeViewModel(detectorEmail: nil)
        let a = makeAccount(pinned: true, name: "A")
        let b = makeAccount(pinned: false, name: "B")
        var stateB = makeState(account: b, utilization: 90, resetsIn: 3600)
        stateB.consecutiveFailures = 5
        setStates(vm, [makeState(account: a, utilization: 30, resetsIn: 3600), stateB])
        XCTAssertFalse(vm.menuBarSyncFailing, "B fails but the menu bar shows pinned A")
        vm.accountStates[0].account.isPinned = false
        vm.accountStates[1].account.isPinned = true
        XCTAssertEqual(vm.menuBarState?.id, b.id)
        XCTAssertTrue(vm.menuBarSyncFailing, "pinning B moves the menu bar to the failing account")
    }

    func testMenuBarSyncFailing_expiredMenuBarAccount() throws {
        let vm = try makeViewModel(detectorEmail: nil)
        var a = makeAccount(pinned: true, name: "A")
        a.status = .expired
        setStates(vm, [makeState(account: a, utilization: 30, resetsIn: 3600)])
        XCTAssertTrue(vm.menuBarSyncFailing)
    }

    func testMenuBarSyncFailing_falseWithoutAccounts() throws {
        let vm = try makeViewModel(detectorEmail: nil)
        vm.accountStates = []
        XCTAssertFalse(vm.menuBarSyncFailing)
    }

    func testSyncErrorText_showsLastSuccessTimeOrDate() {
        let now = Date()
        XCTAssertEqual(MenuBarPopover.syncErrorText(name: "alice", lastSuccess: nil, now: now),
                       "Sync failing for alice")
        let today = MenuBarPopover.syncErrorText(name: "alice", lastSuccess: now, now: now)
        XCTAssertEqual(today, "Sync failing for alice · last success "
                       + now.formatted(date: .omitted, time: .shortened))
        let old = now.addingTimeInterval(-3 * 86400)
        XCTAssertEqual(MenuBarPopover.syncErrorText(name: "alice", lastSuccess: old, now: now),
                       "Sync failing for alice · last success "
                       + old.formatted(date: .abbreviated, time: .shortened))
    }

    func testSortStates_activeCCNotBoosted_whenOtherAccountIsPinned() throws {
        let vm = try makeViewModel(detectorEmail: "active@x.com")
        // C is pinned. B is the active CC account but unpinned.
        // A is unpinned with a higher burn rate than B.
        // Expected: C first (pinned), then A and B by burn rate (CC boost is inactive
        // because some account is pinned).
        let a = makeAccount(pinned: false, name: "A", email: "a@x.com")
        let b = makeAccount(pinned: false, name: "B", email: "active@x.com")
        let c = makeAccount(pinned: true, name: "C", email: "c@x.com")
        vm.accountStates = [
            makeState(account: b, utilization: 10, resetsIn: 3600),
            makeState(account: a, utilization: 90, resetsIn: 3600),
            makeState(account: c, utilization: 50, resetsIn: 3600),
        ]
        vm.sortStates()
        XCTAssertEqual(vm.accountStates.map(\.account.name), ["C", "A", "B"])
    }

    // MARK: - Reset settings

    func testResetSettingsToDefaults() throws {
        let (vm, _) = try makeViewModelWithStore()
        vm.autoRefreshEnabled = false
        vm.autoRefreshMinutes = 30
        vm.setAutoPingEnabled(true)
        vm.autoSwitchSettings.fiveHourThreshold = 60
        vm.criticalSettings.pace = 90
        vm.showBurnAnimals = true

        vm.resetSettingsToDefaults()

        XCTAssertTrue(vm.autoRefreshEnabled)
        XCTAssertEqual(vm.autoRefreshMinutes, 5)
        XCTAssertFalse(vm.pingController.isAutoPingEnabled)
        XCTAssertEqual(vm.autoSwitchSettings.fiveHourThreshold, 95)
        XCTAssertEqual(vm.criticalSettings.pace, 50)
        XCTAssertFalse(vm.showBurnAnimals)
    }

    func testResetSettingsTurnsOffLaunchAtLogin() throws {
        let svc = InMemoryLoginItemService()
        svc.status = .enabled
        let (vm, _) = try makeViewModelWithStore(launchAtLogin: LaunchAtLoginController(service: svc))
        XCTAssertTrue(vm.launchAtLogin.isOn)

        vm.resetSettingsToDefaults()

        XCTAssertEqual(svc.status, .notRegistered)
        XCTAssertFalse(vm.launchAtLogin.isOn)
    }

    func testResetSettingsWhenLaunchAtLoginOffHasNoError() throws {
        let svc = InMemoryLoginItemService()
        let (vm, _) = try makeViewModelWithStore(launchAtLogin: LaunchAtLoginController(service: svc))

        vm.resetSettingsToDefaults()

        XCTAssertEqual(svc.status, .notRegistered)
        XCTAssertNil(vm.launchAtLogin.errorMessage)
    }

    func testShowBurnAnimals_defaultsOffAndPersists() throws {
        AppDefaults.shared.removeObject(forKey: AppDefaults.showBurnAnimalsKey)
        defer { AppDefaults.shared.removeObject(forKey: AppDefaults.showBurnAnimalsKey) }
        let (vm, _) = try makeViewModelWithStore()
        XCTAssertFalse(vm.showBurnAnimals)

        vm.showBurnAnimals = true
        XCTAssertTrue(AppDefaults.shared.bool(forKey: AppDefaults.showBurnAnimalsKey))
        let (reloaded, _) = try makeViewModelWithStore()
        XCTAssertTrue(reloaded.showBurnAnimals)
    }

    // MARK: - Burn animal activity

    private func respondFiveHour(_ body: @escaping () -> (Int, Double)) {
        MockURLProtocol.requestHandler = { request in
            let path = request.url?.path ?? ""
            let (status, five) = body()
            let json = path.hasSuffix("/usage")
                ? "{\"five_hour\":{\"utilization\":\(five),\"resets_at\":\"2030-01-01T00:00:00.000Z\"},\"seven_day\":{\"utilization\":1,\"resets_at\":null}}"
                : "[]"
            let response = HTTPURLResponse(url: request.url!, statusCode: path.hasSuffix("/usage") ? status : 200,
                                           httpVersion: nil, headerFields: nil)!
            return (response, Data(json.utf8))
        }
    }

    /// A view model on a controllable monotonic clock; `time` is the injected "now". The burn-rate
    /// wall clock advances with it, so refreshes 100 s apart on `time` are 100 s apart to the tracker.
    private func makeAnimalFixture(time: Box<TimeInterval>) async throws
        -> (DashboardViewModel, Account) {
        // `showBurnAnimals` lives in the shared test defaults; start every test from off.
        AppDefaults.shared.removeObject(forKey: AppDefaults.showBurnAnimalsKey)
        addTeardownBlock { AppDefaults.shared.removeObject(forKey: AppDefaults.showBurnAnimalsKey) }
        let clock = AnimalDisplayClock(now: { time.value }, scheduler: { _, _ in {} })
        let (vm, store) = try makeViewModelWithStore(
            animalClock: clock, now: { Date(timeIntervalSince1970: 1_000_000 + time.value) })
        let account = makeAccount(orgId: "org-1", email: "a@x.com", accountUuid: "u1")
        store.addAccount(account)
        store.saveSessionKey("sk-test", for: account.id)
        await Task.yield()
        XCTAssertEqual(vm.accountStates.count, 1)
        clock.gaugeAppeared()                       // a 5h gauge center on screen
        return (vm, account)
    }

    final class Box<T> { var value: T; init(_ v: T) { value = v } }

    func testAnimalActivity_utilizationChangeMakesActive_unchangedDoesNotMove() async throws {
        let time = Box<TimeInterval>(1000)
        var five = 10.0
        respondFiveHour { (200, five) }
        let (vm, account) = try await makeAnimalFixture(time: time)
        vm.showBurnAnimals = true

        await vm.refreshAll()                       // baseline
        XCTAssertFalse(vm.isAnimalActive(accountID: account.id))

        XCTAssertFalse(vm.animalClock.isRunning, "nothing eligible yet")

        time.value = 1100; five = 20
        await vm.refreshAll()                       // change at 1100
        XCTAssertTrue(vm.isAnimalActive(accountID: account.id))
        XCTAssertTrue(vm.animalClock.isRunning, "the changing refresh starts the clock")

        time.value = 1500                           // unchanged: must not extend
        await vm.refreshAll()
        time.value = 1701                           // 601 s after the change
        XCTAssertFalse(vm.isAnimalActive(accountID: account.id))
    }

    func testAnimalActivity_failedRefreshDoesNotMoveTimestamp() async throws {
        let time = Box<TimeInterval>(1000)
        var five = 10.0
        var status = 200
        respondFiveHour { (status, five) }
        let (vm, account) = try await makeAnimalFixture(time: time)
        vm.showBurnAnimals = true
        await vm.refreshAll()

        time.value = 1100; five = 20
        await vm.refreshAll()                       // change at 1100

        time.value = 1500; five = 30; status = 500  // would be a change, but it fails
        await vm.refreshAll()
        time.value = 1701
        XCTAssertFalse(vm.isAnimalActive(accountID: account.id),
                       "a failed refresh must not extend the window")
    }

    func testAnimalActivity_settingOffIsNeverActive() async throws {
        let time = Box<TimeInterval>(1000)
        var five = 10.0
        respondFiveHour { (200, five) }
        let (vm, account) = try await makeAnimalFixture(time: time)
        await vm.refreshAll()
        five = 20
        await vm.refreshAll()
        XCTAssertFalse(vm.isAnimalActive(accountID: account.id))
        vm.showBurnAnimals = true
        XCTAssertTrue(vm.isAnimalActive(accountID: account.id), "re-enable uses the retained activity")
    }

    /// The views' payload: nil while the setting is off (the layer goes away at once, not
    /// frozen), and its asset closure lapses after 600 s with no refresh.
    func testBurnAnimalSource_followsSettingAndExpiry() async throws {
        let time = Box<TimeInterval>(1000)
        var five = 10.0
        respondFiveHour { (200, five) }
        let (vm, _) = try await makeAnimalFixture(time: time)
        await vm.refreshAll()
        time.value = 1100; five = 20
        await vm.refreshAll()                       // rising: burn animal + activity at 1100
        let state = try XCTUnwrap(vm.accountStates.first)
        XCTAssertNotNil(state.burnRates?.fiveHour?.animal)
        XCTAssertNil(vm.burnAnimalSource(for: state), "setting off: no payload")

        vm.showBurnAnimals = true
        let source = try XCTUnwrap(vm.burnAnimalSource(for: state))
        XCTAssertTrue(source.clock === vm.animalClock, "the one shared clock")
        XCTAssertEqual(source.assetID(), vm.animalAsset(for: state))
        XCTAssertNotNil(source.assetID())

        time.value = 1701                           // 601 s after the change, no refresh
        XCTAssertNil(source.assetID())

        time.value = 1200
        XCTAssertTrue(vm.animalClock.isRunning)
        vm.showBurnAnimals = false
        XCTAssertFalse(vm.animalClock.isRunning, "setting off stops the clock")
        XCTAssertNil(vm.burnAnimalSource(for: state))
        XCTAssertNil(source.assetID(), "an old payload also stops at once")
    }

    // MARK: - Burn rate recording

    /// A failed fetch keeps the stored usage, but stamping that stale value with the failed
    /// refresh's time would halve the next rise's interval: 50@0, stale 50@60, 60@120 reads as
    /// 10 %/min (rocket). Only successful fetches count, so it is the clean 5 %/min (cheetah).
    func testFailedRefreshRecordsNoBurnSample() async throws {
        let time = Box<TimeInterval>(1000)
        var five = 50.0
        var status = 200
        respondFiveHour { (status, five) }
        let (vm, _) = try await makeAnimalFixture(time: time)
        await vm.refreshAll()                       // 50 at 1000

        time.value = 1060; status = 500
        await vm.refreshAll()                       // fails; stored usage stays 50

        time.value = 1120; status = 200; five = 60
        await vm.refreshAll()                       // 60 at 1120
        let fiveHour = try XCTUnwrap(vm.accountStates.first?.burnRates?.fiveHour)
        XCTAssertEqual(fiveHour.level, 5, "a cheetah, as without the failed refresh")
        XCTAssertEqual(fiveHour.projectedTime, 480, accuracy: 0.001)
    }

    /// The full refresh's own `updateBurnPoll(afterFullRefresh:)` call starts the poll for a
    /// cheetah and stops it once no account is fast.
    func testFullRefreshStartsAndStopsTheBurnPoll() async throws {
        AppDefaults.shared.removeObject(forKey: "autoRefreshEnabled")
        let time = Box<TimeInterval>(1000)
        var five = 50.0
        respondFiveHour { (200, five) }
        let (vm, _) = try await makeAnimalFixture(time: time)
        addTeardownBlock { vm.burnPollTask?.cancel() }
        XCTAssertTrue(vm.autoRefreshEnabled)
        await vm.refreshAll()                       // 50 at 1000: no rate yet
        XCTAssertNil(vm.burnPollTask)

        time.value = 1120; five = 60
        await vm.refreshAll()                       // 5 %/min: cheetah
        XCTAssertEqual(vm.accountStates.first?.burnRates?.fiveHour?.level, 5)
        XCTAssertNotNil(vm.burnPollTask, "a full refresh with a cheetah starts the poll")

        time.value = 1440
        await vm.refreshAll()                       // unchanged, 440 s after A: rate 0, nothing fast
        XCTAssertNil(vm.accountStates.first?.burnRates?.fiveHour)
        XCTAssertNil(vm.burnPollTask, "a full refresh with no fast account stops the poll")
    }

    func testShowBurnAnimalsDoesNotAffectSorting() throws {
        let vm = try makeViewModel()
        let a = makeAccount(name: "A", email: "a@x.com")
        let b = makeAccount(name: "B", email: "b@x.com")
        vm.accountStates = [makeState(account: a, utilization: 10, resetsIn: 3600),
                            makeState(account: b, utilization: 90, resetsIn: 3600)]
        vm.showBurnAnimals = false
        vm.sortStates()
        let off = vm.accountStates.map(\.account.name)
        vm.showBurnAnimals = true
        vm.sortStates()
        XCTAssertEqual(vm.accountStates.map(\.account.name), off)
        XCTAssertEqual(off, ["B", "A"])
        AppDefaults.shared.removeObject(forKey: AppDefaults.showBurnAnimalsKey)
    }

    // MARK: - Identity backfill

    /// A view model wired to an explicit store and a MockURLProtocol-backed
    /// API service, so a refresh can be driven end to end.
    /// `cookieProvider` is keyed by the account's profile path, so a multi-account
    /// test can hand one profile a working session and another none at all.
    private func makeViewModelWithStore(
        cookies: ChromeCookieResult = ChromeCookieResult(sessionKey: nil, orgId: nil),
        cookieProvider: ((String, Browser) -> ChromeCookieResult)? = nil,
        loginPageOpener: @escaping (Account) -> Bool = { _ in false },
        dataAccessSettingsOpener: @escaping () -> Bool = { false },
        pinger: Pinging = FakePinger(),
        animalClock: AnimalDisplayClock? = nil,
        launchAtLogin: LaunchAtLoginController? = nil,
        now: @escaping () -> Date = Date.init
    ) throws -> (DashboardViewModel, AccountStore) {
        let detectorFile = tempDir.appendingPathComponent(".claude.json-\(UUID().uuidString)")
        let detector = ClaudeCodeAccountDetector(fileURL: detectorFile)
        let store = AccountStore(defaults: defaults)
        let config = URLSessionConfiguration.ephemeral
        config.protocolClasses = [MockURLProtocol.self]
        let api = UsageAPIService(session: URLSession(configuration: config))
        // Isolated SQLite files: a refresh this view model starts can outlive the test,
        // and the default stores point at the user's real databases.
        let pingController = PingController(
            service: pinger,
            logStore: PingLogStore(dbPath: tempDir.appendingPathComponent("pings.sqlite").path),
            defaults: defaults)
        let vm = DashboardViewModel(
            accountStore: store,
            apiService: api,
            logStore: UsageLogStore(dbPath: tempDir.appendingPathComponent("usage.sqlite").path),
            ccDetector: detector,
            cookieProvider: cookieProvider ?? { _, _ in cookies },
            loginPageOpener: loginPageOpener,
            dataAccessSettingsOpener: dataAccessSettingsOpener,
            autoSwitchLogStore: AutoSwitchLogStore(
                dbPath: tempDir.appendingPathComponent("auto_switch.sqlite").path),
            pingController: pingController,
            animalClock: animalClock,
            launchAtLogin: launchAtLogin,
            now: now)
        return (vm, store)
    }

    private static let emptyUsageJSON = """
    {"five_hour":{"utilization":0,"resets_at":null},"seven_day":{"utilization":0,"resets_at":null}}
    """

    private func respond(accountBody: String) {
        MockURLProtocol.requestHandler = { request in
            let path = request.url?.path ?? ""
            let body: String
            if path == "/api/account" {
                body = accountBody
            } else if path.hasSuffix("/usage") {
                body = Self.emptyUsageJSON
            } else {
                body = "[]"
            }
            let response = HTTPURLResponse(url: request.url!, statusCode: 200,
                                           httpVersion: nil, headerFields: nil)!
            return (response, Data(body.utf8))
        }
    }

    /// Counts each refresh once (after `fetchWithRetry`'s own attempts): the third failed
    /// refresh in a row flags the menu bar, one success clears it.
    func testRefreshCountsFailuresAndSuccessClearsTheMenuBarSyncError() async throws {
        let failing = Box(false)
        MockURLProtocol.requestHandler = { request in
            let body = (request.url?.path ?? "").hasSuffix("/usage") ? Self.emptyUsageJSON : "[]"
            return (HTTPURLResponse(url: request.url!, statusCode: 200, httpVersion: nil,
                                    headerFields: nil)!, Data(body.utf8))
        }
        let (vm, store) = try makeViewModelWithStore()
        let account = makeAccount(orgId: "org-1", pinned: true, accountUuid: "acct-1")
        store.addAccount(account)
        store.saveSessionKey("sk-test", for: account.id)
        await Task.yield()
        XCTAssertEqual(vm.accountStates.count, 1, "sanity: account reached accountStates")
        // The view model's own launch refresh must finish first, or it would count too.
        for _ in 0..<300 where vm.isRefreshing { try await Task.sleep(nanoseconds: 10_000_000) }
        XCTAssertFalse(vm.isRefreshing)

        failing.value = true
        MockURLProtocol.requestHandler = { request in
            let path = request.url?.path ?? ""
            let fail = failing.value && path.hasSuffix("/usage")
            let body = path.hasSuffix("/usage") ? Self.emptyUsageJSON : "[]"
            let response = HTTPURLResponse(url: request.url!, statusCode: fail ? 500 : 200,
                                           httpVersion: nil, headerFields: nil)!
            return (response, Data((fail ? "oops" : body).utf8))
        }

        await vm.refreshAll()
        await vm.refreshAll()
        XCTAssertEqual(vm.accountStates.first?.consecutiveFailures, 2)
        XCTAssertFalse(vm.menuBarSyncFailing)
        await vm.refreshAll()
        XCTAssertTrue(vm.menuBarSyncFailing)

        failing.value = false
        await vm.refreshAll()
        XCTAssertEqual(vm.accountStates.first?.consecutiveFailures, 0)
        XCTAssertFalse(vm.menuBarSyncFailing)
    }

    func testRefreshBackfillsAccountUuidAndEmailWhenMissing() async throws {
        let (vm, store) = try makeViewModelWithStore()
        // A stored account written before accountUuid existed.
        let account = makeAccount(orgId: "org-1", email: nil)
        store.addAccount(account)
        store.saveSessionKey("sk-test", for: account.id)

        respond(accountBody: #"{"uuid":"acct-1","email_address":"person@example.com","memberships":[]}"#)

        // AccountStore.$accounts reaches the view model via .receive(on: .main),
        // which dispatches asynchronously; without yielding here, refreshAll's
        // synchronous account-collection loop would run against the stale
        // (pre-add) accountStates and never touch this account at all.
        await Task.yield()
        XCTAssertEqual(vm.accountStates.count, 1, "sanity: account must reach accountStates before refreshAll runs")

        await vm.refreshAll()

        let updated = store.accounts.first { $0.id == account.id }
        XCTAssertEqual(updated?.accountUuid, "acct-1")
        XCTAssertEqual(updated?.email, "person@example.com")
    }

    // MARK: - Auto ping

    /// Waits for the background auto pings started by `refreshAll`. The view
    /// model's own launch refresh can claim the account first, so this waits on
    /// the pinger rather than on one particular task.
    private func waitForPings(_ pinger: FakePinger, count: Int) async throws {
        for _ in 0..<300 where pinger.calls.count < count {
            try await Task.sleep(nanoseconds: 10_000_000)
        }
        await Task.yield()
    }

    private func addIdleAccount(to store: AccountStore, vm: DashboardViewModel) async -> Account {
        let account = makeAccount(orgId: "org-1", accountUuid: "acct-1")
        store.addAccount(account)
        store.saveSessionKey("sk-test", for: account.id)
        respond(accountBody: #"{"uuid":"acct-1","email_address":"person@example.com","memberships":[]}"#)
        await Task.yield()
        XCTAssertEqual(vm.accountStates.count, 1, "sanity: account must reach accountStates before refreshAll runs")
        return account
    }

    func testRefreshAutoPingsAnAccountWhoseWindowIsNotRunning() async throws {
        let pinger = FakePinger()
        let (vm, store) = try makeViewModelWithStore(pinger: pinger)
        _ = await addIdleAccount(to: store, vm: vm)
        vm.pingController.isAutoPingEnabled = true

        await vm.refreshAll()
        try await waitForPings(pinger, count: 1)

        XCTAssertEqual(pinger.calls, ["org-1"])
    }

    func testLaterRefreshesDoNotPingAgainWhileTheApiStillReportsNull() async throws {
        let pinger = FakePinger()
        let (vm, store) = try makeViewModelWithStore(pinger: pinger)
        _ = await addIdleAccount(to: store, vm: vm)
        vm.pingController.isAutoPingEnabled = true

        await vm.refreshAll()
        try await waitForPings(pinger, count: 1)
        await vm.autoPingTask?.value
        await vm.refreshAll()
        await vm.autoPingTask?.value

        XCTAssertEqual(pinger.calls, ["org-1"])
    }

    func testAFailedAutoPingIsNotRetriedByTheRefreshThatFollowsIt() async throws {
        let pinger = FakePinger(result: PingResult(outcome: .blocked, detail: nil))
        let (vm, store) = try makeViewModelWithStore(pinger: pinger)
        _ = await addIdleAccount(to: store, vm: vm)
        vm.pingController.isAutoPingEnabled = true

        await vm.refreshAll()
        try await waitForPings(pinger, count: 1)
        await vm.autoPingTask?.value   // includes the refresh after the ping
        await vm.refreshAll()
        await vm.autoPingTask?.value

        XCTAssertEqual(pinger.calls, ["org-1"])
    }

    func testRefreshDoesNotPingWhenAutoPingIsOff() async throws {
        let pinger = FakePinger()
        let (vm, store) = try makeViewModelWithStore(pinger: pinger)
        _ = await addIdleAccount(to: store, vm: vm)

        await vm.refreshAll()
        await vm.autoPingTask?.value

        XCTAssertTrue(pinger.calls.isEmpty)
        XCTAssertNil(vm.autoPingTask)
    }

    func testManualPingPingsOnceAndRecordsTheResult() async throws {
        let pinger = FakePinger()
        let (vm, store) = try makeViewModelWithStore(pinger: pinger)
        let account = await addIdleAccount(to: store, vm: vm)

        await vm.pingNow(account.id)

        XCTAssertEqual(pinger.calls, ["org-1"])
        XCTAssertEqual(vm.pingController.latest[account.id]?.trigger, .manual)
        XCTAssertEqual(vm.pingController.latest[account.id]?.outcome, .ok)
    }

    func testCanPingOnlyAnActiveAccountWithAKey() async throws {
        let (vm, store) = try makeViewModelWithStore()
        let account = await addIdleAccount(to: store, vm: vm)
        let state = try XCTUnwrap(vm.accountStates.first)
        XCTAssertTrue(vm.canPing(state))

        var expired = account
        expired.status = .expired
        XCTAssertFalse(vm.canPing(AccountUsageState(id: account.id, account: expired)))
    }

    // MARK: - Plan-tier refresh (contract/cases/plan-refresh.json)

    /// Responds to `/api/organizations` with `orgsBody`, or a 500 when it is nil.
    /// `/api/account` and `/usage` always succeed, so the refresh reaches the
    /// plan-update step either way.
    private func respondOrganizations(_ orgsBody: String?) {
        MockURLProtocol.requestHandler = { request in
            let path = request.url?.path ?? ""
            if path == "/api/organizations" {
                guard let orgsBody else {
                    let failure = HTTPURLResponse(url: request.url!, statusCode: 500,
                                                  httpVersion: nil, headerFields: nil)!
                    return (failure, Data())
                }
                let ok = HTTPURLResponse(url: request.url!, statusCode: 200,
                                         httpVersion: nil, headerFields: nil)!
                return (ok, Data(orgsBody.utf8))
            }
            let body = path == "/api/account"
                ? #"{"uuid":"acct-1","email_address":"person@example.com","memberships":[]}"#
                : Self.emptyUsageJSON
            let ok = HTTPURLResponse(url: request.url!, statusCode: 200,
                                     httpVersion: nil, headerFields: nil)!
            return (ok, Data(body.utf8))
        }
    }

    /// The heal path: a tier that is wrong in the store is corrected by the
    /// next refresh, without deleting and re-adding the account.
    func testRefreshCorrectsAWrongStoredPlanTier() async throws {
        let (vm, store) = try makeViewModelWithStore()
        let account = makeAccount(orgId: "org-1", accountUuid: "acct-1")  // stored .max5x
        store.addAccount(account)
        store.saveSessionKey("sk-test", for: account.id)

        respondOrganizations(#"[{"uuid":"org-1","name":"Personal","capabilities":["chat","claude_pro"]}]"#)

        // See testRefreshBackfillsAccountUuidAndEmailWhenMissing: the store's
        // publish reaches accountStates asynchronously.
        await Task.yield()
        XCTAssertEqual(vm.accountStates.count, 1, "sanity: account must reach accountStates before refreshAll runs")

        await vm.refreshAll()

        XCTAssertEqual(store.accounts.first { $0.id == account.id }?.plan, .pro)
    }

    /// Rule 1: an unresolvable hint leaves the stored tier alone. A network
    /// blip must not overwrite a known-good plan.
    func testRefreshLeavesThePlanAloneWhenOrganizationsFails() async throws {
        let (vm, store) = try makeViewModelWithStore()
        let account = makeAccount(orgId: "org-1", accountUuid: "acct-1")  // stored .max5x
        store.addAccount(account)
        store.saveSessionKey("sk-test", for: account.id)

        respondOrganizations(nil)

        await Task.yield()
        XCTAssertEqual(vm.accountStates.count, 1, "sanity: account must reach accountStates before refreshAll runs")

        await vm.refreshAll()

        XCTAssertEqual(store.accounts.first { $0.id == account.id }?.plan, .max5x,
                       "a failed /api/organizations must not rewrite the tier")
    }

    func testRefreshDoesNotOverwriteAnExistingEmailOrOrgId() async throws {
        let (vm, store) = try makeViewModelWithStore()
        let account = makeAccount(orgId: "org-1", email: "kept@example.com")
        store.addAccount(account)
        store.saveSessionKey("sk-test", for: account.id)

        respond(accountBody: #"{"uuid":"acct-1","email_address":"other@example.com","memberships":[{"role":"user","organization":{"uuid":"org-other","name":"Other","capabilities":["chat"]}}]}"#)

        // See the matching comment in testRefreshBackfillsAccountUuidAndEmailWhenMissing:
        // the store's publish reaches accountStates asynchronously.
        await Task.yield()
        XCTAssertEqual(vm.accountStates.count, 1, "sanity: account must reach accountStates before refreshAll runs")

        await vm.refreshAll()

        let updated = store.accounts.first { $0.id == account.id }
        XCTAssertEqual(updated?.accountUuid, "acct-1")
        XCTAssertEqual(updated?.email, "kept@example.com",
                       "backfill must not overwrite an existing email")
        XCTAssertEqual(updated?.orgId, "org-1",
                       "backfill must not re-resolve orgId")
    }

    // MARK: - Re-sync org resolution

    /// `/api/account` for an account that belongs to an api-only org and a chat org.
    private static func accountBody(uuid: String, email: String = "person@example.com") -> String {
        """
        {"uuid":"\(uuid)","email_address":"\(email)","memberships":[
          {"organization":{"uuid":"org-api","name":"API","capabilities":["api","api_individual"]}},
          {"organization":{"uuid":"org-good","name":"Example Co","capabilities":["chat"]}}
        ]}
        """
    }

    func testResyncResolvesOrgIdByRuleInsteadOfWritingTheCookieValue() async throws {
        let (vm, store) = try makeViewModelWithStore(
            cookies: ChromeCookieResult(sessionKey: "sk-new", orgId: "org-api"))
        let account = makeAccount(orgId: "org-good", email: "person@example.com", accountUuid: "acct-1")
        store.addAccount(account)

        respond(accountBody: Self.accountBody(uuid: "acct-1", email: "other@example.com"))
        await Task.yield()

        await vm.resyncAccount(account.id)

        XCTAssertEqual(store.accounts.first?.orgId, "org-good",
                       "the cookie's lastActiveOrg is an api-only org; resync must fall through to the chat org")
        XCTAssertEqual(store.accounts.first?.email, "person@example.com",
                       "backfill must never overwrite an email the record already has")
    }

    /// Without a usable cookie org the stored one stays, not the first chat org of the list.
    func testResyncKeepsTheStoredOrgWhenTheCookieNamesNoUsableOne() async throws {
        var cookieOrg: String?
        let (vm, store) = try makeViewModelWithStore(
            cookieProvider: { _, _ in ChromeCookieResult(sessionKey: "sk-new", orgId: cookieOrg) })
        let account = makeAccount(orgId: "org-good", email: "person@example.com", accountUuid: "acct-1")
        store.addAccount(account)

        respond(accountBody: #"{"uuid":"acct-1","email_address":"person@example.com","memberships":[{"organization":{"uuid":"org-personal","name":"P","capabilities":["chat"]}},{"organization":{"uuid":"org-good","name":"Example Co","capabilities":["chat"]}}]}"#)
        await Task.yield()

        for unusable in [nil, "", "org-the-account-left"] as [String?] {
            cookieOrg = unusable
            await vm.resyncAccount(account.id)
            XCTAssertEqual(store.accounts.first?.orgId, "org-good", "cookie org: \(unusable ?? "none")")
        }
        XCTAssertEqual(store.loadSessionKey(for: account.id), "sk-new", "the re-sync itself went through")
    }

    /// Regression guard: an unreachable `/api/account` must not cost the user the
    /// recovery path. `refreshAll` skips `.expired`, so resync has to save the key
    /// and mark the account active for a retry to happen at all.
    func testResyncKeepsTheStoredOrgIdWhenAccountFetchFails() async throws {
        let (vm, store) = try makeViewModelWithStore(
            cookies: ChromeCookieResult(sessionKey: "sk-new", orgId: "org-api"))
        var account = makeAccount(orgId: "org-good", email: "person@example.com", accountUuid: "acct-1")
        account.status = .expired
        store.addAccount(account)

        MockURLProtocol.requestHandler = { request in
            let path = request.url?.path ?? ""
            let status = path == "/api/account" ? 500 : 200
            let body = path.hasSuffix("/usage") ? Self.emptyUsageJSON : "[]"
            let response = HTTPURLResponse(url: request.url!, statusCode: status,
                                           httpVersion: nil, headerFields: nil)!
            return (response, Data(body.utf8))
        }
        await Task.yield()

        await vm.resyncAccount(account.id)

        let updated = store.accounts.first
        XCTAssertEqual(updated?.orgId, "org-good", "an unresolvable org must never overwrite the stored one")
        XCTAssertEqual(updated?.status, .active)
        XCTAssertEqual(store.loadSessionKey(for: account.id), "sk-new")
    }

    func testResyncReportsAnAccountWithNoChatOrgAndLeavesOrgIdAlone() async throws {
        let (vm, store) = try makeViewModelWithStore(
            cookies: ChromeCookieResult(sessionKey: "sk-new", orgId: "org-api"))
        let account = makeAccount(orgId: "org-good", email: "person@example.com", accountUuid: "acct-1")
        store.addAccount(account)

        respond(accountBody: #"{"uuid":"acct-1","email_address":"person@example.com","memberships":[{"organization":{"uuid":"org-api","name":"API","capabilities":["api","api_individual"]}}]}"#)
        await Task.yield()

        await vm.resyncAccount(account.id)

        XCTAssertEqual(store.accounts.first?.orgId, "org-good")
        XCTAssertNotNil(vm.accountStates.first?.error,
                        "an account with no chat org must be reported, not silently left as-is")
    }

    func testResyncRefusesASessionBelongingToADifferentAccount() async throws {
        let (vm, store) = try makeViewModelWithStore(
            cookies: ChromeCookieResult(sessionKey: "sk-other", orgId: "org-good"))
        let account = makeAccount(orgId: "org-good", email: "person@example.com", accountUuid: "acct-1")
        store.addAccount(account)
        store.saveSessionKey("sk-mine", for: account.id)

        respond(accountBody: Self.accountBody(uuid: "acct-2", email: "other@example.com"))
        await Task.yield()

        await vm.resyncAccount(account.id)

        XCTAssertEqual(store.loadSessionKey(for: account.id), "sk-mine",
                       "another account's session key must never land on this record")
        XCTAssertEqual(vm.accountStates.first?.error,
                       "Re-sync stopped. Google Chrome Browser profile \"Profile 1\" is now signed in as other@example.com. "
                       + "Sign it back in as person@example.com, or remove this account and add other@example.com from Settings > Accounts.")
    }

    func testDifferentAccountMessageWithoutEmails() {
        XCTAssertEqual(
            DashboardViewModel.differentAccountMessage(.chrome, profileName: "Work",
                                                       signedInEmail: nil, expectedEmail: nil),
            "Re-sync stopped. Google Chrome Browser profile \"Work\" is now signed in to a different Claude account. "
            + "Sign it back in to this account, or remove this account and add that account from Settings > Accounts.")
    }

    func testResyncBackfillsAccountUuidAndEmailOnALegacyRecord() async throws {
        let (vm, store) = try makeViewModelWithStore(
            cookies: ChromeCookieResult(sessionKey: "sk-new", orgId: "org-good"))
        let account = makeAccount(orgId: "org-good", email: nil, accountUuid: nil)
        store.addAccount(account)

        respond(accountBody: Self.accountBody(uuid: "acct-1"))
        await Task.yield()

        await vm.resyncAccount(account.id)

        let updated = store.accounts.first
        XCTAssertEqual(updated?.accountUuid, "acct-1")
        XCTAssertEqual(updated?.email, "person@example.com")
    }

    /// A pasted-key account has no browser profile. Without a gate, re-sync falls
    /// through to the cookie provider with an empty profile path and tells the user
    /// to sign in to a profile that never existed — about the one account type a
    /// cookie re-read cannot help.
    func testResyncReportsAPastedKeyAccountInsteadOfReadingAProfileThatDoesNotExist() async throws {
        let (vm, store) = try makeViewModelWithStore(
            cookies: ChromeCookieResult(sessionKey: "sk-from-a-browser", orgId: "org-good"))
        var account = makeAccount(orgId: "org-good", email: "person@example.com",
                                  accountUuid: "acct-1")
        account.source = .manual
        account.browserProfilePath = ""
        store.addAccount(account)
        respond(accountBody: Self.accountBody(uuid: "acct-1"))
        await Task.yield()

        await vm.resyncAccount(account.id)

        XCTAssertNil(store.loadSessionKey(for: account.id),
                     "a browser profile's session key must never land on a pasted-key account")
        let error = try XCTUnwrap(vm.accountStates.first?.error,
                                  "the card must say why re-sync cannot help this account")
        XCTAssertTrue(error.lowercased().contains("paste"),
                      "the message must name what actually fixes it; got: \(error)")
        XCTAssertFalse(error.contains("\"\""),
                       "the old message named an empty profile; got: \(error)")
        XCTAssertTrue(vm.pasteKeyRequested, "one click on Re-sync must open the paste sheet")
    }

    func testResyncAllNeverAsksForAPastedKey() async throws {
        let (vm, store) = try makeViewModelWithStore(
            cookies: ChromeCookieResult(sessionKey: nil, orgId: nil))
        var account = makeAccount(orgId: "org-good", email: "person@example.com",
                                  accountUuid: "acct-1")
        account.source = .manual
        account.browserProfilePath = ""
        store.addAccount(account)
        await Task.yield()

        await vm.resyncAll()

        XCTAssertFalse(vm.pasteKeyRequested)
        XCTAssertTrue(vm.accountStates.first?.error?.contains("Paste a new one") ?? false)
    }

    // MARK: - Re-sync All

    /// One mock for a two-account fleet: `/api/account` answers per session key, so
    /// each browser profile resolves to its own identity, and every path is tallied.
    private func respondPerSessionKey(_ counter: RequestCounter,
                                      uuidForCookie: @escaping (String) -> String) {
        MockURLProtocol.requestHandler = { request in
            let path = request.url?.path ?? ""
            counter.record(path)
            let cookie = request.value(forHTTPHeaderField: "Cookie") ?? ""
            let body: String
            if path == "/api/account" {
                body = Self.accountBody(uuid: uuidForCookie(cookie))
            } else if path.hasSuffix("/usage") {
                body = Self.emptyUsageJSON
            } else {
                body = "[]"
            }
            let response = HTTPURLResponse(url: request.url!, statusCode: 200,
                                           httpVersion: nil, headerFields: nil)!
            return (response, Data(body.utf8))
        }
    }

    /// Regression guard for the "Re-sync All" loop: it used to await `resyncAccount`
    /// per account, and each of those spawned a whole-fleet `refreshAll`, so N
    /// accounts cost N refresh passes (N x N usage fetches). One scoped pass is enough.
    func testResyncAllFetchesUsageOncePerAccount() async throws {
        let counter = RequestCounter()
        let (vm, store) = try makeViewModelWithStore(cookieProvider: { path, _ in
            ChromeCookieResult(sessionKey: path == "Profile 1" ? "sk-1" : "sk-2", orgId: "org-good")
        })
        // The view model starts a whole-fleet refresh in `init`. Let it finish here,
        // against an empty store, so it cannot land in the middle of what this test
        // measures.
        try await Task.sleep(nanoseconds: 100_000_000)
        store.addAccount(makeAccount(orgId: "org-good", email: "a@example.com",
                                     accountUuid: "acct-1", profilePath: "Profile 1"))
        store.addAccount(makeAccount(orgId: "org-good", email: "b@example.com",
                                     accountUuid: "acct-2", profilePath: "Profile 2"))
        respondPerSessionKey(counter) { $0.contains("sk-1") ? "acct-1" : "acct-2" }
        await Task.yield()
        XCTAssertEqual(vm.accountStates.count, 2, "sanity: both accounts must reach accountStates")

        await vm.resyncAll()
        // A refresh pass left running by a fire-and-forget `Task {}` lands here.
        try await Task.sleep(nanoseconds: 300_000_000)

        XCTAssertEqual(counter.count(pathSuffix: "/usage"), 2,
                       "one usage fetch per account; more means the loop is spawning extra refresh passes")
        XCTAssertEqual(counter.count(path: "/api/account"), 2,
                       "identity is read once per re-synced account")
    }

    /// Re-sync exists mostly for an expired account, so the pass that follows it must
    /// actually fetch that account. It sees `accountStates`, which the store refreshes
    /// asynchronously, and a stale `.expired` status there would silently skip the card.
    func testResyncRefreshesAnAccountThatWasExpired() async throws {
        let counter = RequestCounter()
        let (vm, store) = try makeViewModelWithStore(
            cookies: ChromeCookieResult(sessionKey: "sk-new", orgId: "org-good"))
        // The view model starts a whole-fleet refresh in `init`. Let it finish here,
        // against an empty store, so it cannot land in the middle of what this test
        // measures.
        try await Task.sleep(nanoseconds: 100_000_000)
        var account = makeAccount(orgId: "org-good", email: "person@example.com", accountUuid: "acct-1")
        account.status = .expired
        store.addAccount(account)
        respondPerSessionKey(counter) { _ in "acct-1" }
        await Task.yield()

        await vm.resyncAccount(account.id)
        try await Task.sleep(nanoseconds: 300_000_000)

        XCTAssertEqual(counter.count(pathSuffix: "/usage"), 1,
                       "the re-synced account must be refreshed, not skipped as still-expired")
        XCTAssertNotNil(vm.accountStates.first?.usage, "the card must show the usage it just fetched")
    }

    /// The browser still holds a sessionKey cookie, but claude.ai has revoked it (the
    /// profile was logged out server side). Re-sync saves the key, the refresh gets a
    /// 401 and marks the account `.expired` again. The card must say why, not keep the
    /// internal "expired" sentinel that it never shows, or the button looks dead.
    func testResyncExplainsAKeyThatClaudeRejects() async throws {
        let (vm, store) = try makeViewModelWithStore(
            cookies: ChromeCookieResult(sessionKey: "sk-revoked", orgId: "org-good"))
        try await Task.sleep(nanoseconds: 100_000_000)
        var account = makeAccount(orgId: "org-good", email: "person@example.com", accountUuid: "acct-1")
        account.status = .expired
        store.addAccount(account)
        MockURLProtocol.requestHandler = { request in
            (HTTPURLResponse(url: request.url!, statusCode: 401, httpVersion: nil, headerFields: nil)!,
             Data("{}".utf8))
        }
        await Task.yield()

        await vm.resyncAccount(account.id)
        try await Task.sleep(nanoseconds: 300_000_000)

        XCTAssertEqual(store.accounts.first?.status, .expired, "sanity: the revoked key must not look active")
        let error = try XCTUnwrap(vm.accountStates.first?.error)
        XCTAssertTrue(error.contains("rejected"), "got: \(error)")
    }

    /// Double-clicking "Re-sync All" must not spawn a second overlapping pass:
    /// the second call has to bail out while the first is still running.
    func testResyncAllIgnoresAReentrantCallWhileRunning() async throws {
        let counter = RequestCounter()
        let (vm, store) = try makeViewModelWithStore(cookieProvider: { path, _ in
            ChromeCookieResult(sessionKey: path == "Profile 1" ? "sk-1" : "sk-2", orgId: "org-good")
        })
        // The view model starts a whole-fleet refresh in `init`. Let it finish here,
        // against an empty store, so it cannot land in the middle of what this test
        // measures.
        try await Task.sleep(nanoseconds: 100_000_000)
        store.addAccount(makeAccount(orgId: "org-good", email: "a@example.com",
                                     accountUuid: "acct-1", profilePath: "Profile 1"))
        store.addAccount(makeAccount(orgId: "org-good", email: "b@example.com",
                                     accountUuid: "acct-2", profilePath: "Profile 2"))
        respondPerSessionKey(counter) { $0.contains("sk-1") ? "acct-1" : "acct-2" }
        await Task.yield()
        XCTAssertEqual(vm.accountStates.count, 2, "sanity: both accounts must reach accountStates")

        // Both start on the MainActor; the second reaches the guard while the first
        // is suspended on its own awaits, because progress is set before any await.
        async let first: Void = vm.resyncAll()
        async let second: Void = vm.resyncAll()
        _ = await (first, second)
        try await Task.sleep(nanoseconds: 300_000_000)

        XCTAssertEqual(counter.count(pathSuffix: "/usage"), 2,
                       "a re-entrant Re-sync All must be ignored, not run a second pass")
    }

    /// The settings button binds to `resyncAllProgress`: non-nil (with a running
    /// count) while the pass runs, nil again when it ends — success or not.
    func testResyncAllPublishesProgressAndClearsItWhenDone() async throws {
        let counter = RequestCounter()
        let (vm, store) = try makeViewModelWithStore(cookieProvider: { path, _ in
            ChromeCookieResult(sessionKey: path == "Profile 1" ? "sk-1" : "sk-2", orgId: "org-good")
        })
        try await Task.sleep(nanoseconds: 100_000_000)
        store.addAccount(makeAccount(orgId: "org-good", email: "a@example.com",
                                     accountUuid: "acct-1", profilePath: "Profile 1"))
        store.addAccount(makeAccount(orgId: "org-good", email: "b@example.com",
                                     accountUuid: "acct-2", profilePath: "Profile 2"))
        respondPerSessionKey(counter) { $0.contains("sk-1") ? "acct-1" : "acct-2" }
        await Task.yield()
        XCTAssertEqual(vm.accountStates.count, 2, "sanity: both accounts must reach accountStates")

        var seen: [(done: Int, total: Int)?] = []
        let cancellable = vm.$resyncAllProgress.sink { seen.append($0) }
        defer { cancellable.cancel() }

        await vm.resyncAll()
        try await Task.sleep(nanoseconds: 300_000_000)

        XCTAssertNil(vm.resyncAllProgress, "progress must clear when the pass ends")
        XCTAssertTrue(seen.contains { $0?.total == 2 },
                      "progress must have been published with total = 2 during the run")
        XCTAssertTrue(seen.contains { $0?.done == 2 },
                      "done must reach the account count before clearing")
    }

    /// A re-sync failure message must survive the refresh that follows another
    /// account's successful re-sync.
    func testResyncAllKeepsTheFailureMessageOfAnAccountWithNoCookies() async throws {
        let counter = RequestCounter()
        let broken = makeAccount(orgId: "org-good", email: "a@example.com",
                                 accountUuid: "acct-1", profilePath: "Profile 1")
        let healthy = makeAccount(orgId: "org-good", email: "b@example.com",
                                  accountUuid: "acct-2", profilePath: "Profile 2")
        let (vm, store) = try makeViewModelWithStore(cookieProvider: { path, _ in
            path == "Profile 1"
                ? ChromeCookieResult(sessionKey: nil, orgId: nil)
                : ChromeCookieResult(sessionKey: "sk-2", orgId: "org-good")
        })
        // The view model starts a whole-fleet refresh in `init`. Let it finish here,
        // against an empty store, so it cannot land in the middle of what this test
        // measures.
        try await Task.sleep(nanoseconds: 100_000_000)
        store.addAccount(broken)
        store.addAccount(healthy)
        // The broken account stays `.active` and keeps a stored key, so a
        // whole-fleet refresh would fetch it happily and clear the error.
        store.saveSessionKey("sk-1-stale", for: broken.id)
        respondPerSessionKey(counter) { _ in "acct-2" }
        await Task.yield()
        XCTAssertEqual(vm.accountStates.count, 2, "sanity: both accounts must reach accountStates")

        await vm.resyncAll()
        try await Task.sleep(nanoseconds: 300_000_000)

        let state = vm.accountStates.first { $0.id == broken.id }
        XCTAssertNotNil(state?.error, "a re-sync failure must outlive the other account's refresh")
        XCTAssertTrue(state?.error?.contains("Re-sync failed") ?? false,
                      "expected the re-sync failure message, got: \(state?.error ?? "nil")")
    }

    // MARK: - Re-sync opens the login page

    func testResyncWithNoSessionOpensTheProfileAtTheLoginPage() async throws {
        let opened = Box<[UUID]>([])
        let (vm, store) = try makeViewModelWithStore(
            cookies: ChromeCookieResult(sessionKey: nil, orgId: nil),
            loginPageOpener: { opened.value.append($0.id); return true })
        var account = makeAccount(orgId: "org-good", email: "person@example.com", accountUuid: "acct-1")
        account.browserProfileName = "Shared.Engineer"
        account.status = .expired
        store.addAccount(account)
        await Task.yield()

        await vm.resyncAccount(account.id)

        XCTAssertEqual(opened.value, [account.id])
        let error = try XCTUnwrap(vm.accountStates.first?.error)
        XCTAssertEqual(error, "Opened Google Chrome Browser profile \"Shared.Engineer\" on claude.ai. Log in there, then press Re-sync.")
    }

    /// A revoked cookie is caught at `/api/account`, before the key is saved, and opens
    /// the profile the same way a missing one does.
    func testResyncWithARejectedKeyOpensTheProfileAndKeepsTheOldKey() async throws {
        let opened = Box<[UUID]>([])
        let (vm, store) = try makeViewModelWithStore(
            cookies: ChromeCookieResult(sessionKey: "sk-revoked", orgId: "org-good"),
            loginPageOpener: { opened.value.append($0.id); return true })
        var account = makeAccount(orgId: "org-good", email: "person@example.com", accountUuid: "acct-1")
        account.status = .expired
        store.addAccount(account)
        store.saveSessionKey("sk-old", for: account.id)
        MockURLProtocol.requestHandler = { request in
            (HTTPURLResponse(url: request.url!, statusCode: 401, httpVersion: nil, headerFields: nil)!,
             Data("{}".utf8))
        }
        await Task.yield()

        await vm.resyncAccount(account.id)

        XCTAssertEqual(opened.value, [account.id])
        XCTAssertEqual(store.loadSessionKey(for: account.id), "sk-old", "a rejected key must not be saved")
        XCTAssertTrue(vm.accountStates.first?.error?.hasPrefix("Opened ") ?? false)
    }

    /// When the browser cannot be launched, the card keeps the reason and its manual steps.
    func testResyncKeepsTheReasonWhenTheProfileCannotBeOpened() async throws {
        let (vm, store) = try makeViewModelWithStore(
            cookies: ChromeCookieResult(sessionKey: nil, orgId: nil),
            loginPageOpener: { _ in false })
        var account = makeAccount(orgId: "org-good", email: "person@example.com", accountUuid: "acct-1")
        account.status = .expired
        store.addAccount(account)
        await Task.yield()

        await vm.resyncAccount(account.id)

        XCTAssertTrue(vm.accountStates.first?.error?.hasPrefix("Re-sync failed.") ?? false)
    }

    /// Re-sync All must not open one browser window per expired account.
    func testResyncAllNeverOpensABrowser() async throws {
        let opened = Box<[UUID]>([])
        let (vm, store) = try makeViewModelWithStore(
            cookies: ChromeCookieResult(sessionKey: nil, orgId: nil),
            loginPageOpener: { opened.value.append($0.id); return true })
        var account = makeAccount(orgId: "org-good", email: "person@example.com", accountUuid: "acct-1")
        account.status = .expired
        store.addAccount(account)
        await Task.yield()

        await vm.resyncAll()

        XCTAssertTrue(opened.value.isEmpty)
        XCTAssertTrue(vm.accountStates.first?.error?.hasPrefix("Re-sync failed.") ?? false)
    }

    /// macOS 27 refuses an app any read of Chrome's data until Files & Folders allows it
    /// (EPERM). Signing in again cannot fix that, so Re-sync must not open the login
    /// page: it opens the Files & Folders pane and says so.
    func testResyncBlockedByMacOSOpensFilesAndFoldersNotTheLoginPage() async throws {
        let openedLogin = Box<[UUID]>([])
        let openedSettings = Box<Int>(0)
        let (vm, store) = try makeViewModelWithStore(
            cookies: ChromeCookieResult(sessionKey: nil, orgId: nil, readFailure: .accessDenied),
            loginPageOpener: { openedLogin.value.append($0.id); return true },
            dataAccessSettingsOpener: { openedSettings.value += 1; return true })
        var account = makeAccount(orgId: "org-good", email: "person@example.com", accountUuid: "acct-1")
        account.status = .expired
        store.addAccount(account)
        await Task.yield()

        await vm.resyncAccount(account.id)

        XCTAssertEqual(openedLogin.value, [])
        XCTAssertEqual(openedSettings.value, 1)
        XCTAssertEqual(vm.accountStates.first?.error,
                       "macOS blocked ClaudeDashboard from reading Google Chrome's data. Opened Files & Folders in System Settings: turn on Google Chrome under ClaudeDashboard, then press Re-sync.")
    }

    /// When System Settings cannot be opened, the card still names the setting.
    func testResyncBlockedByMacOSNamesTheSettingWhenItCannotOpenIt() async throws {
        let (vm, store) = try makeViewModelWithStore(
            cookies: ChromeCookieResult(sessionKey: nil, orgId: nil, readFailure: .accessDenied),
            dataAccessSettingsOpener: { false })
        var account = makeAccount(orgId: "org-good", email: "person@example.com", accountUuid: "acct-1")
        account.status = .expired
        store.addAccount(account)
        await Task.yield()

        await vm.resyncAccount(account.id)

        XCTAssertEqual(vm.accountStates.first?.error,
                       "macOS blocked ClaudeDashboard from reading Google Chrome's data. In System Settings > Privacy & Security > Files & Folders, turn on Google Chrome under ClaudeDashboard, then press Re-sync.")
    }

    /// Re-sync All reports the block on every card but opens nothing.
    func testResyncAllBlockedByMacOSOpensNothing() async throws {
        let openedLogin = Box<[UUID]>([])
        let openedSettings = Box<Int>(0)
        let (vm, store) = try makeViewModelWithStore(
            cookies: ChromeCookieResult(sessionKey: nil, orgId: nil, readFailure: .accessDenied),
            loginPageOpener: { openedLogin.value.append($0.id); return true },
            dataAccessSettingsOpener: { openedSettings.value += 1; return true })
        var account = makeAccount(orgId: "org-good", email: "person@example.com", accountUuid: "acct-1")
        account.status = .expired
        store.addAccount(account)
        await Task.yield()

        await vm.resyncAll()

        XCTAssertEqual(openedLogin.value, [])
        XCTAssertEqual(openedSettings.value, 0)
        XCTAssertTrue(vm.accountStates.first?.error?.hasPrefix("macOS blocked ClaudeDashboard") ?? false)
    }

    /// An unreadable Safe Storage password is a Keychain problem, not a signed-out profile.
    func testResyncWithoutTheKeychainPasswordDoesNotOpenTheLoginPage() async throws {
        let openedLogin = Box<[UUID]>([])
        let (vm, store) = try makeViewModelWithStore(
            cookies: ChromeCookieResult(sessionKey: nil, orgId: nil, readFailure: .keychainUnavailable),
            loginPageOpener: { openedLogin.value.append($0.id); return true })
        var account = makeAccount(orgId: "org-good", email: "person@example.com", accountUuid: "acct-1")
        account.status = .expired
        store.addAccount(account)
        await Task.yield()

        await vm.resyncAccount(account.id)

        XCTAssertEqual(openedLogin.value, [])
        XCTAssertEqual(vm.accountStates.first?.error,
                       "ClaudeDashboard could not read \"Chrome Safe Storage\" from the Keychain. Press Re-sync and choose Always Allow when macOS asks.")
    }

    // MARK: - Manual session key

    func testManualKeyAddsAnAccountWithNoProfileAndTheFirstChatOrg() async throws {
        let (vm, store) = try makeViewModelWithStore(
            cookies: ChromeCookieResult(sessionKey: nil, orgId: nil))
        respond(accountBody: Self.accountBody(uuid: "acct-1"))
        await Task.yield()

        let outcome = await vm.applyManualKey("  sk-pasted\n")

        XCTAssertEqual(outcome, .added(name: "person@example.com"))
        let added = try XCTUnwrap(store.accounts.first)
        XCTAssertEqual(added.source, .manual)
        XCTAssertEqual(added.browserProfilePath, "")
        XCTAssertNil(added.browserProfileName)
        XCTAssertEqual(added.orgId, "org-good", "no lastActiveOrg, so rule 2: the first chat org")
        XCTAssertEqual(added.accountUuid, "acct-1")
        XCTAssertEqual(store.loadSessionKey(for: added.id), "sk-pasted",
                       "the key is trimmed and stored encrypted")
    }

    func testManualKeyRepairsAStoredAccountWithoutTouchingItsOrgId() async throws {
        let (vm, store) = try makeViewModelWithStore(
            cookies: ChromeCookieResult(sessionKey: nil, orgId: nil))
        var account = makeAccount(orgId: "org-cookie", email: "person@example.com",
                                  accountUuid: "acct-1")
        account.status = .expired
        store.addAccount(account)
        // `org-cookie` is not in the memberships this body returns; a re-resolve
        // would rewrite orgId to `org-good`, which is exactly what must not happen.
        respond(accountBody: Self.accountBody(uuid: "acct-1"))
        await Task.yield()

        let outcome = await vm.applyManualKey("sk-pasted")

        XCTAssertEqual(outcome, .updated(name: "person@example.com"))
        let updated = try XCTUnwrap(store.accounts.first)
        XCTAssertEqual(updated.orgId, "org-cookie",
                       "a pasted key carries no org preference and must not demote a resolved orgId")
        XCTAssertEqual(updated.status, .active)
        XCTAssertEqual(updated.source, .browser, "a key never changes which source a record has")
        XCTAssertEqual(store.loadSessionKey(for: account.id), "sk-pasted")
        XCTAssertEqual(store.accounts.count, 1, "a repair must not add a second record")
    }

    func testManualKeyFillsAStoredOrgIdThatWasNil() async throws {
        let (vm, store) = try makeViewModelWithStore(
            cookies: ChromeCookieResult(sessionKey: nil, orgId: nil))
        var account = makeAccount(orgId: nil, email: "person@example.com", accountUuid: "acct-1")
        account.status = .expired
        store.addAccount(account)
        respond(accountBody: Self.accountBody(uuid: "acct-1"))
        await Task.yield()

        _ = await vm.applyManualKey("sk-pasted")

        XCTAssertEqual(store.accounts.first?.orgId, "org-good",
                       "there is nothing to demote, so a nil orgId is backfilled")
    }

    func testManualKeyRejectsAnAccountWithNoChatOrg() async throws {
        let (vm, store) = try makeViewModelWithStore(
            cookies: ChromeCookieResult(sessionKey: nil, orgId: nil))
        respond(accountBody: #"{"uuid":"acct-1","email_address":"person@example.com","memberships":[{"organization":{"uuid":"org-api","name":"API","capabilities":["api","api_individual"]}}]}"#)
        await Task.yield()

        let outcome = await vm.applyManualKey("sk-pasted")

        XCTAssertEqual(outcome, .rejectedNoChatOrg)
        XCTAssertTrue(store.accounts.isEmpty, "an unresolvable org is never persisted as working")
    }

    /// The warning follows the resolve result, not the stored `orgId`. An
    /// account that kept a working-looking `orgId` but lost chat access polls a
    /// dead org forever, and a test of the resulting record stays silent on it.
    func testManualKeyWarnsWhenAStoredOrgIdSurvivesButNoChatOrgIsLeft() async throws {
        let (vm, store) = try makeViewModelWithStore(
            cookies: ChromeCookieResult(sessionKey: nil, orgId: nil))
        var account = makeAccount(orgId: "org-good", email: "person@example.com",
                                  accountUuid: "acct-1")
        account.status = .expired
        store.addAccount(account)
        respond(accountBody: #"{"uuid":"acct-1","email_address":"person@example.com","memberships":[{"organization":{"uuid":"org-api","name":"API","capabilities":["api","api_individual"]}}]}"#)
        await Task.yield()

        let outcome = await vm.applyManualKey("sk-pasted")

        XCTAssertEqual(outcome, .updatedWithNoChatOrg(name: "person@example.com"),
                       "a repair with no chat org is reported, not silently accepted")
        let updated = try XCTUnwrap(store.accounts.first)
        XCTAssertEqual(updated.orgId, "org-good", "the stored orgId is kept and reported, not blanked")
        XCTAssertEqual(updated.status, .active, "the key is still worth saving")
    }

    /// The repair branch matches the plan hint against the `orgId` **as it stands
    /// after** the write set, so a stored nil just filled in is what matches.
    /// `/api/organizations` answers with the hint only on the validate call and
    /// `[]` afterwards: otherwise the `refreshAll` that follows would heal the
    /// tier anyway and the ordering would be pinned by nothing.
    func testManualKeyRepairMatchesThePlanAgainstTheJustFilledOrgId() async throws {
        let (vm, store) = try makeViewModelWithStore(
            cookies: ChromeCookieResult(sessionKey: nil, orgId: nil))
        var account = makeAccount(orgId: nil, email: "person@example.com",
                                  accountUuid: "acct-1")  // stored .max5x
        account.status = .expired
        store.addAccount(account)

        let counter = RequestCounter()
        MockURLProtocol.requestHandler = { request in
            let path = request.url?.path ?? ""
            counter.record(path)
            let body: String
            if path == "/api/account" {
                body = Self.accountBody(uuid: "acct-1")
            } else if path == "/api/organizations" {
                body = counter.count(path: "/api/organizations") == 1
                    ? #"[{"uuid":"org-good","name":"Example Co","capabilities":["chat","claude_pro"]}]"#
                    : "[]"
            } else {
                body = Self.emptyUsageJSON
            }
            let response = HTTPURLResponse(url: request.url!, statusCode: 200,
                                           httpVersion: nil, headerFields: nil)!
            return (response, Data(body.utf8))
        }
        await Task.yield()

        _ = await vm.applyManualKey("sk-pasted")

        let updated = try XCTUnwrap(store.accounts.first)
        XCTAssertEqual(updated.orgId, "org-good", "sanity: the nil orgId is the one being backfilled")
        XCTAssertEqual(updated.plan, .pro,
                       "the plan hint is matched against the orgId the write set just filled in")
    }

    func testManualKeyReportsAnUnacceptedKey() async throws {
        let (vm, store) = try makeViewModelWithStore(
            cookies: ChromeCookieResult(sessionKey: nil, orgId: nil))
        MockURLProtocol.requestHandler = { request in
            let response = HTTPURLResponse(url: request.url!, statusCode: 401,
                                           httpVersion: nil, headerFields: nil)!
            return (response, Data("{}".utf8))
        }
        await Task.yield()

        let outcome = await vm.applyManualKey("sk-dead")

        XCTAssertEqual(outcome, .keyNotAccepted)
        XCTAssertTrue(store.accounts.isEmpty)
    }

    func testManualKeyRejectsWhitespaceOnly() async throws {
        let (vm, _) = try makeViewModelWithStore(
            cookies: ChromeCookieResult(sessionKey: nil, orgId: nil))

        let outcome = await vm.applyManualKey("   \n  ")

        XCTAssertEqual(outcome, .emptyKey, "no network call is worth making for this")
    }

    /// A sentinel that could not occur by accident, driven through the real
    /// `applyManualKey` path so the assertion can actually fail: a mapping that
    /// interpolated a key into its message would show this string verbatim.
    private static let leakSentinel = "sk-ant-sid01-LEAK-SENTINEL-9f3c"

    func testManualKeyMessageNeverLeaksTheKeyOnRejection() async throws {
        let (vm, _) = try makeViewModelWithStore(
            cookies: ChromeCookieResult(sessionKey: nil, orgId: nil))
        MockURLProtocol.requestHandler = { request in
            let response = HTTPURLResponse(url: request.url!, statusCode: 401,
                                           httpVersion: nil, headerFields: nil)!
            return (response, Data("{}".utf8))
        }
        await Task.yield()

        let outcome = await vm.applyManualKey(Self.leakSentinel)

        XCTAssertEqual(outcome, .keyNotAccepted)
        XCTAssertFalse(outcome.message.contains(Self.leakSentinel),
                       "a session key must never reach a user-visible string")
    }

    func testManualKeyMessageNeverLeaksTheKeyOnSuccess() async throws {
        let (vm, _) = try makeViewModelWithStore(
            cookies: ChromeCookieResult(sessionKey: nil, orgId: nil))
        respond(accountBody: Self.accountBody(uuid: "acct-1"))
        await Task.yield()

        let outcome = await vm.applyManualKey(Self.leakSentinel)

        XCTAssertEqual(outcome, .added(name: "person@example.com"))
        XCTAssertFalse(outcome.message.contains(Self.leakSentinel),
                       "a session key must never reach a user-visible string")
    }

    // MARK: - Sidebar selection

    func testOpenAccountSelectsAccountAndPreselectsWindow() throws {
        let vm = try makeViewModel()
        let id = UUID()

        vm.openAccount(id, window: .sevenDay)

        XCTAssertEqual(vm.selection, .account(id))
        XCTAssertEqual(vm.preselectedWindow, .sevenDay)
    }

    func testSelectFromSidebarResetsPreselectedWindowForANewRow() throws {
        let vm = try makeViewModel()
        let a = UUID(), b = UUID()
        vm.openAccount(a, window: .sevenDay)

        vm.selectFromSidebar(.account(b))

        XCTAssertEqual(vm.selection, .account(b))
        XCTAssertEqual(vm.preselectedWindow, .fiveHour,
                       "account B must not inherit the window last chosen for account A")
    }

    func testSelectFromSidebarKeepsWindowWhenTheRowIsAlreadySelected() throws {
        let vm = try makeViewModel()
        let a = UUID()
        vm.openAccount(a, window: .sevenDay)

        vm.selectFromSidebar(.account(a))

        XCTAssertEqual(vm.selection, .account(a))
        XCTAssertEqual(vm.preselectedWindow, .sevenDay)
    }

    func testRemovingSelectedAccountResetsSelectionToDashboard() async throws {
        let (vm, store) = try makeViewModelWithStore()
        let account = makeAccount()
        store.addAccount(account)
        // AccountStore.$accounts reaches the view model via .receive(on: .main).
        await Task.yield()
        vm.openAccount(account.id, window: .fiveHour)

        store.removeAccount(id: account.id)
        await Task.yield()

        XCTAssertEqual(vm.selection, .dashboard)
    }

    func testRemovingAnotherAccountKeepsSelection() async throws {
        let (vm, store) = try makeViewModelWithStore()
        let kept = makeAccount(name: "Kept", profilePath: "Profile 1")
        let removed = makeAccount(name: "Removed", profilePath: "Profile 2")
        store.addAccount(kept)
        store.addAccount(removed)
        await Task.yield()
        vm.openAccount(kept.id, window: .fiveHour)

        store.removeAccount(id: removed.id)
        await Task.yield()

        XCTAssertEqual(vm.selection, .account(kept.id))
    }

    func testSidebarUtilizationIsFiveHourWhileSevenDayHasHeadroom() {
        let account = makeAccount()
        let usage = UsageData(
            fiveHour: UsageLimit(utilization: 20, resetsAt: nil),
            sevenDay: UsageLimit(utilization: 99, resetsAt: nil),
            fable: UsageLimit(utilization: 100, resetsAt: nil)
        )

        XCTAssertEqual(AccountUsageState(id: account.id, account: account, usage: usage).sidebarUtilization, 20)
        XCTAssertNil(AccountUsageState(id: account.id, account: account).sidebarUtilization)
    }

    func testSidebarUtilizationIsSevenDayOnceItIsExhausted() {
        let account = makeAccount()
        let usage = UsageData(
            fiveHour: UsageLimit(utilization: 20, resetsAt: nil),
            sevenDay: UsageLimit(utilization: 100, resetsAt: nil),
            fable: nil
        )

        XCTAssertEqual(AccountUsageState(id: account.id, account: account, usage: usage).sidebarUtilization, 100)
    }

    func testSidebarSectionsListEveryStaticRowExactlyOnce() {
        // Exhaustive switch: adding a SidebarItem case fails to compile here until
        // it is classified, so a new static row cannot silently miss its section.
        func isStatic(_ item: SidebarItem) -> Bool {
            switch item {
            case .account, .profile: return false
            case .dashboard, .overview, .pingLog, .switchLog, .help,
                 .settingsProfiles, .settingsAccounts, .settingsGeneral: return true
            }
        }
        let expected: [SidebarItem] = [.dashboard, .overview, .pingLog, .switchLog, .help,
                                       .settingsProfiles, .settingsAccounts, .settingsGeneral]
        XCTAssertTrue(expected.allSatisfy(isStatic))
        let listed = SidebarItem.usageItems + SidebarItem.toolItems + SidebarItem.settingsItems

        XCTAssertEqual(listed.count, Set(listed).count, "a row is listed twice")
        XCTAssertEqual(Set(listed), Set(expected))
        XCTAssertTrue(listed.allSatisfy { $0.style != nil }, "every static row needs a style")
        XCTAssertNil(SidebarItem.account(UUID()).style)
    }
}

/// Thread-safe tally of the paths `MockURLProtocol` served: the handler runs on
/// URLSession's threads and a refresh fires several requests at once.
final class RequestCounter {
    private let lock = NSLock()
    private var paths: [String] = []

    func record(_ path: String) {
        lock.lock()
        defer { lock.unlock() }
        paths.append(path)
    }

    func count(path: String) -> Int {
        lock.lock()
        defer { lock.unlock() }
        return paths.filter { $0 == path }.count
    }

    func count(pathSuffix: String) -> Int {
        lock.lock()
        defer { lock.unlock() }
        return paths.filter { $0.hasSuffix(pathSuffix) }.count
    }
}
