// The model on Windows: llama.cpp in the brain's own process (`LlamaRuntime`, through the C shim
// in Sources/CIrisLlama), speaking to the same rewriter the Mac's MLX engine does
// (`TextGenerator`). No MLX here, and nothing only the Mac has.
//
// - One model, one session, one worker thread (`InferenceWorker`): a check preempts a prewarm,
//   and a cancelled check stops within one graph node.
// - A tone's fixed prompt is saved at the exact token where the person's words begin, in memory
//   and on disk (`PrefixSnapshotStore`): slow once per install, never once per launch, and a
//   person's draft never goes to disk.

import CIrisLlama
import Foundation
#if os(Windows)
import WinSDK
#endif
import IrisCore

// MARK: - The models

/// A model Iris offers on Windows, as a single GGUF file: Best quality (Gemma 4 E4B),
/// Fast (Qwen 3.5 2B), Tiny (Qwen 3.5 0.8B), plus the earlier Lighter (Gemma 4 E2B) for
/// PCs that already have it on disk.
public enum LlamaModel: String, CaseIterable, Sendable {
    case best
    case fast
    case tiny
    case lighter

    var repo: String {
        switch self {
        case .best: "ImAXISOG/iris-gemma-4-e4b-it-gguf"
        case .fast: "ImAXISOG/iris-qwen-3.5-2b-gguf"
        case .tiny: "ImAXISOG/iris-qwen-3.5-0.8b-gguf"
        case .lighter: "ImAXISOG/iris-gemma-4-e2b-it-gguf"
        }
    }

    var fileName: String {
        switch self {
        case .best: "iris-gemma-4-e4b-it-v0.8-Q4_K_M.gguf"
        case .fast: "iris-qwen-3.5-2b-v0.8-Q4_K_S.gguf"
        case .tiny: "iris-qwen-3.5-0.8b-v0.8-Q4_K_S.gguf"
        case .lighter: "iris-gemma-4-e2b-it-Q4_K_M.gguf"
        }
    }

    /// The file's size: a download that ends at another size is thrown away.
    public var downloadBytes: Int64 {
        switch self {
        case .best: 4_608_623_680
        case .fast: 1_212_055_424
        case .tiny: 471_482_240
        case .lighter: 2_810_565_568
        }
    }

    /// Memory in use while checking, measured on Windows 11 (llama-server peak working set):
    /// Tiny 0.9 GB, Fast 1.6 GB, Lighter 2.9 GB, Best 5.5 GB.
    public var modelBytes: Int64 {
        switch self {
        case .best: 5_500_000_000
        case .fast: 1_600_000_000
        case .tiny: 900_000_000
        case .lighter: 2_900_000_000
        }
    }

    /// The chat format and memory layout the model's file has (`LlamaChatTemplate`,
    /// `LlamaContextPlan`).
    public var family: LlamaModelFamily {
        switch self {
        case .fast, .tiny: .qwen35
        case .best, .lighter: .gemma4
        }
    }

    /// Transformer layer count for VRAM offload planning (`LlamaGpuPlan`).
    public var layerCount: Int {
        switch self {
        case .best: 42
        case .fast: 24
        case .tiny: 24
        case .lighter: 35
        }
    }

    /// Approximate KV + recurrent cache size at `nCtx` (defaulting to the initial dynamic context
    /// of 2048 tokens) for VRAM offload planning. `Q8_0` roughly halves attention KV bytes vs `F16`.
    /// When `swaFull` is true on Gemma 4 (`best`/`lighter`), all sliding-window layers also scale
    /// linearly with `nCtx` instead of staying at a fixed SWA floor.
    public func kvEstimateBytes(
        for kvType: LlamaKVType,
        nCtx: Int = LlamaContextPlan.initialDynamicContextTokens,
        swaFull: Bool = false
    ) -> Int64 {
        let clampedCtx = max(256, min(nCtx, 6144))
        if swaFull && family == .gemma4 {
            let fullSwa6144: Int64 = switch self {
            case .best: kvType == .q8_0 ? 460_000_000 : 860_000_000
            case .lighter: kvType == .q8_0 ? 360_000_000 : 680_000_000
            case .fast, .tiny: kvType == .q8_0 ? 180_000_000 : 300_000_000
            }
            let floor: Int64 = kvType == .q8_0 ? 32_000_000 : 56_000_000
            let variable = max(0, fullSwa6144 - floor)
            return floor + (variable * Int64(clampedCtx)) / 6144
        }
        let full6144: Int64 = switch self {
        case .best: kvType == .q8_0 ? 210_000_000 : 380_000_000
        case .fast: kvType == .q8_0 ? 180_000_000 : 300_000_000
        case .tiny: kvType == .q8_0 ? 120_000_000 : 200_000_000
        case .lighter: kvType == .q8_0 ? 165_000_000 : 300_000_000
        }
        // Recurrent / SWA floor stays constant while global attention KV scales linearly with nCtx.
        let fixedFloor: Int64 = switch self {
        case .best: kvType == .q8_0 ? 55_000_000 : 100_000_000
        case .fast: kvType == .q8_0 ? 45_000_000 : 50_000_000
        case .tiny: kvType == .q8_0 ? 30_000_000 : 35_000_000
        case .lighter: kvType == .q8_0 ? 45_000_000 : 80_000_000
        }
        let variable = max(0, full6144 - fixedFloor)
        return fixedFloor + (variable * Int64(clampedCtx)) / 6144
    }

    /// Approximate size of Gemma 4's `per_layer_token_embd` lookup table (kept in host RAM on
    /// every GPU tier so all transformer layers + prefix slots fit in VRAM without PCIe bloat).
    /// Zero for Qwen 3.5 models.
    public var perLayerEmbdBytes: Int64 {
        switch self {
        case .best: 1_600_000_000
        case .lighter: 1_100_000_000
        case .fast, .tiny: 0
        }
    }

    /// Conservative VRAM cost per persistent tone prefix slot for `LlamaGpuPlan`.
    public func perSlotBytes(for kvType: LlamaKVType) -> Int64 {
        switch self {
        case .best: kvType == .q8_0 ? 48_000_000 : 64_000_000
        case .lighter: kvType == .q8_0 ? 36_000_000 : 48_000_000
        case .fast: kvType == .q8_0 ? 32_000_000 : 48_000_000
        case .tiny: kvType == .q8_0 ? 24_000_000 : 36_000_000
        }
    }

    /// Conservative VRAM cost per persistent tone prefix slot (default `Q8_0` KV).
    public var perSlotBytes: Int64 {
        perSlotBytes(for: .q8_0)
    }

