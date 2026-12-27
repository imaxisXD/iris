import Foundation
import Testing
@testable import IrisCore

/// A corrected line has to land on the line it corrects. In a list under a heading the model can
/// write the text of one line under the number of another ("§7 8. …"), which used to put that
/// line where its neighbour stood: one line gone, the other there twice.
@Suite struct FixPartMatchTests {
    private static func answer(_ raw: String, to draft: String, piece: Int = 5) -> (FixEditStreamParser.Outcome, [String]) {
        var parser = FixEditStreamParser(original: draft, chunks: FixChunker.split(draft), marked: true)
        var shown: [String] = [], rest = Substring(raw)
        while !rest.isEmpty {
            if let partial = parser.append(String(rest.prefix(piece))) { shown.append(partial) }
            rest = rest.dropFirst(piece)
        }
        return (parser.finish(), shown)
    }

    private static func list(_ lines: [String], heading: String = "Notes from the call") -> String {
        ([heading] + lines).joined(separator: "\n")
    }

    @Test(arguments: [
        // The number of its own line, the text of the next.
        (["1) Meeting room is booked", "2) Charge the camera", "3) Review last weeks numbers"],
         "§3 2) Review last week's numbers", 3, "3) Review last week's numbers"),
        // The number and the text of the next.
        (["1. Budget for Q3", "2. New hires start date", "3. Any other bussiness"], "§3 3. Any other business", 3, "3. Any other business"),
        // The text of the next, and no number.
        (["1.  Who is presenting", "2.  Definately bring a jacket"], "§2 Definitely bring a jacket", 2, "2.  Definitely bring a jacket"),
        // Its own text, the number of the next.
        (["1. Buy stamps", "2. Print the form", "3. Call Sam"], "§3 3. Print the forms", 2, "2. Print the forms"),
        // The text of a line further up, or further down.
        (["1. Definately bring a jacket", "2. Buy stamps", "3. Print the forms"], "§4 3. Definitely bring a jacket", 1, "1. Definitely bring a jacket"),
        (["1. Who is presenting", "2. Buy stamps", "3. Definately bring a jacket"], "§2 1. Definitely bring a jacket", 3, "3. Definitely bring a jacket"),
        // The line after the list has no number, and doesn't get one.
        (["1. Buy stamps for the letters", "Can everyone confirm by tomorow?"], "§2 1. Can everyone confirm by tomorrow?", 2, "Can everyone confirm by tomorrow?"),
        // No numbers, one word, and scripts without cases or spaces.
        (["- Water the plants", "- Recieve the parcel before six"], "§2 - Receive the parcel before six", 2, "- Receive the parcel before six"),
        (["1. Milk", "2. Appels"], "§2 1. Apples", 2, "2. Apples"),
        (["1. दूध और ब्रेड लाना है", "2. कल मीटिग पाँच बजे है"], "§2 1. कल मीटिंग पाँच बजे है", 2, "2. कल मीटिंग पाँच बजे है"),
        (["1. laptop ka charger lana", "2. report submit krni hai aaj"], "§2 1. report submit karni hai aaj", 2, "2. report submit karni hai aaj"),
        (["・牛乳を買う", "・会議わ五時から"], "§2 ・会議は五時から", 2, "・会議は五時から"),
        // A line as it stands, copied over another one, and the next one's number on words that are
        // nobody's: what the writer typed stays.
        (["- New hires start date", "- Buy stamps for the letters"], "§2 - Buy stamps for the letters", 0, ""),
        (["1) Buy stamps", "2) Milch kaufen"], "§2 2) Fetch some milk", 0, ""),
    ])
    func putsAnotherLinesTextWhereItBelongs(lines: [String], raw: String, line: Int, fixed: String) {
        var right = lines
        if line > 0 { right[line - 1] = fixed }
        for piece in [1, 5, 400] {
            for end in ["", "\n"] {
                let (outcome, shown) = Self.answer(raw + end, to: Self.list(lines), piece: piece)
                #expect(outcome == .edited(Self.list(right), changedChunks: line > 0 ? 1 : 0))
                #expect(shown.allSatisfy { $0 == Self.list(right) }, "a line was on screen in another's place: \(shown)")
            }
        }
    }

    /// Once the model is a line off it often stays so to the end of the list.
    @Test func putsBackEveryLineAfterASlip() {
        let lines = ["1) Pay the electricity bill", "2) Its too far from the office", "3) Move the standup to ten",
                     "4) The report need a summary", "Reply here if something dont work."]
        let raw = """
            §2 2) It's too far from the office
            §3 3) Move the standup to ten
            §4 4) The report needs a summary
            §5 5) Reply here if something doesn't work.
            """
        let right = [lines[0], "2) It's too far from the office", lines[2], "4) The report needs a summary",
                     "Reply here if something doesn't work."]
        #expect(Self.answer(raw, to: Self.list(lines)).0 == .edited(Self.list(right), changedChunks: 3))
    }

