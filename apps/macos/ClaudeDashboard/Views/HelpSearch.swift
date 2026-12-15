import Foundation

/// Search over the Help pane's content. Pure: no views, no state.
///
/// A query is split into words; a block matches when every word appears in the block's
/// text or its topic's title (case and accent insensitive). A topic whose title or
/// subtitle holds every word is shown whole; otherwise it keeps its matching blocks, each
/// with the subheading of its section, and a subheading that matches keeps its whole section.
///
///     HelpSearch.results(for: "auto switch")   // [HelpSearchResult(topic: .autoSwitch, blocks: [...]), ...]
///     HelpSearch.results(for: "")              // every topic, whole
enum HelpSearch {
    /// The text a reader sees: Markdown marks and `{sym:name}` tokens removed, spaces collapsed.
    static func plain(_ text: String) -> String {
        var out = ""
        var rest = Substring(text)
        while let start = rest.range(of: HelpMarkup.symbolOpen) {
            out += rest[..<start.lowerBound]
            guard let end = rest[start.upperBound...].firstIndex(of: "}") else {
                rest = rest[start.lowerBound...]
                break
            }
            rest = rest[rest.index(after: end)...]
        }
        out += rest
        let stripped = out.replacingOccurrences(of: "**", with: "").replacingOccurrences(of: "`", with: "")
        return stripped.split(whereSeparator: \.isWhitespace).joined(separator: " ")
    }

    /// The words of a query; an empty list means "show everything".
    static func terms(_ query: String) -> [String] {
        query.split(whereSeparator: \.isWhitespace).map(String.init)
    }

    /// Whether every term appears in `text`, ignoring case and accents.
    static func matches(_ text: String, terms: [String]) -> Bool {
        terms.allSatisfy { text.range(of: $0, options: [.caseInsensitive, .diacriticInsensitive]) != nil }
    }

    /// The blocks of one topic that match. `context` (the topic title) counts toward every block.
    static func filter(_ blocks: [HelpBlock], context: String, terms: [String]) -> [HelpBlock] {
        var kept: [HelpBlock] = []
        var heading: HelpBlock?
        var headingMatched = false
        var headingKept = false
        for block in blocks {
            if case .subheading = block {
                heading = block
                headingMatched = matches(context + " " + block.searchText, terms: terms)
                headingKept = false
            }
            guard headingMatched || matches(context + " " + block.searchText, terms: terms) else { continue }
            if let heading, !headingKept {
                kept.append(heading)
                headingKept = true
            }
            if case .subheading = block { continue }
            kept.append(block)
        }
        return kept
    }

    /// The topics to show for `query`, in display order, each with the blocks to show.
    static func results(for query: String, topics: [HelpTopic] = HelpTopic.allCases) -> [HelpSearchResult] {
        let words = terms(query)
        return topics.compactMap { topic in
            if words.isEmpty || matches(topic.title + " " + topic.subtitle, terms: words) {
                return HelpSearchResult(topic: topic, blocks: topic.blocks)
            }
            let blocks = filter(topic.blocks, context: topic.title, terms: words)
            return blocks.isEmpty ? nil : HelpSearchResult(topic: topic, blocks: blocks)
        }
    }
}

/// One topic in the search results, with the blocks to show.
struct HelpSearchResult {
    let topic: HelpTopic
    let blocks: [HelpBlock]
}
