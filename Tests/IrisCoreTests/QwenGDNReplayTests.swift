import Foundation
import Testing
@testable import IrisEngine
import MLX
import MLXLLM
import MLXLMCommon
import MLXNN

/// These suites allocate on the same MLX device. The random seed and peak
/// memory counter belong to the process, so serialize across suites as well.
@Suite(.serialized) struct MLXTests {
    struct QwenGDNReplayTests {}
    struct PerfAuditTests {}
    struct AddonModelTests {}
    struct HardeningTests {}
}

extension MLXTests.QwenGDNReplayTests {

    /// Verifies that MLXFast.gatedDeltaUpdate on Qwen 3.5 Tiny/Fast's exact geometry
    /// (16 key/value heads × 128×128 head dim) is strictly causal and bitwise identical
    /// between a k-step replay from `preRecState` and the first k steps of a T-step pass.
    @Test func gatedDeltaUpdateBitwiseCausality() throws {
        MLXRandom.seed(42)
        let B = 1, T = 32, H = 16, D = 128

        let invScale = pow(Float(D), -0.5)
        let qkEps = 1e-6 / Float(D)

        for dtype in [DType.float32, DType.bfloat16] {
            let qRaw = MLXRandom.normal([B, T, H, D]).asType(dtype)
            let kRaw = MLXRandom.normal([B, T, H, D]).asType(dtype)
            // Apply the same L2-norm scaling Qwen35GatedDeltaNet performs before gatedDeltaUpdate.
            let q =
                MLXArray(pow(invScale, 2)).asType(dtype)
                * MLXFast.rmsNorm(qRaw, weight: MLXArray.mlxNone, eps: qkEps)
            let k =
                MLXArray(invScale).asType(dtype)
                * MLXFast.rmsNorm(kRaw, weight: MLXArray.mlxNone, eps: qkEps)
            let v = MLXRandom.normal([B, T, H, D]).asType(dtype)
            let a = MLXRandom.normal([B, T, H]).asType(dtype)
            let b = MLXRandom.normal([B, T, H]).asType(dtype)
            let aLog = MLXRandom.uniform(low: -2.0, high: 0.5, [H])
            let dtBias = MLXRandom.uniform(low: -0.5, high: 0.5, [H])
            let preState = MLXRandom.normal([B, H, D, D]).asType(.float32) * 0.1

            let (fullOut, _) = gatedDeltaUpdate(
                q: q, k: k, v: v, a: a, b: b, aLog: aLog, dtBias: dtBias, state: preState)
            eval(fullOut)

            for keep in [1, 2, 3, 7, 15, 16, 17, 24, 30, 31] {
                let (partOut, partState) = gatedDeltaUpdate(
                    q: q[0..., ..<keep, 0..., 0...],
                    k: k[0..., ..<keep, 0..., 0...],
                    v: v[0..., ..<keep, 0..., 0...],
                    a: a[0..., ..<keep, 0...],
                    b: b[0..., ..<keep, 0...],
                    aLog: aLog,
                    dtBias: dtBias,
                    state: preState)
                // Continuing from `partState` over `[keep ..< T]` must match `fullOut[keep...]`.
                let (tailOut, _) = gatedDeltaUpdate(
                    q: q[0..., keep..., 0..., 0...],
                    k: k[0..., keep..., 0..., 0...],
                    v: v[0..., keep..., 0..., 0...],
                    a: a[0..., keep..., 0...],
                    b: b[0..., keep..., 0...],
                    aLog: aLog,
                    dtBias: dtBias,
                    state: partState)
                eval(partOut, partState, tailOut)

                let prefixDiff = abs(
                    fullOut[0..., ..<keep, 0..., 0...].asType(.float32)
                        - partOut.asType(.float32)
                ).max().item(Float.self)
                let tailDiff = abs(
                    fullOut[0..., keep..., 0..., 0...].asType(.float32)
                        - tailOut.asType(.float32)
                ).max().item(Float.self)
                // MLXFast.gatedDeltaUpdate uses a recurrent kernel for short sequences and a
                // chunked WY kernel for longer sequences, so matching-path prefixes (keep >= 15)
                // are bitwise 0.0 while cross-path (recurrent vs WY) agree within <= 1 bf16 ULP.
                let tol: Float = dtype == .float32 ? 2e-4 : 5e-4
                if keep >= 15 {
                    #expect(
                        prefixDiff == 0,
                        "dtype=\(dtype) keep=\(keep): same-kernel prefix drifted by \(prefixDiff)")
                } else {
                    #expect(
                        prefixDiff < tol,
                        "dtype=\(dtype) keep=\(keep): prefix output drifted by \(prefixDiff)")
                }
                #expect(
                    tailDiff < tol,
                    "dtype=\(dtype) keep=\(keep): continuation from replayed state drifted by \(tailDiff)")
            }

            // Also verify step-by-step S == 1 autoregressive replay matches multi-step k-replay.
            var stepState = preState
            var stepOuts: [MLXArray] = []
            for t in 0 ..< 7 {
                let (so, ss) = gatedDeltaUpdate(
                    q: q[0..., t ..< (t + 1), 0..., 0...],
                    k: k[0..., t ..< (t + 1), 0..., 0...],
                    v: v[0..., t ..< (t + 1), 0..., 0...],
                    a: a[0..., t ..< (t + 1), 0...],
                    b: b[0..., t ..< (t + 1), 0...],
                    aLog: aLog, dtBias: dtBias, state: stepState)
                stepOuts.append(so)
                stepState = ss
            }
            let (batch7Out, batch7State) = gatedDeltaUpdate(
                q: q[0..., ..<7, 0..., 0...],
                k: k[0..., ..<7, 0..., 0...],
                v: v[0..., ..<7, 0..., 0...],
                a: a[0..., ..<7, 0...],
                b: b[0..., ..<7, 0...],
                aLog: aLog, dtBias: dtBias, state: preState)
            let seqOut = concatenated(stepOuts, axis: 1)
            eval(seqOut, stepState, batch7Out, batch7State)
            let seqOutDiff = abs(seqOut.asType(.float32) - batch7Out.asType(.float32)).max().item(Float.self)
            let seqStateDiff = abs(stepState - batch7State).max().item(Float.self)
            #expect(seqOutDiff < 1e-4, "dtype=\(dtype): 7-step batch vs 1-step seq output drifted by \(seqOutDiff)")
            #expect(seqStateDiff < 1e-4, "dtype=\(dtype): 7-step batch vs 1-step seq state drifted by \(seqStateDiff)")
        }
    }

    /// A Qwen 3.5 with random weights and Fast's 16×128 state heads: every other layer full attention.
    private func randomModel(layers: Int) throws -> Qwen35TextModel {
        MLXRandom.seed(7)
        let configJSON = """
        {
          "model_type": "qwen3_5_text",
          "hidden_size": 256,
          "num_hidden_layers": \(layers),
          "intermediate_size": 512,
          "num_attention_heads": 4,
          "num_key_value_heads": 2,
          "head_dim": 64,
          "linear_num_key_heads": 16,
          "linear_num_value_heads": 16,
          "linear_key_head_dim": 128,
          "linear_value_head_dim": 128,
          "linear_conv_kernel_dim": 4,
          "vocab_size": 512,
          "full_attention_interval": 2,
          "tie_word_embeddings": false
        }
        """
        let model = Qwen35TextModel(
            try JSONDecoder().decode(Qwen35TextConfiguration.self, from: Data(configJSON.utf8)))
        eval(model.parameters())
        return model
    }

    private func prompt(_ count: Int) -> LMInput {
        LMInput(tokens: MLXArray((0 ..< count).map { Int32(($0 * 37 + 11) % 512) }))
    }

    /// The most memory a long prompt takes while it's read, over what's held before and what the
    /// layers keep of it.
    ///
    /// The prompt waits for slow work on the GPU first, so nothing is done before everything that
    /// is handed over without waiting has been. Otherwise the peak hangs on how quick the GPU is
    /// at that moment.
    private func readingPeak(layers: Int, tokens: Int) throws -> Int {
        let model = try randomModel(layers: layers)
        let cache = try model.newCache(parameters: nil)
        var slow = MLXArray.ones([1 << 24])
        for _ in 0 ..< 400 { slow = sin(slow) }  // each in the memory of the one before
        asyncEval(slow)
        let late = LMInput(tokens: prompt(tokens).text.tokens + (slow[0] * 0).asType(.int32))
        MLX.Memory.clearCache()
        let held = MLX.Memory.activeMemory
        MLX.Memory.peakMemory = 0
        guard case .logits(let output) = try model.prepare(
            late, cache: cache, state: nil, prefill: .init())
        else { throw CancellationError() }
        eval(output.logits)
        eval(cache)
        let kept = cache.flatMap { $0.innerState() }.reduce(0) { $0 + $1.nbytes }
        return withExtendedLifetime(slow) { MLX.Memory.peakMemory - held - kept }
    }

    /// Reading a long prompt takes working memory for the two runs of two layers under way, however
    /// many the model has. (Layers were handed to the GPU without waiting before, and ~15 of Fast's
    /// 24 piled up: 1 GB for a moment, for a 2,000-character check. That takes 20 layers here to 9
    /// times what one run takes.)
    ///
    /// One run is measured on a model that is just that: two layers, with nothing to overlap. Four
    /// layers read as one run or as two, by how quickly the second was handed over.
    @Test func longPromptIsReadAFewLayersAtATime() throws {
        // A Mac that never ran this builds its GPU programs in the first reading, for a second or
        // two. The slow work is over by then, and the reading comes out too low.
        _ = try readingPeak(layers: 2, tokens: 500)
        // Take the median of five to smooth out differences in GPU scheduling.
        func middle(layers: Int) throws -> Int {
            try (0 ..< 5).map { _ in try readingPeak(layers: layers, tokens: 500) }.sorted()[2]
        }
        let run = try middle(layers: 2)
        let twenty = try middle(layers: 20)
        #expect(
            Double(twenty) < 2.5 * Double(run),  // between two runs and three
            "20 layers took \(twenty >> 20) MB, one run of two \(run >> 20) MB")
    }

    /// Reading in runs changes when the work is done, never what comes out: the caches it leaves
    /// are the ones a single pass leaves, bit for bit, for one stretch and for a prompt read in
    /// several, with and without something read before.
    @Test func readingInRunsLeavesTheSameCaches() throws {
        let model = try randomModel(layers: 7)
        for (before, count, step) in [(0, 65, 512), (0, 300, 512), (90, 200, 512), (40, 300, 128)] {
            let paced = try model.newCache(parameters: nil)
            let whole = try model.newCache(parameters: nil)
            if before > 0 {
                let start = prompt(before).text.tokens.expandedDimensions(axis: 0)
                for cache in [paced, whole] { _ = model(start, cache: cache); eval(cache) }
            }
            final class Ends: @unchecked Sendable { var all: [Int] = [] }
            let ends = Ends()
            _ = try model.prepare(
                prompt(count), cache: paced, state: nil,
                prefill: .init(stepSize: step, progress: { done, _ in ends.all.append(done) }))
            eval(paced)
            let tokens = prompt(count).text.tokens.expandedDimensions(axis: 0)
            var from = 0
            for end in ends.all {
                _ = model(tokens[0..., from ..< end], cache: whole)
                eval(whole)
                from = end
            }
            #expect(from == count)
            for (i, (a, b)) in zip(paced, whole).enumerated() {
                #expect(a.offset == b.offset)
                #expect(a.state.count == b.state.count)
                for (x, y) in zip(a.state, b.state) {
                    #expect(
                        arrayEqual(x, y).item(Bool.self),
                        "before=\(before) count=\(count) step=\(step): layer \(i) differs")
                }
            }
        }
    }

    /// Builds a tiny synthetic 2-layer Qwen35TextModel (1 GDN layer with Tiny/Fast's exact
    /// 16×128 head layout + 1 full-attention layer) and proves PromptLookupTokenIterator with
    /// GDN-only replay rewind matches greedy TokenIterator token-for-token across:
    ///   - exact verbatim matches (0 rejected),
    ///   - partial matches with arbitrary rewind depths (rejected = 1..15),
    ///   - 0-accept mismatches triggering cooldown + compiled decodeStep fallback.
    @Test func qwen35PromptLookupMatchesGreedyAcrossRewinds() async throws {
        MLXRandom.seed(123)
        let configJSON = """
        {
          "model_type": "qwen3_5_text",
          "hidden_size": 128,
          "num_hidden_layers": 2,
          "intermediate_size": 256,
          "num_attention_heads": 4,
          "num_key_value_heads": 2,
          "head_dim": 32,
          "linear_num_key_heads": 16,
          "linear_num_value_heads": 16,
          "linear_key_head_dim": 128,
          "linear_value_head_dim": 128,
          "linear_conv_kernel_dim": 4,
          "vocab_size": 512,
          "full_attention_interval": 2,
          "tie_word_embeddings": false
        }
        """
        let config = try JSONDecoder().decode(
            Qwen35TextConfiguration.self, from: Data(configJSON.utf8))
        let model = Qwen35TextModel(config)
        eval(model.parameters())

        #expect((model as any SpeculativeCacheRewindModel).supportsSpeculativeReplayStash)

        let promptTokens: [Int32] = [3, 11, 27, 5, 19, 42, 8, 14]
        let input = LMInput(tokens: MLXArray(promptTokens))
        let maxTokens = 40
        let params = GenerateParameters(maxTokens: maxTokens, temperature: 0)

        // Reference greedy decode via standard TokenIterator.
        var refIter = try TokenIterator(input: input, model: model, parameters: params)
        var reference: [Int] = []
        while let tok = refIter.next() { reference.append(tok) }
        #expect(reference.count == maxTokens)

        // Scenario 1: Exact verbatim lookup at production width (maxDraft = 31, S = 32 WY tile).
        do {
            var pldIter = try PromptLookupTokenIterator(
                input: input, mainModel: model, parameters: params,
                promptLookupTokens: reference, promptLookupMaxDraft: 31)
            var got: [Int] = []
            while let tok = pldIter.next() { got.append(tok) }
            #expect(got == reference)
            #expect((pldIter.speculativeDecodingTelemetry?.roundCount ?? 0) > 0)
            #expect(pldIter.proposedDraftTokens > 0)
            #expect(pldIter.acceptedDraftTokens == pldIter.proposedDraftTokens)
        }

        // Scenario 2: Mutated draft at production width (maxDraft = 31) -> exercises partial
        // acceptance past keep >= 15 (chunked WY) AND keep < 15 (recurrent), cooldown, and re-entry.
        do {
            var mutated = reference
            for idx in [19, 25, 26, 33] where idx < mutated.count {
                mutated[idx] = (mutated[idx] + 17) % config.vocabularySize
            }
            var pldIter = try PromptLookupTokenIterator(
                input: input, mainModel: model, parameters: params,
                promptLookupTokens: mutated, promptLookupMaxDraft: 31)
            var got: [Int] = []
            while let tok = pldIter.next() { got.append(tok) }
            #expect(got == reference)
            #expect((pldIter.speculativeDecodingTelemetry?.roundCount ?? 0) > 0)
            #expect(pldIter.proposedDraftTokens > 0)
            #expect(pldIter.acceptedDraftTokens < pldIter.proposedDraftTokens)
        }

        // Scenario 3: Warmup-shape hostile draft (maxDraft = 31, maxTokens = 34, stop after 2
        // tokens) -> verifies Engine's warmup triggers an S=32 verify round + keep=1 rewind.
        do {
            let mismatch = (reference[0] + 1) % config.vocabularySize
            let hostile = [reference[0]] + Array(repeating: mismatch, count: 31)
            var pldIter = try PromptLookupTokenIterator(
                input: input, mainModel: model,
                parameters: GenerateParameters(maxTokens: 34, temperature: 0),
                promptLookupTokens: hostile, promptLookupMaxDraft: 31)
            var got: [Int] = []
            while got.count < 2, let tok = pldIter.next() { got.append(tok) }
            #expect(got == Array(reference.prefix(2)))
            #expect((pldIter.speculativeDecodingTelemetry?.roundCount ?? 0) == 1)
            #expect(pldIter.proposedDraftTokens == 31)
        }

        // Scenario 4: RotatingKVCache passed to PromptLookupTokenIterator must fall back to
        // passthrough safely without trapping even after wrapping past `maxSize`.
        do {
            let rotatingCache: [KVCache] = [
                MambaCache(),
                RotatingKVCache(maxSize: 12, keep: 0),
            ]
            var pldIter = try PromptLookupTokenIterator(
                input: input, mainModel: model, mainCache: rotatingCache,
                parameters: GenerateParameters(maxTokens: 20, temperature: 0),
                promptLookupTokens: reference, promptLookupMaxDraft: 8)
            var got: [Int] = []
            while let tok = pldIter.next() { got.append(tok) }
            #expect(got.count == 20)
            #expect(pldIter.proposedDraftTokens == 0)
        }

        // Scenario 5: Mid-burst stop token inside `generateTokenBatchesTask` invokes
        // `finalizeGeneration()` and trims lookahead cleanly without losing prior tokens.
        do {
            // Pick a stop token whose first appearance is inside the first PLD burst (index 4..25).
            let stopTok = try #require(
                reference.enumerated().first { idx, tok in
                    idx >= 4 && idx < 25 && !reference[..<idx].contains(tok)
                }?.element,
                "Expected a fresh token inside the first PLD burst; got \(reference)"
            )
            let stopIndex = reference.firstIndex(of: stopTok)!
            #expect(stopIndex >= 4)
            struct StopTokenizer: MLXLMCommon.Tokenizer {
                let stopId: Int
                var bosToken: String? { nil }
                var bosTokenId: Int? { nil }
                var eosToken: String? { "<stop>" }
                var eosTokenId: Int? { stopId }
                var unknownToken: String? { nil }
                var unknownTokenId: Int? { nil }
                func encode(text: String, addSpecialTokens: Bool) -> [Int] { [] }
                func decode(tokenIds: [Int], skipSpecialTokens: Bool) -> String { "" }
                func convertTokenToId(_ token: String) -> Int? { nil }
                func convertIdToToken(_ id: Int) -> String? { nil }
                func applyChatTemplate(
                    messages: [[String: any Sendable]],
                    tools: [[String: any Sendable]]?,
                    additionalContext: [String: any Sendable]?
                ) throws -> [Int] { [] }
            }
            struct DummyProcessor: UserInputProcessor {
                func prepare(input: UserInput) async throws -> LMInput { LMInput(tokens: MLXArray([Int32(0)])) }
            }
            let cache = try model.newCache(parameters: params)
            var cfg = ModelConfiguration(id: "synthetic-qwen35")
            cfg.eosTokenIds = [stopTok]
            let ctx = ModelContext(
                configuration: cfg,
                model: model,
                processor: DummyProcessor(),
                tokenizer: StopTokenizer(stopId: stopTok))
            let (stream, worker) = try generateTokenBatchesTask(
                input: input, cache: cache, parameters: params, context: ctx,
                promptLookupTokens: reference, promptLookupMaxDraft: 31)
            var emitted: [Int] = []
            var stopReason: GenerateStopReason?
            for await event in stream {
                switch event {
                case .tokens(let batch): emitted.append(contentsOf: batch)
                case .info(let info): stopReason = info.stopReason
                }
            }
            await worker.value
            #expect(stopReason == .stop)
            #expect(emitted == Array(reference.prefix(stopIndex)))
            // Attention cache layer (index 1) must have rewound committed lookahead past `stopTok`
            // (prompt + `stopIndex` emitted tokens + the stop token itself = prompt + stopIndex + 1,
            // strictly less than the full 32-token verify burst `prompt + 32`).
            #expect(cache[1].offset == promptTokens.count + stopIndex + 1)
            #expect(cache[1].offset < promptTokens.count + 32)
        }
    }

    /// Verifies ScalarStreamDecoder.appendBatch matches single-token append across ASCII,
    /// Devanagari combining marks, split UTF-8 sequences (U+FFFD), and >24-token window slides.
    @Test func scalarStreamDecoderBatchMatchesSingleToken() {
        struct MockTokenizer: MLXLMCommon.Tokenizer {
            let table: [Int: String]
            var bosToken: String? { nil }
            var bosTokenId: Int? { nil }
            var eosToken: String? { nil }
            var eosTokenId: Int? { nil }
            var unknownToken: String? { nil }
            var unknownTokenId: Int? { nil }
            func encode(text: String, addSpecialTokens: Bool) -> [Int] { [] }
            func decode(tokenIds: [Int], skipSpecialTokens: Bool) -> String {
                // Emulate a split UTF-8 sequence: token 99 alone yields U+FFFD,
                // while [99, 100] decodes cleanly to "🚀".
                var out = ""
                var i = 0
                while i < tokenIds.count {
                    if tokenIds[i] == 99 {
                        if i + 1 < tokenIds.count && tokenIds[i + 1] == 100 {
                            out += "🚀"
                            i += 2
                            continue
                        } else {
                            out += "\u{FFFD}"
                            i += 1
                            continue
                        }
                    }
                    out += table[tokenIds[i]] ?? ""
                    i += 1
                }
                return out
            }
            func convertTokenToId(_ token: String) -> Int? { nil }
            func convertIdToToken(_ id: Int) -> String? { nil }
            func applyChatTemplate(
                messages: [[String: any Sendable]],
                tools: [[String: any Sendable]]?,
                additionalContext: [String: any Sendable]?
            ) throws -> [Int] { [] }
        }

        let vocab: [Int: String] = [
            1: "Hello", 2: " ", 3: "world", 4: " ", 5: "म", 6: "ी", 7: "ट", 8: "ि", 9: "ं", 10: "ग",
            11: " ", 12: "ok", 13: ".",
        ]
        let tok = MockTokenizer(table: vocab)
        // Build a 36-token stream mixing Devanagari combining marks, split UTF-8 (99, 100),
        // and long ASCII runs to exercise the 24-token window slide.
        let stream: [Int] =
            [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 99, 100, 11]
            + Array(repeating: [12, 2], count: 12).flatMap { $0 }
            + [13]

        var single = ScalarStreamDecoder(tokenizer: tok)
        var singleOut = ""
        for t in stream {
            if let chunk = single.append(t) { singleOut += chunk }
        }

        // Batch sizes that intentionally cut right between 99 and 100 AND cross the 24-token slide.
        var batched = ScalarStreamDecoder(tokenizer: tok)
        var batchedOut = ""
        let slices: [Range<Int>] = [0 ..< 12, 12 ..< 20, 20 ..< 30, 30 ..< stream.count]
        for range in slices {
            if let chunk = batched.appendBatch(Array(stream[range])) { batchedOut += chunk }
        }

        #expect(singleOut == "Hello world मीटिंग 🚀 " + String(repeating: "ok ", count: 12) + ".")
        #expect(batchedOut == singleOut)
    }

    /// Verifies `TokenLogitBias` works on both `[1, V]` and `[32, V]` batches (dropping out-of-range
    /// IDs cleanly), keeps `PromptLookupTokenIterator` in active PLD mode (`passthrough == false`),
    /// and verifies `skipFirstTokenId` prevents false `§1` drafting when Token 0 is `§`.
    @Test func tokenLogitBiasAndSkipFirstTokenIdPreservePLD() throws {
        // 1) Pure tensor check on [1, 16] and [32, 16]
        let bias = try #require(TokenLogitBias(entries: [
            (3, -10.0), (7, 5.0), (7, 1.0), (9999, -50.0),
            (2, Float.nan), (4, Float.infinity), (5, -Float.infinity),
        ]))
        let single = MLXArray.zeros([1, 16], dtype: .float32)
        let singleOut = bias.apply(to: single)
        eval(singleOut)
        let sVals = singleOut.reshaped([-1]).asArray(Float.self)
        #expect(sVals[3] == -10.0)
        #expect(sVals[7] == 6.0)
        #expect(sVals[0] == 0.0)

        let batch = MLXArray.ones([32, 16], dtype: .float32)
        let batchOut = bias.apply(to: batch)
        eval(batchOut)
        let bVals = batchOut.asArray(Float.self)
        for row in 0 ..< 32 {
            #expect(bVals[row * 16 + 3] == -9.0)
            #expect(bVals[row * 16 + 7] == 7.0)
            #expect(bVals[row * 16 + 0] == 1.0)
        }

        // 2) Live synthetic Qwen 3.5 PLD check: bias flips step-0 winner while keeping PLD active,
        //    and `skipFirstTokenId == firstToken` skips round 1's immediate §1 draft.
        let cfgJSON = """
        {
            "hidden_size": 32,
            "num_hidden_layers": 2,
            "intermediate_size": 64,
            "num_attention_heads": 2,
            "num_key_value_heads": 1,
            "head_dim": 16,
            "rms_norm_eps": 1e-6,
            "vocab_size": 256,
            "tie_word_embeddings": false,
            "full_attention_interval": 2,
            "linear_num_key_heads": 2,
            "linear_num_value_heads": 2,
            "linear_key_head_dim": 16,
            "linear_value_head_dim": 16,
            "linear_conv_kernel_dim": 4,
            "partial_rotary_factor": 0.25,
            "rope_theta": 10000.0
        }
        """
        let cfg = try JSONDecoder().decode(Qwen35TextConfiguration.self, from: Data(cfgJSON.utf8))
        MLXRandom.seed(77)
        let model = Qwen35TextModel(cfg)
        let promptTokens: [Int] = [5, 11, 23, 47, 91, 13, 29, 61]
        let input = LMInput(tokens: MLXArray(promptTokens.map(Int32.init)))

        // Baseline greedy sequence (no bias)
        var baseIter = try TokenIterator(
            input: input, model: model, parameters: GenerateParameters(maxTokens: 12, temperature: 0))
        var baseSeq: [Int] = []
        while let t = baseIter.next() { baseSeq.append(t) }
        #expect(baseSeq.count == 12)

        // Strongly penalize baseSeq[0] so step 0 must pick a different token, and verify
        // TokenIterator vs PromptLookupTokenIterator match 100% token-for-token with PLD active!
        let biasedParams = GenerateParameters(
            maxTokens: 12, temperature: 0, tokenLogitBiases: [(baseSeq[0], -100.0)])
        var biasedRefIter = try TokenIterator(input: input, model: model, parameters: biasedParams)
        var biasedRef: [Int] = []
        while let t = biasedRefIter.next() { biasedRef.append(t) }
        #expect(biasedRef[0] != baseSeq[0])

        var pldIter = try PromptLookupTokenIterator(
            input: input, mainModel: model, parameters: biasedParams,
            promptLookupTokens: biasedRef, promptLookupMaxDraft: 8)
        var pldOut: [Int] = []
        while let t = pldIter.next() { pldOut.append(t) }
        #expect(pldOut == biasedRef)
        #expect((pldIter.speculativeDecodingTelemetry?.roundCount ?? 0) > 0)

        // When skipFirstTokenId == biasedRef[0], step 1 does NOT draft from index 0 on round 1.
        var skipIter = try PromptLookupTokenIterator(
            input: input, mainModel: model, parameters: biasedParams,
            promptLookupTokens: [biasedRef[0], 200, 201, 202, 203, 204],
            promptLookupMaxDraft: 8,
            skipFirstTokenId: biasedRef[0])
        // Consume 2 tokens: step 0 (prefill) + step 1 (must be single-token step, 0 PLD rounds!).
        _ = skipIter.next()
        _ = skipIter.next()
        #expect((skipIter.speculativeDecodingTelemetry?.roundCount ?? 0) == 0)
    }

    /// Minimal softcap target model that mimics Gemma 4's `final_logit_softcapping = 30.0`
    /// and honors `mtpSkipLogitSoftcapKey` + `mtpEmitFlagKey` so we can verify that
    /// `MTPSpeculativeTokenIterator` keeps softcap ON whenever `tokenLogitBiases` is non-empty,
    /// matches `TokenIterator` bit-for-bit, and honors `promptLookupSkipFirstTokenId`.
    private final class SoftcapTestTarget: Module, LanguageModel, @unchecked Sendable {
        let vocabSize = 32
        let softcap: Float = 30.0
        var observedSkipSoftcapFlags: [Bool] = []

        func prepare(
            _ input: LMInput, cache: [KVCache], state: LMOutput.State?, prefill: PrefillParameters
        ) throws -> PrepareResult {
            .tokens(input.text)
        }

        func callAsFunction(_ inputs: MLXArray, cache: [KVCache]?) -> MLXArray {
            callAsFunction(LMInput.Text(tokens: inputs), cache: cache, state: nil).logits
        }

        func callAsFunction(
            _ input: LMInput.Text, cache: [KVCache]?, state: LMOutput.State?
        ) -> LMOutput {
            let skipSoftcap = state?[mtpSkipLogitSoftcapKey] ?? false
            observedSkipSoftcapFlags.append(skipSoftcap)
            let tokens = input.tokens.asArray(Int32.self).map(Int.init)
            let seqLen = tokens.count
            // Advance cache so KVCacheStorage tracks sequence length and round rollback cleanly.
            if let kv = cache?.first {
                let dummy = MLXArray.zeros([1, 1, seqLen, 4], dtype: .float32)
                _ = kv.update(keys: dummy, values: dummy)
            }
            // Build raw logits [1, seqLen, vocabSize]:
            // At every position, token 0 has raw 45.0 and token 1 has raw 35.0.
            // Without softcap: 45 - 35 = 10.0, so a -3.0 bias on token 0 still picks token 0!
            // With softcap (30*tanh(x/30)): 27.152 - 24.694 = 2.458, so -3.0 bias flips winner to token 1!
            var raw = [Float](repeating: -10.0, count: seqLen * vocabSize)
            for t in 0 ..< seqLen {
                raw[t * vocabSize + 0] = 45.0
                raw[t * vocabSize + 1] = 35.0
                raw[t * vocabSize + 2] = 10.0
            }
            var logits = MLXArray(raw, [1, seqLen, vocabSize])
            if !skipSoftcap {
                logits = tanh(logits / softcap) * softcap
            }
            var outState: LMOutput.State? = nil
            if state?[mtpEmitFlagKey] == true {
                var s = LMOutput.State()
                s[mtpLastHiddenStatesKey] = MLXArray.zeros([1, seqLen, 4], dtype: .float32)
                s[mtpSharedKVSourceIndicesKey] = [:]
                outState = s
            }
            return LMOutput(logits: logits, state: outState)
        }

        func newCache(parameters: GenerateParameters?) -> [KVCache] {
            [KVCacheSimple()]
        }
    }

    private final class StubMTPDrafter: Module, MTPDrafterModel, @unchecked Sendable {
        let draftToken: Int32
        var draftCalls = 0

        init(draftToken: Int32) {
            self.draftToken = draftToken
            super.init()
        }

        var requiresSharedTargetKV: Bool { false }
        func validateCompatibility(with target: any LanguageModel) throws {}

        func draftBlock(
            target: any LanguageModel,
            lastToken: MLXArray,
            lastHidden: MLXArray,
            sharedKV: [String: (MLXArray, MLXArray)],
            positionDeltas: MLXArray?,
            queryOffset: Int,
            blockSize: Int,
            sampler: any LogitSampler
        ) -> MLXArray {
            draftCalls += 1
            return MLXArray([Int32](repeating: draftToken, count: blockSize - 1), [1, blockSize - 1])
        }
    }

    @Test func mtpLogitBiasPreservesSoftcapAndSpeculation() throws {
        let prompt = LMInput(tokens: MLXArray([Int32(5), Int32(6), Int32(7)]))

        // 1) No bias: skipSoftcap == true on prefill + verify rounds, argmax is token 0, MTP stays speculative.
        let modelNoBias = SoftcapTestTarget()
        let drafterNoBias = StubMTPDrafter(draftToken: 0)
        var mtpNoBias = try MTPSpeculativeTokenIterator(
            input: prompt, mainModel: modelNoBias, drafter: drafterNoBias,
            parameters: GenerateParameters(maxTokens: 5, temperature: 0), blockSize: 4)
        var seqNoBias: [Int] = []
        while let t = mtpNoBias.next() { seqNoBias.append(t) }
        #expect(seqNoBias == [0, 0, 0, 0, 0])
        #expect(modelNoBias.observedSkipSoftcapFlags.count == 2)
        #expect(modelNoBias.observedSkipSoftcapFlags.allSatisfy { $0 == true })
        #expect(mtpNoBias.passthroughReason == nil)
        #expect(drafterNoBias.draftCalls >= 1)

        // 2) With -3.0 bias on token 0: softcap MUST stay ON (skipSoftcap == false) so
        //    27.152 - 3.0 = 24.152 < 24.694 flips every token to 1, matching TokenIterator!
        let biasedParams = GenerateParameters(
            maxTokens: 6, temperature: 0, tokenLogitBiases: [(0, -3.0)])
        let refModel = SoftcapTestTarget()
        var refIter = try TokenIterator(input: prompt, model: refModel, parameters: biasedParams)
        var refSeq: [Int] = []
        while let t = refIter.next() { refSeq.append(t) }
        #expect(refSeq == [1, 1, 1, 1, 1, 1])

        let mtpModel = SoftcapTestTarget()
        let drafterBiased = StubMTPDrafter(draftToken: 1)
        var mtpBiased = try MTPSpeculativeTokenIterator(
            input: prompt, mainModel: mtpModel, drafter: drafterBiased,
            parameters: biasedParams, blockSize: 4)
        var mtpSeq: [Int] = []
        while let t = mtpBiased.next() { mtpSeq.append(t) }
        #expect(mtpSeq == refSeq)
        #expect(!mtpModel.observedSkipSoftcapFlags.isEmpty)
        #expect(mtpModel.observedSkipSoftcapFlags.allSatisfy { $0 == false })
        #expect(mtpBiased.passthroughReason == nil)
        #expect(mtpBiased.acceptedCount >= 3)

        // 3) promptLookupSkipFirstTokenId == 1 skips round-1 PLD when token 0 == 1 and uses MTP!
        let skipModel = SoftcapTestTarget()
        let skipDrafter = StubMTPDrafter(draftToken: 1)
        var skipMTP = try MTPSpeculativeTokenIterator(
            input: prompt, mainModel: skipModel, drafter: skipDrafter,
            parameters: biasedParams, blockSize: 4,
            promptLookupTokens: [1, 20, 21, 22, 23, 24],
            promptLookupMaxDraft: 8,
            promptLookupSkipFirstTokenId: 1)
        _ = skipMTP.next()  // prefill token 0 (== 1)
        _ = skipMTP.next()  // triggers round 1 -> must call MTP drafter, NOT PLD!
        #expect(skipDrafter.draftCalls == 1)
        #expect(skipMTP.acceptedCount == 3)
    }
}
