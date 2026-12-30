import Foundation
import Synchronization
import Testing
@testable import IrisCore

@Suite struct ProtectorTests {
    @Test func aPlaceholderTheWriterTypedSurvives() throws {
        let protector = Protector()
        for draft in [
            "@bob see {{1}} please",
            "{{1}} and {{1}} then @a",
            "`x {{7}} y` and @a with {{2}}",
            "{{2}} {{1}}",
            "{{0}} and {{1}}",
            "`{{5}}` {{1}}",
        ] {
            let masked = protector.mask(draft)
            #expect(try protector.restore(masked.text, from: masked) == draft)
        }
    }

    @Test func swallowedPlaceholderIndexCannotBeHallucinatedBackIn() throws {
        let protector = Protector()
        let masked = protector.mask("`{{5}}` hello")
        // {{1}} was swallowed inside the code span {{2}}; restoring output where the model
        // invents {{1}} must not substitute "{{5}}" for it.
        #expect(masked.text == "{{2}} hello")
        #expect(protector.restoringWhatsThere("{{2}} {{1}} hello", from: masked) == "`{{5}}` {{1}} hello")
    }

    let protector = Protector(glossary: ["Northwind", "OKR"])

    @Test func masksSlackTokensAndGlossary() throws {
        let input = "@ravi.k pls check #orders-team :eyes: https://example.com/x. `npm run build` for Northwind OKR"
        let masked = protector.mask(input)
        #expect(!masked.text.contains("@ravi"))
        #expect(!masked.text.contains("#orders-team"))
        #expect(!masked.text.contains(":eyes:"))
        #expect(!masked.text.contains("https://"))
        #expect(!masked.text.contains("npm run"))
        #expect(!masked.text.contains("Northwind"))
        #expect(!masked.text.contains("OKR"))
        // Trailing period stays outside the URL placeholder.
        #expect(masked.text.contains("}}."))
        #expect(try protector.restore(masked.text, from: masked) == input)
    }

    @Test func mentionDoesNotSwallowTrailingPunctuation() {
        let masked = protector.mask("thanks @ravi.")
        #expect(masked.originals == ["@ravi"])
        #expect(masked.text == "thanks {{1}}.")
    }

    @Test func rejectsDroppedOrDuplicatedPlaceholders() {
        let masked = protector.mask("ask @ravi and @meera")
        #expect(throws: Protector.RestoreError.self) { try protector.restore("ask {{1}} and someone", from: masked) }
        #expect(throws: Protector.RestoreError.self) { try protector.restore("{{1}} {{1}} {{2}}", from: masked) }
    }

    @Test func restoresTwoDigitPlaceholdersSafely() throws {
        let input = (1...12).map { ":e\($0):" }.joined(separator: " ")
        let masked = protector.mask(input)
        #expect(masked.originals.count == 12)
        #expect(try protector.restore(masked.text, from: masked) == input)
    }

    @Test func emailsAreNotMentions() {
        let masked = protector.mask("mail a@b.com")
        #expect(masked.originals == ["a@b.com"])
    }

    // Found by the Tear models in iris-tear/: the streamed text must restore like the whole text.
    @Test func streamRestoreAfterARewriteKeepsNoBraceCommitted() {
        let masked = protector.mask("ask @ann about `make build`")
        var restorer = Protector.StreamRestorer(masked: masked)
        _ = restorer.restore("{{{2}}")
        // A preamble stripped off the front leaves the same first byte: "{{2}}" is still whole.
        #expect(restorer.restore("{{2}}") == protector.restoringWhatsThere("{{2}}", from: masked))
        #expect(restorer.restore("{{2}}") == "@ann")
    }

    @Test func streamRestoreWaitsForAZeroPaddedPlaceholderToClose() {
        let masked = protector.mask("ask @ann about `make build`")
        let padded = "{{" + String(repeating: "0", count: 20) + "1"
        var restorer = Protector.StreamRestorer(masked: masked)
        _ = restorer.restore(padded)
        #expect(restorer.restore(padded + "}}") == "`make build`")
        var deltas = Protector.StreamRestorer(masked: masked)
        _ = deltas.appendDelta(padded)
        #expect(deltas.appendDelta("}}") == "`make build`")
    }
}

@Suite struct WordDiffTests {
    @Test func groupsAdjacentChanges() {
        let segments = WordDiff.diff("and its look fine", "and it looks fine")
        #expect(segments == [.same("and "), .removed("its look"), .added("it looks"), .same(" fine")])
    }

    @Test func keepsApostropheWords() {
        #expect(WordDiff.tokenize("it's don’t") == ["it's", " ", "don’t"])
    }

