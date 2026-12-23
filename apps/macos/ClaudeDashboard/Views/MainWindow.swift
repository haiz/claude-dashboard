import SwiftUI

/// The single main window: a System Settings-style sidebar and the selected pane.
/// The Setup sheet and the sidebar's Add Profile sheet hang off this view so any pane can open them.
///
///     MainWindow(viewModel: vm, showSetupOnAppear: vm.accountStore.accounts.isEmpty)
///         .environmentObject(updateViewModel)
struct MainWindow: View {
    @ObservedObject var viewModel: DashboardViewModel
    let showSetupOnAppear: Bool

    @StateObject private var pingLogViewModel: PingLogViewModel
    @StateObject private var switchLogViewModel: AutoSwitchLogViewModel
    @State private var showingSetup = false
    @State private var showingPasteKey = false
    /// Ticked in the paste sheet's "Add to profiles".
    @State private var pasteProfileIds: Set<UUID> = []
    @State private var addingProfile = false
    @State private var columnVisibility: NavigationSplitViewVisibility = .all

    init(viewModel: DashboardViewModel, showSetupOnAppear: Bool) {
        self.viewModel = viewModel
        self.showSetupOnAppear = showSetupOnAppear
        _pingLogViewModel = StateObject(wrappedValue: PingLogViewModel(
            store: viewModel.pingController.logStore,
            accountStore: viewModel.accountStore,
            onClear: { viewModel.pingController.clearLatest() }
        ))
        _switchLogViewModel = StateObject(wrappedValue: AutoSwitchLogViewModel(
            store: viewModel.autoSwitch.logStore,
            accountStore: viewModel.accountStore,
            profileStore: viewModel.profileStore))
    }

    var body: some View {
        NavigationSplitView(columnVisibility: $columnVisibility) {
            SidebarView(viewModel: viewModel,
                        onAddProfile: { addingProfile = true },
                        onAddAccount: { showingSetup = true })
        } detail: {
            pane
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
                // Lift the pane so its PaneHeader sits on the titlebar row, the way System
                // Settings does. Not `.ignoresSafeArea`: header buttons laid out that way got
                // no mouse clicks on that row, while a lifted pane's buttons do. With the
                // sidebar collapsed the traffic lights and sidebar toggle own that row.
                .padding(.top, columnVisibility == .detailOnly ? 0 : -36)
                // Card edges line up with the header buttons only without a scroller.
                .scrollIndicators(.never)
        }
        .frame(minWidth: 900, minHeight: 560)
        // Sheets get it too: each one is set below rather than trusting inheritance.
        .buttonStyle(HoverBorderedButtonStyle())
        .onAppear {
            if showSetupOnAppear { showingSetup = true }
            offerExistingFolders()
            openRequestedPasteKey()
        }
        .onChange(of: viewModel.pasteKeyRequested) { _ in openRequestedPasteKey() }
        .sheet(isPresented: $showingSetup) {
            SetupView(viewModel: viewModel, preselectedProfileId: wizardProfileId) {
                showingSetup = false
            }
            .buttonStyle(HoverBorderedButtonStyle())
        }
        .sheet(isPresented: $showingPasteKey) {
            PasteKeyView(viewModel: viewModel, profileIds: $pasteProfileIds) { showingPasteKey = false }
                .buttonStyle(HoverBorderedButtonStyle())
        }
        .sheet(isPresented: $addingProfile) {
            AddProfileSheet(store: viewModel.profileStore, onClose: { addingProfile = false })
                .buttonStyle(HoverBorderedButtonStyle())
        }
    }

    /// Re-sync of a pasted-key account asks for a new key. Checked on appear too: from the popover
    /// the request is made before this window exists. Cleared at once, so a window closed with the
    /// sheet up does not reopen it.
    private func openRequestedPasteKey() {
        guard viewModel.pasteKeyRequested else { return }
        viewModel.pasteKeyRequested = false
        pasteProfileIds = [wizardProfileId]
        showingPasteKey = true
    }

    /// The profile the Add Account wizard starts with ticked: the open profile pane's, else the selected one.
    private var wizardProfileId: UUID {
        if case .profile(let id) = viewModel.selection, viewModel.profileStore.profile(id) != nil { return id }
        return viewModel.profileStore.selectedId
    }

    /// First launch only: when `~/.claude-*` folders can be adopted, open
    /// Settings > Profiles, which lists them. The check is recorded even when nothing is found. Not under XCTest (it would scan the real home).
    private func offerExistingFolders() {
        let store = viewModel.profileStore
        guard !AppDefaults.isRunningTests(), !store.foldersOffered else { return }
        let found = ExistingFolderScanner(home: URL(fileURLWithPath: NSHomeDirectory()))
            .candidates(excluding: Set(store.profiles.compactMap(\.configDir)), declined: store.declinedFolders)
        if store.evaluateFolderOffer(hasCandidates: !found.isEmpty) {
            viewModel.selection = .settingsProfiles
        }
    }

    @ViewBuilder private var pane: some View {
        switch viewModel.selection {
        case .dashboard:
            DashboardPane(viewModel: viewModel, onAddAccount: { showingSetup = true })
        case .overview:
            OverviewChartView(viewModel: viewModel)
        case .account(let id):
            if let state = viewModel.accountStates.first(where: { $0.id == id }) {
                AccountPane(dashboardViewModel: viewModel, state: state)
                    .id(id)
            }
        case .profile(let id):
            ProfilePane(viewModel: viewModel, profileId: id)
                .id(id)
        case .pingLog:
            PingLogView(viewModel: pingLogViewModel)
        case .switchLog:
            AutoSwitchLogView(viewModel: switchLogViewModel)
        case .help:
            HelpView(focus: $viewModel.helpFocus)
        case .settingsProfiles:
            ProfilesSettingsPane(viewModel: viewModel, profileStore: viewModel.profileStore)
        case .settingsAccounts:
            AccountsSettingsPane(viewModel: viewModel, onAddAccount: { showingSetup = true })
        case .settingsGeneral:
            GeneralSettingsPane(viewModel: viewModel)
        }
    }
}
