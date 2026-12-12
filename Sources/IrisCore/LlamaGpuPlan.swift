import Foundation

/// Hardware class of a detected llama.cpp GPU device. Raw values match `IRIS_GPU_*` in `iris_llama.h`.
public enum LlamaGpuKind: Int32, Equatable, Sendable {
    case none = 0
    case discrete = 1
    case integrated = 2
}

/// A usable hardware GPU discovered by the llama.cpp backend (software rasterizers are rejected in C++).
public struct LlamaGpuDevice: Equatable, Sendable {
    public let kind: LlamaGpuKind
    /// Live free device memory in bytes, or 0 when the driver couldn't report it.
    public let vramFreeBytes: UInt64
    /// Total device memory in bytes, or 0 when the driver couldn't report it.
    public let vramTotalBytes: UInt64
    /// Backend device name, e.g. `"Vulkan0"`.
    public let name: String
    /// Hardware name, e.g. `"NVIDIA GeForce RTX 4060"`.
    public let description: String

    public init(
        kind: LlamaGpuKind, vramFreeBytes: UInt64, vramTotalBytes: UInt64,
        name: String, description: String
    ) {
        self.kind = kind
        self.vramFreeBytes = vramFreeBytes
        self.vramTotalBytes = vramTotalBytes
        self.name = name
        self.description = description
    }

    /// Short human-readable summary for logs and `selftest`, e.g. `"Vulkan0: RTX 4060 (7.5/8.0 GB free, discrete)"`.
    public var summary: String {
        let label = description.isEmpty ? name : (name.isEmpty ? description : "\(name): \(description)")
        let kindLabel = kind == .discrete ? "discrete" : (kind == .integrated ? "integrated" : "none")
        guard vramTotalBytes > 0 else { return "\(label) (\(kindLabel))" }
        let gib = Double(1024 * 1024 * 1024)
        let freeGB = Double(vramFreeBytes) / gib
        let totalGB = Double(vramTotalBytes) / gib
        return String(format: "%@ (%.1f/%.1f GB free, %@)", label, freeGB, totalGB, kindLabel)
    }
}

/// Environment-variable override for GPU offload (`IRIS_LLAMA_GPU` and `IRIS_LLAMA_GPU_LAYERS`).
public enum LlamaGpuOverride: Equatable, Sendable {
    case auto
    case off
    /// Force GPU offload (`layers == nil` means all layers / `-1`; `layers > 0` means exact layer count).
    case force(layers: Int?)

    /// Parses `IRIS_LLAMA_GPU` and `IRIS_LLAMA_GPU_LAYERS` from an environment dictionary.
    public static func fromEnvironment(_ env: [String: String]) -> LlamaGpuOverride {
        let rawMode = env["IRIS_LLAMA_GPU"]?.trimmingCharacters(in: .whitespacesAndNewlines).lowercased() ?? ""
        if ["0", "off", "cpu", "none", "false"].contains(rawMode) {
            return .off
        }
        let parsedLayers: Int? = {
            guard let raw = env["IRIS_LLAMA_GPU_LAYERS"]?.trimmingCharacters(in: .whitespacesAndNewlines),
                  !raw.isEmpty, let n = Int(raw)
            else { return nil }
            return n
        }()
        if let n = parsedLayers {
            if n == 0 { return .off }
            return .force(layers: n < 0 ? nil : min(n, 1024))
        }
        if ["1", "on", "true", "vulkan"].contains(rawMode)
            || rawMode.hasPrefix("vulkan:")
            || rawMode.hasPrefix("dev")
        {
            return .force(layers: nil)
        }
        return .auto
    }

    /// Parses `IRIS_LLAMA_PREFIX_SLOTS` from an environment dictionary (`0` disables, `1...16` forces).
    public static func prefixSlotsFromEnvironment(_ env: [String: String]) -> Int? {
        guard let raw = env["IRIS_LLAMA_PREFIX_SLOTS"]?.trimmingCharacters(in: .whitespacesAndNewlines),
              !raw.isEmpty, let n = Int(raw)
        else { return nil }
        return max(0, min(n, 16))
    }
}

/// GPU offload decision for loading one model on a Windows machine.
///
/// Kept pure in `IrisCore` so both macOS and Windows CI test every VRAM, RAM, iGPU, light-mode,
/// and crash-safe tier without needing a physical GPU.
public struct LlamaGpuPlan: Equatable, Sendable {
    /// Passed to `iris_model_params.n_gpu_layers`: `0` = CPU only, `-1` = all layers, `> 0` = partial.
    public let nGpuLayers: Int
    /// Passed to `iris_session_params.offload_kqv`. Always `false` when `nGpuLayers == 0`.
    public let offloadKQV: Bool
    /// Passed to `iris_model_params.host_per_layer_embd`: keeps Gemma 4's `per_layer_token_embd`
    /// lookup table (~1.6 GB on Best) in host RAM so all 42 transformer layers fit into 4-6 GB GPUs.
    public let hostPerLayerEmbd: Bool
    /// Passed to `iris_session_params.n_prefix_slots`: number of persistent prefix KV/recurrent
    /// slots kept resident in VRAM alongside active sequence 0 (`0` on CPU or tight VRAM).
    public let prefixSlots: Int
    /// Plain-English explanation for stderr logs (never user text or paths).
    public let reason: String

