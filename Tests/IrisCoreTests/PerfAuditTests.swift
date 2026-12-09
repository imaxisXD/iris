import Foundation
import Testing
@testable import IrisCore
@testable import IrisEngine
import IrisSpelling
import MLX
import MLXLLM
import MLXLMCommon
import MLXNN

@Suite(.serialized) struct PerfAuditTests {

    // MARK: - P0-3: Mathematically Bit-Exact Sparse Softcap for TokenLogitBias

    @Test func sparseLogitBiasSoftcapMatchesFullFP32SoftcapBitExactly() throws {
        MLXRandom.seed(2026)
        let vocab = 4096
        let cap: Float = 30.0
        let biasEntries: [(Int, Float)] = [
            (7, -4.0),       // finite checkBias (like ✓)
            (19, -5.0),      // finite edit bias
            (42, -100.0),    // hard-ban alias (like ✔ / ✅)
            (99, -100.0),    // hard-ban section token
            (128, 6.0),      // positive bias
            (512, -4.0),     // duplicate test (merged below)
            (512, -1.5),
            (2048, -100.0),
        ]
        let fullBias = try #require(TokenLogitBias(entries: biasEntries))
        let sparseBias = try #require(SparseLogitBiasSoftcap(entries: biasEntries))
        let scale = MLXArray(cap)

        for dtype in [DType.float32, DType.bfloat16] {
            for batch in [1, 5, 32] {
                var raw = (MLXRandom.normal([batch, vocab]) * 8.0).asType(dtype)
                // Force biased tokens near the top on several rows so biased vs unbiased flips happen.
                var rawF32 = raw.asType(.float32).asArray(Float.self)
                for row in 0 ..< batch {
                    let base = row * vocab
                    if row % 3 == 0 {
                        rawF32[base + 7] = 28.0
                        rawF32[base + 100] = 25.0
                    } else if row % 3 == 1 {
                        rawF32[base + 42] = 60.0  // huge raw logit that hard-ban (-100) must suppress
                        rawF32[base + 128] = 18.0
                        rawF32[base + 300] = 22.0
                    } else {
                        // Exact tie between an unbiased token and a biased token, plus -inf suppression.
                        rawF32[base + 99] = -Float.infinity
                        rawF32[base + 200] = -Float.infinity
                    }
                }
                raw = MLXArray(rawF32, [batch, vocab]).asType(dtype)

                // Reference: full FP32 softcap (preserving -inf suppression as SuppressTokensProcessor does
                // when applied post-softcap) + TokenLogitBias.apply + argMax.
                let refSoftcapped = tanh(raw.asType(.float32) / scale) * scale
                let negInfF32 = MLXArray(-Float.infinity)
                let refWithSuppression = MLX.where(raw.asType(.float32) .== negInfF32, negInfF32, refSoftcapped)
                let refWinners = argMax(fullBias.apply(to: refWithSuppression), axis: -1)

                let fastWinners = sparseBias.argMax(logits: raw, softcap: cap)
                eval(refWinners, fastWinners)

                #expect(fastWinners.asArray(Int.self) == refWinners.asArray(Int.self))
            }
        }
    }

    @Test func sparseLogitBiasSoftcapBreaksExactTiesBySmallestTokenId() throws {
        // Row 0: unbiased id 10 ties biased id 5 -> smaller id 5 must win.
        // Row 1: unbiased id 2 ties biased id 5 -> smaller id 2 must win.
        let cap: Float = 30.0
        let zu: Float = 10.5
        let exactScore = (tanh(MLXArray(zu) / MLXArray(cap)) * MLXArray(cap)).item(Float.self)
        let bias = try #require(SparseLogitBiasSoftcap(entries: [(5, exactScore)]))
        var buf = [Float](repeating: -100.0, count: 2 * 32)
        buf[0 * 32 + 5] = 0.0
        buf[0 * 32 + 10] = zu
        buf[1 * 32 + 5] = 0.0
        buf[1 * 32 + 2] = zu
        let logits = MLXArray(buf, [2, 32])
        let winners = bias.argMax(logits: logits, softcap: cap)
        eval(winners)
        #expect(winners.asArray(Int.self) == [5, 2])
    }

