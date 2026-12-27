import Foundation

/// Explicit scheduling priority for a generation request, decoupled from Swift `TaskPriority`.
/// Foreground checks preempt background speculative prefetches.
public enum GenerationPriority: Int, Sendable, Equatable, Hashable, Comparable {
    case background = 0
    case foreground = 1

    public static func < (lhs: GenerationPriority, rhs: GenerationPriority) -> Bool {
        lhs.rawValue < rhs.rawValue
    }

    public var isBackground: Bool { self == .background }
}

/// Semantic rewrite mode passed explicitly to inference backends so engines never have to
/// parse `cacheKey` string prefixes to choose decode paths, PLD, or protocol guards.
public enum GenerationModeKind: String, Sendable, Equatable, Hashable, CaseIterable {
    case fix
    case editFix
    case tone
    case translate

    public var isFix: Bool { self == .fix || self == .editFix }

    /// Backward-compatible inference from legacy `Rewriter.cacheKey` prefixes when a caller
    /// uses the legacy `TextGenerator.stream(_:temperature:...)` overload.
    public static func inferred(fromCacheKey cacheKey: String?) -> GenerationModeKind {
        guard let cacheKey else { return .tone }
        if cacheKey.hasPrefix("fix-v2:") { return .editFix }
        if cacheKey.hasPrefix("fix:") { return .fix }
        if cacheKey.hasPrefix("translate:") { return .translate }
        return .tone
    }
}

/// Engine-neutral decoding hints attached to a `GenerationRequest`.
public struct DecodeHints: Equatable, Sendable {
    public let modeKind: GenerationModeKind
    public let logitBiases: [(Int, Float)]
    public let sectionTokenId: Int?
    /// When set, the backend may stop generation immediately after emitting this exact token
    /// at position 0 (e.g. Hybrid Edit Fix's `✓` clean sentinel) without running a second step.
    public let stopOnFirstTokenId: Int?
    /// Answer with this add-on (nil: with the model as it is). The biases above were chosen for it, so
    /// an engine that hasn't loaded this very one refuses the request instead of answering without.
    public let addon: FixAddon?

    public init(
        modeKind: GenerationModeKind = .tone,
        logitBiases: [(Int, Float)] = [],
        sectionTokenId: Int? = nil,
        stopOnFirstTokenId: Int? = nil,
        addon: FixAddon? = nil
    ) {
        self.modeKind = modeKind
        self.logitBiases = logitBiases
        self.sectionTokenId = sectionTokenId
        self.stopOnFirstTokenId = stopOnFirstTokenId
        self.addon = addon
    }

    /// Reconstructs `DecodeHints` from legacy `TextGenerator.stream` arguments.
    public static func legacy(
        cacheKey: String?,
        logitBiases: [(Int, Float)] = [],
        sectionTokenId: Int? = nil,
        stopOnFirstTokenId: Int? = nil
    ) -> DecodeHints {
        let modeKind = GenerationModeKind.inferred(fromCacheKey: cacheKey)
        let resolvedStop: Int?
        if let stopOnFirstTokenId {
            resolvedStop = stopOnFirstTokenId
        } else if modeKind == .editFix,
                  let check = logitBiases.first(where: { $0.1 > -50.0 })?.0 {
            resolvedStop = check
        } else {
            resolvedStop = nil
        }
        return DecodeHints(
            modeKind: modeKind,
            logitBiases: logitBiases,
            sectionTokenId: sectionTokenId,
            stopOnFirstTokenId: resolvedStop,
            addon: FixAddon.named(in: cacheKey)
        )
    }

    public static func == (lhs: DecodeHints, rhs: DecodeHints) -> Bool {
        lhs.modeKind == rhs.modeKind
            && lhs.sectionTokenId == rhs.sectionTokenId
            && lhs.stopOnFirstTokenId == rhs.stopOnFirstTokenId
            && lhs.addon == rhs.addon
            && lhs.logitBiases.count == rhs.logitBiases.count
            && zip(lhs.logitBiases, rhs.logitBiases).allSatisfy { $0.0 == $1.0 && $0.1 == $1.1 }
    }
}

/// Complete, self-contained inference request handed from `Rewriter` to any `TextGenerator` backend.
public struct GenerationRequest: Equatable, Sendable {
    public let turns: [PromptTurn]
    public let temperature: Float
    public let maxTokens: Int
    public let cacheKey: String?
    public let hints: DecodeHints
    public let priority: GenerationPriority