    public var usesGPU: Bool { nGpuLayers != 0 }

    public static let cpuOnly = LlamaGpuPlan(
        nGpuLayers: 0, offloadKQV: false, hostPerLayerEmbd: false, prefixSlots: 0, reason: "CPU only")

    public init(
        nGpuLayers: Int, offloadKQV: Bool, hostPerLayerEmbd: Bool = false,
        prefixSlots: Int = 0, reason: String
    ) {
        self.nGpuLayers = nGpuLayers
        self.offloadKQV = nGpuLayers != 0 && offloadKQV
        self.hostPerLayerEmbd = nGpuLayers != 0 && hostPerLayerEmbd
        self.prefixSlots = nGpuLayers != 0 ? max(0, min(prefixSlots, 16)) : 0
        self.reason = reason
    }

    // MARK: Constants

    /// Maximum number of persistent tone prefix slots kept hot in VRAM/RAM simultaneously
    /// (covers Fix + all 5 primary tones: Professional, Friendly, Casual, Concise, Funny).
    public static let maxPrefixSlots: Int = 6
    /// Conservative VRAM estimate per persistent prefix slot (covers Gemma 4 SWA expansion +
    /// 256 unified base KV cells, or Qwen 3.5 recurrent state + 256 attention KV cells).
    public static let defaultPerSlotBytes: UInt64 = 64 * 1024 * 1024
    /// Extra spare VRAM kept free beyond model + base KV + compute before enabling prefix slots.
    public static let prefixSlotReserveBytes: UInt64 = 512 * 1024 * 1024

    /// Vulkan scratch/compute graph buffers and shader staging overhead.
    public static let computeOverheadBytes: UInt64 = 256 * 1024 * 1024
    /// Minimum desktop/DWM headroom kept free on a discrete GPU.
    public static let discreteMinHeadroomBytes: UInt64 = 512 * 1024 * 1024
    /// Maximum desktop/DWM headroom reserved on a large discrete GPU.
    public static let discreteMaxHeadroomBytes: UInt64 = 1024 * 1024 * 1024
    /// Minimum headroom reserved on an integrated GPU sharing system RAM.
    public static let integratedMinHeadroomBytes: UInt64 = 768 * 1024 * 1024
    /// System RAM kept free for Windows and foreground apps when offloading to an iGPU.
    public static let integratedSystemReserveGB: Int = 4
    /// Maximum GGUF size allowed to full-offload onto an integrated GPU in 8 GB light mode
    /// (covers `Tiny` 471 MB and `Fast` 1.21 GB while keeping 4+ GB RAM free for Windows).
    public static let compactIGPUMaxDownloadBytes: UInt64 = 1_500_000_000

