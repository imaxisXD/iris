import Foundation
import Testing
@testable import IrisCore

/// Two ways text went missing without a word: an answer that ran out of room was shown as finished,
/// and a Fix of a list came back as only the lines it corrected.
@Suite struct NoLostTextTests {
    static let friendly = Mode(id: "friendly", label: "Friendly", instruction: "Sound warm.")

    // MARK: - Answers that run out of room

    @Test func anAnswerThatRanOutOfRoomIsWrittenAgainWithMore() async throws {
        let draft = Self.sentences(40), answer = Self.sentences(40, "Thanks so much, ")
        let model = Typist([answer], lettersPerToken: 1)
        let (partials, result) = await model.run(draft, Self.friendly)
        #expect(try result.get().text == answer)
        try #require(model.calls.count == 2)
        #expect(model.calls[1].maxTokens > model.calls[0].maxTokens)
        #expect(model.calls.map(\.temperature) == [0, 0])
        // The text being read never starts over.
        #expect(partials.count > 20)
        for (before, after) in zip(partials, partials.dropFirst()) { #expect(after.hasPrefix(before)) }
    }

    /// Every way there is to ask: whatever the model does, half an answer is never handed over.
    @Test func anAnswerThatNeverEndsIsNeverShownAsFinished() async {
        let draft = Self.sentences(12)
        for (mode, foreign, fix) in [
            (Self.friendly, false, FixProtocol.plain), (.concise, false, .plain), (.fix, false, .plain),
            (.fix, true, .plain), (.fix, true, .hybridEdit(.qwen35Fast)), (.fix, false, .hybridEdit(.qwen35Fast)),
        ] {
            let model = Typist([(1...9000).map { "§\($0)" }.joined(separator: " word "), Self.sentences(900)], lettersPerToken: 1)
            if !(mode.isFix && !foreign && fix != .plain) { model.answers.removeFirst() }
            let (_, result) = await model.run(draft, mode, foreign: foreign, fix: fix)
            #expect(throws: RewriteError.incomplete, "\(mode.id) foreign: \(foreign)") { try result.get() }
            // The usual room, then more, and no third wait for the same ending.
            #expect(model.calls.count <= 3)
        }
    }

    /// The parts already corrected don't make up for the ones it never got to.
    @Test func aNumberedFixThatRanOutOfRoomIsFinishedToo() async throws {
        let draft = "Teh first one. Teh second one. Teh third one."
        let whole = "§1 The first one.\n§2 The second one.\n§3 The third one."
        var model = Typist([whole], lettersPerToken: 1, firstLimit: 30)
        let (_, result) = await model.run(draft, .fix, fix: .hybridEdit(.qwen35Fast))
        #expect(try result.get().text == "The first one. The second one. The third one.")
        #expect(model.calls.map(\.marked) == [true, true])

        // It never gets there with numbers, and does without.
        model = Typist([whole, whole, "The first one. The second one. The third one."], lettersPerToken: 1, limits: [30, 30])
        let (_, plain) = await model.run(draft, .fix, fix: .hybridEdit(.qwen35Fast))
        #expect(try plain.get().text == "The first one. The second one. The third one.")
        #expect(model.calls.map(\.marked) == [true, true, false])
    }

    /// One long text goes in windows; one of them running out of room is no different.
    @Test func aWindowThatRanOutOfRoomIsFinishedToo() async throws {
        let lines = (1...30).map { "\($0). Teh line number \($0) is here" }
        let draft = lines.joined(separator: "\n")
        let windows = FixChunker.splitWindows(draft)
        #expect(windows.count == 3)
        let answers = windows.map { window in
            window.chunks.enumerated().map { "§\($0 + 1) \($1.core.replacingOccurrences(of: "Teh", with: "The"))" }.joined(separator: "\n")
        }
        let model = Typist([answers[0], answers[1], answers[1], answers[2]], lettersPerToken: 3, limits: [nil, 40])
        let (_, result) = await model.run(draft, .fix, fix: .hybridEdit(.qwen35Fast))
        #expect(try result.get().text == draft.replacingOccurrences(of: "Teh", with: "The"))
        #expect(model.calls.map(\.marked) == [true, true, true, true])
    }

    /// The bug: in a long Chinese message, Fast lost its place and wrote one sentence 114 times. More
    /// room would only hold more of the same, so it stops there and gets the freer second go.
    @Test func anAnswerGoingInCirclesIsStoppedAndAskedForAgain() async throws {
        let draft = Self.sentences(20), good = Self.sentences(20, "Hey, ")
        let circles = Self.sentences(2) + String(repeating: "\n\nThe safe is already installed, put it in the east gate, please.", count: 90)
        for (mode, fix, marked) in [(Self.friendly, FixProtocol.plain, false), (.fix, .plain, false), (.fix, .hybridEdit(.qwen35Fast), true)] {
            let model = Typist([marked ? "§1 " + circles.replacingOccurrences(of: "\n\n", with: " ") : circles, good])
            let (partials, result) = await model.run(draft, mode, fix: fix)
            #expect(try result.get().text == good)
            #expect(model.calls.count == 2)
            // Heard within a few sentences, not at the end of its room.
            #expect((partials.filter { $0.contains("east gate") }.last?.count ?? 0) < 700)
        }
        // Twice: the writer is told, and hears it soon.
        let stuck = Typist([circles])
        let (_, result) = await stuck.run(draft, Self.friendly)
        #expect(throws: RewriteError.incomplete) { try result.get() }
        #expect(stuck.calls.count == 2)
    }

    @Test func whatIsNotGoingInCircles() {
        let safe = "The safe is already installed, put it in the east gate, please have Mr. Xing look at it. "
        #expect(Circles.end(Self.sentences(3) + String(repeating: safe, count: 3), draft: Self.sentences(3)))
        // Twice, or three times but not in a row, or a list whose lines differ by a number.
        #expect(!Circles.end(Self.sentences(3) + safe + safe, draft: Self.sentences(3)))
        #expect(!Circles.end((1...3).map { safe + "And group \($0) has lunch. " }.joined(), draft: ""))
        #expect(!Circles.end((1...40).map { "- Desk \($0) goes to the third floor" }.joined(separator: "\n"), draft: ""))
        // A line of dashes, a table's gaps.
        #expect(!Circles.end("Total" + String(repeating: "-", count: 400), draft: ""))
        #expect(!Circles.end("Total" + String(repeating: " ", count: 400), draft: ""))
        // The writer did it first, in any language.
        #expect(!Circles.end(String(repeating: safe, count: 5), draft: String(repeating: "保险柜已经装好了,放在东门。", count: 5)))
        // Little by little, as it's written.
        var circles = Circles(draft: Self.sentences(3)), written = Self.sentences(3), heard = 0
        for word in String(repeating: safe, count: 30).split(separator: " ", omittingEmptySubsequences: false) {
            written += word + " "
            if circles.started(in: written) { heard = written.count; break }
        }
        #expect((1...(Self.sentences(3).count + safe.count * 6)).contains(heard))
    }

    /// Measured on the shipped models: 469 Chinese letters need about 470 tokens of English, and a
    /// parts list of 5,873 letters is 3,636 (Fast) or 3,727 (Best quality) by itself.
    @Test func theFirstGoHasRoomForDenseText() {
        let chinese = String(repeating: "新办公室三月第二周开门，钥匙放在小王那里。", count: 23).prefix(469)
        for mode in [Mode.fix, Self.friendly, .concise] {
            #expect(Prompts.maxTokens(for: String(chinese), mode: mode) >= 520, "\(mode.id)")
        }
        // The longest text Iris takes, at the same token a letter.
        #expect(Prompts.maxTokens(for: String(repeating: "新", count: 6000), mode: Self.friendly) >= 6600)
        let parts = (1...110).map { "\($0). 4\($0 % 10) x USB-C hub (SKU \(10 + $0 % 80)-\(1000 + $0 * 7)) @ $\($0 % 90).45, need by \($0 % 28)/7" }
            .joined(separator: "\n")
        #expect(parts.count > 5500)
        #expect(Prompts.maxTokens(for: parts, mode: Self.friendly) >= 3700)
        #expect(Prompts.maxTokens(for: parts, mode: .fix) >= 3700)
    }

    /// Room also decides how much memory a PC sets aside and how long Iris waits, so ordinary
    /// writing keeps what it had.
    @Test func ordinaryWritingKeepsTheRoomItHad() {
        func before(_ text: String, _ mode: Mode) -> Int {
            let tokens = Double(max(16, text.count / 3))
            return min(2048, Int(tokens * (mode.isFix ? 1.6 : mode.id == Mode.concise.id ? 1.35 : 2.2)) + 48)
        }
        for text in ["ok", "hey, can you checks this? its due tomorow", Self.sentences(3), Self.sentences(60),
                     "मुझे कल ऑफिस जाना है लेकिन मेरी तबियत ठीक नही है। क्या आप मीटिंग का समय बदल सकते हो?",
                     "Привет, я завтра не смогу прийти на встречу потому что у меня болит голова."] {
            for mode in [Mode.fix, Self.friendly, .concise] {
                #expect(Prompts.maxTokens(for: text, mode: mode) == before(text, mode), "\(mode.id): \(text.prefix(30))")
            }
        }
        // A date and a price or two make no difference to speak of.
        let invoice = "Hi Sam,\n\nThe invoice is for $1,249.50, not $1,294.50. Can you look at it before friday?\n\nThanks,\nAna"
        #expect((0...30).contains(Prompts.maxTokens(for: invoice, mode: Self.friendly) - before(invoice, Self.friendly)))
    }

    @Test func moreRoomStopsAtWhatThePCsWindowHolds() {
        #expect(LlamaBudget(slots: 1, cacheRamMB: 64, noRepack: true).contextPerSlot == LlamaContextPlan.fullContextTokens)
        #expect(Prompts.moreTokens(than: 400, for: Self.sentences(5)) == 800)
        // 5,000 Chinese letters nearly fill it: as much again isn't there.
        #expect(Prompts.moreTokens(than: 2048, for: String(repeating: "字", count: 5000)) == nil)
    }

    // MARK: - A Fix that leaves lines out

    static let talk = """
    hey,

    Ideas for the talk:

    (1) Read the security policy
    (2) Start with a story
    (3) Dont water at midday
    (4) Two bags of ice
    (5) What are you most proud of
    (6) Revenue is up but costs is too
    (7) The export button do nothing
    """
    static let talkFixed = talk.replacingOccurrences(of: "Dont", with: "Don't")
        .replacingOccurrences(of: "costs is", with: "costs are").replacingOccurrences(of: "do nothing", with: "does nothing")

    /// The bug, with Fast's own answers: it used part 6 twice, so it was asked again without numbers,
    /// and that answer held the three corrected lines and nothing else. Nine lines became three.
    @Test func aListKeepsEveryLineWhenOnlyTheCorrectedOnesComeBack() async throws {
        let model = Typist([
            "§5 (3) Don't water at midday\n§6 (4) Two bags of ice\n§6 (6) Revenue is up but costs are too",
            "(3) Don't water at midday\n(6) Revenue is up but costs are too\n(7) The export button does nothing",
        ])
        let (_, result) = await model.run(Self.talk, .fix, fix: .hybridEdit(.qwen35Fast))
        #expect(try result.get().text == Self.talkFixed)
        #expect(model.calls.map(\.marked) == [true, false])
    }

    @Test func aWindowOfALongListKeepsEveryLineToo() async throws {
        let list = { (from: Int) in (from..<(from + 14)).map { "\($0). Item \($0) is on its way to desk \($0)" } }
        let draft = (list(1) + ["15. Teh keys are with Ana"] + list(16)).joined(separator: "\n")
        let windows = FixChunker.splitWindows(draft)
        let k = try #require(windows.firstIndex { $0.raw.contains("Teh keys") })
        let model = Typist((0..<windows.count).flatMap { $0 == k ? ["§1 no\n§1 no", "15. The keys are with Ana"] : ["✓"] })
        let (_, result) = await model.run(draft, .fix, fix: .hybridEdit(.qwen35Fast))
        #expect(try result.get().text == draft.replacingOccurrences(of: "Teh", with: "The"))
    }

    /// When it isn't plain which lines came back, the writer hears about it and keeps their text.
    @Test func aFixThatLeavesLinesOutNobodyCanPlaceIsNotAnAnswer() async {
        let model = Typist(["§1 a\n§1 b", "Something about the talk and the office."])
        let (_, result) = await model.run(Self.talk, .fix, fix: .hybridEdit(.qwen35Fast))
        #expect(throws: RewriteError.incomplete) { try result.get() }
        // The plain way of asking, the same.
        let plain = Typist(["Ideas for the talk:\nstories"])
        let (_, plainResult) = await plain.run(Self.talk, .fix)
        #expect(throws: RewriteError.incomplete) { try plainResult.get() }
    }

    @Test func missingPartsGoBackWhereTheyWere() {
        for (draft, answer, whole) in [
            // Whatever the lines start with, and however they end.
            ("- Candles\r\n- Buy teh milk\r\n- Napkins", "- Buy the milk", "- Candles\r\n- Buy the milk\r\n- Napkins"),
            // The list was numbered again from 1: the writer's numbers stay.
            ("1. Call Tom\n2. Print the agendas\n3. Order lunch for 12 peoples", "1. Order lunch for 12 people",
             "1. Call Tom\n2. Print the agendas\n3. Order lunch for 12 people"),
            // Sentences, not only lines.
            ("We are leaving at nine. The brakes squeals when its cold. Bring a jacket.", "The brakes squeal when it's cold.",
             "We are leaving at nine. The brakes squeal when it's cold. Bring a jacket."),
            // A line of nothing but an emoji.
            ("🎉🎉🎉\nThe lauch went good", "The launch went well", "🎉🎉🎉\nThe launch went well"),
            // Two that look alike, told apart by their numbers.
            ("1. Call Tom\n2. Cal Tim\n3. Email the vet about Leo", "2. Call Tim", "1. Call Tom\n2. Call Tim\n3. Email the vet about Leo"),
        ] {
            #expect(WholeFix.keeping(draft, in: answer) == whole)
        }
    }

    @Test func linesThatCouldBeTwoOfTheWritersAreNotGuessedAt() {
        // "Call Tim" fits both, and the wrong one would be written over.
        #expect(WholeFix.keeping("- Call Tom\n- Cal Tim\n- Email the vet about Leo", in: "- Call Tim") == nil)
        // Half of a line, and two run together with the rest gone.
        #expect(WholeFix.keeping("We should of hired sooner than we did in the spring\nTwo bags of ice", in: "We should have hired sooner") == nil)
        #expect(WholeFix.keeping(Self.talk, in: "Start with a story, two bags of ice") == nil)
        // Lines in another order.
        #expect(WholeFix.keeping("Send the forms\nWash the van\nBook a table for nine", in: "Book a table for nine\nWash the van") == nil)
    }

    /// Real proofreads, some of them heavy: none of them loses anything, so none is touched.
    @Test func aProofreadIsLeftAsItCame() {
        for (draft, answer) in [
            ("wen r u cming", "When are you coming?"), ("thx", "Thanks"), ("i went home. and slept", "I went home and slept."),
            ("1. Tomatos\n2. thx\n3. plz call", "1. Tomatoes\n2. Thanks\n3. Please call"),
            ("I was was going to to the the shop", "I was going to the shop"),
            ("hello how are you i am fine what about you", "Hello, how are you? I am fine. What about you?"),
            ("he dont knows nothing about it\n\nme neither", "He doesn't know anything about it.\n\nMe neither."),
            (Self.talk, Self.talkFixed),
        ] {
            #expect(WholeFix.keeping(draft, in: answer) == answer, "\(draft)")
        }
    }

    // MARK: - What the person reads

    @Test func theWriterIsToldAndCanDoSomethingAboutIt() {
        let note = ProblemNote(.incomplete)
        #expect(note.detail.contains("left your text alone") && note.detail.contains("Select a part"))
        #expect(!note.canRetry && !note.circled)
    }

    static func sentences(_ n: Int, _ start: String = "") -> String {
        let what = ["the van", "a table", "lunch", "the forms", "my notes", "the keys", "new chairs"]
        return start + (1...n).map { "We need to talk about \(what[$0 % 7]) for group \($0) before noon." }.joined(separator: " ")
    }
}

/// A model that writes these answers, one after the other (the last one again after that), a token of
/// so many letters at a time, and stops where it has no room left, as the real ones do.
private final class Typist: TextGenerator, @unchecked Sendable {
    struct Call { let maxTokens: Int, temperature: Float, marked: Bool }
    private let lock = NSLock()
    var answers: [String]
    let lettersPerToken: Int
    /// Less room than asked for, for the first goes.
    var limits: [Int?]
    private(set) var calls: [Call] = []