    /// The app's own tests cut these answers with its `diff` and are held to the same file, so what
    /// they prove is true of a real answer too.
    @Test func matchesWhatTheAppIsTestedWith() throws {
        struct Case: Decodable { let from, to: String; let segments: [[String]] }
        let file = URL(fileURLWithPath: #filePath).deletingLastPathComponent().appendingPathComponent("../Fixtures/word-diff.json")
        let all = try JSONDecoder().decode([Case].self, from: Data(contentsOf: file))
        #expect(all.count > 10)
        for c in all {
            let ours = WordDiff.diff(c.from, c.to).map { segment -> [String] in
                switch segment {
                case .same(let s): ["same", s]
                case .removed(let s): ["removed", s]
                case .added(let s): ["added", s]
                }
            }
            #expect(ours == c.segments, "\(c.from) → \(c.to)")
        }
    }

    @Test func hugeDivergentDiffFallsBackWithoutAllocatingGiantTable() {
        let old = String(repeating: "a,", count: 2500)
        let new = String(repeating: "b;", count: 2500)
        let segments = WordDiff.diff(old, new)
        let reconstructedOld = segments.compactMap { seg -> String? in
            switch seg { case .same(let s), .removed(let s): s; case .added: nil }
        }.joined()
        let reconstructedNew = segments.compactMap { seg -> String? in
            switch seg { case .same(let s), .added(let s): s; case .removed: nil }
        }.joined()
        #expect(reconstructedOld == old)
        #expect(reconstructedNew == new)
    }
}

@Suite struct FixGuardTests {
    @Test func unchanged() {
        let v = FixGuard.evaluate(original: "Can you review this?", corrected: "Can you review this?")
        #expect(v.kind == .unchanged)
    }

    @Test func minorFix() {
        let v = FixGuard.evaluate(original: "i have checked the PR and its look fine",
                                  corrected: "I have checked the PR and it looks fine")
        #expect(v.kind == .minor)
        #expect(v.changedWords == 3)
    }

    @Test func heavyRewriteIsFlagged() {
        let v = FixGuard.evaluate(original: "can you check the order status today",
                                  corrected: "Would you kindly verify the current state of the purchase at your earliest convenience?")
        #expect(v.kind == .heavy)
    }

    @Test func droppingMostOfAMessageIsFlagged() {
        let v = FixGuard.evaluate(original: "please send the full report to the client before friday evening ok",
                                  corrected: "please send report ok")
        #expect(v.kind == .heavy)
        #expect(v.changedWords == 8)
    }

    @Test func aLeadInTheWriterTypedStays() {
        #expect(FixGuard.clean("Output: looks wrong on page 2", keeping: "Output: looks wrong on page 2") == "Output: looks wrong on page 2")
        #expect(FixGuard.clean("Output: it looks fine", keeping: "its look fine") == "it looks fine")
    }

    @Test func keepsOuterWhitespace() {
        let v = FixGuard.evaluate(original: "its fine\n", corrected: "it's fine")
        #expect(v.text == "it's fine\n")
        #expect(v.changedWords == 1)
    }
}

/// Answers each attempt in turn with the next of `outputs` (the last one again after that).
final class FakeGenerator: TextGenerator, @unchecked Sendable {
    let outputs: [String]
    private let lock = NSLock()
    private var calls = 0
    init(outputs: [String]) { self.outputs = outputs }

    func stream(
        _ turns: [PromptTurn], temperature: Float, maxTokens: Int, cacheKey: String?,
        logitBiases: [(Int, Float)], sectionTokenId: Int?
    ) -> AsyncThrowingStream<TextStreamEvent, Error> {
        let index = lock.withLock { defer { calls += 1 }; return min(calls, outputs.count - 1) }
        let output = outputs[index]
        return AsyncThrowingStream { c in
            for word in output.split(separator: " ", omittingEmptySubsequences: false) { c.yield(.text(String(word) + " ")) }
            c.finish()
        }
    }
}

@Suite struct RewriterTests {
    #if canImport(NaturalLanguage)
    @Test func fixKeepsFrenchSpacesOnlyAtMatchingMarks() async throws {
        for gap in [" ", "\u{00a0}", "\u{202f}"] {
            let text = "Ça va\(gap)? Merci\(gap)!"
            let rewriter = Rewriter(generator: FakeGenerator(outputs: ["Ça va? Merci!"]))
            let result = try await rewriter.check(text, mode: .fix)
            #expect(result.text == text)
            #expect(result.verdict == .unchanged)
            #expect(result.segments == [.same(text)])
        }
        let draft = "Bonjour! Ça va ? How are you ? Merci !"
        #expect(Rewriter.guarded("Bonjour! Ça va? How are you? Merci?", original: draft) == "Bonjour! Ça va ? How are you? Merci?")
        #expect(Rewriter.guarded("Merci !", original: "Merci\u{202f}!") == "Merci\u{202f}!")
        #expect(Rewriter.guarded("Tu es sérieux ?!", original: "Tu es sérieux !") == "Tu es sérieux ?!")
        #expect(Rewriter.guarded("On se voit à 14.30?", original: "On se voit à 14.30 ?") == "On se voit à 14.30 ?")
        #expect(Rewriter.guarded("On se voit à 14:30?", original: "On se voit à 14.30 ?") == "On se voit à 14:30 ?")
        #expect(Rewriter.guarded("Bonjour! Ça va?", original: "Bonjour!! Ça va ?") == "Bonjour! Ça va ?")
        let padded = "\nÇa va ?"
        let rewriter = Rewriter(generator: FakeGenerator(outputs: ["Ça va?"]))
        #expect(try await rewriter.check(padded, mode: .fix).text == padded)
        #expect(Rewriter.guarded("Bonjour, ça va? Tu vas bien?", original: "Bonjour. Ça va ?") == "Bonjour, ça va? Tu vas bien?")
        #expect(Rewriter.guarded("Bonjour. Comment ça va?", original: "Bonjour, comment ça va ?") == "Bonjour. Comment ça va ?")
        for message in ["The build passed. Excellent", "We shipped it. Bravo", "That looks great. Super", "Are you sure? Impossible", "Any thoughts? Comment"] {
            #expect(Rewriter.guarded(message + "!", original: message + " !") == message + "!")
        }
        #expect(Rewriter.guarded("Bonjour ! Comment ça va?", original: "Bonjour. Comment ça va ?") == "Bonjour ! Comment ça va ?")
        for answer in ["Ça va??", "Ça va? How are you?", "Ça va? Tu vas bien?", "How are you?"] {
            #expect(Rewriter.guarded(answer, original: "Ça va ?") == answer)
        }
        let split = "Tu viens demain? On se voit ce soir?"
        #expect(Rewriter.guarded(split, original: "Tu viens ce soir\u{202f}?") == split)
    }
    #endif

