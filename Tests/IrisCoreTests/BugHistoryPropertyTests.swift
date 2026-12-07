import CoreGraphics
import Foundation
import MLXLMCommon
import Testing
@testable import IrisCore
@testable import IrisEngine
@testable import IrisSpelling

/// Deterministic seeded PRNG (PCG/LCG) so every property failure reproduces identically.
struct PropRNG: Sendable {
    var state: UInt64

    init(seed: UInt64) { self.state = seed }

    mutating func nextU64() -> UInt64 {
        state = state &* 6_364_136_223_846_793_005 &+ 1_442_695_040_888_963_407
        return state
    }

    mutating func nextInt(_ bound: Int) -> Int {
        precondition(bound > 0)
        return Int((nextU64() >> 33) % UInt64(bound))
    }

    mutating func nextBool() -> Bool { nextInt(2) == 1 }

    mutating func nextDouble(_ lo: Double = 0, _ hi: Double = 1) -> Double {
        let u = Double(nextU64() >> 11) / Double(1 << 53)
        return lo + u * (hi - lo)
    }

    mutating func pick<T>(_ items: [T]) -> T {
        items[nextInt(items.count)]
    }
}

/// Property-based regression suite encoding every historical bug fixed in Swift (`IrisCore`,
/// `IrisSpelling`, `IrisEngine`) across git history, PRs, `/verify` incidents, and changelog.
@Suite struct BugHistoryPropertyTests {

    // MARK: - BUG-001 & BUG-002: Protector single-pass safety, literal {{n}}, swallowed placeholders

    @Test func protectorRoundTripAndSinglePassAcrossArbitraryDrafts() throws {
        var rng = PropRNG(seed: 0xB001_0001)
        let pieces = [
            "hello", "world", "please check", "today", "tomorrow",
            "{{1}}", "{{2}}", "{{99}}", "{{0}}",
            "@lead", "@john.doe", "#engineering", "#eng-ops",
            ":tada:", ":+1:", ":white_check_mark:",
            "https://example.com/a/b?x=1", "http://localhost:8080/path",
            "alice@example.org", "<@U12345>", "<#C99|general>", "<https://example.com|link>",
            "`inline @bob {{1}} code`", "```\nlet x = {{2}}\n@alice https://a.co\n```",
            "Opentaps", "Opentaps CRM", "KubeFlow", "✓", "✔", "✅", "§", "§1",
            ",", ".", "!", "?", "\n", "  ",
        ]
        let glossaries: [[String]] = [
            [],
            ["Opentaps", "Opentaps CRM"],
            ["KubeFlow", "Opentaps"],
        ]

        for _ in 0..<400 {
            let glossary = rng.pick(glossaries)
            let maskMarkers = rng.nextBool()
            let protector = Protector(glossary: glossary)
            let count = 1 + rng.nextInt(14)
            let input = (0..<count).map { _ in rng.pick(pieces) }.joined(separator: rng.nextInt(5) == 0 ? "" : " ")

            let masked = protector.mask(input, maskEditMarkers: maskMarkers)
            let restored = try protector.restore(masked.text, from: masked)
            #expect(restored == input, "round-trip failed for \(input.debugDescription)")

            // Streaming helper on arbitrary full output must match restore.
            #expect(protector.restoringWhatsThere(masked.text, from: masked) == input)

            // Streaming helper on prefixes must never crash and must restore complete placeholders.
            if masked.text.count >= 4 {
                let cut = masked.text.index(masked.text.startIndex, offsetBy: rng.nextInt(masked.text.count))
                let prefix = String(masked.text[..<cut])
                let partial = protector.restoringWhatsThere(prefix, from: masked)
                #expect(!partial.isEmpty || prefix.isEmpty)
            }
        }
    }

    @Test func protectorRejectsDroppedOrDuplicatedVisiblePlaceholders() {
        var rng = PropRNG(seed: 0xB001_0002)
        let tokens = ["@alice", "https://example.com/doc", "`let a = 1`", "#general", ":rocket:", "bob@acme.io"]
        let protector = Protector(glossary: ["IrisApp"])

        for _ in 0..<200 {
            let picked = (0..<(1 + rng.nextInt(4))).map { _ in rng.pick(tokens) }
            let input = "Hey " + picked.joined(separator: " check ") + " with IrisApp."
            let masked = protector.mask(input)
            let visible = (1...masked.originals.count).filter { masked.text.contains(Protector.placeholder($0)) }
            guard let target = visible.first else { continue }
            let ph = Protector.placeholder(target)

            // Dropping a visible placeholder must throw .placeholdersChanged(missing: ...).
            let dropped = masked.text.replacingOccurrences(of: ph, with: "")
            do {
                _ = try protector.restore(dropped, from: masked)
                Issue.record("Expected missing placeholder error for \(input)")
            } catch Protector.RestoreError.placeholdersChanged(let missing, let dup) {
                #expect(missing.contains(target))
                #expect(dup.isEmpty)
            } catch {
                Issue.record("Unexpected error: \(error)")
            }

            // Duplicating a visible placeholder must throw .placeholdersChanged(duplicated: ...).
            let duplicated = masked.text + " " + ph
            do {
                _ = try protector.restore(duplicated, from: masked)
                Issue.record("Expected duplicate placeholder error for \(input)")
            } catch Protector.RestoreError.placeholdersChanged(let missing, let dup) {
                #expect(missing.isEmpty)
                #expect(dup.contains(target))
            } catch {
                Issue.record("Unexpected error: \(error)")
            }
        }
    }

