import Foundation
import IrisCore
import HuggingFace
import MLX
import MLXLLM
import MLXLMCommon
import MLXVLM
import Tokenizers
import os

/// The models Iris can use. `best`, `fast` and `tiny` are Iris's current trained models,
/// published on Hugging Face. `lighter` is Iris's earlier trained Gemma 4 E2B; people who already
/// downloaded it keep it until they switch, and new Macs are only offered the current three (`offered`).
public enum ModelChoice: String, CaseIterable, Codable, Sendable, Identifiable {
    case best
    case fast
    case tiny
    case lighter

    public var id: String { rawValue }

    /// The current models offered to every Mac; earlier ones stay listed only while on disk.
    public var isOffered: Bool { self == .best || self == .fast || self == .tiny }

    /// Fix wire protocol: `.hybridEdit` for v0.8.0 `Best`, `Fast`, and `Tiny`; `.plain` for earlier `Lighter`.
    public var fixProtocol: FixProtocol {
        switch self {
        case .best: .hybridEdit(.gemma4Best)
        case .fast: .hybridEdit(.qwen35Fast)
        case .tiny: .hybridEdit(.qwen35Tiny)
        case .lighter: .plain
        }
    }

    /// Gemma 4 models load through `VLMModelFactory` (for `Gemma4` text-only + MTP drafter hooks);
    /// Qwen 3.5 models load through `LLMModelFactory` (text-only, stripped vision).
    var usesVLMFactory: Bool {
        self == .best || self == .lighter
    }

    /// The weights, and how to read their chat template. Every shipped model and drafter is
    /// pinned to the commit that was tested, so a later upload can't change them under anyone.
    public var configuration: ModelConfiguration {
        switch self {
        case .best: ModelConfiguration(id: "ImAXISOG/iris-gemma-4-e4b-it-mlx",
                                       revision: "1eb41a1f836963e8720f3891ae6ccbf579d4b19b", extraEOSTokens: ["<turn|>"])
        case .fast: ModelConfiguration(id: "ImAXISOG/iris-qwen-3.5-2b-mlx",
                                       revision: "ccfad542ea1a3596d8170198240f807c9e835610", extraEOSTokens: ["<|im_end|>"])
        case .tiny: ModelConfiguration(id: "ImAXISOG/iris-qwen-3.5-0.8b-mlx",
                                       revision: "e3e0106d2a79f1725643f2fb5e968e74951f8d76", extraEOSTokens: ["<|im_end|>"])
        case .lighter: ModelConfiguration(id: "ImAXISOG/iris-gemma-4-e2b-it-mlx",
                                          revision: "b0a6390530ea4580ef7607967d1134e1b2ada58e", extraEOSTokens: ["<turn|>"])
        }
    }

    /// Google's MTP drafter trained for Gemma 4 weights (see `Engine.drafter`). Qwen 3.5 models
    /// decode fast natively without a separate drafter.
    var drafter: ModelConfiguration? {
        switch self {
        case .best: ModelConfiguration(id: "mlx-community/gemma-4-E4B-it-assistant-bf16",
                                       revision: "844e008e06ef5562bdb89428d851d0634d119dcd")
        case .lighter: ModelConfiguration(id: "mlx-community/gemma-4-E2B-it-qat-assistant-bf16",
                                          revision: "52e23b80eba4a664562ccd71ddc47984aee294fe")
        case .fast, .tiny: nil
        }
    }

    /// The small file trained to go with this model's weights, if Iris has one (`FixAddon`): fetched in
    /// the background once the model is ready, as the drafter is, and added when it next loads.
    var addonFile: AddonFile? {
        switch self {
        case .fast: AddonFile(repo: "ImAXISOG/iris-qwen-3.5-2b-fix-mlx", revision: "35d91ab69756c33bc4fbc97921cdb474160f6744",
                              name: "iris-qwen-3.5-2b-fix-v1.safetensors", bytes: 167_698_280,
                              sha256: "9b4175a9777af935951ac7cb77ab1041b2760b22e133aae543fe1c604c296cc1",
                              fits: "ccfad542ea1a3596d8170198240f807c9e835610")
        case .tiny: AddonFile(repo: "ImAXISOG/iris-qwen-3.5-0.8b-fix-mlx", revision: "d867a8d17e27e1b5378e7150d02f8e2dbb7437e2",
                              name: "iris-qwen-3.5-0.8b-fix-v1.safetensors", bytes: 57_867_312,
                              sha256: "25064da37a3ba08940c648dfdb7568c9fccc2b58a3779d72ea7bf7a1cb671ae1",
                              fits: "e3e0106d2a79f1725643f2fb5e968e74951f8d76")
        case .best, .lighter: nil
        }
    }

    /// The same, once it's public: until then there's nothing to fetch, move or delete.
    private var publicAddon: (repo: String, revision: String, file: AddonFile)? {
        addonFile.flatMap { made in made.revision.map { (made.repo, $0, made) } }
    }

    /// Where its add-on is, or goes.
    var addonURL: URL? {
        publicAddon.map {
            Self.cacheDirectory(for: $0.repo).appendingPathComponent("snapshots/\($0.revision)/\($0.file.name)")
        }
    }

    /// Its add-on, whole and made for this very commit of the model; nil without one here. Never waited
    /// for: Iris works without it, as it did before there was one.
    var addon: LocalAddon? {
        guard let made = addonFile, made.fits == pinnedRevision, let rule = FixAddon.made(for: rawValue),
              let file = addonURL, made.isWhole(at: file) else { return nil }
        return LocalAddon(made: made, file: file, rule: rule)
    }

    /// What Iris notes about an add-on's file is kept with what else it knows of a model's files.
    static func note(_ what: String, of made: AddonFile) -> String {
        ".metadata/\(cacheFolderName(for: made.repo))/\(made.sha256.prefix(8)).\(what)"
    }
    static func trial(of made: AddonFile) -> AddonTrial {
        AddonTrial(note: hubDirectory.appendingPathComponent(note("load", of: made)))
    }

    /// Bytes of the model itself, for the free-space check (Gemma's drafter follows in the
    /// background once the model is ready).
    public var modelBytes: Int64 {
        switch self {
        case .best: 4_570_000_000
        case .fast: 1_080_000_000
        case .tiny: 444_000_000
        case .lighter: 3_770_000_000
        }
    }
    private static let drafterBytes: Int64 = 200_000_000

    /// What it needs room for: the model and its drafter (if any). Not its add-on, which only comes
    /// where there's room to spare, so that it never stands in the way of the model.
    public var downloadBytes: Int64 { modelBytes + (drafter == nil ? 0 : Self.drafterBytes) }

    /// Everything it puts on disk, its add-on too: what the download button promises, and what Delete
    /// frees.
    public var totalDownloadBytes: Int64 { downloadBytes + (publicAddon?.file.bytes ?? 0) }

    /// `totalDownloadBytes` as people read it: ("4.8", "GB") or ("444", "MB").
    public var downloadFigure: (value: String, unit: String) {
        if totalDownloadBytes < 1_000_000_000 {
            return (String(format: "%.0f", Double(totalDownloadBytes) / 1e6), "MB")
        }
        return (String(format: "%.1f", Double(totalDownloadBytes) / 1e9), "GB")
    }
    /// "4.8 GB" or "444 MB".
    public var downloadSize: String { "\(downloadFigure.value) \(downloadFigure.unit)" }

    /// The best model wants a Mac with at least this much memory, alongside everything else.
    public static let roomyMemoryGB = 16

    /// This Mac's memory in whole gigabytes, as Apple sells it (8, 16, 24...).
    public static var macMemoryGB: Int { Int((Double(ProcessInfo.processInfo.physicalMemory) / 1_073_741_824).rounded()) }

    /// The model that suits a Mac with this much memory.
    public static func recommended(memoryGB: Int) -> ModelChoice { memoryGB >= roomyMemoryGB ? .best : .fast }

    /// The model that suits this Mac.
    public static var recommended: ModelChoice { recommended(memoryGB: macMemoryGB) }

    /// What Settings and setup list: Iris's current models, and an earlier model only while it's
    /// on this Mac (someone who used Iris before), so it can still be used or deleted.
    public static func offered(onDisk: (ModelChoice) -> Bool) -> [ModelChoice] {
        allCases.filter { $0.isOffered || onDisk($0) }
    }
    public static var offered: [ModelChoice] { offered(onDisk: \.isDownloaded) }

    /// The model to use when none was ever chosen. Someone who set Iris up before keeps the
    /// earlier trained model already on disk until they choose another; everyone else starts on
    /// the one that suits this Mac.
    public static func starting(setUpBefore: Bool, onDisk: (ModelChoice) -> Bool, memoryGB: Int) -> ModelChoice {
        let rec = recommended(memoryGB: memoryGB)
        if setUpBefore {
            if onDisk(rec) { return rec }
            if onDisk(.lighter) { return .lighter }
        }
        return rec
    }

    /// Where the Hugging Face client keeps these weights.
    public var cacheDirectory: URL { Self.cacheDirectory(for: configuration.name) }

    /// Every folder deleting this model frees: the model, and its drafter and add-on if it has them.
    public var cacheDirectories: [URL] {
        [cacheDirectory] + [drafter?.name, publicAddon?.repo].compactMap { $0 }.map(Self.cacheDirectory(for:))
    }

    /// The folder the models are in: the one the person chose, else Hugging Face's own cache.
    /// Laid out the same way either way, so the same checks and loads read both.
    static var hubDirectory: URL { ModelPlace.chosen?.folder ?? usualHubDirectory }
    public static var usualHubDirectory: URL { HubCache.default.cacheDirectory }

    static func cacheFolderName(for repoID: String) -> String {
        "models--" + repoID.replacingOccurrences(of: "/", with: "--")
    }

    static func cacheDirectory(for repoID: String) -> URL {
        hubDirectory.appendingPathComponent(cacheFolderName(for: repoID))
    }

    private var repositories: [(name: String, revision: String)] {
        [configuration, drafter].compactMap { $0 }.compactMap {
            guard case .id(_, let revision) = $0.id else { return nil }
            return ($0.name, revision)
        }
    }

    /// Those, and its add-on's: everything Iris keeps for this model.
    private var allRepositories: [(name: String, revision: String)] {
        repositories + (publicAddon.map { [($0.repo, $0.revision)] } ?? [])
    }

    /// What moving this model to another folder takes along, as paths inside the models folder:
    /// the pinned snapshot of the model, its drafter and its add-on, and the lists of what's in them.
    public var movedPaths: [String] { repositories.flatMap(Self.movedPaths(of:)) + addonPaths }

    /// Which of those are its add-on's: also the note of how loading it went, so that one Iris has given
    /// up isn't tried anew in the other folder.
    public var addonPaths: [String] {
        publicAddon.map { Self.movedPaths(of: ($0.repo, $0.revision)) + [Self.note("load", of: $0.file)] } ?? []
    }

    private static func movedPaths(of repo: (name: String, revision: String)) -> [String] {
        let folder = cacheFolderName(for: repo.name)
        return ["\(folder)/snapshots/\(repo.revision)", ".metadata/\(folder)/\(repo.revision).json"]
    }

    /// What the model leaves behind once it has moved: everything Iris or Hugging Face's client
    /// keeps for it.
    public var ownPaths: [String] {
        allRepositories.flatMap { repo in
            let folder = Self.cacheFolderName(for: repo.name)
            return [folder, ".metadata/\(folder)", ".locks/\(folder)"]
        }
    }

    /// The biggest single file it puts on a drive (the weights), for drives that can't hold one
    /// that big.
    public var largestFileBytes: Int64 { modelBytes }

    /// Files known for this model (and its drafter, if any), relative to `hubDirectory` with native
    /// separators, for `hello.models[].files`: what has to be right for it to move. Its add-on isn't
    /// among them, so a damaged one never keeps a good model where it is (`LocalAddon.isRight`).
    public var knownFiles: [ModelFiles.KnownFile] {
        let hub = Self.hubDirectory
        return repositories.flatMap { repo in
            ModelFiles.knownFiles(in: hub, repoFolderName: Self.cacheFolderName(for: repo.name), revision: repo.revision)
        }
    }

    /// Bytes already on disk under `root` for this model's pinned snapshot(s) (completed files, and
    /// what there is of ones that broke off), subtracted from the free-space check when resuming.
    public func downloadedBytesOnDisk(in root: URL) -> Int64 {
        let fm = FileManager.default
        var total: Int64 = 0
        for repo in repositories {
            if let known = ModelFiles.onDisk(
                in: root, repoFolderName: Self.cacheFolderName(for: repo.name), revision: repo.revision) {
                total += known.have
                continue
            }
            let snapshot = root
                .appendingPathComponent(Self.cacheFolderName(for: repo.name))
                .appendingPathComponent("snapshots")
                .appendingPathComponent(repo.revision)
            guard let enumerator = fm.enumerator(at: snapshot, includingPropertiesForKeys: [.isRegularFileKey, .fileSizeKey]) else {
                continue
            }
            for case let url as URL in enumerator {
                if let vals = try? url.resourceValues(forKeys: [.isRegularFileKey, .fileSizeKey]),
                   vals.isRegularFile == true, let sz = vals.fileSize, sz > 0
                {
                    total += Int64(sz)
                }
            }
        }
        return total
    }