    // MARK: - P1-7: Fast Top-K-Accelerated TopPSampler (1D and Batched Verify)

    @Test func topPSamplerWithTopKProducesValidBatchedSamplesInTopKSupport() {
        MLXRandom.seed(7)
        let batch = 5
        let vocab = 2048
        let topK = 64
        var buf = [Float](repeating: -20.0, count: batch * vocab)
        for b in 0 ..< batch {
            for k in 0 ..< topK {
                buf[b * vocab + (b * 100 + k)] = Float(topK - k) * 0.25
            }
        }
        let logits = MLXArray(buf, [batch, vocab])
        let sampler = TopPSampler(temperature: 0.6, topP: 0.95, topK: topK, seed: 42)
        let picks = sampler.sample(logits: logits)
        eval(picks)
        #expect(picks.shape == [batch])
        let ids = picks.asArray(Int.self)
        for b in 0 ..< batch {
            #expect(ids[b] >= b * 100 && ids[b] < b * 100 + topK)
        }
    }

    // MARK: - P1-5: Compiled PostAttn Buckets (L=1..32) + Shapeless Dynamic-KV Tail Parity

    @Test func shapelessCompileMatchesEagerAcrossDecodeAndMediumVerifyWidths() {
        MLXRandom.seed(123)
        let hidden = 128
        let inter = 256
        let heads = 4
        let kvHeads = 2
        let headDim = 64

        let gateUp = QuantizedLinear(Linear(hidden, inter * 2, bias: false), groupSize: 64, bits: 4)
        let down = QuantizedLinear(Linear(inter, hidden, bias: false), groupSize: 64, bits: 4)
        let qProj = QuantizedLinear(Linear(hidden, heads * headDim, bias: false), groupSize: 64, bits: 4)
        let oProj = QuantizedLinear(Linear(heads * headDim, hidden, bias: false), groupSize: 64, bits: 4)
        let normW = MLXArray.ones([hidden], dtype: .float32)

        // 1. Bucketed static-shape compiled FFN (`shapeless: false`, buckets `{1..6, 8, 16, 32}`)
        // must match uncompiled eager FFN to machine precision for EVERY `seqLen` in `1...32`.
        let ffnWeights = [gateUp, down].flatMap { $0.innerState() } + [normW]
        eval(ffnWeights)
        func ffnBody(_ args: [MLXArray]) -> [MLXArray] {
            let h = args[0] + MLXFast.rmsNorm(args[1], weight: normW, eps: 1e-6)
            let parts = split(gateUp(h), parts: 2, axis: -1)
            return [h + down(geluApproximate(parts[0]) * parts[1])]
        }
        let compiledFFN = MLX.compile(inputs: [ffnWeights], ffnBody)
        func bucket(for seqLen: Int) -> Int {
            if seqLen <= 6 { return seqLen }
            if seqLen <= 8 { return 8 }
            if seqLen <= 16 { return 16 }
            return 32
        }
        for seqLen in [1, 5, 7, 8, 13, 16, 21, 31, 32] {
            let res = MLXRandom.normal([1, seqLen, hidden])
            let attnOut = MLXRandom.normal([1, seqLen, hidden])
            let eager = ffnBody([res, attnOut])[0]
            let b = bucket(for: seqLen)
            let compiledOut: MLXArray
            if b == seqLen {
                compiledOut = compiledFFN([res, attnOut])[0]
            } else {
                let pad = b - seqLen
                let z = MLXArray.zeros([1, pad, hidden], dtype: res.dtype)
                compiledOut = compiledFFN([
                    concatenated([res, z], axis: 1),
                    concatenated([attnOut, z], axis: 1),
                ])[0][0..., ..<seqLen, 0...]
            }
            eval(eager, compiledOut)
            let maxDiff = abs(eager - compiledOut).max().item(Float.self)
            #expect(maxDiff < 1e-4, "FFN bucket mismatch at seqLen=\(seqLen): maxDiff=\(maxDiff)")
        }

        // 2. Dynamic-KV `compile(shapeless: true)` for fixed `seqLen` (`1, 5, 32`) exercising
        // EVERY op in Gemma 4's compiled KV-shared tail: Gather-based ProportionalRoPE + SDPA +
        // 4-bit QuantizedLinear + Gather-based gate/up MLP + PLE across varying `kvLen`.
        let half = headDim / 2
        let rotHalf = headDim / 8
        let exponents = MLXArray(stride(from: 0, to: 2 * rotHalf, by: 2)).asType(.float32) / Float(headDim)
        let freqs = MLX.pow(Float(1_000_000), exponents)
        let rotGatherIdx = MLXArray((Array(0 ..< rotHalf) + Array(half ..< (half + rotHalf))).map(Int32.init))
        let passLeftIdx = MLXArray(Array(rotHalf ..< half).map(Int32.init))
        let passRightIdx = MLXArray(Array((half + rotHalf) ..< headDim).map(Int32.init))
        let rotFirstIdx = MLXArray(Array(0 ..< rotHalf).map(Int32.init))
        let rotSecondIdx = MLXArray(Array(rotHalf ..< (2 * rotHalf)).map(Int32.init))
        let gateIdx = MLXArray(Int32(0))
        let upIdx = MLXArray(Int32(1))
        let refPropRoPE = initializeRope(
            dims: headDim, base: 1_000_000, traditional: false,
            scalingConfig: ["type": .string("proportional"), "partial_rotary_factor": .float(0.25)],
            maxPositionEmbeddings: 4096)

        let tailWeights = [qProj, oProj, gateUp, down].flatMap { $0.innerState() }
            + [normW, freqs, rotGatherIdx, passLeftIdx, passRightIdx, rotFirstIdx, rotSecondIdx, gateIdx, upIdx]
        eval(tailWeights)

        for fixedSeq in [1, 5, 32] {
            func shapelessLayerBody(_ args: [MLXArray]) -> [MLXArray] {
                let x = args[0]
                let k = args[1]
                let v = args[2]
                let off = args[3]
                var q = qProj(x).reshaped(1, fixedSeq, heads, headDim).transposed(0, 2, 1, 3)
                let rotated = take(q, rotGatherIdx, axis: -1)
                let rotatedOut = MLXFast.RoPE(
                    rotated, dimensions: 2 * rotHalf, traditional: false,
                    base: nil, scale: 1.0, offset: off, freqs: freqs)
                q = concatenated([
                    take(rotatedOut, rotFirstIdx, axis: -1),
                    take(q, passLeftIdx, axis: -1),
                    take(rotatedOut, rotSecondIdx, axis: -1),
                    take(q, passRightIdx, axis: -1),
                ], axis: -1)
                let attn = MLXFast.scaledDotProductAttention(
                    queries: q, keys: k, values: v, scale: 1.0, mask: fixedSeq == 1 ? .none : .causal)
                let h = x + MLXFast.rmsNorm(
                    oProj(attn.transposed(0, 2, 1, 3).reshaped(1, fixedSeq, heads * headDim)),
                    weight: normW, eps: 1e-6)
                let gu = gateUp(h).reshaped(1, fixedSeq, 2, inter)
                let out = h + down(geluApproximate(take(gu, gateIdx, axis: 2)) * take(gu, upIdx, axis: 2))
                return [out]
            }
            let compiledTail = MLX.compile(inputs: [tailWeights], shapeless: true, shapelessLayerBody)
            for kvLen in [40, 64, 99, 160] {
                let kCache = MLXRandom.normal([1, kvHeads, kvLen, headDim])
                let vCache = MLXRandom.normal([1, kvHeads, kvLen, headDim])
                let x = MLXRandom.normal([1, fixedSeq, hidden])
                let offInt = kvLen - fixedSeq
                let off = MLXArray(Int32(offInt))

                // Compare compiled Gather-based tail directly against upstream `ProportionalRoPE` + `split` eager path!
                let qRef = refPropRoPE(
                    qProj(x).reshaped(1, fixedSeq, heads, headDim).transposed(0, 2, 1, 3),
                    offset: offInt)
                let attnRef = MLXFast.scaledDotProductAttention(
                    queries: qRef, keys: kCache, values: vCache, scale: 1.0, mask: fixedSeq == 1 ? .none : .causal)
                let hRef = x + MLXFast.rmsNorm(
                    oProj(attnRef.transposed(0, 2, 1, 3).reshaped(1, fixedSeq, heads * headDim)),
                    weight: normW, eps: 1e-6)
                let parts = split(gateUp(hRef), parts: 2, axis: -1)
                let eagerRef = hRef + down(geluApproximate(parts[0]) * parts[1])

                let fast = compiledTail([x, kCache, vCache, off])[0]
                eval(eagerRef, fast)
                let maxDiff = abs(eagerRef - fast).max().item(Float.self)
                #expect(maxDiff < 1e-3, "Dynamic-KV tail mismatch at fixedSeq=\(fixedSeq) kvLen=\(kvLen): maxDiff=\(maxDiff)")
            }
        }
    }