    @Test func protectorSwallowedPlaceholdersInsideCodeStillPassVerification() throws {
        let protector = Protector(glossary: ["Opentaps"])
        let cases = [
            "check `{{1}} @bob https://a.com` please",
            "```\n{{2}} Opentaps #dev :tada:\n```\nwith @alice",
            "literal {{1}} and `{{1}} inside code` and {{2}}",
        ]
        for input in cases {
            let masked = protector.mask(input)
            #expect(try protector.restore(masked.text, from: masked) == input)
        }
    }

    // MARK: - BUG-003: FixGuard.changedWords pure-deletion & hunk-max law

    @Test func fixGuardChangedWordsFollowsHunkMaxAndCountsPureDeletions() {
        var rng = PropRNG(seed: 0xB003_0001)
        let vocab = ["alpha", "bravo", "charlie", "delta", "echo", "foxtrot", "golf", "hotel", "india", "juliet"]

        for _ in 0..<300 {
            let n = 4 + rng.nextInt(12)
            let words = (0..<n).map { _ in rng.pick(vocab) }
            let original = words.joined(separator: " ")

            // Pure deletion of d words must count at least d changed words.
            let dropCount = 1 + rng.nextInt(min(5, n - 1))
            var kept = words
            for _ in 0..<dropCount {
                kept.remove(at: rng.nextInt(kept.count))
            }
            let shortened = kept.joined(separator: " ")
            let segs = WordDiff.diff(original, shortened)
            #expect(FixGuard.changedWords(in: segs) >= dropCount)
            #expect(FixGuard.changedWords(in: WordDiff.diff(original, original)) == 0)

            // Symmetry between pure insertion and pure deletion.
            let revSegs = WordDiff.diff(shortened, original)
            #expect(FixGuard.changedWords(in: segs) == FixGuard.changedWords(in: revSegs))
        }
    }

    // MARK: - BUG-004: FixGuard emoji & dash locality preserving numbers, URLs, lists, emoticons

    @Test func fixGuardRemovingAddedEmojiKeepsUserEmojiAndLocalFormatting() {
        var rng = PropRNG(seed: 0xB004_0001)
        let modelEmoji = ["😊", "🎉", "🚀", "✨", "👍", "🔥"]
        let userEmoji = ["🙂", "🙏"]
        let safeCores = [
            "Budget is 1,000 dollars :) see :tada: at https://example.com/a,b",
            "Check 2,500 items; ping @lead",
            "Sounds good :D we'll ship 10,000 units",
        ]

        for _ in 0..<200 {
            let core = rng.pick(safeCores)
            let keepUser = rng.nextBool()
            let ue = rng.pick(userEmoji)
            let me = rng.pick(modelEmoji)
            let input = keepUser ? "\(core) \(ue)" : core
            let output = keepUser ? "\(core) \(ue) \(me)" : "\(core) \(me)"
            let cleaned = FixGuard.removingAddedEmoji(from: output, keeping: input)
            #expect(!cleaned.contains(me), "model emoji \(me) leaked in \(cleaned)")
            if keepUser {
                #expect(cleaned.contains(ue), "user emoji \(ue) dropped in \(cleaned)")
            }
            #expect(cleaned.contains(core), "local formatting damaged: \(cleaned)")
        }
    }

