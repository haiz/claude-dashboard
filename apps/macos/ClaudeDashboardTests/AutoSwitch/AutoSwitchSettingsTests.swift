import XCTest
@testable import ClaudeDashboard

@MainActor
final class AutoSwitchSettingsTests: XCTestCase {

    private var suite: String!
    private var defaults: UserDefaults!

    override func setUp() {
        super.setUp()
        suite = StoreFixture.makeSuiteName()
        defaults = UserDefaults(suiteName: suite)
    }

    override func tearDown() {
        StoreFixture.destroy(suite: suite)
        super.tearDown()
    }

    /// A fresh store over the suite, so a second call reloads what the first persisted.
    private func makeStore() -> ProfileStore {
        ProfileStore(defaults: defaults, home: NSTemporaryDirectory())
    }

    private func makeSettings(_ profileId: UUID = Profile.defaultId) -> AutoSwitchSettings {
        AutoSwitchSettings(profileStore: makeStore(), profileId: profileId)
    }

    func testDefaults() {
        let s = makeSettings()
        XCTAssertTrue(s.isEnabled)
        XCTAssertEqual(s.fiveHourThreshold, 95)
        XCTAssertEqual(s.sevenDayThreshold, 99)
        XCTAssertTrue(s.showWidgetToggle)
        XCTAssertNil(s.priority)
        XCTAssertEqual(s.thresholds, AutoSwitchThresholds(fiveHour: 95, sevenDay: 99))
    }

    /// On by default only when nothing is stored: a user who turned it off stays off.
    func testStoredOffSurvivesTheOnDefault() {
        defaults.set(false, forKey: AutoSwitchSettings.enabledKey)
        XCTAssertFalse(makeSettings().isEnabled)
    }

    func testValuesPersistAcrossInstances() {
        let s = makeSettings()
        s.isEnabled = true
        s.fiveHourThreshold = 90
        s.sevenDayThreshold = 97
        s.showWidgetToggle = false
        let id = UUID()
        let baseline = Date(timeIntervalSince1970: 1_800_000_000)
        s.setPriority(AutoSwitchPriority(accountId: id, baseline: baseline))

        let reloaded = makeSettings()
        XCTAssertTrue(reloaded.isEnabled)
        XCTAssertEqual(reloaded.fiveHourThreshold, 90)
        XCTAssertEqual(reloaded.sevenDayThreshold, 97)
        XCTAssertFalse(reloaded.showWidgetToggle)
        XCTAssertEqual(reloaded.priority, AutoSwitchPriority(accountId: id, baseline: baseline))
    }

    func testPriorityWithNilBaselineAndClearing() {
        let s = makeSettings()
        let id = UUID()
        s.setPriority(AutoSwitchPriority(accountId: id, baseline: Date()))
        s.setPriority(AutoSwitchPriority(accountId: id, baseline: nil))
        XCTAssertEqual(makeSettings().priority, AutoSwitchPriority(accountId: id, baseline: nil))
        s.setPriority(nil)
        XCTAssertNil(makeSettings().priority)
    }

    func testOutOfRangeStoredThresholdsFallBackToDefaults() {
        defaults.set(10, forKey: AutoSwitchSettings.fiveHourKey)
        defaults.set(101, forKey: AutoSwitchSettings.sevenDayKey)
        let s = makeSettings()
        XCTAssertEqual(s.fiveHourThreshold, 95)
        XCTAssertEqual(s.sevenDayThreshold, 99)
    }

    /// Reset restores every setting but keeps the home account, which is not a setting.
    func testResetToDefaultsKeepsPriority() {
        let s = makeSettings()
        s.isEnabled = false
        s.fiveHourThreshold = 60
        s.sevenDayThreshold = 70
        s.showWidgetToggle = false
        let priority = AutoSwitchPriority(accountId: UUID(), baseline: nil)
        s.setPriority(priority)

        s.resetToDefaults()

        let reloaded = makeSettings()
        for settings in [s, reloaded] {
            XCTAssertTrue(settings.isEnabled)
            XCTAssertEqual(settings.thresholds, AutoSwitchThresholds(fiveHour: 95, sevenDay: 99))
            XCTAssertTrue(settings.showWidgetToggle)
            XCTAssertEqual(settings.priority, priority)
        }
    }

    func testExcludedAccountsDefaultEmptyAndPersist() {
        let s = makeSettings()
        XCTAssertEqual(s.excluded, [])
        let a = UUID(), b = UUID()
        s.setExcluded(a, true)
        s.setExcluded(b, true)
        s.setExcluded(b, false)
        XCTAssertEqual(makeSettings().excluded, [a])
    }

    /// An excluded account can't be the home target, so excluding the home account unticks it.
    func testExcludingTheHomeAccountUnticksIt() {
        let s = makeSettings()
        let home = UUID()
        s.setPriority(AutoSwitchPriority(accountId: home, baseline: nil))
        s.setExcluded(UUID(), true)
        XCTAssertEqual(s.priority?.accountId, home, "another account leaves the tick alone")
        s.setExcluded(home, true)
        XCTAssertNil(s.priority)
        XCTAssertNil(makeSettings().priority)
    }

