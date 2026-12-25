import XCTest
@testable import ClaudeDashboard

/// Drives the view model's Switch flow for accounts with no vault copy: the browser-profile
/// provision, then the switch, plus the "needs a browser profile" and mismatch failures.
@MainActor
final class DashboardViewModelProvisionTests: XCTestCase {

    private var suite: String!
    private var configURL: URL!

    override func setUp() {
        super.setUp()
        suite = StoreFixture.makeSuiteName()
        configURL = FileManager.default.temporaryDirectory
            .appendingPathComponent("DashboardViewModelProvisionTests-\(UUID().uuidString).json")
    }

    override func tearDown() {
        StoreFixture.destroy(suite: suite)
        try? FileManager.default.removeItem(at: configURL)
        super.tearDown()
    }

    // MARK: Fakes

    private final class FakeExchange: ClaudeCodeTokenExchanging {
        var email: String
        init(email: String) { self.email = email }
        func exchange(code: String, pkce: PKCE, redirectURI: String) async throws -> VaultEntry {
            let future = Int((Date().timeIntervalSince1970 + 30 * 86400) * 1000)
            return VaultEntry(
                oauth: OAuthCredential(object: ["refreshToken": "rt-\(code)", "refreshTokenExpiresAt": future])!,
                oauthAccount: OAuthAccountJSON.canonical(["emailAddress": email])!)
        }
    }

    private final class FakeListener: OAuthCallbackListening {
        var code = "browser-code"
        var error: Error?
        var onWait: (() -> Void)?
        func start() throws -> Int { 4321 }
        func waitForCode(timeout: TimeInterval) async throws -> String {
            onWait?()
            if let error { throw error }
            return code
        }
        func cancel() {}
    }

    // MARK: Helpers

    private func makeStore() throws -> (AccountStore, Account, Account) {
        let store = AccountStore(defaults: try XCTUnwrap(UserDefaults(suiteName: suite)))
        let frontend = Account(id: UUID(), name: "fe", email: "frontend@gotitapp.co", browserProfilePath: "Default",
                               orgId: "org-fe", sessionKey: "sk-fe", browser: .chrome,
                               plan: .max5x, status: .active, source: .browser)
        let backend = Account(id: UUID(), name: "be", email: "backend@gotitapp.co", browserProfilePath: "Profile 1",
                              orgId: "org-be", sessionKey: "sk-be", browser: .chrome,
                              plan: .max5x, status: .active, source: .browser)
        store.addAccount(frontend)
        store.addAccount(backend)
        return (store, frontend, backend)
    }

    /// A switcher whose Claude Code is signed in as `frontend` with a live credential.
    private func makeSwitcher(_ kc: InMemoryKeychain, frontend: Account) throws -> ClaudeCodeSwitcher {
        let slot = KeychainClaudeCodeSlot(keychain: kc, account: "me", service: ConfigDirectory.defaultService)
        let future = Int((Date().timeIntervalSince1970 + 7 * 3600) * 1000)
        let later = Int((Date().timeIntervalSince1970 + 30 * 86400) * 1000)
        try slot.overwrite(OAuthCredential(object: ["refreshToken": "fe", "expiresAt": future,
                                                    "refreshTokenExpiresAt": later])!)
        try JSONSerialization.data(withJSONObject: ["oauthAccount": ["emailAddress": frontend.email!]])
            .write(to: configURL)
        return ClaudeCodeSwitcher(slot: slot, vault: KeychainCredentialVault(keychain: kc),
                                  config: ClaudeConfigFile(fileURL: configURL), now: Date.init, sleep: { _ in })
    }

    private func makeViewModel(store: AccountStore, switcher: ClaudeCodeSwitcher,
                              exchange: FakeExchange, listener: FakeListener,
                              opened: @escaping (URL) -> Void = { _ in }) -> DashboardViewModel {
        let provisioner = ClaudeCodeLoginProvisioner(
            oauthClient: exchange, makeListener: { _ in listener },
            openBrowser: { _, _, url in opened(url) }, browserTimeout: 1)
        return DashboardViewModel(accountStore: store,
                                  ccDetector: ClaudeCodeAccountDetector(fileURL: configURL),
                                  ccSwitcher: switcher, ccProvisioner: provisioner)
    }

    private func slot(_ kc: InMemoryKeychain) -> KeychainClaudeCodeSlot {
        KeychainClaudeCodeSlot(keychain: kc, account: "me", service: ConfigDirectory.defaultService)
    }

    /// Saves an expired vault copy of `account` with refresh token `token`.
    private func saveExpiredCopy(_ kc: InMemoryKeychain, _ account: Account, token: String) throws {
        let past = Int((Date().timeIntervalSince1970 - 3600) * 1000)
        try KeychainCredentialVault(keychain: kc).save(
            VaultEntry(oauth: OAuthCredential(object: ["refreshToken": token, "refreshTokenExpiresAt": past])!,
                       oauthAccount: OAuthAccountJSON.canonical(["emailAddress": account.email!])!),
            for: account.id)
    }

    // MARK: Renew Login