    /// Pinned Hugging Face commit SHA for this model choice.
    var pinnedRevision: String? {
        if case .id(_, let revision) = configuration.id { return revision }
        return nil
    }

    /// True once every weight file for the pinned commit is on disk. A download that stopped
    /// part way, or an older superseded snapshot, doesn't count (see `ModelFiles`).
    public var isDownloaded: Bool { ModelFiles.complete(in: cacheDirectory, revision: pinnedRevision) }

    /// Where Iris's Gemma 4 trained models keep their weights once downloaded: the pinned
    /// commit's `model.safetensors`. Loaded text-only from it (`Gemma4TextOnly`): the per-layer
    /// word table is read from this file row by row and the picture encoder left out, about 1.6
    /// to 1.9 GB less memory with the same answers. Nil for Qwen 3.5.
    var wordTableFile: URL? {
        guard (self == .best || self == .lighter), case .id(_, let revision) = configuration.id else { return nil }
        return cacheDirectory.appendingPathComponent("snapshots/\(revision)/model.safetensors")
    }

    /// MLX's buffer cache while this model is loaded: 128 MB gives the same answers with
    /// 0.2 to 0.4 GB less memory.
    var cacheLimitBytes: Int { 128 * 1024 * 1024 }
}

/// A model's add-on on this Mac, whole.
struct LocalAddon: Sendable {
    let made: AddonFile
    let file: URL
    let rule: FixAddon

    /// Whether it's the very file Iris was tested with: read through once, then only when it has
    /// changed. Another one goes, and is fetched once more. One that can't be read isn't used this time.
    func isRight() async -> Bool {
        let hub = ModelChoice.hubDirectory
        let right: Bool
        do { right = try made.isRight(at: file, note: hub.appendingPathComponent(ModelChoice.note("right", of: made))) } catch {
            HelperNews.addon(.refused, model: rule.model, why: error)
            return false
        }
        if !right {
            HelperNews.addon(.damaged, model: rule.model)
            ModelChoice.trial(of: made).refuse()
            let folder = ModelChoice.cacheFolderName(for: made.repo)
            for path in [folder, ".metadata/\(folder)/\(made.revision ?? "").json"] {
                try? FileManager.default.removeItem(at: hub.appendingPathComponent(path)) // dropped: `refuse` counts it either way
            }
        }
        return right
    }
}

public enum EngineState: Equatable, Sendable {
    case idle
    case downloading(Double)
    case loading
    case ready(ModelChoice)
    /// Getting the model failed, and why, in the reader's terms.
    case failed(ModelFailure)

    /// Why the last load failed, while the state says it did.
    public var failure: ModelFailure? {
        if case .failed(let failure) = self { return failure }
        return nil
    }

    /// A model is in memory, whichever one.
    public var isReady: Bool {
        if case .ready = self { return true }
        return false
    }
}

public enum EngineError: Error, LocalizedError, Equatable {
    case notEnoughDisk(needed: String, free: String)
    /// Asked to load a model that isn't on this Mac by something that mustn't download it
    /// (a check, a prewarm). Only setup and Settings download, and only when asked to.
    case notDownloaded

    /// The same sentence the screens show for it.
    public var errorDescription: String? { ModelFailure(self).sentence }
}

extension ModelFailure {
    /// What went wrong getting the model, sorted by what the reader can do about it.
    public init(_ error: Error) {
        switch error {
        case EngineError.notEnoughDisk(let needed, let free): self = .noRoom(needed: needed, free: free)
        case EngineError.notDownloaded: self = .notDownloaded
        case let place as ModelPlaceError: self.init(place)
        case _ where ModelFailure.isOffline(error): self = .offline
        default: self = .other
        }
        FailureReason.keep(error, as: self)
    }
}

extension ProblemNote {
    /// What a failed check says, wherever it says it: a check's own error, getting the model,
    /// or anything else, never in the system's words.
    public init(_ error: Error, draft: String) {
        if let rewrite = error as? RewriteError {
            self.init(rewrite, draft: draft)
        } else if error is EngineError || error is ModelPlaceError || ModelFailure.isOffline(error) {
            self.init(ModelFailure(error))
        } else {
            self = .unknown
        }
    }
}

/// Timing for one generation, for the eval tool and logs.
public struct GenerationStats: Sendable, Equatable {
    public var promptTokens = 0
    /// Prompt tokens served from the prefix cache instead of being prefilled again.
    public var reusedTokens = 0
    public var generatedTokens = 0
    public var usedDrafter = false
    public var proposedDraftTokens = 0
    public var acceptedDraftTokens = 0
    public var passthroughReason: String?
    public var prefillMs = 0
    public var firstTokenMs = 0
    public var totalMs = 0
    public var prefixHit: Bool { reusedTokens > 0 }
    public init() {}
}

