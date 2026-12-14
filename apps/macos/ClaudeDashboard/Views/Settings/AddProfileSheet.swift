import SwiftUI
import AppKit

/// Why the Add Profile sheet could not save.
enum AddProfileFormError: Error, Equatable {
    case store(ProfileStoreError)
    case cannotCreateFolder

    /// Inline text under the fields.
    var message: String {
        switch self {
        case .store(.duplicatePath): return "A profile already uses this folder."
        case .store(.reservedPath): return "~/.claude is the Default profile."
        case .store(.invalidPath): return "Enter a folder path."
        case .store(.emptyName): return "Enter a name."
        case .store(.cannotDeleteDefault): return "The Default profile cannot be deleted."
        case .cannotCreateFolder: return "The folder could not be created."
        }
    }
}

/// State and rules of the Add Profile sheet. The folder follows the name (`suggestedPath`)
/// until the user types or browses a folder of their own.
///
///     var form = AddProfileForm()
///     form.nameChanged("Pipeline", home: NSHomeDirectory())   // path: ~/.claude-pipeline
///     form.pathChanged("/Volumes/work/claude")                // path stays put from now on
///     let profile = try form.save(store: store, home: NSHomeDirectory(), fileManager: .default).get()
@MainActor
struct AddProfileForm {
    var name = ""
    var path = ""
    private(set) var pathEdited = false

    mutating func nameChanged(_ newName: String, home: String) {
        name = newName
        guard !pathEdited else { return }
        path = ConfigDirectory.slug(newName).isEmpty
            ? "" : ConfigDirectory.suggestedPath(forName: newName, home: home)
    }

    /// An emptied field goes back to following the name.
    mutating func pathChanged(_ newPath: String) {
        path = newPath
        pathEdited = !newPath.isEmpty
    }

    func validate(store: ProfileStore) -> ProfileStoreError? {
        store.validate(name: name, rawPath: path)
    }

    /// Validates, creates the folder when it is missing, then adds the profile. Nothing is
    /// created when validation fails; an existing folder and its contents are left alone.
    func save(store: ProfileStore, home: String, fileManager: FileManager) -> Result<Profile, AddProfileFormError> {
        if let error = validate(store: store) { return .failure(.store(error)) }
        guard let folder = ConfigDirectory.canonical(path, home: home) else {
            return .failure(.store(.invalidPath))
        }
        do {
            try fileManager.createDirectory(atPath: folder, withIntermediateDirectories: true)
        } catch {
            return .failure(.cannotCreateFolder)
        }
        do {
            return .success(try store.add(name: name, rawPath: path))
        } catch let error as ProfileStoreError {
            return .failure(.store(error))
        } catch {
            return .failure(.cannotCreateFolder)
        }
    }
}

/// Sheet over Settings > Profiles: name, folder (with Browse), Save.
///
///     .sheet(isPresented: $adding) { AddProfileSheet(store: store, onClose: { adding = false }) }
struct AddProfileSheet: View {
    @ObservedObject var store: ProfileStore
    let onClose: () -> Void

    @State private var form = AddProfileForm()
    @State private var error: AddProfileFormError?
    private let home = NSHomeDirectory()

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text("Add Profile").font(.title3.bold())
            Form {
                TextField("Name", text: Binding(
                    get: { form.name },
                    set: { form.nameChanged($0, home: home); error = nil }))
                LabeledContent("Folder") {
                    HStack {
                        TextField("Folder", text: Binding(
                            get: { form.path },
                            set: { form.pathChanged($0); error = nil }), prompt: Text("~/.claude-name"))
                            .labelsHidden()
                        Button("Browse\u{2026}", action: browse)
                            .help("Choose a folder for this profile's Claude Code settings")
                    }
                }
            }
            .formStyle(.columns)
            Text("Claude Code keeps this profile's login and settings in the folder. It is created when missing and never deleted by this app.")
                .font(.caption)
                .foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
            if let error {
                Text(error.message).font(.caption).foregroundStyle(.red)
            }
            HStack {
                Spacer()
                Button("Cancel", action: onClose)
                    .keyboardShortcut(.cancelAction)
                Button("Save", action: save)
                    .keyboardShortcut(.defaultAction)
                    .help("Create the profile")
            }
        }
        .padding(20)
        .frame(width: 460)
    }

    private func browse() {
        let panel = NSOpenPanel()
        panel.canChooseDirectories = true
        panel.canChooseFiles = false
        panel.canCreateDirectories = true
        panel.allowsMultipleSelection = false
        panel.directoryURL = URL(fileURLWithPath: home)
        panel.showsHiddenFiles = true
        if panel.runModal() == .OK, let url = panel.url {
            form.pathChanged(url.path)
            error = nil
        }
    }

    private func save() {
        switch form.save(store: store, home: home, fileManager: .default) {
        case .success: onClose()
        case .failure(let failure): error = failure
        }
    }
}