    @Test func fixCanCloseAnEnglishSpaceBeforePunctuation() async throws {
        let rewriter = Rewriter(generator: FakeGenerator(outputs: ["how are you?"]))
        #expect(try await rewriter.check("how are you ?", mode: .fix).text == "how are you?")
    }

    @Test func fixRestoresMentionsAndDiffs() async throws {
        let rewriter = Rewriter(generator: FakeGenerator(outputs: ["{{1}} it looks fine"]))
        var result: RewriteResult?
        for try await event in rewriter.run("@ravi its look fine", mode: .fix) {
            if case .finished(let r) = event { result = r }
        }
        #expect(result?.text == "@ravi it looks fine")
        #expect(result?.verdict == .minor)
    }

    @Test func retriesWhenPlaceholderDropped() async throws {
        let rewriter = Rewriter(generator: FakeGenerator(outputs: ["it looks fine", "{{1}} it looks fine"]))
        var result: RewriteResult?
        for try await event in rewriter.run("@ravi its look fine", mode: .fix) {
            if case .finished(let r) = event { result = r }
        }
        #expect(result?.text == "@ravi it looks fine")
    }

    @Test func failsSafeWhenPlaceholdersLost() async {
        let rewriter = Rewriter(generator: FakeGenerator(outputs: ["it looks fine"]))
        await #expect(throws: RewriteError.lostProtectedText) {
            for try await _ in rewriter.run("@ravi its look fine", mode: .fix) {}
        }
    }

    @Test func stripsWrappersTheModelAdds() async throws {
        let rewriter = Rewriter(generator: FakeGenerator(outputs: ["Corrected: \"it's fine\""]))
        let result = try await rewriter.check("its fine\n", mode: .fix)
        #expect(result.text == "it's fine\n")
    }

