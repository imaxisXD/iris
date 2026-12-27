import Foundation
import Testing
@testable import IrisCore

/// A tone that turned 98 parts to order into "Please call me if anything is missing" looked like any
/// other answer. A warning that's wrong is worse than a missed one, so most of these are about not warning.
@Suite struct MissingListTests {
    static let things = ["brake pads", "oil filters", "wiper blades", "fan belts", "spark plugs", "coolant", "headlamp bulbs", "door seals",
                         "wheel nuts", "mud flaps", "hose clips", "cable ties", "fuse boxes", "seat covers"]
    /// "- 12 oil filters", all different.
    static func parts(_ n: Int) -> [String] { (0..<n).map { "\($0 + 11) \(things[$0 % things.count])" } }
    static func draft(_ n: Int, bullet: (Int) -> String = { _ in "- " }) -> String {
        (["Hi Sam, here are the parts we need for tuesday"] + parts(n).enumerated().map { bullet($0.offset) + $0.element } + ["call me if anything is missing"])
            .joined(separator: "\n")
    }
    static let lastLine = "Please give me a call if anything is missing."
    static func warns(_ answer: String, _ draft: String) -> Bool { MissingList.lost(from: answer, of: draft) != nil }

    /// A short list in an ordinary email, which says more around the list than in it.
    static func email(_ items: [String]) -> String {
        "Hi Sam, sorry for the late reply, it was a busy week. Here are the things we need for Tuesday:\n"
            + items.map { "- \($0)" }.joined(separator: "\n")
            + "\nLet me know if you have any questions, and thanks for handling this quickly."
    }

    // MARK: - Worth a warning