/// Holds the single model in memory and streams generations.
///
/// Lifecycle (modeled on what FluidVoice does, plus the pieces it leaves out):
/// - **Load once, share it.** Concurrent callers await the same load task. Each load is
///   stamped with a generation ID so a late result from a replaced load is ignored.
/// - **Prewarm early.** The app calls `prewarm` the moment the shortcut is pressed, before
///   text capture finishes, so loading and the fixed-prompt prefill overlap with capture.
/// - **Reuse the fixed prompt.** Each mode's system prompt and examples are prefilled once
///   into a KV cache; requests copy it and only prefill the user's text.
/// - **Unload when idle, never mid-request.** An activity counter holds the model while any
///   request runs; the idle timer starts only when the count reaches zero and re-checks
///   before unloading.
/// - **Give memory back under pressure.** A memory-pressure warning drops the prompt caches;
///   a critical event unloads the model if nothing is running.
public actor Engine: TextGenerator {
    public static let shared = Engine()
    private static let log = Logger(subsystem: "local.iris.app", category: "engine")

    // Residency
    /// What's in memory: nothing, a load under way (stamped so a late result from a replaced
    /// load is ignored), or a loaded model. One value, so a model can't be both.
    private enum Residency {
        case empty
        case loading(ModelChoice, Task<ModelContainer, Error>, id: UUID, allowsDownload: Bool)
        case loaded(ModelChoice, ModelContainer, id: UUID)
    }
    private var residency = Residency.empty

    private var isLoaded: Bool {
        if case .loaded = residency { return true }
        return false
    }

    /// Whether the loaded model is the one stamped `id`.
    private func isLoaded(id: UUID) -> Bool {
        if case .loaded(_, _, let current) = residency { return current == id }
        return false
    }

    /// Whether the load stamped `id` is still the one under way.
    private func isCurrentLoad(_ id: UUID) -> Bool {
        if case .loading(_, _, let current, _) = residency { return current == id }
        return false
    }

    /// The model currently downloading, if any (never reported as complete on disk until finished).
    public var isDownloadingChoice: ModelChoice? {
        guard case .loading(let choice, _, _, let allowsDownload) = residency,
              allowsDownload, case .downloading = state
        else { return nil }
        return choice
    }

    /// Transitions `.downloading` -> `.loading` once weights are on disk and shader warmup starts.
    private func markLoadingIfCurrent(_ id: UUID) {
        if case .loading(let choice, _, let current, _) = residency, current == id {
            setState(.loading, for: choice)
        }
    }

    /// Only pre-warm inside `load()` when no user check is already waiting on this cold load.
    private func shouldWarmDuringLoad(_ id: UUID) -> Bool {
        isCurrentLoad(id) && activeGenerations == 0
    }

    /// Whether `container` is the model loaded now. When it isn't (unloaded, or switched for
    /// another while an operation held it), letting go of it frees its weights, and MLX's buffer
    /// cache should be emptied after.
    private func isResident(_ container: ModelContainer?) -> Bool {
        guard let container, case .loaded(_, let live, _) = residency else { return false }
        return live === container
    }

    // Activity and idle unload
    private(set) var activeRequests = 0
    private(set) var activeGenerations = 0
    private var lastActivity = Date()
    private var idleTask: Task<Void, Never>?
    public var idleUnloadAfter: Duration = .seconds(30 * 60)

    // Generation
    private let gate = AsyncGate()
    /// Counts unloads, read from inside a generation (off the actor): one running when the model
    /// it uses is unloaded or switched stops at its next token instead of finishing on a model
    /// that's gone, which kept both models in memory until it ended.
    private let unloads = UnloadCount()
    let prefixes = PrefixStore(capacity: LlamaBudget.recommendedLightMode(memoryGB: ModelChoice.macMemoryGB) ? 6 : 12)
    /// Lean memory mode ("Go easy on this Mac"): smaller MLX buffer cache and fewer cached tone prompts.
    private var lightMode = LlamaBudget.recommendedLightMode(memoryGB: ModelChoice.macMemoryGB)
    /// Guarded Metal wired-memory reservation for active model weights on >=16 GB Macs (`!lightMode`).
    private var wiredTicket: WiredMemoryTicket?
    /// How the last request went, for local tools that measure the pipeline.
    private(set) var lastStats: GenerationStats?

    // State fan-out
    private var stateModelObservers: [UUID: @Sendable (EngineState, ModelChoice?) -> Void] = [:]
    public private(set) var state: EngineState = .idle
    /// The model `state` describes (explicitly scoped so a failure, load, or download never
    /// bleeds onto another model after switching).
    public private(set) var stateChoice: ModelChoice?

    private func setState(_ newState: EngineState, for choice: ModelChoice?) {
        state = newState
        stateChoice = choice
        for observer in stateModelObservers.values { observer(newState, choice) }
    }

    /// Off makes every request prefill its whole prompt. Always on in the app.
    var prefixCacheEnabled = true

    /// Google's MTP drafter for the loaded Gemma, once it's ready: a ~190 MB model that
    /// proposes a few tokens at a time, which Gemma checks in one pass. The answers are the
    /// same; they're written about twice as fast. Nil until loaded, or if it couldn't load
    /// (first use offline), and then requests decode the usual way.
    private var drafter: (any MTPDrafterModel)?
    /// The drafter load under way, stamped with the model load it belongs to.
    var drafterTask: Task<Void, Never>?
    private var drafterLoad: UUID?
    /// The model whose drafter is currently being downloaded to disk (`hello.models[].busy`).
    private var downloadingDrafterChoice: ModelChoice?
    /// What the model in memory (or on its way there) was given with its add-on, stamped with the load it
    /// belongs to. Nil without one.
    private var loadedAddon: (load: UUID, rule: FixAddon)?
    private struct AddonFetch {
        let id: UUID
        let choice: ModelChoice
        let task: Task<Void, Never>
    }
    /// The add-on being fetched behind the model in use.
    private var addonFetch: AddonFetch?
    /// Fetches told to stop, for as long as they may still write.
    private var endingAddonFetches: [AddonFetch] = []
    /// Background deferred shader warmup task, awaited on `unloadAndWait()`.
    private var warmupTask: Task<Void, Never>?
    /// How far the download under way has come, as shown.
    private var downloadBar = DownloadBar()
    /// Hold flag (`op: "hold"`): refuses loads, checks, prewarms, and deletes while moving models.
    public private(set) var isHeld: Bool = false
    /// True while `setPlace` is draining the previous folder so concurrent loads can't slip in.
    private var switchingPlace: Bool = false
    /// Models currently writing files to disk (the model's own download, or its drafter's or add-on's
    /// behind it).
    public var busyChoices: Set<ModelChoice> {
        var out: Set<ModelChoice> = []
        if let main = isDownloadingChoice { out.insert(main) }
        if let dr = downloadingDrafterChoice { out.insert(dr) }
        if let fetch = addonFetch { out.insert(fetch.choice) }
        out.formUnion(endingAddonFetches.map(\.choice))
        return out
    }
    /// Which load ID completed full speculative + lookup shader warmup, and whether warmup was
    /// deferred because a user check was already running when the model/drafter finished loading.
    private var shadersWarmedLoad: UUID?
    private var needsShaderWarmup = false
    /// Switch for speculative decoding with the drafter. Off loads Gemma as before.
    var speculativeDecoding = true

    /// The drafter trained for these weights: a shipped model's, or none for others.
    static func drafterConfiguration(for modelID: String) -> ModelConfiguration? {
        ModelChoice.allCases.first { $0.configuration.name == modelID }?.drafter
    }

    /// The model the app wants to use. Set from settings; requests load it on demand.
    public var preferredChoice: ModelChoice = .recommended

    /// Other weights to load in place of the shipped ones, for local tools that compare
    /// models through the same pipeline. Always nil in the app.
    var configurationOverride: ModelConfiguration?

    /// For tests: a model that needs no files or graphics chip, and a pause before whoever asked for
    /// a load goes on, so a check waiting for the same load is sure to wake first. Always nil in the app.
    struct StandIns {
        var model: @Sendable (ModelChoice) async throws -> ModelContainer
        var beforeCallerGoesOn: @Sendable () async -> Void = {}
    }
    var standIns: StandIns?

    private let pressureSource: DispatchSourceMemoryPressure
    /// The Mac's word on its memory, kept while the model is in use.
    private var pressure = MemoryPressure()
    private var pressureTask: Task<Void, Never>?

    public init() {
        pressureSource = DispatchSource.makeMemoryPressureSource(eventMask: [.normal, .warning, .critical], queue: .global(qos: .utility))
        pressureSource.setEventHandler { [weak self, source = pressureSource] in
            let event = source.data
            Task { await self?.handleMemoryPressure(event) }
        }
        pressureSource.activate()
    }

    // MARK: State

    @discardableResult
    public func observe(_ observer: @escaping @Sendable (EngineState) -> Void) -> UUID {
        observeWithModel { state, _ in observer(state) }
    }

    @discardableResult
    public func observeWithModel(_ observer: @escaping @Sendable (EngineState, ModelChoice?) -> Void) -> UUID {
        let id = UUID()
        stateModelObservers[id] = observer
        observer(state, stateChoice)
        return id
    }

    /// Clears a lingering failure that belonged to `choice` (e.g. after deleting it from disk).
    public func clearFailure(for choice: ModelChoice) {
        if case .failed = state, stateChoice == nil || stateChoice == choice {
            setState(.idle, for: nil)
        }
    }

    /// Records a `.notDownloaded` failure through `Engine.state` itself when an explicit `load`
    /// request finds `choice` missing on disk, keeping observers and `Engine.state` in sync.
    public func reportNotDownloaded(for choice: ModelChoice) {
        guard case .empty = residency, preferredChoice == choice else { return }
        setState(.failed(.notDownloaded), for: choice)
    }

    /// Holds or releases the engine for a folder move. Turning hold on cancels loads, downloads
    /// (including the drafter's), and warmup, unloads the model, and waits until no file in the
    /// model folder is open and every curl process has exited.
    public func setHeld(_ on: Bool) async {
        if on {
            isHeld = true
            await unloadAndWait()
        } else {
            isHeld = false
        }
    }

    /// The folder the models are in from now on (nil: the usual one). Another folder lets go of
    /// the model and waits until nothing still reads or writes the old one BEFORE switching the
    /// folder; clears `failed(.away)` even when the path is unchanged; and ends any hold.
    public func setPlace(_ place: ModelPlace?) async {
        let sameFolder = place?.folder.standardizedFileURL == ModelPlace.chosen?.folder.standardizedFileURL
        if !sameFolder {
            switchingPlace = true
            await unloadAndWait()
            ModelPlace.chosen = place
            switchingPlace = false
        } else {
            ModelPlace.chosen = place
        }
        ModelFiles.invalidateCache()
        isHeld = false
        if case .failed(.away) = state {
            setState(.idle, for: nil)
        }
    }

    /// Re-reads the current model folder on disk and clears `failed(.away)` if it is back.
    public func refreshPlace() {
        ModelFiles.invalidateCache()
        if ModelPlace.chosen?.isThere ?? true, case .failed(.away) = state {
            setState(.idle, for: nil)
        }
    }

    public func setIdleUnload(minutes: Int) {
        idleUnloadAfter = .seconds(max(1, minutes) * 60)
        scheduleIdleUnload()
    }

    private func targetPrefixCapacity(for choice: ModelChoice? = nil) -> Int {
        guard lightMode else { return 12 }
        // Gemma 4 ~100-token prefix KV is 1.7–5.7 MB; Qwen 3.5 is ~20 MB/slot. Holding all 6
        // built-in modes (Fix + 5 tones) avoids 100% eviction thrashing (2× TTFT penalty) on 8 GB Macs.
        return 6
    }

    /// Whether lean memory mode ("Go easy on this Mac") is currently active.
    public var isLightMode: Bool { lightMode }

    private func effectiveWordTableFile(for choice: ModelChoice) -> URL? {
        guard configurationOverride == nil, let file = choice.wordTableFile else { return nil }
        if let raw = ProcessInfo.processInfo.environment["IRIS_WORD_TABLE_ON_DISK"]?
            .trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        {
            if raw == "1" || raw == "true" || raw == "on" { return file }
            if raw == "0" || raw == "false" || raw == "off" { return nil }
        }
        // On >=24 GB Macs outside light mode, keep `embed_tokens_per_layer` resident in unified RAM
        // (+1.6 GB) to eliminate the per-round GPU→CPU `eval(flat)` barrier and enable true
        // drafter+verifier graph fusion. On 8–16 GB Macs or light mode, stream via mmap + LRU.
        if !lightMode && ModelChoice.macMemoryGB >= 24 {
            return nil
        }
        return file
    }

    private func releaseWiredMemory() {
        guard let ticket = wiredTicket else { return }
        wiredTicket = nil
        Task { _ = await ticket.end() }
    }

    private func acquireWiredMemory(for container: ModelContainer, load id: UUID) async {
        releaseWiredMemory()
        guard !lightMode, ModelChoice.macMemoryGB >= 16,
            isLoaded(id: id),
            let maxRec = GPU.maxRecommendedWorkingSetBytes(), maxRec > 0
        else { return }
        let capBytes = Int(Double(maxRec) * 0.6)
        guard capBytes > 0 else { return }
        let weightBytes = await container.perform { context in
            context.model.parameters().flattened().reduce(0) { $0 + $1.1.nbytes }
        }
        guard isLoaded(id: id), !lightMode else { return }
        let addonBytes = addon(ofLoad: id) == nil ? 0 : Int(preferredChoice.addonFile?.bytes ?? 0)
        let budget = min(weightBytes + addonBytes + 256 * 1024 * 1024, capBytes)
        guard budget > 0 else { return }
        let policy = WiredSumPolicy(cap: capBytes)
        let ticket = policy.ticket(size: budget, kind: .active)
        self.wiredTicket = ticket
        _ = await ticket.start()
        if !isLoaded(id: id) || lightMode {
            releaseWiredMemory()
        }
    }

    public func setLightMode(_ on: Bool) {
        guard on != lightMode else { return }
        lightMode = on
        prefixes.setCapacity(targetPrefixCapacity())
        if on {
            releaseWiredMemory()
        }
        if isLoaded {
            MLX.Memory.cacheLimit = on ? 64 * 1024 * 1024 : preferredChoice.cacheLimitBytes
            if on { MLX.Memory.clearCache() }
        }
    }

    public func setPreferred(_ choice: ModelChoice) {
        guard choice != preferredChoice else { return }
        preferredChoice = choice
        // Another model chosen (Settings, setup): let go of the one in memory or on its way,
        // and clear any failure that belonged to the previous model so it never sticks across
        // switches.
        switch residency {
        case .empty:
            if case .failed = state {
                setState(.idle, for: nil)
            }
        case .loaded(let loaded, _, _) where loaded == choice: break
        case .loading(let loading, _, _, _) where loading == choice: break
        default: unload()
        }
    }

    /// Bridges `HuggingFace.HubClient` to `MLXLMCommon.Downloader` while honoring `localFilesOnly`
    /// so checks and prewarms (`allowDownload == false`) never reach out to the network.
    private struct HubDownloader: MLXLMCommon.Downloader {
        let upstream: HubClient
        let localFilesOnly: Bool
        /// A file turned out wrong, and is being fetched again from its first byte.
        var startedOver: @Sendable () -> Void = {}

        /// Reads from the folder the models are in. With one the person chose, nothing comes
        /// through here from the network: `DriveDownload` writes straight to that drive first.
        init(localFilesOnly: Bool, startedOver: @escaping @Sendable () -> Void = {}) {
            self.startedOver = startedOver
            let place = ModelPlace.chosen
            upstream = place.map { HubClient(cache: HubCache(cacheDirectory: $0.folder)) } ?? HubClient()
            self.localFilesOnly = localFilesOnly || place != nil
        }

        func download(
            id: String,
            revision: String?,
            matching patterns: [String],
            useLatest: Bool,
            progressHandler: @Sendable @escaping (Progress) -> Void
        ) async throws -> URL {
            guard let repoID = Repo.ID(rawValue: id) else {
                throw ModelFactoryError.invalidConfiguration("Invalid repository ID: \(id)")
            }
            // Iris fetches the files itself, so that one that breaks off carries on; the client then
            // finds them all there. What Iris can't make sense of is left to the client.
            if !localFilesOnly {
                do {
                    try await UsualDownload.fetch(
                        repo: id, revision: revision ?? "main", hub: ModelChoice.usualHubDirectory,
                        ours: ModelChoice.allCases.contains { $0.configuration.name == id }, startedOver: startedOver
                    ) { fraction in
                        let progress = Progress(totalUnitCount: 1_000_000)
                        progress.completedUnitCount = Int64(fraction * 1_000_000)
                        progressHandler(progress)
                    }
                } catch let refused as UsualDownload.Refused {
                    Engine.log.notice("left the download to Hugging Face's client: \(refused.why, privacy: .public)")
                }
            }
            return try await upstream.downloadSnapshot(
                of: repoID,
                revision: revision ?? "main",
                matching: patterns,
                localFilesOnly: localFilesOnly,
                progressHandler: { @MainActor progress in
                    progressHandler(progress)
                }
            )
        }
    }

    /// Bridges `Tokenizers.Tokenizer` to `MLXLMCommon.Tokenizer` directly, avoiding the
    /// `MLXHuggingFace` macro package (which otherwise pulls in `MLXFoundationModels`,
    /// `MLXCXGrammar`, and `swift-syntax` macro plugins).
    private struct TokenizerBridge: MLXLMCommon.Tokenizer {
        private let upstream: any Tokenizers.Tokenizer

        init(_ upstream: any Tokenizers.Tokenizer) {
            self.upstream = upstream
        }

        func encode(text: String, addSpecialTokens: Bool) -> [Int] {
            upstream.encode(text: text, addSpecialTokens: addSpecialTokens)
        }

        func decode(tokenIds: [Int], skipSpecialTokens: Bool) -> String {
            upstream.decode(tokens: tokenIds, skipSpecialTokens: skipSpecialTokens)
        }

        func convertTokenToId(_ token: String) -> Int? {
            upstream.convertTokenToId(token)
        }

        func convertIdToToken(_ id: Int) -> String? {
            upstream.convertIdToToken(id)
        }

        var bosToken: String? { upstream.bosToken }
        var eosToken: String? { upstream.eosToken }
        var unknownToken: String? { upstream.unknownToken }

        func applyChatTemplate(
            messages: [[String: any Sendable]],
            tools: [[String: any Sendable]]?,
            additionalContext: [String: any Sendable]?
        ) throws -> [Int] {
            do {
                return try upstream.applyChatTemplate(
                    messages: messages, tools: tools, additionalContext: additionalContext)
            } catch Tokenizers.TokenizerError.missingChatTemplate {
                throw MLXLMCommon.TokenizerError.missingChatTemplate
            }
        }
    }

    /// Iris's own reading of the files where it knows all of them (`FlatTokenizer`), which every model it
    /// ships with is, and swift-transformers' for the rest. `IRIS_TOKENIZER=library` turns the first off,
    /// to compare the two in one build.
    ///
    /// Fast and Tiny name a tokenizer class swift-transformers doesn't list (`Qwen3_5Tokenizer`), and
    /// its strict loader refuses the whole model for it. It's the byte-level BPE of the listed
    /// `Qwen2Tokenizer`, which is what a loader that isn't strict uses.
    struct LanguageModelTokenizerLoader: MLXLMCommon.TokenizerLoader {
        var strict: Bool = false
        var ownReading = ProcessInfo.processInfo.environment["IRIS_TOKENIZER"] != "library"

        func load(from directory: URL) async throws -> any MLXLMCommon.Tokenizer {
            if ownReading {
                if let tokenizer = FlatTokenizer(folder: directory, strict: strict) { return tokenizer }
                Engine.log.notice("tokenizer files Iris doesn't know, loading them with swift-transformers")
            }
            let upstream = try await Tokenizers.AutoTokenizer.from(modelFolder: directory, strict: strict)
            return TokenizerBridge(upstream)
        }
    }

    // MARK: Load and unload

    /// Loads the model, downloading it first only when `allowDownload` (setup's Download,
    /// Settings' Load). Checks and prewarms never download: a model that isn't on disk
    /// throws `EngineError.notDownloaded` and the state stays as it was.
    /// Safe to call repeatedly and concurrently.
    @discardableResult
    public func load(_ choice: ModelChoice, allowDownload: Bool = false) async throws -> ModelContainer {
        if isHeld || switchingPlace { throw CancellationError() }
        switch residency {
        case .loaded(let loaded, let container, _) where loaded == choice: return container
        case .loading(let loading, _, let id, let loadAllowsDownload) where loading == choice:
            // Refused only while files are still coming down: once they're on disk (weights being
            // read, shaders warming up) a check waits for this load like any other.
            if !allowDownload, loadAllowsDownload, case .downloading = state { throw EngineError.notDownloaded }
            return try await join(load: id)
        default: break
        }

        // The chosen folder's drive isn't connected: say that, never "not downloaded", and never
        // start a download anywhere else (even on `load` with `allowDownload: false` at launch).
        if configurationOverride == nil, let place = ModelPlace.chosen {
            do { try place.checkThere() } catch {
                setState(.failed(ModelFailure(error)), for: choice)
                throw error
            }
        }
        let alreadyOnDisk = configurationOverride != nil || choice.isDownloaded
        if !allowDownload, !alreadyOnDisk { throw EngineError.notDownloaded }
        if configurationOverride == nil {
            do { try checkDiskSpace(for: choice) } catch {
                setState(.failed(ModelFailure(error)), for: choice)
                throw error
            }
        }
        resetResidency(notify: false)
        // Keep MLX's buffer cache modest; the weights themselves are not affected.
        // Set here, not in init, so creating the engine never touches the GPU.
        MLX.Memory.cacheLimit = lightMode ? 64 * 1024 * 1024 : choice.cacheLimitBytes
        prefixes.setCapacity(targetPrefixCapacity(for: choice))
        // Beside the load, or the download: a first start waits for these longest.
        EarlyPrograms.start(for: choice)

        let id = UUID()
        let loadAllowsDownload = !alreadyOnDisk && allowDownload
        // One that broke off carries on, so it starts from what's here.
        let here = alreadyOnDisk ? nil : choice.pinnedRevision.flatMap {
            ModelFiles.onDisk(in: ModelChoice.hubDirectory, repoFolderName: choice.cacheDirectory.lastPathComponent, revision: $0)
        }
        let share = here.map { min(0.998, Double($0.have) / Double($0.total)) } ?? 0
        downloadBar = DownloadBar(share: share)
        setState(alreadyOnDisk ? .loading : .downloading(share), for: choice)
        let rounds = DownloadRounds()
        let downloader = HubDownloader(localFilesOnly: !loadAllowsDownload && configurationOverride == nil) {
            // The one time the bar goes back: what came was wrong, and is coming again.
            let round = rounds.next()
            Task { await self.reportDownload(0, round: round, load: id) }
        }
        let configuration = configurationOverride ?? choice.configuration
        // The drafter only works with Gemma loaded through MLXVLM, whose Gemma 4 hands the
        // drafter its hidden state and K/V; other models load as plain language models.
        let drafterConfiguration = speculativeDecoding ? Self.drafterConfiguration(for: configuration.name) : nil
        let drafterCachedOnDisk: Bool = {
            guard let cfg = drafterConfiguration, case .id(_, let rev) = cfg.id else { return false }
            return ModelFiles.complete(in: ModelChoice.cacheDirectory(for: cfg.name), revision: rev)
        }()
        if drafterConfiguration != nil {
            drafterLoad = id
        }
        let useVLM = configurationOverride == nil ? choice.usesVLMFactory : (drafterConfiguration != nil)
        let wordTableFile = effectiveWordTableFile(for: choice)
        let forceTextOnly = configurationOverride == nil && (choice == .best || choice == .lighter)
        let standIns = self.standIns
        // Optional so it can be let go of: a finished task keeps its container alive.
        var task: Task<ModelContainer, Error>? = Task<ModelContainer, Error> {
            let progressHandler: @Sendable (Progress) -> Void = { progress in
                let fraction = progress.fractionCompleted, round = rounds.now
                Task { await self.reportDownload(fraction, round: round, load: id) }
            }
            // When the MTP drafter is already cached on disk (~190 MB bf16), load it concurrently
            // with the main weights so `.ready` already includes it and the first check gets full
            // speculative speed without losing a post-ready race. First-time network downloads
            // still happen in the background after `.ready` so offline/first use never stalls.
            let concurrentDrafterTask: Task<Void, Never>? = (drafterConfiguration != nil && drafterCachedOnDisk)
                ? Task {
                    await Gemma4AssistantRegistration.register()
                    do {
                        var context: MTPDrafterContext? = try await MTPDrafterModelFactory.shared.load(
                            from: HubDownloader(localFilesOnly: true),
                            using: LanguageModelTokenizerLoader(strict: true),
                            configuration: drafterConfiguration!)
                        if let loaded = context {
                            (loaded.model as? Gemma4AssistantDraftModel)?.prepareFusedProjections()
                            let attached = self.attachPreloadedDrafter(loaded.model, load: id)
                            if !attached {
                                context = nil
                                MLX.Memory.clearCache()
                            } else {
                                Self.log.notice("drafter ready (concurrent): \(drafterConfiguration!.name, privacy: .public)")
                            }
                        }
                    } catch {
                        MLX.Memory.clearCache()
                        Self.log.error("concurrent drafter load failed: \(error.localizedDescription, privacy: .public)")
                    }
                }
                : nil

            let container: ModelContainer
            do {
                if loadAllowsDownload, let place = ModelPlace.chosen,
                   case .id(let repo, let revision) = configuration.id {
                    try await DriveDownload.fetch(repo: repo, revision: revision, to: place) { fraction in
                        Task { await self.reportDownload(fraction, load: id) }
                    }
                }
                if let standIns {
                    container = try await standIns.model(choice)
                } else if useVLM {
                    // Scoped to this load task so overlapping loads can't clobber each other.
                    // Always strip vision encoder layers for Iris's Gemma 4 models, even when
                    // `wordTableFile == nil` (resident PLE on >=24 GB Macs).
                    let loadBody: @Sendable () async throws -> ModelContainer = {
                        try await VLMModelFactory.shared.loadContainer(
                            from: downloader, using: LanguageModelTokenizerLoader(strict: true),
                            configuration: configuration, progressHandler: progressHandler)
                    }
                    if forceTextOnly {
                        container = try await Gemma4TextOnly.withTextOnly(
                            wordTableFile: wordTableFile, operation: loadBody)
                    } else {
                        container = try await Gemma4TextOnly.withWordTableFile(
                            wordTableFile, operation: loadBody)
                    }
                    // Prepare fused Gemma 4 projections immediately (single batched eval).
                    await container.perform { context in
                        (context.model as? Gemma4)?.prepareFusedProjections()
                    }
                } else {
                    // Text-only language models (Qwen 3.5, etc.): load explicitly through LLMModelFactory
                    // so VLMModelFactory never claims `model_type: "qwen3_5"` looking for stripped vision weights.
                    container = try await LLMModelFactory.shared.loadContainer(
                        from: downloader, using: LanguageModelTokenizerLoader(),
                        configuration: configuration, progressHandler: progressHandler)
                    if self.configurationOverride == nil, let addon = choice.addon {
                        await self.add(addon, to: container, load: id)
                    }
                }
            } catch {
                concurrentDrafterTask?.cancel()
                throw error
            }
            if let concurrentDrafterTask {
                await withTaskCancellationHandler {
                    await concurrentDrafterTask.value
                } onCancel: {
                    concurrentDrafterTask.cancel()
                }
            }
            // Reclaim superseded snapshot folders and orphaned blobs after an upgrade completes.
            if self.configurationOverride == nil, let rev = choice.pinnedRevision {
                ModelFiles.pruneSupersededSnapshots(in: choice.cacheDirectory, keeping: rev)
            }
            // Compile Metal decode, speculative, and L=32 lookup verify kernels while still in
            // `.loading` ("Waking up") whenever no live check is waiting on this cold load.
            if drafterConfiguration == nil || drafterCachedOnDisk {
                self.markLoadingIfCurrent(id)
                if self.shouldWarmDuringLoad(id) {
                    let warmTask = Task {
                        await self.warmUpLoadedContainer(container, choice: choice, load: id)
                    }
                    let completed = await withTaskCancellationHandler {
                        await Self.waitUpTo(.seconds(12), for: warmTask)
                    } onCancel: {
                        warmTask.cancel()
                    }
                    if !completed {
                        Self.log.warning("shader warmup timed out for \(choice.rawValue, privacy: .public); continuing")
                    }
                }
            }
            // The load's own last step, so the model is marked loaded before anyone waiting for it
            // wakes. While whoever asked for the load did this, a check that woke first found the
            // model still loading and was cancelled ("couldn't finish that"). It happens once a load,
            // and a load that was let go of or replaced meanwhile stops here, for everyone waiting.
            guard self.isCurrentLoad(id) else { throw CancellationError() }
            self.markLoaded(container, choice: choice, load: id, drafterConfiguration: drafterConfiguration)
            return container
        }
        residency = .loading(choice, task!, id: id, allowsDownload: loadAllowsDownload)
        do {
            var loaded: ModelContainer? = try await task!.value
            task = nil
            await standIns?.beforeCallerGoesOn()
            // Let go of since it finished: not handed out, and not brought back.
            guard isResident(loaded), let container = loaded else {
                loaded = nil
                throw CancellationError()
            }
            return container
        } catch {
            task = nil
            // If a local-only load failed because model files disappeared or are incomplete,
            // surface `.notDownloaded` rather than a generic failure. Not for a load that was let go
            // of (its model deleted meanwhile): that isn't trouble to show anyone.
            // On a drive the person chose, it may be the drive: gone, full, or not Iris's to write to.
            let placeError = (error is CancellationError || configurationOverride != nil)
                ? nil : ModelPlace.chosen.flatMap { ModelPlaceError.reading(error, at: $0) }
            let resolvedError: Error = placeError
                ?? ((isCurrentLoad(id) && !loadAllowsDownload && configurationOverride == nil && !(error is CancellationError) && !choice.isDownloaded)
                    ? EngineError.notDownloaded
                    : error)
            if isCurrentLoad(id) {
                residency = .empty
                if drafterLoad == id {
                    drafterTask?.cancel()
                    drafterTask = nil
                    drafterLoad = nil
                    drafter = nil
                }
                if resolvedError is CancellationError {
                    setState(.idle, for: nil)
                } else {
                    Self.log.error("load failed: \(error.localizedDescription, privacy: .public)")
                    setState(.failed(ModelFailure(resolvedError)), for: choice)
                }
            } else if drafterLoad == id {
                drafterTask?.cancel()
                drafterTask = nil
                drafterLoad = nil
                drafter = nil
            }
            // This load failed, or was unloaded or switched for another while in flight: its
            // tensors have unwound now, so give their buffers back (whatever is loading next).
            MLX.Memory.clearCache()
            throw resolvedError
        }
    }

    /// The model a load brought in becomes the one in memory, and what follows from that starts.
    /// Called once, by the load `id` itself, while it's still the load under way.
    private func markLoaded(
        _ container: ModelContainer, choice: ModelChoice, load id: UUID,
        drafterConfiguration: ModelConfiguration?
    ) {
        residency = .loaded(choice, container, id: id)
        setState(.ready(choice), for: choice)
        lastActivity = Date()
        scheduleIdleUnload()
        Task { await self.acquireWiredMemory(for: container, load: id) }
        if let drafterConfiguration, self.drafter == nil {
            loadDrafter(drafterConfiguration, for: choice, load: id)
        }
        fetchAddon(for: choice)
        if shadersWarmedLoad != id {
            needsShaderWarmup = true
            scheduleDeferredWarmupIfNeeded()
        }
        Self.log.notice("loaded \(choice.rawValue, privacy: .public) drafter=\(self.drafter != nil) addon=\(self.addon(ofLoad: id) != nil) warmed=\(self.shadersWarmedLoad == id)")
    }

    // MARK: The add-on

    /// The add-on the model loaded as `id` has with it in memory.
    private func addon(ofLoad id: UUID) -> FixAddon? {
        loadedAddon.flatMap { $0.load == id ? $0.rule : nil }
    }

    /// Gives a model that was just read its add-on. One that doesn't fit, or can't be read, only means
    /// going on without: Fix then talks to the model as it always did (`fixProtocol()`).
    private func add(_ addon: LocalAddon, to container: ModelContainer, load id: UUID) async {
        guard await addon.isRight() else { return Self.log.error("add-on left out: not the file it should be") }
        let trial = ModelChoice.trial(of: addon.made)
        guard trial.begin() else {
            HelperNews.addon(trial.isGivenUp ? .givenUp : .leftOut, model: addon.rule.model)
            return Self.log.error("add-on left out: a load with it never finished")
        }
        defer { trial.end() }
        do {
            try await container.perform { context in
                guard let model = context.model as? Qwen35Model else { throw AddonMismatch(description: "not for this model") }
                try model.takeAddon(try loadArrays(url: addon.file))
            }
            guard isCurrentLoad(id) else { return }
            loadedAddon = (id, addon.rule)
            HelperNews.addon(.inUse, model: addon.rule.model)
        } catch {
            HelperNews.addon(.refused, model: addon.rule.model, why: error)
            Self.log.error("add-on left out: \(String(describing: error), privacy: .public)")
        }
    }

    /// The model as a request wants it: with its add-on, or as it is. Nil when it has none to give.
    private static func view(_ context: ModelContext, addon: Bool) -> ModelContext? {
        guard addon else { return context }
        guard let model = (context.model as? Qwen35Model)?.withAddon.model else { return nil }
        var context = context
        context.model = model
        return context
    }

    /// How Fix talks to the model in use, with the push that goes with what is really in memory: a model
    /// whose add-on is here is loaded first, because until then nobody knows whether it takes it.
    /// Without one there's nothing to find out, and nothing to wait for.
    public func fixProtocol() async throws -> FixProtocol {
        let choice = preferredChoice
        if case .loaded(let loaded, _, let id) = residency, loaded == choice {
            return choice.fixProtocol.with(loaded: addon(ofLoad: id))
        }
        guard configurationOverride == nil, choice.addon != nil else { return choice.fixProtocol }
        beginActivity()
        defer { endActivity() }
        _ = try await load(choice)
        guard case .loaded(let loaded, _, let id) = residency, loaded == choice else { throw CancellationError() }
        return choice.fixProtocol.with(loaded: addon(ofLoad: id))
    }

    /// Fetches the model's add-on behind it, once there is a model to work with. Quietly: nobody waits
    /// for it, whatever goes wrong only means going on as before, and the next load tries again from
    /// where this one stopped. The model in memory stays as it is; the next load has them both.
    private func fetchAddon(for choice: ModelChoice) {
        guard addonFetch == nil, configurationOverride == nil, standIns == nil, choice.addon == nil,
              let made = choice.addonFile, let revision = made.revision, made.fits == choice.pinnedRevision,
              !ModelChoice.trial(of: made).isGivenUp
        else { return }
        let id = UUID(), before = endingAddonFetches.filter { $0.choice == choice }
        let task = Task(priority: .utility) {
            do {
                // One of the same file that was told to stop gets to its end first.
                for fetch in before { await fetch.task.value }
                try Task.checkCancellation()
                HelperNews.addon(.coming, model: choice.rawValue)
                // Nothing here is worth filling somebody's disk for.
                let place = ModelPlace.chosen, folder = place?.folder ?? ModelChoice.usualHubDirectory
                let have = ModelFiles.onDisk(
                    in: folder, repoFolderName: ModelChoice.cacheFolderName(for: made.repo), revision: revision)?.have ?? 0
                let remaining = max(0, made.bytes - have)
                if let place {
                    try place.checkRoom(bytes: remaining, largest: made.bytes, spare: 500_000_000, free: place.freeBytes())
                    try await DriveDownload.fetch(repo: made.repo, revision: revision, to: place) { _ in }
                } else {
                    if let free = ModelPlace.freeBytes(at: folder), free < remaining + 1_000_000_000 {
                        let format = { (bytes: Int64) in ByteCountFormatter.string(fromByteCount: bytes, countStyle: .file) }
                        throw EngineError.notEnoughDisk(needed: format(remaining + 1_000_000_000), free: format(free))
                    }
                    try await UsualDownload.fetch(repo: made.repo, revision: revision, hub: folder, ours: true) { _ in }
                }
                // It was checked against what's listed online. Whether that's the very file Iris was tested
                // with is asked now, while nobody waits; a load asks too, should this stop before the end.
                guard let came = choice.addon else { throw CurlDownload.Failure.wrongSize }
                guard await came.isRight() else { throw AddonMismatch(description: "not the file it should be") }
                Self.log.notice("add-on for \(choice.rawValue, privacy: .public) is here; the next load has it")
                HelperNews.addon(.here, model: choice.rawValue)
            } catch is AddonMismatch {
                // `isRight` has told it.
                Self.log.notice("the add-on for \(choice.rawValue, privacy: .public) isn't the file it should be")
            } catch {
                HelperNews.addon(.notHere, model: choice.rawValue, why: error)
                Self.log.notice("no add-on for \(choice.rawValue, privacy: .public) yet: \(String(describing: type(of: error)), privacy: .public)")
            }
            self.addonFetchEnded(id)
        }
        addonFetch = AddonFetch(id: id, choice: choice, task: task)
        // Said again, with the model now busy (a folder isn't moved while something writes in it).
        setState(state, for: stateChoice)
    }

    private func addonFetchEnded(_ id: UUID) {
        // A newer one may be running by now.
        if addonFetch?.id == id { addonFetch = nil }
        endingAddonFetches.removeAll { $0.id == id }
        setState(state, for: stateChoice)
    }

    /// Returns once no fetch that was told to stop writes this model's files any more.
    public func doneWriting(for choice: ModelChoice) async {
        for fetch in endingAddonFetches where fetch.choice == choice { await fetch.task.value }
    }

    /// Waits for the load already under way (`id`) for a second caller. The task is held only
    /// while waiting (a finished task keeps its container), and a load unloaded meanwhile isn't
    /// handed out: the caller hears it was cancelled, as the load's own caller does.
    private func join(load id: UUID) async throws -> ModelContainer {
        var task: Task<ModelContainer, Error>?
        if case .loading(_, let running, let current, _) = residency, current == id { task = running }
        guard task != nil else { throw CancellationError() }
        var container: ModelContainer?
        do {
            container = try await task!.value
            task = nil
        } catch {
            task = nil
            throw error
        }
        // A load marks its model loaded before it ends (`markLoaded`), so one that isn't was let go of.
        guard isResident(container), let container else {
            container = nil
            MLX.Memory.clearCache()
            throw CancellationError()
        }
        return container
    }

    /// Attaches a concurrently preloaded drafter if load `id` is still current or resident.
    private func attachPreloadedDrafter(_ model: any MTPDrafterModel, load id: UUID) -> Bool {
        guard !Task.isCancelled, isCurrentLoad(id) || isLoaded(id: id) else { return false }
        drafter = model
        drafterLoad = id
        return true
    }

    /// Schedules deferred shader warmup once no user generation is active and the drafter (if any) is in.
    private func scheduleDeferredWarmupIfNeeded() {
        guard needsShaderWarmup, activeGenerations == 0,
            case .loaded(let choice, _, let loadedID) = residency,
            shadersWarmedLoad != loadedID
        else { return }
        if choice.drafter != nil && speculativeDecoding && drafter == nil {
            return
        }
        needsShaderWarmup = false
        warmupTask = Task { await self.warmUpShaders(load: loadedID) }
    }

    /// Fetches (first time) and loads the drafter after Gemma is ready, so it never delays
    /// the first request; requests use it from the moment it's in.
    private func loadDrafter(_ configuration: ModelConfiguration, for choice: ModelChoice, load id: UUID) {
        drafterLoad = id
        let alreadyCached: Bool = {
            guard case .id(_, let rev) = configuration.id else { return false }
            return ModelFiles.complete(in: ModelChoice.cacheDirectory(for: configuration.name), revision: rev)
        }()
        if !alreadyCached {
            downloadingDrafterChoice = choice
        }
        drafterTask = Task {
            defer {
                if self.downloadingDrafterChoice == choice {
                    self.downloadingDrafterChoice = nil
                }
            }
            await Gemma4AssistantRegistration.register()
            do {
                if let place = ModelPlace.chosen, case .id(let repo, let revision) = configuration.id,
                   !ModelFiles.complete(in: ModelChoice.cacheDirectory(for: repo), revision: revision) {
                    try await DriveDownload.fetch(repo: repo, revision: revision, to: place) { _ in }
                }
                var context: MTPDrafterContext? = try await MTPDrafterModelFactory.shared.load(
                    from: HubDownloader(localFilesOnly: false),
                    using: LanguageModelTokenizerLoader(strict: true),
                    configuration: configuration)
                guard !Task.isCancelled, drafterLoad == id, isLoaded(id: id), let loaded = context else {
                    context = nil
                    MLX.Memory.clearCache()
                    return
                }
                (loaded.model as? Gemma4AssistantDraftModel)?.prepareFusedProjections()
                drafter = loaded.model
                Self.log.notice("drafter ready: \(configuration.name, privacy: .public)")
                if activeGenerations == 0 {
                    await self.warmUpShaders(load: id)
                } else {
                    needsShaderWarmup = true
                }
            } catch {
                MLX.Memory.clearCache()
                Self.log.error("drafter unavailable, decoding normally: \(error.localizedDescription, privacy: .public)")
            }
        }
    }

    /// Compiles Metal shaders while `load()` is still in `.loading`.
    private func warmUpLoadedContainer(
        _ initialContainer: ModelContainer, choice: ModelChoice, load id: UUID
    ) async {
        await performShaderWarmup(initialContainer, choice: choice, load: id, duringLoad: true)
    }

    /// Compiles Metal shaders, prepares fused projections, and primes speculative + L=32 lookup
    /// paths in the background (after drafter load or once a blocking cold first check completes).
    private func warmUpShaders(load id: UUID) async {
        // Bindings from `residency` are scoped in `do` blocks so the only reference held is `container`.
        let choice: ModelChoice
        let container: ModelContainer
        do {
            guard activeGenerations == 0,
                case .loaded(let loadedChoice, let initialContainer, let loadedID) = residency, loadedID == id,
                shadersWarmedLoad != id
            else {
                if case .loaded(_, _, let loadedID) = residency, loadedID == id, shadersWarmedLoad != id {
                    needsShaderWarmup = true
                }
                return
            }
            choice = loadedChoice
            container = initialContainer
        }
        await performShaderWarmup(container, choice: choice, load: id, duringLoad: false)
    }

    private func performShaderWarmup(
        _ initialContainer: ModelContainer, choice: ModelChoice, load id: UUID, duringLoad: Bool
    ) async {
        var container: ModelContainer? = initialContainer
        nonisolated(unsafe) var activeDrafter = drafterLoad == id ? self.drafter : nil
        defer {
            activeDrafter = nil
            let stale = duringLoad ? (!isCurrentLoad(id) && !isResident(container)) : !isResident(container)
            container = nil
            if stale { MLX.Memory.clearCache() }
        }
        guard await gate.acquire() else { return }
        defer { gate.release() }
        if duringLoad {
            guard isCurrentLoad(id), activeGenerations == 0, !Task.isCancelled else { return }
        } else {
            guard activeGenerations == 0,
                case .loaded(_, let liveContainer, let liveID) = residency,
                liveID == id, liveContainer === container
            else {
                if case .loaded(_, _, let liveID) = residency, liveID == id, shadersWarmedLoad != id {
                    needsShaderWarmup = true
                }
                return
            }
        }
        let warmed = await Self.runShaderWarmup(
            container: container!, choice: choice, addon: addon(ofLoad: id), loadID: id,
            store: prefixCacheEnabled ? prefixes : nil,
            drafter: activeDrafter, blockSize: Self.mtpBlockSize)
        if warmed {
            shadersWarmedLoad = id
            needsShaderWarmup = false
            let phase = duringLoad ? "during load " : ""
            Self.log.notice("shaders warmed \(phase, privacy: .public)for \(choice.rawValue, privacy: .public) drafter=\(activeDrafter != nil)")
        }
    }

    private static func runShaderWarmup(
        container: ModelContainer, choice: ModelChoice, addon: FixAddon?, loadID: UUID,
        store: PrefixStore?, drafter: (any MTPDrafterModel)?, blockSize: Int
    ) async -> Bool {
        nonisolated(unsafe) let activeDrafter = drafter
        // Build the real active Fix prompt for this choice so warmup seeds `PrefixStore` and the
        // user's very first Fix check gets an immediate prefix hit (0 probe calls, 0 system prefill).
        let useEditFix = choice.fixProtocol != .plain
        let turns: [PromptTurn] = Prompts.fixTurns(
            for: "hello world", editFix: useEditFix, markedChunks: nil)
        let withAddon = choice.fixProtocol.with(loaded: addon).addon(for: .editFix)
        let fixCacheKey = Rewriter.cacheKey(
            for: turns, mode: .fix, translating: false, editFix: useEditFix, addon: withAddon)
        let scopedFixKey = "\(choice.rawValue):\(loadID.uuidString):\(fixCacheKey)"
        do {
            return try await container.perform { loaded in
                (loaded.model as? Gemma4)?.prepareFusedProjections()
                guard let context = Self.view(loaded, addon: withAddon != nil) else { return false }
                let messages = Self.messages(turns)
                let prepared = try await context.processor.prepare(
                    input: Self.input(messages))
                let fullTokens = prepared.text.tokens.asArray(Int32.self).map(Int.init)

                // Seed the real Fix prefix entry once and run both warmup passes as tiny
                // continuations of it (avoids prefilling the ~85-token system prompt twice).
                let seededEntry: PrefixStore.Entry?
                if let store {
                    seededEntry = try await Self.prefixEntry(
                        for: messages, key: scopedFixKey, loadID: loadID,
                        store: store, context: context)
                } else {
                    seededEntry = nil
                }

                func warmupContinuation() -> (input: LMInput, cache: [KVCache]?) {
                    if let entry = seededEntry,
                        fullTokens.count > entry.tokens.count,
                        fullTokens.starts(with: entry.tokens)
                    {
                        let tail = LMInput(tokens: MLXArray(fullTokens[entry.tokens.count...].map(Int32.init)))
                        return (tail, entry.cache.map { $0.copy(preservingCapacity: true) })
                    }
                    return (prepared, nil)
                }

                // Give MTP at least `blockSize + 2` tokens so `maxRemainingDraft >= blockSize - 1`
                // and `draftBlock` + multi-token verify actually execute during warmup.
                let pass1Max = activeDrafter != nil ? blockSize + 2 : 2
                let params = GenerateParameters(maxTokens: pass1Max, temperature: 0)
                let cont1 = warmupContinuation()
                let (tokens, workerTask) = try activeDrafter.map {
                    try generateTokenBatchesTask(
                        input: cont1.input, cache: cont1.cache, parameters: params, context: context,
                        mtpDrafter: $0, blockSize: blockSize)
                } ?? generateTokenBatchesTask(
                    input: cont1.input, cache: cont1.cache, parameters: params, context: context)
                var firstToken: Int?
                var pass1Emitted = 0
                for await generation in tokens {
                    if Task.isCancelled { break }
                    if case .tokens(let batch) = generation {
                        if firstToken == nil { firstToken = batch.first }
                        pass1Emitted += batch.count
                        // One prefill token + one speculative round is enough to compile both kernels.
                        if activeDrafter != nil, pass1Emitted >= 2 { break }
                    }
                }
                workerTask.cancel()
                await workerTask.value
                // Also warm the L=32 verify kernel for both Gemma MTP+PLD and Qwen GDN+PLD so the
                // very first Fix check runs fully compiled with no first-hit NAX shader stall.
                if !Task.isCancelled, let firstToken {
                    let mismatch = firstToken == 0 ? 1 : 0
                    let lookup = [firstToken] + Array(repeating: mismatch, count: Self.promptLookupMaxDraft)
                    let cont2 = warmupContinuation()
                    if let activeDrafter {
                        let (pldTokens, pldWorker) = try generateTokenBatchesTask(
                            input: cont2.input,
                            cache: cont2.cache,
                            parameters: GenerateParameters(
                                maxTokens: Self.promptLookupMaxDraft + 3, temperature: 0),
                            context: context,
                            mtpDrafter: activeDrafter,
                            blockSize: blockSize,
                            promptLookupTokens: lookup,
                            promptLookupMaxDraft: Self.promptLookupMaxDraft)
                        var emitted = 0
                        for await generation in pldTokens {
                            if Task.isCancelled { break }
                            if case .tokens(let batch) = generation {
                                emitted += batch.count
                                if emitted >= 2 { break }
                            }
                        }
                        pldWorker.cancel()
                        await pldWorker.value
                    } else if (context.model as? any SpeculativeCacheRewindModel)?
                        .supportsSpeculativeReplayStash == true
                    {
                        let (pldTokens, pldWorker) = try generateTokenBatchesTask(
                            input: cont2.input,
                            cache: cont2.cache,
                            parameters: GenerateParameters(
                                maxTokens: Self.promptLookupMaxDraft + 3, temperature: 0),
                            context: context,
                            promptLookupTokens: lookup,
                            promptLookupMaxDraft: Self.promptLookupMaxDraft)
                        var emitted = 0
                        for await generation in pldTokens {
                            if Task.isCancelled { break }
                            if case .tokens(let batch) = generation {
                                emitted += batch.count
                                // Token 1 is prefill; token 2 triggers one full S=32 verify + rewind.
                                if emitted >= 2 { break }
                            }
                        }
                        pldWorker.cancel()
                        await pldWorker.value
                    }
                }
                return !Task.isCancelled
            }
        } catch {
            return false
        }
    }

    /// Awaits `task` up to `timeout`; returns `true` if `task` finished before the cap, or
    /// cancels `task` and returns `false` on timeout so `.ready` never stalls indefinitely.
    private static func waitUpTo(_ timeout: Duration, for task: Task<Void, Never>) async -> Bool {
        final class Once: @unchecked Sendable {
            private let lock = NSLock()
            private var done = false
            private var result = false
            private var continuation: CheckedContinuation<Bool, Never>?

            func install(_ continuation: CheckedContinuation<Bool, Never>) {
                let immediate: Bool? = lock.withLock {
                    if done { return result }
                    self.continuation = continuation
                    return nil
                }
                if let immediate { continuation.resume(returning: immediate) }
            }

            func finish(_ completed: Bool) {
                let cont: CheckedContinuation<Bool, Never>? = lock.withLock {
                    guard !done else { return nil }
                    done = true
                    result = completed
                    let c = continuation
                    continuation = nil
                    return c
                }
                cont?.resume(returning: completed)
            }
        }

        let once = Once()
        let waiter = Task {
            await task.value
            once.finish(true)
        }
        let timer = Task {
            try? await Task.sleep(for: timeout)
            if !Task.isCancelled {
                task.cancel()
                once.finish(false)
            }
        }
        let completed = await withCheckedContinuation { continuation in
            once.install(continuation)
        }
        waiter.cancel()
        timer.cancel()
        return completed
    }

    /// Block size for MTP speculative decoding (5 = 4 draft + 1 bonus, benchmarked optimal on E4B and E2B).
    private static let mtpBlockSize = 5

    /// Maximum tokens proposed per Fix-mode Prompt-Lookup Drafting round (31 + 1 bonus = 32 NAX tile).
    private static let promptLookupMaxDraft = 31

    private func reportDownload(_ fraction: Double, round: Int = 0, load id: UUID) {
        guard case .loading(let choice, _, let current, let allowsDownload) = residency, current == id else { return }
        guard allowsDownload else { return }
        let clamped = fraction.isFinite ? min(max(fraction, 0), 1) : 0
        // Progress tasks arrive asynchronously; never regress backwards or flip `.loading` back to `.downloading`.
        if case .loading = state { return }
        guard downloadBar.hears(clamped, round: round) else { return }
        // The last stretch is reading weights into memory, shown as "loading".
        setState(clamped >= 0.999 ? .loading : .downloading(clamped), for: choice)
    }

    private func checkDiskSpace(for choice: ModelChoice) throws {
        guard !choice.isDownloaded else { return }
        if let place = ModelPlace.chosen {
            // Subtract bytes already downloaded on this drive (completed files and `.part`
            // resumes) so resuming a partial download isn't refused for needing the full size.
            let already = choice.downloadedBytesOnDisk(in: place.folder)
            let remaining = max(0, choice.downloadBytes - already)
            return try place.checkRoom(bytes: remaining, largest: choice.largestFileBytes,
                                       spare: 500_000_000, free: place.freeBytes())
        }
        let home = FileManager.default.homeDirectoryForCurrentUser
        let free = (try? home.resourceValues(forKeys: [.volumeAvailableCapacityForImportantUsageKey]))?
            .volumeAvailableCapacityForImportantUsage ?? Int64.max
        // The rest of a download that broke off is all the room it still needs.
        let already = choice.downloadedBytesOnDisk(in: ModelChoice.usualHubDirectory)
        let needed = max(0, choice.downloadBytes - already) + 1_000_000_000
        if free < needed {
            let format = { (bytes: Int64) in ByteCountFormatter.string(fromByteCount: bytes, countStyle: .file) }
            throw EngineError.notEnoughDisk(needed: format(needed), free: format(free))
        }
    }

    private func resetResidency(notify: Bool) {
        unloads.bump()
        idleTask?.cancel()
        idleTask = nil
        releaseWiredMemory()
        // A load still in flight is cancelled, and no longer current when it returns.
        if case .loading(_, let task, _, _) = residency { task.cancel() }
        let hadModel = isLoaded || drafter != nil
        residency = .empty
        drafterTask?.cancel()
        drafterTask = nil
        drafterLoad = nil
        drafter = nil
        downloadingDrafterChoice = nil
        loadedAddon = nil
        if let fetch = addonFetch {
            fetch.task.cancel()
            endingAddonFetches.append(fetch)
            addonFetch = nil
        }
        warmupTask?.cancel()
        warmupTask = nil
        shadersWarmedLoad = nil
        needsShaderWarmup = false
        prefixes.clear()
        if hadModel { MLX.Memory.clearCache() }
        if notify && state != .idle { setState(.idle, for: nil) }
    }

    /// Frees the model. Waits for nothing: callers that need it simply load again.
    public func unload() {
        resetResidency(notify: true)
    }

    /// Frees the model and waits until any in-flight load, drafter download/load, shader warmup,
    /// curl child process, and active generation/prewarm have completely finished and released
    /// every file handle in the model folder.
    public func unloadAndWait() async {
        let inFlightLoad: Task<ModelContainer, Error>? = if case .loading(_, let task, _, _) = residency { task } else { nil }
        let inFlightDrafter = drafterTask
        let inFlightWarmup = warmupTask
        resetResidency(notify: true)
        CurlDownload.terminateAll()
        _ = try? await inFlightLoad?.value
        await inFlightDrafter?.value
        for fetch in endingAddonFetches { await fetch.task.value }
        await inFlightWarmup?.value
        // Wait for any running generation or prewarm holding a local ModelContainer / mmap'd file
        // to observe the unload bump and unwind.
        let deadline = Date().addingTimeInterval(5.0)
        while activeRequests > 0 && Date() < deadline {
            try? await Task.sleep(nanoseconds: 10_000_000)
        }
        if await gate.acquire() {
            gate.release()
        }
        CurlDownload.terminateAll()
        MLX.Memory.clearCache()
    }

    /// Makes sure the preferred model is loaded; one that isn't on disk throws `notDownloaded`.
    /// Not part of any time limit.
    public func ensureReady() async throws {
        if isHeld || switchingPlace { throw CancellationError() }
        beginActivity()
        defer { endActivity() }
        _ = try await load(preferredChoice)
    }

    // MARK: Prewarm

    /// Loads the model and prefills the fixed part of a prompt, so the next request with
    /// the same `cacheKey` only has to read the user's text. Cheap to call repeatedly.
    public func prewarm(_ turns: [PromptTurn], cacheKey: String) async {
        guard !isHeld, !switchingPlace, activeGenerations == 0 else { return }
        beginActivity()
        defer { endActivity() }
        do {
            var container: ModelContainer? = try await load(preferredChoice)
            defer {
                let stale = !isResident(container)
                container = nil
                if stale { MLX.Memory.clearCache() }
            }
            guard activeGenerations == 0, !Task.isCancelled else { return }
            guard await gate.acquire() else { return }
            defer { gate.release() }
            guard !Task.isCancelled else { return }
            let scopedKey: String
            let loadedID: UUID
            do {
                guard activeGenerations == 0,
                    case .loaded(let loadedChoice, let liveContainer, let id) = residency,
                    liveContainer === container
                else { return }
                if let wanted = FixAddon.named(in: cacheKey), addon(ofLoad: id) != wanted { return }
                loadedID = id
                scopedKey = "\(loadedChoice.rawValue):\(id.uuidString):\(cacheKey)"
            }
            let store = prefixes
            try await container!.perform { loaded in
                guard !Task.isCancelled,
                    let context = Self.view(loaded, addon: FixAddon.named(in: cacheKey) != nil)
                else { return }
                _ = try await Self.prefixEntry(
                    for: Self.messages(turns), key: scopedKey, loadID: loadedID,
                    store: store, context: context)
            }
        } catch {
            Self.log.debug("prewarm skipped: \(error.localizedDescription, privacy: .public)")
        }
    }

    // MARK: Generate

    public nonisolated func stream(
        _ request: GenerationRequest
    ) -> AsyncThrowingStream<TextStreamEvent, Error> {
        AsyncThrowingStream { continuation in
            let task = Task {
                do {
                    try await self.run(request) {
                        continuation.yield($0)
                    }
                    continuation.finish()
                } catch {
                    continuation.finish(throwing: error)
                }
            }
            continuation.onTermination = { _ in task.cancel() }
        }
    }

    public nonisolated func stream(
        _ turns: [PromptTurn],
        temperature: Float,
        maxTokens: Int,
        cacheKey: String?,
        logitBiases: [(Int, Float)],
        sectionTokenId: Int?
    ) -> AsyncThrowingStream<TextStreamEvent, Error> {
        stream(
            .legacy(
                turns: turns,
                temperature: temperature,
                maxTokens: maxTokens,
                cacheKey: cacheKey,
                logitBiases: logitBiases,
                sectionTokenId: sectionTokenId
            )
        )
    }

    private func run(
        _ request: GenerationRequest,
        onEvent: @escaping @Sendable (TextStreamEvent) -> Void
    ) async throws {
        let turns = request.turns
        let temperature = request.temperature
        let maxTokens = request.maxTokens
        let hints = request.hints
        // A name that says otherwise than the request would find the prompt as other weights read it.
        let cacheKey = FixAddon.named(in: request.cacheKey) == hints.addon ? request.cacheKey : nil
        let modeKind = hints.modeKind
        let logitBiases = hints.logitBiases
        let sectionTokenId = hints.sectionTokenId
        let stopOnFirstTokenId = hints.stopOnFirstTokenId
        let isBackground = request.priority == .background

        beginActivity()
        activeGenerations += 1
        defer {
            activeGenerations = max(0, activeGenerations - 1)
            endActivity()
            if activeGenerations == 0 {
                scheduleDeferredWarmupIfNeeded()
            }
        }

        var container: ModelContainer? = try await load(preferredChoice)
        nonisolated(unsafe) var activeDrafter: (any MTPDrafterModel)? = nil
        let blockSize = Self.mtpBlockSize
        defer {
            activeDrafter = nil
            // If `unload()` or a model switch ran while this generation held strong references to
            // the container/drafter, release the Metal buffer cache now that they have dropped.
            let stale = !isResident(container)
            container = nil
            if stale { MLX.Memory.clearCache() }
        }
        // One generation on the GPU at a time; foreground checks jump ahead of queued background
        // prewarms and speculative background tone prefetches.
        guard await gate.acquire(urgent: !isBackground) else { throw CancellationError() }
        defer { gate.release() }
        try Task.checkCancellation()

        // Re-check residency after the gate wait so a model switch never cross-wires caches or drafters.
        let loadedChoice: ModelChoice
        let loadedID: UUID
        do {
            guard case .loaded(let choice, let liveContainer, let id) = residency,
                liveContainer === container
            else { throw CancellationError() }
            loadedChoice = choice
            loadedID = id
        }
        // Guard symmetrically against a mid-flight model switch between Rewriter construction
        // and generation cross-wiring plain Fix (`.fix`) and Hybrid Edit-only Fix (`.editFix`).
        if configurationOverride == nil {
            if modeKind == .editFix, loadedChoice.fixProtocol == .plain {
                throw CancellationError()
            }
            if modeKind == .fix, loadedChoice.fixProtocol != .plain {
                throw CancellationError()
            }
        }
        // And between the push a request was made with and the weights it was made for: the model may
        // have been loaded anew since, without its add-on, or be another one with its own.
        if let wanted = hints.addon, addon(ofLoad: loadedID) != wanted { throw CancellationError() }

        let store = prefixes
        let isLightMode = lightMode
        let isFixMode = modeKind.isFix
        let isTranslateMode = modeKind == .translate
        let scopedCacheKey = prefixCacheEnabled
            ? cacheKey.map { "\(loadedChoice.rawValue):\(loadedID.uuidString):\($0)" }
            : nil
        // Smaller prefill chunks on 8 GB Macs (`lightMode`) or background speculative tone prefetch
        // cut mid-prefill cancel stalls 2× while preserving peak 512-tok throughput on foreground >=16 GB.
        let prefillStep: Int? = (isLightMode || isBackground) ? 256 : nil
        let parameters = GenerateParameters(
            maxTokens: maxTokens,
            temperature: temperature,
            topP: temperature == 0 ? 1.0 : 0.95,
            topK: temperature == 0 ? 0 : 64,
            prefill: PrefillParameters(stepSize: prefillStep),
            tokenLogitBiases: logitBiases)

        activeDrafter = drafterLoad == loadedID ? self.drafter : nil  // used only inside the serialized perform below
        let unloads = self.unloads
        let unloadsAtStart = unloads.count
        let stats: GenerationStats = try await {
            nonisolated(unsafe) let drafter = activeDrafter
            return try await container!.perform { loaded in
            guard let context = Self.view(loaded, addon: hints.addon != nil) else { throw CancellationError() }
            try Task.checkCancellation()
            let messages = Self.messages(turns)
            let started = Date()
            var stats = GenerationStats()
            let full = try await context.processor.prepare(
                input: Self.input(messages))
            try Task.checkCancellation()
            let fullTokens = full.text.tokens.asArray(Int32.self).map(Int.init)
            stats.promptTokens = fullTokens.count
            let storeGeneration = store.currentGeneration()

            var input = full
            var cache: [KVCache]? = nil
            var draftTokens: [Int]? = nil
            if let cacheKey = scopedCacheKey {
                let entry = try await Self.prefixEntry(
                    for: messages, key: cacheKey, loadID: loadedID,
                    store: store, context: context)
                try Task.checkCancellation()
                if let entry, fullTokens.count > entry.tokens.count, fullTokens.starts(with: entry.tokens) {
                    let draftEnd = fullTokens.count - entry.suffixCount
                    if draftEnd > entry.tokens.count {
                        draftTokens = Array(fullTokens[entry.tokens.count ..< draftEnd])
                    }
                    // Retry / Attempt-2 fast path: reuse the exact trimmed full-prompt KV from the
                    // previous attempt so only the final 1 prompt token is prefilled (-50% to -90% TTFT).
                    if let lastPrompt = store.lastPrompt(matching: fullTokens, addon: hints.addon != nil) {
                        cache = lastPrompt.cache.map { $0.copy(preservingCapacity: true) }
                        input = LMInput(tokens: MLXArray([Int32(fullTokens.last!)]))
                        stats.reusedTokens = lastPrompt.tokens.count
                    } else {
                        cache = entry.cache.map { $0.copy(preservingCapacity: true) }
                        input = LMInput(tokens: MLXArray(fullTokens[entry.tokens.count...].map(Int32.init)))
                        stats.reusedTokens = entry.tokens.count
                    }
                } else if let lastPrompt = store.lastPrompt(matching: fullTokens, addon: hints.addon != nil) {
                    cache = lastPrompt.cache.map { $0.copy(preservingCapacity: true) }
                    input = LMInput(tokens: MLXArray([Int32(fullTokens.last!)]))
                    stats.reusedTokens = lastPrompt.tokens.count
                }
            }

            let prefillStart = Date()
            var first = true
            var decoder = ScalarStreamDecoder(tokenizer: context.tokenizer)
            // Enable adaptive Prompt-Lookup Drafting for ALL greedy (`temperature == 0`) Fix and
            // Tone rewrites (keep translations off verbatim lookup). Tones start at 7 (S=8 NAX
            // tile) and double to 15/31 on verbatim runs; Fix starts at max (31, or 15 in lightMode).
            let enablePLD = !isTranslateMode && parameters.temperature == 0
            let pldMax = enablePLD ? (isLightMode ? 15 : Self.promptLookupMaxDraft) : 0
            let pldInitial = isFixMode ? pldMax : Swift.min(7, pldMax)
            let pldChunkDelim = isFixMode ? sectionTokenId : nil
            let (tokens, workerTask): (AsyncStream<TokenBatchGeneration>, Task<Void, Never>)
            if let drafter {
                stats.usedDrafter = true
                (tokens, workerTask) = try generateTokenBatchesTask(
                    input: input, cache: cache, parameters: parameters, context: context,
                    mtpDrafter: drafter, blockSize: blockSize,
                    promptLookupTokens: pldMax > 0 ? draftTokens : nil,
                    promptLookupMaxDraft: pldMax,
                    promptLookupInitialDraft: pldInitial,
                    promptLookupAdaptiveDraft: enablePLD && !isFixMode,
                    promptLookupSkipFirstTokenId: pldChunkDelim,
                    promptLookupChunkDelimiterTokenId: pldChunkDelim,
                    rewindOnCancel: false)
            } else if pldMax > 0,
                let draftTokens, draftTokens.count >= 2,
                (context.model as? any SpeculativeCacheRewindModel)?.supportsSpeculativeReplayStash
                    == true
            {
                (tokens, workerTask) = try generateTokenBatchesTask(
                    input: input, cache: cache, parameters: parameters, context: context,
                    promptLookupTokens: draftTokens,
                    promptLookupMaxDraft: pldMax,
                    promptLookupInitialDraft: pldInitial,
                    promptLookupAdaptiveDraft: !isFixMode,
                    promptLookupSkipFirstTokenId: pldChunkDelim,
                    promptLookupChunkDelimiterTokenId: pldChunkDelim,
                    rewindOnCancel: false)
            } else {
                (tokens, workerTask) = try generateTokenBatchesTask(
                    input: input, cache: cache, parameters: parameters, context: context,
                    rewindOnCancel: false)
            }
            await withTaskCancellationHandler {
                generationLoop: for await generation in tokens {
                    if Task.isCancelled || unloads.count != unloadsAtStart { break }
                    switch generation {
                    case .tokens(let batch):
                        if first {
                            stats.firstTokenMs = Int(Date().timeIntervalSince(started) * 1000)
                            stats.prefillMs = Int(Date().timeIntervalSince(prefillStart) * 1000)
                            first = false
                            if let stopOnFirstTokenId, batch.first == stopOnFirstTokenId {
                                if let text = decoder.appendBatch([stopOnFirstTokenId]) {
                                    onEvent(.text(text))
                                }
                                stats.generatedTokens = 1
                                break generationLoop
                            }
                        }
                        if let text = decoder.appendBatch(batch) { onEvent(.text(text)) }
                    case .info(let info):
                        stats.generatedTokens = info.generationTokenCount
                        stats.proposedDraftTokens = info.proposedDraftTokens ?? 0
                        stats.acceptedDraftTokens = info.acceptedDraftTokens ?? 0
                        stats.passthroughReason = info.passthroughReason
                        if info.stopReason == .length {
                            onEvent(.truncated)
                        }
                    }
                }
            } onCancel: {
                workerTask.cancel()
            }
            if !Task.isCancelled, unloads.count == unloadsAtStart, let tail = decoder.flush() {
                onEvent(.text(tail))
            }
            // Wait for the worker to unwind before releasing the GPU gate.
            workerTask.cancel()
            await workerTask.value
            // Stopped by an unload: not an answer (whoever asked hears the check didn't finish).
            if unloads.count != unloadsAtStart { throw CancellationError() }

            // Snapshot a 1-entry trimmed full-prompt KV (`fullTokens.count - 1`) for instant Retry
            // / Attempt-2 continuation when every layer is trimmable without loss (unwrapped Gemma 4).
            if !Task.isCancelled, scopedCacheKey != nil,
                let liveCache = cache, !liveCache.isEmpty,
                fullTokens.count >= 16,
                liveCache.allSatisfy({ !($0 is MambaCache) && $0.isTrimmable })
            {
                let targetOffset = fullTokens.count - 1
                let currentOffset = liveCache[0].offset
                let excess = currentOffset - targetOffset
                if excess >= 0,
                    liveCache.allSatisfy({ $0.offset == currentOffset && $0.maxTrimCount >= excess })
                {
                    if excess > 0 {
                        for layerCache in liveCache { _ = layerCache.trim(excess) }
                    }
                    store.storeLastPrompt(
                        PrefixStore.Entry(
                            tokens: Array(fullTokens.dropLast()),
                            suffixCount: 0,
                            cache: liveCache),
                        addon: hints.addon != nil, ifGeneration: storeGeneration)
                }
            }

            stats.totalMs = Int(Date().timeIntervalSince(started) * 1000)
            return stats
            }
        }()
        try Task.checkCancellation()
        lastStats = stats
        let passthrough = stats.passthroughReason ?? "none"
        Self.log.notice(
            "gen model=\(loadedChoice.rawValue, privacy: .public) prompt=\(stats.promptTokens) reused=\(stats.reusedTokens) gen=\(stats.generatedTokens) drafter=\(stats.usedDrafter) draft=\(stats.acceptedDraftTokens)/\(stats.proposedDraftTokens) first=\(stats.firstTokenMs)ms total=\(stats.totalMs)ms passthrough=\(passthrough, privacy: .public)")
    }

    /// Finds or builds the cached prefill for the fixed part of these messages.
    ///
    /// The fixed part is found without knowing the chat template: render the same turns
    /// with two different final user messages and keep the tokens they share. Everything
    /// up to the start of the user's text is identical across requests, so it's cached.
    private static func prefixEntry(
        for messages: [Chat.Message], key: String, loadID: UUID,
        store: PrefixStore, context: ModelContext
    ) async throws -> PrefixStore.Entry? {
        if let entry = store[key] { return entry }
        let generation = store.currentGeneration()
        guard messages.count >= 2 else { return nil }

        let lastContent = messages[messages.count - 1].content
        let wrappedInMessageTags =
            lastContent.hasPrefix("<message>\n") && lastContent.contains("\n</message>")
        func tokens(lastUser text: String) async throws -> [Int] {
            var probe = messages
            let wrapped = wrappedInMessageTags ? "<message>\n\(text)\n</message>" : text
            probe[probe.count - 1] = .user(wrapped)
            let prepared = try await context.processor.prepare(
                input: Self.input(probe))
            return prepared.text.tokens.asArray(Int32.self).map(Int.init)
        }

        // Reuse the cached template `(alphaTailTokens, suffixCount)` once discovered for this
        // loaded model so subsequent tone misses pay only 1 probe tokenization instead of 2.
        let boundaryKey = PrefixStore.TemplateBoundaryKey(
            loadID: loadID, wrappedInMessageTags: wrappedInMessageTags)
        let prefix: [Int]
        let suffixCount: Int
        let a = try await tokens(lastUser: "alpha")
        if let cached = store.templateBoundary(for: boundaryKey),
            a.count > cached.alphaTailTokens.count,
            Array(a.suffix(cached.alphaTailTokens.count)) == cached.alphaTailTokens
        {
            let shared = a.count - cached.alphaTailTokens.count
            guard shared >= 16 else { return nil }
            prefix = Array(a.prefix(shared))
            suffixCount = cached.suffixCount
        } else {
            let b = try await tokens(lastUser: "omega")
            let shared = zip(a, b).prefix { $0 == $1 }.count
            guard shared >= 16 else { return nil }
            prefix = Array(a.prefix(shared))
            let commonSuffix = zip(a.reversed(), b.reversed()).prefix { $0 == $1 }.count
            suffixCount = max(0, min(commonSuffix, min(a.count, b.count) - shared - 1))
            let alphaTail = Array(a[shared...])
            store.storeTemplateBoundary(
                PrefixStore.TemplateBoundary(alphaTailTokens: alphaTail, suffixCount: suffixCount),
                for: boundaryKey, ifGeneration: generation)
        }

        try Task.checkCancellation()
        let prefixInt32 = prefix.map(Int32.init)
        let prefixArray = MLXArray(prefixInt32)
        let cache = try context.model.newCache(parameters: nil)
        if let gemma4 = context.model as? Gemma4 {
            gemma4.prefillOnly(prefixArray, cache: cache, knownTokenIds: prefixInt32)
        } else if let qwen35 = context.model as? Qwen35Model {
            qwen35.prefillOnly(prefixArray, cache: cache)
        } else if let qwen35Text = context.model as? Qwen35TextModel {
            qwen35Text.prefillOnly(prefixArray, cache: cache)
        } else {
            _ = try TokenIterator(
                input: LMInput(tokens: prefixArray), model: context.model, cache: cache,
                parameters: GenerateParameters(maxTokens: 1, temperature: 0))
        }
        eval(cache)
        let entry = PrefixStore.Entry(tokens: prefix, suffixCount: suffixCount, cache: cache)
        store.store(entry, forKey: key, ifGeneration: generation)
        log.info("prefilled prefix \(key, privacy: .public): \(prefix.count) tokens (suffix \(suffixCount))")
        return entry
    }

    private static func messages(_ turns: [PromptTurn]) -> [Chat.Message] {
        turns.map { turn in
            switch turn.role {
            case .system: .system(turn.content)
            case .user: .user(turn.content)
            case .assistant: .assistant(turn.content)
            }
        }
    }

    /// A chat as the model reads it. The prefix probe and the real request must build it the
    /// same way, or the prefilled cache never matches.
    private static func input(_ chat: [Chat.Message]) -> UserInput {
        UserInput(chat: chat, additionalContext: ["enable_thinking": false])
    }

    // MARK: Activity and idle unload

    private func beginActivity() {
        activeRequests += 1
        lastActivity = Date()
        idleTask?.cancel()
        idleTask = nil
        pressureTask?.cancel()
        pressureTask = nil
    }

    private func endActivity() {
        activeRequests = max(0, activeRequests - 1)
        lastActivity = Date()
        if activeRequests == 0 {
            scheduleIdleUnload()
            easePressureOnceQuiet()
        }
    }

    private func scheduleIdleUnload() {
        idleTask?.cancel()
        guard isLoaded, activeRequests == 0 else { return }
        let delay = idleUnloadAfter
        let spare = min(Self.spareMemoryKept, delay)
        // Two moments set now, not two waits in a row: a Mac asleep between them would start the
        // second wait over when it wakes, and keep the model for as long again.
        let now = ContinuousClock.now
        idleTask = Task { [weak self] in
            try? await Task.sleep(until: now + spare)
            guard !Task.isCancelled else { return }
            await self?.giveBackSpareMemory()
            try? await Task.sleep(until: now + delay)
            guard !Task.isCancelled else { return }
            await self?.unloadIfStillIdle()
        }
    }

    /// How long MLX keeps the working memory of the last check (up to 128 MB) for the next one.
    /// It saves that check ~10 ms: worth it between checks close together, not for the half hour
    /// the model stays ready.
    private static let spareMemoryKept: Duration = .seconds(60)

    private func giveBackSpareMemory() {
        guard activeRequests == 0, isLoaded else { return }
        MLX.Memory.clearCache()
    }

    private func unloadIfStillIdle() {
        let idleFor = Date().timeIntervalSince(lastActivity)
        let limit = Double(idleUnloadAfter.components.seconds)
        guard activeRequests == 0, idleFor >= limit - 1 else { return scheduleIdleUnload() }
        Self.log.info("unloading after \(Int(idleFor))s idle")
        unload()
    }

    private func handleMemoryPressure(_ event: DispatchSource.MemoryPressureEvent) {
        let level: MemoryPressure.Level =
            event.contains(.critical) ? .critical : event.contains(.warning) ? .warning : .normal
        if level != .normal { releaseWiredMemory() }
        giveBack(pressure.heard(level, inUse: activeRequests > 0))
    }

    /// Does what the Mac asked for during a check, once the check is over. One check can be
    /// several requests in a row (a long text's parts, a second try), so not between them.
    private func easePressureOnceQuiet() {
        guard pressure.waiting != .normal else { return }
        pressureTask = Task { [weak self] in
            try? await Task.sleep(for: .seconds(1))
            guard !Task.isCancelled else { return }
            await self?.easePressureIfQuiet()
        }
    }

    private func easePressureIfQuiet() {
        guard activeRequests == 0 else { return }
        giveBack(pressure.quiet())
    }

    private func giveBack(_ answer: MemoryPressure.Answer) {
        switch answer {
        case .nothing: break
        case .trim:
            prefixes.clear()
            MLX.Memory.clearCache()
        case .letGo:
            guard isLoaded else { return }
            Self.log.info("critical memory pressure: unloading")
            unload()
        }
    }

    /// Whether another tone may be read ahead now. Not while the Mac waits to have memory back,
    /// nor when that would load the model again: nobody asked for that tone yet.
    public var readsAhead: Bool { pressure.waiting == .normal && isLoaded }
}