    @Test func rejectsCombiningMarkFloodWithinGraphemeCap() async {
        // 500 graphemes each carrying 60 combining marks = 30,500 scalars (> 24,000 cap).
        let zalgo = String(repeating: "a" + String(repeating: "\u{0301}", count: 60), count: 500)
        #expect(zalgo.count == 500)
        let rewriter = Rewriter(generator: FakeGenerator(outputs: ["ok"]))
        await #expect(throws: RewriteError.tooLong(limit: Rewriter.maxInputCharacters)) {
            _ = try await rewriter.check(zalgo, mode: .fix)
        }
    }

    @Test func keepsQuotesTheWriterTyped() async throws {
        let rewriter = Rewriter(generator: FakeGenerator(outputs: ["\"Ship it.\""]))
        #expect(try await rewriter.check("\"ship it.\"", mode: .fix).text == "\"Ship it.\"")
    }

    @Test func translatesADraftInAnotherLanguage() async throws {
        let rewriter = Rewriter(generator: FakeGenerator(outputs: ["The order will arrive by tomorrow"]),
                                isForeign: { _ in true })
        let fix = try await rewriter.check("order kal tak aa jayega", mode: .fix)
        #expect(fix.translated)
        #expect(fix.verdict == nil)  // nothing in common with the draft to measure
        let tone = try await rewriter.check("order kal tak aa jayega", mode: .friendly)
        #expect(tone.translated)
    }

    @Test func countsChangedWordsFromTheDiff() async throws {
        let rewriter = Rewriter(generator: FakeGenerator(outputs: ["I have checked the PR and it looks fine"]))
        #expect(try await rewriter.check("i have checked the PR and its look fine", mode: .fix).changedWords == 3)
    }

    @Test func languageCheckGetsMaskedText() async throws {
        actor Seen { var text = ""; func set(_ t: String) { text = t } }
        let seen = Seen()
        let rewriter = Rewriter(generator: FakeGenerator(outputs: ["{{1}} it looks fine"]),
                                isForeign: { await seen.set($0); return false })
        _ = try await rewriter.check("@ravi its look fine", mode: .fix)
        #expect(await seen.text == "{{1}} its look fine")
    }

    @Test func stripsThinkingBlocks() {
        #expect(Rewriter.stripThinking("<think>hmm</think>Hello") == "Hello")
        #expect(Rewriter.stripThinking("reasoning here</think>Hello") == "Hello")
    }

    @Test func rejectsVeryLongInput() async {
        let rewriter = Rewriter(generator: FakeGenerator(outputs: ["ok"]))
        let long = String(repeating: "word ", count: 2000)
        await #expect(throws: RewriteError.tooLong(limit: Rewriter.maxInputCharacters)) {
            _ = try await rewriter.perform(long, mode: .fix) { _ in }
        }
    }

    // Run the actual watchdog at exact instants. A busy runner can delay both a
    // scheduled token and the timeout task by more than the entire token budget.
    @Test func streamDeadlinesFollowTokensButNeverPassTheHardCap() {
        let start = ContinuousClock.now
        func remaining(_ watch: Rewriter.StreamWatch, _ seconds: Int) -> Duration? {
            watch.remaining(now: start + .seconds(seconds), firstToken: .seconds(4), stall: .seconds(6), hardCap: .seconds(16))
        }
        let silent = Rewriter.StreamWatch(now: start)
        #expect(remaining(silent, 3) == .seconds(1))
        #expect(remaining(silent, 4) == nil)

        let active = Rewriter.StreamWatch(now: start)
        active.noteToken(at: start + .seconds(2))
        #expect(remaining(active, 5) == .seconds(3))
        active.noteToken(at: start + .seconds(7))
        #expect(remaining(active, 8) == .seconds(5))
        let stalled = Rewriter.StreamWatch(now: start)
        stalled.noteToken(at: start + .seconds(2))
        #expect(remaining(stalled, 8) == nil)
        active.noteToken(at: start + .seconds(12))
        #expect(remaining(active, 15) == .seconds(1))
        #expect(remaining(active, 16) == nil)
    }

    @Test(.timeLimit(.minutes(1)), arguments: [FixProtocol.plain, .hybridEdit(.qwen35Fast)])
    func activeStreamFinishesPastFirstTokenDeadline(_ format: FixProtocol) async throws {
        final class SlowStream: TextGenerator, StreamClock {
            let start = ContinuousClock.now
            let elapsed = Mutex(Duration.zero)
            let tokens = AsyncThrowingStream<TextStreamEvent, Error>.makeStream()
            let partial = AsyncStream<Void>.makeStream()

            var now: ContinuousClock.Instant { start + elapsed.withLock { $0 } }
            var minimumResolution: Duration { .nanoseconds(1) }

            func stream(
                _ turns: [PromptTurn], temperature: Float, maxTokens: Int, cacheKey: String?,
                logitBiases: [(Int, Float)], sectionTokenId: Int?
            ) -> AsyncThrowingStream<TextStreamEvent, Error> { tokens.stream }

            func sleep(until deadline: ContinuousClock.Instant, tolerance: Duration?) async throws {
                if now == start {
                    // Let the real generation loop process the token before waking the watchdog.
                    elapsed.withLock { $0 = deadline - start - .seconds(1) }
                    tokens.continuation.yield(.text("Hello"))
                    var seen = partial.stream.makeAsyncIterator()
                    _ = await seen.next()
                    elapsed.withLock { $0 = deadline - start }
                } else {
                    // Only a refreshed deadline lets us get here. Finish during the next wait.
                    elapsed.withLock { $0 += .seconds(1) }
                    tokens.continuation.yield(.text(" there."))
                    tokens.continuation.finish()
                    // Finishing the answer cancels this wait without any wall-clock delay.
                    for await _ in partial.stream {}
                }
                try Task.checkCancellation()
            }
        }

        let stream = SlowStream()
        var rewriter = Rewriter(generator: stream, fixProtocol: format)
        rewriter.streamClock = stream
        let answer = try await rewriter.perform("hello there", mode: .fix) { _ in
            stream.partial.continuation.yield()
        }
        #expect(answer.text == "Hello there.")
    }

    private struct Stalled: TextGenerator {
        var first: String?

        func stream(
            _ turns: [PromptTurn], temperature: Float, maxTokens: Int, cacheKey: String?,
            logitBiases: [(Int, Float)], sectionTokenId: Int?
        ) -> AsyncThrowingStream<TextStreamEvent, Error> {
            AsyncThrowingStream { continuation in
                if let first { continuation.yield(.text(first)) }
                // No finish. Only cancellation can end this stream.
            }
        }
    }

    @Test(.timeLimit(.minutes(1)), arguments: [nil, "Hi"] as [String?])
    func aStalledStreamTimesOutBeforeOrAfterTheFirstToken(_ first: String?) async {
        let rewriter = Rewriter(generator: Stalled(first: first), timeLimitScale: 0.01)
        await #expect(throws: RewriteError.timedOut) {
            _ = try await rewriter.perform("hi there", mode: .fix) { _ in }
        }
    }

    @Test func rewriterCancellationNeverReturnsPartialResult() async throws {
        let rewriter = Rewriter(generator: Stalled(first: "Hi"))
        let (partials, signal) = AsyncStream<String>.makeStream()
        let task = Task {
            defer { signal.finish() }
            return try await rewriter.perform("hi there", mode: .fix) { signal.yield($0) }
        }
        defer { task.cancel() }
        var iterator = partials.makeAsyncIterator()
        try #require(await iterator.next() == "Hi")
        task.cancel()
        await #expect(throws: CancellationError.self) { try await task.value }
    }

    @Test func cacheKeyIgnoresUserTextButNotInstructions() {
        let a = Rewriter.cacheKey(for: Rewriter.turns(for: "one", mode: .fix), mode: .fix)
        let b = Rewriter.cacheKey(for: Rewriter.turns(for: "two", mode: .fix), mode: .fix)
        #expect(a == b)
        let tone = Mode.builtInTones[0]
        let edited = Mode(id: tone.id, label: tone.label, instruction: tone.instruction + " More.")
        #expect(Rewriter.cacheKey(for: Rewriter.turns(for: "x", mode: tone), mode: tone)
                != Rewriter.cacheKey(for: Rewriter.turns(for: "x", mode: edited), mode: edited))
    }

    // Found by the Tear models in iris-tear/: once a tone streams past its first 64 bytes it takes a
    // fast path, and every partial must still be what cleaning the whole output so far gives.
    @Test(arguments: [
        ["\u{3000}", "\n"],  // an ideographic space at a line's end, then the line break
        ["\u{00A0}", " "],  // a no-break space, then a space
        ["```"],  // a closing fence the cleaner stripped as a wrapper, until words follow it
    ])
    func toneStreamPartialsMatchCleaningTheWholeOutput(_ middle: [String]) async throws {
        struct Scripted: TextGenerator {
            let pieces: [String]
            func stream(
                _ turns: [PromptTurn], temperature: Float, maxTokens: Int, cacheKey: String?,
                logitBiases: [(Int, Float)], sectionTokenId: Int?
            ) -> AsyncThrowingStream<TextStreamEvent, Error> {
                AsyncThrowingStream { c in
                    for p in pieces { c.yield(.text(p)) }
                    c.finish()
                }
            }
        }
        let line = "Thanks for the quick update on the release plan for today"
        let start = middle == ["```"] ? ["```", line, line] : [line, line]
        let pieces = start + middle + [line]
        let rewriter = Rewriter(generator: Scripted(pieces: pieces), partialIntervalMs: 0)
        var last = ""
        for try await event in rewriter.run(line, mode: .friendly) {
            if case .partial(let s) = event { last = s }
        }
        #expect(last == Rewriter.answer(in: pieces.joined(), mode: .friendly, draft: line))
    }
}