    @Test func aListThatBecameItsLastLineIsMissing() {
        for n in [5, 12, 40, 98] {
            #expect(Self.warns(Self.lastLine, Self.draft(n)), "\(n) parts")
        }
        // However the lines are marked.
        let marks: [(Int) -> String] = [{ "\($0 + 1). " }, { "\($0 + 1)) " }, { "(\($0 + 1)) " }, { _ in "• " }, { _ in "* " }, { _ in "  – " }, { _ in "- [ ] " }]
        for mark in marks { #expect(Self.warns(Self.lastLine, Self.draft(12, bullet: mark)), "\(mark(0))") }
    }

    /// It says there's a list, and there isn't one.
    @Test func anAnswerThatOnlyTalksAboutTheListIsWarnedAbout() {
        for answer in ["Here's the full list, thanks for the help!", "Hey! Could you grab the first half this week? I'll do the rest on Thursday.",
                       "Hi Sam, please order everything on the list for Tuesday. Let me know if anything is missing."] {
            #expect(Self.warns(answer, Self.draft(40)), "\(answer)")
        }
    }

    @Test func aFewLinesLeftOfManyAreStillMostOfItGone() {
        // Parts that share no words, so a line that's gone can't be taken for one that's there.
        let start = ["ba", "de", "fi", "go", "lu", "ma", "ne", "pi", "ro", "su"]
        let lines = (0..<98).map { "- \($0 + 11) \(start[$0 / 10])\(start[$0 % 10])kor" }
        let draft = "Parts for tuesday\n" + lines.joined(separator: "\n")
        for (left, warns) in [(20, true), (40, true), (49, false), (70, false)] {
            let answer = "Hi Sam,\n" + lines.prefix(left).joined(separator: "\n")
            #expect(Self.warns(answer, draft) == warns, "\(left) left")
        }
    }

    /// The greeting and the goodbye come back, and they say as much as the list did.
    @Test func aShortListInAnEmailIsMissedToo() {
        let answers = ["Hi Sam,\n\nHere are the things we need for Tuesday. Please let me know if you have any questions, and thank you for handling this promptly.",
                       "Hi Sam, I apologize for the late reply; it was a busy week. Please let me know if you have any questions, and thank you for your quick help.",
                       "Hi Sam, please order everything on the list for Tuesday. Let me know if you have any questions."]
        for n in [5, 6, 8] {
            for answer in answers { #expect(Self.warns(answer, Self.email(Self.parts(n))), "\(n) parts, \(answer)") }
        }
        // Two of eight are left, and the panel is told which ones aren't.
        let lost = MissingList.lost(from: "Hi Sam,\n\nCould you take the first two?\n- 11 brake pads\n- 12 oil filters\n\nThanks for handling this.", of: Self.email(Self.parts(8)))
        #expect(lost == LostLines(lines: Self.parts(8).dropFirst(2).map { "- \($0)" }, of: 8))
    }

    // MARK: - Nothing to warn about

    /// The same email with its list kept: as it was, in a sentence, a few to a line, or in other words.
    @Test func aShortListKeptInAnEmailIsNot() {
        let open = "Hi Sam,\n\nSorry for the late reply. ", close = " Let me know if you have any questions."
        let parts = Self.parts(6)
        for answer in [
            open + "For Tuesday we need \(parts.dropLast().joined(separator: ", ")) and \(parts.last!)." + close,
            open + "For Tuesday we need \(parts.joined(separator: " and "))." + close,
            open + "\(parts[0]), \(parts[1]).\n\(parts[2]), \(parts[3]).\n\(parts[4]), \(parts[5])." + close,
            // The email around it cut short, the list whole.
            parts.map { "- \($0)" }.joined(separator: "\n"),
            "Hi Sam, we need these: " + parts.joined(separator: "; ") + ".",
        ] {
            #expect(!Self.warns(answer, Self.email(parts)), "\(answer)")
        }
        let jobs = ["send the invoice", "book the meeting room", "ask Priya about lunch", "print the bagdes", "water the plants", "call the electritian"]
        for answer in [
            open + "We still have to invoice them, get a room, check lunch with Priya, print badges, water the plants and call an electrician." + close,
            // Not one word of the list is in it, and every line of it is.
            open + "Before then: billing, somewhere to sit, food, name tags, the greenery, the wiring." + close,
            // Nor one that isn't also in the greeting or the goodbye.
            open + "Before then: billing this week, somewhere to sit on Tuesday, food for the week, name tags for Tuesday, the greenery, the wiring." + close,
            "Billing.\nSomewhere to sit.\nFood.\nName tags.\nThe greenery.\nThe wiring.",
        ] {
            #expect(!Self.warns(answer, Self.email(jobs)), "\(answer)")
        }
        // Every word of it spelled wrong, and put right.
        let typos = ["cofee", "sugr", "bred", "mlik", "chese", "yogert"]
        #expect(!Self.warns(open + "We need:\n- coffee\n- sugar\n- bread\n- milk\n- cheese\n- yogurt\n" + close, Self.email(typos)))
        #expect(!Self.warns(open + "We need coffee, sugar, bread, milk, cheese and yogurt." + close, Self.email(typos)))
    }

    @Test func aListThatIsStillThereIsNot() {
        let n = 40, draft = Self.draft(n), parts = Self.parts(n)
        for answer in [
            draft,
            // Folded into one sentence with everything in it: what a tone is for.
            "Hi Sam, for Tuesday we need \(parts.dropLast().joined(separator: ", ")) and \(parts.last!). Call me if anything is missing.",
            // In other words and another order.
            "Hello Sam,\n\n" + parts.reversed().map { "• \($0.capitalized), please" }.joined(separator: "\n"),
            // Under headings, several to a line.
            stride(from: 0, to: n, by: 4).map { "Box \($0 / 4): " + parts[$0..<$0 + 4].joined(separator: ", ") }.joined(separator: "\n"),
            // Most of it: a pity, but not what the warning says.
            parts.prefix(23).map { "- \($0)" }.joined(separator: "\n"),
        ] {
            #expect(!Self.warns(answer, draft), "\(answer.prefix(80))")
        }
    }

    /// A few things to do, said as a person would say them.
    @Test func aShortListSaidAsSentencesIsNot() {
        let draft = "before friday:\n- send sam the invoice\n- book the room\n- ask priya about lunch\n- print badges\n- water the plants"
        for answer in [
            "Before Friday, please send Sam the invoice, book a room and ask Priya about lunch. Then print the badges and water the plants.",
            "Hey! Could you invoice Sam and sort out the room booking? Priya knows about lunch, the badges need printing and the plants want watering.",
            // One breath, nothing set apart: it looks like far less than it says.
            "Before Friday please send Sam the invoice then book the room then ask Priya about lunch then print the badges then water the plants",
        ] {
            #expect(!Self.warns(answer, draft), "\(answer)")
        }
    }

    /// Every line said in other words, and the email around it cut short. "Launch" is in both.
    @Test func aListInOtherWordsInAShorterEmailIsNot() {
        let draft = """
        Hi Alex,
        Sorry I missed your call earlier, I was stuck in a client meeting all morning and just got back to my desk.
        Before the launch on Friday, we still need to wrap up a few launch tasks:
        - send the bill for the launch
        - book a room for the launch
        - get food for the launch
        - make tags for the launch
        - check wifi for the launch
        Let me know if you have any questions, and thanks for helping out with this before Friday!
        """
        let items = ["Invoice the client for the launch", "Reserve a launch venue", "Arrange launch catering", "Print launch badges", "Verify launch connectivity"]
        func answer(_ list: String) -> String {
            "Hi Alex,\n\nApologies for missing your call earlier. Ahead of Friday's launch, please complete the following:\n\(list)\n\nPlease let me know if you have any questions."
        }
        for kept in [items.map { "- \($0)" }.joined(separator: "\n"), items.joined(separator: "\n"), items.joined(separator: ", ") + "."] {
            #expect(!Self.warns(answer(kept), draft), "\(kept)")
        }
        // Each with a word of the email's own: only the bullets say it's still the list.
        let its = ["Invoice the client", "Reserve somewhere for Friday", "Lunch for the morning", "Badges for every desk", "Connectivity questions"]
        #expect(!Self.warns(answer(its.map { "- \($0)" }.joined(separator: "\n")), draft))
        for left in ["", "- \(items[0])"] { #expect(Self.warns(answer(left), draft), "\(left)") }
    }

    static let days = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday"]
    static let jobs = ["see the dentist", "water the plants", "return the projector", "print the badges", "pay the florist"]

    /// A row of days, dates or numbers is said as a stretch of them, with nothing lost.
    @Test func aRowFoldedIntoOneIsNot() {
        let rooms = (1...6).map { "room \($0)" }, invoices = (2041...2046).map { "invoice \($0)" }
        let nine = Self.days.map { "\($0) 9am" }, may = (5...10).map { "\($0) May" }
        let open = Self.days.map { "\($0) from 10 to 4" } + ["Saturday from 10 to 1"]
        let months = ["January", "February", "March", "April", "May", "June"].map { "\($0) 2027" }
        for (items, said) in [(rooms, "Rooms 1 through 6 still need painting"), (rooms, "All six rooms still need painting"), (invoices, "Invoices 2041 to 2046 are still open"),
                              (nine, "I'm free Monday to Friday at 9am"), (nine, "I'm free every weekday at 9am"), (may, "I'm away from 5 to 10 May"),
                              (open, "We're open Monday to Friday from 10 to 4 and Saturday from 10 to 1"), (months, "It runs from January through June 2027")] {
            for draft in [Self.email(items), items.map { "- \($0)" }.joined(separator: "\n")] {
                for answer in ["\(said).", "Hi Sam, sorry for the late reply. \(said). Let me know if you have any questions."] {
                    #expect(!Self.warns(answer, draft), "\(answer)")
                }
            }
        }
        // Half of a list is days, and they're there; the other half isn't. That's not most of it.
        #expect(!Self.warns("Hi Sam, I'm free Monday to Friday at 9am. Let me know if you have any questions.", Self.email(nine + Self.jobs)))
    }

    /// A day or a month in a line that says more, or a person called April, hides nothing.
    @Test func whatThereIsToDoOnADayIsStillLookedFor() {
        let planned = zip(Self.days, Self.jobs).map { "\($0): \($1)" }
        let names = ["April", "Sam", "Priya", "May", "Wei", "Tomas", "Hannah"], tasks = ["send May her invoice", "march with the band", "call April", "book the van", "print badges", "june budget"]
        for (items, answer) in [(planned, "Let me know if you have any questions."), (planned, "I'm busy Monday to Friday. Let me know if you have any questions."),
                                (names, "These people are coming. Let me know if you have any questions."), (tasks, "Here is what we need for Tuesday. Thanks for handling this.")] {
            for draft in [Self.email(items), items.map { "- \($0)" }.joined(separator: "\n")] { #expect(Self.warns(answer, draft), "\(items[0]): \(answer)") }
        }
        for (items, answer) in [(planned, "On Monday I see the dentist, Tuesday is for the plants, the projector goes back on Wednesday, then the badges and the florist."),
                                (names, "April, Sam, Priya, May, Wei, Tomas and Hannah are coming."),
                                (tasks, "May needs her invoice, we march with the band, April wants a call, and there's the van, the badges and the budget for June.")] {
            #expect(!Self.warns("Hi Sam, sorry for the late reply. \(answer)", Self.email(items)), "\(answer)")
        }
    }

    @Test func fewerThanFiveLinesOrNoListIsNot() {
        #expect(!Self.warns(Self.lastLine, Self.draft(4)))
        for draft in [
            String(repeating: "We talked about the van, the keys and the forms for a long time. ", count: 40),
            // Lines that start with a number or a dash, and aren't a list.
            "9:30 call with sam\n10:15 the dentist\n11:45 lunch with priya\n13:00 the van\n14:30 school run\n16:00 swimming",
            "-5 on monday\n-7 on tuesday\n-3 on wednesday\n-1 on thursday\n-9 on friday\n-2 on saturday",
            "3.5 litres of milk\n2.5 kilos of flour\n1.5 metres of string\n4.5 metres of rope\n6.5 litres of paint",
        ] {
            #expect(!Self.warns("Sorry, I can't make it.", draft), "\(draft.prefix(40))")
        }
    }

    /// Lines that all say the same thing tell nobody which of them are gone.
    @Test func linesThatAreAllAlikeAreNot() {
        let draft = (1...12).map { _ in "- need this by friday please" }.joined(separator: "\n")
        #expect(!Self.warns("Could I have these before the weekend?", draft))
    }

    // MARK: - Through the whole check

    @Test func onlyTonesThatMeanToKeepEverythingWarn() async throws {
        let draft = Self.draft(40)
        let own = Mode(id: "custom-1", label: "Summary", instruction: "Sum it up in one line.")
        for mode in Mode.builtInTones where mode.id != Mode.concise.id {
            #expect(try await Self.run(draft, mode, answer: Self.lastLine).lostLines != nil, "\(mode.id)")
        }
        // Shorter is asked to cut, and a tone of someone's own may be asked for a summary.
        for mode in [Mode.concise, own] {
            #expect(try await Self.run(draft, mode, answer: Self.lastLine).lostLines == nil, "\(mode.id)")
        }
    }

    @Test func theAnswerIsShownAsItCame() async throws {
        let result = try await Self.run(Self.draft(40), .professional, answer: Self.lastLine)
        #expect(result.text == Self.lastLine && result.lostLines != nil)
        let whole = try await Self.run(Self.draft(40), .professional, answer: Self.draft(40))
        #expect(whole.lostLines == nil)
    }

    /// None of a translation's words are the draft's, so nothing can be told from them.
    @Test func aTranslationNeverWarns() async throws {
        #expect(try await Self.run(Self.draft(40), .professional, answer: Self.lastLine, foreign: true).lostLines == nil)
    }

    /// Fix keeps every line or says it couldn't finish (`WholeFix`): never an answer with a warning.
    @Test func fixNeverWarns() async throws {
        #expect(!MissingList.keepsEverything(.fix))
        #expect(try await Self.run(Self.draft(12), .fix, answer: Self.draft(12)).lostLines == nil)
        await #expect(throws: RewriteError.incomplete) { try await Self.run(Self.draft(12), .fix, answer: Self.lastLine) }
    }

    static func run(_ draft: String, _ mode: Mode, answer: String, foreign: Bool = false) async throws -> RewriteResult {
        let rewriter = Rewriter(generator: SaysThis(answer: answer), isForeign: { _ in foreign }, fixProtocol: .plain, partialIntervalMs: 0)
        for try await event in rewriter.run(draft, mode: mode) {
            if case .finished(let result) = event { return result }
        }
        throw CancellationError()
    }
}

/// A model that always gives the same answer.
private struct SaysThis: TextGenerator {
    let answer: String

    func stream(
        _ turns: [PromptTurn], temperature: Float, maxTokens: Int, cacheKey: String?,
        logitBiases: [(Int, Float)], sectionTokenId: Int?
    ) -> AsyncThrowingStream<TextStreamEvent, Error> {
        AsyncThrowingStream { c in
            c.yield(.text(answer))
            c.finish()
        }
    }
}