extension FlatTokenizer: MLXLMCommon.Tokenizer {}

/// Turns streamed token IDs into text deltas.
///
/// The library's NaiveStreamingDetokenizer measures what's new in Characters. In scripts
/// like Devanagari a vowel sign joins the consonant before it into one Character, so a
/// token that adds only the sign looks like no change and the sign is dropped
/// ("मीटिंग" came out as "मटग"). Comparing Unicode scalars keeps every one.
struct ScalarStreamDecoder {
    let tokenizer: any MLXLMCommon.Tokenizer
    private var tokens: [Int] = []
    private var emitted = 0  // Unicode scalars already handed out from `tokens`

    init(tokenizer: any MLXLMCommon.Tokenizer) { self.tokenizer = tokenizer }

    mutating func append(_ token: Int) -> String? {
        appendBatch([token])
    }

    mutating func appendBatch(_ batch: [Int]) -> String? {
        guard !batch.isEmpty else { return nil }
        tokens.append(contentsOf: batch)
        let scalars = Array(tokenizer.decode(tokenIds: tokens).unicodeScalars)
        // A token that ends partway through a multi-byte character decodes to U+FFFD; wait for the rest.
        guard let last = scalars.last, last != "\u{FFFD}", scalars.count > emitted else { return nil }
        var text = String.UnicodeScalarView()
        text.append(contentsOf: scalars[emitted...])
        emitted = scalars.count
        // Keep decoding O(1) amortized instead of O(N^2): slide the window down to the last 2
        // tokens once we end on a clean ASCII printable boundary (never mid-UTF-8 or combining mark).
        if tokens.count >= 24, last.value >= 0x20, last.value <= 0x7E {
            let anchor = Array(tokens.suffix(2))
            tokens = anchor
            emitted = tokenizer.decode(tokenIds: anchor).unicodeScalars.count
        }
        return String(text)
    }

