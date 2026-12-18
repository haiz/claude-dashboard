import XCTest
@testable import ClaudeDashboard

/// What the sidebar's Profiles section and the profile pane read from the view model: a
/// profile's member cards, the Auto Switch controls bound to that profile (not Default's),
/// removal rules and the warnings under the header. Over temp dirs and a suite of its own;
/// no switcher exists under XCTest.
@MainActor
final class ProfilePaneModelTests: XCTestCase {

    private var suite: String!
    private var home: URL!
    private var pDir: URL!
    private var vm: DashboardViewModel!
    private var p: Profile!
    private var a: Account!
    private var b: Account!
    private var c: Account!

    override func setUp() async throws {
        try await super.setUp()
        suite = StoreFixture.makeSuiteName()
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        home = FileManager.default.temporaryDirectory
            .appendingPathComponent("ProfilePaneModelTests-\(UUID().uuidString)")
        pDir = home.appendingPathComponent(".claude-p")
        try FileManager.default.createDirectory(at: pDir, withIntermediateDirectories: true)
        let store = AccountStore(defaults: defaults)
        func make(_ name: String) -> Account {
            Account(id: UUID(), name: name, email: "\(name)@x.com", browserProfilePath: "",
                    accountUuid: "uuid-\(name)", plan: .max5x, status: .active, source: .manual)
        }
        a = make("a"); b = make("b"); c = make("c")
        for account in [a!, b!, c!] { store.addAccount(account) }
        let profiles = ProfileStore(defaults: defaults, home: home.path)
        p = try profiles.add(name: "P", rawPath: pDir.path)
        profiles.addAccounts([c.id, b.id], to: p.id)
        vm = DashboardViewModel(
            accountStore: store,
            logStore: UsageLogStore(dbPath: home.appendingPathComponent("usage.db").path),
            ccDetector: ClaudeCodeAccountDetector(fileURL: ConfigDirectory.claudeJSONURL(for: nil, home: home)),
            profileStore: profiles,
            autoSwitchLogStore: AutoSwitchLogStore(dbPath: home.appendingPathComponent("switch.db").path),
            home: home)
        // The store's first emission re-syncs the states on the next main-queue turn; let it land first.
        await drainMainQueue()
        // Burn-rate order as the dashboard shows it: c, a, b.
        vm.accountStates = [c, a, b].map { AccountUsageState(id: $0.id, account: $0) }
    }

    override func tearDown() async throws {
        StoreFixture.destroy(suite: suite)
        try? FileManager.default.removeItem(at: home)
        try await super.tearDown()
    }

    private func signIn(_ account: Account) throws {
        try JSONSerialization.data(withJSONObject: ["oauthAccount": ["emailAddress": account.email!]])
            .write(to: ConfigDirectory.claudeJSONURL(for: p.configDir, home: home))
        try XCTUnwrap(vm.profileCoordinator.runtimes[p.id]).refreshActiveEmail()
    }

    private func setUsage(_ account: Account) throws {
        let index = try XCTUnwrap(vm.accountStates.firstIndex { $0.id == account.id })
        vm.accountStates[index].usage = UsageData(
            fiveHour: UsageLimit(utilization: 10, resetsAt: Date().addingTimeInterval(3600)),
            sevenDay: UsageLimit(utilization: 10, resetsAt: Date().addingTimeInterval(86_400)))
    }

    private func pSettings() throws -> AutoSwitchSettings {
        try XCTUnwrap(vm.autoSwitchSettings(for: p.id))
    }

    // MARK: Members

    func testAccountStatesInProfileAreMembersOnlyInDashboardOrder() {
        XCTAssertEqual(vm.accountStates(in: p.id).map(\.id), [c.id, b.id],
                       "members only, ordered like accountStates, not like the profile's list")
        XCTAssertEqual(vm.accountStates(in: Profile.defaultId).map(\.id), [c.id, a.id, b.id])
        XCTAssertEqual(vm.accountStates(in: UUID()).map(\.id), [], "an unknown profile has no cards")
    }

    private func pin(_ account: Account) throws {
        let index = try XCTUnwrap(vm.accountStates.firstIndex { $0.id == account.id })
        vm.accountStates[index].account.isPinned = true
    }

    private func setFiveHour(_ account: Account, _ utilization: Double) throws {
        let index = try XCTUnwrap(vm.accountStates.firstIndex { $0.id == account.id })
        vm.accountStates[index].usage = UsageData(
            fiveHour: UsageLimit(utilization: utilization, resetsAt: Date().addingTimeInterval(3600)),
            sevenDay: UsageLimit(utilization: 10, resetsAt: Date().addingTimeInterval(86_400)))
    }