    func testRenewStoresVaultCopyWithoutSwitching() async throws {
        let kc = InMemoryKeychain()
        let (store, frontend, backend) = try makeStore()
        let switcher = try makeSwitcher(kc, frontend: frontend)
        try saveExpiredCopy(kc, backend, token: "old-be")
        let listener = FakeListener(); listener.code = "browser-be"
        var opened = false
        let vm = makeViewModel(store: store, switcher: switcher,
                               exchange: FakeExchange(email: backend.email!), listener: listener,
                               opened: { _ in opened = true })
        await vm.refreshAll()
        XCTAssertEqual(vm.switchAvailability[backend.id], .loginExpired)

        let renewed = await vm.renewClaudeCodeLogin(for: backend.id, in: Profile.defaultId)

        XCTAssertTrue(renewed)
        XCTAssertTrue(opened, "the account's browser profile is opened")
        XCTAssertEqual(try KeychainCredentialVault(keychain: kc).load(backend.id)?.oauth.refreshToken, "rt-browser-be")
        XCTAssertEqual(try slot(kc).readOAuth()?.refreshToken, "fe", "Claude Code stays on its account")
        XCTAssertEqual(vm.switchAvailability[backend.id], .ready)
        XCTAssertEqual(vm.switchMessage, "Saved a new Claude Code login for backend@gotitapp.co. Claude Code was not switched.")
        XCTAssertFalse(vm.isSwitchingClaudeCode)
    }

    func testRenewCancelledLeavesVault() async throws {
        let kc = InMemoryKeychain()
        let (store, frontend, backend) = try makeStore()
        let switcher = try makeSwitcher(kc, frontend: frontend)
        try saveExpiredCopy(kc, backend, token: "old-be")
        let listener = FakeListener(); listener.error = OAuthCallbackError.cancelled
        let vm = makeViewModel(store: store, switcher: switcher,
                               exchange: FakeExchange(email: backend.email!), listener: listener)
        await vm.refreshAll()

        let renewed = await vm.renewClaudeCodeLogin(for: backend.id, in: Profile.defaultId)

        XCTAssertFalse(renewed)
        XCTAssertEqual(try KeychainCredentialVault(keychain: kc).load(backend.id)?.oauth.refreshToken, "old-be")
        XCTAssertNil(vm.switchMessage, "a cancel shows no alert")
        XCTAssertFalse(vm.isSwitchingClaudeCode, "the switch claim is released")
    }

    func testACancelledExchangeShowsNoAlert() throws {
        let (_, _, backend) = try makeStore()
        for error in [CancellationError(), URLError(.cancelled), OAuthCallbackError.cancelled] as [Error] {
            XCTAssertNil(DashboardViewModel.provisionMessage(for: error, target: backend))
        }
        XCTAssertNotNil(DashboardViewModel.provisionMessage(for: URLError(.timedOut), target: backend))
    }

    func testRenewEmailMismatchLeavesVault() async throws {
        let kc = InMemoryKeychain()
        let (store, frontend, backend) = try makeStore()
        let switcher = try makeSwitcher(kc, frontend: frontend)
        try saveExpiredCopy(kc, backend, token: "old-be")
        let vm = makeViewModel(store: store, switcher: switcher,
                               exchange: FakeExchange(email: "other@gotitapp.co"), listener: FakeListener())
        await vm.refreshAll()

        let renewed = await vm.renewClaudeCodeLogin(for: backend.id, in: Profile.defaultId)

        XCTAssertFalse(renewed)
        XCTAssertEqual(try KeychainCredentialVault(keychain: kc).load(backend.id)?.oauth.refreshToken, "old-be")
        XCTAssertEqual(vm.switchMessage, "The browser signed in as other@gotitapp.co, not backend@gotitapp.co. Nothing was changed.")
    }

    /// Claude Code moved to backend after the last refresh (a switch that left the runtime stale).
    private func moveClaudeCode(to account: Account) throws {
        try JSONSerialization.data(withJSONObject: ["oauthAccount": ["emailAddress": account.email!]]).write(to: configURL)
    }

    func testRenewRefusesAnAccountThatBecameActive() async throws {
        let kc = InMemoryKeychain()
        let (store, frontend, backend) = try makeStore()
        let switcher = try makeSwitcher(kc, frontend: frontend)
        try saveExpiredCopy(kc, backend, token: "old-be")
        var opened = false
        let vm = makeViewModel(store: store, switcher: switcher,
                               exchange: FakeExchange(email: backend.email!), listener: FakeListener(),
                               opened: { _ in opened = true })
        await vm.refreshAll()
        try moveClaudeCode(to: backend)

        let renewed = await vm.renewClaudeCodeLogin(for: backend.id, in: Profile.defaultId)

        XCTAssertFalse(renewed)
        XCTAssertFalse(opened, "no browser for the active account")
        XCTAssertEqual(vm.switchMessage, Self.activeRenewMessage)
        XCTAssertEqual(try KeychainCredentialVault(keychain: kc).load(backend.id)?.oauth.refreshToken, "old-be")
    }