    @Test func fixGuardReplacingAddedDashesPreservesRangesListsAndNumbers() {
        var rng = PropRNG(seed: 0xB004_0002)
        let preserves = [
            "Hours are 9–5 and budget is 1,000",
            "See https://example.com/foo-bar on Mon–Fri",
            "Items:\n— first item\n— second item",
        ]
        for text in preserves {
            if !text.contains("—") {
                let withAdded = text + " — sounds good"
                let fixed = FixGuard.replacingAddedDashes(in: withAdded, keeping: text)
                #expect(!fixed.contains("—"))
                #expect(fixed.contains(text))
            }
        }

        // LF list dash preserved while mid-sentence em dash is replaced.
        let listOut = "Tasks:\n— review PR — urgently"
        let listClean = FixGuard.replacingAddedDashes(in: listOut, keeping: "Tasks:\nreview PR urgently")
        #expect(listClean.hasPrefix("Tasks:\n— review PR"))
        #expect(listClean.contains(", urgently"))

        // User's own em dash stays untouched.
        for _ in 0..<100 {
            let a = rng.pick(["Wait", "Sure", "Okay"])
            let b = rng.pick(["let's ship", "sounds great", "all set"])
            let input = "\(a) — \(b)"
            #expect(FixGuard.replacingAddedDashes(in: input, keeping: input) == input)
        }
    }

    // MARK: - BUG-005, BUG-006, BUG-007, BUG-008: clean, removingLabel, capitalizingI, cache bound

    @Test func fixGuardCleanPreservesUserQuotesAndPreambles() {
        var rng = PropRNG(seed: 0xB005_0001)
        let preambles = ["Corrected:", "Output:", "Corrected message:", "Rewritten message:"]
        let bodies = ["hello world", "please review the PR", "ship it by Friday"]

        for _ in 0..<150 {
            let pre = rng.pick(preambles)
            let body = rng.pick(bodies)
            // Model-added preamble stripped when user didn't write it.
            #expect(FixGuard.clean("\(pre) \(body)", keeping: body) == body)
            // User's own preamble preserved.
            let userPrefixed = "\(pre) \(body)"
            #expect(FixGuard.clean(userPrefixed, keeping: userPrefixed) == userPrefixed)
            // Model-added quotes stripped, user's own quotes preserved.
            #expect(FixGuard.clean("\"\(body)\"", keeping: body) == body)
            #expect(FixGuard.clean("\"\(body)\"", keeping: "\"\(body)\"") == "\"\(body)\"")
        }
    }

    @Test func fixGuardRemovingLabelStripsWrappersAndCapsRegexCache() {
        var rng = PropRNG(seed: 0xB006_0001)
        let wrappers: [(String) -> String] = [
            { "\($0): " },
            { "\($0) tone: " },
            { "**\($0):** " },
            { "**\($0) version:** " },
            { "  \($0)： " },
        ]
        // Exercise >100 distinct custom tone labels to verify labelRegexCache eviction stays safe.
        for idx in 0..<120 {
            let label = "Tone\(idx)"
            let body = "Ship the fix before lunch."
            let wrapped = rng.pick(wrappers)(label) + body
            let stripped = FixGuard.removingLabel(wrapped, label: label, keeping: body)
            #expect(stripped == body)
            // Idempotence.
            #expect(FixGuard.removingLabel(stripped, label: label, keeping: body) == body)
            // Preserves when draft already starts with label.
            #expect(FixGuard.removingLabel(wrapped, label: label, keeping: wrapped) == wrapped)
        }
    }

    @Test func fixGuardCapitalizingIIsIdempotentAndPreservesListsAndPlaceholders() {
        var rng = PropRNG(seed: 0xB007_0001)
        let forms = ["i", "i'm", "i'll", "i've", "i'd", "i’m", "i’ll"]
        let safeNonTargets = ["i.e.", "i)", "i. first item", "foo_i", "{{1}}", "option i:", "item.i"]

        for _ in 0..<250 {
            let f = rng.pick(forms)
            let s = "hey \(f) think this works"
            let out = FixGuard.capitalizingI(s)
            #expect(out.contains("I"))
            #expect(!out.contains(" \(f) "))
            #expect(FixGuard.capitalizingI(out) == out)
        }

        for safe in safeNonTargets {
            #expect(FixGuard.capitalizingI(safe) == safe, "corrupted non-pronoun: \(safe)")
        }
    }

    // MARK: - BUG-009..BUG-013: Rewriter thinking strip, offTask, cancellation, scalar cap, watchdog

    @Test func rewriterStripThinkingNeverLeaksReasoningOrControlTokens() {
        var rng = PropRNG(seed: 0xB009_0001)
        let thoughts = ["analyzing draft...", "let me think\nstep 1", "maybe fix comma"]
        let controls = ["<|turn>", "<turn|>", "<|im_end|>", "<end_of_turn>", "<start_of_turn>"]
        let userTags = ["<Product>", "<UserID>", "<T>"]

        for _ in 0..<250 {
            let th = rng.pick(thoughts)
            let ctl = rng.pick(controls)
            let uTag = rng.pick(userTags)
            let clean = "Send \(uTag) now"

            // Closed block
            let closed = "<think>\(th)</think>\(clean)\(ctl)"
            let outClosed = Rewriter.stripThinking(closed)
            #expect(outClosed == clean)

            // Unclosed streaming block
            let unclosed = "\(clean)<think>\(th)"
            #expect(Rewriter.stripThinking(unclosed) == clean)

            // Orphan closing tag
            let orphan = "\(th)</think>\(clean)"
            #expect(Rewriter.stripThinking(orphan) == clean)

            // Channel block
            let channel = "<|channel>\(th)<channel|>\(clean)"
            #expect(Rewriter.stripThinking(channel) == clean)
        }
    }

