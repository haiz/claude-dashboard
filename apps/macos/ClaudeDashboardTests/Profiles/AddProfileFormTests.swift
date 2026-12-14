import XCTest
@testable import ClaudeDashboard

@MainActor
final class AddProfileFormTests: XCTestCase {

    private let home = "/Users/test"
    private var suite: String!
    private var defaults: UserDefaults!
    private var tempHome: URL!

    override func setUp() {
        super.setUp()
        suite = StoreFixture.makeSuiteName()
        defaults = UserDefaults(suiteName: suite)!
        tempHome = FileManager.default.temporaryDirectory
            .appendingPathComponent("AddProfileFormTests-\(UUID().uuidString)")
        try? FileManager.default.createDirectory(at: tempHome, withIntermediateDirectories: true)
    }

    override func tearDown() {
        StoreFixture.destroy(suite: suite)
        try? FileManager.default.removeItem(at: tempHome)
        super.tearDown()
    }

    private func makeStore(home: String? = nil) -> ProfileStore {
        ProfileStore(defaults: defaults, home: home ?? self.home)
    }

    func testNameFillsSuggestedPath() {
        var form = AddProfileForm()
        form.nameChanged("Pipeline", home: home)

        XCTAssertEqual(form.name, "Pipeline")
        XCTAssertEqual(form.path, "/Users/test/.claude-pipeline")
        XCTAssertFalse(form.pathEdited)
    }

    func testPathKeepsFollowingNameUntilEdited() {
        var form = AddProfileForm()
        form.nameChanged("Pipe", home: home)
        form.nameChanged("Pipeline", home: home)
        XCTAssertEqual(form.path, "/Users/test/.claude-pipeline")

        form.pathChanged("/Users/test/work-dir")
        form.nameChanged("Other", home: home)

        XCTAssertTrue(form.pathEdited)
        XCTAssertEqual(form.path, "/Users/test/work-dir")
    }

    func testClearingPathMakesItFollowTheNameAgain() {
        var form = AddProfileForm()
        form.pathChanged("/Users/test/work-dir")
        form.pathChanged("")
        form.nameChanged("Pipeline", home: home)

        XCTAssertEqual(form.path, "/Users/test/.claude-pipeline")
    }

    func testNameWithNoSlugLeavesPathEmpty() {
        var form = AddProfileForm()
        form.nameChanged("!!!", home: home)

        XCTAssertEqual(form.path, "")
    }

    func testValidateReportsEachStoreError() throws {
        let store = makeStore()
        _ = try store.add(name: "Taken", rawPath: "/Users/test/.claude-taken")

        func validate(_ name: String, _ path: String) -> ProfileStoreError? {
            var form = AddProfileForm()
            form.name = name
            form.path = path
            return form.validate(store: store)
        }
        XCTAssertNil(validate("New", "/Users/test/.claude-new"))
        XCTAssertEqual(validate("New", "/Users/test/.claude-taken/"), .duplicatePath)
        XCTAssertEqual(validate("New", "~/.claude"), .reservedPath)
        XCTAssertEqual(validate("New", ""), .invalidPath)
        XCTAssertEqual(validate("New", "relative/dir"), .invalidPath)
        XCTAssertEqual(validate("  ", "/Users/test/.claude-new"), .emptyName)
    }

    func testErrorMessages() {
        XCTAssertEqual(AddProfileFormError.store(.duplicatePath).message, "A profile already uses this folder.")
        XCTAssertEqual(AddProfileFormError.store(.reservedPath).message, "~/.claude is the Default profile.")
        XCTAssertEqual(AddProfileFormError.store(.invalidPath).message, "Enter a folder path.")
        XCTAssertEqual(AddProfileFormError.store(.emptyName).message, "Enter a name.")
    }

    func testSaveCreatesMissingFolderAndAddsProfile() throws {
        let store = makeStore(home: tempHome.path)
        var form = AddProfileForm()
        form.nameChanged("Plan Check", home: tempHome.path)
        let folder = tempHome.appendingPathComponent(".claude-plan-check").path
        XCTAssertFalse(FileManager.default.fileExists(atPath: folder))

        let profile = try form.save(store: store, home: tempHome.path, fileManager: .default).get()

        var isDirectory: ObjCBool = false
        XCTAssertTrue(FileManager.default.fileExists(atPath: folder, isDirectory: &isDirectory))
        XCTAssertTrue(isDirectory.boolValue)
        XCTAssertEqual(profile.configDir, folder)
        XCTAssertEqual(store.profiles.map(\.name), ["Default", "Plan Check"])
    }

    func testSaveExpandsTildeWhenCreatingFolder() throws {
        let store = makeStore(home: tempHome.path)
        var form = AddProfileForm()
        form.name = "Tilde"
        form.pathChanged("~/.claude-tilde")

        _ = try form.save(store: store, home: tempHome.path, fileManager: .default).get()

        XCTAssertTrue(FileManager.default.fileExists(atPath: tempHome.path + "/.claude-tilde"))
    }

    func testSaveRejectedLeavesNoFolderBehind() {
        let store = makeStore(home: tempHome.path)
        var form = AddProfileForm()
        form.name = ""
        form.pathChanged(tempHome.path + "/.claude-nothing")

        let result = form.save(store: store, home: tempHome.path, fileManager: .default)

        XCTAssertEqual(result.failureValue, .store(.emptyName))
        XCTAssertFalse(FileManager.default.fileExists(atPath: tempHome.path + "/.claude-nothing"))
        XCTAssertEqual(store.profiles.count, 1)
    }

    func testSaveKeepsAnExistingFolder() throws {
        let store = makeStore(home: tempHome.path)
        let folder = tempHome.appendingPathComponent(".claude-here")
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        try Data("{}".utf8).write(to: folder.appendingPathComponent(".claude.json"))
        var form = AddProfileForm()
        form.nameChanged("Here", home: tempHome.path)

        _ = try form.save(store: store, home: tempHome.path, fileManager: .default).get()

        XCTAssertTrue(FileManager.default.fileExists(atPath: folder.path + "/.claude.json"))
    }

    func testFirstRunWithNoCandidatesMarksOfferedAndNeverOpensPane() {
        let store = makeStore()

        XCTAssertFalse(store.evaluateFolderOffer(hasCandidates: false))
        XCTAssertTrue(store.foldersOffered)
        // A folder created later must not pull the user to the pane.
        XCTAssertFalse(store.evaluateFolderOffer(hasCandidates: true))
    }

    func testFirstRunWithCandidatesOpensPaneOnce() {
        let store = makeStore()

        XCTAssertTrue(store.evaluateFolderOffer(hasCandidates: true))
        XCTAssertTrue(store.foldersOffered)
        XCTAssertFalse(store.evaluateFolderOffer(hasCandidates: true))
    }

    func testShouldOpenPaneRule() {
        XCTAssertTrue(ProfileStore.shouldOpenPane(foldersOffered: false, hasCandidates: true))
        XCTAssertFalse(ProfileStore.shouldOpenPane(foldersOffered: false, hasCandidates: false))
        XCTAssertFalse(ProfileStore.shouldOpenPane(foldersOffered: true, hasCandidates: true))
    }

    func testFoldersOfferedFlagPersists() {
        var store = makeStore()
        XCTAssertFalse(store.foldersOffered)

        store.markFoldersOffered()

        store = makeStore()
        XCTAssertTrue(store.foldersOffered)
    }
}

private extension Result {
    var failureValue: Failure? {
        if case .failure(let error) = self { return error }
        return nil
    }
}
