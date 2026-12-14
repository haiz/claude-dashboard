import XCTest
@testable import ClaudeDashboard

/// Accounts added through the wizard land in the profiles the user ticked, and only those:
/// membership is written in the same main-actor turn as the account, so the reconcile that
/// follows the account-store change (one main-queue hop later) finds them placed and does not
/// also put them in Default. Nothing ticked (or an account added outside the wizard) joins
/// Default through that reconcile (`contract/profiles.md`).
/// Over temp dirs, a suite of its own and a mocked API; no real store, Keychain or network.
@MainActor
final class AddToProfilesTests: XCTestCase {

    private var suite: String!
    private var home: URL!
    private var vm: DashboardViewModel!
    private var store: AccountStore!
    private var p: Profile!

    override func setUp() async throws {
        try await super.setUp()
        suite = StoreFixture.makeSuiteName()
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        home = FileManager.default.temporaryDirectory
            .appendingPathComponent("AddToProfilesTests-\(UUID().uuidString)")
        let pDir = home.appendingPathComponent(".claude-p")
        try FileManager.default.createDirectory(at: pDir, withIntermediateDirectories: true)
        store = AccountStore(defaults: defaults)
        let profiles = ProfileStore(defaults: defaults, home: home.path)
        p = try profiles.add(name: "P", rawPath: pDir.path)
        let config = URLSessionConfiguration.ephemeral
        config.protocolClasses = [MockURLProtocol.self]
        vm = DashboardViewModel(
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
    }

    override func tearDown() async throws {
        MockURLProtocol.requestHandler = nil
        StoreFixture.destroy(suite: suite)
        try? FileManager.default.removeItem(at: home)
        try await super.tearDown()
    }

    private func makeAccount(_ name: String) -> Account {
        Account(id: UUID(), name: name, email: "\(name)@x.com", browserProfilePath: "",
                accountUuid: "uuid-\(name)", plan: .max5x, status: .active, source: .manual)
    }

    private func members(of profileId: UUID) -> [UUID] {
        vm.profileStore.profile(profileId)?.accountIds ?? []
    }

    // MARK: Scan path (addAccounts)

    func testAccountAddedWithOnlyPTickedIsInPAndNeverInDefault() async {
        let a = makeAccount("a")

        vm.addAccounts([a], toProfiles: [p.id])
        await drainMainQueue()   // the reconcile hop

        XCTAssertEqual(members(of: p.id), [a.id])
        XCTAssertEqual(members(of: Profile.defaultId), [])
    }

    func testAccountAddedWithNothingTickedJoinsDefaultOnly() async {
        let a = makeAccount("a")

        vm.addAccounts([a], toProfiles: [])
        await drainMainQueue()

        XCTAssertEqual(members(of: Profile.defaultId), [a.id])
        XCTAssertEqual(members(of: p.id), [])
    }

    func testAccountAddedWithDefaultAndPTickedIsInBoth() async {
        let a = makeAccount("a")

        vm.addAccounts([a], toProfiles: [Profile.defaultId, p.id])
        await drainMainQueue()

        XCTAssertEqual(members(of: Profile.defaultId), [a.id])
        XCTAssertEqual(members(of: p.id), [a.id])
    }

    func testEveryAccountOfABatchGoesToTheTickedProfiles() async {
        let a = makeAccount("a"), b = makeAccount("b")

        vm.addAccounts([a, b], toProfiles: [p.id])
        await drainMainQueue()

        XCTAssertEqual(members(of: p.id), [a.id, b.id])
        XCTAssertEqual(members(of: Profile.defaultId), [])
        XCTAssertEqual(store.accounts.map(\.id), [a.id, b.id])
    }

    func testAnUnknownProfileIdIsIgnoredAndTheAccountStillJoinsDefault() async {
        let a = makeAccount("a")

        vm.addAccounts([a], toProfiles: [UUID()])
        await drainMainQueue()

        XCTAssertEqual(members(of: Profile.defaultId), [a.id])
    }

    // MARK: Pasted key path (applyManualKey)

    private static let accountBody = """
    {"uuid":"acct-1","email_address":"person@example.com","memberships":[
      {"organization":{"uuid":"org-good","name":"Example Co","capabilities":["chat"]}}
    ]}
    """

    private func respondToPaste() {
        MockURLProtocol.requestHandler = { request in
            let body = request.url?.path == "/api/account" ? Self.accountBody
                : (request.url?.path.hasSuffix("/usage") == true
                    ? #"{"five_hour":{"utilization":0,"resets_at":null},"seven_day":{"utilization":0,"resets_at":null}}"#
                    : "[]")
            return (HTTPURLResponse(url: request.url!, statusCode: 200, httpVersion: nil,
                                    headerFields: nil)!, Data(body.utf8))
        }
    }

    func testPastedKeyWithPTickedAddsTheAccountToPOnly() async throws {
        respondToPaste()

        let outcome = await vm.applyManualKey("sk-pasted", toProfiles: [p.id])
        await drainMainQueue()

        XCTAssertEqual(outcome, .added(name: "person@example.com"))
        let added = try XCTUnwrap(store.accounts.first)
        XCTAssertEqual(members(of: p.id), [added.id])
        XCTAssertEqual(members(of: Profile.defaultId), [])
    }

    func testPastedKeyWithNothingTickedJoinsDefaultOnly() async throws {
        respondToPaste()

        _ = await vm.applyManualKey("sk-pasted", toProfiles: [])
        await drainMainQueue()

        let added = try XCTUnwrap(store.accounts.first)
        XCTAssertEqual(members(of: Profile.defaultId), [added.id])
        XCTAssertEqual(members(of: p.id), [])
    }
}