    /// Tiny's x86 weight repack costs only ~250 MB extra private RAM (with Q5_K token_embd kept
    /// mmap-backed) for +65-74% faster prefill; larger models stay `--no-repack` below 12 GB.
    var allowLightRepack: Bool { self == .tiny }

    /// Fix wire protocol: `.hybridEdit` for v0.8.0 `Best`, `Fast`, and `Tiny`; `.plain` for earlier `Lighter`.
    public var fixProtocol: FixProtocol {
        switch self {
        case .best: .hybridEdit(.gemma4Best)
        case .fast: .hybridEdit(.qwen35Fast)
        case .tiny: .hybridEdit(.qwen35Tiny)
        case .lighter: .plain
        }
    }

    /// The file's SHA-256, as Hugging Face lists it: a download that doesn't match is thrown away.
    var sha256: String {
        switch self {
        case .best: "961bf3131828df4fba479235cac5c933edba4c0e6270c3960b08ff5b25eb778e"
        case .fast: "84937207d9ef6bbd7b2efeb156a41bf693f163e5e08720c089cce30b93a09871"
        case .tiny: "23c7dc52baaf59bf4cf4edba469416787be68b87bbba6f57dacec91fd6fdcc43"
        case .lighter: "729a89ccf950f17cdf85daef79cd8d474ccad52ac049ef37da51e5b21ee93bdd"
        }
    }

    /// The small file trained to go with this model's, if Iris has one (`FixAddon`).
    var addonFile: AddonFile? {
        switch self {
        case .tiny:
            AddonFile(repo: "ImAXISOG/iris-qwen-3.5-0.8b-fix-gguf", revision: "08f18f377b43f53f1e14fb8f665e4da268339637",
                      name: "iris-qwen-3.5-0.8b-fix-v1-Q8_0.gguf", bytes: 46_021_952,
                      sha256: "c38d49660631ecec31baedcfc04e1ce693ba39051a85085952099439cfb797f0",
                      fits: "23c7dc52baaf59bf4cf4edba469416787be68b87bbba6f57dacec91fd6fdcc43")
        case .fast:
            AddonFile(repo: "ImAXISOG/iris-qwen-3.5-2b-fix-gguf", revision: "0f02d42832234848f46c4432da3ba22c04d0f2cb",
                      name: "iris-qwen-3.5-2b-fix-v1-Q8_0.gguf", bytes: 142_988_864,
                      sha256: "a98c3b862bbca6a84728236ed8dba076909360fad04b144ba788ee435ff8602c",
                      fits: "84937207d9ef6bbd7b2efeb156a41bf693f163e5e08720c089cce30b93a09871")
        case .best, .lighter: nil
        }
    }

    /// The same, once it's public: until then there's nothing to fetch, load, move or delete.
    private var publicAddon: AddonFile? { addonFile.flatMap { $0.url == nil ? nil : $0 } }

    /// Where its add-on is, or goes: beside the model.
    var addonURL: URL? { publicAddon.map { LlamaEngine.filesDirectory.appendingPathComponent($0.name) } }

    /// The add-on to load with the model: here, whole, and made for this very file. Never waited for:
    /// Iris works without it, as it did before there was one.
    var addon: LlamaAddon? {
        guard let made = addonFile, made.fits == sha256, let rule = FixAddon.made(for: rawValue),
              let file = addonURL, made.isWhole(at: file) else { return nil }
        return LlamaAddon(file: file, bytes: made.bytes, sha256: made.sha256, rule: rule)
    }

    /// Everything it puts on disk, the model and its add-on once that is public: what the download
    /// button promises.
    public var totalDownloadBytes: Int64 { downloadBytes + (publicAddon?.bytes ?? 0) }

    public var downloadSize: String {
        if totalDownloadBytes < 1_000_000_000 {
            return String(format: "%.0f MB", Double(totalDownloadBytes) / 1_000_000)
        }
        return String(format: "%.1f GB", Double(totalDownloadBytes) / 1_000_000_000)
    }

    /// Superseded filenames from earlier Iris releases, pruned automatically after a new pin
    /// passes hash verification (or when deleting this model) so upgraders don't strand ~1.75 GB.
    var legacyFileNames: [String] {
        switch self {
        case .best: fileName == "iris-gemma-4-e4b-it-Q4_K_M.gguf" ? [] : ["iris-gemma-4-e4b-it-Q4_K_M.gguf"]
        case .fast: fileName == "iris-qwen-3.5-2b-Q4_K_S.gguf" ? [] : ["iris-qwen-3.5-2b-Q4_K_S.gguf"]
        case .tiny: fileName == "iris-qwen-3.5-0.8b-Q4_K_S.gguf" ? [] : ["iris-qwen-3.5-0.8b-Q4_K_S.gguf"]
        case .lighter: []
        }
    }

    func pruneLegacyFiles() {
        let fm = FileManager.default
        for oldName in legacyFileNames {
            let oldURL = LlamaEngine.filesDirectory.appendingPathComponent(oldName)
            try? fm.removeItem(at: oldURL)
            try? fm.removeItem(at: oldURL.appendingPathExtension("part"))
        }
    }

    var revision: String {
        switch self {
        case .best: "c232def48ca04ac5af686bdc549afec9bcb429ad"
        case .fast: "674d47356ed3b4ffef1a9ee6b4649f2f5532893a"
        case .tiny: "1a7b74dbdf1c397c27809f4e83511d3f348cbfca"
        case .lighter: "main"
        }
    }

    var url: URL { URL(string: "https://huggingface.co/\(repo)/resolve/\(revision)/\(fileName)")! }

    public var file: URL { LlamaEngine.filesDirectory.appendingPathComponent(fileName) }

    /// What moving this model to another folder takes along, as paths inside it: the file and its
    /// add-on, and downloads that stopped part way.
    public var movedPaths: [String] {
        [fileName, fileName + ".part"] + addonPaths
    }

    /// Everything of this model's that a folder it moved out of still has.
    public var ownPaths: [String] { movedPaths + legacyFileNames.flatMap { [$0, $0 + ".part"] } }

    /// Which of those paths are its add-on's.
    public var addonPaths: [String] { publicAddon.map { [$0.name, $0.name + ".part"] } ?? [] }

    /// File entry for `hello.models[].files`: what has to be right for the model to move. Its add-on
    /// isn't among them, so a damaged one never keeps a good model where it is (`rightAddon`).
    public var knownFiles: [ModelFiles.KnownFile] {
        [ModelFiles.KnownFile(path: fileName, bytes: downloadBytes, sha256: sha256)]
    }

    public var isDownloaded: Bool {
        let size = (try? FileManager.default.attributesOfItem(atPath: file.path)[.size] as? NSNumber)?.int64Value
        return size == downloadBytes
    }