    func testProfilesOwnActiveAccountComesFirstInItsCards() throws {
        try signIn(b)
        XCTAssertEqual(vm.accountStates(in: p.id).map(\.id), [b.id, c.id],
                       "b is active in P, so it leads P's cards over c's higher place in the dashboard")
    }

    func testDefaultsActiveAccountGetsNoLiftInAnotherProfile() throws {
        try setFiveHour(b, 50)
        try setFiveHour(c, 10)
        vm.activeClaudeCodeEmail = c.email
        vm.sortStates()
        XCTAssertEqual(vm.accountStates.map(\.id).first, c.id, "the dashboard lifts Default's active account")
        XCTAssertEqual(vm.accountStates(in: p.id).map(\.id), [b.id, c.id],
                       "no one is active in P: burn rate decides")
    }

    func testOnlyAPinnedMemberSkipsTheActiveTier() throws {
        try signIn(b)
        try pin(a)
        XCTAssertEqual(vm.accountStates(in: p.id).map(\.id), [b.id, c.id],
                       "a pin outside P does not hide P's active account")
        try pin(c)
        XCTAssertEqual(vm.accountStates(in: p.id).map(\.id), [c.id, b.id], "a pinned member leads")
    }

    func testAccountsAvailableToAddAreTheNonMembers() {
        XCTAssertEqual(vm.accountsAvailableToAdd(to: p.id).map(\.id), [a.id])
        XCTAssertEqual(vm.accountsAvailableToAdd(to: Profile.defaultId).map(\.id), [])
    }

    func testLaunchOpensOnTheDashboard() {
        XCTAssertEqual(vm.selection, .dashboard)
    }

    func testSelectionFallsBackToDashboardWhenItsProfileIsDeleted() async throws {
        vm.selectFromSidebar(.profile(p.id))
        XCTAssertEqual(vm.selection, .profile(p.id))
        try vm.profileCoordinator.deleteProfile(p.id)
        for _ in 0..<100 where vm.selection != .dashboard { try await Task.sleep(nanoseconds: 20_000_000) }
        XCTAssertEqual(vm.selection, .dashboard)
    }

    func testProfileRowHasNoStaticStyle() {
        XCTAssertNil(SidebarItem.profile(p.id).style)
    }

    // MARK: Auto Switch controls bound to the profile

    func testExcludeWritesThatProfilesSettingsOnly() throws {
        vm.setExcludedFromAutoSwitch(b.id, true, in: p.id)
        XCTAssertTrue(vm.isExcludedFromAutoSwitch(b.id, in: p.id))
        XCTAssertEqual(try pSettings().excluded, [b.id])
        XCTAssertTrue(vm.autoSwitchSettings.excluded.isEmpty, "Default's settings are untouched")
        XCTAssertFalse(vm.isExcludedFromAutoSwitch(b.id))
    }

    func testExcludeIgnoresAnAccountThatIsNotAMember() throws {
        vm.setExcludedFromAutoSwitch(a.id, true, in: p.id)
        XCTAssertTrue(try pSettings().excluded.isEmpty)
    }

    func testHomeTickIsPerProfile() throws {
        try setUsage(b)
        try signIn(b)
        try pSettings().isEnabled = true
        let state = try XCTUnwrap(vm.accountStates.first { $0.id == b.id })

        XCTAssertTrue(vm.showsPriorityControl(state, in: p.id), "b is active in P, so it can be ticked")
        vm.togglePriority(for: b.id, in: p.id)
        XCTAssertTrue(vm.isPriorityTarget(b.id, in: p.id))
        XCTAssertEqual(try pSettings().priority?.accountId, b.id)
        XCTAssertNil(vm.autoSwitchSettings.priority, "Default's home tick is untouched")
        vm.togglePriority(for: b.id, in: p.id)
        XCTAssertNil(try pSettings().priority)
    }

    func testHomeTickIsHiddenWhileThatProfilesAutoSwitchIsOff() throws {
        try setUsage(b)
        try signIn(b)
        try pSettings().isEnabled = false
        let state = try XCTUnwrap(vm.accountStates.first { $0.id == b.id })
        XCTAssertFalse(vm.showsPriorityControl(state, in: p.id))
    }