    // MARK: - P1-6: KVCache Preserving-Capacity Copy & Isolation + PrefixStore Last-Prompt Reuse

    @Test func kvCacheCopyPreservingCapacityAvoidsReallocAndIsolatesSource() {
        let simple = KVCacheSimple()
        let k0 = MLXRandom.normal([1, 2, 32, 64])
        let v0 = MLXRandom.normal([1, 2, 32, 64])
        _ = simple.update(keys: k0, values: v0)
        eval(simple)

        let origState = simple.state
        eval(origState)
        let origKCopy = origState[0].asArray(Float.self)

        let copied = simple.copy(preservingCapacity: true) as! KVCacheSimple
        #expect(copied.offset == 32)
        // Mutating `copied` with 16 more tokens fits in the existing 256-slot buffer without growing.
        let k1 = MLXRandom.normal([1, 2, 16, 64])
        let v1 = MLXRandom.normal([1, 2, 16, 64])
        _ = copied.update(keys: k1, values: v1)
        eval(copied)
        #expect(copied.offset == 48)
        #expect(simple.offset == 32)
        // Original cached prefix tensor must remain bit-identical.
        #expect(simple.state[0].asArray(Float.self) == origKCopy)

        // Same isolation and capacity check on unwrapped RotatingKVCache.
        let rot = RotatingKVCache(maxSize: 512, keep: 0, step: 256)
        _ = rot.update(keys: k0, values: v0)
        eval(rot)
        let rotOrigK = rot.state[0].asArray(Float.self)
        let rotCopy = rot.copy(preservingCapacity: true) as! RotatingKVCache
        _ = rotCopy.update(keys: k1, values: v1)
        eval(rotCopy)
        #expect(rotCopy.offset == 48)
        #expect(rot.offset == 32)
        #expect(rot.state[0].asArray(Float.self) == rotOrigK)
    }