    /// On 4 GB PCs, Tiny leaves ~1.5 GB free RAM and answers in ~1.5 s on 2 cores; above 4 GB,
    /// Fast ties the older 2.8 GB model in English at half the download and ~1.4× the speed.
    public static func recommended(memoryGB: Int) -> LlamaModel {
        memoryGB <= 4 ? .tiny : .fast
    }

    /// Hardware-aware recommendation for Windows PCs: also picks `Tiny` on weak CPU-only
    /// configurations (pre-AVX2 CPUs, <=2 logical threads, or <=2 physical cores on <=8 GB PCs —
    /// catching common 2C/4T hyperthreaded budget laptops) where `Fast` would crawl at ~4-6 tok/s
    /// while `Tiny` runs ~2.5-3× faster.
    public static func recommended(
        memoryGB: Int, logicalCores: Int, physicalCores: Int? = nil, hasAVX2: Bool
    ) -> LlamaModel {
        if memoryGB <= 4 { return .tiny }
        if !hasAVX2 { return .tiny }
        if memoryGB <= LlamaBudget.lightModeMemoryGB {
            if logicalCores <= 2 { return .tiny }
            if let physicalCores, physicalCores <= 2 { return .tiny }
        }
        return .fast
    }

    public static var recommended: LlamaModel {
        recommended(
            memoryGB: memoryGB, logicalCores: hostLogicalCores,
            physicalCores: hostPhysicalCores, hasAVX2: hostHasAVX2)
    }

    public static var memoryGB: Int { Int((Double(ProcessInfo.processInfo.physicalMemory) / 1_073_741_824).rounded()) }

    /// Live available physical RAM in bytes on Windows (via `GlobalMemoryStatusEx`), or `nil` on
    /// non-Windows platforms. Used to safely upgrade compact x86 models (`Fast`) to repacked SIMD
    /// weights on 8 GB PCs when plenty of physical RAM is free.
    public static var availableMemoryBytes: UInt64? {
        #if os(Windows)
        var status = MEMORYSTATUSEX()
        status.dwLength = DWORD(MemoryLayout<MEMORYSTATUSEX>.size)
        guard let kernel32 = GetModuleHandleA("kernel32.dll"),
              let sym = GetProcAddress(kernel32, "GlobalMemoryStatusEx")
        else { return nil }
        typealias Fn = @convention(c) (UnsafeMutablePointer<MEMORYSTATUSEX>) -> Int32
        let fn = unsafeBitCast(sym, to: Fn.self)
        guard fn(&status) != 0 else { return nil }
        return UInt64(status.ullAvailPhys)
        #else
        return nil
        #endif
    }

    public static var hostLogicalCores: Int { max(1, ProcessInfo.processInfo.processorCount) }

    /// Physical CPU core count (catches 2C/4T hyperthreaded budget laptops where `hostLogicalCores == 4`).
    public static var hostPhysicalCores: Int { max(1, Int(iris_cpu_physical_cores())) }

    /// Whether the host CPU exposes AVX2 instructions (`PF_AVX2_INSTRUCTIONS_AVAILABLE == 40` on
    /// Windows). Returns `true` on non-Windows hosts so macOS tests keep the baseline tier.
    public static var hostHasAVX2: Bool {
        #if os(Windows)
        guard let kernel32 = GetModuleHandleA("kernel32.dll"),
              let sym = GetProcAddress(kernel32, "IsProcessorFeaturePresent")
        else { return true }
        typealias Fn = @convention(c) (DWORD) -> Int32
        let fn = unsafeBitCast(sym, to: Fn.self)
        let pfAvx2InstructionsAvailable: DWORD = 40
        return fn(pfAvx2InstructionsAvailable) != 0
        #else
        return true
        #endif
    }

    /// The model to start on: the recommended one if on disk, else one already on this PC
    /// (so existing installs keep their downloaded model), else the recommended one.
    public static func starting(
        onDisk: (LlamaModel) -> Bool,
        memoryGB: Int = LlamaModel.memoryGB,
        logicalCores: Int = LlamaModel.hostLogicalCores,
        physicalCores: Int? = LlamaModel.hostPhysicalCores,
        hasAVX2: Bool = LlamaModel.hostHasAVX2
    ) -> LlamaModel {
        let rec = recommended(
            memoryGB: memoryGB, logicalCores: logicalCores, physicalCores: physicalCores, hasAVX2: hasAVX2)
        if onDisk(rec) { return rec }
        return [LlamaModel.fast, .tiny, .lighter, .best].first(where: onDisk) ?? rec
    }
}

public enum LlamaState: Equatable, Sendable {
    case idle
    case downloading(Double)
    case loading
    case ready(LlamaModel)
    case failed(ModelFailure)
}

public enum LlamaError: Error, Equatable {
    case notDownloaded
    case noServer(String)
    case serverDidNotStart(String)
    case badDownload
    /// llama.cpp isn't in this build, or its libraries (or a CPU variant for this PC) didn't load.
    case unavailable(String)
    /// The model file couldn't be loaded, or there wasn't memory for its session.
    case loadFailed(String)
    /// A decode failed with this shim status (`IRIS_E_*`).
    case decodeFailed(Int32)
}

// MARK: - The engine