    /// Flushes any remaining unemitted scalars at end-of-stream (e.g. a token ending in U+FFFD
    /// that was deferred waiting for continuation bytes which never arrived), omitting trailing U+FFFD.
    mutating func flush() -> String? {
        guard !tokens.isEmpty else { return nil }
        let scalars = Array(tokenizer.decode(tokenIds: tokens).unicodeScalars)
        guard scalars.count > emitted else { return nil }
        let start = emitted
        var end = scalars.count
        while end > start && scalars[end - 1] == "\u{FFFD}" {
            end -= 1
        }
        emitted = scalars.count
        guard end > start else { return nil }
        var text = String.UnicodeScalarView()
        text.append(contentsOf: scalars[start..<end])
        return String(text)
    }
}

/// Prefilled KV caches for the fixed part of each mode's prompt. Read and filled inside
/// `ModelContainer.perform` while the engine's gate is held; `clear()` is also called from
/// the engine itself (unload, memory pressure), outside the gate.
final class PrefixStore: @unchecked Sendable {
    struct Entry {
        let tokens: [Int]
        let suffixCount: Int
        let cache: [KVCache]
    }

    struct TemplateBoundaryKey: Hashable {
        let loadID: UUID
        let wrappedInMessageTags: Bool
    }

    struct TemplateBoundary {
        let alphaTailTokens: [Int]
        let suffixCount: Int
    }