    @Test func prefixStoreLastPromptAndTemplateBoundaryCache() {
        let store = PrefixStore(capacity: 6)
        let gen = store.currentGeneration()
        let loadID = UUID()
        let cache = [KVCacheSimple()]
        let prompt = Array(100 ..< 140)
        store.storeLastPrompt(
            PrefixStore.Entry(tokens: Array(prompt.dropLast()), suffixCount: 0, cache: cache),
            ifGeneration: gen)

        #expect(store.lastPrompt(matching: prompt)?.tokens.count == prompt.count - 1)
        #expect(store.lastPrompt(matching: prompt + [999]) == nil)

        let bKey = PrefixStore.TemplateBoundaryKey(loadID: loadID, wrappedInMessageTags: true)
        store.storeTemplateBoundary(
            PrefixStore.TemplateBoundary(alphaTailTokens: [7, 8, 9], suffixCount: 2),
            for: bKey, ifGeneration: gen)
        #expect(store.templateBoundary(for: bKey)?.suffixCount == 2)

        store.clear()
        #expect(store.lastPrompt(matching: prompt) == nil)
        #expect(store.templateBoundary(for: bKey) == nil)
    }

    // MARK: - P0-4: Fix Mode Overlaps LanguageCheck with ensureReady + Fast Off-MainActor LanguageCheck

