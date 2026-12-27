// The model behind the brain, whichever runs it: Gemma on MLX on the Mac (`IrisEngine`), Gemma
// and Qwen through llama.cpp in this process on Windows (`IrisLlama`). main.swift speaks only to `BrainEngine`,
// shaped like the JSON it sends the app; each adapter keeps its engine's own types to itself.
//
// The Mac's shipped brain always runs MLX. A debug build can run llama.cpp instead
// (IRIS_ENGINE=llama), to try the Windows engine on a Mac; a release build can't.

import Foundation
import IrisCore
#if canImport(IrisEngine)
import IrisEngine
#endif
#if canImport(IrisLlama)
import IrisLlama
#endif
#if canImport(IrisSpelling)
import IrisSpelling
#endif

/// A model as `hello` reports it.
struct ModelInfo {
    let id: String
    let downloadSize: String
    let downloadBytes: Int64
    /// The part of that which only comes where there's room to spare: its add-on.
    let addonBytes: Int64
    /// Which of `movedPaths` are its.
    let addonPaths: [String]
    let modelBytes: Int64
    let downloaded: Bool
    /// True while this model (or its drafter, or its add-on) is currently being written to disk.
    let busy: Bool
    /// What the app copies to move this model to another folder, and what it removes from the old
    /// one after, both as paths inside the models folder (native separators).
    let movedPaths: [String]
    let ownPaths: [String]
    /// The biggest single file it puts on a drive.
    let largestFileBytes: Int64
    /// Known files for this model (`path`, `bytes`, `sha256` when known).
    let files: [ModelFiles.KnownFile]
}

enum BrainState {
    case idle
    case downloading(model: String, fraction: Double)
    case loading(model: String)
    case ready(String)
    case failed(model: String, failure: ModelFailure)
}

protocol BrainEngine: Sendable {
    var generator: any TextGenerator { get }
    /// How Fix talks to the model in use, with the push that goes with what is really in memory. May
    /// load the model to find out; throws what that throws.
    func fixProtocol() async throws -> FixProtocol
    /// The model chosen in Settings (or the one Iris starts on).
    func chosen() async -> String
    /// Chooses the model with this id; false (and nothing happens) for an id this engine
    /// doesn't know.
    func choose(_ id: String) async -> Bool
    /// No model chosen yet: the one the app would start on.
    func chooseStarting(setUpBefore: Bool) async
    func setIdleUnload(minutes: Int) async
    func setLightMode(_ on: Bool) async
    /// The folder the models are in (nil: the usual one). Returns once nothing reads the old one.
    func setPlace(_ place: ModelPlace?) async
    /// Holds or releases the engine for a folder move (`op: "hold"`).
    func setHeld(_ on: Bool) async
    func isHeld() async -> Bool
    /// Re-reads the folder and clears `failed(.away)` if it is back (`op: "refresh"`).
    func refreshPlace() async
    /// Where the models are unless the person chose another folder.
    var usualFolder: URL { get }
    func isLightMode() async -> Bool
    /// Active inference backend for `hello`: `"mlx"`, `"vulkan"`, or `"cpu"`.
    func backendKind() async -> String
    /// Whether idle speculative next-tone prefetch is fast enough on this hardware/mode.
    func supportsFastPrefetch() async -> Bool
    /// Whether another tone may be read ahead right now.
    func readsAhead() async -> Bool
    /// Full runtime capability snapshot emitted in `hello` so UI/transport avoid hardcoded OS checks.
    func capabilities() async -> BackendCapabilities
    /// Multiplier for Rewriter's per-attempt timeouts (higher on CPU-only inference).
    var timeLimitScale: Double { get }
    func load(_ id: String?, allowDownload: Bool) async throws
    func isNotDownloaded(_ error: Error) -> Bool
    func unload() async
    /// Lets go of a model and its files (Settings' Delete).
    func delete(_ id: String) async
    func models() async -> [ModelInfo]
    var recommended: String { get }
    func observe(_ f: @escaping @Sendable (BrainState) -> Void) async
    func problem(_ error: Error, draft: String) -> ProblemNote
    /// Whether the engine has a process of its own to stop before the brain exits.
    var stopsBeforeExit: Bool { get }
    /// Whether a draft is mostly another language.
    func looksForeign(_ text: String) async -> Bool
}

extension BrainEngine {
    func readsAhead() async -> Bool { true }
}