    func testRenewRefusesWhenTheAccountBecomesActiveDuringTheBrowserWait() async throws {
        let kc = InMemoryKeychain()
        let (store, frontend, backend) = try makeStore()
        let switcher = try makeSwitcher(kc, frontend: frontend)
        try saveExpiredCopy(kc, backend, token: "old-be")
        let listener = FakeListener()
        let vm = makeViewModel(store: store, switcher: switcher,
                               exchange: FakeExchange(email: backend.email!), listener: listener)
        await vm.refreshAll()
        listener.onWait = { try? self.moveClaudeCode(to: backend) }

        let renewed = await vm.renewClaudeCodeLogin(for: backend.id, in: Profile.defaultId)

        XCTAssertFalse(renewed)
        XCTAssertEqual(vm.switchMessage, Self.activeRenewMessage)
        XCTAssertEqual(try KeychainCredentialVault(keychain: kc).load(backend.id)?.oauth.refreshToken, "old-be")
        XCTAssertFalse(vm.isSwitchingClaudeCode)
    }

    private static let activeRenewMessage =
        "backend@gotitapp.co is the account Claude Code uses now. Run /login in Claude Code with it to renew its login."

    func testRenewActiveAccountDoesNothing() async throws {
        let kc = InMemoryKeychain()
        let (store, frontend, _) = try makeStore()
        let switcher = try makeSwitcher(kc, frontend: frontend)
        var opened = false
        let vm = makeViewModel(store: store, switcher: switcher,
                               exchange: FakeExchange(email: frontend.email!), listener: FakeListener(),
                               opened: { _ in opened = true })
        await vm.refreshAll()

        let renewed = await vm.renewClaudeCodeLogin(for: frontend.id, in: Profile.defaultId)

        XCTAssertFalse(renewed)
        XCTAssertFalse(opened)
        XCTAssertEqual(try slot(kc).readOAuth()?.refreshToken, "fe")
    }

    // MARK: Tests

    func testSwitchOnUncapturedProvisionsViaBrowserThenSwitches() async throws {
        let kc = InMemoryKeychain()
        let (store, frontend, backend) = try makeStore()
        let switcher = try makeSwitcher(kc, frontend: frontend)
        let listener = FakeListener(); listener.code = "browser-be"
        var openedURL: URL?
        let vm = makeViewModel(store: store, switcher: switcher,
                               exchange: FakeExchange(email: backend.email!), listener: listener,
                               opened: { openedURL = $0 })

        await vm.refreshAll()
        XCTAssertEqual(vm.switchAvailability[backend.id], .notCaptured)

        var awaitingDuringWait: UUID?
        listener.onWait = { awaitingDuringWait = vm.awaitingBrowserAccount }
        await vm.switchClaudeCode(to: backend.id)

        XCTAssertNotNil(openedURL, "the account's browser profile is opened on the consent page")
        XCTAssertEqual(awaitingDuringWait, backend.id, "the UI shows the waiting state while the browser is open")
        XCTAssertNil(vm.awaitingBrowserAccount, "the waiting state clears when done")
        XCTAssertEqual(try slot(kc).readOAuth()?.refreshToken, "rt-browser-be")
        XCTAssertEqual(vm.switchAvailability[backend.id], .active)
    }

    func testSwitchWithoutABrowserProfileAsksForResync() async throws {
        let kc = InMemoryKeychain()
        let store = AccountStore(defaults: try XCTUnwrap(UserDefaults(suiteName: suite)))
        let frontend = Account(id: UUID(), name: "fe", email: "frontend@gotitapp.co", browserProfilePath: "Default",
                               orgId: "org-fe", sessionKey: "sk-fe", browser: .chrome,
                               plan: .max5x, status: .active, source: .browser)
        let manual = Account(id: UUID(), name: "manual", email: "manual@x.co", browserProfilePath: "",
                             plan: .max5x, status: .active, source: .manual)
        store.addAccount(frontend)
        store.addAccount(manual)
        let switcher = try makeSwitcher(kc, frontend: frontend)
        var opened = false
        let vm = makeViewModel(store: store, switcher: switcher,
                               exchange: FakeExchange(email: manual.email!), listener: FakeListener(),
                               opened: { _ in opened = true })

        await vm.refreshAll()
        await vm.switchClaudeCode(to: manual.id)
        XCTAssertEqual(vm.switchMessage?.contains("Re-sync"), true)
        XCTAssertFalse(opened, "no browser opens for a record with no profile")
        XCTAssertNil(try KeychainCredentialVault(keychain: kc).load(manual.id))
    }

    func testBrowserSignInAsWrongAccountIsRejected() async throws {
        let kc = InMemoryKeychain()
        let (store, frontend, backend) = try makeStore()
        let switcher = try makeSwitcher(kc, frontend: frontend)
        let vm = makeViewModel(store: store, switcher: switcher,
                               exchange: FakeExchange(email: "intruder@x.co"), listener: FakeListener())

        await vm.refreshAll()
        await vm.switchClaudeCode(to: backend.id)
        XCTAssertEqual(vm.switchMessage?.contains("intruder@x.co"), true)
        XCTAssertEqual(try slot(kc).readOAuth()?.refreshToken, "fe", "Claude Code still signed in as frontend")
    }
}
