import SwiftUI
import XCTest
@testable import ClaudeDashboard

final class HelpHighlightTests: XCTestCase {
    /// The highlighted stretches of `text`, in order.
    private func highlighted(_ text: AttributedString) -> [String] {
        text.runs.filter { $0.backgroundColor != nil }.map { String(text[$0.range].characters) }
    }

    func testHighlightIsCaseAndDiacriticInsensitive() {
        let text = HelpMarkup.attributed("Café **Login** here", highlighting: ["cafe", "LOGIN"])
        XCTAssertEqual(highlighted(text), ["Café", "Login"])
    }

    func testEveryOccurrenceIsHighlighted() {
        let text = HelpMarkup.attributed("switch, then Switch again", highlighting: ["switch"])
        XCTAssertEqual(highlighted(text), ["switch", "Switch"])
    }

    func testHighlightLandsOnTheTextNotTheMarkdownMarks() {
        let text = HelpMarkup.attributed("Set `CLAUDE_CONFIG_DIR` now", highlighting: ["config"])
        XCTAssertEqual(String(text.characters), "Set CLAUDE_CONFIG_DIR now")
        XCTAssertEqual(highlighted(text), ["CONFIG"])
    }

    func testNoTermsHighlightsNothingAndStillRendersMarkdown() {
        let text = HelpMarkup.attributed("Click **Switch**", highlighting: [])
        XCTAssertEqual(String(text.characters), "Click Switch")
        XCTAssertTrue(highlighted(text).isEmpty)
        let bold = text.runs.first { $0.inlinePresentationIntent?.contains(.stronglyEmphasized) == true }
        XCTAssertEqual(bold.map { String(text[$0.range].characters) }, "Switch")
    }

    func testPlainTextHighlightKeepsTheCharacters() {
        let text = HelpMarkup.highlight(AttributedString("{ \"env\": {} }"), terms: ["ENV"])
        XCTAssertEqual(String(text.characters), "{ \"env\": {} }")
        XCTAssertEqual(highlighted(text), ["env"])
    }

    func testAPercentSignStaysLiteral() {
        XCTAssertEqual(String(HelpMarkup.attributed("5h at 95%", highlighting: []).characters), "5h at 95%")
    }
}
