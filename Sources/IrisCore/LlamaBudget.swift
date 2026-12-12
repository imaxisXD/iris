import Foundation

/// Memory and slot sizing for `llama-server` (Windows / llama.cpp engine), and the
/// automatic threshold for Iris's "Go easy on this Mac / PC" setting.
///
/// Kept pure in `IrisCore` so both macOS and Windows CI test the exact tiers without
/// launching a server.
public struct LlamaBudget: Equatable, Sendable {
    /// Concurrent prompt slots (`-np`). Fewer slots cut private KV memory linearly;
    /// saved tone prompts in `slots/*.bin` still restore from disk in milliseconds.
    public let slots: Int
    /// Context tokens reserved per slot (`-c = slots * contextPerSlot`).
    public let contextPerSlot: Int
    /// Upper bound on llama-server's in-RAM prompt cache (`--cache-ram`, MB).
    public let cacheRamMB: Int
    /// Skip repacking weights in RAM (`--no-repack`), saving ~0.9 GB private RAM.
    public let noRepack: Bool
    /// Quantize KV cache to `q8_0` (`-ctk q8_0 -ctv q8_0`) on Qwen models to trim ~70-87 MB private RAM.
    public let q8KV: Bool

    public var totalContext: Int { slots * contextPerSlot }

    public init(slots: Int, contextPerSlot: Int = 6144, cacheRamMB: Int, noRepack: Bool, q8KV: Bool = false) {
        self.slots = min(max(1, slots), 64)
        self.contextPerSlot = min(max(2048, contextPerSlot), 1_048_576)
        self.cacheRamMB = max(0, cacheRamMB)
        self.noRepack = noRepack
        self.q8KV = q8KV
    }

    /// Machines at or below this RAM size turn on "Go easy on this Mac / PC" by default.
    public static let lightModeMemoryGB = 8

    /// Models whose working set fits within this threshold (Tiny 0.9 GB, Fast 1.6 GB) can
    /// safely keep 2 slots / 128 MB cache on 8 GB PCs even with light mode on.
    public static let compactModelMaxBytes: Int64 = 2_000_000_000

    /// Default value for "Go easy on this Mac / PC" when the user hasn't explicitly chosen.
    public static func recommendedLightMode(memoryGB: Int) -> Bool {
        memoryGB <= lightModeMemoryGB
    }

    /// Server budget for a machine with `memoryGB` of physical RAM, `lightMode` on/off,
    /// optional model working-set size `modelBytes`, explicit `allowLightRepack` opt-in
    /// (for Tiny's ~250 MB x86 repack cost), and `isARM64` (passed explicitly so Apple Silicon
    /// CI tests both x86 and ARM64 tiers).
    ///
    /// - 4 GB PCs always get the leanest 1-slot / 64 MB / `--no-repack` / `q8_0` KV budget so
    ///   Windows stops paging out mapped GGUF weights under memory pressure. Tiny alone may
    ///   still repack there at load, when enough RAM is free at that moment
    ///   (`LlamaContextPlan.shouldEnableDynamicRepack`).
    /// - 6-8 GB PCs (including 8 GB laptops with iGPU UMA carveouts) in light mode get 1 slot /
    ///   64 MB for larger models (Best, Lighter), or 2 slots / 128 MB for compact models
    ///   (`modelBytes <= 2 GB`: Tiny, Fast) so Fix and a tone stay warm side by side.
    /// - On x86 (`!isARM64`), models with `allowLightRepack` (Tiny) enable weight repacking
    ///   monotonically across all `> 4 GB` tiers (+65-74% prefill for ~250 MB extra Anon on Q5_K).
    ///   ARM64 keeps `--no-repack` everywhere.
    /// - `q8KV` stays decoupled from `noRepack` and activates whenever `memoryGB < 12 || lightMode`.
    /// - `contextPerSlot` stays at 6144 across every tier so 6,000-character non-Latin
    ///   pastes never overflow context.
    public static func forMachine(
        memoryGB: Int,
        lightMode: Bool,
        modelBytes: Int64? = nil,
        allowLightRepack: Bool = false,
        isARM64: Bool = false
    ) -> LlamaBudget {
        if memoryGB <= 4 {
            return LlamaBudget(slots: 1, contextPerSlot: 6144, cacheRamMB: 64, noRepack: true, q8KV: true)
        }
        let repackLight = !isARM64 && allowLightRepack
        let useQ8 = memoryGB < 12 || lightMode
        if lightMode && memoryGB <= 8 {
            if let modelBytes, modelBytes <= compactModelMaxBytes {
                return LlamaBudget(slots: 2, contextPerSlot: 6144, cacheRamMB: 128, noRepack: !repackLight, q8KV: true)
            }
            return LlamaBudget(slots: 1, contextPerSlot: 6144, cacheRamMB: 64, noRepack: true, q8KV: true)
        }
        if memoryGB <= 8 || lightMode {
            return LlamaBudget(slots: 2, contextPerSlot: 6144, cacheRamMB: 128, noRepack: !repackLight, q8KV: useQ8)
        }
        let skipRepack = isARM64 || (memoryGB < 12 && !repackLight)
        return LlamaBudget(slots: 4, contextPerSlot: 6144, cacheRamMB: 512, noRepack: skipRepack, q8KV: useQ8)
    }
}
