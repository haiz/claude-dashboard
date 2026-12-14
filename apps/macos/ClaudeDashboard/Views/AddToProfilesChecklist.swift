import SwiftUI

/// "Add to profiles": one toggle per Claude Code profile, for the Add Account wizard and the
/// paste-a-key sheet. Hidden while Default is the only profile, since there is nothing to choose.
/// Nothing ticked is allowed: the accounts then join Default (`DashboardViewModel.addAccounts`).
///
///     AddToProfilesChecklist(profiles: viewModel.profileStore.profiles, selection: $profileIds)
struct AddToProfilesChecklist: View {
    let profiles: [Profile]
    @Binding var selection: Set<UUID>

    var body: some View {
        if profiles.count > 1 {
            VStack(alignment: .leading, spacing: 4) {
                Text("Add to profiles")
                    .font(.subheadline.bold())
                ScrollView {
                    VStack(alignment: .leading, spacing: 2) {
                        ForEach(profiles) { profile in
                            Toggle(profile.name, isOn: binding(for: profile.id))
                                .toggleStyle(.checkbox)
                        }
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                }
                .frame(maxHeight: 72)
                Text("With none ticked, new accounts join Default.")
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
    }

    private func binding(for id: UUID) -> Binding<Bool> {
        Binding(
            get: { selection.contains(id) },
            set: { isOn in
                if isOn { selection.insert(id) } else { selection.remove(id) }
            })
    }
}