public actor LlamaEngine {
    public static let shared = LlamaEngine()

    /// Where the models live: IRIS_LLAMA_MODELS, else %LOCALAPPDATA%\Iris\models on Windows,
    /// ~/.cache/iris-gguf on a Mac (only a development brain uses this engine there).
    public static var modelsDirectory: URL {
        let env = ProcessInfo.processInfo.environment
        if let dir = env["IRIS_LLAMA_MODELS"] { return URL(fileURLWithPath: dir) }
        #if os(Windows)
        let base = env["LOCALAPPDATA"].map { URL(fileURLWithPath: $0) } ?? FileManager.default.temporaryDirectory
        return base.appendingPathComponent("Iris").appendingPathComponent("models")
        #else
        return URL(fileURLWithPath: NSHomeDirectory()).appendingPathComponent(".cache/iris-gguf")
        #endif
    }

    /// Where the model files themselves are: the folder the person chose, else `modelsDirectory`.
    /// What Iris keeps beside them to start faster (saved prompts, the warm-up and graphics
    /// notes) stays in `modelsDirectory`: it's small, and reading it off a slow or missing drive
    /// would undo the point of it.
    public static var filesDirectory: URL { ModelPlace.chosen?.folder ?? modelsDirectory }

    private(set) var state: LlamaState = .idle
    private(set) var stateModel: LlamaModel?
    private var preferred: LlamaModel = LlamaModel.starting(onDisk: \.isDownloaded)
    private var modelObservers: [@Sendable (LlamaState, LlamaModel?) -> Void] = []
    private var runtime: LlamaRuntime?
    /// A runtime that broke, being shut down.
    private var lettingGo: Task<Void, Never>?
    private var loading: Task<Void, Error>?
    private struct AddonFetch {
        let id: Foundation.UUID
        let model: LlamaModel
        let task: Task<Void, Never>
    }
    /// The add-on being fetched behind the model in use.
    private var addonFetch: AddonFetch?
    /// Fetches told to stop, for as long as they may still write.
    private var endingAddonFetches: [AddonFetch] = []
    /// Bumped by every load that starts its own task: a cancelled load ends on idle only when no
    /// newer one has started (one that already failed has set its own state).
    private var loads = 0
    private var idleMinutes = 30
    private var lightMode = LlamaBudget.recommendedLightMode(memoryGB: LlamaModel.memoryGB)
    private var lastUse = Date()
    private var idleTimer: Task<Void, Never>?
    /// Hold flag (`op: "hold"`): refuses loads, checks, prewarms, and deletes while moving models.
    public private(set) var isHeld: Bool = false
    /// True while `setPlace` is unloading the old folder so a concurrent `load` cannot slip in.
    private var switchingPlace: Bool = false
    /// Cleared before `LlamaRuntime.start` when the last failure was the chosen drive, so a pulled
    /// drive never leaves a stale `loading.breadcrumb` that disables Vulkan GPU offload.
    private var clearBreadcrumbBeforeNextStart: Bool = false

    // A test simulating a missing drive must never clear the running helper's mark.
    private let breadcrumbDirectory: URL?

    init(breadcrumbDirectory: URL? = nil) { self.breadcrumbDirectory = breadcrumbDirectory }

    private func clearLoadingBreadcrumb() {
        let notes = LoadingBreadcrumb(modelsDirectory: breadcrumbDirectory ?? Self.modelsDirectory)
        try? FileManager.default.removeItem(at: notes.url)
    }

    public var preferredModel: LlamaModel { preferred }

    /// Test knob: IRIS_LLAMA_TIME_SCALE stretches every time limit, for a graphics card played by
    /// the processor (scripts/gpu-check.sh), which is far slower than any real one.
    static let testTimeScale = ProcessInfo.processInfo.environment["IRIS_LLAMA_TIME_SCALE"]
        .flatMap(Double.init).map { min(100, max(1, $0)) } ?? 1

    /// Active execution backend label for IPC `hello`: `"vulkan"` when GPU offload is active, else `"cpu"`.
    public var backendKind: String {
        (runtime?.usingGPU ?? false) ? "vulkan" : "cpu"
    }

    /// Whether speculative background next-tone prefetching is fast and safe on this machine:
    /// true only on discrete Vulkan GPUs with light mode off (never on CPU-only, weak iGPU, or light mode).
    public var supportsFastPrefetch: Bool {
        guard !lightMode, let runtime else { return false }
        return runtime.usingGPU && runtime.gpuKind == .discrete
    }

    /// Runtime capabilities reported in `hello` so `Engines.swift` and the UI transport adapt
    /// dynamically to discrete Vulkan, integrated Vulkan, CPU-only, and light mode without OS heuristics.
    public var capabilities: BackendCapabilities {
        let isAnyGPU = runtime?.usingGPU ?? false
        let isDiscreteGPU = isAnyGPU && runtime?.gpuKind == .discrete
        let prewarmSlots: Int
        if let runtime {
            let liveSlots = runtime.currentPrefixSlots
            prewarmSlots = liveSlots > 0 ? liveSlots : (lightMode ? 1 : 2)
        } else {
            prewarmSlots = lightMode ? 1 : 2
        }
        return BackendCapabilities(
            backendId: backendKind,
            supportsFastPrefetch: supportsFastPrefetch,
            recommendedPartialIntervalMs: isDiscreteGPU && !lightMode ? 16 : (isAnyGPU ? 32 : 45),
            recommendedPrewarmSlots: prewarmSlots,
            timeLimitScale: (isDiscreteGPU ? 1.0 : 2.0) * Self.testTimeScale,
            supportsSelftest: true
        )
    }

    /// The shim's ABI, llama.cpp's CPU backend and, given `modelPath`, a tokenizer-only load of
    /// that file (the brain's `selftest` request; the Windows installer and CI ask it).
    public static func selftest(forceVariant: String? = nil, modelPath: String? = nil) async -> LlamaSelftest {
        await LlamaRuntime.selftest(forceVariant: forceVariant, modelPath: modelPath)
    }

    /// True only when an x64 binary is running under Windows on ARM Prism emulation (where x86
    /// AVX2 weight repacking hurts throughput). Native `#if arch(arm64)` binaries use native
    /// NEON/dotprod/i8mm repacking directly, so they return `false`.
    static var isHostARM64: Bool {
        #if arch(arm64)
        return false
        #else
        #if os(Windows)
        if let kernel32 = GetModuleHandleA("kernel32.dll"),
           let sym = GetProcAddress(kernel32, "IsWow64Process2")
        {
            typealias Fn = @convention(c) (HANDLE?, UnsafeMutablePointer<USHORT>?, UnsafeMutablePointer<USHORT>?) -> Int32
            let fn = unsafeBitCast(sym, to: Fn.self)
            var processMachine: USHORT = 0
            var nativeMachine: USHORT = 0
            if fn(GetCurrentProcess(), &processMachine, &nativeMachine) != 0 {
                return nativeMachine == 0xAA64
            }
        }
        #endif
        let env = ProcessInfo.processInfo.environment
        let arch = (env["PROCESSOR_ARCHITEW6432"] ?? env["PROCESSOR_ARCHITECTURE"] ?? "").uppercased()
        return arch == "ARM64"
        #endif
    }

    private func budget(for model: LlamaModel) -> LlamaBudget {
        LlamaBudget.forMachine(
            memoryGB: LlamaModel.memoryGB,
            lightMode: lightMode,
            modelBytes: model.modelBytes,
            allowLightRepack: model.allowLightRepack,
            isARM64: Self.isHostARM64
        )
    }

    private var currentBudget: LlamaBudget {
        budget(for: preferred)
    }

    public var isDownloadingModel: LlamaModel? {
        guard loading != nil, case .downloading = state else { return nil }
        return stateModel
    }

    /// Models with a file being written now: their own, or their add-on.
    public var busyModels: Set<LlamaModel> {
        Set([isDownloadingModel, addonFetch?.model].compactMap { $0 } + endingAddonFetches.map(\.model))
    }

    /// How Fix talks to the model in use, with the push that goes with what is really in memory: a
    /// model that has an add-on here is loaded first, because until then nobody knows whether it takes
    /// it. Without one there's nothing to find out, and nothing to wait for.
    public func fixProtocol() async throws -> FixProtocol {
        if case .ready = state, let runtime, runtime.isAlive {
            return runtime.model.fixProtocol.with(loaded: runtime.addon?.rule)
        }
        guard preferred.addon != nil else { return preferred.fixProtocol }
        let runtime = try await ready()
        return runtime.model.fixProtocol.with(loaded: runtime.addon?.rule)
    }

    public func setPreferred(_ model: LlamaModel) async {
        guard model != preferred else { return }
        preferred = model
        // A model still downloading or starting is let go of too, and any failure from the
        // previous model is cleared so it never sticks after switching.
        if runtime != nil || loading != nil || addonFetch != nil {
            await unload()
        } else if case .failed = state {
            set(.idle, for: nil)
        }
    }

    /// Holds or releases the engine for a folder move. Turning hold on cancels downloads and
    /// loads, unloads the model, and waits until every file and curl process is released.
    public func setHeld(_ on: Bool) async {
        if on {
            isHeld = true
            await unload()
        } else {
            isHeld = false
        }
    }

    /// The folder the model files are in from now on (nil: the usual one). Another folder lets go
    /// of the model first while blocking concurrent loads, clears `failed(.away)` even when the
    /// path is unchanged, and ends any hold.
    public func setPlace(_ place: ModelPlace?) async {
        let sameFolder = place?.folder.standardizedFileURL == ModelPlace.chosen?.folder.standardizedFileURL
        if !sameFolder {
            switchingPlace = true
            await unload()
            ModelPlace.chosen = place
            switchingPlace = false
        } else {
            ModelPlace.chosen = place
        }
        isHeld = false
        if let place, !place.isThere {
            // The chosen drive is currently away: any leftover loading.breadcrumb from a crash
            // while mmap'd off this drive must not disable the GPU when the drive returns.
            clearLoadingBreadcrumb()
            clearBreadcrumbBeforeNextStart = true
        }
        if case .failed(.away) = state {
            set(.idle, for: nil)
        }
    }

    /// Re-reads the current model folder and clears `failed(.away)` if it is back.
    public func refreshPlace() {
        if ModelPlace.chosen?.isThere ?? true, case .failed(.away) = state {
            set(.idle, for: nil)
        }
    }

    public func setLightMode(_ on: Bool) async {
        guard on != lightMode else { return }
        lightMode = on
        // If the model was loaded with a different KV / cache-ram budget, unload it so the
        // leaner (or roomier) configuration takes effect cleanly on the next load.
        if let runtime, runtime.budget != currentBudget {
            await unload()
        }
    }

    public func setIdleUnload(minutes: Int) { idleMinutes = max(1, minutes) }

    public func observeWithModel(_ f: @escaping @Sendable (LlamaState, LlamaModel?) -> Void) {
        modelObservers.append(f)
        f(state, stateModel)
    }

    private func set(_ s: LlamaState, for model: LlamaModel? = nil) {
        state = s
        stateModel = model
        for o in modelObservers { o(s, model) }
    }

    /// Gets the model on disk (when allowed) and loaded.
    public func load(_ model: LlamaModel, allowDownload: Bool) async throws {
        if isHeld || switchingPlace { throw CancellationError() }
        if model != preferred { await setPreferred(model) }
        if case .ready(let m) = state, m == model, runtime != nil { return }
        // The chosen folder's drive isn't connected: say that, never "not downloaded", and never
        // start a download anywhere else (even on `load` with `allowDownload: false` at launch).
        do { try ModelPlace.chosen?.checkThere() } catch {
            clearLoadingBreadcrumb()
            clearBreadcrumbBeforeNextStart = true
            set(.failed(ModelFailure(llama: error)), for: model)
            throw error
        }
        // Never silently join an in-flight download when the caller forbade downloads.
        if !allowDownload && !model.isDownloaded { throw LlamaError.notDownloaded }
        if let loading { return try await loading.value }
        loads += 1
        let task = Task { try await self.bringUp(model, allowDownload: allowDownload) }
        loading = task
        // `unload` clears `loading` itself, and a newer load may have set its own by now.
        defer { if loading == task { loading = nil } }
        try await task.value
    }

    private func bringUp(_ model: LlamaModel, allowDownload: Bool) async throws {
        // The load this is: `load` sets it before this task gets the actor.
        let mine = loading
        let seq = loads
        do {
            if !model.isDownloaded {
                guard allowDownload else { throw LlamaError.notDownloaded }
                set(.downloading(0), for: model)
                try await Download.fetch(model) { [weak self] f in Task { await self?.downloaded(f, for: model, by: mine) } }
            }
            // A download that finished as it was cancelled doesn't say "loading" after `unload`.
            try Task.checkCancellation()
            set(.loading, for: model)
            if clearBreadcrumbBeforeNextStart {
                clearLoadingBreadcrumb()
                clearBreadcrumbBeforeNextStart = false
            }
            await lettingGo?.value
            // Cancelling this task (`unload`) fires the load's own cancel token.
            let started = try await LlamaRuntime.start(
                model: model, budget: budget(for: model), memoryGB: LlamaModel.memoryGB,
                availableMemoryBytes: LlamaModel.availableMemoryBytes,
                lightMode: lightMode, isARM64: Self.isHostARM64, addon: await Self.rightAddon(for: model))
            if Task.isCancelled {
                await started.shutdown()
                throw CancellationError()
            }
            runtime = started
            // Unloaded meanwhile: `unload` let go of what this load started; it isn't ready.
            try Task.checkCancellation()
            set(.ready(model), for: model)
            touch()
            fetchAddon(for: model)
        } catch {
            // Cancelled by `unload` (a switch, Delete, quitting, idle): it let go of the model.
            // A newer load owns the state and the model: touch neither. Nothing newer: end idle,
            // over anything this load said after `unload` did.
            if Task.isCancelled || error is CancellationError {
                if loads == seq && loading == nil && runtime == nil { set(.idle, for: nil) }
                throw error
            }
            // On a drive the person chose, it may be the drive: gone, full, or not Iris's to write to.
            let resolved = ModelPlace.chosen.flatMap { ModelPlaceError.reading(error, at: $0) } ?? error
            if resolved is ModelPlaceError {
                clearLoadingBreadcrumb()
                clearBreadcrumbBeforeNextStart = true
            }
            set(.failed(ModelFailure(llama: resolved)), for: model)
            throw resolved
        }
    }

    /// The add-on to load with `model`, once its file is known to be the one Iris was tested with (read
    /// through once, then only when it has changed). Another one goes, and is fetched once more.
    private static func rightAddon(for model: LlamaModel) async -> LlamaAddon? {
        guard let made = model.addonFile, let addon = model.addon else { return nil }
        do {
            if try made.isRight(at: addon.file, note: checkNote(of: made)) { return addon }
            let notes = LoadingBreadcrumb(modelsDirectory: modelsDirectory)
            notes.setAddonStrikes(notes.addonStrikes(sha256: made.sha256) + 1, sha256: made.sha256)
            try FileManager.default.removeItem(at: addon.file)
            HelperNews.addon(.damaged, model: model.rawValue)
            stderrLog("llama: the add-on for \(model.rawValue) isn't the file it should be; loading without it")
        } catch {
            HelperNews.addon(.refused, model: model.rawValue, why: error)
            stderrLog("llama: the add-on for \(model.rawValue) can't be read; loading without it")
        }
        return nil
    }

    /// Kept with what else Iris notes about its files, which stays here when the files move.
    private static func checkNote(of made: AddonFile) -> URL {
        modelsDirectory.appendingPathComponent("addon-\(made.sha256.prefix(8)).right")
    }

    /// Fetches the model's add-on behind it, once there is a model to work with. Quietly: nobody waits
    /// for it, whatever goes wrong only means going on as before, and the next load tries again from
    /// where this one stopped. The model in memory stays as it is; the next load has them both.
    private func fetchAddon(for model: LlamaModel) {
        guard addonFetch == nil, let made = model.addonFile, made.url != nil, made.fits == model.sha256,
              let file = model.addonURL, !made.isWhole(at: file),
              !LoadingBreadcrumb(modelsDirectory: Self.modelsDirectory).hasGivenUp(addon: made.sha256) else { return }
        let id = Foundation.UUID(), before = endingAddonFetches.filter { $0.model == model }
        let task = Task(priority: .utility) {
            do {
                // One of the same file that was told to stop gets to its end first.
                for fetch in before { await fetch.task.value }
                try Task.checkCancellation()
                HelperNews.addon(.coming, model: model.rawValue)
                try await Download.fetch(made, to: file)
                made.vouch(for: file, in: Self.checkNote(of: made))
                stderrLog("llama: the add-on for \(model.rawValue) is here; the next load has it")
                HelperNews.addon(.here, model: model.rawValue)
            } catch {
                HelperNews.addon(.notHere, model: model.rawValue, why: error)
                stderrLog("llama: no add-on for \(model.rawValue) yet (\(error))")
            }
            self.addonFetchEnded(id)
        }
        addonFetch = AddonFetch(id: id, model: model, task: task)
        // Said again, with the model now busy (a folder isn't moved while something writes in it).
        set(state, for: stateModel)
    }

    private func addonFetchEnded(_ id: Foundation.UUID) {
        // A newer one may be running by now.
        if addonFetch?.id == id { addonFetch = nil }
        endingAddonFetches.removeAll { $0.id == id }
        set(state, for: stateModel)
    }

    /// Tells the fetch under way to stop. What it has so far stays, for next time.
    private func stopFetchingAddon() {
        guard let fetch = addonFetch else { return }
        fetch.task.cancel()
        endingAddonFetches.append(fetch)
        addonFetch = nil
    }

    /// A download's progress, only while it's still the load in hand: a cancelled one's last
    /// callbacks arrive after `unload` said idle, or while a newer load is showing its own.
    private func downloaded(_ fraction: Double, for model: LlamaModel, by load: Task<Void, Error>?) {
        guard let load, loading == load else { return }
        set(.downloading(fraction), for: model)
    }

    public func unload() async {
        let inFlight = loading
        loading?.cancel()
        loading = nil
        let loaded = runtime
        runtime = nil
        idleTimer?.cancel()
        stopFetchingAddon()
        set(.idle, for: nil)
        CurlDownload.terminateAll()
        for fetch in endingAddonFetches { await fetch.task.value }
        // The model and its session are freed on their own thread (an answer in flight stops
        // within one graph node first), and saved prefixes finish writing: the file can go.
        await loaded?.shutdown()
        await lettingGo?.value
        // Wait for a cancelled download or start to let go: curl still writes ".part" until it
        // exits (on Windows holding it open, so Delete can't remove it), and a starting model load
        // is let go of by its own task. Then a Delete, a new download or quitting follows safely.
        _ = try? await inFlight?.value
        CurlDownload.terminateAll()
    }

    /// Lets go of a model's file, any partial download, and its saved prompt states (Settings' Delete).
    public func delete(_ model: LlamaModel) async {
        guard !isHeld, !switchingPlace else { return }
        // `unload` waits for a cancelled download to let go of its file.
        if preferred == model {
            await unload()
        } else if case .failed = state, stateModel == model {
            set(.idle, for: nil)
        }
        if addonFetch?.model == model { stopFetchingAddon() }
        for fetch in endingAddonFetches where fetch.model == model { await fetch.task.value }
        let fm = FileManager.default
        for file in [model.file, model.addonURL].compactMap({ $0 }) {
            try? fm.removeItem(at: file)
            try? fm.removeItem(at: file.appendingPathExtension("part"))
            try? fm.removeItem(at: file.appendingPathExtension("part").appendingPathExtension("lock"))
        }
        model.pruneLegacyFiles()
        let slotsRoot = Self.modelsDirectory.appendingPathComponent("slots")
        if let dirs = try? fm.contentsOfDirectory(at: slotsRoot, includingPropertiesForKeys: nil) {
            let prefix = "\(model.rawValue)-"
            for dir in dirs where dir.lastPathComponent.hasPrefix(prefix) {
                try? fm.removeItem(at: dir)
            }
        }
        PrefixSnapshotStore.removeAll(model: model.rawValue, modelsDirectory: Self.modelsDirectory)
        let warmupPrefix = "warmup-\(model.sha256.prefix(8))-"
        if let files = try? fm.contentsOfDirectory(at: Self.modelsDirectory, includingPropertiesForKeys: nil) {
            for file in files where file.lastPathComponent.hasPrefix(warmupPrefix) {
                try? fm.removeItem(at: file)
            }
        }
    }

    /// Ready to answer: the model loaded if it's on disk (never downloaded here).
    func ready() async throws -> LlamaRuntime {
        if case .ready = state, let runtime {
            if runtime.isAlive { touch(); return runtime }
            // Its thread holds the model in memory until it's told to end, and the next load waits for
            // that (`bringUp`): never two at once.
            lettingGo = Task { await runtime.shutdown() }
            self.runtime = nil
            set(.idle)
        }
        try await load(preferred, allowDownload: false)
        touch()
        if let runtime { return runtime }
        throw LlamaError.notDownloaded
    }

    /// What a finished load leaves behind, for tests (they have no model to load).
    func pretendLoaded(_ loaded: LlamaRuntime) {
        runtime = loaded
        set(.ready(loaded.model), for: loaded.model)
    }

    private func touch() {
        lastUse = Date()
        idleTimer?.cancel()
        let minutes = idleMinutes
        idleTimer = Task { [weak self] in
            try? await Task.sleep(nanoseconds: UInt64(minutes) * 60 * 1_000_000_000)
            guard !Task.isCancelled else { return }
            await self?.unloadIfIdle()
        }
    }

    private func unloadIfIdle() async {
        // Never under a check still answering (a slow one on the CPU can outlast a short wait).
        guard runtime?.isQuiet() ?? true else { return touch() }
        if Date().timeIntervalSince(lastUse) >= Double(idleMinutes * 60) - 1 { await unload() }
    }
}

