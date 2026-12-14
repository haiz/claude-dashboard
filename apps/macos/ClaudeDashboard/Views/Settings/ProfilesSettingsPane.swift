import SwiftUI

/// Settings > Profiles: the profile list (select the one the menu bar follows, rename inline,
/// delete with confirmation, never the Default), Add Profile, and the `~/.claude-*` folders
/// found on disk that can be adopted as profiles.
///
///     ProfilesSettingsPane(viewModel: vm, profileStore: vm.profileStore)
struct ProfilesSettingsPane: View {
    @ObservedObject var viewModel: DashboardViewModel
    @ObservedObject var profileStore: ProfileStore

    @State private var adding = false
    @State private var renamingId: UUID?
    @State private var renameText = ""
    @State private var deleting: Profile?
    @State private var candidates: [(path: String, declined: Bool)] = []
    @State private var importError: String?
    @State private var importing: Set<String> = []

    private let home = NSHomeDirectory()

    var body: some View {
        VStack(spacing: 0) {
            PaneHeader(title: "Profiles") {
                Button("Add Profile\u{2026}") { adding = true }
                    .help("Add a Claude Code config folder as a profile")
            }
            Form {
                Section {
                    ForEach(profileStore.profiles) { profileRow($0) }
                } footer: {
                    Text("A profile is one Claude Code config folder (CLAUDE_CONFIG_DIR) with its own login and Auto Switch. The starred profile is the one the menu bar shows. Deleting a profile keeps its folder and its Claude Code login.")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }
                if !candidates.isEmpty {
                    Section {
                        ForEach(candidates, id: \.path) { candidateRow($0.path, declined: $0.declined) }
                        if let importError {
                            Text(importError).font(.caption).foregroundStyle(.red)
                        }
                    } header: {
                        Text("Find existing folders")
                    } footer: {
                        Text("These folders already hold a Claude Code login. Adding one only reads it; nothing is changed or copied.")
                            .font(.caption)
                            .foregroundStyle(.secondary)
                    }
                }
            }
            .formStyle(.grouped)
        }
        .onAppear(perform: refreshCandidates)
        .onReceive(profileStore.$profiles) { _ in refreshCandidates() }
        .sheet(isPresented: $adding) {
            AddProfileSheet(store: profileStore, onClose: { adding = false })
                .buttonStyle(HoverBorderedButtonStyle())
        }
        .confirmationDialog(
            "Delete the profile \"\(deleting?.name ?? "")\"?",
            isPresented: Binding(get: { deleting != nil }, set: { if !$0 { deleting = nil } }),
            presenting: deleting
        ) { profile in
            Button("Delete Profile", role: .destructive) {
                try? viewModel.profileCoordinator.deleteProfile(profile.id)
            }
        } message: { profile in
            Text("The folder \(display(profile.configDir)) and its Claude Code login are kept. Only the dashboard's copies of the logins are removed.")
        }
    }

    // MARK: - Rows

    private func profileRow(_ profile: Profile) -> some View {
        HStack(spacing: 10) {
            VStack(alignment: .leading, spacing: 2) {
                if renamingId == profile.id {
                    TextField("Name", text: $renameText)
                        .textFieldStyle(.roundedBorder)
                        .onSubmit { commitRename(profile) }
                } else {
                    HStack(spacing: 6) {
                        Text(profile.name)
                        if profile.isDefault {
                            Text("Default")
                                .font(.caption)
                                .padding(.horizontal, 6)
                                .padding(.vertical, 2)
                                .background(.secondary.opacity(0.15))
                                .clipShape(Capsule())
                        }
                    }
                }
                Text(display(profile.configDir))
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
                    .truncationMode(.middle)
            }
            Spacer()
            if profile.id == profileStore.selectedId {
                Image(systemName: "star.fill")
                    .foregroundStyle(.yellow)
                    .help("Selected profile: its usage is shown in the menu bar")
                    .accessibilityLabel("Selected profile")
            } else {
                Button {
                    profileStore.select(profile.id)
                } label: {
                    Label("Select", systemImage: "star")
                }
                .help("Show this profile's usage in the menu bar")
            }
            if renamingId == profile.id {
                Button("Done") { commitRename(profile) }
                    .help("Save the new name")
            } else {
                Button("Rename") { renamingId = profile.id; renameText = profile.name }
                    .help("Rename this profile")
            }
            Button {
                deleting = profile
            } label: {
                Image(systemName: "trash")
            }
            .buttonStyle(HoverableButtonStyle(horizontalPadding: 6, verticalPadding: 4))
            .foregroundStyle(profile.isDefault ? Color.secondary : Color.red)
            .disabled(profile.isDefault)
            .help(profile.isDefault ? "The Default profile cannot be deleted" : "Delete this profile")
        }
        .padding(.vertical, 2)
    }

    /// A declined folder is listed dimmed, without "Not now": declining stops only the
    /// automatic offer.
    private func candidateRow(_ path: String, declined: Bool) -> some View {
        HStack {
            VStack(alignment: .leading, spacing: 2) {
                Text(ExistingFolderScanner.profileName(forFolder: path))
                Text(display(path)).font(.caption).foregroundStyle(.secondary)
            }
            .opacity(declined ? 0.6 : 1)
            Spacer()
            if !declined {
                Button("Not now") {
                    profileStore.decline(folder: path)
                    refreshCandidates()
                }
                .help("Stop offering this folder automatically; it stays listed here")
            }
            Button("Add") { importFolder(path) }
                .disabled(importing.contains(path))
                .help("Add this folder as a profile")
        }
    }

    // MARK: - Actions

    private func commitRename(_ profile: Profile) {
        // An empty name is refused by the store; the old name stays.
        try? profileStore.rename(profile.id, to: renameText)
        renamingId = nil
    }

    private func importFolder(_ path: String) {
        importing.insert(path)
        importError = nil
        Task {
            do {
                try await viewModel.profileCoordinator.importFolder(path)
            } catch {
                importError = "Could not add \(display(path))."
            }
            importing.remove(path)
            refreshCandidates()
        }
    }

    private func refreshCandidates() {
        let known = Set(profileStore.profiles.compactMap(\.configDir))
        candidates = ExistingFolderScanner(home: URL(fileURLWithPath: home))
            .settingsCandidates(excluding: known, declined: profileStore.declinedFolders)
    }

    /// `~/.claude` for Default; other paths with the home folder shortened to `~`.
    private func display(_ configDir: String?) -> String {
        guard let configDir else { return "~/.claude" }
        return configDir.hasPrefix(home + "/") ? "~" + configDir.dropFirst(home.count) : configDir
    }
}
