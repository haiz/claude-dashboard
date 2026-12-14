import XCTest
@testable import ClaudeDashboard

/// After the account store is quarantined (unreadable blob moved aside, empty list) the first
/// refresh runs auto switch for every profile over no accounts. It must not wipe any profile's
/// home tick or Exclude set, nor write Default's empty values over the legacy keys
/// (`contract/profiles.md`, "Reconcile"). Over temp dirs and a suite of its own.
@MainActor
final class QuarantineAutoSwitchTests: XCTestCase {

    private var suite: String!
    private var home: URL!

    override func setUp() async throws {
        try await super.setUp()
        suite = StoreFixture.makeSuiteName()
        home = FileManager.default.temporaryDirectory
            .appendingPathComponent("QuarantineAutoSwitchTests-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: home.appendingPathComponent(".claude-p"),
                                                withIntermediateDirectories: true)
        try FileManager.default.createDirectory(at: home.appendingPathComponent(".claude"),
                                                withIntermediateDirectories: true)
    }

    override func tearDown() async throws {
        StoreFixture.destroy(suite: suite)
        try? FileManager.default.removeItem(at: home)
        try await super.tearDown()
    }

    func testFirstRefreshOverQuarantinedStoreKeepsHomeAndExclude() async throws {
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        let a = Account(id: UUID(), name: "a", email: "a@x.com", browserProfilePath: "", plan: .max5x,
                        status: .active, source: .manual)
        let b = Account(id: UUID(), name: "b", email: "b@x.com", browserProfilePath: "", plan: .max5x,
                        status: .active, source: .manual)
        let seedAccounts = AccountStore(defaults: defaults)
        seedAccounts.addAccount(a)
        seedAccounts.addAccount(b)
        let seedProfiles = ProfileStore(defaults: defaults, home: home.path)
        let p = try seedProfiles.add(name: "P", rawPath: home.appendingPathComponent(".claude-p").path)
        seedProfiles.addAccounts([a.id, b.id], to: p.id)
        seedProfiles.updateAutoSwitch(Profile.defaultId) {
            $0.excluded = [b.id]
            $0.priorityAccountId = a.id
        }
        seedProfiles.updateAutoSwitch(p.id) {
            $0.excluded = [b.id]
            $0.priorityAccountId = a.id
        }

        // Relaunch over an unreadable account blob.
        defaults.set(Data("not json".utf8), forKey: AccountStore.storageKey)
        let store = AccountStore(defaults: defaults)
        XCTAssertTrue(store.loadWasQuarantined)
        let profiles = ProfileStore(defaults: defaults, home: home.path)
        let config = URLSessionConfiguration.ephemeral
        config.protocolClasses = [MockURLProtocol.self]
        let vm = DashboardViewModel(
            accountStore: store,
            apiService: UsageAPIService(session: URLSession(configuration: config)),
            logStore: UsageLogStore(dbPath: home.appendingPathComponent("usage.db").path),
            ccDetector: ClaudeCodeAccountDetector(fileURL: ConfigDirectory.claudeJSONURL(for: nil, home: home)),
            profileStore: profiles,
            autoSwitchLogStore: AutoSwitchLogStore(dbPath: home.appendingPathComponent("switch.db").path),
            pingController: PingController(
                service: FakePinger(),
                logStore: PingLogStore(dbPath: home.appendingPathComponent("pings.db").path),
                defaults: defaults),
            home: home)
        await drainMainQueue()

        await vm.refreshAll()

        for id in [Profile.defaultId, p.id] {
            XCTAssertEqual(profiles.profile(id)?.autoSwitch.excluded, [b.id], "excluded of \(id)")
            XCTAssertEqual(profiles.profile(id)?.autoSwitch.priorityAccountId, a.id, "home of \(id)")
        }
        XCTAssertEqual(defaults.stringArray(forKey: AutoSwitchSettings.excludedKey), [b.id.uuidString])
        XCTAssertEqual(defaults.string(forKey: AutoSwitchSettings.priorityIdKey), a.id.uuidString)
    }
}