// MARK: - The generator

/// The rewriter's model, through the in-process llama.cpp runtime.
public struct LlamaGenerator: TextGenerator {
    public init() {}

    public func ensureReady() async throws { _ = try await LlamaEngine.shared.ready() }

    /// Reads a tone's fixed prompt ahead and keeps its state (in memory and on disk) at the exact
    /// token where the person's words begin. Gives way to any check.
    public func prewarm(_ turns: [PromptTurn], cacheKey: String) async {
        // Silent background prewarm must never publish `.failed(.notDownloaded)`.
        guard await LlamaEngine.shared.preferredModel.isDownloaded else { return }
        guard let runtime = try? await LlamaEngine.shared.ready() else { return }
        await runtime.prewarm(turns: turns, cacheKey: cacheKey)
    }

    /// Guards symmetrically against a mid-flight model switch cross-wiring plain Fix (`fix:`)
    /// and Hybrid Edit-only Fix (`fix-v2:`).
    static func checkProtocol(_ cacheKey: String?, model: LlamaModel) throws {
        try checkProtocol(modeKind: GenerationModeKind.inferred(fromCacheKey: cacheKey), model: model)
    }

    /// Guards symmetrically against a mid-flight model switch cross-wiring plain Fix (`.fix`)
    /// and Hybrid Edit-only Fix (`.editFix`) using explicit `GenerationModeKind`.
    static func checkProtocol(modeKind: GenerationModeKind, model: LlamaModel) throws {
        if modeKind == .editFix, model.fixProtocol == .plain {
            throw CancellationError()
        }
        if modeKind == .fix, model.fixProtocol != .plain {
            throw CancellationError()
        }
    }