/// Plug-and-play registry of compiled-in inference backends. Future backends (`coreml-ane`,
/// custom Metal/Vulkan) register one `(id, factory)` entry here instead of scattering `#if`
/// checks across `main.swift`.
struct BackendRegistry: Sendable {
    typealias Factory = @Sendable () -> any BrainEngine

    private struct Entry: Sendable {
        let id: String
        let factory: Factory
    }

    private var entries: [Entry] = []

    mutating func register(id: String, factory: @escaping Factory) {
        if let idx = entries.firstIndex(where: { $0.id == id }) {
            entries[idx] = Entry(id: id, factory: factory)
        } else {
            entries.append(Entry(id: id, factory: factory))
        }
    }

    var registeredIds: [String] { entries.map(\.id) }

    func activeBackend(
        requestedId: String? = ProcessInfo.processInfo.environment["IRIS_ENGINE"],
        allowOverride: Bool = {
            #if DEBUG
            true
            #else
            false
            #endif
        }()
    ) -> any BrainEngine {
        if allowOverride,
           let requestedId,
           !requestedId.isEmpty,
           let match = entries.first(where: { $0.id == requestedId }) {
            return match.factory()
        }
        guard let primary = entries.first else {
            fatalError("BackendRegistry: no inference backend registered")
        }
        return primary.factory()
    }

    static let `default`: BackendRegistry = {
        var registry = BackendRegistry()
        #if canImport(IrisEngine)
        registry.register(id: "mlx") { MLXBrainEngine() }
        #endif
        #if !canImport(IrisEngine) || (DEBUG && canImport(IrisLlama))
        registry.register(id: "llama") { LlamaBrainEngine() }
        #endif
        return registry
    }()
}

/// The engine this brain runs.
let engine: any BrainEngine = BackendRegistry.default.activeBackend()

/// The brain's `selftest` answer: llama.cpp's shim and CPU backend (and a model file's tokenizer,
/// given `modelPath`). On a brain without IrisLlama, a plain "no".
func engineSelftest(forceVariant: String?, modelPath: String?) async -> [String: Any] {
    #if canImport(IrisLlama)
    let result = await LlamaEngine.selftest(forceVariant: forceVariant, modelPath: modelPath)
    var out: [String: Any] = ["event": "selftest", "ok": result.ok, "abi": result.abi,
                              "hasLlama": result.hasLlama, "backend": result.backend]
    if let gpu = result.gpu { out["gpu"] = gpu }
    if let error = result.error { out["error"] = error }
    return out
    #else
    return ["event": "selftest", "ok": false, "abi": 0, "hasLlama": false, "backend": "",
            "error": "this brain has no llama.cpp"]
    #endif
}

/// Lock-protected boolean shared by `MLXBrainEngine` / `LlamaBrainEngine` to track configured `lightMode`.
final class LightModeBox: @unchecked Sendable {
    private let lock = NSLock()
    private var value: Bool

    init(_ initial: Bool) { self.value = initial }

    func get() -> Bool { lock.withLock { value } }
    func set(_ newValue: Bool) { lock.withLock { value = newValue } }
}

// MARK: - The Mac: Gemma on MLX

#if canImport(IrisEngine)
struct MLXBrainEngine: BrainEngine {
    private let lightModeBox = LightModeBox(LlamaBudget.recommendedLightMode(memoryGB: ModelChoice.macMemoryGB))

    var generator: any TextGenerator { Engine.shared }

    func fixProtocol() async throws -> FixProtocol { try await Engine.shared.fixProtocol() }

    func chosen() async -> String { await Engine.shared.preferredChoice.rawValue }

    func choose(_ id: String) async -> Bool {
        guard let choice = ModelChoice(rawValue: id) else { return false }
        await Engine.shared.setPreferred(choice)
        return true
    }

    func chooseStarting(setUpBefore: Bool) async {
        await Engine.shared.setPreferred(ModelChoice.starting(setUpBefore: setUpBefore, onDisk: \.isDownloaded, memoryGB: ModelChoice.macMemoryGB))
    }

    func setIdleUnload(minutes: Int) async { await Engine.shared.setIdleUnload(minutes: minutes) }

    func setPlace(_ place: ModelPlace?) async { await Engine.shared.setPlace(place) }

    func setHeld(_ on: Bool) async { await Engine.shared.setHeld(on) }

    func isHeld() async -> Bool { await Engine.shared.isHeld }

    func refreshPlace() async { await Engine.shared.refreshPlace() }

    var usualFolder: URL { ModelChoice.usualHubDirectory }

    func setLightMode(_ on: Bool) async {
        lightModeBox.set(on)
        await Engine.shared.setLightMode(on)
    }

