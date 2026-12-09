import Foundation

/// How the attention cache stores keys and values. Raw values are the shim's `IRIS_KV_*`.
public enum LlamaKVType: Int32, Equatable, Sendable {
    case f16 = 0
    /// Half the memory and ~2x attention bandwidth with Flash Attention (both Qwen 3.5 and Gemma 4).
    case q8_0 = 1
}

/// How a session takes back draft tokens the model didn't agree with.
public enum LlamaRollbackMode: Int32, Equatable, Sendable {
    /// Trim the tail of the attention cache (Gemma 4).
    case attention = 0
    /// Restore a checkpoint of the recurrent state, then replay the accepted tokens (Qwen 3.5).
    case checkpointReplay = 1
    /// Per-token recurrent snapshots (`n_rs_seq`): no replay, far more memory. Opt-in.
    case recurrentSnapshot = 2
    /// No way back: one token at a time only.
    case none = 3
}

/// How to set up the one in-process llama session for a machine and a model: what
/// `LlamaBudget` meant for `llama-server`'s flags, as context parameters.
///
/// One sequence of `nCtx` tokens. Each tone's fixed prompt is kept as a saved state (up to
/// `snapshotRamBytes` in memory) instead of living in a server slot of its own.
public struct LlamaContextPlan: Equatable, Sendable {
    /// Context tokens (`budget.contextPerSlot`, 6144).
    public let nCtx: Int
    /// Tokens decoded per call; also `n_batch`. Smaller than the server's 512: less working
    /// memory, and a check can be stopped sooner. 64 for Gemma 4: its E-series per-layer
    /// projection (`per_layer_model_proj`, bf16) costs ~1.1 ms a token, so a 256-token chunk
    /// takes ~280 ms to notice a cancel and a 64-token one ~70 ms.
    public let nUBatch: Int
    /// Rows of logits a decode can return: the last sampled token plus a full draft.
    public let nOutputsMax: Int
    public let nSeqMax: Int
    /// Keep the whole sliding-window cache. Off, as `llama-server` runs it (the library's own
    /// default is on).
    public let swaFull: Bool
    public let kvType: LlamaKVType
    /// Repack weights in memory for speed (`use_extra_bufts`).
    public let repack: Bool
    /// Per-token recurrent snapshots; 0 means rejected drafts are undone by checkpoint and replay.
    public let nRsSeq: Int
    /// Memory for saved prefix states.
    public let snapshotRamBytes: Int
    /// Whether Fix guesses ahead from the draft at all.
    public let pldEnabled: Bool
    /// Most draft tokens verified at once.
    public let maxDraftCap: Int
    public let rollback: LlamaRollbackMode

    /// Most draft tokens verified at once, as the MLX engine's prompt lookup.
    public static let defaultMaxDraftCap = 31

    /// Starting context window for a fresh session (`2048` covers ~99% of writing drafts while
    /// cutting KV cache memory & bandwidth by 3x). Sessions lazily grow to `nCtx` (`6144`) on
    /// demand when a long document requires more room.
    public static let initialDynamicContextTokens = 2048

    /// Starting `n_ctx` for a session whose maximum context is `maxContext`.
    public static func initialContextTokens(maxContext: Int) -> Int {
        min(max(16, maxContext), initialDynamicContextTokens)
    }

    /// Starting context window for this plan (`min(nCtx, 2048)`).
    public var initialNCtx: Int {
        Self.initialContextTokens(maxContext: nCtx)
    }

    /// Starting prompt-lookup draft length before warmup measurements arrive.
    /// Vulkan GPUs have high per-dispatch latency and cheap batched verify, so starting at 16
    /// avoids throttling the first check before warmup completes; CPUs start conservatively at 6.
    public static func initialMaxDraft(usingGPU: Bool, maxDraftCap: Int = defaultMaxDraftCap) -> Int {
        min(max(2, maxDraftCap), usingGPU ? 16 : 6)
    }