    /// Text as the model writes it, `.truncated` at `maxTokens`, using explicit `DecodeHints` and
    /// `GenerationPriority` (no `Task.currentPriority` or `cacheKey` prefix heuristics).
    public func stream(_ request: GenerationRequest) -> AsyncThrowingStream<TextStreamEvent, Error> {
        AsyncThrowingStream { continuation in
            let isBackground = request.priority.isBackground
            let task = Task {
                do {
                    let runtime = try await LlamaEngine.shared.ready()
                    try Self.checkProtocol(modeKind: request.hints.modeKind, model: runtime.model)
                    // Hybrid Edit Fix clean-draft fast path: honor explicit `stopOnFirstTokenId`
                    // from `DecodeHints` (with fallback for legacy callers passing `.editFix`).
                    let stopOnFirstTokenId: Int? = {
                        guard request.temperature == 0 else { return nil }
                        if let explicit = request.hints.stopOnFirstTokenId {
                            return explicit
                        }
                        guard request.hints.modeKind == .editFix,
                              let checkId = runtime.model.fixProtocol.editConfig?.checkTokenId
                        else { return nil }
                        let hardBanned = request.hints.logitBiases.contains { $0.0 == checkId && $0.1 <= -50 }
                        return hardBanned ? nil : checkId
                    }()
                    // Ending this task ends the runtime's stream, which fires the job's token.
                    // Background speculative checks run at `.background` worker priority with
                    // 128-token prefill chunks so any foreground Tab switch preempts immediately.
                    for try await event in runtime.stream(
                        turns: request.turns, temperature: request.temperature, maxTokens: request.maxTokens,
                        cacheKey: request.cacheKey, modeKind: request.hints.modeKind,
                        logitBiases: request.hints.logitBiases, sectionTokenId: request.hints.sectionTokenId,
                        stopOnFirstTokenId: stopOnFirstTokenId, chunkDelimiterTokenId: request.hints.sectionTokenId,
                        priority: isBackground ? .background : .urgent,
                        prefillChunkLimit: isBackground ? 128 : 0,
                        addon: request.hints.addon
                    ) {
                        continuation.yield(event)
                    }
                    continuation.finish()
                } catch { continuation.finish(throwing: LlamaStatus.publicError(error)) }
            }
            continuation.onTermination = { _ in task.cancel() }
        }
    }