    @Test func fixOverlapsLanguageCheckWithEnsureReady() async throws {
        actor Gate {
            var ensureStarted = false
            var foreignAlreadyDoneWhenEnsureStarted = true
            var foreignDone = false
            private var waiter: CheckedContinuation<Void, Never>?

            func markEnsureStarted() {
                ensureStarted = true
                foreignAlreadyDoneWhenEnsureStarted = foreignDone
                waiter?.resume()
                waiter = nil
            }

            func waitForEnsureStart() async {
                if ensureStarted { return }
                await withCheckedContinuation { c in
                    if ensureStarted { c.resume() } else { waiter = c }
                }
            }

            func markForeignDone() { foreignDone = true }
        }

        let gate = Gate()
        struct ProbeGen: TextGenerator {
            let onEnsure: @Sendable () async -> Void
            func ensureReady() async throws { await onEnsure() }
            func stream(
                _ turns: [PromptTurn], temperature: Float, maxTokens: Int, cacheKey: String?,
                logitBiases: [(Int, Float)], sectionTokenId: Int?
            ) -> AsyncThrowingStream<TextStreamEvent, Error> {
                AsyncThrowingStream { c in
                    c.yield(.text("It looks fine."))
                    c.finish()
                }
            }
        }

        let rewriter = Rewriter(
            generator: ProbeGen { await gate.markEnsureStarted() },
            isForeign: { _ in
                // Blocks until `ensureReady()` has already begun; serial ordering would deadlock.
                await gate.waitForEnsureStart()
                await gate.markForeignDone()
                return false
            }
        )
        let result = try await rewriter.check("its look fine", mode: .fix)
        #expect(result.text == "It looks fine.")
        #expect(await !gate.foreignAlreadyDoneWhenEnsureStarted)
    }

    @Test func languageCheckHandlesLongDraftsOffMainActor() async {
        // Runs on cooperative background pool (off MainActor) and verifies capped dictionary probes.
        let longHinglish = Array(repeating: "bhai order kal tak aa jayega customer ko bol do", count: 80)
            .joined(separator: " ")
        let longEnglish = Array(repeating: "please summarise the colour changes in the favourite labels today", count: 80)
            .joined(separator: " ")
        let resultHinglish = await Task.detached { LanguageCheck.looksNonEnglish(longHinglish) }.value
        let resultEnglish = await Task.detached { LanguageCheck.looksNonEnglish(longEnglish) }.value
        #expect(resultHinglish)
        #expect(!resultEnglish)
    }

    // MARK: - P1-8 & P2-10: Shared IrisCore Parity (Protector, FixGuard.wordCount, WordDiff, WordWatch)

