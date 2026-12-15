import Foundation

/// One profile's live Claude Code state: its switcher (the profile's Keychain slot,
/// `.claude.json` and vault copies), its auto switch controller, and what the last refresh
/// found. `ProfileCoordinator` builds one per profile and drops it when the profile goes.
///
///     await runtime.refresh(members: accounts.filter { profile.accountIds.contains($0.id) })
///     runtime.availability[account.id]   // .ready, .active, ...
///     runtime.folderMissing              // "Folder not found": no capture, no Switch
@MainActor
final class ProfileRuntime: ObservableObject {
    let profileId: UUID
    /// Nil under XCTest unless a test injects one, as for the Default switcher.
    let switcher: ClaudeCodeSwitcher?
    let autoSwitch: AutoSwitchController
    /// The email the profile's `.claude.json` names; nil when the folder is missing.
    @Published private(set) var activeEmail: String?
    /// Member accounts only; empty while the folder is missing or there is no switcher.
    @Published private(set) var availability: [UUID: SwitchAvailability] = [:]
    /// Member accounts' vault login deadlines (`refreshTokenExpiresAt`), for the expiry warning.
    @Published private(set) var loginDeadlines: [UUID: Date] = [:]
    /// The profile's folder does not exist: capture and Switch are off for it.
    @Published private(set) var folderMissing = false
    /// The expected Keychain entry is missing but the one for `<path>/` exists: Claude Code
    /// was started with a trailing slash in `CLAUDE_CONFIG_DIR`.
    @Published private(set) var slashVariantWarning = false
    /// The profile the folder's login was copied from (same refresh token in that profile's
    /// vault copy); the capture was not saved.
    @Published private(set) var copiedChainFrom: UUID?
    /// A switch (manual or auto) runs in this profile; a second one waits its turn by not
    /// starting. Set through `beginSwitch` / `endSwitch`.
    @Published private(set) var isSwitching = false

    private let configDir: String?
    private let projectsURL: URL
    private let detector: ClaudeCodeAccountDetector
    private let keychain: KeychainStoring?
    private let keychainAccount: String
    private let chains: ProfileChainIndex?
    private let now: () -> Date

    /// `keychainAccount` is the login user name Claude Code keys its entry by (`NSUserName()`);
    /// `keychain` nil (under XCTest) turns off the slash and copied-chain checks.
    init(profile: Profile, home: URL, switcher: ClaudeCodeSwitcher?, autoSwitch: AutoSwitchController,
         detector: ClaudeCodeAccountDetector, keychain: KeychainStoring?, keychainAccount: String,
         chains: ProfileChainIndex?, now: @escaping () -> Date) {
        self.profileId = profile.id
        self.configDir = profile.configDir
        self.projectsURL = ConfigDirectory.projectsURL(for: profile.configDir, home: home)
        self.switcher = switcher
        self.autoSwitch = autoSwitch
        self.detector = detector
        self.keychain = keychain
        self.keychainAccount = keychainAccount
        self.chains = chains
        self.now = now
    }

    /// A Claude Code session wrote a transcript in this profile within the last 30 minutes.
    /// The folder walk runs off the main actor (`~/.claude/projects` can hold many folders).
    func inUse() async -> Bool {
        let url = projectsURL, at = now()
        return await Task.detached { ProfileActivityProbe().isInUse(projectsURL: url, now: at) }.value
    }

    /// Claims the profile for one switch; false while another runs. Pair with `endSwitch`.
    ///
    ///     guard runtime.beginSwitch() else { return false }
    ///     defer { runtime.endSwitch() }
    func beginSwitch() -> Bool {
        guard !isSwitching else { return false }
        isSwitching = true
        return true
    }

    func endSwitch() {
        isSwitching = false
    }

