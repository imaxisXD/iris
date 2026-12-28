import Foundation
import Testing
@testable import IrisCore

/// Professional skipped 27 sentences in a row of a long message, and the answer ended as any other
/// does. A warning that's wrong is worse than a missed one, so most of these are about not warning.
@Suite struct MissingTextTests {
    static let sentences = [
        "The printer sent the report this morning, and most pages look fine.", "Dana checked the numbers twice with the accountant.",
        "The big room downstairs is booked for the whole team.", "Sandwiches and fruit are enough for lunch on Tuesday.",
        "Nobody has mentioned the budget for the posters yet.", "The lift stopped between two floors for the third time.",
        "Sam offered to drive the boxes to the station.", "The weather forecast says rain on both days.",
        "Somebody forgot to lock the side door last night.", "The landlord still hasn't replied about the heating.",
        "Our neighbours are moving out at the end of summer.", "The new chairs have a scratch on the left arm.",
        "The library lets us use the hall for free.", "My brother doesn't mind sleeping on the sofa.",
        "The shorter route is closed on Sundays in winter.", "The colours on the website look far too dark.",
    ]
    /// `n` sentences, four to a paragraph.
    static func draft(_ s: [String] = sentences) -> String {
        stride(from: 0, to: s.count, by: 4).map { s[$0..<min($0 + 4, s.count)].joined(separator: " ") }.joined(separator: "\n\n")
    }
    static func lost(_ answer: String, _ draft: String = draft()) -> LostLines? { MissingText.lost(from: answer, of: draft) }

    // MARK: - Worth a warning

    @Test func sentencesThatAreGoneAreTold() {
        for gone in [4..<8, 0..<5, 9..<16] {
            let kept = Self.sentences.indices.filter { !gone.contains($0) }.map { Self.sentences[$0] }
            let lost = Self.lost(Self.draft(kept))
            #expect(lost?.lines == Self.sentences[gone].map { $0 } && lost?.of == 16 && lost?.sentences == true, "\(gone)")
        }
        // Here and there, not in a row.
        let everyThird = Self.sentences.enumerated().filter { $0.offset % 3 != 0 }.map(\.element)
        #expect(Self.lost(Self.draft(everyThird))?.lines.count == 6)
    }

    /// In a long answer most words are somewhere: they have to be in one place.
    @Test func itsWordsSomewhereElseArentTheSentence() {
        let gone = ["The report has the wrong address on the second page.", "Dana wants the van on Tuesday for the posters.",
                    "The team can use the hall for lunch and posters.", "The website has numbers from the landlord about last winter."]
        #expect(Self.lost(Self.draft(), Self.draft(Self.sentences + gone))?.lines == gone)
    }

    // MARK: - Not worth one

    @Test func theSameThingsInOtherWordsArent() {
        // Said again from nothing, and as long: no word of the draft is left, and nothing is missing.
        let other = Self.sentences.map { _ in "Quite another way of putting exactly those very same matters across here." }
        #expect(Self.lost(Self.draft(other)) == nil)
        // Shorter words for all of it.
        let brief = Self.sentences.map { $0.split(separator: " ").prefix(6).joined(separator: " ") + "." }
        #expect(Self.lost(Self.draft(brief)) == nil)
        // Two sentences made one, and one made two.
        let joined = stride(from: 0, to: 16, by: 2).map { Self.sentences[$0].dropLast() + ", and " + Self.sentences[$0 + 1] }
        #expect(Self.lost(joined.joined(separator: " ")) == nil)
        let split = Self.sentences.map { s in
            let words = s.split(separator: " ")
            return words.prefix(4).joined(separator: " ") + ". " + words.dropFirst(4).joined(separator: " ")
        }
        #expect(Self.lost(Self.draft(split)) == nil)
    }