@Suite struct OffTaskTests {
    @Test func dropsReasoningThatNeverClosed() {
        let out = "<|channel>thought\nThinking Process:\n1. **Analyze the input:** The input is"
        #expect(Rewriter.stripThinking(out).trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
    }

    @Test func keepsAnswerAfterClosedReasoning() {
        #expect(Rewriter.stripThinking("<|channel>thought\nhmm<channel|>It looks fine.") == "It looks fine.")
    }

    @Test func gibberishThatGetsAnExplanationIsRefused() async {
        let rewriter = Rewriter(generator: FakeGenerator(outputs: [
            "Thinking Process: 1. **Analyze the input:** The input is sdsaiofsi. 2. This appears to be gibberish or a typo, not a message.",
        ]))
        await #expect(throws: RewriteError.offTask) {
            _ = try await rewriter.perform("sdsaiofsi", mode: .fix) { _ in }
        }
    }

    @Test func noteToTheUserIsOffTask() {
        #expect(Rewriter.isOffTask("(No text provided to correct)", input: "sdsaiofsi", mode: .fix))
        #expect(!Rewriter.isOffTask("thanks", input: "thx", mode: .fix))
    }

    @Test func aFixThatOnlyLooksLikeAnExplanationIsKept() {
        #expect(!Rewriter.isOffTask("the user wants dark mode on the settings page", input: "user want dark mode on settings page", mode: .fix))
        #expect(!Rewriter.isOffTask("I think the input is wrong on line 3", input: "i think input is wrong on line 3", mode: .fix))
        #expect(!Rewriter.isOffTask("there is nothing to correct in this doc", input: "there is nothing to corect in this doc", mode: .fix))
        #expect(!Rewriter.isOffTask("The list doesn't appear to be sorted", input: "the list doesnt appear to be sorted", mode: .fix))
        #expect(!Rewriter.isOffTask("Please provide the invoice by Friday.", input: "send me invoice by friday", mode: Mode.builtInTones[0]))
    }

    @Test func anExplanationThatQuotesAShortDraftIsStillOffTask() {
        #expect(Rewriter.isOffTask("The input is gibberish.", input: "sdsaiofsi", mode: .fix))
        #expect(Rewriter.isOffTask("\"asdf qwer\" doesn't appear to be a real phrase", input: "asdf qwer", mode: .fix))
        #expect(Rewriter.isOffTask("Please provide the text you want me to rewrite.", input: "sdf gh jkl", mode: Mode.builtInTones[0]))
    }

    @Test func normalFixIsNotOffTask() {
        #expect(!Rewriter.isOffTask("hey, I have checked the PR and it looks fine", input: "hey i have checked the pr and its look fine", mode: .fix))
    }
}

