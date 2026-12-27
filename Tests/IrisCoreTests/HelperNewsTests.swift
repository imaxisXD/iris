import Foundation
import Testing

@testable import IrisCore

/// What the helper tells the app about an add-on: which model, what, and why, and nothing that names a file.
@Suite(.serialized) struct HelperNewsTests {
    private final class Heard: @unchecked Sendable {
        private let lock = NSLock()
        private var lines: [[String: Any]] = []
        func add(_ line: [String: Any]) { lock.withLock { lines.append(line) } }
        func cards(over times: Int) -> [Int] { lock.withLock { lines.compactMap { $0["times"] as? Int }.filter { $0 > times } } }
        /// Other tests may load models meanwhile: only this one's.
        func of(_ model: String) -> [[String: Any]] { lock.withLock { lines.filter { $0["model"] as? String == model } } }
    }

    @Test func anAddonsNewsHasItsReasonAndNoNames() throws {
        let heard = Heard()
        HelperNews.listen { heard.add($0) }
        defer { HelperNews.listen { _ in } }
        HelperNews.addon(.coming, model: "news")
        HelperNews.addon(.notHere, model: "news", why: CurlDownload.Failure.stopped(6, "/Users/priya/fast.gguf"))
        HelperNews.addon(.notHere, model: "news", why: CancellationError())
        let lines = heard.of("news")
        #expect(lines.count == 2, "one nobody wanted any more isn't told")
        #expect(lines[0]["event"] as? String == "addon" && lines[0]["what"] as? String == "coming" && lines[0]["why"] == nil)
        #expect(lines[1]["why"] as? String == "download" && lines[1]["number"] as? Int == 6)
        #expect(!String(decoding: try JSONSerialization.data(withJSONObject: lines), as: UTF8.self).contains("priya"))
    }

    @Test func theCardsNewsIsSaidWhenItChanges() {
        let heard = Heard()
        HelperNews.listen { heard.add($0) }
        defer { HelperNews.listen { _ in } }
        for news in [LlamaCardMemory.News.leftAlone(days: 90, times: 40), .leftAlone(days: 90, times: 40), .leftAlone(days: 90, times: 41)] {
            HelperNews.card(news)
        }
        #expect(heard.cards(over: 39) == [40, 41])
    }

    @Test func givenUpIsSaidOnce() {
        let heard = Heard()
        HelperNews.listen { heard.add($0) }
        defer { HelperNews.listen { _ in } }
        for _ in 0 ..< 3 { HelperNews.addon(.givenUp, model: "given up") }
        HelperNews.addon(.givenUp, model: "given up too")
        for _ in 0 ..< 2 { HelperNews.addon(.leftOut, model: "given up") }
        #expect(heard.of("given up").map { $0["what"] as? String } == ["givenUp", "leftOut", "leftOut"])
        #expect(heard.of("given up too").count == 1)
    }
}