    /// `refreshActiveEmail` with the file read off the main actor.
    func reloadActiveEmail() async {
        let configDir = configDir, detector = detector
        let email = await Task.detached { Self.isMissing(configDir) ? nil : detector.activeEmail() }.value
        if activeEmail != email { activeEmail = email }
    }

    /// Re-reads only the active email (one file read), for a decision that must not rely on
    /// the last refresh.
    func refreshActiveEmail() {
        let missing = Self.isMissing(configDir)
        activeEmail = missing ? nil : detector.activeEmail()
    }

    /// Captures the active login (only for `members`), then recomputes availability and the
    /// warnings. Off the main actor: each Keychain step spawns `security`. Never throws.
    func refresh(members: [Account]) async {
        let look = Look(profileId: profileId, configDir: configDir, switcher: switcher, detector: detector,
                        keychain: keychain, keychainAccount: keychainAccount, chains: chains)
        let found = await Task.detached { look.run(members: members) }.value
        if activeEmail != found.activeEmail { activeEmail = found.activeEmail }
        if availability != found.availability { availability = found.availability }
        if loginDeadlines != found.loginDeadlines { loginDeadlines = found.loginDeadlines }
        if folderMissing != found.folderMissing { folderMissing = found.folderMissing }
        if slashVariantWarning != found.slashVariantWarning { slashVariantWarning = found.slashVariantWarning }
        if copiedChainFrom != found.copiedChainFrom { copiedChainFrom = found.copiedChainFrom }
    }

    nonisolated private static func isMissing(_ configDir: String?) -> Bool {
        guard let configDir else { return false }
        var isDirectory: ObjCBool = false
        return !FileManager.default.fileExists(atPath: configDir, isDirectory: &isDirectory) || !isDirectory.boolValue
    }

    private struct Found {
        var activeEmail: String?
        var availability: [UUID: SwitchAvailability] = [:]
        var loginDeadlines: [UUID: Date] = [:]
        var folderMissing = false
        var slashVariantWarning = false
        var copiedChainFrom: UUID?
    }

    /// The refresh's file and Keychain work, run off the main actor.
    private struct Look {
        let profileId: UUID
        let configDir: String?
        let switcher: ClaudeCodeSwitcher?
        let detector: ClaudeCodeAccountDetector
        let keychain: KeychainStoring?
        let keychainAccount: String
        let chains: ProfileChainIndex?

        func run(members: [Account]) -> Found {
            var found = Found()
            found.slashVariantWarning = hasSlashVariantOnly()
            guard !ProfileRuntime.isMissing(configDir) else {
                found.folderMissing = true
                return found
            }
            found.activeEmail = detector.activeEmail()
            guard let switcher else { return found }
            do {
                if case .copiedChain(let accountId) = try switcher.capture(accounts: members) {
                    found.copiedChainFrom = copiedFrom(accountId)
                }
            } catch {
                print("[ClaudeCodeSwitcher] capture failed for profile \(profileId): \(error)")
            }
            (found.availability, found.loginDeadlines) = switcher.switchState(for: members)
            return found
        }

        private func hasSlashVariantOnly() -> Bool {
            guard let configDir, let keychain else { return false }
            let expected = ConfigDirectory.keychainService(for: configDir)
            let variant = ConfigDirectory.keychainService(for: configDir + "/")
            guard (try? keychain.read(service: expected, account: keychainAccount)) == nil else { return false }
            return (try? keychain.read(service: variant, account: keychainAccount)) != nil
        }

        /// The other profile whose vault copy of `accountId` holds the slot's refresh token.
        private func copiedFrom(_ accountId: UUID) -> UUID? {
            guard let keychain, let chains else { return nil }
            let slot = KeychainClaudeCodeSlot(keychain: keychain, account: keychainAccount,
                                              service: ConfigDirectory.keychainService(for: configDir))
            guard let oauth = try? slot.readOAuth() else { return nil }
            return chains.owner(of: accountId, refreshToken: oauth.refreshToken, excluding: profileId)
        }
    }
}