    /// The line that has its own fix keeps it, whichever of the two comes first.
    @Test func leavesALineThatHasItsFix() {
        let lines = ["1. Recieve the parcel before six", "2. Buy stamps", "3. Definately bring a jacket"]
        let right = Self.list(["1. Receive the parcel before six", lines[1], "3. Definitely bring a jacket"])
        #expect(Self.answer("§2 1. Receive the parcel before six\n§3 2. Receive a parcel before six\n§4 3. Definitely bring a jacket",
                            to: Self.list(lines)).0 == .edited(right, changedChunks: 2))
        #expect(Self.answer("§2 1. Receive the parcel before six\n§3 2. Definitely bring the jacket\n§4 3. Definitely bring a jacket",
                            to: Self.list(lines)).0 == .edited(right, changedChunks: 2))
    }

    @Test(arguments: [
        ("1. Recieve the parcel", "1. Receive the parcel", ["2. Buy stamps"]),
        // One word, and the right word further down.
        ("- Bred", "- Bread", ["- Bread", "- Butter"]),
        ("- Sope", "- Soap", ["- Soap", "- Soup"]),
        ("- thx", "- Thanks", ["- Thanks"]),
        // Items that look alike, and the same item twice.
        ("1. Call Ana", "1. Call Anna", ["2. Call Anne", "3. Call Hannah"]),
        ("1. Call Anne tomorow", "1. Call Anne tomorrow", ["2. Call Anna tomorrow", "3. Call Anne"]),
        ("- Recieve the parcel", "- Receive the parcel", ["- Recieve the parcel", "- Receive the parcel"]),
        // Numbers, and an item that starts with one of its own.
        ("- 19 euro", "- 19 euros", ["- 19 euros", "- 9 euros"]),
        ("- 9 bottel", "- 9 bottles", ["- 6 bottles", "- 12 eggs"]),
        ("- 5 30 with Sam", "- 5:30 with Sam", ["- 5:30 with Tom"]),
        // A heavy rewrite, a translated line, and a typing slip.
        ("- me go shop yesterday buy food", "- I went to the shop yesterday to buy food", ["- Go to the shop tomorrow"]),
        ("- u r gr8", "- You are great", ["- You are late again"]),
        ("- kal subah report bhejna hai", "- We need to send the report tomorrow morning", ["- Send the invoice tomorrow"]),
        ("- Den Zahnarzt anrufen", "- Call the dentist", ["- Call the florist"]),
        ("- कल मीटिग पाँच बजे है", "- कल मीटिंग पाँच बजे है", ["- कल मीटिंग छह बजे है"]),
        ("- teh", "- The", ["- The", "- Then"]),
        // No letters at all, like the line below it.
        ("- thank you so much", "- 🙏", ["- 👍"]),
        // A list the writer misnumbered: two lines are "2.", so one of them may become the "3.".
        ("2. Print the form", "3. Print the forms", ["2. Buy stamps", "3. Call Sam"]),
    ])
    func keepsALinesOwnFix(was: String, fixed: String, others: [String]) {
        for lines in [[was] + others, others + [was]] {
            let draft = Self.list(lines), k = lines.firstIndex(of: was)! + 2
            let (outcome, _) = Self.answer("§\(k) \(fixed)", to: draft)
            var right = lines
            right[k - 2] = fixed
            #expect(outcome == .edited(Self.list(right), changedChunks: 1))
        }
    }

    /// In one go: the plain Fix an answer that can't be read falls back to loses lines of a list itself.
    @Test func fixesTheTextInOneGo() async throws {
        let draft = Self.list(["1. The report need a summary", "2. New hires start date", "3. Any other bussiness"])
        let right = Self.list(["1. The report needs a summary", "2. New hires start date", "3. Any other business"])
        let model = Answers(["§2 1. The report needs a summary\n§3 3. Any other business"])
        let (partials, result) = try await model.check(draft)
        #expect(result == right)
        #expect(model.marked == [true])
        #expect(partials.first == draft.replacingOccurrences(of: "need ", with: "needs "))
        for partial in partials {
            #expect(partial.components(separatedBy: "Any other").count == 2, "the line stood there twice: \(partial)")
        }
    }

    @Test func putsALineBackInOneWindowOfALongText() async throws {
        let blocks = (0..<3).map { b in
            ["Block \(b)"] + (1...9).map { "\($0). Item \("abcdefghj".map(String.init)[$0 - 1]) of block \(b) stays as it is." }
        }
        var typed = blocks
        typed[1][7] = "7. New hires start date."
        typed[1][8] = "8. Any other bussiness."
        var right = typed
        right[1][8] = "8. Any other business."
        let text = { (b: [[String]]) in b.map { $0.joined(separator: "\n") }.joined(separator: "\n\n") }
        #expect(FixChunker.splitWindows(text(typed)).count == 3)
        let model = Answers(["✓", "§8 8. Any other business.", "✓"])
        let (partials, result) = try await model.check(text(typed))
        #expect(result == text(right))
        #expect(model.marked == [true, true, true])
        #expect(partials.allSatisfy { $0.contains("New hires start date") })
    }
}

/// A model that gives these answers, one after the other, a few letters at a time.
private final class Answers: TextGenerator, @unchecked Sendable {
    private let lock = NSLock()
    private var answers: [String]
    private(set) var marked: [Bool] = []

    init(_ answers: [String]) { self.answers = answers }

    func stream(
        _ turns: [PromptTurn], temperature: Float, maxTokens: Int, cacheKey: String?,
        logitBiases: [(Int, Float)], sectionTokenId: Int?
    ) -> AsyncThrowingStream<TextStreamEvent, Error> {
        var rest = Substring(lock.withLock {
            marked.append(sectionTokenId != nil)
            return answers.isEmpty ? "" : answers.removeFirst()
        })
        return AsyncThrowingStream { c in
            while !rest.isEmpty {
                c.yield(.text(String(rest.prefix(4))))
                rest = rest.dropFirst(4)
            }
            c.finish()
        }
    }

    func check(_ draft: String) async throws -> (partials: [String], result: String?) {
        var partials: [String] = [], result: String?
        for try await event in Rewriter(generator: self, fixProtocol: .hybridEdit(.qwen35Fast)).run(draft, mode: .fix) {
            switch event {
            case .partial(let s), .partialPatch(let s): partials.append(s)
            case .finished(let r): result = r.text
            }
        }
        return (partials, result)
    }
}
