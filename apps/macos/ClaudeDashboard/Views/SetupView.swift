import SwiftUI

struct DetectedAccount: Identifiable {
    var id: String { "\(browser.rawValue):\(browserProfilePath)" }
    let browser: Browser
    let orgId: String
    let accountUuid: String
    let browserProfilePath: String
    let browserProfileName: String
    let browserProfileGoogleEmail: String
    let sessionKey: String
    var accountName: String
    var email: String?
    var plan: AccountPlan?
    var isSelected: Bool = true
}

/// The Add Account wizard. `preselectedProfileId` is the profile ticked in "Add to profiles":
/// the profile pane it was opened from, else the selected profile.
///
///     SetupView(viewModel: vm, preselectedProfileId: vm.profileStore.selectedId) { showing = false }
struct SetupView: View {
    @ObservedObject var viewModel: DashboardViewModel
    var onDone: (() -> Void)?
    @Environment(\.dismiss) private var dismiss

    init(viewModel: DashboardViewModel, preselectedProfileId: UUID, onDone: (() -> Void)? = nil) {
        self.viewModel = viewModel
        self.onDone = onDone
        _profileIds = State(initialValue: [preselectedProfileId])
    }

    /// Ticked in "Add to profiles"; shared with the paste-a-key sheet.
    @State private var profileIds: Set<UUID>
    @State private var detectedAccounts: [DetectedAccount] = []
    @State private var isScanning = false
    @State private var scanError: String?
    @State private var selectedBrowser: Browser = .chrome
    @State private var installedBrowsers: [Browser] = []
    @State private var scanTask: Task<Void, Never>?
    /// Khi true: máy có 2+ browser và chưa có preference đã lưu, buộc người dùng
    /// chọn browser trước. Chưa scan (nên prompt Keychain chưa xuất hiện).
    @State private var awaitingBrowserChoice = false
    @State private var showingPasteKey = false

    private static let preferredBrowserKey = "preferredScanBrowser"

    var body: some View {
        VStack(spacing: 16) {
            Text("Setup — Sync from Browser")
                .font(.title2.bold())

            if awaitingBrowserChoice {
                browserChooserView
            } else {
                if !installedBrowsers.isEmpty {
                    Picker("Browser", selection: $selectedBrowser) {
                        ForEach(installedBrowsers, id: \.self) { browser in
                            Text(browser.displayName).tag(browser)
                        }
                    }
                    .pickerStyle(.menu)
                    .frame(maxWidth: 240)
                    .onChange(of: selectedBrowser) { newValue in
                        AppDefaults.shared.set(newValue.rawValue, forKey: Self.preferredBrowserKey)
                        scan()
                    }
                }

                if isScanning {
                    VStack(spacing: 8) {
                        ProgressView()
                        Text("Scanning \(selectedBrowser.displayName) Browser profiles and detecting accounts...")
                            .font(.caption)
                            .foregroundStyle(.secondary)
                    }
                } else if detectedAccounts.isEmpty {
                    noProfilesView
                } else {
                    accountList
                }
            }

            AddToProfilesChecklist(profiles: viewModel.profileStore.profiles, selection: $profileIds)

            // Outside the chooser branch on purpose: a user with two browsers and
            // no saved preference lands on the chooser, and this feature exists to
            // route around the cookie scan its buttons trigger.
            if !isScanning {
                Button("Paste a session key instead") { showingPasteKey = true }
                    .buttonStyle(.link)
                    .help("Add an account by pasting its claude.ai sessionKey cookie")
            }

            HStack {
                Button("Cancel") {
                    dismissSelf()
                }
                .keyboardShortcut(.cancelAction)
                .help("Close without adding accounts")

                Spacer()

                if !detectedAccounts.isEmpty {
                    Button("Add Selected") {
                        Task {
                            await addSelectedAccounts()
                            dismissSelf()
                        }
                    }
                    .keyboardShortcut(.defaultAction)
                    .disabled(detectedAccounts.filter(\.isSelected).isEmpty)
                    .help("Add the checked accounts to the dashboard")
                }
            }
        }
        .padding(24)
        .frame(width: 520, height: viewModel.profileStore.profiles.count > 1 ? 540 : 450)
        .onAppear {
            installedBrowsers = BrowserCookieService.installedBrowsers()

            if let saved = savedPreferredBrowser() {
                // Đã có browser đã nhớ và vẫn cài: quét luôn như trước.
                selectedBrowser = saved
                scan()
            } else if installedBrowsers.count == 1, let only = installedBrowsers.first {
                // Chỉ một browser: không cần hỏi, quét luôn.
                selectedBrowser = only
                scan()
            } else if installedBrowsers.count >= 2 {
                // Nhiều browser và chưa có preference: buộc người dùng chọn trước.
                // Chưa scan() để prompt truy cập cookies chỉ hiện sau khi đã chọn.
                awaitingBrowserChoice = true
            } else {
                // Không có browser được hỗ trợ: scan() để hiển thị thông báo phù hợp.
                scan()
            }
        }
        .sheet(isPresented: $showingPasteKey) {
            PasteKeyView(viewModel: viewModel, profileIds: $profileIds) { showingPasteKey = false }
                .buttonStyle(HoverBorderedButtonStyle())
        }
    }