    public init(
        nCtx: Int, nUBatch: Int, nOutputsMax: Int, nSeqMax: Int, swaFull: Bool, kvType: LlamaKVType,
        repack: Bool, nRsSeq: Int, snapshotRamBytes: Int, pldEnabled: Bool, maxDraftCap: Int,
        rollback: LlamaRollbackMode
    ) {
        self.nCtx = nCtx
        self.nUBatch = nUBatch
        self.nOutputsMax = nOutputsMax
        self.nSeqMax = nSeqMax
        self.swaFull = swaFull
        self.kvType = kvType
        self.repack = repack
        self.nRsSeq = nRsSeq
        self.snapshotRamBytes = snapshotRamBytes
        self.pldEnabled = pldEnabled
        self.maxDraftCap = maxDraftCap
        self.rollback = rollback
    }

    /// The plan for `family` on a machine with this budget.
    public static func make(budget: LlamaBudget, family: LlamaModelFamily, pldEnabled: Bool = true) -> LlamaContextPlan {
        let maxDraftCap = defaultMaxDraftCap
        return LlamaContextPlan(
            nCtx: budget.contextPerSlot,
            nUBatch: family == .gemma4 ? 128 : 256,
            nOutputsMax: 1 + maxDraftCap,
            nSeqMax: 1,
            swaFull: false,
            kvType: .q8_0,
            repack: !budget.noRepack,
            nRsSeq: 0,
            snapshotRamBytes: megabytes(budget.cacheRamMB),
            pldEnabled: pldEnabled,
            maxDraftCap: maxDraftCap,
            rollback: family == .qwen35 ? .checkpointReplay : .attention)
    }

    /// `megabytes` MiB in bytes, held at `Int.max` rather than overflowing.
    private static func megabytes(_ megabytes: Int) -> Int {
        let (bytes, overflow) = max(0, megabytes).multipliedReportingOverflow(by: 1024 * 1024)
        return overflow ? Int.max : bytes
    }

    /// Persistent prefix slots kept resident in RAM alongside seq 0 on CPU-only sessions.
    ///
    /// On Qwen 3.5 (`Fast` / `Tiny`), each recurrent + unified-KV slot costs only ~21 MB and turns
    /// every Fix re-check and Tab tone switch from full snapshot deserialization into an O(1) COW
    /// copy (`llama_memory_seq_cp`), even on 4-8 GB laptops. Monotonic in `memoryGB` and
    /// non-increasing when `lightMode` turns on.
    public static func cpuPrefixSlots(
        memoryGB: Int,
        lightMode: Bool,
        modelBytes: Int64,
        family: LlamaModelFamily
    ) -> Int {
        if memoryGB <= 4 {
            return (family == .qwen35 && modelBytes > 0 && modelBytes <= 1_000_000_000) ? 1 : 0
        }
        if memoryGB <= LlamaBudget.lightModeMemoryGB {
            if modelBytes > 0 && modelBytes <= LlamaBudget.compactModelMaxBytes {
                return lightMode ? 2 : 4
            }
            if !lightMode && modelBytes > 0 && modelBytes <= 3_500_000_000 {
                return 1
            }
            return 0
        }
        return lightMode ? 2 : LlamaGpuPlan.maxPrefixSlots
    }

    /// Maximum GGUF download size eligible for live-RAM-gated x86 weight repacking on 6-10 GB PCs
    /// (covers `Tiny` 471 MB and `Fast` 1.21 GB; excludes multi-GB Gemma 4 models).
    public static let dynamicRepackMaxDownloadBytes: Int64 = 1_500_000_000

    /// Extra free physical RAM headroom kept untouched above `2 * modelDownloadBytes` before
    /// upgrading a compact x86 model from `--no-repack` to repacked SIMD weights on 6-10 GB PCs.
    public static let dynamicRepackFreeHeadroomBytes: UInt64 = 1_000_000_000