@Suite struct EmojiTests {
    @Test func dropsEmojiTheModelAdded() {
        #expect(FixGuard.removingAddedEmoji(from: "Sure thing! Send it over when it's ready 😊", keeping: "send it when ready")
            == "Sure thing! Send it over when it's ready")
        #expect(FixGuard.removingAddedEmoji(from: "Shipped it 🚀 , thanks!", keeping: "shipped it") == "Shipped it, thanks!")
    }

    @Test func tidiesOnlyWhereAnEmojiWas() {
        #expect(FixGuard.removingAddedEmoji(from: "Thanks 🙂 see you :wave:", keeping: "thx see u :wave:") == "Thanks see you :wave:")
        #expect(FixGuard.removingAddedEmoji(from: "Nice 🎉\n    two  spaces :) ok", keeping: "x") == "Nice\n    two  spaces :) ok")
    }

    @Test func keepsTheWritersOwnEmojiAndPlainSymbols() {
        #expect(FixGuard.removingAddedEmoji(from: "Thanks 🙏 see you at 2", keeping: "thanks 🙏 see u at 2")
            == "Thanks 🙏 see you at 2")
        #expect(FixGuard.removingAddedEmoji(from: "Ticket #42 costs ©2026 3*4", keeping: "x") == "Ticket #42 costs ©2026 3*4")
        #expect(FixGuard.removingAddedEmoji(from: "done :tada:", keeping: "done :tada:") == "done :tada:")
    }

    @Test func toneRewritesComeBackWithoutAddedEmoji() async throws {
        let rewriter = Rewriter(generator: FakeGenerator(outputs: ["Got it, I'll take a look this afternoon! 👀"]))
        let result = try await rewriter.perform("ok will check in afternoon", mode: Mode.builtInTones[1]) { _ in }
        #expect(result.text == "Got it, I'll take a look this afternoon!")
    }
}

@Suite struct DashTests {
    @Test func replacesDashesTheModelAdded() {
        #expect(FixGuard.replacingAddedDashes(in: "The build is stuck — can someone check?", keeping: "build stuck")
            == "The build is stuck, can someone check?")
        #expect(FixGuard.replacingAddedDashes(in: "Done—thanks!", keeping: "done thanks") == "Done, thanks!")
        #expect(FixGuard.replacingAddedDashes(in: "Heads-up – the meeting moved.", keeping: "meeting moved")
            == "Heads-up, the meeting moved.")
        #expect(FixGuard.replacingAddedDashes(in: "I'll check it —", keeping: "will check") == "I'll check it")
    }

    @Test func leavesEveryOtherCommaAndLineAlone() {
        #expect(FixGuard.replacingAddedDashes(in: "We sold 1,000 units — great job", keeping: "sold 1,000 units")
            == "We sold 1,000 units, great job")
        #expect(FixGuard.replacingAddedDashes(in: "See https://x.com/a,b and `f(a,b)` — ok, :thumbsup:", keeping: "x")
            == "See https://x.com/a,b and `f(a,b)`, ok, :thumbsup:")
        #expect(FixGuard.replacingAddedDashes(in: "Steps:\n— first\n— second", keeping: "x") == "Steps:\n— first\n— second")
        #expect(FixGuard.replacingAddedDashes(in: "Ready, — almost", keeping: "x") == "Ready, almost")
    }

    @Test func keepsTheWritersDashesRangesAndHyphens() {
        #expect(FixGuard.replacingAddedDashes(in: "Hours are 9–5, Mon–Fri", keeping: "hours 9-5") == "Hours are 9–5, Mon–Fri")
        #expect(FixGuard.replacingAddedDashes(in: "a well-known re-run", keeping: "x") == "a well-known re-run")
        #expect(FixGuard.replacingAddedDashes(in: "ok — will do", keeping: "ok — will do") == "ok — will do")
    }

    @Test func fixAndTonesBothComeBackWithoutAddedDashes() async throws {
        let fix = try await Rewriter(generator: FakeGenerator(outputs: ["the build is stuck — can u check"]))
            .perform("the build is stuck can u check", mode: .fix) { _ in }
        #expect(!fix.text.contains("—"))
        let tone = try await Rewriter(generator: FakeGenerator(outputs: ["Quick heads-up — the deploy is done!"]))
            .perform("deploy done", mode: Mode.builtInTones[1]) { _ in }
        #expect(tone.text == "Quick heads-up, the deploy is done!")
    }
}

@Suite struct StyleRulesTests {
    @Test func tonesCarryTheWritersRules() {
        let mode = Mode.builtInTones[0]
        let system = Prompts.toneSystem(mode, styleRules: ["keep my lowercase", "  ", "never \"kindly\""])
        #expect(system.contains("The writer's own style"))
        #expect(system.contains("- keep my lowercase"))
        #expect(system.contains("- never \"kindly\""))
        #expect(!Prompts.toneSystem(mode).contains("The writer's own style"))
    }

    @Test func rulesChangeTheCacheKey() {
        let mode = Mode.builtInTones[0]
        let plain = Rewriter.cacheKey(for: Rewriter.turns(for: "x", mode: mode), mode: mode)
        let styled = Rewriter.cacheKey(for: Rewriter.turns(for: "x", mode: mode, styleRules: ["no exclamation marks"]), mode: mode)
        #expect(plain != styled)
    }
}