    /// Legacy 6-argument streaming API; delegates cleanly to `stream(_ request: GenerationRequest)`.
    public func stream(
        _ turns: [PromptTurn],
        temperature: Float,
        maxTokens: Int,
        cacheKey: String?,
        logitBiases: [(Int, Float)],
        sectionTokenId: Int?
    ) -> AsyncThrowingStream<TextStreamEvent, Error> {
        let modeKind = GenerationModeKind.inferred(fromCacheKey: cacheKey)
        let priority: GenerationPriority = Task.currentPriority <= .utility ? .background : .foreground
        let request = GenerationRequest(
            turns: turns,
            temperature: temperature,
            maxTokens: maxTokens,
            cacheKey: cacheKey,
            hints: DecodeHints(
                modeKind: modeKind,
                logitBiases: logitBiases,
                sectionTokenId: sectionTokenId,
                stopOnFirstTokenId: nil,
                addon: FixAddon.named(in: cacheKey)
            ),
            priority: priority
        )
        return stream(request)
    }
}

// MARK: - The download

/// A model file from Hugging Face, fetched via curl with resume and SHA-256 verification;
/// a file that ends at another size or fails hash check is thrown away.
enum Download {
    static func fetch(_ model: LlamaModel, progress: @escaping @Sendable (Double) -> Void) async throws {
        // The rest of a download that stopped is all the room it still needs.
        let have = CurlDownload.size(of: model.file.appendingPathExtension("part")) ?? 0
        let remaining = model.downloadBytes - min(have, model.downloadBytes)
        if let place = ModelPlace.chosen {
            try place.checkRoom(bytes: remaining, largest: model.downloadBytes,
                                spare: 100_000_000, free: place.freeBytes())
        } else {
            try FileManager.default.createDirectory(at: LlamaEngine.modelsDirectory, withIntermediateDirectories: true)
            let needed = remaining + 500_000_000
            if let free = ModelPlace.freeBytes(at: LlamaEngine.modelsDirectory), free < needed {
                throw ModelDownloadRoom(needed: ModelPlace.formatBytes(needed), free: ModelPlace.formatBytes(free))
            }
        }
        guard let curl = curlBinary else {
            throw LlamaError.noServer("download: curl not found")
        }
        try await withCurl(curl, model: model, progress: progress)
    }