    /// Tightening every sentence makes the room, and a few short ones said in other words look gone.
    @Test func aToneThatTightensEverythingAndRewordsAFewIsnt() {
        let tightened = [
            ("I just wanted to let you know that the printer sent the report this morning, and most of the pages in it look fine.",
             "The printer sent the report this morning, and most of the pages look fine."),
            ("Dana has already gone and checked the numbers twice together with the accountant from the other office.",
             "Dana checked the numbers twice with the accountant from the other office."),
            ("The big room that we have downstairs is now booked for the whole team for all of Tuesday.",
             "The big room downstairs is booked for the whole team on Tuesday."),
            ("We think that sandwiches and some fruit are going to be enough for lunch on that day.",
             "Sandwiches and some fruit should be enough for lunch that day."),
            ("So far nobody has really mentioned anything about the budget for the posters yet.",
             "Nobody has mentioned the budget for the posters yet."),
            ("The lift in the building stopped between two of the floors for the third time this month.",
             "The lift stopped between two floors for the third time this month."),
            ("Sam has very kindly offered to drive all of the boxes over to the station on Monday.",
             "Sam has offered to drive the boxes to the station on Monday."),
            ("The weather forecast that I looked at says there will be rain on both of the days.",
             "The weather forecast says there will be rain on both days."),
            ("It seems that somebody forgot to lock the side door again when they left last night.",
             "Somebody forgot to lock the side door again last night."),
            ("The landlord still hasn't actually replied to any of us about the heating in the hall.",
             "The landlord still hasn't replied about the heating in the hall."),
            ("Our neighbours have told us that they are moving out at the very end of the summer.",
             "Our neighbours are moving out at the end of the summer."),
            ("The new chairs that arrived last week all have a small scratch on the left arm.",
             "The new chairs all have a small scratch on the left arm."),
        ]
        let reworded = [
            ("That racket upstairs bugs everybody.", "The noise from above is a nuisance to all of us."),
            ("Gotta sort this mess quickly.", "This requires prompt attention."),
            ("Money's super tight right now.", "Our finances are limited at present."),
            ("Loads of folks moaned loudly.", "Many people have complained."),
        ]
        let all = tightened.indices.flatMap { i in i % 3 == 2 ? [tightened[i], reworded[i / 3]] : [tightened[i]] }
        let draft = all.map(\.0).joined(separator: " ")
        #expect(Self.lost(all.map(\.1).joined(separator: " "), draft) == nil)
        // The same answer without them is missing them.
        #expect(Self.lost(tightened.map(\.1).joined(separator: " "), draft)?.lines == reworded.map(\.0))
    }

    @Test func aTextThatSaidEverythingTwiceIsnt() {
        #expect(Self.lost(Self.draft(), Self.draft() + "\n\n" + Self.draft()) == nil)
    }

    @Test func aSentenceOrThreeIsnt() {
        for n in 0...3 { #expect(Self.lost(Self.draft(Array(Self.sentences.dropFirst(n)))) == nil, "\(n)") }
        // Four of a very long text are few.
        let start = ["ba", "de", "fi", "go", "lu", "ma", "ne", "pi"], end = ["kor", "lim", "sut", "wen"]
        let long = (0..<40).map { n in "Then " + end.map { "\(start[n / 8])\(start[n % 8])\($0)" }.joined(separator: " ") + "." }
        #expect(Self.lost(Self.draft(Array(long.dropFirst(4))), Self.draft(long)) == nil)
        #expect(Self.lost(Self.draft(Array(long.dropFirst(6))), Self.draft(long)) != nil)
    }

    @Test func aShortTextIsnt() {
        #expect(Self.lost("Thanks.", Self.draft(Array(Self.sentences.prefix(7)))) == nil)
        #expect(Self.lost("", "") == nil)
    }

    /// A list has a rule of its own, and says so in its own words.
    @Test func aListIsLeftToItsOwnRule() {
        #expect(Self.lost("Thanks.", Self.sentences.map { "- " + $0 }.joined(separator: "\n")) == nil)
    }

    /// The list came through, so its lines aren't something new the answer says instead.
    @Test func aListThatWasKeptHidesNoLoss() {
        let list = ["Fresh coffee beans from the corner roaster", "Two boxes of printer paper for upstairs", "New batteries for the meeting room clock",
                    "Oat milk and sparkling water for visitors", "A longer cable for the projector downstairs"]
            .map { "- " + $0 }.joined(separator: "\n")
        let kept = Self.draft(Array(Self.sentences.dropLast(5)))
        #expect(Self.lost(kept + "\n" + list, Self.draft() + "\n" + list)?.lines == Array(Self.sentences.suffix(5)))
        #expect(Self.lost(Self.draft() + "\n" + list, Self.draft() + "\n" + list) == nil)
    }

    @Test func aPointInsideAWordEndsNoSentence() {
        #expect(MissingText.sentences(in: "It is 3.5 metres. He said \u{201C}go.\u{201D} Then f.lux ran!  Why? ")
            == ["It is 3.5 metres.", "He said \u{201C}go.\u{201D}", "Then f.lux ran!", "Why?"])
    }

    // MARK: - Through the whole check

    @Test func onlyTonesThatMeanToKeepEverythingWarn() async throws {
        let answer = Self.draft(Array(Self.sentences.prefix(9)))
        for mode in Mode.builtInTones where mode.id != Mode.concise.id {
            let result = try await MissingListTests.run(Self.draft(), mode, answer: answer)
            #expect(result.lostLines?.lines.count == 7 && result.text == answer, "\(mode.id)")
        }
        let own = Mode(id: "custom-1", label: "Summary", instruction: "Sum it up in one line.")
        for mode in [Mode.concise, own] {
            #expect(try await MissingListTests.run(Self.draft(), mode, answer: answer).lostLines == nil, "\(mode.id)")
        }
        #expect(try await MissingListTests.run(Self.draft(), .professional, answer: answer, foreign: true).lostLines == nil)
        #expect(try await MissingListTests.run(Self.draft(), .professional, answer: Self.draft()).lostLines == nil)
    }
}