    func isLightMode() async -> Bool { lightModeBox.get() }

    func backendKind() async -> String { "mlx" }

    func supportsFastPrefetch() async -> Bool { !lightModeBox.get() }

    func readsAhead() async -> Bool { await Engine.shared.readsAhead }

    func capabilities() async -> BackendCapabilities {
        let light = lightModeBox.get()
        return BackendCapabilities(
            backendId: "mlx",
            supportsFastPrefetch: !light,
            recommendedPartialIntervalMs: 16,
            recommendedPrewarmSlots: light ? 1 : 6,
            timeLimitScale: timeLimitScale,
            supportsSelftest: false
        )
    }

    var timeLimitScale: Double { 1.0 }

    func load(_ id: String?, allowDownload: Bool) async throws {
        let preferred = await Engine.shared.preferredChoice
        let choice = id.flatMap(ModelChoice.init(rawValue:)) ?? preferred
        do {
            try await Engine.shared.load(choice, allowDownload: allowDownload)
        } catch EngineError.notDownloaded {
            await Engine.shared.reportNotDownloaded(for: choice)
            throw EngineError.notDownloaded
        }
    }

    func isNotDownloaded(_ error: Error) -> Bool {
        if case EngineError.notDownloaded = error { return true }
        return false
    }

    func unload() async { await Engine.shared.unloadAndWait() }

    // `ModelDialogs.delete`: the chosen model is let go of first, then its folders (models--,
    // .metadata, and .locks for the model, its drafter and its add-on) are removed.
    func delete(_ id: String) async {
        guard !(await Engine.shared.isHeld) else { return }
        guard let choice = ModelChoice(rawValue: id) else { return }
        if await Engine.shared.preferredChoice == choice {
            await Engine.shared.unloadAndWait()
        } else {
            await Engine.shared.clearFailure(for: choice)
            await Engine.shared.doneWriting(for: choice)
        }
        let hub = ModelPlace.chosen?.folder ?? ModelChoice.usualHubDirectory
        for rel in choice.ownPaths {
            let target = hub.appendingPathComponent(rel)
            do { try FileManager.default.removeItem(at: target) } catch CocoaError.fileNoSuchFile {
            } catch { log("delete: couldn't remove \(target.path): \(error)") }
        }
        ModelFiles.invalidateCache()
    }

    func models() async -> [ModelInfo] {
        let downloading = await Engine.shared.isDownloadingChoice
        let busy = await Engine.shared.busyChoices
        return ModelChoice.offered.map {
            ModelInfo(id: $0.rawValue, downloadSize: $0.downloadSize, downloadBytes: $0.totalDownloadBytes,
                      addonBytes: $0.totalDownloadBytes - $0.downloadBytes,
                      addonPaths: $0.addonPaths.map { ModelPlace.nativeRelativePath($0) },
                      modelBytes: $0.modelBytes, downloaded: downloading != $0 && $0.isDownloaded,
                      busy: busy.contains($0),
                      movedPaths: $0.movedPaths.map { ModelPlace.nativeRelativePath($0) },
                      ownPaths: $0.ownPaths.map { ModelPlace.nativeRelativePath($0) },
                      largestFileBytes: $0.largestFileBytes,
                      files: $0.knownFiles)
        }
    }

    var recommended: String { ModelChoice.recommended.rawValue }

    func observe(_ f: @escaping @Sendable (BrainState) -> Void) async {
        await Engine.shared.observeWithModel { state, choice in
            let modelID = choice?.rawValue ?? ""
            switch state {
            case .idle: f(.idle)
            case .downloading(let x): f(.downloading(model: modelID, fraction: x))
            case .loading: f(.loading(model: modelID))
            case .ready(let m): f(.ready(m.rawValue))
            case .failed(let failure): f(.failed(model: modelID, failure: failure))
            }
        }
    }

    func problem(_ error: Error, draft: String) -> ProblemNote { ProblemNote(error, draft: draft) }

    var stopsBeforeExit: Bool { false }

    func looksForeign(_ text: String) async -> Bool { LanguageCheck.looksNonEnglish(text) }
}
#endif

// MARK: - Windows: llama.cpp in this process

#if !canImport(IrisEngine) || (DEBUG && canImport(IrisLlama))
struct LlamaBrainEngine: BrainEngine {
    private let lightModeBox = LightModeBox(LlamaBudget.recommendedLightMode(memoryGB: LlamaModel.memoryGB))

    var generator: any TextGenerator { LlamaGenerator() }