    @Test func rewriterKeepsTheDraftPreventsFalseOffTaskAndFlipsYouToI() {
        #expect(!Rewriter.isOffTask("the user wants dark mode enabled", input: "user want dark mode enabled", mode: .fix))
        #expect(!Rewriter.isOffTask("please provide the latest invoice by Friday", input: "pls provide latest invoice by friday", mode: .fix))
        #expect(Rewriter.isOffTask("Thinking Process: analyze the grammar", input: "hello world", mode: .fix))
        #expect(Rewriter.flipsYouToI("I'm doing great, thanks!", input: "You're doing great, thanks!"))
        #expect(!Rewriter.flipsYouToI("I told you I'm ready", input: "i told you im ready"))
    }

    struct SlowOrCancellableGenerator: TextGenerator {
        let chunks: [String]
        let delayPerChunk: Duration
        let stallAfter: Int?

        func stream(
            _ turns: [PromptTurn],
            temperature: Float,
            maxTokens: Int,
            cacheKey: String?,
            logitBiases: [(Int, Float)],
            sectionTokenId: Int?
        ) -> AsyncThrowingStream<TextStreamEvent, Error> {
            AsyncThrowingStream { continuation in
                let task = Task {
                    for (idx, chunk) in chunks.enumerated() {
                        if let stallAfter, idx == stallAfter {
                            try? await Task.sleep(for: .seconds(5))
                        }
                        try? await Task.sleep(for: delayPerChunk)
                        if Task.isCancelled { break }
                        continuation.yield(.text(chunk))
                    }
                    continuation.finish()
                }
                continuation.onTermination = { _ in task.cancel() }
            }
        }
    }