    /// Decides how many layers of a model to offload to `device`, safely reserving VRAM for the
    /// Windows desktop and falling back to CPU when offloading wouldn't pay off or would starve RAM.
    ///
    /// Monotonicity guarantee: for a fixed device total VRAM, model, and system configuration,
    /// increasing `device.vramFreeBytes` never reduces the offloaded layer count.
    public static func make(
        device: LlamaGpuDevice?,
        modelDownloadBytes: Int64,
        layerCount: Int,
        kvEstimateBytes: Int64,
        perLayerEmbdBytes: Int64 = 0,
        perSlotBytes: Int64 = Int64(LlamaGpuPlan.defaultPerSlotBytes),
        systemMemoryGB: Int,
        lightMode: Bool,
        safeModeDisabled: Bool = false,
        override: LlamaGpuOverride = .auto,
        prefixSlotsOverride: Int? = nil
    ) -> LlamaGpuPlan {
        if case .off = override {
            return LlamaGpuPlan(nGpuLayers: 0, offloadKQV: false, reason: "disabled by IRIS_LLAMA_GPU")
        }
        guard let device, device.kind != .none else {
            return LlamaGpuPlan(nGpuLayers: 0, offloadKQV: false, reason: "no hardware Vulkan GPU")
        }
        let modelBytes = UInt64(max(0, modelDownloadBytes))
        let kvBytes = UInt64(max(0, kvEstimateBytes))
        let fixedOverhead = saturatingAdd(computeOverheadBytes, kvBytes)
        // Always keep Gemma 4's `per_layer_token_embd` (pure row-lookup table, ~1.1-1.6 GB; ~6 KB
        // read per token) in host RAM: saves 1.5 GB VRAM + load-time PCIe upload on every GPU tier
        // with zero compute penalty, unlocks full offload on 4-6 GB GPUs, and buys 6 prefix slots on 8 GB.
        let pleBytes = min(modelBytes / 2, UInt64(max(0, perLayerEmbdBytes)))
        let useHostPLE = pleBytes > 0
        let transformerBytes = useHostPLE ? (modelBytes - pleBytes) : modelBytes
        let fullRequired = saturatingAdd(transformerBytes, fixedOverhead)

        if case .force(let forcedLayers) = override {
            let n = forcedLayers ?? -1
            guard n != 0 else {
                return LlamaGpuPlan(nGpuLayers: 0, offloadKQV: false, reason: "forced 0 layers")
            }
            let clamped = n < 0 ? -1 : min(n, max(1, layerCount))
            let usableForced = usableVRAM(device: device, systemMemoryGB: systemMemoryGB)
            let slots: Int
            if let explicit = prefixSlotsOverride {
                slots = max(0, min(explicit, 16))
            } else if clamped < 0 {
                slots = computePrefixSlots(usable: usableForced, required: fullRequired, perSlotBytes: perSlotBytes)
            } else {
                slots = 0
            }
            return LlamaGpuPlan(
                nGpuLayers: clamped, offloadKQV: true, hostPerLayerEmbd: useHostPLE, prefixSlots: slots,
                reason: clamped < 0 ? "forced full offload" : "forced \(clamped) layers")
        }
        if safeModeDisabled {
            return LlamaGpuPlan(nGpuLayers: 0, offloadKQV: false, reason: "disabled after previous GPU load failure")
        }

        // Compute usable VRAM budget safely (no unsigned underflow).
        // `ggml-vulkan` sets `memory_free = memory_total` when VK_EXT_memory_budget is absent,
        // so `vramFreeBytes == 0` means VRAM is exhausted (or unreported) -> stay on CPU.
        guard device.vramFreeBytes > 0, device.vramTotalBytes > 0 else {
            return LlamaGpuPlan(nGpuLayers: 0, offloadKQV: false, reason: "no free VRAM reported")
        }
        let usable = usableVRAM(device: device, systemMemoryGB: systemMemoryGB)
        let kindName = device.kind == .discrete ? "discrete" : "integrated"

        // Integrated GPU guardrails: UMA shares system RAM, so never starve <=4 GB PCs.
        // On <=8 GB PCs in default light mode, allow compact models (`Tiny` 471 MB, `Fast` 1.2 GB)
        // when they fit completely inside `usable` (which already reserves 4 GB system RAM for Windows),
        // while keeping multi-GB models (`Best`, `Lighter`) on CPU. Discrete GPUs have dedicated VRAM
        // and reduce system RAM pressure, so they remain eligible even in light mode.
        if device.kind == .integrated {
            if systemMemoryGB <= 4 {
                return LlamaGpuPlan(nGpuLayers: 0, offloadKQV: false, reason: "iGPU skipped on <=4 GB PC")
            }
            if systemMemoryGB <= LlamaBudget.lightModeMemoryGB && lightMode {
                if modelBytes == 0 || modelBytes > compactIGPUMaxDownloadBytes || usable < fullRequired {
                    return LlamaGpuPlan(nGpuLayers: 0, offloadKQV: false, reason: "iGPU skipped in light mode on <=8 GB PC")
                }
            }
        }

        let layers = max(1, layerCount)

        if usable >= fullRequired && transformerBytes > 0 {
            let slots = prefixSlotsOverride.map { max(0, min($0, 16)) }
                ?? computePrefixSlots(usable: usable, required: fullRequired, perSlotBytes: perSlotBytes)
            return LlamaGpuPlan(
                nGpuLayers: -1, offloadKQV: true, hostPerLayerEmbd: useHostPLE, prefixSlots: slots,
                reason: useHostPLE
                    ? "full offload + host PLE (\(kindName), \(formatGB(usable)) usable)"
                    : "full offload (\(kindName), \(formatGB(usable)) usable)")
        }

        // Partial offload: keep KV + compute on GPU to avoid per-token PCIe attention thrashing,
        // and require at least 25% of layers (min 4) so GPU compute outweighs host/device sync.
        guard usable > fixedOverhead, transformerBytes > 0 else {
            return LlamaGpuPlan(
                nGpuLayers: 0, offloadKQV: false, hostPerLayerEmbd: false,
                reason: "insufficient free VRAM (\(formatGB(usable)) usable)")
        }
        let layerBudget = usable - fixedOverhead
        let perLayer = max(1, transformerBytes / UInt64(layers))
        // Add 15% safety margin for embeddings/output head and Vulkan buffer alignment.
        let margin = (perLayer / 100) * 15 + ((perLayer % 100) * 15) / 100
        let perLayerSafe = saturatingAdd(perLayer, max(1, margin))
        let fitLayers = Int(min(UInt64(layers), layerBudget / perLayerSafe))
        let minUseful = min(layers, max(4, (layers + 3) / 4))

        if fitLayers >= layers {
            let slots = prefixSlotsOverride.map { max(0, min($0, 16)) } ?? 0
            return LlamaGpuPlan(
                nGpuLayers: -1, offloadKQV: true, hostPerLayerEmbd: useHostPLE, prefixSlots: slots,
                reason: useHostPLE
                    ? "full offload + host PLE (\(kindName), \(formatGB(usable)) usable)"
                    : "full offload (\(kindName), \(formatGB(usable)) usable)")
        }
        if fitLayers >= minUseful {
            let slots = prefixSlotsOverride.map { max(0, min($0, 16)) } ?? 0
            return LlamaGpuPlan(
                nGpuLayers: fitLayers, offloadKQV: true, hostPerLayerEmbd: useHostPLE, prefixSlots: slots,
                reason: "partial offload \(fitLayers)/\(layers) layers\(useHostPLE ? " + host PLE" : "") (\(kindName), \(formatGB(usable)) usable)")
        }
        return LlamaGpuPlan(
            nGpuLayers: 0, offloadKQV: false, hostPerLayerEmbd: false,
            reason: "only \(fitLayers)/\(layers) layers fit in VRAM (\(formatGB(usable)) usable)")
    }

