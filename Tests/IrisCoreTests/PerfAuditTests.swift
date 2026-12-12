import Foundation
import Testing
@testable import IrisCore
@testable import IrisEngine
import IrisSpelling
import MLX
import MLXLLM
import MLXLMCommon
import MLXNN
@testable import MLXVLM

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

    private static func makeSmallGemma4Config(
        kvHeads: Int,
        slidingWindow: Int = 512
    ) throws -> MLXVLM.Gemma4Configuration {
        let json: [String: Any] = [
            "model_type": "gemma4",
            "tie_word_embeddings": true,
            "text_config": [
                "model_type": "gemma4_text",
                "hidden_size": 128,
                "num_hidden_layers": 4,
                "num_kv_shared_layers": 2,
                "intermediate_size": 256,
                "num_attention_heads": 8,
                "num_key_value_heads": kvHeads,
                "head_dim": 256,
                "global_head_dim": 512,
                "vocab_size": 128,
                "vocab_size_per_layer_input": 128,
                "hidden_size_per_layer_input": 16,
                "sliding_window": slidingWindow,
                "sliding_window_pattern": 2,
                "max_position_embeddings": 2048,
                "rms_norm_eps": 1e-6,
                "final_logit_softcapping": 30.0,
                "use_double_wide_mlp": false,
                "enable_moe_block": false,
                "attention_k_eq_v": false,
                "tie_word_embeddings": true,
                "layer_types": [
                    "sliding_attention",
                    "full_attention",
                    "sliding_attention",
                    "full_attention",
                ],
                "rope_parameters": [
                    "full_attention": [
                        "partial_rotary_factor": 0.25,
                        "rope_theta": 1_000_000.0,
                        "rope_type": "proportional",
                    ],
                    "sliding_attention": [
                        "rope_theta": 10_000.0,
                        "rope_type": "default",
                    ],
                ],
            ],
            "vision_config": [
                "model_type": "gemma4_vision",
                "num_hidden_layers": 0,
                "hidden_size": 64,
                "intermediate_size": 128,
                "num_attention_heads": 2,
                "num_key_value_heads": 2,
                "head_dim": 32,
                "patch_size": 16,
                "rms_norm_eps": 1e-6,
                "default_output_length": 4,
                "position_embedding_size": 64,
                "pooling_kernel_size": 2,
            ],
        ]
        let data = try JSONSerialization.data(withJSONObject: json)
        return try JSONDecoder().decode(MLXVLM.Gemma4Configuration.self, from: data)
    }

    private static func makeSmallGemma4AssistantConfig(
        kvHeads: Int = 2
    ) throws -> MLXVLM.Gemma4AssistantConfiguration {
        let json: [String: Any] = [
            "model_type": "gemma4_assistant",
            "backbone_hidden_size": 128,
            "tie_word_embeddings": true,
            "use_ordered_embeddings": true,
            "num_centroids": 16,
            "centroid_intermediate_top_k": 4,
            "block_size": 4,
            "target_layer_ids": [],
            "text_config": [
                "model_type": "gemma4_text",
                "hidden_size": 128,
                "num_hidden_layers": 2,
                "num_kv_shared_layers": 2,
                "intermediate_size": 256,
                "num_attention_heads": 8,
                "num_key_value_heads": kvHeads,
                "head_dim": 256,
                "global_head_dim": 512,
                "vocab_size": 128,
                "vocab_size_per_layer_input": 0,
                "hidden_size_per_layer_input": 0,
                "sliding_window": 512,
                "sliding_window_pattern": 2,
                "max_position_embeddings": 2048,
                "rms_norm_eps": 1e-6,
                "final_logit_softcapping": 30.0,
                "use_double_wide_mlp": false,
                "enable_moe_block": false,
                "attention_k_eq_v": false,
                "tie_word_embeddings": true,
                "layer_types": ["sliding_attention", "full_attention"],
                "rope_parameters": [
                    "full_attention": [
                        "partial_rotary_factor": 0.25,
                        "rope_theta": 1_000_000.0,
                        "rope_type": "proportional",
                    ],
                    "sliding_attention": [
                        "rope_theta": 10_000.0,
                        "rope_type": "default",
                    ],
                ],
            ],
        ]
        let data = try JSONSerialization.data(withJSONObject: json)
        return try JSONDecoder().decode(MLXVLM.Gemma4AssistantConfiguration.self, from: data)
    }

    /// Regression for 0.9.12 load failure (`Key language_model.model.tailUpIdx not found`):
    /// non-checkpoint `MLXArray` helpers must be `_`-prefixed and non-checkpoint `Module` helpers
    /// must live inside non-`Module` boxes so `parameters()`, `children()`, and strict
    /// `update(parameters:verify: .all)` stay clean even after `prepareFusedProjections()` and a
    /// forced `Module` cache rebuild (`update(modules:)`).
    @Test func gemma4StrictWeightUpdateHasNoUnexpectedHelperKeys() async throws {
        let config = try Self.makeSmallGemma4Config(kvHeads: 2)
        let model = await Gemma4TextOnly.withTextOnly(wordTableFile: nil) {
            Gemma4(config)
        }
        let flat = model.parameters().flattened()
        let allowedBackboneChildren: Set<String> = [
            "embed_tokens", "embed_tokens_per_layer", "layers", "norm",
            "per_layer_model_projection", "per_layer_projection_norm",
        ]
        for (key, _) in flat {
            if key.hasPrefix("language_model.model.") {
                let sub = String(key.dropFirst("language_model.model.".count))
                let child = String(sub.prefix { $0 != "." })
                #expect(
                    allowedBackboneChildren.contains(child),
                    "Unexpected non-checkpoint parameter key on Gemma4TextBackbone: \(key)")
            }
            #expect(!key.contains("tailGateIdx") && !key.contains("tailUpIdx"))
            #expect(!key.contains("fusedDenseGateUp"))
        }

        // Strict round-trip through `sanitize` + `update(parameters:verify: .all)`.
        let checkpointWeights = Dictionary<String, MLXArray>(uniqueKeysWithValues: flat)
        let sanitized = model.sanitize(weights: checkpointWeights)
        try model.update(parameters: ModuleParameters.unflattened(sanitized), verify: .all)

        // Fusing dense projections + forcing `Module._items` cache rebuild must keep `parameters()`,
        // `children()`, and a subsequent strict `update(parameters:verify: .all)` completely clean.
        model.train(false)
        model.prepareFusedProjections()
        for layer in model.languageModel.model.layers {
            try layer.mlp.update(modules: ModuleChildren(), verify: [])
        }
        try model.update(modules: ModuleChildren(), verify: [])
        for (key, _) in model.parameters().flattened() {
            #expect(!key.contains("fusedDenseGateUp"), "Fused helper leaked into parameters: \(key)")
        }
        for (key, _) in model.children().flattened() {
            #expect(!key.contains("fusedDenseGateUp"), "Fused helper leaked into children: \(key)")
        }
        for layer in model.languageModel.model.layers {
            for (key, _) in layer.mlp.children().flattened() {
                #expect(!key.contains("fusedDenseGateUp"), "Fused helper leaked into MLP children: \(key)")
            }
        }
        try model.update(parameters: ModuleParameters.unflattened(sanitized), verify: .all)

        // Also verify the dense BF16 MTP drafter (`Gemma4AssistantDraftModel`) strict load and
        // post-fusion `Gemma4TextMLP` reflection hygiene.
        let draftConfig = try Self.makeSmallGemma4AssistantConfig(kvHeads: 2)
        let drafter = Gemma4AssistantDraftModel(draftConfig)
        let draftFlat = drafter.parameters().flattened()
        let draftWeights = Dictionary<String, MLXArray>(uniqueKeysWithValues: draftFlat)
        try drafter.update(parameters: ModuleParameters.unflattened(draftWeights), verify: .all)
        drafter.train(false)
        for layer in drafter.model.layers {
            layer.prepareFusedProjections()
            try layer.mlp.update(modules: ModuleChildren(), verify: [])
            for (key, _) in layer.mlp.children().flattened() {
                #expect(!key.contains("fusedDenseGateUp"), "Drafter fused helper leaked into MLP children: \(key)")
            }
        }
        try drafter.update(parameters: ModuleParameters.unflattened(draftWeights), verify: .all)
    }

    /// Regression for 0.9.12 `compiledKVSharedTail` corruption on real Gemma 4 head dims (`head_dim=256`,
    /// `global_head_dim=512`): MLX's unfused SDPA fallback bakes `k.shape(-2)` when `.causal` is traced
    /// under `compile(shapeless: true)`, so every subsequent KV length diverges wildly unless explicit
    /// dynamic causal masks are passed. Covers E4B (`kvHeads=2`, GQA=4), E2B (`kvHeads=1`, GQA=8),
    /// MHA (`kvHeads=8`, GQA=1 / squeezed-mask path), all compiled `seqLen` widths (`1...6, 32`),
    /// `kvLen >= 1024`, explicit `.causal` at `seqLen == 1`, `bfloat16`, 4-bit quantized weights,
    /// `RotatingKVCache` past `slidingWindow`, and CPU fallback.
    @Test func gemma4CompiledKVSharedTailMatchesEagerOnRealHeadDimsAndDynamicKVLengths() async throws {
        MLXRandom.seed(2026)

        func assertTailParity(
            model: Gemma4,
            seqLen: Int,
            kvLen: Int,
            explicitMask: MLXFast.ScaledDotProductAttentionMaskMode? = nil,
            expectCompiledTail: Bool = true,
            tolerance: Float = 1e-2,
            label: String
        ) throws {
            let prefixLen = kvLen - seqLen
            let prefixTokens = MLXArray((0 ..< prefixLen).map { Int32(($0 * 7 + 3) % 128) })
                .reshaped(1, prefixLen)
            let stepTokens = MLXArray((0 ..< seqLen).map { Int32(($0 * 13 + 5) % 128) })
                .reshaped(1, seqLen)

            let baseCache = try model.newCache(parameters: nil)
            model.train(true)
            var prefilled = 0
            while prefilled < prefixLen {
                let end = min(prefilled + 512, prefixLen)
                _ = model.languageModel.model(
                    prefixTokens[0..., prefilled ..< end],
                    cache: baseCache.map { $0 as KVCache? })
                prefilled = end
            }
            eval(baseCache)

            let compiledCache = baseCache.map { $0.copy(preservingCapacity: true) }
            let eagerCache = baseCache.map { $0.copy(preservingCapacity: true) }

            let runsBefore = model.languageModel.model.compiledKVSharedTailRunCount
            model.train(false)
            let compiledHidden = model.languageModel.model(
                stepTokens, mask: explicitMask, cache: compiledCache.map { $0 as KVCache? }
            ).hidden
            let runsAfter = model.languageModel.model.compiledKVSharedTailRunCount
            if expectCompiledTail {
                #expect(
                    runsAfter == runsBefore + 1,
                    "Expected compiled KV-shared tail to execute (\(label) seqLen=\(seqLen) kvLen=\(kvLen))")
            } else {
                #expect(
                    runsAfter == runsBefore,
                    "Expected compiled KV-shared tail to bypass to eager (\(label) seqLen=\(seqLen) kvLen=\(kvLen))")
            }

            model.train(true)
            let eagerHidden = model.languageModel.model(
                stepTokens, mask: explicitMask, cache: eagerCache.map { $0 as KVCache? }
            ).hidden

            eval(compiledHidden, eagerHidden)
            let maxDiff = abs(compiledHidden.asType(.float32) - eagerHidden.asType(.float32))
                .max().item(Float.self)
            #expect(
                maxDiff < tolerance,
                "Gemma4 compiled tail diverged (\(label) seqLen=\(seqLen) kvLen=\(kvLen)): maxDiff=\(maxDiff)")
        }

        // 1. Float32 across E4B (`kvHeads=2`), E2B (`kvHeads=1`), and MHA (`kvHeads=8`, GQA=1).
        // Use `slidingWindow: 2048` so the `kvLen = 1040` causal cases stay on `.causal` and truly
        // execute inside `compiledKVSharedTail` (exercising both `sdpa_vector_2pass` and
        // `MLX_SDPA_D512_MIN_KL = 1024`).
        for kvHeads in [2, 1, 8] {
            let config = try Self.makeSmallGemma4Config(kvHeads: kvHeads, slidingWindow: 2048)
            let model = await Gemma4TextOnly.withTextOnly(wordTableFile: nil) {
                Gemma4(config)
            }
            model.train(false)
            model.prepareFusedProjections()
            eval(model)

            let seqLens = kvHeads == 2 ? [1, 2, 3, 4, 5, 6, 8, 16, 32] : [1, 5, 8, 16, 32]
            for seqLen in seqLens {
                let kvLens = (kvHeads != 8 && (seqLen == 1 || seqLen == 5))
                    ? [40, 64, 99, 160, 1040]
                    : [40, 64, 99, 160]
                for kvLen in kvLens {
                    try assertTailParity(
                        model: model, seqLen: seqLen, kvLen: kvLen,
                        label: "f32 kvHeads=\(kvHeads)")
                }
            }

            // Explicit `.causal` at `seqLen == 1` must never bake `k.shape(-2)` into the trace.
            for kvLen in [40, 64, 160] {
                try assertTailParity(
                    model: model, seqLen: 1, kvLen: kvLen, explicitMask: .causal,
                    label: "f32-seq1-causal kvHeads=\(kvHeads)")
            }
        }

        // 2. BFloat16 + 4-bit quantized weights (`prepareFusedProjections()` fuses QuantizedLinear).
        for quantized in [false, true] {
            let config = try Self.makeSmallGemma4Config(kvHeads: 2)
            let model = await Gemma4TextOnly.withTextOnly(wordTableFile: nil) {
                Gemma4(config)
            }
            model.update(parameters: model.parameters().mapValues { $0.asType(.bfloat16) })
            if quantized {
                quantize(model: model, groupSize: 64, bits: 4) { _, module in
                    (module as? Linear).map { $0.weight.dim(-1) % 64 == 0 } ?? false
                }
            }
            model.train(false)
            model.prepareFusedProjections()
            eval(model)

            for seqLen in [1, 5, 32] {
                for kvLen in [40, 99, 160] {
                    try assertTailParity(
                        model: model, seqLen: seqLen, kvLen: kvLen,
                        tolerance: 1e-1,
                        label: quantized ? "bf16-q4" : "bf16")
                }
            }
        }

        // 3. Sliding cache past `slidingWindow` (falls back to eager cleanly when mask is `.array`).
        do {
            let config = try Self.makeSmallGemma4Config(kvHeads: 2, slidingWindow: 64)
            let model = await Gemma4TextOnly.withTextOnly(wordTableFile: nil) {
                Gemma4(config)
            }
            model.train(false)
            model.prepareFusedProjections()
            eval(model)
            try assertTailParity(
                model: model, seqLen: 5, kvLen: 40, expectCompiledTail: true,
                label: "slidingWindow=64 in-window")
            for kvLen in [80, 120] {
                try assertTailParity(
                    model: model, seqLen: 5, kvLen: kvLen, expectCompiledTail: false,
                    label: "slidingWindow=64 overflow")
            }
        }

        // 4. CPU device path (`RoPE::use_fallback` emits `Slice` on CPU, which cannot run inside
        // `compile(shapeless: true)`, so the tail must bypass shapeless compilation cleanly on CPU).
        try await Device.withDefaultDevice(.cpu) {
            let config = try Self.makeSmallGemma4Config(kvHeads: 2)
            let model = await Gemma4TextOnly.withTextOnly(wordTableFile: nil) {
                Gemma4(config)
            }
            model.train(false)
            model.prepareFusedProjections()
            eval(model)
            for kvLen in [40, 64, 99] {
                try assertTailParity(
                    model: model, seqLen: 5, kvLen: kvLen, expectCompiledTail: false,
                    label: "cpu")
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

    // MARK: - Large-Text Performance & Delta Streaming Invariants

    @Test func protectorStreamRestorerAppendDeltaMatchesFullRestore() throws {
        let protector = Protector(glossary: ["Opentaps CRM", "Northwind"])
        let draft = "Hi @ravi, check `npm test` at https://example.com/a for Opentaps CRM and Northwind {{5}}!"
        let masked = protector.mask(draft)

        var restorer = Protector.StreamRestorer(masked: masked)
        var acc = ""
        for ch in masked.text {
            let piece = String(ch)
            acc += piece
            let inc = restorer.appendDelta(piece)
            let ref = protector.restoringWhatsThere(acc, from: masked)
            #expect(inc == ref, "appendDelta diverged at: \(acc)")
        }
        // Reset after non-monotonic prefix strip, then continue with appendDelta.
        let half = String(masked.text.prefix(masked.text.count / 2))
        let rest = String(masked.text.dropFirst(masked.text.count / 2))
        #expect(restorer.reset(to: half) == protector.restoringWhatsThere(half, from: masked))
        #expect(restorer.appendDelta(rest) == draft)
    }

    @Test func commonPrefixUTF8OffsetAlwaysLandsOnValidScalarBoundary() {
        let pairs: [(String, String)] = [
            ("", "hello"),
            ("hello", "hello world"),
            ("café", "cafè"),
            ("emoji 😀 here", "emoji 😁 here"),
            ("मीटिंग कल है", "मीटिंग आज है"),
            ("a\u{0301}b", "a\u{0302}b"),
            ("Line 1.\nLine 2.\nLine 3.", "Line 1.\nLine two.\nLine 3."),
        ]
        for (prev, next) in pairs {
            let offset = Rewriter.commonPrefixUTF8Offset(prev, next)
            #expect(offset >= 0 && offset <= min(prev.utf8.count, next.utf8.count))
            let prevIdx = prev.utf8.index(prev.utf8.startIndex, offsetBy: offset)
            let nextIdx = next.utf8.index(next.utf8.startIndex, offsetBy: offset)
            // Verify valid scalar boundary in both strings and exact reconstruction!
            #expect(prevIdx.samePosition(in: prev.unicodeScalars) != nil)
            #expect(nextIdx.samePosition(in: next.unicodeScalars) != nil)
            let rebuilt = String(prev[..<prevIdx]) + String(next[nextIdx...])
            #expect(rebuilt == next, "UTF-8 delta mismatch for \(prev.debugDescription) -> \(next.debugDescription)")
        }
    }

    @Test func wordDiffLargeToneStaysAccurateAndFastWithoutDPFallbackDump() {
        // 1) 6-paragraph ~5,800-char Tone rewrite (>2,000 tokens, previously overflowed 4M DP cap!).
        var oldParas: [String] = []
        var newParas: [String] = []
        for p in 1...6 {
            var oWords: [String] = []
            var nWords: [String] = []
            for s in 1...12 {
                oWords.append("Paragraph\(p) item\(s) really super needs your quick review before Friday \(p * 10 + s).")
                nWords.append("Paragraph\(p) item\(s) requires your prompt review before Friday \(p * 10 + s).")
            }
            oldParas.append(oWords.joined(separator: " "))
            newParas.append(nWords.joined(separator: " "))
        }
        let oldDoc = oldParas.joined(separator: "\n\n")
        let newDoc = newParas.joined(separator: "\n\n")
        #expect(oldDoc.count > 5000)

        let segs = WordDiff.diff(oldDoc, newDoc)
        let recOld = segs.compactMap { switch $0 { case .same(let s), .removed(let s): s; case .added: nil } }.joined()
        let recNew = segs.compactMap { switch $0 { case .same(let s), .added(let s): s; case .removed: nil } }.joined()
        #expect(recOld == oldDoc)
        #expect(recNew == newDoc)
        // Must have many `.same` anchors (NOT a whole-doc `.removed` + `.added` fallback!).
        let sameChars = segs.reduce(0) { acc, seg in
            if case .same(let s) = seg { return acc + s.count }
            return acc
        }
        #expect(Double(sameChars) / Double(oldDoc.count) > 0.6)

        // 2) Single giant ~5,000-char paragraph (zero `\n\n` breaks) exercises Patience unique-word anchoring.
        let singleOld = oldParas.joined(separator: " ")
        let singleNew = newParas.joined(separator: " ")
        let singleSegs = WordDiff.diff(singleOld, singleNew)
        let singleRecOld = singleSegs.compactMap { switch $0 { case .same(let s), .removed(let s): s; case .added: nil } }.joined()
        let singleRecNew = singleSegs.compactMap { switch $0 { case .same(let s), .added(let s): s; case .removed: nil } }.joined()
        #expect(singleRecOld == singleOld)
        #expect(singleRecNew == singleNew)
        let singleSameChars = singleSegs.reduce(0) { acc, seg in
            if case .same(let s) = seg { return acc + s.count }
            return acc
        }
        #expect(Double(singleSameChars) / Double(singleOld.count) > 0.6)
    }

    @Test func promptsMaxTokensConciseAndMarkedEditFixCaps() {
        let text3000 = String(repeating: "a", count: 3000)  // approxTokens = 1000
        #expect(Prompts.maxTokens(for: text3000, mode: .concise) == 1398)
        #expect(Prompts.maxTokens(for: text3000, mode: .professional) == 2048)
        #expect(Prompts.maxTokens(for: text3000, mode: .fix) == 1648)
        #expect(Prompts.maxTokens(for: text3000, mode: .fix, markedEditFix: true) == 1280)
    }

    @Test func promptLookupForwardFirstGlobalFallbackAvoidsBackwardSnap() {
        // Place repeated trigram [7, 8, 9] at pos 10 (early) and pos 130 (after skipped 80-token gap).
        var src = (0..<180).map { Int32(1000 + $0) }
        src[7] = 7; src[8] = 8; src[9] = 9
        src[127] = 7; src[128] = 8; src[129] = 9

        var matcher = PromptLookupMatcher(sourceTokens: src, maxDraft: 16)
        // Advance cursor to 40 (past pos 10, more than 64 tokens before pos 130).
        matcher.recordEmitted(src[0])
        for _ in 0..<40 { matcher.recordSingleStep() }
        matcher.recordEmitted(7)
        matcher.recordEmitted(8)
        matcher.recordEmitted(9)

        let proposal = matcher.propose(maxCount: 16)
        #expect(proposal != nil)
        // Must jump forward to pos 130 (NOT snap backward to pos 10!).
        #expect(proposal?.matchEnd == 130)
    }

    @Test func wordDiffShiftedEqualCountParagraphsKeepMiddleContentAligned() {
        // Reproduces a real Friendly rewrite that drops a Subject header and adds a sign-off
        // paragraph (keeping paragraph count equal while shifting every middle paragraph by 1).
        let body = (1...8).map { i in
            "Section \(i): Streaming CSV uploads directly to object storage cut staging latency from 1.8s to 140ms for tenant \(i)."
        }
        let oldDoc = (["Subject: Q3 Infrastructure Update"] + body).joined(separator: "\n\n")
        var editedBody = body
        editedBody[0] = editedBody[0].replacingOccurrences(of: "140ms", with: "120ms")
        let newDoc = (editedBody + ["Thanks everyone, have a great weekend!"]).joined(separator: "\n\n")

        let segs = WordDiff.diff(oldDoc, newDoc)
        let sameChars = segs.reduce(0) { acc, seg in
            if case .same(let s) = seg { return acc + s.count }
            return acc
        }
        let addedChars = segs.reduce(0) { acc, seg in
            if case .added(let s) = seg { return acc + s.count }
            return acc
        }
        // Almost the entire shared body (~95%+) must stay `.same`, not cross-diffed as garbage!
        #expect(sameChars > oldDoc.count * 80 / 100)
        #expect(addedChars < 120)
    }

    // MARK: - Plug-and-Play Engine Abstraction (`GenerationRequest`, `BackendCapabilities`, `ModelCatalog`)

    @Test func generationRequestCapabilitiesAndModelCatalogContracts() {
        #expect(GenerationPriority.background < GenerationPriority.foreground)
        #expect(GenerationPriority.background.isBackground)
        #expect(!GenerationPriority.foreground.isBackground)

        #expect(ModelCatalog.builtInIds == ["best", "fast", "tiny", "lighter"])
        #expect(ModelCatalog.offered.map(\.id) == ["best", "fast", "tiny"])
        #expect(ModelCatalog.fixProtocol(for: "best") == .hybridEdit(.gemma4Best))
        #expect(ModelCatalog.fixProtocol(for: "fast") == .hybridEdit(.qwen35Fast))
        #expect(ModelCatalog.fixProtocol(for: "tiny") == .hybridEdit(.qwen35Tiny))
        #expect(ModelCatalog.fixProtocol(for: "lighter") == .plain)
        #expect(ModelCatalog.fixProtocol(for: "unknown-future-model") == .plain)

        let caps = BackendCapabilities(
            backendId: "mlx",
            supportsFastPrefetch: true,
            recommendedPartialIntervalMs: 16,
            recommendedPrewarmSlots: 6,
            timeLimitScale: 1.0,
            supportsSelftest: false
        )
        let json = caps.toJSON()
        #expect(json["backend_id"] as? String == "mlx")
        #expect(json["supports_fast_prefetch"] as? Bool == true)
        #expect(json["recommended_partial_interval_ms"] as? Int == 16)
        #expect(json["recommended_prewarm_slots"] as? Int == 6)
        #expect(json["time_limit_scale"] as? Double == 1.0)
        #expect(json["supports_selftest"] as? Bool == false)

        let h1 = DecodeHints(modeKind: .editFix, logitBiases: [(1, -4.0), (2, -100.0)], sectionTokenId: 17317, stopOnFirstTokenId: 169361)
        let h2 = DecodeHints(modeKind: .editFix, logitBiases: [(1, -4.0), (2, -100.0)], sectionTokenId: 17317, stopOnFirstTokenId: 169361)
        let h3 = DecodeHints(modeKind: .editFix, logitBiases: [(1, -5.0), (2, -100.0)], sectionTokenId: 17317, stopOnFirstTokenId: 169361)
        #expect(h1 == h2)
        #expect(h1 != h3)

        #expect(GenerationModeKind.inferred(fromCacheKey: "fix-v2:abc") == .editFix)
        #expect(GenerationModeKind.inferred(fromCacheKey: "fix:abc") == .fix)
        #expect(GenerationModeKind.inferred(fromCacheKey: "translate:abc") == .translate)
        #expect(GenerationModeKind.inferred(fromCacheKey: "professional:abc") == .tone)
    }

    @Test func rewriterEmitsExplicitDecodeHintsStopTokenAndPriority() async throws {
        final class RecordingGenerator: TextGenerator, @unchecked Sendable {
            private let lock = NSLock()
            private var answers: [String]
            private(set) var requests: [GenerationRequest] = []

            init(answers: [String]) { self.answers = answers }

            func stream(
                _ turns: [PromptTurn], temperature: Float, maxTokens: Int,
                cacheKey: String?, logitBiases: [(Int, Float)], sectionTokenId: Int?
            ) -> AsyncThrowingStream<TextStreamEvent, Error> {
                fatalError("Rewriter should invoke stream(_ request:) directly")
            }

            func stream(_ request: GenerationRequest) -> AsyncThrowingStream<TextStreamEvent, Error> {
                let reply: String = lock.withLock {
                    requests.append(request)
                    return answers.isEmpty ? "ok" : answers.removeFirst()
                }
                return AsyncThrowingStream { cont in
                    cont.yield(.text(reply))
                    cont.finish()
                }
            }
        }

        // 1) Background tone request carries explicit `.background` priority and `.tone` modeKind.
        let toneGen = RecordingGenerator(answers: ["Please review the draft before Friday."])
        let toneRw = Rewriter(generator: toneGen, fixProtocol: .hybridEdit(.qwen35Fast))
        var finishedTone: RewriteResult?
        for try await ev in toneRw.run("pls review draft before friday", mode: .professional, priority: .background) {
            if case .finished(let r) = ev { finishedTone = r }
        }
        #expect(finishedTone != nil)
        #expect(toneGen.requests.count == 1)
        #expect(toneGen.requests[0].priority == .background)
        #expect(toneGen.requests[0].hints.modeKind == .tone)
        #expect(toneGen.requests[0].hints.stopOnFirstTokenId == nil)
        #expect(toneGen.requests[0].hints.sectionTokenId == nil)

        // 2) Hybrid EditFix multi-chunk: Attempt 0 sets stopOnFirstTokenId=✓ & sectionTokenId=§;
        //    Attempt 1 fallback (after malformed § output) hard-bans both -> both IDs become nil.
        let editGen = RecordingGenerator(answers: [
            "§99 bogus out of range",
            "First sentence is fine. Second sentence is fixed.",
        ])
        let editRw = Rewriter(generator: editGen, fixProtocol: .hybridEdit(.qwen35Fast))
        let res = try await editRw.perform(
            "First sentence is fine. Second sentence are broken.",
            mode: .fix,
            retry: false,
            priority: .foreground
        ) { _ in }
        #expect(res.text == "First sentence is fine. Second sentence is fixed.")
        #expect(editGen.requests.count == 2)
        #expect(editGen.requests[0].hints.modeKind == .editFix)
        #expect(editGen.requests[0].hints.sectionTokenId == EditFixConfig.qwen35Fast.sectionTokenId)
        #expect(editGen.requests[0].hints.stopOnFirstTokenId == EditFixConfig.qwen35Fast.checkTokenId)
        #expect(editGen.requests[1].hints.modeKind == .editFix)
        #expect(editGen.requests[1].hints.sectionTokenId == nil)
        #expect(editGen.requests[1].hints.stopOnFirstTokenId == nil)

        // 3) Retry on Hybrid EditFix suppresses ✓ so stopOnFirstTokenId is nil on Attempt 0.
        let retryGen = RecordingGenerator(answers: ["§2 Second sentence is fixed."])
        let retryRw = Rewriter(generator: retryGen, fixProtocol: .hybridEdit(.qwen35Fast))
        let retryRes = try await retryRw.perform("First sentence is fine. Second sentence are broken.", mode: .fix, retry: true) { _ in }
        #expect(retryRes.text == "First sentence is fine. Second sentence is fixed.")
        #expect(retryGen.requests.count == 1)
        #expect(retryGen.requests[0].hints.modeKind == .editFix)
        #expect(retryGen.requests[0].hints.sectionTokenId == EditFixConfig.qwen35Fast.sectionTokenId)
        #expect(retryGen.requests[0].hints.stopOnFirstTokenId == nil)

        // 4) Foreign Fix sets `.translate` modeKind and nil EditFix hints.
        let transGen = RecordingGenerator(answers: ["Hello everyone, let's meet tomorrow."])
        let transRw = Rewriter(generator: transGen, isForeign: { _ in true }, fixProtocol: .hybridEdit(.qwen35Fast))
        _ = try await transRw.perform("नमस्ते सबको कल मिलते हैं", mode: .fix) { _ in }
        #expect(transGen.requests.count == 1)
        #expect(transGen.requests[0].hints.modeKind == .translate)
        #expect(transGen.requests[0].hints.stopOnFirstTokenId == nil)

        // 5) Legacy 6-arg TextGenerator mock stays 100% source-compatible via default extension.
        final class LegacyOnlyGenerator: TextGenerator, @unchecked Sendable {
            private let lock = NSLock()
            private(set) var legacyCalls = 0
            func stream(
                _ turns: [PromptTurn], temperature: Float, maxTokens: Int,
                cacheKey: String?, logitBiases: [(Int, Float)], sectionTokenId: Int?
            ) -> AsyncThrowingStream<TextStreamEvent, Error> {
                lock.withLock { legacyCalls += 1 }
                return AsyncThrowingStream { cont in
                    cont.yield(.text("Hello world."))
                    cont.finish()
                }
            }
        }
        let legacyGen = LegacyOnlyGenerator()
        let legacyRw = Rewriter(generator: legacyGen)
        let legacyRes = try await legacyRw.check("helo world", mode: .fix)
        #expect(legacyRes.text == "Hello world.")
        #expect(legacyGen.legacyCalls == 1)
    }
}