    func testHomeTickIsRefusedForANonMember() throws {
        let stateA = try XCTUnwrap(vm.accountStates.first { $0.id == a.id })
        try pSettings().isEnabled = true
        XCTAssertFalse(vm.showsPriorityControl(stateA, in: p.id))
        vm.togglePriority(for: a.id, in: p.id)
        XCTAssertNil(try pSettings().priority)
    }

    // MARK: Removal

    private func state(_ account: Account) throws -> AccountUsageState {
        try XCTUnwrap(vm.accountStates.first { $0.id == account.id })
    }

    /// No switcher exists under XCTest, so no member is ready: the no-replacement wording.
    func testRemovingTheProfilesActiveAccountAsksFirst() async throws {
        try signIn(b)
        let found = await vm.removalPrompt(for: try state(b), from: p)
        let prompt = try XCTUnwrap(found)
        XCTAssertEqual(prompt.title, "Remove b@x.com from P?")
        XCTAssertEqual(prompt.message, "No other account can take over: the others are excluded or need a sign-in. "
                       + "Claude Code in this folder stays signed in to this account and the profile page will warn.")
        XCTAssertEqual(prompt.confirmTitle, "Remove")
        XCTAssertNil(prompt.replacementId)
        XCTAssertTrue(vm.isActive(try state(b), in: p.id))
    }

    func testRemovingAnyOtherAccountNeedsNoConfirmation() async throws {
        try signIn(b)
        let other = await vm.removalPrompt(for: try state(c), from: p)
        XCTAssertNil(other)
        let notActiveInDefault = await vm.removalPrompt(for: try state(b), from: vm.profileStore.defaultProfile)
        XCTAssertNil(notActiveInDefault, "b is not active in Default")
    }

    // MARK: Accounts in no profile

    func testIsInNoProfileFollowsMembership() {
        XCTAssertFalse(vm.isInNoProfile(a.id))
        vm.profileStore.removeAccount(a.id, from: Profile.defaultId)
        XCTAssertTrue(vm.isInNoProfile(a.id))
        vm.profileStore.addAccounts([a.id], to: p.id)
        XCTAssertFalse(vm.isInNoProfile(a.id), "any profile is enough")
    }

    func testAccountsInNoProfileSortLastKeepingBurnRateOrderInEachGroup() {
        // Burn-rate order c, a, b. Taking c and b out of every profile leaves a first.
        vm.profileStore.removeAccount(c.id, from: Profile.defaultId)
        vm.profileStore.removeAccount(c.id, from: p.id)
        vm.profileStore.removeAccount(b.id, from: Profile.defaultId)
        vm.profileStore.removeAccount(b.id, from: p.id)
        XCTAssertEqual(vm.accountStatesMembersFirst.map(\.id), [a.id, c.id, b.id])

        vm.profileStore.addAccounts([b.id], to: p.id)
        XCTAssertEqual(vm.accountStatesMembersFirst.map(\.id), [a.id, b.id, c.id])
    }

    func testAccountInNoProfileIsNeverAnAutoSwitchCandidate() {
        vm.profileStore.removeAccount(b.id, from: Profile.defaultId)
        vm.profileStore.removeAccount(b.id, from: p.id)
        for profile in vm.profileStore.profiles {
            XCTAssertFalse(vm.autoSwitchAccounts(for: profile).contains { $0.id == b.id },
                           "\(profile.name) must not offer an account in no profile")
        }
        XCTAssertTrue(vm.autoSwitchAccounts(for: vm.profileStore.defaultProfile).contains { $0.id == a.id })
    }

    // MARK: Warnings

    private func warnings(configDir: String? = "/Users/me/.claude-p", folderMissing: Bool = false,
                          slashVariant: Bool = false, copiedFrom: String? = nil, activeEmail: String? = nil,
                          members: [Account]? = nil, loginDeadlines: [UUID: Date] = [:],
                          notCaptured: Set<UUID> = []) -> [ProfileWarning] {
        ProfileWarning.make(configDir: configDir, folderMissing: folderMissing, slashVariant: slashVariant,
                            copiedFromName: copiedFrom, activeEmail: activeEmail,
                            members: members ?? [b], accounts: [a, b, c],
                            loginDeadlines: loginDeadlines, notCaptured: notCaptured, now: warningNow)
    }

