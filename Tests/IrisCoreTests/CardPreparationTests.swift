import Foundation
import Testing
@testable import IrisCore

@Suite struct CardPreparationTests {
    /// The tokens in each guess checked at once by a list of shapes: the guess and the word before it.
    private func guessSizes(_ shapes: [CardPreparation.Shape]) -> Set<Int> {
        Set(shapes.filter { $0.guess > 0 }.map { $0.guess + 1 })
    }

    private func shapes(outputsMax: Int = 32, quick: Bool = true) -> [CardPreparation.Shape] {
        CardPreparation.shapes(outputsMax: outputsMax, quick: quick)
    }

    @Test func everyLengthOfGuessHasItsPrograms() {
        for outputsMax in [16, 32] {
            for quick in [true, false] {
                let sizes = guessSizes(shapes(outputsMax: outputsMax, quick: quick))
                // Each of these is a program of its own: a load built none of them.
                #expect(sizes.isSuperset(of: 2 ... CardPreparation.exactSizes))
                // Above them it goes by size: up to 16, up to 32.
                for tokens in 9 ... outputsMax {
                    #expect(sizes.contains { $0 >= tokens && $0 / 2 < tokens }, "nothing for \(tokens) tokens")
                }
                // Never more answers at once than a session gives.
                #expect(sizes.allSatisfy { $0 <= outputsMax })
            }
        }
    }

    /// After exactly these, every read of up to 512 tokens and every guess of up to 31 words built
    /// nothing more, whatever was in memory (counted on NVIDIA's and AMD's programs, with Tiny and
    /// Fast). So change one only after counting again.
    @Test func theListIsTheOneThatWasCounted() {
        func written(_ shapes: [CardPreparation.Shape]) -> String {
            shapes.map { "\($0.goesOn ? "." : "")\($0.read)+\($0.guess)\($0.heldBack ? "h" : "")" }.joined(separator: " ")
        }
        let reads = "512+0 .128+0 .56+0 64+0", long = "1024+0 .64+0 .32+0 .16+0 .1+7 .1+15"
        let rest = "1+15 1+31 1+1 1+2 1+3 1+4 1+5 1+6 1+7 1+0h"
        #expect(written(shapes()) == "\(reads) \(long) \(rest)")
        #expect(written(shapes(quick: false)) == "\(reads) \(rest)")
    }

    @Test func aFixPicksItsWordsAnotherWay() {
        #expect(shapes().contains { $0.heldBack })
        #expect(shapes(quick: false).contains { $0.heldBack })
    }

    /// Whichever session ran it picks that way from then on: whatever came after it would build the
    /// programs of a Fix's picking and not its own.
    @Test func thatOtherWayComesLast() {
        for quick in [true, false] {
            let list = shapes(quick: quick)
            #expect(list.filter(\.heldBack).count == 1)
            #expect(list.last?.heldBack == true)
        }
    }

    /// The side-by-side sessions start at the end while the main one reads at the front. Two that need
    /// the same program wait for each other, and only the small guesses share none with the reads.
    @Test func theSmallGuessesAreWhereTheHelpersStart() {
        for quick in [true, false] {
            let tail = shapes(quick: quick).filter { !$0.heldBack }.suffix(CardPreparation.exactSizes - 1)
            #expect(Set(tail.map { $0.guess + 1 }) == Set(2 ... CardPreparation.exactSizes))
            #expect(tail.allSatisfy { $0.read == 1 && !$0.goesOn })
        }
    }

    /// `iris_session_prepare` refuses a list that doesn't fit the session every load begins with.
    @Test func theListFitsTheFirstSession() {
        #expect(shapes().first?.goesOn == false)
        var held = 0
        for shape in shapes() {
            held = (shape.goesOn ? held : 0) + shape.read + shape.guess + 1
            #expect(held <= LlamaContextPlan.initialDynamicContextTokens)
        }
        #expect(shapes().contains { $0.read >= CardPreparation.longMemory })
    }

    /// Slow cards read a few hundred tokens a second: the list for them stays short.
    @Test func aSlowCardIsAskedForLess() {
        let slow = shapes(quick: false).map { $0.read + $0.guess }.reduce(0, +)
        #expect(slow < 1000)
        #expect(!shapes(quick: false).contains { $0.read >= CardPreparation.longMemory })
    }

    @Test func aCardIsPreparedOnceAndAgainWhenItWasInterrupted() {
        let new = CardPreparation.Record(driver: "one")
        #expect(CardPreparation.isNeeded(new, firstWordSeconds: 0.05))
        #expect(CardPreparation.isNeeded(new.begun, firstWordSeconds: 0.05))   // closed in the middle
        #expect(!CardPreparation.isNeeded(new.done, firstWordSeconds: 0.05))
        #expect(!CardPreparation.isNeeded(new.begun.begun.done, firstWordSeconds: 0.05))
    }

    @Test func aCardThatForgotIsPreparedOnceMoreAndASlowOneIsNotEveryTime() {
        let prepared = CardPreparation.Record(driver: "one").done
        #expect(CardPreparation.isNeeded(prepared, firstWordSeconds: 7))
        #expect(!CardPreparation.isNeeded(prepared.done, firstWordSeconds: 7))
    }