    private func dismissSelf() {
        onDone?()
        dismiss()
    }

    /// Browser đã nhớ từ lần trước, nếu hợp lệ và vẫn còn cài. nil nếu chưa từng chọn.
    private func savedPreferredBrowser() -> Browser? {
        guard let raw = AppDefaults.shared.string(forKey: Self.preferredBrowserKey),
              let saved = Browser(rawValue: raw),
              installedBrowsers.contains(saved) else { return nil }
        return saved
    }

    /// Người dùng chọn browser từ màn chooser: nhớ lựa chọn rồi bắt đầu quét.
    private func chooseBrowser(_ browser: Browser) {
        AppDefaults.shared.set(browser.rawValue, forKey: Self.preferredBrowserKey)
        awaitingBrowserChoice = false
        // Gán selectedBrowser có thể kích hoạt Picker.onChange gọi scan() thêm một lần;
        // scanTask?.cancel() trong scan() đã xử lý trường hợp trùng này.
        selectedBrowser = browser
        scan()
    }

    private var browserChooserView: some View {
        VStack(spacing: 12) {
            Text("Choose the browser where you're signed in to Claude")
                .font(.headline)
                .multilineTextAlignment(.center)

            Text("We'll only read cookies from the browser you pick.")
                .font(.caption)
                .foregroundStyle(.secondary)
                .multilineTextAlignment(.center)

            VStack(spacing: 8) {
                ForEach(installedBrowsers, id: \.self) { browser in
                    Button {
                        chooseBrowser(browser)
                    } label: {
                        HStack(spacing: 10) {
                            Image(systemName: "globe")
                                .foregroundStyle(.secondary)
                            Text(browser.displayName)
                                .font(.body)
                            Spacer()
                            Image(systemName: "chevron.right")
                                .font(.caption)
                                .foregroundStyle(.tertiary)
                        }
                        .frame(maxWidth: .infinity)
                    }
                    .buttonStyle(HoverableButtonStyle(prominent: true, horizontalPadding: 14, verticalPadding: 10, cornerRadius: 8))
                    .help("Scan \(browser.displayName) Browser profiles for Claude sessions")
                }
            }
            .frame(maxWidth: 320)
            .padding(.top, 4)
        }
        .frame(maxWidth: .infinity)
    }

    private var noProfilesView: some View {
        VStack(spacing: 8) {
            Image(systemName: "exclamationmark.triangle")
                .font(.largeTitle)
                .foregroundStyle(.orange)

            Text(scanError ?? (installedBrowsers.isEmpty
                ? "No supported browser found (Chrome, Chrome Dev, Arc, Brave, Edge)."
                : "No \(selectedBrowser.displayName) Browser profiles found with active Claude sessions."))
                .multilineTextAlignment(.center)
                .foregroundStyle(.secondary)

            Button("Retry Scan") { scan() }
                .help("Scan the Browser profiles again")
                .padding(.top, 8)
        }
    }

    private var accountList: some View {
        List {
            ForEach($detectedAccounts) { $account in
                HStack {
                    Toggle(isOn: $account.isSelected) {
                        VStack(alignment: .leading, spacing: 2) {
                            HStack(spacing: 6) {
                                Text(account.email ?? account.accountName)
                                    .font(.body.bold())
                                if let plan = account.plan {
                                    Text(plan.rawValue)
                                        .font(.caption2)
                                        .padding(.horizontal, 6)
                                        .padding(.vertical, 2)
                                        .background(plan.badgeColor.opacity(0.15))
                                        .clipShape(Capsule())
                                }
                            }
                            let browserLabel = account.browser.displayName
                            let browserEmail = account.browserProfileGoogleEmail
                            Text("\(browserLabel): \(browserEmail.isEmpty ? account.browserProfilePath : browserEmail)")
                                .font(.caption)
                                .foregroundStyle(.tertiary)
                        }
                    }
                }
                .padding(.vertical, 4)
            }
        }
    }