    func fixProtocol() async throws -> FixProtocol { try await LlamaEngine.shared.fixProtocol() }

    func chosen() async -> String { await LlamaEngine.shared.preferredModel.rawValue }

    func choose(_ id: String) async -> Bool {
        guard let m = LlamaModel(rawValue: id) else { return false }
        await LlamaEngine.shared.setPreferred(m)
        return true
    }

    func chooseStarting(setUpBefore: Bool) async {
        await LlamaEngine.shared.setPreferred(LlamaModel.starting(onDisk: \.isDownloaded))
    }

    func setIdleUnload(minutes: Int) async { await LlamaEngine.shared.setIdleUnload(minutes: minutes) }

    func setPlace(_ place: ModelPlace?) async { await LlamaEngine.shared.setPlace(place) }

    func setHeld(_ on: Bool) async { await LlamaEngine.shared.setHeld(on) }

    func isHeld() async -> Bool { await LlamaEngine.shared.isHeld }

    func refreshPlace() async { await LlamaEngine.shared.refreshPlace() }

    var usualFolder: URL { LlamaEngine.modelsDirectory }

    func setLightMode(_ on: Bool) async {
        lightModeBox.set(on)
        await LlamaEngine.shared.setLightMode(on)
    }

    func isLightMode() async -> Bool { lightModeBox.get() }

    func backendKind() async -> String { await LlamaEngine.shared.backendKind }

    func supportsFastPrefetch() async -> Bool { await LlamaEngine.shared.supportsFastPrefetch }

    func capabilities() async -> BackendCapabilities {
        await LlamaEngine.shared.capabilities
    }

    var timeLimitScale: Double { 2.0 }

    func load(_ id: String?, allowDownload: Bool) async throws {
        let preferred = await LlamaEngine.shared.preferredModel
        try await LlamaEngine.shared.load(id.flatMap(LlamaModel.init(rawValue:)) ?? preferred, allowDownload: allowDownload)
    }

    func isNotDownloaded(_ error: Error) -> Bool { (error as? LlamaError) == .notDownloaded }

    func unload() async { await LlamaEngine.shared.unload() }

    func delete(_ id: String) async {
        if let m = LlamaModel(rawValue: id) { await LlamaEngine.shared.delete(m) }
    }

    func models() async -> [ModelInfo] {
        let downloading = await LlamaEngine.shared.isDownloadingModel
        let busy = await LlamaEngine.shared.busyModels
        return LlamaModel.allCases.map {
            // The model's one GGUF file is what download progress `fraction` scales against (whereas
            // `LlamaModel.modelBytes` is llama-server's RAM working set); an add-on follows it.
            ModelInfo(id: $0.rawValue, downloadSize: $0.downloadSize, downloadBytes: $0.totalDownloadBytes,
                      addonBytes: $0.totalDownloadBytes - $0.downloadBytes,
                      addonPaths: $0.addonPaths.map { ModelPlace.nativeRelativePath($0) },
                      modelBytes: $0.downloadBytes, downloaded: downloading != $0 && $0.isDownloaded,
                      busy: busy.contains($0),
                      movedPaths: $0.movedPaths.map { ModelPlace.nativeRelativePath($0) },
                      ownPaths: $0.ownPaths.map { ModelPlace.nativeRelativePath($0) },
                      largestFileBytes: $0.downloadBytes,
                      files: $0.knownFiles)
        }
    }

    var recommended: String { LlamaModel.recommended.rawValue }

    func observe(_ f: @escaping @Sendable (BrainState) -> Void) async {
        await LlamaEngine.shared.observeWithModel { state, model in
            let modelID = model?.rawValue ?? ""
            switch state {
            case .idle: f(.idle)
            case .downloading(let x): f(.downloading(model: modelID, fraction: x))
            case .loading: f(.loading(model: modelID))
            case .ready(let m): f(.ready(m.rawValue))
            case .failed(let failure): f(.failed(model: modelID, failure: failure))
            }
        }
    }

    func problem(_ error: Error, draft: String) -> ProblemNote { ProblemNote(llama: error, draft: draft) }

    // The model is freed on its own thread before the brain exits (main.swift, at most 2 s), so
    // no decode is in flight when the process ends.
    var stopsBeforeExit: Bool { true }

    // Windows' own language check comes with the app's request; without IrisSpelling, treat as English.
    func looksForeign(_ text: String) async -> Bool {
        #if canImport(IrisSpelling)
        LanguageCheck.looksNonEnglish(text)
        #else
        false
        #endif
    }
}
#endif