    private var capacity: Int
    private var entries: [String: Entry] = [:]
    private var order: [String] = []
    /// The last prompt, and whether it was read with the model's add-on: the same words read by other
    /// weights are no start for these.
    private var lastPromptEntry: (entry: Entry, addon: Bool)?
    private var templateBoundaries: [TemplateBoundaryKey: TemplateBoundary] = [:]
    private var generation: UInt64 = 0
    private let lock = NSLock()

    init(capacity: Int) { self.capacity = capacity }

    func setCapacity(_ newCapacity: Int) {
        lock.withLock {
            capacity = max(1, newCapacity)
            while order.count > capacity { entries[order.removeFirst()] = nil }
        }
    }

    func currentGeneration() -> UInt64 {
        lock.withLock { generation }
    }

    func store(_ entry: Entry, forKey key: String, ifGeneration expected: UInt64) {
        lock.withLock {
            guard generation == expected else { return }
            entries[key] = entry
            order.removeAll { $0 == key }
            order.append(key)
            while order.count > capacity { entries[order.removeFirst()] = nil }
        }
    }

    func storeLastPrompt(_ entry: Entry, addon: Bool = false, ifGeneration expected: UInt64) {
        lock.withLock {
            guard generation == expected else { return }
            lastPromptEntry = (entry, addon)
        }
    }