    /// A model's add-on, to `file`. It keeps clear of the room the model itself would need: nothing here
    /// is worth filling somebody's disk for.
    static func fetch(_ addon: AddonFile, to file: URL) async throws {
        guard let url = addon.url else { throw LlamaError.notDownloaded }
        let have = CurlDownload.size(of: file.appendingPathExtension("part")) ?? 0
        let remaining = addon.bytes - min(have, addon.bytes)
        if let place = ModelPlace.chosen {
            try place.checkRoom(bytes: remaining, largest: addon.bytes, spare: 500_000_000, free: place.freeBytes())
        } else if let free = ModelPlace.freeBytes(at: file.deletingLastPathComponent()), free < remaining + 500_000_000 {
            throw ModelDownloadRoom(
                needed: ModelPlace.formatBytes(remaining + 500_000_000), free: ModelPlace.formatBytes(free))
        }
        guard let curl = curlBinary else { throw LlamaError.noServer("download: curl not found") }
        let part = try await CurlDownload.fetch(url, toPartOf: file, bytes: addon.bytes, curl: curl) { _ in }
        try checkHash(part, expected: addon.sha256)
        try Task.checkCancellation()
        try CurlDownload.finish(part, as: file)
    }

    /// Windows' own curl.exe (in every Windows 10 since 1803), or the Mac's. Swift's networking
    /// on Windows had Hugging Face's CDN reset the connection in a Windows 11 VM where curl.exe
    /// fetched the same file; curl also picks up where a broken download stopped.
    static var curlBinary: URL? { CurlDownload.binary }

    /// The file through curl into "<name>.part" (kept, so another try resumes), progress read from
    /// its size, hash-verified on `.part` BEFORE renaming so quitting mid-hash never leaves an
    /// unverified file at the final name.
    static func withCurl(_ curl: URL, model: LlamaModel, progress: @escaping @Sendable (Double) -> Void) async throws {
        let said = LastFraction()
        let part: URL
        do {
            part = try await CurlDownload.fetch(model.url, toPartOf: model.file, bytes: model.downloadBytes, curl: curl) { have in
                let f = min(1, Double(have) / Double(model.downloadBytes))
                if said.moved(to: f) { progress(f) }
            }
        } catch CurlDownload.Failure.wrongSize {
            throw LlamaError.badDownload
        } catch let err as CurlDownload.Failure {
            if let place = ModelPlace.chosen, let mapped = ModelPlaceError.reading(err, at: place) {
                throw mapped
            }
            if case .stopped(let status, let words) = err {
                throw LlamaError.noServer("download: curl \(status) \(words)")
            }
            throw LlamaError.badDownload
        }
        try checkHash(part, expected: model.sha256)
        try CurlDownload.finish(part, as: model.file)
        model.pruneLegacyFiles()
    }

    /// Progress is said in steps of half a percent.
    private final class LastFraction: @unchecked Sendable {
        private let lock = NSLock()
        private var last = -1.0
        func moved(to f: Double) -> Bool {
            lock.withLock {
                guard f - last >= 0.005 else { return false }
                last = f
                return true
            }
        }
    }

    /// Verifies `file`'s SHA-256 against `expected` before it is given its final name: a file
    /// that doesn't match is removed so an interrupted or corrupt download is never accepted.
    static func checkHash(_ file: URL, expected: String) throws {
        let digest = try IrisSHA256.hashFile(at: file)
        guard digest == expected.lowercased() else {
            try? FileManager.default.removeItem(at: file)
            throw LlamaError.badDownload
        }
    }
}

/// Not enough room on disk for the model (`ModelFailure.noRoom`).
public struct ModelDownloadRoom: Error {
    public let needed: String
    public let free: String
}

// MARK: - What failed, in the reader's terms

extension ModelFailure {
    /// Getting the model failed, sorted by what the reader can do (the MLX engine's
    /// `ModelFailure(_:)`, for this engine's errors). llama.cpp missing or failing to load or
    /// decode is `.other`: another try can help (a fresh load), and its words go to the log.
    public init(llama error: Error) {
        switch error {
        case let place as ModelPlaceError: self.init(place)
        case let room as ModelDownloadRoom: self = .noRoom(needed: room.needed, free: room.free)
        case LlamaError.notDownloaded: self = .notDownloaded
        case LlamaError.unavailable, LlamaError.loadFailed, LlamaError.decodeFailed: self = .other
        case _ where ModelFailure.isOffline(error): self = .offline
        default: self = .other
        }
        FailureReason.keep(error, as: self)
    }
}

// Why this engine's errors happened, for the app's record.

extension LlamaError: ReasonedError {
    public var reason: FailureReason {
        switch self {
        case .notDownloaded: FailureReason(.notDownloaded)
        case .noServer, .unavailable: FailureReason(.noEngine)
        case .serverDidNotStart, .loadFailed: FailureReason(.loadFailed)
        case .badDownload: FailureReason(.badDownload)
        case .decodeFailed(let status): FailureReason(.engine, number: Int(status))
        }
    }
}

extension ModelDownloadRoom: ReasonedError {
    public var reason: FailureReason { FailureReason(.noRoom) }
}

extension ProblemNote {
    /// What a failed check says: the check's own error, getting the model, or anything else.
    public init(llama error: Error, draft: String) {
        if let rewrite = error as? RewriteError {
            self.init(rewrite, draft: draft)
        } else if let session = error as? LlamaSessionError {
            // The runtime maps these before they leave it; read the same way if one slips by.
            switch session {
            case .contextFull, .contextNeedsExpansion: self.init(RewriteError.tooLong(limit: Rewriter.maxInputCharacters), draft: draft)
            case .cancelled, .stateError, .decodeFailed, .invalidArgument: self.init(ModelFailure.other)
            }
        } else if error is LlamaError || error is ModelDownloadRoom || error is ModelPlaceError || ModelFailure.isOffline(error) {
            self.init(ModelFailure(llama: error))
        } else {
            self = .unknown
        }
    }
}