    private func scan() {
        // Hủy scan đang chạy (vd user đổi picker, hoặc onAppear gán browser != .chrome
        // làm onChange kích hoạt thêm một lần) — tránh hai Task ghi đè state lẫn nhau.
        scanTask?.cancel()
        isScanning = true
        scanError = nil

        scanTask = Task {
            let browser = selectedBrowser
            let results = await Task.detached {
                BrowserCookieService.profilesWithClaudeSessions(browser: browser)
            }.value

            if Task.isCancelled { return }

            if results.isEmpty {
                let blocked = await Task.detached {
                    BrowserCookieService.dataAccessBlocked(browser: browser)
                }.value
                await MainActor.run {
                    self.detectedAccounts = []
                    self.isScanning = false
                    self.scanError = blocked
                        ? "macOS blocked ClaudeDashboard from reading \(browser.displayName)'s data. In System Settings > Privacy & Security > Files & Folders, turn on \(browser.displayName) under ClaudeDashboard, then scan again."
                        : "No \(selectedBrowser.displayName) Browser profiles found with active Claude sessions. Make sure you're logged into claude.ai in \(selectedBrowser.displayName)."
                }
                return
            }

            let apiService = UsageAPIService()
            var accounts: [DetectedAccount] = []
            var skipped: [ScanOutcome] = []

            for item in results {
                let profileLabel = item.profile.path

                guard let sessionKey = item.cookies.sessionKey else {
                    skipped.append(.unreachable(profile: profileLabel))
                    continue
                }

                // Identity comes from /api/account: the account's own uuid and
                // email, not guessed from an org name. A rejected key is a
                // profile that is signed out; anything else did not complete.
                let info: AccountInfo
                do {
                    info = try await apiService.fetchAccount(sessionKey: sessionKey)
                } catch UsageAPIError.authExpired {
                    skipped.append(.sessionRejected(profile: profileLabel))
                    continue
                } catch {
                    skipped.append(.unreachable(profile: profileLabel))
                    continue
                }

                let email = info.email

                // The org to poll usage from. Never an identity — colleagues
                // share one. See contract/cases/org-selection.json.
                guard let orgId = AccountIdentity.resolveOrgId(
                    lastActiveOrg: item.cookies.orgId, memberships: info.memberships) else {
                    skipped.append(.noChatOrg(profile: profileLabel))
                    continue
                }

                let accountName = email ?? item.profile.displayName

                // Account identity = the Claude account's own uuid. Two members
                // of one organisation are two accounts; two Claude accounts in
                // one browser profile are also two accounts.
                // See contract/cases/dedupe.json.
                let alreadyStored = AccountIdentity.isDuplicate(
                    candidateUuid: info.uuid,
                    candidateEmail: email,
                    against: viewModel.accountStore.accounts.map(StoredIdentity.init)
                )
                if alreadyStored {
                    skipped.append(.alreadyAdded(
                        profile: profileLabel, account: email ?? accountName))
                    continue
                }

                // Plan tier from org capabilities (the usage endpoint has no
                // reliable plan signal).
                let plan = (try? await apiService.fetchOrganizations(sessionKey: sessionKey))?
                    .first(where: { $0.uuid == orgId })?.planHint

                accounts.append(DetectedAccount(
                    browser: item.profile.browser,
                    orgId: orgId,
                    accountUuid: info.uuid,
                    browserProfilePath: item.profile.path,
                    browserProfileName: item.profile.displayName,
                    browserProfileGoogleEmail: item.profile.googleEmail,
                    sessionKey: sessionKey,
                    accountName: accountName,
                    email: email,
                    plan: plan,
                    isSelected: true
                ))
            }

            if Task.isCancelled { return }

            await MainActor.run {
                self.detectedAccounts = accounts
                self.isScanning = false
                self.scanError = ScanSummary.message(
                    offered: accounts.count, skipped: skipped)
            }
        }
    }

    private func addSelectedAccounts() async {
        var newAccounts: [Account] = []
        for detected in detectedAccounts where detected.isSelected {
            // Belt-and-suspenders: scan() already skips duplicates, but in case
            // the store changed between scan and add (or for safety), re-check here.
            let dup = AccountIdentity.isDuplicate(
                candidateUuid: detected.accountUuid,
                candidateEmail: detected.email,
                against: (viewModel.accountStore.accounts + newAccounts).map(StoredIdentity.init)
            )
            if dup { continue }

            let displayName = detected.email ?? detected.accountName
            let browserLabel = detected.browserProfileGoogleEmail.isEmpty ? detected.browserProfileName : detected.browserProfileGoogleEmail
            let encryptedSession = CryptoService.encrypt(detected.sessionKey) ?? detected.sessionKey

            let account = Account(
                id: UUID(),
                name: displayName,
                email: detected.email,
                browserProfilePath: detected.browserProfilePath,
                browserProfileName: browserLabel,
                orgId: detected.orgId,
                accountUuid: detected.accountUuid,
                sessionKey: encryptedSession,
                browser: detected.browser,
                plan: detected.plan ?? .pro,
                lastSynced: Date(),
                status: .active,
                source: .browser
            )

            newAccounts.append(account)
        }

        // One call: the accounts and their profiles are written in the same main-actor turn.
        viewModel.addAccounts(newAccounts, toProfiles: profileIds)

        // Auto-refresh after adding
        Task {
            await viewModel.refreshAll()
        }
    }
}