    public init(
        turns: [PromptTurn],
        temperature: Float,
        maxTokens: Int,
        cacheKey: String? = nil,
        hints: DecodeHints = DecodeHints(),
        priority: GenerationPriority = .foreground
    ) {
        self.turns = turns
        self.temperature = temperature
        self.maxTokens = maxTokens
        self.cacheKey = cacheKey
        self.hints = hints
        self.priority = priority
    }

    /// Convenience adapter for engines bridging their legacy 6-argument `stream(...)`
    /// implementation into `stream(_ request: GenerationRequest)`.
    public static func legacy(
        turns: [PromptTurn],
        temperature: Float,
        maxTokens: Int,
        cacheKey: String?,
        logitBiases: [(Int, Float)] = [],
        sectionTokenId: Int? = nil,
        stopOnFirstTokenId: Int? = nil,
        priority: GenerationPriority? = nil
    ) -> GenerationRequest {
        let resolvedPriority: GenerationPriority = priority
            ?? (Task.currentPriority <= .utility ? .background : .foreground)
        return GenerationRequest(
            turns: turns,
            temperature: temperature,
            maxTokens: maxTokens,
            cacheKey: cacheKey,
            hints: .legacy(
                cacheKey: cacheKey,
                logitBiases: logitBiases,
                sectionTokenId: sectionTokenId,
                stopOnFirstTokenId: stopOnFirstTokenId
            ),
            priority: resolvedPriority
        )
    }
}

/// Self-reported runtime capabilities of the active inference backend, emitted inside `hello`
/// so the UI and transport adapt without hardcoding OS or backend assumptions.
public struct BackendCapabilities: Equatable, Sendable {
    public let backendId: String
    public let supportsFastPrefetch: Bool
    public let recommendedPartialIntervalMs: Int
    public let recommendedPrewarmSlots: Int
    public let timeLimitScale: Double
    public let supportsSelftest: Bool

    public init(
        backendId: String,
        supportsFastPrefetch: Bool,
        recommendedPartialIntervalMs: Int,
        recommendedPrewarmSlots: Int,
        timeLimitScale: Double,
        supportsSelftest: Bool
    ) {
        self.backendId = backendId
        self.supportsFastPrefetch = supportsFastPrefetch
        self.recommendedPartialIntervalMs = recommendedPartialIntervalMs
        self.recommendedPrewarmSlots = recommendedPrewarmSlots
        self.timeLimitScale = timeLimitScale
        self.supportsSelftest = supportsSelftest
    }

    /// JSON dictionary embedded under `"capabilities"` in the brain's `hello` event.
    public func toJSON() -> [String: Any] {
        [
            "backend_id": backendId,
            "supports_fast_prefetch": supportsFastPrefetch,
            "recommended_partial_interval_ms": recommendedPartialIntervalMs,
            "recommended_prewarm_slots": recommendedPrewarmSlots,
            "time_limit_scale": timeLimitScale,
            "supports_selftest": supportsSelftest,
        ]
    }
}

/// Backend-neutral metadata for a shipped Iris model tier (`best`, `fast`, `tiny`, `lighter`).
public struct ModelSpec: Equatable, Sendable, Identifiable {
    public let id: String
    public let fixProtocol: FixProtocol
    /// Whether this model is offered to fresh installs (earlier models remain selectable only if on disk).
    public let isOffered: Bool

    public init(id: String, fixProtocol: FixProtocol, isOffered: Bool = true) {
        self.id = id
        self.fixProtocol = fixProtocol
        self.isOffered = isOffered
    }
}

/// Single source of truth in `IrisCore` for Iris's built-in model IDs and `FixProtocol` mapping,
/// shared across MLX, llama.cpp, and any future plug-in backend.
public enum ModelCatalog {
    public static let best = ModelSpec(id: "best", fixProtocol: .hybridEdit(.gemma4Best), isOffered: true)
    public static let fast = ModelSpec(id: "fast", fixProtocol: .hybridEdit(.qwen35Fast), isOffered: true)
    public static let tiny = ModelSpec(id: "tiny", fixProtocol: .hybridEdit(.qwen35Tiny), isOffered: true)
    public static let lighter = ModelSpec(id: "lighter", fixProtocol: .plain, isOffered: false)

    public static let all: [ModelSpec] = [best, fast, tiny, lighter]
    public static let offered: [ModelSpec] = all.filter(\.isOffered)
    public static let builtInIds: [String] = all.map(\.id)

    public static func spec(for id: String) -> ModelSpec? {
        switch id {
        case best.id: best
        case fast.id: fast
        case tiny.id: tiny
        case lighter.id: lighter
        default: nil
        }
    }

    public static func fixProtocol(for id: String) -> FixProtocol {
        spec(for: id)?.fixProtocol ?? .plain
    }
}