    func lastPrompt(matching fullTokens: [Int], addon: Bool = false) -> Entry? {
        lock.withLock {
            guard let (entry, readWithAddon) = lastPromptEntry, readWithAddon == addon,
                fullTokens.count == entry.tokens.count + 1,
                fullTokens.starts(with: entry.tokens)
            else { return nil }
            return entry
        }
    }

    func templateBoundary(for key: TemplateBoundaryKey) -> TemplateBoundary? {
        lock.withLock { templateBoundaries[key] }
    }

    func storeTemplateBoundary(
        _ boundary: TemplateBoundary, for key: TemplateBoundaryKey, ifGeneration expected: UInt64
    ) {
        lock.withLock {
            guard generation == expected else { return }
            templateBoundaries[key] = boundary
        }
    }

    subscript(key: String) -> Entry? {
        get {
            lock.withLock {
                guard let entry = entries[key] else { return nil }
                order.removeAll { $0 == key }
                order.append(key)
                return entry
            }
        }
        set {
            lock.withLock {
                entries[key] = newValue
                order.removeAll { $0 == key }
                if newValue != nil { order.append(key) }
                while order.count > capacity { entries[order.removeFirst()] = nil }
            }
        }
    }

    func clear() {
        lock.withLock {
            generation &+= 1
            entries.removeAll()
            order.removeAll()
            lastPromptEntry = nil
            templateBoundaries.removeAll()
        }
    }
}