    /// The processor would have to read everything too: longer than what it saves.
    @Test func aCardWithPartOfTheModelIsLeftAsItIs() {
        #expect(!CardPreparation.asksDriver(.init(), wholeModel: false, firstWordSeconds: 0.05))
        #expect(!CardPreparation.asksDriver(.init(driver: "one", finished: 1), wholeModel: false, firstWordSeconds: 7))
    }

    /// The next driver couldn't be told from this one, and would count as prepared.
    @Test func aDriverThatDoesNotSayWhoItIsIsLeftAsItIs() {
        #expect(!CardPreparation.isNeeded(.init(), firstWordSeconds: 0.05))
        #expect(!CardPreparation.isNeeded(CardPreparation.Record(driver: "one").done.under(""), firstWordSeconds: 7))
    }

    /// Asking takes a quarter of a second, on every start there will ever be.
    @Test func aPreparedCardIsNotAskedWhoItsDriverIs() {
        let new = CardPreparation.Record(driver: "one")
        #expect(!CardPreparation.asksDriver(new.done, wholeModel: true, firstWordSeconds: 0.3))
        #expect(CardPreparation.asksDriver(.init(), wholeModel: true, firstWordSeconds: 0.3))
        #expect(CardPreparation.asksDriver(new.begun, wholeModel: true, firstWordSeconds: 0.3))
        #expect(!CardPreparation.asksDriver(new.begun.begun.begun, wholeModel: true, firstWordSeconds: 0.3))   // left alone
    }

    /// The new one has to build the first word's programs too, and that's slow enough to see.
    @Test func aNewDriverIsPreparedAgain() {
        let new = CardPreparation.Record(driver: "one")
        for before in [new.done, new.done.done, new.begun.begun.begun] {
            #expect(CardPreparation.asksDriver(before, wholeModel: true, firstWordSeconds: 2))
            let after = before.under("two")
            #expect(after == CardPreparation.Record(driver: "two"))
            #expect(CardPreparation.isNeeded(after, firstWordSeconds: 2))
            #expect(before.under("one") == before)
        }
        #expect(!CardPreparation.isNeeded(new.done.under("one"), firstWordSeconds: 2))
    }

    /// Whatever ends the helper in the middle must not end it at every start for good.
    @Test func aCardThatNeverGetsThroughIsLeftAlone() {
        var record = CardPreparation.Record(driver: "one")
        var tries = 0
        while CardPreparation.isNeeded(record, firstWordSeconds: 0.05), tries < 50 {
            record = record.begun
            tries += 1
        }
        #expect(tries == 3)
    }

    /// Given up on and now tried again: it has to show it can, one at a time, not be used unprepared.
    @Test func aCardOnTrialGetsOneMoreGo() {
        let new = CardPreparation.Record(driver: "one")
        let tired = new.begun.begun.begun
        #expect(!CardPreparation.isNeeded(tired, firstWordSeconds: 0.05))
        #expect(CardPreparation.isNeeded(tired.onceMore, firstWordSeconds: 0.05))
        #expect(atOnce(tired.onceMore, cores: 16) == 1)
        #expect(!CardPreparation.isNeeded(tired.onceMore.begun, firstWordSeconds: 0.05))
        for other in [new, new.begun, new.done, new.done.done] { #expect(other.onceMore == other) }
    }

    private func atOnce(_ record: CardPreparation.Record, cores: Int, threads: Int? = nil, freeMB: UInt64 = 6000) -> Int {
        CardPreparation.atOnce(
            record, cores: cores, threads: threads ?? cores,
            room: CardPreparation.room(freeBytes: freeMB << 20, totalBytes: 8000 << 20))
    }

    @Test func afterAPreparationThatNeverFinishedItGoesOneAtATime() {
        let new = CardPreparation.Record(driver: "one")
        #expect([1, 2, 3, 4, 8, 32].map { atOnce(new, cores: $0) } == [1, 2, 2, 3, 4, 4])
        #expect([1, 2, 4].map { atOnce(new, cores: $0, threads: $0 * 2) } == [1, 3, 4])
        #expect(atOnce(new.begun, cores: 16) == 1)
        #expect(atOnce(new.begun.done, cores: 16) == 4)
    }

    /// llama.cpp can crash when the card runs out of memory: a nearly full one is left as it is.
    @Test func aNearlyFullCardIsNotPrepared() {
        func room(_ freeMB: UInt64, of totalMB: UInt64 = 8000) -> Int {
            CardPreparation.room(freeBytes: freeMB << 20, totalBytes: totalMB << 20)
        }
        #expect([0, 100, 511, 512, 768, 1024].map { room($0) } == [0, 0, 0, 1, 2, 3])
        #expect(room(8000) == 0)   // the driver doesn't say
        #expect(room(0, of: 0) == 0)   // no card
        let new = CardPreparation.Record()
        #expect([512, 768, 1024, 1280, 4000].map { atOnce(new, cores: 16, freeMB: $0) } == [1, 2, 3, 4, 4])
    }

    @Test func whatIsRememberedReadsBack() {
        for record in [CardPreparation.Record(driver: "0f"), .init(driver: "0f", unfinished: 2), .init(driver: "0f", finished: 1),
                       .init(driver: "0f", unfinished: 1, finished: 1)] {
            #expect(CardPreparation.Record(text: record.text) == record)
        }
        for damaged in ["", "1", "0 1", "a b c", "1 2 3 4", "-1 0 0f"] {
            #expect(CardPreparation.Record(text: damaged) == nil)
        }
    }
}