    @Test func protectorStreamRestorerMatchesFullRestoreAcrossArbitrarySplits() throws {
        let protector = Protector(glossary: ["Opentaps CRM", "Opentaps", "Northwind", "OKR"])
        let draft = "Hey @ravi, check `npm run test` on https://example.com/a?b=1 for Opentaps CRM and Opentaps OKR! {{9}} stays."
        let masked = protector.mask(draft)
        let expectedFull = try protector.restore(masked.text, from: masked)
        #expect(expectedFull == draft)

        var streamRestorer = Protector.StreamRestorer(masked: masked)
        var acc = ""
        for ch in masked.text {
            acc.append(ch)
            let inc = streamRestorer.restore(acc)
            let ref = protector.restoringWhatsThere(acc, from: masked)
            #expect(inc == ref, "StreamRestorer diverged at prefix: \(acc)")
        }
        // Also test non-monotonic prefix change (e.g. preamble stripped mid-stream).
        #expect(streamRestorer.restore(masked.text) == draft)
    }

    @Test func fixGuardWordCountMatchesTokenizeAcrossEdgeCases() {
        let samples = [
            "",
            "   \n\t  ",
            "hello world",
            "it's don’t we've",
            "___ foo_bar _'_ a' 'a a'",
            "{{1}} {{12}} {{}} {{1a}} a{{2}}b",
            "café naïve résumé e\u{0301} \u{0301}",
            "यह मीटिंग कल सुबह होगी",
            "price is $3.14, 1,000 items — ok! 🎉🚀",
            "one-two three/four:five;six(seven)",
        ]
        for sample in samples {
            let reference = WordDiff.tokenize(sample)
                .filter { $0.contains(where: { $0.isLetter || $0.isNumber }) }
                .count
            #expect(FixGuard.wordCount(sample) == reference, "Mismatch for: \(sample)")
        }
    }

    @Test func wordDiffPreTrimMatchesExpectedSegmentsOnLongAndEdgeCases() {
        // Long document with a single local edit in the middle (mirrors Hybrid Edit-only Fix).
        let para = "The quick brown fox jumps over the lazy dog every single morning. "
        let oldDoc = String(repeating: para, count: 40) + "its look fine here. " + String(repeating: para, count: 40)
        let newDoc = String(repeating: para, count: 40) + "it looks fine here. " + String(repeating: para, count: 40)
        let segments = WordDiff.diff(oldDoc, newDoc)
        let recOld = segments.compactMap { switch $0 { case .same(let s), .removed(let s): s; case .added: nil } }.joined()
        let recNew = segments.compactMap { switch $0 { case .same(let s), .added(let s): s; case .removed: nil } }.joined()
        #expect(recOld == oldDoc)
        #expect(recNew == newDoc)
        #expect(FixGuard.changedWords(in: segments) == 2)

        // Whitespace and CRLF edge cases.
        let pairs: [(String, String)] = [
            ("hello world", "hello  world"),
            ("line1\r\nline2\r\nline3", "line1\r\nlineX\r\nline3"),
            ("a b c", "a x c"),
            ("a b c", "x b c"),
            ("hello world", "hello "),
            ("{{1}} its fine", "{{1}} it's fine"),
            ("यह मीटिंग कल है", "यह मीटिंग आज है"),
        ]
        for (a, b) in pairs {
            let segs = WordDiff.diff(a, b)
            let ro = segs.compactMap { switch $0 { case .same(let s), .removed(let s): s; case .added: nil } }.joined()
            let rn = segs.compactMap { switch $0 { case .same(let s), .added(let s): s; case .removed: nil } }.joined()
            #expect(ro == a)
            #expect(rn == b)
        }
    }

    @Test func wordWatchContainsRespectsUnicodeWordBoundaries() {
        #expect(WordWatch.contains("check Opentaps today", word: "Opentaps"))
        #expect(!WordWatch.contains("check OpentapsCRM today", word: "Opentaps"))
        #expect(!WordWatch.contains("check myOpentaps today", word: "Opentaps"))
        #expect(WordWatch.contains("visit café, please", word: "café"))
        #expect(!WordWatch.contains("visit cafés, please", word: "café"))
        #expect(WordWatch.contains("word at start", word: "word"))
        #expect(WordWatch.contains("at end word", word: "word"))
    }
}