    init(_ answers: [String], lettersPerToken: Int = 3, limits: [Int?] = []) {
        (self.answers, self.lettersPerToken, self.limits) = (answers, lettersPerToken, limits)
    }

    convenience init(_ answers: [String], lettersPerToken: Int, firstLimit: Int) {
        self.init(answers, lettersPerToken: lettersPerToken, limits: [firstLimit])
    }

    func stream(
        _ turns: [PromptTurn], temperature: Float, maxTokens: Int, cacheKey: String?,
        logitBiases: [(Int, Float)], sectionTokenId: Int?
    ) -> AsyncThrowingStream<TextStreamEvent, Error> {
        let (answer, limit) = lock.withLock {
            calls.append(Call(maxTokens: maxTokens, temperature: temperature, marked: sectionTokenId != nil))
            let limit = limits.isEmpty ? maxTokens : limits.removeFirst() ?? maxTokens
            return (answers.count > 1 ? answers.removeFirst() : answers[0], limit)
        }
        let letters = Array(answer), size = lettersPerToken
        return AsyncThrowingStream { c in
            let room = limit * size
            var i = 0
            while i < min(letters.count, room) {
                let end = min(i + size, letters.count, room)
                // The Mac's engine says it's out of room before the last letters come out.
                if letters.count > room, end == room { c.yield(.truncated) }
                c.yield(.text(String(letters[i..<end])))
                i = end
            }
            c.finish()
        }
    }

    func run(_ draft: String, _ mode: Mode, foreign: Bool = false, fix: FixProtocol = .plain) async
        -> (partials: [String], result: Result<RewriteResult, Error>)
    {
        var partials: [String] = []
        do {
            for try await event in Rewriter(generator: self, isForeign: { _ in foreign }, fixProtocol: fix, partialIntervalMs: 0).run(draft, mode: mode) {
                switch event {
                case .partial(let s), .partialPatch(let s): partials.append(s)
                case .finished(let r): return (partials, .success(r))
                }
            }
            return (partials, .failure(CancellationError()))
        } catch { return (partials, .failure(error)) }
    }
}