    func testNotCapturedMembersWarnInOneRowLast() {
        let list = warnings(members: [b, c], loginDeadlines: [b.id: warningNow + 3 * day],
                            notCaptured: [b.id, c.id])
        XCTAssertEqual(list.last, .notCaptured(members: [.init(accountId: b.id, email: "b@x.com"),
                                                         .init(accountId: c.id, email: "c@x.com")]))
        XCTAssertEqual(list.count, 2, "one row for every member without a saved login")
        XCTAssertEqual(list.last?.message,
                       "Auto Switch can't move Claude Code to b@x.com, c@x.com yet: no saved login. "
                       + "Press Switch on each once to sign in.")
    }

    func testNotCapturedEmailsLinkToTheirSignIn() throws {
        let warning = try XCTUnwrap(warnings(members: [b, c], notCaptured: [b.id, c.id]).last)
        let linked = warning.linkedMessage
        XCTAssertEqual(String(linked.characters), warning.message, "links do not change the text")
        let links = linked.runs.compactMap { run in run.link.map { (String(linked[run.range].characters), $0) } }
        XCTAssertEqual(links.map(\.0), ["b@x.com", "c@x.com"])
        XCTAssertEqual(links.map { ProfileWarning.signInAccountId(from: $0.1) }, [b.id, c.id])
    }

    func testOtherWarningsHaveNoSignInLinks() {
        let warning = ProfileWarning.folderMissing(path: "/x")
        XCTAssertTrue(warning.linkedMessage.runs.allSatisfy { $0.link == nil })
        XCTAssertNil(ProfileWarning.signInAccountId(from: URL(string: "https://claude.ai")!))
    }

    func testNotCapturedIgnoresNonMembers() {
        XCTAssertEqual(warnings(members: [b], notCaptured: [c.id]), [])
    }

    func testAccountWithNoSavedLoginGetsASignInButton() {
        XCTAssertEqual(LoginButtonKind.make(availability: .notCaptured, isExpiring: false), .signIn)
    }

    func testRenewButtonOnlyForAnExpiringLogin() {
        XCTAssertEqual(LoginButtonKind.make(availability: .ready, isExpiring: true), .renew)
        XCTAssertEqual(LoginButtonKind.make(availability: .loginExpired, isExpiring: true), .renew)
        for availability in [SwitchAvailability.ready, .active, .needsLogin] {
            XCTAssertNil(LoginButtonKind.make(availability: availability, isExpiring: false))
        }
        XCTAssertNil(LoginButtonKind.make(availability: nil, isExpiring: false), "not a Default member")
    }

    private let warningNow = Date(timeIntervalSince1970: 1_800_000_000)
    private let day: TimeInterval = 86_400

    func testExpiringMemberWarns() {
        let list = warnings(loginDeadlines: [b.id: warningNow + 3 * day])
        XCTAssertEqual(list, [.loginExpiring(email: "b@x.com", accountId: b.id, state: .expiring(daysLeft: 3), isActive: false)])
        XCTAssertEqual(list.map(\.message), [
            "Claude Code login for b@x.com expires in 3 days. Renew it so Auto Switch can keep using it."])
    }

    func testExpiredMemberWarns() {
        let list = warnings(loginDeadlines: [b.id: warningNow - 60])
        XCTAssertEqual(list, [.loginExpiring(email: "b@x.com", accountId: b.id, state: .expired, isActive: false)])
        XCTAssertEqual(list.map(\.message), [
            "Claude Code login for b@x.com has expired. Auto Switch skips it until you renew it."])
    }

    func testFarDeadlineNoWarning() {
        XCTAssertEqual(warnings(loginDeadlines: [b.id: warningNow + 20 * day]), [])
    }

    func testNonMemberDeadlineIgnored() {
        XCTAssertEqual(warnings(loginDeadlines: [a.id: warningNow + day]), [])
    }

    func testActiveMemberMessageSaysRunLogin() {
        let list = warnings(activeEmail: "B@x.com", loginDeadlines: [b.id: warningNow + day])
        XCTAssertEqual(list, [.loginExpiring(email: "b@x.com", accountId: b.id, state: .expiring(daysLeft: 1), isActive: true)])
        XCTAssertEqual(list.map(\.message), [
            "Claude Code login for b@x.com expires in 1 day. Run /login in Claude Code with it."])
        XCTAssertEqual(warnings(activeEmail: "b@x.com", loginDeadlines: [b.id: warningNow]).map(\.message), [
            "Claude Code login for b@x.com has expired. Run /login in Claude Code with it."])
    }