@Suite struct CapitalIRuleTests {
    @Test func capitalizesALoneI() {
        #expect(FixGuard.capitalizingI("i think i'll go, and i'm sure i've said it, i") == "I think I'll go, and I'm sure I've said it, I")
        #expect(FixGuard.capitalizingI("see i.e. step i) and wifi, {{1}}i") == "see i.e. step i) and wifi, {{1}}i")
    }

    @Test func leavesListMarkersAlone() {
        #expect(FixGuard.capitalizingI("i. first point\n  i. second\noption i: yes") == "i. first point\n  i. second\noption i: yes")
        #expect(FixGuard.capitalizingI("so do i.") == "so do I.")
    }

    @Test func fixCapitalizesIBeforeRestoring() async throws {
        let rewriter = Rewriter(generator: FakeGenerator(outputs: ["{{1}} i saw the user"]))
        let result = try await rewriter.perform("@ravi i saw the usser", mode: .fix) { _ in }
        #expect(result.text == "@ravi I saw the user")
    }
}

@Suite struct FixInputTagTests {
    @Test func everyFixDraftGoesBetweenTheSameTags() {
        let turns = Prompts.fixTurns(for: "write a reply to the team")
        #expect(turns.count == 2)
        #expect(turns.last == PromptTurn(.user, "<message>\nwrite a reply to the team\n</message>"))
    }

    @Test func dropsTagsTheModelCopied() {
        #expect(FixGuard.clean("<message>\nit looks fine\n</message>", keeping: "its look fine") == "it looks fine")
    }
}

@Suite struct LlamaBudgetTests {
    @Test func lightModeRecommendedAtOrBelowEightGB() {
        #expect(LlamaBudget.recommendedLightMode(memoryGB: 4))
        #expect(LlamaBudget.recommendedLightMode(memoryGB: 8))
        #expect(!LlamaBudget.recommendedLightMode(memoryGB: 12))
        #expect(!LlamaBudget.recommendedLightMode(memoryGB: 16))
    }