    @Test func rewriterRejectsOver24000ScalarZalgoTextImmediately() async {
        let gen = SlowOrCancellableGenerator(chunks: ["ok"], delayPerChunk: .zero, stallAfter: nil)
        let rewriter = Rewriter(generator: gen)
        // 3,000 base chars each with 9 combining marks = 3,000 Characters but 30,000 scalars (> 24,000).
        let zalgo = String(repeating: "a" + String(repeating: "\u{0301}", count: 9), count: 3000)
        #expect(zalgo.count == 3000)
        #expect(zalgo.unicodeScalars.count == 30_000)
        await #expect(throws: RewriteError.tooLong(limit: Rewriter.maxInputCharacters)) {
            _ = try await rewriter.check(zalgo, mode: .fix)
        }
    }

    @Test func rewriterCancellationNeverReturnsPartialResult() async {
        let gen = SlowOrCancellableGenerator(
            chunks: ["Hello ", "there ", "this ", "is ", "partial"],
            delayPerChunk: .milliseconds(30),
            stallAfter: nil
        )
        let rewriter = Rewriter(generator: gen)
        let task = Task { try await rewriter.check("hello there this is partial", mode: .fix) }
        try? await Task.sleep(for: .milliseconds(45))
        task.cancel()
        do {
            let result = try await task.value
            Issue.record("Cancelled check returned partial result: \(result.text)")
        } catch is CancellationError {
            // Expected.
        } catch {
            Issue.record("Expected CancellationError, got \(error)")
        }
    }

    @Test func rewriterStreamWatchdogAllowsSteadySlowStreamAndFailsStalls() async throws {
        // With timeLimitScale = 0.08: firstTokenTimeout ~= 580ms, stallTimeout = 960ms, hardCap ~= 2.3s.
        // Steady stream sending tokens every 120ms finishes at ~720ms (> firstTokenTimeout) and succeeds
        // even under heavy parallel test load on 2-3 core CI runners.
        let steady = SlowOrCancellableGenerator(
            chunks: ["Hello", " ", "world", " ", "from", " ", "Iris."],
            delayPerChunk: .milliseconds(120),
            stallAfter: nil
        )
        let steadyRewriter = Rewriter(generator: steady, timeLimitScale: 0.08)
        let res = try await steadyRewriter.check("hello world from iris", mode: .fix)
        #expect(res.text == "Hello world from Iris.")

        // Stalled stream stops emitting mid-stream -> fails promptly with .timedOut.
        let stalled = SlowOrCancellableGenerator(
            chunks: ["Hello ", "world"],
            delayPerChunk: .milliseconds(5),
            stallAfter: 1
        )
        let stalledRewriter = Rewriter(generator: stalled, timeLimitScale: 0.01)
        await #expect(throws: RewriteError.timedOut) {
            _ = try await stalledRewriter.check("hello world", mode: .fix)
        }
    }

    // MARK: - BUG-014: WordDiff DP cell cap & lossless reconstruction on oversized drafts

    @Test func wordDiffLosslessAndBoundedPastFourMillionCellCap() {
        // 2,100 distinct words vs 2,100 different words -> >4.4M DP cells; must stay fast & lossless.
        let a = (0..<2100).map { "old\($0)" }.joined(separator: " ")
        let b = (0..<2100).map { "new\($0)" }.joined(separator: " ")
        let segs = WordDiff.diff(a, b)
        let rebuiltA = segs.map { switch $0 { case .same(let s), .removed(let s): s; case .added: "" } }.joined()
        let rebuiltB = segs.map { switch $0 { case .same(let s), .added(let s): s; case .removed: "" } }.joined()
        #expect(rebuiltA == a)
        #expect(rebuiltB == b)
    }

    // MARK: - BUG-015: EditFix chunker & stream parser safety invariants

    @Test func editFixChunkerIsLosslessAndCoreHasNoNewlinesOrOuterSpaces() {
        var rng = PropRNG(seed: 0xB015_0001)
        let fragments = [
            "Hello world.", "Dr. Smith called!", "Wait... really?", "e.g. this case.",
            "नमस्ते दुनिया।", "   indented line", "trailing space   ", "\n", "\r\n", "\n\n", "\t",
            "Short.", "Another longer sentence that exceeds eight scalars.",
        ]

        for _ in 0..<400 {
            let count = 1 + rng.nextInt(18)
            let text = (0..<count).map { _ in rng.pick(fragments) }.joined(separator: rng.nextBool() ? " " : "")
            let chunks = FixChunker.split(text)
            #expect(FixChunker.reconstruct(chunks) == text, "lossy chunking on \(text.debugDescription)")
            for c in chunks {
                #expect(!c.core.unicodeScalars.contains { $0.value == 0x0A || $0.value == 0x0D })
                if let first = c.core.unicodeScalars.first {
                    #expect(first.value != 0x20 && first.value != 0x09)
                }
                if let last = c.core.unicodeScalars.last {
                    #expect(last.value != 0x20 && last.value != 0x09)
                }
            }
        }
    }

    @Test func editFixStreamParserSafetyPropertiesAcrossRandomStreams() {
        var rng = PropRNG(seed: 0xB015_0002)
        let original = "First sentence has typo. Second sentence is fine. Third sentence need fix."
        let chunks = FixChunker.split(original)
        #expect(chunks.count == 3)

        // 1) Valid monotonic §k edits across random split sizes never leak ✓ or §.
        let validStreams = [
            "§1 First sentence has a typo.\n§3 Third sentence needs a fix.",
            "§2 Second sentence is fine.\n§3 Third sentence needs a fix.\n",
            "§1 First sentence has a typo.\r\n§3 Third sentence needs a fix.\r\n",
        ]
        for full in validStreams {
            let scalars = Array(full.unicodeScalars)
            for _ in 0..<40 {
                var parser = FixEditStreamParser(original: original, chunks: chunks, marked: true)
                var pos = 0
                while pos < scalars.count {
                    let step = 1 + rng.nextInt(min(6, scalars.count - pos))
                    let delta = String(String.UnicodeScalarView(scalars[pos..<(pos + step)]))
                    pos += step
                    if let partial = parser.append(delta) {
                        #expect(!FixEditStreamParser.containsProtocolMarker(partial))
                    }
                }
                let outcome = parser.finish(wasTruncated: false)
                if case .edited(let merged, _) = outcome {
                    #expect(!FixEditStreamParser.containsProtocolMarker(merged))
                } else {
                    Issue.record("Expected .edited for valid stream, got \(outcome)")
                }
            }
        }

        // 2) Invalid / adversarial streams must all yield .malformed.
        let badStreams = [
            "§2 Second.\n§1 First.\n",           // decreasing k
            "§1 First.\n§1 Duplicate.\n",        // duplicate k
            "§4 Out of range.\n",                // out of range
            "§0\n",                              // empty §0
            "§1   \n",                           // empty replacement (sentence deletion)
            "§1 Fixed with § stray.\n",          // leaked §
            "§1 Fixed with ✓ leaked.\n",         // leaked ✓
            "Plain prose without marker\n",      // non-§ line
            "§1no space\n",                      // missing space delimiter
        ]
        for bad in badStreams {
            var parser = FixEditStreamParser(original: original, chunks: chunks, marked: true)
            _ = parser.append(bad)
            #expect(parser.finish(wasTruncated: false) == .malformed, "accepted malformed stream: \(bad.debugDescription)")
        }

        // 3) Truncated trailing §k line must never commit partial sentence.
        var truncParser = FixEditStreamParser(original: original, chunks: chunks, marked: true)
        _ = truncParser.append("§1 First sentence has a typo.\n§3 Third sent")
        let truncOutcome = truncParser.finish(wasTruncated: true)
        if case .edited(let merged, let count) = truncOutcome {
            #expect(count == 1)
            #expect(merged.contains("Third sentence need fix."))
        } else {
            Issue.record("Expected 1 committed chunk on truncated stream, got \(truncOutcome)")
        }

        // 4) EditFixConfig logitBiases always ban aliases and respect suppress flags.
        let cfg = EditFixConfig.qwen35Fast
        let markedBiases = Dictionary(uniqueKeysWithValues: cfg.logitBiases(marked: true, suppressCheck: false, suppressSection: false))
        for alias in cfg.checkAliasTokenIds { #expect(markedBiases[alias] == -100.0) }
        #expect(markedBiases[cfg.checkTokenId] == -cfg.deltaMulti)
        #expect(markedBiases[cfg.sectionTokenId] == nil)

        let suppressed = Dictionary(uniqueKeysWithValues: cfg.logitBiases(marked: false, suppressCheck: true, suppressSection: true))
        #expect(suppressed[cfg.checkTokenId] == -100.0)
        #expect(suppressed[cfg.sectionTokenId] == -100.0)
        for alias in cfg.sectionAliasTokenIds { #expect(suppressed[alias] == -100.0) }
    }

    // MARK: - BUG-016 & BUG-017: SpellCheck & LanguageCheck

    @Test @MainActor func spellingAndLanguageProperties() {
        // British & American spellings both known.
        #expect(SpellCheck.knows("colour"))
        #expect(SpellCheck.knows("color"))
        #expect(SpellCheck.knows("summarise"))
        #expect(SpellCheck.knows("summarize"))

        // Non-English vs English discrimination.
        #expect(LanguageCheck.looksNonEnglish("यह मीटिंग कल सुबह दस बजे होगी"))
        #expect(LanguageCheck.looksNonEnglish("bhai order kal tak aa jayega kya"))
        #expect(!LanguageCheck.looksNonEnglish("hey i checked the statsu and its look fine"))
    }

    // MARK: - BUG-018: Prompts cacheKey hashes every prefix turn & mode

    @Test func promptsCacheKeyDistinguishesModesInstructionsStyleRulesAndProtocol() {
        let tFixPlain = Rewriter.turns(for: "x", mode: .fix, editFix: false)
        let tFixEdit = Rewriter.turns(for: "x", mode: .fix, editFix: true)
        let tTranslate = Prompts.translateTurns(for: "x")
        let tPro = Rewriter.turns(for: "x", mode: .professional)
        let tProRules = Rewriter.turns(for: "x", mode: .professional, styleRules: ["Use short sentences"])
        let custom1 = Mode(id: "custom-1", label: "Crisp", instruction: "Be crisp.")
        let custom2 = Mode(id: "custom-1", label: "Crisp", instruction: "Be warm and brief.")
        let tC1 = Rewriter.turns(for: "x", mode: custom1)
        let tC2 = Rewriter.turns(for: "x", mode: custom2)

        let keys = Set([
            Rewriter.cacheKey(for: tFixPlain, mode: .fix, editFix: false),
            Rewriter.cacheKey(for: tFixEdit, mode: .fix, editFix: true),
            Rewriter.cacheKey(for: tTranslate, mode: .fix, translating: true),
            Rewriter.cacheKey(for: tPro, mode: .professional),
            Rewriter.cacheKey(for: tProRules, mode: .professional),
            Rewriter.cacheKey(for: tC1, mode: custom1),
            Rewriter.cacheKey(for: tC2, mode: custom2),
        ])
        #expect(keys.count == 7)
    }

    // MARK: - BUG-020: ModelFiles completeness verification

    @Test func modelFilesCompleteRejectsPartialAndCorruptSnapshots() throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent("iris-prop-mf-\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: root) }
        let repo = root.appendingPathComponent("models--org--test")
        let rev = "abcdef123456"
        let snap = repo.appendingPathComponent("snapshots/\(rev)")
        try FileManager.default.createDirectory(at: snap, withIntermediateDirectories: true)

        // Empty snapshot -> false
        #expect(!ModelFiles.complete(in: repo, revision: rev))

        // Only weights, missing config/tokenizer -> false
        try Data([1, 2, 3, 4]).write(to: snap.appendingPathComponent("model.safetensors"))
        #expect(!ModelFiles.complete(in: repo, revision: rev))

        // Corrupt JSON config -> false
        try Data("{not json".utf8).write(to: snap.appendingPathComponent("config.json"))
        try Data("{}".utf8).write(to: snap.appendingPathComponent("tokenizer_config.json"))
        try Data("vocab".utf8).write(to: snap.appendingPathComponent("tokenizer.json"))
        #expect(!ModelFiles.complete(in: repo, revision: rev))

        // Valid JSON & non-empty files -> true
        try Data("{\"model_type\":\"test\"}".utf8).write(to: snap.appendingPathComponent("config.json"))
        #expect(ModelFiles.complete(in: repo, revision: rev))
        #expect(!ModelFiles.complete(in: repo, revision: "other-rev"))

        // Add .metadata manifest with mismatched weight size -> false
        let metaDir = root.appendingPathComponent(".metadata/models--org--test")
        try FileManager.default.createDirectory(at: metaDir, withIntermediateDirectories: true)
        let badMeta = #"{"entries":[{"path":"model.safetensors","type":"file","lfs":{"size":999}}]}"#
        try Data(badMeta.utf8).write(to: metaDir.appendingPathComponent("\(rev).json"))
        #expect(!ModelFiles.complete(in: repo, revision: rev))

        // Fix manifest size to match 4 bytes -> true
        let goodMeta = #"{"entries":[{"path":"model.safetensors","type":"file","lfs":{"size":4}}]}"#
        try Data(goodMeta.utf8).write(to: metaDir.appendingPathComponent("\(rev).json"))
        #expect(ModelFiles.complete(in: repo, revision: rev))
    }

    // MARK: - BUG-021: LoopbackHTTPStream chunk boundary invariance & premature EOF

    @Test func loopbackHTTPStreamInvariantUnderRandomChunkSplitsAndRejectsEOF() throws {
        var rng = PropRNG(seed: 0xB021_0001)
        let events = [
            "data: {\"choices\":[{\"delta\":{\"content\":\"Hello \"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"café 🎉\"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\" मीटिंग\"}}]}\n\n",
            "data: [DONE]\n\n",
        ]
        var wire = Data("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n".utf8)
        for ev in events {
            let d = Data(ev.utf8)
            wire.append(Data("\(String(d.count, radix: 16))\r\n".utf8))
            wire.append(d)
            wire.append(Data("\r\n".utf8))
        }
        wire.append(Data("0\r\n\r\n".utf8))

        for _ in 0..<100 {
            var parser = LoopbackHTTPStream(parseSSE: true)
            var pos = 0
            var out: [String] = []
            while pos < wire.count {
                let step = 1 + rng.nextInt(min(17, wire.count - pos))
                out.append(contentsOf: try parser.feed(wire.subdata(in: pos..<(pos + step))))
                pos += step
            }
            out.append(contentsOf: try parser.finish())
            #expect(out.joined() == "Hello café 🎉 मीटिंग")
            #expect(parser.isComplete)
        }

        // Truncating before `[DONE]` (or before terminal chunk when no `[DONE]`) must throw .unexpectedEOF.
        for cut in [5, 25, 60, 120] {
            var parser = LoopbackHTTPStream(parseSSE: true)
            _ = try parser.feed(wire.subdata(in: 0..<cut))
            #expect(throws: LoopbackHTTPError.unexpectedEOF) {
                _ = try parser.finish()
            }
        }
        var noDoneWire = Data("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n".utf8)
        let ev0 = Data(events[0].utf8)
        noDoneWire.append(Data("\(String(ev0.count, radix: 16))\r\n".utf8))
        noDoneWire.append(ev0)
        noDoneWire.append(Data("\r\n".utf8))
        var truncNoDone = LoopbackHTTPStream(parseSSE: true)
        _ = try truncNoDone.feed(noDoneWire)
        #expect(throws: LoopbackHTTPError.unexpectedEOF) {
            _ = try truncNoDone.finish()
        }
    }

    // MARK: - BUG-022 & BUG-025: ScalarStreamDecoder Devanagari matras & PrefixStore generation

    struct FakeTokenizer: MLXLMCommon.Tokenizer {
        let vocab: [Int: String]
        func encode(text: String, addSpecialTokens: Bool) -> [Int] { [] }
        func decode(tokenIds: [Int], skipSpecialTokens: Bool) -> String {
            tokenIds.compactMap { vocab[$0] }.joined()
        }
        func convertTokenToId(_ token: String) -> Int? { nil }
        func convertIdToToken(_ id: Int) -> String? { vocab[id] }
        var bosToken: String? { nil }
        var eosToken: String? { nil }
        var unknownToken: String? { nil }
        func applyChatTemplate(messages: [[String: any Sendable]], tools: [[String: any Sendable]]?, additionalContext: [String: any Sendable]?) throws -> [Int] { [] }
    }

    @Test func scalarStreamDecoderPreservesDevanagariMatrasAcrossSlidingWindow() {
        // Every Devanagari scalar emitted as its own token, interspersed with >30 ASCII tokens
        // so the 24-token sliding window triggers repeatedly without losing combining matras.
        let phrase = "Meeting at 3pm: मीटिंग कल सुबह होगी — café 🎉 done."
        let scalars = Array(phrase.unicodeScalars)
        var vocab: [Int: String] = [:]
        for (i, s) in scalars.enumerated() {
            vocab[i + 1] = String(s)
        }
        let tok = FakeTokenizer(vocab: vocab)
        var decoder = ScalarStreamDecoder(tokenizer: tok)
        var out = ""
        for id in 1...scalars.count {
            if let piece = decoder.append(id) { out += piece }
        }
        #expect(out == phrase)
    }

    @Test func prefixStoreGenerationRejectsStaleWritesAndEnforcesCapacity() {
        var rng = PropRNG(seed: 0xB025_0001)
        let store = PrefixStore(capacity: 3)
        let g0 = store.currentGeneration()
        store.clear()
        let g1 = store.currentGeneration()
        #expect(g1 != g0)

        let entry = PrefixStore.Entry(tokens: [1, 2], suffixCount: 0, cache: [])
        // Stale generation write must be ignored.
        store.store(entry, forKey: "stale", ifGeneration: g0)
        #expect(store["stale"] == nil)

        // Current generation write succeeds; inserting 20 keys keeps at most capacity (3).
        for i in 0..<20 {
            store.store(entry, forKey: "k\(i)", ifGeneration: g1)
        }
        let present = (0..<20).filter { store["k\($0)"] != nil }.count
        #expect(present <= 3)
        _ = rng.nextInt(10)
    }

    // MARK: - BUG-035: LlamaBudget memory/architecture invariants

    @Test func llamaBudgetInvariantsAcrossAllTiers() {
        for mem in [2, 4, 6, 8, 10, 12, 16, 24, 32, 64] {
            for light in [false, true] {
                for bytes: Int64? in [nil, 900_000_000, 1_600_000_000, 4_500_000_000] {
                    for allowRepack in [false, true] {
                        for arm in [false, true] {
                            let b = LlamaBudget.forMachine(
                                memoryGB: mem, lightMode: light, modelBytes: bytes,
                                allowLightRepack: allowRepack, isARM64: arm
                            )
                            #expect(b.slots >= 1)
                            #expect(b.contextPerSlot == 6144)
                            #expect(b.totalContext == b.slots * 6144)
                            #expect(b.cacheRamMB >= 64)
                            if mem <= 4 {
                                #expect(b.slots == 1 && b.cacheRamMB == 64 && b.noRepack && b.q8KV)
                            }
                            if arm {
                                #expect(b.noRepack)
                            }
                            #expect(b.q8KV == (mem < 12 || light))
                        }
                    }
                }
            }
        }
    }

    // MARK: - BUG-052 & BUG-056: ProblemNote & ModelFailure

    @Test func problemNoteNeverLeaksSystemWordingAndMarksShortOffTaskCircled() {
        let errors: [RewriteError] = [.emptyInput, .tooLong(limit: 6000), .lostProtectedText, .emptyOutput, .timedOut, .offTask]
        for err in errors {
            let p = ProblemNote(err)
            #expect(!p.note.isEmpty && !p.lead.isEmpty && !p.detail.isEmpty)
            #expect(!p.detail.contains("Error Domain="))
        }
        for short in ["a", "xy", "foo bar"] {
            let p = ProblemNote(.offTask, draft: short)
            #expect(p.circled && !p.canRetry)
        }
        let failures: [ModelFailure] = [.noRoom(needed: "4 GB", free: "1 GB"), .offline, .notDownloaded, .other]
        for f in failures {
            let p = ProblemNote(f)
            #expect(p.canRetry == f.canRetry)
            #expect(!p.note.isEmpty && !p.detail.isEmpty)
        }
        // Nested underlying offline NSError detected.
        let inner = NSError(domain: NSURLErrorDomain, code: NSURLErrorNotConnectedToInternet)
        let outer = NSError(domain: "Wrap", code: 1, userInfo: [NSUnderlyingErrorKey: inner])
        #expect(ModelFailure.isOffline(outer))
        #expect(ModelFailure(outer) == .offline)
    }
}