/// A one-at-a-time cancellation-aware async lock, so two generations never share the GPU and
/// cancelled waiters wake immediately instead of blocking until the active generation ends.
final class AsyncGate: @unchecked Sendable {
    private struct Waiter {
        let id: UUID
        let continuation: CheckedContinuation<Bool, Never>
    }

    private let lock = NSLock()
    private var busy = false
    private var urgentWaiters: [Waiter] = []
    private var waiters: [Waiter] = []

    /// Acquires the gate, returning `false` immediately if the task is cancelled while waiting.
    /// Callers must call `release()` if and only if `acquire` returns `true`.
    func acquire(urgent: Bool = false) async -> Bool {
        if Task.isCancelled { return false }
        let waiterID = UUID()
        return await withTaskCancellationHandler {
            await withCheckedContinuation { (continuation: CheckedContinuation<Bool, Never>) in
                lock.lock()
                if Task.isCancelled {
                    lock.unlock()
                    continuation.resume(returning: false)
                    return
                }
                if busy {
                    let waiter = Waiter(id: waiterID, continuation: continuation)
                    if urgent {
                        urgentWaiters.append(waiter)
                    } else {
                        waiters.append(waiter)
                    }
                    lock.unlock()
                } else {
                    busy = true
                    lock.unlock()
                    continuation.resume(returning: true)
                }
            }
        } onCancel: {
            lock.lock()
            let removed: CheckedContinuation<Bool, Never>?
            if let idx = urgentWaiters.firstIndex(where: { $0.id == waiterID }) {
                removed = urgentWaiters.remove(at: idx).continuation
            } else if let idx = waiters.firstIndex(where: { $0.id == waiterID }) {
                removed = waiters.remove(at: idx).continuation
            } else {
                removed = nil
            }
            lock.unlock()
            removed?.resume(returning: false)
        }
    }

    func release() {
        lock.lock()
        let next: CheckedContinuation<Bool, Never>?
        if !urgentWaiters.isEmpty {
            next = urgentWaiters.removeFirst().continuation
        } else if !waiters.isEmpty {
            next = waiters.removeFirst().continuation
        } else {
            next = nil
            busy = false
        }
        lock.unlock()
        next?.resume(returning: true)
    }
}

/// A count bumped on the engine's actor and read from inside a generation.
final class UnloadCount: @unchecked Sendable {
    private let lock = NSLock()
    private var value = 0
    func bump() { lock.lock(); value += 1; lock.unlock() }
    var count: Int { lock.lock(); defer { lock.unlock() }; return value }
}