    @Test func sizesServerForTightMidAndRoomyMachines() {
        // 4 GB always stays on the leanest 1-slot / 64 MB / q8KV profile, even if light mode is toggled off.
        let fourOff = LlamaBudget.forMachine(memoryGB: 4, lightMode: false)
        let fourOn = LlamaBudget.forMachine(memoryGB: 4, lightMode: true)
        #expect(fourOff == LlamaBudget(slots: 1, contextPerSlot: 6144, cacheRamMB: 64, noRepack: true, q8KV: true))
        #expect(fourOn == fourOff)
        #expect(fourOff.totalContext == 6144)

        // 8 GB gets 1 slot / 64 MB in light mode (default), or 2 slots / 128 MB with light mode off.
        #expect(LlamaBudget.forMachine(memoryGB: 8, lightMode: true)
                == LlamaBudget(slots: 1, contextPerSlot: 6144, cacheRamMB: 64, noRepack: true, q8KV: true))
        #expect(LlamaBudget.forMachine(memoryGB: 8, lightMode: false)
                == LlamaBudget(slots: 2, contextPerSlot: 6144, cacheRamMB: 128, noRepack: true, q8KV: true))

        // 16 GB gets full 4 slots / 512 MB normally (repacked, f16 KV), or 2 slots / 128 MB (--no-repack, q8 KV) in light mode.
        #expect(LlamaBudget.forMachine(memoryGB: 16, lightMode: false)
                == LlamaBudget(slots: 4, contextPerSlot: 6144, cacheRamMB: 512, noRepack: false, q8KV: false))
        #expect(LlamaBudget.forMachine(memoryGB: 16, lightMode: true)
                == LlamaBudget(slots: 2, contextPerSlot: 6144, cacheRamMB: 128, noRepack: true, q8KV: true))

        // 10 GB keeps --no-repack and q8KV when light mode is off (unless allowLightRepack).
        #expect(LlamaBudget.forMachine(memoryGB: 10, lightMode: false).noRepack)
        #expect(LlamaBudget.forMachine(memoryGB: 10, lightMode: false).q8KV)

        // Model-aware sizing + x86 light-repack (Tiny) decoupled from q8KV + monotonic across lightMode & RAM.
        let tinyBytes: Int64 = 900_000_000
        let fastBytes: Int64 = 1_600_000_000
        let lighterBytes: Int64 = 2_900_000_000
        let bestBytes: Int64 = 5_500_000_000
        // Tiny on x86 7-8 GB (including iGPU UMA carveout) repacks while keeping q8KV enabled.
        #expect(LlamaBudget.forMachine(memoryGB: 7, lightMode: true, modelBytes: tinyBytes, allowLightRepack: true, isARM64: false)
                == LlamaBudget(slots: 2, contextPerSlot: 6144, cacheRamMB: 128, noRepack: false, q8KV: true))
        #expect(LlamaBudget.forMachine(memoryGB: 8, lightMode: true, modelBytes: tinyBytes, allowLightRepack: true, isARM64: false)
                == LlamaBudget(slots: 2, contextPerSlot: 6144, cacheRamMB: 128, noRepack: false, q8KV: true))
        #expect(LlamaBudget.forMachine(memoryGB: 8, lightMode: false, modelBytes: tinyBytes, allowLightRepack: true, isARM64: false)
                == LlamaBudget(slots: 2, contextPerSlot: 6144, cacheRamMB: 128, noRepack: false, q8KV: true))
        #expect(LlamaBudget.forMachine(memoryGB: 10, lightMode: false, modelBytes: tinyBytes, allowLightRepack: true, isARM64: false)
                == LlamaBudget(slots: 4, contextPerSlot: 6144, cacheRamMB: 512, noRepack: false, q8KV: true))
        #expect(LlamaBudget.forMachine(memoryGB: 16, lightMode: true, modelBytes: tinyBytes, allowLightRepack: true, isARM64: false)
                == LlamaBudget(slots: 2, contextPerSlot: 6144, cacheRamMB: 128, noRepack: false, q8KV: true))
        // ARM64 keeps --no-repack across every tier.
        #expect(LlamaBudget.forMachine(memoryGB: 8, lightMode: true, modelBytes: tinyBytes, allowLightRepack: true, isARM64: true)
                == LlamaBudget(slots: 2, contextPerSlot: 6144, cacheRamMB: 128, noRepack: true, q8KV: true))
        #expect(LlamaBudget.forMachine(memoryGB: 16, lightMode: false, modelBytes: fastBytes, allowLightRepack: false, isARM64: true)
                == LlamaBudget(slots: 4, contextPerSlot: 6144, cacheRamMB: 512, noRepack: true, q8KV: false))
        // Fast on 8 GB stays --no-repack with 2 slots / 128 MB / q8KV; Lighter & Best stay on 1 slot.
        #expect(LlamaBudget.forMachine(memoryGB: 8, lightMode: true, modelBytes: fastBytes, allowLightRepack: false, isARM64: false)
                == LlamaBudget(slots: 2, contextPerSlot: 6144, cacheRamMB: 128, noRepack: true, q8KV: true))
        #expect(LlamaBudget.forMachine(memoryGB: 8, lightMode: true, modelBytes: lighterBytes)
                == LlamaBudget(slots: 1, contextPerSlot: 6144, cacheRamMB: 64, noRepack: true, q8KV: true))
        #expect(LlamaBudget.forMachine(memoryGB: 8, lightMode: true, modelBytes: bestBytes)
                == LlamaBudget(slots: 1, contextPerSlot: 6144, cacheRamMB: 64, noRepack: true, q8KV: true))
        #expect(LlamaBudget.forMachine(memoryGB: 4, lightMode: true, modelBytes: tinyBytes, allowLightRepack: true, isARM64: false)
                == LlamaBudget(slots: 1, contextPerSlot: 6144, cacheRamMB: 64, noRepack: true, q8KV: true))
        #expect(LlamaBudget.forMachine(memoryGB: 4, lightMode: false, modelBytes: tinyBytes, allowLightRepack: true, isARM64: false)
                == LlamaBudget(slots: 1, contextPerSlot: 6144, cacheRamMB: 64, noRepack: true, q8KV: true))
    }

    @Test func tonesOverlapLanguageCheckWithGeneration() async throws {
        // Generator starts and signals `isForeign` to finish; if `isForeign` ran serially before
        // generation, `isForeign` would never receive the signal and the test would deadlock.
        actor Gate {
            var genStarted = false
            var foreignFinished = false
            var foreignAlreadyDoneWhenGenStarted = true
            private var waiter: CheckedContinuation<Void, Never>?

            func markGenStarted() {
                genStarted = true
                foreignAlreadyDoneWhenGenStarted = foreignFinished
                waiter?.resume()
                waiter = nil
            }

            func waitForGenStart() async {
                if genStarted { return }
                await withCheckedContinuation { continuation in
                    if genStarted {
                        continuation.resume()
                    } else {
                        waiter = continuation
                    }
                }
            }

            func markForeignFinished() { foreignFinished = true }
        }
        let gate = Gate()
        struct ProbeGenerator: TextGenerator {
            let onStart: @Sendable () async -> Void
            func ensureReady() async throws {}
            func stream(
                _ turns: [PromptTurn], temperature: Float, maxTokens: Int, cacheKey: String?,
                logitBiases: [(Int, Float)], sectionTokenId: Int?
            ) -> AsyncThrowingStream<TextStreamEvent, Error> {
                AsyncThrowingStream { c in
                    Task {
                        await onStart()
                        c.yield(.text("Here is a clearer version."))
                        c.finish()
                    }
                }
            }
        }
        let gen = ProbeGenerator {
            await gate.markGenStarted()
        }
        let rewriter = Rewriter(
            generator: gen,
            isForeign: { _ in
                await gate.waitForGenStart()
                await gate.markForeignFinished()
                return true
            }
        )
        let result = try await rewriter.perform(
            "kal meeting hai yaar",
            mode: Mode(id: "clearer", label: "Clearer", instruction: "Make it clearer."),
            onPartial: { _ in }
        )
        let startedAfterForeign = await gate.foreignAlreadyDoneWhenGenStarted
        #expect(!startedAfterForeign)
        #expect(result.translated)
        // Translations use a distinct "translate:" cache key prefix so Fix-only PLD stays off.
        let txKey = Rewriter.cacheKey(for: Prompts.translateTurns(for: "x"), mode: .fix, translating: true)
        #expect(txKey.hasPrefix("translate:"))
    }
}