    /// Computes VRAM-safe persistent prefix slots when dynamically expanding `n_ctx` (`2048 -> 4096 -> 6144`)
    /// while model weights are ALREADY resident in VRAM. Call AFTER freeing the old session so
    /// `device.vramFreeBytes` reflects live remaining VRAM without double-counting model weights.
    public static func prefixSlotsForExpandedContext(
        device: LlamaGpuDevice,
        expandedKvBytes: Int64,
        perSlotBytes: Int64,
        priorSlots: Int,
        systemMemoryGB: Int,
        prefixSlotsOverride: Int? = nil
    ) -> Int {
        guard priorSlots > 0 else { return 0 }
        if let explicit = prefixSlotsOverride {
            return max(0, min(explicit, 16))
        }
        guard device.vramFreeBytes > 0, device.vramTotalBytes > 0 else { return 0 }
        let usable = usableVRAM(device: device, systemMemoryGB: systemMemoryGB)
        let required = saturatingAdd(computeOverheadBytes, UInt64(max(0, expandedKvBytes)))
        let fits = computePrefixSlots(usable: usable, required: required, perSlotBytes: perSlotBytes)
        return min(priorSlots, fits)
    }

    private static func usableVRAM(device: LlamaGpuDevice, systemMemoryGB: Int) -> UInt64 {
        guard device.vramFreeBytes > 0, device.vramTotalBytes > 0 else { return 0 }
        let rawFree = device.vramFreeBytes
        if device.kind == .discrete {
            let pct = (device.vramTotalBytes / 100) * 12
            let headroom = min(discreteMaxHeadroomBytes, max(discreteMinHeadroomBytes, pct))
            return rawFree > headroom ? rawFree - headroom : 0
        } else {
            let pct = (device.vramTotalBytes / 100) * 20
            let headroom = max(integratedMinHeadroomBytes, pct)
            let vramBudget = rawFree > headroom ? rawFree - headroom : 0
            let spareGB = max(0, systemMemoryGB - integratedSystemReserveGB)
            let ramCap = UInt64(spareGB) * 1024 * 1024 * 1024
            return min(vramBudget, ramCap)
        }
    }

    private static func computePrefixSlots(usable: UInt64, required: UInt64, perSlotBytes: Int64) -> Int {
        guard usable > required else { return 0 }
        let spare = usable - required
        guard spare > prefixSlotReserveBytes else { return 0 }
        let slotBudget = spare - prefixSlotReserveBytes
        let slotCost = max(UInt64(1), UInt64(max(0, perSlotBytes)))
        return min(maxPrefixSlots, Int(slotBudget / slotCost))
    }

    private static func saturatingAdd(_ a: UInt64, _ b: UInt64) -> UInt64 {
        let (sum, overflow) = a.addingReportingOverflow(b)
        return overflow ? UInt64.max : sum
    }

    private static func formatGB(_ bytes: UInt64) -> String {
        String(format: "%.1f GB", Double(bytes) / Double(1024 * 1024 * 1024))
    }
}
