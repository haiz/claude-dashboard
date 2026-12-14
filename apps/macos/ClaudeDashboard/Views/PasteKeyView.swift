import SwiftUI

/// Adds or repairs an account from a session key pasted by hand.
///
/// Separate from `SetupView` on purpose. The scan path treats "already added" as
/// a failure; here a match is the success case, because repairing the key on a
/// stored account is the main thing this screen is for.
struct PasteKeyView: View {
    @ObservedObject var viewModel: DashboardViewModel
    /// Ticked in "Add to profiles"; the wizard's selection, so both paths use one checklist.
    @Binding var profileIds: Set<UUID>
    let onClose: () -> Void

    @State private var key: String = ""
    @State private var isWorking = false
    @State private var outcome: ManualKeyOutcome?

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            Text("Paste a session key")
                .font(.headline)

            Text("Open claude.ai in your browser, copy the value of the `sessionKey` cookie, and paste it here. Use this when the app cannot read the cookie from the browser itself.")
                .font(.caption)
                .foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)

            SecureField("sessionKey", text: $key)
                .textFieldStyle(.roundedBorder)
                .disabled(isWorking)

            AddToProfilesChecklist(profiles: viewModel.profileStore.profiles, selection: $profileIds)

            if let outcome {
                Text(outcome.message)
                    .font(.caption)
                    .foregroundStyle(outcome.isFailure ? .red : .secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }

            HStack {
                Button(outcome?.holdsSheetOpen == true ? "Done" : "Cancel", action: onClose)
                    .keyboardShortcut(.cancelAction)
                    .disabled(isWorking)
                    .help(outcome?.holdsSheetOpen == true ? "Close this sheet" : "Close without adding the key")
                Spacer()
                Button(isWorking ? "Checking\u{2026}" : "Add") {
                    Task { await submit() }
                }
                .keyboardShortcut(.defaultAction)
                .disabled(isWorking || key.isEmpty)
                .help("Check the key with claude.ai and add its account")
            }
        }
        .padding(20)
        .frame(width: 420)
    }

    private func submit() async {
        isWorking = true
        let result = await viewModel.applyManualKey(key, toProfiles: profileIds)
        isWorking = false
        outcome = result
        guard !result.isFailure else { return }
        key = ""
        guard !result.holdsSheetOpen else { return }
        onClose()
    }
}
