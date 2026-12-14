import Foundation

/// Auto switch settings of one profile. The defaults equal `AutoSwitchSettings.defaultFiveHour`
/// and `defaultSevenDay` (written as literals: that class is main-actor isolated).
/// Missing keys decode to the defaults, so a build that adds a field still reads older data.
struct ProfileAutoSwitchSettings: Codable, Equatable {
    var isEnabled = true
    var fiveHourThreshold = 95
    var sevenDayThreshold = 99
    var showWidgetToggle = true
    var priorityAccountId: UUID?
    var priorityBaseline: Date?
    var excluded: Set<UUID> = []

    init() {}

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        isEnabled = try c.decodeIfPresent(Bool.self, forKey: .isEnabled) ?? true
        fiveHourThreshold = try c.decodeIfPresent(Int.self, forKey: .fiveHourThreshold) ?? 95
        sevenDayThreshold = try c.decodeIfPresent(Int.self, forKey: .sevenDayThreshold) ?? 99
        showWidgetToggle = try c.decodeIfPresent(Bool.self, forKey: .showWidgetToggle) ?? true
        priorityAccountId = try c.decodeIfPresent(UUID.self, forKey: .priorityAccountId)
        priorityBaseline = try c.decodeIfPresent(Date.self, forKey: .priorityBaseline)
        excluded = try c.decodeIfPresent(Set<UUID>.self, forKey: .excluded) ?? []
    }
}

/// One Claude Code config directory plus the accounts the dashboard may put in it.
/// Rules: `contract/profiles.md`.
///
///     Profile.defaultId              // the always-present Default profile (configDir == nil)
///     profile.configDir              // "/Users/me/.claude-pipeline", canonical
struct Profile: Codable, Equatable, Identifiable {
    /// Fixed id of the Default profile (`~/.claude`, `CLAUDE_CONFIG_DIR` unset).
    static let defaultId = UUID(uuidString: "00000000-0000-0000-0000-00000000DEF0")!

    let id: UUID
    var name: String
    /// Canonical absolute path (see `ConfigDirectory.canonical`); nil is the Default profile.
    let configDir: String?
    var accountIds: [UUID]
    var autoSwitch: ProfileAutoSwitchSettings

    var isDefault: Bool { configDir == nil }
}