    func testLoginWarningsComeLastInMemberOrder() {
        let list = warnings(copiedFrom: "Default", members: [c, b],
                            loginDeadlines: [b.id: warningNow + day, c.id: warningNow + 2 * day])
        XCTAssertEqual(list.first, .copiedChain(fromProfileName: "Default"))
        XCTAssertEqual(Array(list.dropFirst()), [
            .loginExpiring(email: "c@x.com", accountId: c.id, state: .expiring(daysLeft: 2), isActive: false),
            .loginExpiring(email: "b@x.com", accountId: b.id, state: .expiring(daysLeft: 1), isActive: false)])
    }

    func testNoWarningsForAHealthyProfile() {
        XCTAssertEqual(warnings(activeEmail: "B@X.com"), [], "a member matches case-insensitively")
        XCTAssertEqual(warnings(activeEmail: nil), [])
    }

    func testWarningTexts() {
        XCTAssertEqual(warnings(folderMissing: true).map(\.message), ["Folder not found: /Users/me/.claude-p"])
        XCTAssertEqual(warnings(slashVariant: true).map(\.message), [
            "Claude Code may be using '/Users/me/.claude-p/' (with a trailing slash). Launch it with the line above."])
        XCTAssertEqual(warnings(copiedFrom: "Default").map(\.message), [
            "This folder's login was copied from Default. Sign in again in this folder."])
    }

    func testActiveAccountNotInTheProfile() {
        let known = warnings(activeEmail: "a@x.com")
        XCTAssertEqual(known, [.activeNotMember(email: "a@x.com", knownAccountId: a.id)])
        XCTAssertEqual(known.map(\.message), ["Claude Code here uses a@x.com, which is not in this profile."])
        let unknown = warnings(activeEmail: "z@x.com")
        XCTAssertEqual(unknown, [.activeNotMember(email: "z@x.com", knownAccountId: nil)])
        XCTAssertEqual(unknown.map(\.message), ["Signed in as z@x.com, not in your accounts. Add it first."])
    }

    func testWarningsKeepTheirOrder() {
        let list = warnings(slashVariant: true, copiedFrom: "Default", activeEmail: "a@x.com")
        XCTAssertEqual(list.count, 3)
        XCTAssertEqual(list.first, .slashVariant(path: "/Users/me/.claude-p"))
    }

    func testViewModelWarnsAboutASignedInNonMember() throws {
        try signIn(a)
        XCTAssertEqual(vm.profileWarnings(for: p), [.activeNotMember(email: "a@x.com", knownAccountId: a.id)])
        try signIn(b)
        XCTAssertEqual(vm.profileWarnings(for: p), [])
    }

    func testViewModelReportsAMissingFolder() async throws {
        try FileManager.default.removeItem(at: pDir)
        let runtime = try XCTUnwrap(vm.profileCoordinator.runtimes[p.id])
        await runtime.refresh(members: [])
        XCTAssertEqual(vm.profileWarnings(for: p), [.folderMissing(path: pDir.path)])
    }

    // MARK: Excluded marker

    func testExcludedProfilesEmptyWhenNotExcluded() {
        XCTAssertEqual(vm.autoSwitchExcludedProfiles(of: b.id).map(\.id), [])
    }

    func testExcludedProfilesDefaultOnly() {
        vm.setExcludedFromAutoSwitch(b.id, true, in: Profile.defaultId)
        XCTAssertEqual(vm.autoSwitchExcludedProfiles(of: b.id).map(\.id), [Profile.defaultId])
    }

    func testExcludedProfilesOtherProfileOnly() {
        vm.setExcludedFromAutoSwitch(b.id, true, in: p.id)
        XCTAssertEqual(vm.autoSwitchExcludedProfiles(of: b.id).map(\.id), [p.id])
    }

    func testExcludedProfilesBothInProfileOrder() {
        vm.setExcludedFromAutoSwitch(b.id, true, in: p.id)
        vm.setExcludedFromAutoSwitch(b.id, true, in: Profile.defaultId)
        XCTAssertEqual(vm.autoSwitchExcludedProfiles(of: b.id).map(\.id), [Profile.defaultId, p.id])
    }

    func testExcludedProfilesIgnoresNonMember() throws {
        // A stale id: the setter refuses a non-member, so write it into P's settings directly.
        try pSettings().setExcluded(a.id, true)
        XCTAssertTrue(vm.isExcludedFromAutoSwitch(a.id, in: p.id))
        XCTAssertEqual(vm.autoSwitchExcludedProfiles(of: a.id).map(\.id), [], "a is not in P")
    }
}