    func testResetToDefaultsKeepsExcluded() {
        let s = makeSettings()
        let id = UUID()
        s.setExcluded(id, true)
        s.resetToDefaults()
        XCTAssertEqual(s.excluded, [id])
    }

    // MARK: - Backed by a profile

    func testReadsInitialValuesFromProfile() throws {
        let store = makeStore()
        let profile = try store.add(name: "Pipeline", rawPath: "~/.claude-pipeline")
        let home = UUID(), other = UUID()
        let baseline = Date(timeIntervalSince1970: 1_800_000_000)
        store.updateAutoSwitch(profile.id) {
            $0.isEnabled = false
            $0.fiveHourThreshold = 70
            $0.sevenDayThreshold = 80
            $0.showWidgetToggle = false
            $0.priorityAccountId = home
            $0.priorityBaseline = baseline
            $0.excluded = [other]
        }

        let s = AutoSwitchSettings(profileStore: store, profileId: profile.id)

        XCTAssertFalse(s.isEnabled)
        XCTAssertEqual(s.thresholds, AutoSwitchThresholds(fiveHour: 70, sevenDay: 80))
        XCTAssertFalse(s.showWidgetToggle)
        XCTAssertEqual(s.priority, AutoSwitchPriority(accountId: home, baseline: baseline))
        XCTAssertEqual(s.excluded, [other])
    }

    func testWritesGoToItsProfileOnly() throws {
        let store = makeStore()
        let profile = try store.add(name: "Pipeline", rawPath: "~/.claude-pipeline")
        let s = AutoSwitchSettings(profileStore: store, profileId: profile.id)
        let id = UUID()

        s.fiveHourThreshold = 80
        s.setPriority(AutoSwitchPriority(accountId: id, baseline: nil))
        s.setExcluded(UUID(), true)

        XCTAssertEqual(store.profile(profile.id)?.autoSwitch.fiveHourThreshold, 80)
        XCTAssertEqual(store.profile(profile.id)?.autoSwitch.priorityAccountId, id)
        XCTAssertEqual(store.defaultProfile.autoSwitch, ProfileAutoSwitchSettings(),
                       "Default's settings are untouched")
        XCTAssertNil(defaults.object(forKey: AutoSwitchSettings.fiveHourKey), "legacy keys too")
        XCTAssertNil(defaults.string(forKey: AutoSwitchSettings.priorityIdKey))
        XCTAssertNil(defaults.stringArray(forKey: AutoSwitchSettings.excludedKey))
        XCTAssertEqual(makeSettings(profile.id).fiveHourThreshold, 80, "persisted in the profile list")
    }

    func testDefaultWriteAlsoUpdatesLegacyKey() {
        let s = makeSettings()
        s.fiveHourThreshold = 82
        s.isEnabled = false
        let id = UUID()
        s.setPriority(AutoSwitchPriority(accountId: id, baseline: nil))
        s.setExcluded(UUID(), true)

        XCTAssertEqual(defaults.integer(forKey: AutoSwitchSettings.fiveHourKey), 82)
        XCTAssertEqual(defaults.object(forKey: AutoSwitchSettings.enabledKey) as? Bool, false)
        XCTAssertEqual(defaults.string(forKey: AutoSwitchSettings.priorityIdKey), id.uuidString)
        XCTAssertEqual(defaults.stringArray(forKey: AutoSwitchSettings.excludedKey)?.count, 1)
    }

    /// A baseline never outlives its home account, in the profile or in the legacy keys.
    func testClearingThePriorityClearsItsBaselineToo() {
        let store = makeStore()
        let s = AutoSwitchSettings(profileStore: store, profileId: Profile.defaultId)
        let id = UUID()
        s.setPriority(AutoSwitchPriority(accountId: id, baseline: Date()))
        s.setPriority(nil)
        XCTAssertNil(store.defaultProfile.autoSwitch.priorityAccountId)
        XCTAssertNil(store.defaultProfile.autoSwitch.priorityBaseline)
        XCTAssertNil(defaults.object(forKey: AutoSwitchSettings.priorityBaselineKey))

        s.setPriority(AutoSwitchPriority(accountId: id, baseline: Date()))
        s.setExcluded(id, true)
        XCTAssertNil(store.defaultProfile.autoSwitch.priorityAccountId)
        XCTAssertNil(store.defaultProfile.autoSwitch.priorityBaseline)
        XCTAssertNil(defaults.object(forKey: AutoSwitchSettings.priorityBaselineKey))
    }

    func testPruneExcludedWritesToTheProfile() {
        let store = makeStore()
        let s = AutoSwitchSettings(profileStore: store, profileId: Profile.defaultId)
        let keep = UUID(), gone = UUID()
        s.setExcluded(keep, true)
        s.setExcluded(gone, true)
        s.pruneExcluded(keeping: [keep])
        XCTAssertEqual(s.excluded, [keep])
        XCTAssertEqual(store.defaultProfile.autoSwitch.excluded, [keep])
    }
}
