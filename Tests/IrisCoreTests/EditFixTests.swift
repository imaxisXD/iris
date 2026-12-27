import Foundation
import Testing
@testable import IrisCore

@Suite struct EditFixTests {
    private struct GoldenChunk: Decodable {
        let lead: String
        let core: String
        let trail: String
    }

    private struct GoldenVector: Decodable {
        let input: String
        let chunks: [GoldenChunk]
        let marked: String?
    }

    @Test func pythonSwiftChunkerGoldenParity100Vectors() throws {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent() // IrisCoreTests
            .deletingLastPathComponent() // Tests
            .appendingPathComponent("Fixtures/chunker_vectors.json")
        let data = try Data(contentsOf: url)
        let vectors = try JSONDecoder().decode([GoldenVector].self, from: data)
        #expect(vectors.count == 100)

        for (idx, vec) in vectors.enumerated() {
            let actual = FixChunker.split(vec.input)
            #expect(
                FixChunker.reconstruct(actual) == vec.input,
                "Vector \(idx) lossless round-trip failed"
            )
            let expected = vec.chunks.map { FixChunk(lead: $0.lead, core: $0.core, trail: $0.trail) }
            #expect(actual == expected, "Vector \(idx) chunk split mismatch for input: \(vec.input.prefix(80))")
            let actualMarked: String? = actual.count >= 2 ? FixChunker.formatMarkedInput(actual) : nil
            #expect(actualMarked == vec.marked, "Vector \(idx) marked format mismatch")
        }
    }

    @Test func protectorMasksLiteralCheckAndSectionMarkersInEditFixMode() throws {
        let p = Protector(glossary: ["§501(c)"])
        let draft = "Shipped ✅ and ✔ done, ✓\u{FE0F} see §12 and §501(c) with `§1`."
        let masked = p.mask(draft, maskEditMarkers: true)
        #expect(!masked.text.contains("§"))
        #expect(!masked.text.contains("✓"))
        #expect(!masked.text.contains("✔"))
        #expect(!masked.text.contains("✅"))
        #expect(!masked.text.contains("\u{FE0F}"))
        // Glossary term containing § stayed intact as a single protected entry!
        #expect(masked.originals.contains("§501(c)"))
        let restored = try p.restore(masked.text, from: masked)
        #expect(restored == draft)

        // Default mode leaves literal ✓/✔/✅/§ untouched (except glossary term).
        let plain = p.mask(draft)
        #expect(plain.text.contains("§12"))
        #expect(plain.text.unicodeScalars.contains("✓"))
        #expect(plain.text.contains("✅"))
    }

    @Test func parserStopsImmediatelyOnTokenZeroCheckmark() {
        let orig = "Thanks for the update! I'll check it tonight."
        let chunks = FixChunker.split(orig)
        var parser = FixEditStreamParser(original: orig, chunks: chunks, marked: true)
        let partial = parser.append("✓")
        #expect(partial == nil)
        #expect(parser.shouldStopImmediately)
        #expect(!parser.shouldAbort)
        #expect(parser.finish() == .clean)
    }

    @Test func parserCommitsMarkedChunksOnlyOnNewlineAndReconstructsLosslessly() {
        let orig = "Hi team,\n\n  - i checked teh config\n  - server looks fine."
        let chunks = FixChunker.split(orig)
        #expect(chunks.count == 3)
        var parser = FixEditStreamParser(original: orig, chunks: chunks, marked: true)

        // Mid-line deltas must NOT splice partial text or flash §2.
        #expect(parser.append("§2") == nil)
        #expect(parser.append(" - I checked") == nil)
        // Newline commits chunk 2 while preserving exact leading `"  "` indentation!
        let partial = parser.append(" the config\n")
        #expect(partial == "Hi team,\n\n  - I checked the config\n  - server looks fine.")
        #expect(parser.finish() == .edited("Hi team,\n\n  - I checked the config\n  - server looks fine.", changedChunks: 1))
    }

    @Test func parserAbortsOnDuplicateOrDecreasingIndices() {
        let orig = "First sentence here. Second sentence here. Third sentence here."
        let chunks = FixChunker.split(orig)
        var parser = FixEditStreamParser(original: orig, chunks: chunks, marked: true)
        #expect(parser.append("§2 Second fixed here.\n") != nil)
        #expect(!parser.shouldAbort)
        // Duplicate §2 triggers immediate greedy-loop abort.
        #expect(parser.append("§2 Second fixed again.\n") == nil)
        #expect(parser.shouldAbort)
        #expect(parser.finish() == .malformed)
    }

    @Test func parserDiscardsTruncatedTrailingLineAtMaxTokens() {
        let orig = "First sentence here. Second sentence here. Third sentence here."
        let chunks = FixChunker.split(orig)
        var parser = FixEditStreamParser(original: orig, chunks: chunks, marked: true)
        #expect(parser.append("§1 First fixed here.\n") != nil)
        // Simulate max_tokens cutting off §3 mid-word without newline.
        #expect(parser.append("§3 Third fi") == nil)
        #expect(parser.finish(wasTruncated: true) == .edited("First fixed here. Second sentence here. Third sentence here.", changedChunks: 1))
    }

    @Test func parserRejectsEmptyStraySectionAndBoundaryCaseShift() {
        let orig = "First sentence here. Second sentence here."
        let chunks = FixChunker.split(orig)

        // Empty replacement must be rejected (never silently delete a sentence).
        var p1 = FixEditStreamParser(original: orig, chunks: chunks, marked: true)
        _ = p1.append("§1    \n")
        #expect(p1.shouldAbort)
        #expect(p1.finish() == .malformed)

        // Stray § inside replacement must be rejected.
        var p2 = FixEditStreamParser(original: orig, chunks: chunks, marked: true)
        _ = p2.append("§1 First §2 broken.\n")
        #expect(p2.shouldAbort)

        // Dropping period on chunk 1 while same-line chunk 2 starts with uppercase triggers fallback.
        var p3 = FixEditStreamParser(original: orig, chunks: chunks, marked: true)
        _ = p3.append("§1 First sentence here\n")
        #expect(p3.finish() == .malformed)

        // No-op literal ✓ inside chunk 1 is dropped cleanly (never splices literal ✓ over user text).
        var p4 = FixEditStreamParser(original: orig, chunks: chunks, marked: true)
        _ = p4.append("§1 ✓\n")
        #expect(p4.finish() == .edited(orig, changedChunks: 0))

        // Mixed text containing leaked ✓ inside a marked chunk must be rejected.
        var p5 = FixEditStreamParser(original: orig, chunks: chunks, marked: true)
        _ = p5.append("§1 First sentence fixed ✓\n")
        #expect(p5.shouldAbort)
        #expect(p5.finish() == .malformed)
    }

    @Test func validatedHeaderOnlyAppliesToItsOwnLine() {
        let original = "First line.\r\nSecond line."
        let chunks = FixChunker.split(original)
        var parser = FixEditStreamParser(original: original, chunks: chunks, marked: true)
        for piece in ["§", "1 ", "A ", "café", " ☕️.", "\r"] {
            #expect(parser.append(piece) == nil)
            #expect(!parser.shouldAbort)
        }
        #expect(parser.append("\n§2 ") == "A café ☕️.\r\nSecond line.")
        _ = parser.append("Next")
        _ = parser.append(" §3")
        #expect(parser.shouldAbort)
        #expect(parser.finish() == .malformed)

        var repeated = FixEditStreamParser(original: original, chunks: chunks, marked: true)
        _ = repeated.append("§1 Revised")
        _ = repeated.append(".\n§1 ")
        #expect(repeated.shouldAbort)
    }

    @Test func parserHandlesCRLFAndEarlyAbortsBeforeNewline() {
        // 1) CRLF line endings inside model output commit every chunk cleanly.
        let orig = "Line one without period\r\nLine two here."
        let chunks = FixChunker.split(orig)
        #expect(chunks.count == 2)
        var p1 = FixEditStreamParser(original: orig, chunks: chunks, marked: true)
        // Adding a period on CRLF line 1 must NOT trigger cross-chunk same-line boundary shift!
        let partial = p1.append("§1 Line one with period.\r\n")
        #expect(partial == "Line one with period.\r\nLine two here.")
        #expect(p1.finish() == .edited("Line one with period.\r\nLine two here.", changedChunks: 1))

        // 2) Mixed \r\n\n paragraph break matches Python format_marked_input byte-for-byte.
        let mixedPara = FixChunker.split("First line.\r\n\nSecond paragraph.")
        #expect(FixChunker.formatMarkedInput(mixedPara) == "<message>\n§1 First line.\n\n§2 Second paragraph.\n</message>")

        // 3) Quote-wrapped terminator boundary shift is caught.
        let quoted = "He said \"hello.\" Next sentence."
        let qChunks = FixChunker.split(quoted)
        #expect(qChunks.count == 2)
        var pq = FixEditStreamParser(original: quoted, chunks: qChunks, marked: true)
        _ = pq.append("§1 He said \"hello\"\n")
        #expect(pq.finish() == .malformed)

        // 4) Early abort on plain prose (non-§ Token 0) without waiting for \n.
        var pProse = FixEditStreamParser(original: orig, chunks: chunks, marked: true)
        #expect(pProse.append("Line") == nil)
        #expect(pProse.shouldAbort)

        // 5) Early abort on duplicate §1 prefix before \n.
        var pDup = FixEditStreamParser(original: orig, chunks: chunks, marked: true)
        #expect(pDup.append("§1 Line one fixed.\n") != nil)
        #expect(!pDup.shouldAbort)
        #expect(pDup.append("§1 ") == nil)
        #expect(pDup.shouldAbort)

        // 6) Early abort on missing space (§2foo), out-of-range (§9 ), and mid-line stray §.
        var pNoSpace = FixEditStreamParser(original: orig, chunks: chunks, marked: true)
        _ = pNoSpace.append("§1foo")
        #expect(pNoSpace.shouldAbort)

        var pOOB = FixEditStreamParser(original: orig, chunks: chunks, marked: true)
        _ = pOOB.append("§9 ")
        #expect(pOOB.shouldAbort)

        var pStray = FixEditStreamParser(original: orig, chunks: chunks, marked: true)
        _ = pStray.append("§1 Fixed §2")
        #expect(pStray.shouldAbort)

        // 7) Unmarked truncation returns .malformed (never commits half a sentence).
        let singleOrig = "This is one long single sentence."
        var pTrunc = FixEditStreamParser(original: singleOrig, chunks: FixChunker.split(singleOrig), marked: false)
        _ = pTrunc.append("This is one long")
        #expect(pTrunc.finish(wasTruncated: true) == .malformed)
    }

    @Test func rewriterHybridEditFixCleanPartialRetryAndAttempt2Fallback() async throws {
        let cfg = EditFixConfig(
            checkTokenId: 169361,
            sectionTokenId: 17317,
            checkAliasTokenIds: [50615, 55242, 71723, 169286, 189551],
            sectionAliasTokenIds: [16137, 62159, 78335, 93441, 241244],
            deltaSingle: 1.5,
            deltaMulti: 2.0
        )

        final class MockGen: TextGenerator, @unchecked Sendable {
            struct Call: Sendable {
                let turns: [PromptTurn]
                let temperature: Float
                let cacheKey: String?
                let logitBiases: [(Int, Float)]
                let sectionTokenId: Int?
            }
            private let lock = NSLock()
            var calls: [Call] = []
            var scriptedOutputs: [[TextStreamEvent]]

            init(_ scriptedOutputs: [[TextStreamEvent]]) { self.scriptedOutputs = scriptedOutputs }
            convenience init(strings: [[String]]) {
                self.init(strings.map { $0.map(TextStreamEvent.text) })
            }

            func stream(
                _ turns: [PromptTurn], temperature: Float, maxTokens: Int, cacheKey: String?,
                logitBiases: [(Int, Float)], sectionTokenId: Int?
            ) -> AsyncThrowingStream<TextStreamEvent, Error> {
                let events: [TextStreamEvent] = lock.withLock {
                    calls.append(Call(turns: turns, temperature: temperature, cacheKey: cacheKey, logitBiases: logitBiases, sectionTokenId: sectionTokenId))
                    return scriptedOutputs.isEmpty ? [] : scriptedOutputs.removeFirst()
                }
                return AsyncThrowingStream { c in
                    for ev in events { c.yield(ev) }
                    c.finish()
                }
            }
        }

        // 1) Clean draft emits ✓ -> stops early, restores literal §/✅/✔, bans § + aliases on 1-chunk, applies capitalizingI!
        let g1 = MockGen(strings: [["✓", "extra_should_not_matter"]])
        let r1 = Rewriter(generator: g1, fixProtocol: .hybridEdit(cfg))
        let res1 = try await r1.check("Shipped ✅ — see §12, i checked it.", mode: .fix)
        #expect(res1.text == "Shipped ✅ — see §12, I checked it.")
        #expect(g1.calls.count == 1)
        #expect(g1.calls[0].cacheKey?.hasPrefix("fix-v2:") == true)
        #expect(g1.calls[0].logitBiases.contains(where: { $0.0 == 169361 && $0.1 == -1.5 }))
        #expect(g1.calls[0].logitBiases.contains(where: { $0.0 == 50615 && $0.1 == -100.0 }))
        // Unmarked 1-chunk Attempt 1 also hard-bans § and all § alias tokens!
        #expect(g1.calls[0].logitBiases.contains(where: { $0.0 == 17317 && $0.1 == -100.0 }))
        #expect(g1.calls[0].logitBiases.contains(where: { $0.0 == 16137 && $0.1 == -100.0 }))
        #expect(g1.calls[0].turns.last?.content.contains("✅") == false)
        #expect(g1.calls[0].turns.last?.content.contains("§") == false)

        // 2) Multi-chunk marked draft: Attempt 1 malformed -> Attempt 2 falls back to UNMARKED plain Fix
        //    on the EXACT SAME fix-v2 cacheKey with BOTH ✓ (+ aliases) and § (+ aliases) hard-banned!
        let g2 = MockGen(strings: [
            ["§99 bad index\n"], // malformed Attempt 1
            ["First sentence fixed. Second sentence looks fine."], // Attempt 2 unmarked plain Fix
        ])
        let r2 = Rewriter(generator: g2, fixProtocol: .hybridEdit(cfg))
        let res2 = try await r2.check("First sentance fixed. Second sentence looks fine.", mode: .fix)
        #expect(res2.text == "First sentence fixed. Second sentence looks fine.")
        #expect(g2.calls.count == 2)
        #expect(g2.calls[0].cacheKey == g2.calls[1].cacheKey) // Shared warm fix-v2 KV slot!
        #expect(g2.calls[0].turns.last?.content.contains("§1 ") == true)
        #expect(g2.calls[0].sectionTokenId == 17317)
        #expect(g2.calls[1].turns.last?.content.contains("§1 ") == false) // Unmarked fallback!
        #expect(g2.calls[1].sectionTokenId == nil)
        #expect(g2.calls[1].logitBiases.contains(where: { $0.0 == 169361 && $0.1 == -100.0 }))
        #expect(g2.calls[1].logitBiases.contains(where: { $0.0 == 17317 && $0.1 == -100.0 }))
        #expect(g2.calls[1].logitBiases.contains(where: { $0.0 == 16137 && $0.1 == -100.0 }))

        // 3) Retry ("Try again") hard-bans ✓ (-100) so it never repeats "Nothing to fix".
        let g3 = MockGen(strings: [["§1 First sentence fixed.\n"]])
        let r3 = Rewriter(generator: g3, fixProtocol: .hybridEdit(cfg))
        var res3: RewriteResult?
        for try await ev in r3.run("First sentance fixed. Second sentence looks fine.", mode: .fix, retry: true) {
            if case .finished(let r) = ev { res3 = r }
        }
        #expect(res3?.text == "First sentence fixed. Second sentence looks fine.")
        #expect(g3.calls[0].logitBiases.contains(where: { $0.0 == 169361 && $0.1 == -100.0 }))

        // 4) Unmarked protocol-leak hardening (Fable Review #3 Must-Fix #2):
        //    Wrapped `✓` (`<think>...</think>✓`, `<message>\n✓\n</message>`, `"✓"`) resolves as clean
        //    instead of overwriting the user's draft with literal `"✓"`.
        for leak in ["<think>looks ok</think>✓", "<message>\n✓\n</message>", "\"✓\""] {
            let g = MockGen(strings: [[leak]])
            let r = Rewriter(generator: g, fixProtocol: .hybridEdit(cfg))
            let out = try await r.check("Looks good!", mode: .fix)
            #expect(out.text == "Looks good!", "Leak \(leak) must resolve to clean draft")
            #expect(g.calls.count == 1)
        }

        //    Stray `§` / `✓` leaks (lone `§`, `fixed ✓`, or `§3 ...` on an unmarked 1-chunk draft)
        //    are rejected on Attempt 1 and fall back cleanly to Attempt 2!
        for badLeak in ["§", "Looks good! ✓", "§3 Looks great!"] {
            let g = MockGen(strings: [[badLeak], ["Looks great!"]])
            let r = Rewriter(generator: g, fixProtocol: .hybridEdit(cfg))
            let out = try await r.check("Looks gr8!", mode: .fix)
            #expect(out.text == "Looks great!")
            #expect(g.calls.count == 2)
        }

        //    24-line (>maxChunks) drafts now run as Windowed Hybrid Edit-only Fix (2 marked windows
        //    reusing the exact same warm `fix-v2:` slot with `✓` enabled on clean windows!).
        let draft24 = (1...24).map { "Line \($0) is here." }.joined(separator: "\n")
        let g24 = MockGen(strings: [["§3 Line 3 fixed.\n"], ["✓"]])
        let r24 = Rewriter(generator: g24, fixProtocol: .hybridEdit(cfg))
        let out24 = try await r24.check(draft24, mode: .fix)
        let expected24 = (1...24).map { $0 == 3 ? "Line 3 fixed." : "Line \($0) is here." }.joined(separator: "\n")
        #expect(out24.text == expected24)
        #expect(g24.calls.count == 2)
        #expect(g24.calls[0].cacheKey == g24.calls[1].cacheKey)
        #expect(g24.calls[0].turns.last?.content.contains("§1 ") == true)
        #expect(g24.calls[1].turns.last?.content.contains("§1 ") == true)
        #expect(g24.calls[0].logitBiases.contains(where: { $0.0 == 169361 && $0.1 == -2.0 }))

        //    Single-window marked -> unmarked Attempt 2 fallback keeps temperature = 0 so PLD stays alive!
        #expect(g2.calls[0].temperature == 0)
        #expect(g2.calls[1].temperature == 0)

        // 5) Real `.truncated` event propagation (Fable + Carbon Must-Fix #3/#2):
        //    Marked stream hitting maxTokens mid-§3 is asked again with more room: the chopped §3 is
        //    never pasted, and §1 alone is never shown as the whole Fix.
        let gTrunc = MockGen([
            [.text("§1 First sentence fixed.\n"), .text("§3 Third sent"), .truncated],
            [.text("§1 First sentence fixed.\n"), .text("§3 Third sentence is OK.")],
        ])
        let rTrunc = Rewriter(generator: gTrunc, fixProtocol: .hybridEdit(cfg))
        let outTrunc = try await rTrunc.check("First sentance fixed. Second sentence ok. Third sentence are ok.", mode: .fix)
        #expect(outTrunc.text == "First sentence fixed. Second sentence ok. Third sentence is OK.")
        #expect(gTrunc.calls.count == 2)
    }

    private struct ParserParityVector: Decodable {
        let src: String
        let marked: Bool
        let raw: String
        let expected: String
        let status: String
    }

    @Test func realHeldOutModelOutputParserAndRewriterParity() async throws {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent()
            .deletingLastPathComponent()
            .appendingPathComponent("Fixtures/parser_parity_vectors.json")
        let vectors = try JSONDecoder().decode([ParserParityVector].self, from: Data(contentsOf: url))
        #expect(vectors.count == 30)

        let cfg = EditFixConfig(
            checkTokenId: 169361,
            sectionTokenId: 17317,
            checkAliasTokenIds: [50615, 55242, 71723, 169286, 189551],
            sectionAliasTokenIds: [16137, 62159, 78335, 93441, 241244],
            deltaSingle: 3.0,
            deltaMulti: 4.0
        )

        final class SingleReplayGen: TextGenerator, @unchecked Sendable {
            let chunks: [String]
            init(_ raw: String) {
                // Split into realistic 3-scalar streaming token deltas.
                var out: [String] = []
                let scalars = Array(raw.unicodeScalars)
                var i = 0
                while i < scalars.count {
                    let end = min(i + 3, scalars.count)
                    out.append(String(String.UnicodeScalarView(scalars[i..<end])))
                    i = end
                }
                self.chunks = out
            }
            func stream(
                _ turns: [PromptTurn], temperature: Float, maxTokens: Int, cacheKey: String?,
                logitBiases: [(Int, Float)], sectionTokenId: Int?
            ) -> AsyncThrowingStream<TextStreamEvent, Error> {
                let chunks = self.chunks
                return AsyncThrowingStream { c in
                    for s in chunks { c.yield(.text(s)) }
                    c.finish()
                }
            }
        }

        for (idx, vec) in vectors.enumerated() {
            let chunks = FixChunker.split(vec.src)
            #expect((chunks.count >= 2 && chunks.count <= FixChunker.maxChunks) == vec.marked, "Vector \(idx) marked mismatch")

            // 1) Token-by-token parser parity + zero raw protocol markers in streamed partials.
            var parser = FixEditStreamParser(original: vec.src, chunks: chunks, marked: vec.marked)
            for scalar in vec.raw.unicodeScalars {
                if let partial = parser.append(String(scalar)) {
                    #expect(!FixEditStreamParser.containsProtocolMarker(partial), "Vector \(idx) flashed protocol marker in partial")
                }
                if parser.shouldStopImmediately || parser.shouldAbort { break }
            }
            let outcome = parser.finish(wasTruncated: false)
            switch outcome {
            case .clean:
                #expect(vec.status == "clean", "Vector \(idx) unexpected .clean")
                #expect(vec.expected == vec.src)
            case .edited(let text, _):
                #expect(text == vec.expected, "Vector \(idx) reconstructed mismatch")
            case .malformed:
                Issue.record("Vector \(idx) unexpectedly malformed for raw=\(vec.raw)")
            }

            // 2) Full Rewriter pipeline parity (Protector -> Parser -> answer -> capitalizingI -> isOffTask -> restore -> FixGuard).
            let gen = SingleReplayGen(vec.raw)
            let rewriter = Rewriter(generator: gen, fixProtocol: .hybridEdit(cfg))
            let result = try await rewriter.check(vec.src, mode: .fix)
            let expectedAfterGuards = FixGuard.evaluate(
                original: vec.src,
                corrected: FixGuard.replacingAddedDashes(
                    in: FixGuard.capitalizingI(vec.expected),
                    keeping: vec.src
                )
            ).text
            #expect(result.text == expectedAfterGuards, "Vector \(idx) full Rewriter pipeline mismatch")
        }
    }

    @Test func gemma4BestEditFixConfigHasCalibratedIdsAndAliases() {
        let cfg = EditFixConfig.gemma4Best
        #expect(cfg.checkTokenId == 240721)
        #expect(cfg.sectionTokenId == 237630)
        #expect(cfg.checkAliasTokenIds == [71201, 92646, 113452, 132479, 240273, 240732])
        #expect(cfg.sectionAliasTokenIds == [7215, 41095, 67760, 103868])
        #expect(cfg.deltaSingle == 5.0)
        #expect(cfg.deltaMulti == 4.0)

        let singleBiases = Dictionary(uniqueKeysWithValues: cfg.logitBiases(marked: false, suppressSection: true))
        #expect(singleBiases[240721] == -5.0)
        #expect(singleBiases[237630] == -100.0)
        for id in cfg.checkAliasTokenIds + cfg.sectionAliasTokenIds {
            #expect(singleBiases[id] == -100.0)
        }

        let multiBiases = Dictionary(uniqueKeysWithValues: cfg.logitBiases(marked: true))
        #expect(multiBiases[240721] == -4.0)
        #expect(multiBiases[237630] == nil)
    }

    @Test func fixChunkerSplitWindowsLosslessParagraphAlignedAndMergesTinyTails() {
        // 1) 30-line indented bullet list with paragraph breaks -> lossless windows <= 16 chunks.
        let bullets = (1...30).map { i -> String in
            let sep = (i % 10 == 0 && i < 30) ? "\n\n" : (i < 30 ? "\n" : "")
            return "  - Bullet item \(i) has details.\(sep)"
        }.joined()
        let wBullets = FixChunker.splitWindows(bullets)
        #expect(wBullets.count >= 2)
        #expect(wBullets.map(\.raw).joined() == bullets)
        for w in wBullets {
            #expect(w.chunks.count >= 2 && w.chunks.count <= 16)
            #expect(FixChunker.reconstruct(w.chunks) == w.raw)
        }
        // Must split cleanly at the \n\n paragraph breaks!
        #expect(wBullets[0].raw.hasSuffix("\n\n"))

        // 2) 15-line draft (14 + 1 tiny tail) merges tail into 15-chunk single window (<= 16).
        let lines15 = (1...15).map { "Line \($0) is short." }.joined(separator: "\n")
        let w15 = FixChunker.splitWindows(lines15, maxChunks: 14, maxChars: 1500)
        #expect(w15.map(\.raw).joined() == lines15)
        #expect(w15.count == 1)
        #expect(w15[0].chunks.count == 15)

        // 3) Large 4,500-char multi-paragraph doc (6 paragraphs × 6 sentences = 36 chunks) -> <= 16 chunks & lossless.
        let para = (1...6).map { "Sentence \($0) explains the project timeline clearly and concisely." }.joined(separator: " ")
        let doc = Array(repeating: para, count: 10).joined(separator: "\n\n")
        let wDoc = FixChunker.splitWindows(doc)
        #expect(wDoc.count >= 3)
        #expect(wDoc.map(\.raw).joined() == doc)
        for w in wDoc {
            #expect(w.chunks.count >= 2 && w.chunks.count <= 16)
        }

        // 4) CRLF preservation across windows.
        let crlfDoc = (1...25).map { "Line \($0) here." }.joined(separator: "\r\n")
        let wCRLF = FixChunker.splitWindows(crlfDoc)
        #expect(wCRLF.map(\.raw).joined() == crlfDoc)
    }

    @Test func rewriterWindowedEditFixProgressivePatchesPlaceholdersAndPerWindowFallback() async throws {
        let cfg = EditFixConfig.qwen35Fast
        final class WindowMockGen: TextGenerator, @unchecked Sendable {
            struct Call: Sendable {
                let temperature: Float
                let cacheKey: String?
                let marked: Bool
            }
            private let lock = NSLock()
            var calls: [Call] = []
            var outputs: [[String]]
            init(_ outputs: [[String]]) { self.outputs = outputs }
            func stream(
                _ turns: [PromptTurn], temperature: Float, maxTokens: Int, cacheKey: String?,
                logitBiases: [(Int, Float)], sectionTokenId: Int?
            ) -> AsyncThrowingStream<TextStreamEvent, Error> {
                let seq: [String] = lock.withLock {
                    calls.append(Call(temperature: temperature, cacheKey: cacheKey, marked: sectionTokenId != nil))
                    return outputs.isEmpty ? [] : outputs.removeFirst()
                }
                return AsyncThrowingStream { c in
                    for s in seq { c.yield(.text(s)) }
                    c.finish()
                }
            }
        }

        // 30 lines across 3 paragraphs (10 lines each) with a protected @mention in window 2.
        let p1 = (1...10).map { "First block line \($0) ok." }.joined(separator: "\n")
        let p2 = (1...10).map { $0 == 2 ? "Second block @ravi teh typo." : "Second block line \($0) ok." }.joined(separator: "\n")
        let p3 = (1...10).map { "Third block line \($0) ok." }.joined(separator: "\n")
        let draft = [p1, p2, p3].joined(separator: "\n\n")

        // Window 0: clean (✓); Window 1: malformed marked -> per-window unmarked fallback at temp=0!; Window 2: clean (✓).
        let fixedP2 = (1...10).map { $0 == 2 ? "Second block {{1}} the typo." : "Second block line \($0) ok." }.joined(separator: "\n")
        let gen = WindowMockGen([
            ["✓"],
            ["§99 bad\n"],
            [fixedP2],
            ["✓"],
        ])
        let rewriter = Rewriter(generator: gen, fixProtocol: .hybridEdit(cfg))
        var patches: [String] = []
        var streamPartials: [String] = []
        var finished: RewriteResult?
        for try await ev in rewriter.run(draft, mode: .fix) {
            switch ev {
            case .partial(let s): streamPartials.append(s)
            case .partialPatch(let s): patches.append(s)
            case .finished(let r): finished = r
            }
        }
        let expected = [
            p1,
            (1...10).map { $0 == 2 ? "Second block @ravi the typo." : "Second block line \($0) ok." }.joined(separator: "\n"),
            p3,
        ].joined(separator: "\n\n")
        #expect(finished?.text == expected)
        #expect(streamPartials.isEmpty)
        #expect(!patches.isEmpty)
        #expect(patches.last == expected)
        // All 4 calls share the exact same warm `fix-v2:` KV slot, and fallback kept temp = 0 for PLD!
        #expect(gen.calls.count == 4)
        #expect(Set(gen.calls.compactMap(\.cacheKey)).count == 1)
        #expect(gen.calls[0].marked == true)
        #expect(gen.calls[1].marked == true)
        #expect(gen.calls[2].marked == false)
        #expect(gen.calls[2].temperature == 0)
        #expect(gen.calls[3].marked == true)
    }
}
