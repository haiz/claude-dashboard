import XCTest
@testable import ClaudeDashboard

final class HelpSearchTests: XCTestCase {
    func testPlainStripsMarkdownAndSymbolTokens() {
        XCTAssertEqual(HelpSearch.plain("Click {sym:bolt} **Switch** in `settings.json`"),
                       "Click Switch in settings.json")
    }

    func testTermsSplitOnWhitespaceAndDropEmpties() {
        XCTAssertEqual(HelpSearch.terms("  auto   switch "), ["auto", "switch"])
        XCTAssertEqual(HelpSearch.terms("   "), [])
    }

    func testMatchIsCaseAndDiacriticInsensitive() {
        XCTAssertTrue(HelpSearch.matches("Café **Login**", terms: ["cafe", "LOGIN"]))
        XCTAssertFalse(HelpSearch.matches("Café", terms: ["cafe", "tea"]))
    }

    func testFilterKeepsMatchingBlocksWithTheirSubheading() {
        let blocks: [HelpBlock] = [
            .text("Intro"),
            .subheading("Section A"),
            .text("alpha one"),
            .text("beta two"),
            .subheading("Section B"),
            .text("gamma"),
        ]
        let kept = HelpSearch.filter(blocks, context: "", terms: ["beta"]).map(\.searchText)
        XCTAssertEqual(kept, ["Section A", "beta two"])
    }

    func testFilterKeepsAWholeSectionWhenItsSubheadingMatches() {
        let blocks: [HelpBlock] = [.text("x"), .subheading("Gamma rays"), .text("one"), .text("two"),
                                   .subheading("Other"), .text("three")]
        let kept = HelpSearch.filter(blocks, context: "", terms: ["gamma"]).map(\.searchText)
        XCTAssertEqual(kept, ["Gamma rays", "one", "two"])
    }

    func testTermsMaySpreadOverTheTopicTitleAndABlock() {
        let blocks: [HelpBlock] = [.text("the dialog"), .text("unrelated")]
        let kept = HelpSearch.filter(blocks, context: "Switch Claude Code", terms: ["switch", "dialog"])
        XCTAssertEqual(kept.map(\.searchText), ["the dialog"])
    }

    func testEmptyQueryShowsEveryTopicWhole() {
        let results = HelpSearch.results(for: " ")
        XCTAssertEqual(results.map(\.topic), HelpTopic.allCases)
        for result in results {
            XCTAssertEqual(result.blocks.count, result.topic.blocks.count)
        }
    }

    func testTopicTitleMatchShowsTheWholeTopic() {
        let results = HelpSearch.results(for: "critical accounts")
        let critical = results.first { $0.topic == .criticalAccounts }
        XCTAssertEqual(critical?.blocks.count, HelpTopic.criticalAccounts.blocks.count)
    }

    func testNoMatchGivesNoResults() {
        XCTAssertTrue(HelpSearch.results(for: "zzqqxx-no-such-word").isEmpty)
    }

    func testTheAccountDialogSettingIsFindable() {
        let results = HelpSearch.results(for: "CLAUDE_CODE_DISABLE_ACCOUNT_DIALOG")
        let switching = results.first { $0.topic == .switchClaudeCode }
        let code = switching?.blocks.contains { block in
            if case .code(let text) = block { return text.contains("\"CLAUDE_CODE_DISABLE_ACCOUNT_DIALOG\": \"1\"") }
            return false
        }
        XCTAssertEqual(code, true)
    }

    func testEveryTopicHasContent() {
        for topic in HelpTopic.allCases {
            XCTAssertFalse(topic.blocks.isEmpty, "\(topic) has no blocks")
        }
    }
}