    /// Upgrades compact x86 models (e.g. `Fast` on 8 GB PCs) to repacked SIMD weights when live
    /// free physical RAM comfortably covers the ~700 MB extra working set without paging.
    /// Never enables repacking on ARM64 or `<= 4 GB` PCs, and never downgrades `baseRepack`.
    public static func shouldEnableDynamicRepack(
        baseRepack: Bool,
        memoryGB: Int,
        availableMemoryBytes: UInt64?,
        modelDownloadBytes: Int64,
        isARM64: Bool
    ) -> Bool {
        if baseRepack { return true }
        guard !isARM64, memoryGB > 4,
              let avail = availableMemoryBytes,
              modelDownloadBytes > 0, modelDownloadBytes <= dynamicRepackMaxDownloadBytes
        else { return false }
        let need = UInt64(modelDownloadBytes) * 2 + dynamicRepackFreeHeadroomBytes
        return avail >= need
    }

    /// How many draft tokens are worth verifying at once on this machine.
    ///
    /// On a CPU, verifying k tokens costs about k prefill-speed tokens, and pays off only when
    /// that is cheaper than the single steps it replaces: `alpha * prefill / decode`, kept
    /// within `minDraft...maxDraft`.
    /// On a Vulkan GPU (`usingGPU: true`), verifying 16-24 draft tokens stays under the GEMM
    /// ridge point while amortising per-submit dispatch & readback latency, so any ratio `>= 4x`
    /// scales across `16...min(24, maxDraft)`. With no usable measurement the answer is `maxDraft`.
    public static func adaptiveMaxDraft(
        prefillTokPerSec: Double, decodeTokPerSec: Double, alpha: Double = 0.5,
        minDraft: Int = 4, maxDraft: Int = 31, usingGPU: Bool = false
    ) -> Int {
        guard prefillTokPerSec.isFinite, decodeTokPerSec.isFinite, prefillTokPerSec > 0, decodeTokPerSec > 0 else {
            return maxDraft
        }
        let ratio = prefillTokPerSec / decodeTokPerSec
        guard ratio.isFinite else { return maxDraft }
        let lower = min(minDraft, maxDraft)
        if usingGPU {
            let gpuCap = min(24, maxDraft)
            let gpuFloor = min(16, gpuCap)
            if ratio >= 4.0 {
                let scaled = (16.0 + (ratio - 4.0)).rounded(.down)
                guard scaled.isFinite else { return gpuCap }
                if scaled <= Double(gpuFloor) { return gpuFloor }
                if scaled >= Double(gpuCap) { return gpuCap }
                return Int(scaled)
            }
            let scaled = (ratio * 4.0).rounded(.down)
            guard scaled.isFinite else { return gpuCap }
            if scaled <= Double(lower) { return lower }
            if scaled >= Double(gpuCap) { return gpuCap }
            return Int(scaled)
        }
        let scaled = (alpha * ratio).rounded(.down)
        guard scaled.isFinite else { return maxDraft }
        if scaled <= Double(lower) { return lower }
        if scaled >= Double(maxDraft) { return maxDraft }
        return Int(scaled)
    }

    /// Token biases as the sampler takes them, by the MLX engine's rule (`TokenLogitBias`):
    /// tokens outside the vocabulary and biases that are zero or not finite are dropped, the
    /// rest sorted by token, duplicates summed, and any sum that is zero or not finite dropped.
    public static func normalizeLogitBiases(_ biases: [(Int, Float)], vocabSize: Int) -> [(Int32, Float)] {
        let limit = min(vocabSize, Int(Int32.max))
        let valid = biases.enumerated()
            .filter { $0.element.0 >= 0 && $0.element.0 < limit && $0.element.1.isFinite && $0.element.1 != 0 }
            // By token, and in the order given within one token, so the sums add up the same way
            // every time.
            .sorted { ($0.element.0, $0.offset) < ($1.element.0, $1.offset) }
        var merged: [(Int32, Float)] = []
        merged.reserveCapacity(valid.count)
        for (_, entry) in valid {
            let id = Int32(entry.0)
            if let last = merged.last, last.0 == id {
                merged[merged.count - 1].1 += entry.1
            } else {
                merged.append((id, entry.1))
            }
        }
        merged.removeAll { !$0.1.isFinite || $0.1 == 0 }
        return merged
    }
}
