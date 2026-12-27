import Foundation

/// One llama session as the generation driver sees it: a single sequence of tokens that can be
/// cleared, restored, extended and sampled from.
///
/// Every call is synchronous and belongs to the one worker thread that owns the session. The
/// real one wraps the C shim (`iris_session_*`); tests use a scripted fake.
///
/// A cancel or a failed decode leaves the session dirty: its sequence is in an unknown state
/// until the next `clear` or `restore`. Nothing ever repairs it in place.
public protocol LlamaTokenSession: AnyObject {
    /// Context size in tokens.
    var nCtx: Int { get }
    var nVocab: Int { get }
    /// Tokens in the sequence now.
    var nPast: Int { get }
    var isDirty: Bool { get }
    /// Whether this request's cancel token has fired.
    var isCancelled: Bool { get }
    /// Whether `verify` can undo rejected draft tokens on this model and setup.
    var supportsVerify: Bool { get }
    /// Whether this session supports zero-copy in-place prefix trimming (`trim(to:)`).
    var supportsPrefixTrim: Bool { get }
    /// Number of persistent prefix slots (`1 ... prefixSlotCount`) kept resident alongside seq 0.
    var prefixSlotCount: Int { get }

    func tokenize(_ text: String, addSpecial: Bool, parseSpecial: Bool) throws -> [Int32]
    /// The token's raw bytes: often part of a character, so they go through `UTF8StreamAssembler`.
    func tokenBytes(_ token: Int32) -> [UInt8]
    /// Whether the token ends the answer.
    func isEOG(_ token: Int32) -> Bool
    func isControl(_ token: Int32) -> Bool

    /// Empties the sequence and makes the session clean.
    func clear() throws
    /// Trims the sequence in place to `nKeep` tokens without uploading a serialized snapshot.
    /// Returns `true` when the session is now clean at `nPast == nKeep`, else `false`.
    func trim(to nKeep: Int) throws -> Bool
    /// Pins the clean active sequence into resident prefix slot `slot` (`1 ... prefixSlotCount`).
    func savePrefixSlot(_ slot: Int) -> Bool
    /// Restores active sequence 0 from resident prefix slot `slot` (`1 ... prefixSlotCount`) at `nPast`.
    func loadPrefixSlot(_ slot: Int, nPast: Int) -> Bool
    /// Evicts resident prefix slot `slot` (`1 ... prefixSlotCount`), leaving seq 0 untouched.
    func clearPrefixSlot(_ slot: Int)
    /// Serializes resident prefix slot `slot` (`1 ... prefixSlotCount`) without touching seq 0,
    /// enabling deferred post-generation disk persistence.
    func snapshotSlot(_ slot: Int) throws -> Data
    /// Replaces the sequence with a saved state of `nPast` tokens and makes the session clean.
    func restore(snapshot: Data, nPast: Int) throws
    /// The whole sequence's state as bytes.
    func snapshot() throws -> Data
    func setSampling(
        temperature: Float, topP: Float, minP: Float, topK: Int, seed: UInt32, logitBiases: [(Int32, Float)]
    ) throws

    /// Appends `tokens`. With `sampleNext`, returns the token the model writes after them.
    func prefill(_ tokens: [Int32], sampleNext: Bool) throws -> Int32?
    /// Appends `token` (the last one sampled) and returns the next.
    func step(_ token: Int32) throws -> Int32
    /// Greedy only. Appends `y` and the draft, and reports what the model would write at each
    /// position: `targets[0]` after `y`, `targets[i + 1]` after `drafts[i]`. `accepted` is how
    /// many draft tokens match (`targets[i] == drafts[i]` for each `i < accepted`). The rejected
    /// tail is undone before returning, leaving `nPast` at its old value plus `accepted + 1`.
    /// The caller emits `targets[0...accepted]`; `targets[accepted]` is the next `y`.
    func verify(y: Int32, drafts: [Int32]) throws -> (targets: [Int32], accepted: Int)
}

public extension LlamaTokenSession {
    var supportsPrefixTrim: Bool { false }
    var prefixSlotCount: Int { 0 }
    func trim(to nKeep: Int) throws -> Bool { false }
    func savePrefixSlot(_ slot: Int) -> Bool { false }
    func loadPrefixSlot(_ slot: Int, nPast: Int) -> Bool { false }
    func clearPrefixSlot(_ slot: Int) {}
    func snapshotSlot(_ slot: Int) throws -> Data { throw LlamaSessionError.stateError }
}

/// LRU directory mapping prefix keys (`cacheKey#prefixSHA`) to resident KV/recurrent slot indices
/// `1 ... capacity` inside a single `llama_context`.
public struct LlamaPrefixSlotTable: Equatable, Sendable {
    public struct Entry: Equatable, Sendable {
        public let key: String
        public let nPast: Int
        public var tick: UInt64
    }

    public let capacity: Int
    private var slots: [Int: Entry] = [:]
    private var clock: UInt64 = 0

    public init(capacity: Int) {
        self.capacity = max(0, capacity)
    }

    public var count: Int { slots.count }
    public var hasFreeSlot: Bool { capacity > 0 && slots.count < capacity }

    /// Looks up the resident slot for `(key, nPast)`, touching its LRU timestamp on hit.
    public mutating func slot(for key: String, nPast: Int) -> Int? {
        guard capacity > 0 else { return nil }
        for (slot, entry) in slots where entry.key == key && entry.nPast == nPast {
            clock &+= 1
            slots[slot]?.tick = clock
            return slot
        }
        return nil
    }

    /// Returns the slot to pin `key` into: its existing slot if already resident, else the first
    /// unused slot in `1 ... capacity`, else the least-recently-used slot. Returns `nil` when `capacity == 0`.
    public func allocateSlot(for key: String) -> Int? {
        guard capacity > 0 else { return nil }
        for (slot, entry) in slots where entry.key == key {
            return slot
        }
        for slot in 1 ... capacity where slots[slot] == nil {
            return slot
        }
        // Evict least-recently-used slot (break ties deterministically by slot index).
        return slots.min { a, b in
            if a.value.tick != b.value.tick { return a.value.tick < b.value.tick }
            return a.key < b.key
        }?.key
    }

    /// Binds `slot` (`1 ... capacity`) to `(key, nPast)`, removing any duplicate binding for `key`.
    public mutating func record(key: String, slot: Int, nPast: Int) {
        guard capacity > 0, slot >= 1, slot <= capacity else { return }
        for (existingSlot, entry) in slots where entry.key == key && existingSlot != slot {
            slots.removeValue(forKey: existingSlot)
        }
        clock &+= 1
        slots[slot] = Entry(key: key, nPast: nPast, tick: clock)
    }

    public mutating func invalidate(slot: Int) {
        slots.removeValue(forKey: slot)
    }

    public mutating func invalidate(key: String) {
        for (slot, entry) in slots where entry.key == key {
            slots.removeValue(forKey: slot)
        }
    }

    public mutating func clear() {
        slots.removeAll()
        clock = 0
    }
}

public enum LlamaSessionError: Error, Equatable, Sendable {
    /// The request's cancel token fired. The session is dirty.
    case cancelled
    /// No room left in the context.
    case contextFull
    /// The session's current `n_ctx` is smaller than the runtime's expandable maximum and cannot
    /// fit `requiredTokens` (prompt + requested output budget) without truncating mid-generation.
    case contextNeedsExpansion(requiredTokens: Int)
    /// A saved state didn't fit, or a rollback was refused.
    case stateError
    /// llama.cpp's decode failed with this code. The session is dirty.
    case decodeFailed(Int32)
    case invalidArgument(String)
}

/// What one generation did, for the log. Counts only, never text.
public struct LlamaGenerationStats: Equatable, Sendable {
    public var promptTokens: Int
    /// Tokens of the prompt that were the fixed prefix (0 when no prefix was used).
    public var prefixTokens: Int
    /// Whether the prefix came from a saved state (or zero-copy in-session trim).
    public var snapshotHit: Bool
    /// Whether the prefix was reused in place via `trim(to:)` with zero snapshot copy.
    public var prefixTrimmed: Bool
    /// Whether the prefix was restored from a resident VRAM slot (`loadPrefixSlot`) with zero PCIe upload.
    public var prefixSlotHit: Bool
    /// The prefix was read fresh and its state handed to `onCapturedSnapshot`.
    public var snapshotCaptured: Bool
    public var emittedTokens: Int
    /// Verify rounds run.
    public var pldRounds: Int
    public var pldDrafted: Int
    public var pldAccepted: Int
    /// Why prompt lookup didn't run, or stopped: nil when it ran for the whole answer.
    public var pldPassthroughReason: String?

    public init(
        promptTokens: Int = 0, prefixTokens: Int = 0, snapshotHit: Bool = false, prefixTrimmed: Bool = false,
        prefixSlotHit: Bool = false, snapshotCaptured: Bool = false, emittedTokens: Int = 0,
        pldRounds: Int = 0, pldDrafted: Int = 0, pldAccepted: Int = 0, pldPassthroughReason: String? = nil
    ) {
        self.promptTokens = promptTokens
        self.prefixTokens = prefixTokens
        self.snapshotHit = snapshotHit
        self.prefixTrimmed = prefixTrimmed
        self.prefixSlotHit = prefixSlotHit
        self.snapshotCaptured = snapshotCaptured
        self.emittedTokens = emittedTokens
        self.pldRounds = pldRounds
        self.pldDrafted = pldDrafted
        self.pldAccepted = pldAccepted
        self.pldPassthroughReason = pldPassthroughReason
    }
}

public struct LlamaGenerationRequest: Sendable {
    public var turns: [PromptTurn]
    public var family: LlamaModelFamily
    public var temperature: Float
    /// Most tokens to write, the first included.
    public var maxTokens: Int
    /// Names the fixed part of the prompt (`Rewriter.cacheKey`). Only Fix keys guess ahead.
    public var cacheKey: String?
    /// Explicit semantic rewrite mode (`GenerationModeKind`), bypassing `cacheKey` prefix heuristics
    /// when supplied by `GenerationRequest`. Nil preserves legacy `cacheKey`-based classification.
    public var modeKind: GenerationModeKind?
    public var logitBiases: [(Int, Float)]
    /// The `§` token on a marked Fix attempt: when it comes first, the first round is a plain step.
    public var sectionTokenId: Int?
    /// Optional token ID that ends generation synchronously as soon as it is emitted as token 0
    /// (e.g. `✓` on Hybrid Edit Fix), avoiding a trailing `step()` decode and keeping the session
    /// clean for instant in-place prefix reuse on the next check.
    public var stopOnFirstTokenId: Int?
    /// Optional chunk boundary marker (`§`) passed to `PromptLookupMatcher` on marked Fix prompts
    /// for unique `§k` anchor jumps, chunk-boundary span clamping, and cooldown reset.
    public var chunkDelimiterTokenId: Int?
    /// Enables speculative prompt lookup across all greedy tone prompts (including non-standard
    /// tone ids beyond built-in/custom tones). Built-in tones (`professional`, `friendly`,
    /// `concise`, `clearer`, `funny`) and `custom-*` tones now run conservative AIMD tone PLD on
    /// both CPU and GPU.
    public var allowAllTonesPLD: Bool
    /// Whether this session is executing on a Vulkan GPU (unlocks wider AIMD tone PLD caps).
    public var usingGPU: Bool
    /// Maximum context size the caller can dynamically expand to before prefilling. When set and
    /// greater than `session.nCtx`, `generate` throws `.contextNeedsExpansion(requiredTokens:)`
    /// before prefill if `promptTokens + maxTokens > session.nCtx` so large drafts never silently
    /// clamp `effectiveMaxTokens` and truncate mid-document.
    public var maxExpandableNCtx: Int?
    /// Optional upper bound on tokens passed to each `session.prefill` call (`0` = no extra split).
    /// Used by `.utility`-priority background speculative checks so foreground Tab switches preempt
    /// within one short chunk even on Vulkan GPUs where `abort_callback` only runs between chunks.
    public var prefillChunkLimit: Int
    /// `top_k` for a sampled answer (`LlamaModelFamily.defaultTopK`).
    public var defaultTopK: Int
    public var pldEnabled: Bool
    /// Most draft tokens to verify at once (`LlamaContextPlan.adaptiveMaxDraft`).
    public var maxDraft: Int
    public var seed: UInt32

    /// llama.cpp's `LLAMA_DEFAULT_SEED`: a different random seed each time.
    public static let randomSeed: UInt32 = 0xFFFF_FFFF

    public init(
        turns: [PromptTurn], family: LlamaModelFamily, temperature: Float, maxTokens: Int,
        cacheKey: String? = nil, modeKind: GenerationModeKind? = nil, logitBiases: [(Int, Float)] = [],
        sectionTokenId: Int? = nil, stopOnFirstTokenId: Int? = nil, chunkDelimiterTokenId: Int? = nil,
        allowAllTonesPLD: Bool = false, usingGPU: Bool = false, maxExpandableNCtx: Int? = nil,
        prefillChunkLimit: Int = 0, defaultTopK: Int? = nil, pldEnabled: Bool = true,
        maxDraft: Int = LlamaContextPlan.defaultMaxDraftCap, seed: UInt32 = LlamaGenerationRequest.randomSeed
    ) {
        self.turns = turns
        self.family = family
        self.temperature = temperature
        self.maxTokens = maxTokens
        self.cacheKey = cacheKey
        self.modeKind = modeKind
        self.logitBiases = logitBiases
        self.sectionTokenId = sectionTokenId
        self.stopOnFirstTokenId = stopOnFirstTokenId
        self.chunkDelimiterTokenId = chunkDelimiterTokenId
        self.allowAllTonesPLD = allowAllTonesPLD
        self.usingGPU = usingGPU
        self.maxExpandableNCtx = maxExpandableNCtx
        self.prefillChunkLimit = max(0, prefillChunkLimit)
        self.defaultTopK = defaultTopK ?? family.defaultTopK
        self.pldEnabled = pldEnabled
        self.maxDraft = maxDraft
        self.seed = seed
    }
}

/// Runs one answer on a session: read the prompt, write tokens until the model stops, and for a
/// Fix, guess ahead from the draft (prompt lookup) so a verified span costs one decode.
///
/// Pure control flow over `LlamaTokenSession`; every model call is the session's.
public enum LlamaGenerationDriver {
    /// Tokens kept free at the end of the context: a prompt that leaves less is too long.
    public static let contextMargin = 16

    /// Whether a cache key names a Fix prompt (`fix:` plain, `fix-v2:` Hybrid Edit).
    public static func isFixCacheKey(_ cacheKey: String?) -> Bool {
        guard let cacheKey else { return false }
        return cacheKey.hasPrefix("fix:") || cacheKey.hasPrefix("fix-v2:")
    }

    /// Whether a non-Fix tone cache key should run adaptive AIMD speculative prompt lookup with a
    /// sliding-window cooldown & re-probe. Translations, custom-fix, and explicit `"plain:"`
    /// passthrough keys never use tone PLD. All built-in tones (`funny:`, `concise:`,
    /// `professional:`, `friendly:`, `clearer:`) and `custom-` tones run conservative AIMD PLD on
    /// both CPU and GPU; `allowAllTones` additionally permits arbitrary custom key prefixes.
    public static func isTonePLDCacheKey(_ cacheKey: String?, allowAllTones: Bool = false) -> Bool {
        guard let cacheKey, !cacheKey.isEmpty, !isFixCacheKey(cacheKey) else { return false }
        if cacheKey.hasPrefix("translate:") || cacheKey.hasPrefix("custom-fix:") || cacheKey.hasPrefix("plain:") {
            return false
        }
        if allowAllTones { return true }
        return cacheKey.hasPrefix("funny:")
            || cacheKey.hasPrefix("concise:")
            || cacheKey.hasPrefix("professional:")
            || cacheKey.hasPrefix("friendly:")
            || cacheKey.hasPrefix("clearer:")
            || cacheKey.hasPrefix("custom-")
    }

    /// Starting AIMD probe draft length for tone-rewrite speculative prompt lookup (`4`, keeping
    /// initial verify & Qwen 3.5 GDN replay cheap before ramping up on verbatim spans).
    public static let tonePLDInitialDraft = 4
    /// Maximum AIMD draft length for tone-rewrite speculative prompt lookup on CPU.
    public static let tonePLDCpuMaxDraft = 12
    /// Maximum AIMD draft length for high-overlap `funny:` tone on CPU.
    public static let tonePLDCpuFunnyMaxDraft = 16
    /// Maximum AIMD draft length for tone-rewrite speculative prompt lookup on GPU (and overall cap).
    public static let tonePLDMaxDraft = 24
    /// Number of plain decode steps to pause tone PLD after 3 consecutive low-accept (<25%) rounds
    /// before re-probing on later body paragraphs (replaces permanent whole-document shutoff).
    public static let tonePLDSlidingWindowCooldownTokens = 32

    /// Prefills a prompt's fixed prefix into `session` without taking a synchronous snapshot,
    /// leaving the session clean at `plan.prefixTokens.count` so callers with a free resident slot
    /// can pin it directly and defer disk serialization off the critical path.
    public static func prefillPrefixOnly(
        session: any LlamaTokenSession, turns: [PromptTurn], family: LlamaModelFamily, plan: LlamaPrefixPlan
    ) throws {
        if session.isCancelled { throw LlamaSessionError.cancelled }
        let derived = try LlamaPrefixPlanner.plan(turns: turns, family: family) {
            try session.tokenize($0, addSpecial: true, parseSpecial: true)
        }
        guard let derived, derived.prefixTokens == plan.prefixTokens else {
            throw LlamaSessionError.invalidArgument("the prefix plan doesn't belong to these turns")
        }
        try session.clear()
        _ = try session.prefill(plan.prefixTokens, sampleNext: false)
        if session.isCancelled { throw LlamaSessionError.cancelled }
        guard session.nPast == plan.prefixTokens.count, !session.isDirty else { throw LlamaSessionError.stateError }
    }

    /// Reads a prompt's fixed prefix ahead of time and returns the session's state right after
    /// it, to be saved for the requests that follow.
    ///
    /// The prefix must be the one these turns give (`LlamaPrefixPlanner.plan`), which holds none
    /// of the user's words whatever the last turn says; anything else is refused, so a saved
    /// state can never contain a draft.
    public static func prewarmPrefix(
        session: any LlamaTokenSession, turns: [PromptTurn], family: LlamaModelFamily, plan: LlamaPrefixPlan
    ) throws -> Data {
        try prefillPrefixOnly(session: session, turns: turns, family: family, plan: plan)
        return try session.snapshot()
    }

    /// Writes one answer, sending text to `onEvent` as it comes.
    ///
    /// - The prompt is read in two parts whenever a prefix plan fits it: the fixed prefix, then
    ///   the rest. A saved state stands in for the first part. Reading it the same way with or
    ///   without a saved state keeps the answer the same either way.
    /// - When the prefix is read fresh, its state goes to `onCapturedSnapshot` before any token
    ///   of the user's draft has reached the session.
    /// - When a resident slot took it instead, `savePinned` is called once: right after the first
    ///   words went out, or at the end of a run that sent none, cancelled or not. Copying a state
    ///   out and writing it must hold up neither these first words nor those of the next tone.
    /// - The answer ends at the model's end token (whose text is never sent) or at `maxTokens`,
    ///   which sends `.truncated`.
    ///
    /// Throws `RewriteError.tooLong` for a prompt that doesn't leave room to answer, and
    /// `LlamaSessionError.cancelled` once the session reports its request cancelled. After any
    /// throw the session may be dirty; the next request clears or restores it.
    public static func generate(
        session: any LlamaTokenSession,
        request: LlamaGenerationRequest,
        prefixPlan: LlamaPrefixPlan?,
        existingSnapshot: Data?,
        loadSnapshot: (() -> Data?)? = nil,
        reuseInPlacePrefix: Bool = false,
        residentPrefixSlot: Int? = nil,
        onPrefixReady: (() -> Void)? = nil,
        pinPrefix: (() -> Bool)? = nil,
        savePinned: (() -> Void)? = nil,
        onCapturedSnapshot: ((Data) -> Void)?,
        onEvent: (TextStreamEvent) -> Void
    ) throws -> LlamaGenerationStats {
        var stats = LlamaGenerationStats()
        if session.isCancelled { throw LlamaSessionError.cancelled }
        var unsaved: (() -> Void)?  // set once the prefix is pinned
        func savePinnedOnce() {
            let save = unsaved
            unsaved = nil
            save?()
        }
        defer { savePinnedOnce() }

        let prompt = LlamaChatTemplate.render(request.turns, family: request.family)
        let fullTokens = try session.tokenize(prompt, addSpecial: true, parseSpecial: true)
        stats.promptTokens = fullTokens.count
        let nCtx = session.nCtx
        if let maxNCtx = request.maxExpandableNCtx, maxNCtx > nCtx {
            let desired = fullTokens.count + max(contextMargin + 1, request.maxTokens)
            if desired > nCtx || fullTokens.count >= nCtx - contextMargin {
                throw LlamaSessionError.contextNeedsExpansion(requiredTokens: desired)
            }
        }
        guard fullTokens.count < nCtx - contextMargin else {
            throw RewriteError.tooLong(limit: Rewriter.maxInputCharacters)
        }
        let effectiveMaxTokens = min(request.maxTokens, nCtx - fullTokens.count)
        guard effectiveMaxTokens > 0 else {
            throw RewriteError.tooLong(limit: Rewriter.maxInputCharacters)
        }
        guard !fullTokens.isEmpty else { throw LlamaSessionError.invalidArgument("empty prompt") }

        func prefillTokens(_ tokens: [Int32], sampleNext: Bool) throws -> Int32? {
            let limit = request.prefillChunkLimit
            guard limit > 0, tokens.count > limit else {
                return try session.prefill(tokens, sampleNext: sampleNext)
            }
            var offset = 0
            while offset < tokens.count {
                if session.isCancelled { throw LlamaSessionError.cancelled }
                let end = min(tokens.count, offset + limit)
                let isLast = end == tokens.count
                let sampled = try session.prefill(Array(tokens[offset ..< end]), sampleNext: sampleNext && isLast)
                if isLast { return sampled }
                offset = end
            }
            return nil
        }

        try session.setSampling(
            temperature: request.temperature,
            topP: request.temperature == 0 ? 1.0 : 0.95,
            minP: 0.05,
            topK: request.defaultTopK,
            seed: request.seed,
            logitBiases: LlamaContextPlan.normalizeLogitBiases(request.logitBiases, vocabSize: session.nVocab))

        // Read the prompt: the fixed prefix first (from a saved state when there is one), then
        // the rest, which is where the user's words begin.
        var usedPlan: LlamaPrefixPlan?
        let first: Int32?
        if let plan = prefixPlan, !plan.prefixTokens.isEmpty,
           fullTokens.count > plan.prefixTokens.count, fullTokens.starts(with: plan.prefixTokens)
        {
            let prefix = plan.prefixTokens
            var restored = false
            // Tier 1 (zero-copy in-place trim): on attention-only models (Gemma 4), if seq 0 already
            // holds this exact prefix from the previous request or prewarm, trim the user tail in place.
            if reuseInPlacePrefix && session.supportsPrefixTrim && !session.isDirty && session.nPast >= prefix.count {
                if (try? session.trim(to: prefix.count)) == true, session.nPast == prefix.count, !session.isDirty {
                    restored = true
                    stats.prefixTrimmed = true
                }
            }
            // Tier 2 (resident VRAM/RAM prefix slot): copy seq `slot` -> seq 0 (<0.1 ms, zero
            // PCIe upload and zero disk I/O) for instant multi-tone switching on Gemma 4 & Qwen 3.5.
            if !restored, let slot = residentPrefixSlot, slot >= 1, slot <= session.prefixSlotCount {
                if session.loadPrefixSlot(slot, nPast: prefix.count), session.nPast == prefix.count, !session.isDirty {
                    restored = true
                    stats.prefixSlotHit = true
                }
            }
            // Tier 3 (RAM/disk snapshot restore): lazily load from RAM/disk ONLY when Tiers 1 & 2
            // missed, restore into seq 0, and pin into a resident prefix slot.
            if !restored, let snap = existingSnapshot ?? loadSnapshot?() {
                do {
                    try session.restore(snapshot: snap, nPast: prefix.count)
                    restored = session.nPast == prefix.count && !session.isDirty
                    if restored {
                        if let pinPrefix { _ = pinPrefix() } else { onPrefixReady?() }
                    }
                } catch LlamaSessionError.cancelled {
                    throw LlamaSessionError.cancelled
                } catch {
                    // A saved state that no longer fits: read the prefix again instead.
                    restored = false
                }
                if session.isCancelled { throw LlamaSessionError.cancelled }
            }
            if restored {
                stats.snapshotHit = true
            } else {
                // Tier 4 (fresh prefill): read prefix tokens once, pin into a resident slot if
                // available (deferring disk serialization until after generation so TTFT doesn't
                // pay a synchronous PCIe readback + SHA-256 + disk write), else snapshot inline.
                try session.clear()
                _ = try prefillTokens(prefix, sampleNext: false)
                if session.isCancelled { throw LlamaSessionError.cancelled }
                guard session.nPast == prefix.count, !session.isDirty else { throw LlamaSessionError.stateError }
                // The session holds exactly the prefix: the only moment its state may be saved or pinned.
                let pinned = pinPrefix?() ?? false
                if pinned {
                    unsaved = savePinned
                } else {
                    if let onCapturedSnapshot, let captured = try captureIfPossible(session) {
                        onCapturedSnapshot(captured)
                        stats.snapshotCaptured = true
                    }
                    if pinPrefix == nil { onPrefixReady?() }
                }
            }
            stats.prefixTokens = prefix.count
            usedPlan = plan
            first = try prefillTokens(Array(fullTokens[prefix.count...]), sampleNext: true)
        } else {
            try session.clear()
            first = try prefillTokens(fullTokens, sampleNext: true)
        }
        guard let t0 = first else { throw LlamaSessionError.stateError }

        var assembler = UTF8StreamAssembler()
        var emitted = 0

        /// Sends a token's text. False for the end token, which is never sent.
        func emit(_ token: Int32) -> Bool {
            if session.isEOG(token) { return false }
            emitted += 1
            let text = assembler.push(session.tokenBytes(token))
            if !text.isEmpty {
                onEvent(.text(text))
                savePinnedOnce()
            }
            return true
        }
        /// Flushes held bytes and closes the answer.
        func finish(truncated: Bool) -> LlamaGenerationStats {
            let tail = assembler.finish()
            if !tail.isEmpty { onEvent(.text(tail)) }
            if truncated { onEvent(.truncated) }
            stats.emittedTokens = emitted
            return stats
        }

        guard emit(t0) else { return finish(truncated: false) }
        // Synchronous Token-0 clean stop (e.g. `✓` on Hybrid Edit Fix): skip trailing step()
        // decode so clean drafts return immediately and leave seq 0 clean for instant trim reuse.
        if let stopId = request.stopOnFirstTokenId, Int(t0) == stopId {
            return finish(truncated: false)
        }

        // Prompt lookup: temperature-0 Fix (full maxDraft with AIMD fallback on misses) or eligible
        // Tone (AIMD starting at 4 and ramping up on full accepts, with 32-token sliding-window
        // cooldown & re-probe) on a session that can undo a rejected guess.
        let isFix: Bool
        let isTonePLD: Bool
        if let modeKind = request.modeKind {
            isFix = modeKind.isFix
            let explicitPassthrough = request.cacheKey?.hasPrefix("plain:") == true
                || request.cacheKey?.hasPrefix("custom-fix:") == true
            isTonePLD = modeKind == .tone && !explicitPassthrough
        } else {
            isFix = isFixCacheKey(request.cacheKey)
            isTonePLD = !isFix && isTonePLDCacheKey(request.cacheKey, allowAllTones: request.allowAllTonesPLD)
        }
        let baseMaxDraft = min(request.maxDraft, LlamaContextPlan.defaultMaxDraftCap)
        let isFunnyTone = request.cacheKey?.hasPrefix("funny:") == true
        let toneCap: Int = request.usingGPU
            ? min(baseMaxDraft, tonePLDMaxDraft)
            : min(baseMaxDraft, isFunnyTone ? tonePLDCpuFunnyMaxDraft : tonePLDCpuMaxDraft)
        let maxDraft = isTonePLD ? toneCap : baseMaxDraft
        var currentDraftCap = isTonePLD ? min(maxDraft, tonePLDInitialDraft) : maxDraft
        var recentToneRounds: [(accepted: Int, drafted: Int)] = []
        var tonePauseTokensRemaining = 0
        var matcher: PromptLookupMatcher?
        if !request.pldEnabled {
            stats.pldPassthroughReason = "disabled"
        } else if !isFix && !isTonePLD {
            stats.pldPassthroughReason = "not_fix"
        } else if request.temperature != 0 {
            stats.pldPassthroughReason = "sampling"
        } else if !session.supportsVerify {
            stats.pldPassthroughReason = "verify_unsupported"
        } else if maxDraft < 2 {
            stats.pldPassthroughReason = "max_draft"
        } else if let slice = usedPlan?.extractDraftTokens(from: fullTokens) {
            let source = PromptLookupMatcher.sanitizeLookupSource(slice) {
                session.isControl($0) || session.isEOG($0)
            }
            if source.count >= 2 {
                matcher = PromptLookupMatcher(
                    sourceTokens: source, maxDraft: maxDraft,
                    skipFirstTokenId: isFix ? request.sectionTokenId.flatMap { Int32(exactly: $0) } : nil,
                    chunkDelimiterTokenId: isFix ? request.chunkDelimiterTokenId.flatMap { Int32(exactly: $0) } : nil)
            } else {
                stats.pldPassthroughReason = "short_draft"
            }
        } else {
            stats.pldPassthroughReason = "no_prefix"
        }
        var lookupActive = matcher != nil

        matcher?.recordEmitted(t0)
        var y = t0

        while true {
            if session.isCancelled { throw LlamaSessionError.cancelled }
            if emitted >= effectiveMaxTokens { return finish(truncated: true) }
            let remaining = effectiveMaxTokens - emitted

            // A guess needs room for at least two draft tokens after the one already sampled.
            var proposal: PromptLookupProposal?
            if lookupActive, tonePauseTokensRemaining == 0, remaining - 1 >= 2,
               matcher?.consumeCooldownIfNeeded() == false
            {
                let proposeLimit = min(currentDraftCap, remaining - 1)
                if proposeLimit >= 2 {
                    proposal = matcher?.propose(maxCount: proposeLimit)
                }
            }

            if let proposal {
                var verified: (targets: [Int32], accepted: Int)?
                do {
                    verified = try session.verify(y: y, drafts: proposal.drafts)
                } catch LlamaSessionError.stateError where !session.isDirty {
                    // The session refused to roll back but is untouched: one token at a time
                    // from here on.
                    lookupActive = false
                    stats.pldPassthroughReason = "state_error"
                }
                if let verified {
                    let accepted = verified.accepted
                    let drafted = proposal.drafts.count
                    guard accepted >= 0, accepted <= drafted, verified.targets.count > accepted,
                          verified.targets.prefix(accepted).elementsEqual(proposal.drafts.prefix(accepted))
                    else { throw LlamaSessionError.stateError }
                    stats.pldRounds += 1
                    stats.pldDrafted += drafted
                    stats.pldAccepted += accepted
                    for index in 0 ... accepted {
                        if emitted >= effectiveMaxTokens { return finish(truncated: true) }
                        let token = verified.targets[index]
                        matcher?.recordEmitted(token)
                        guard emit(token) else { return finish(truncated: false) }
                    }
                    matcher?.recordVerifyResult(
                        accepted: accepted, drafted: drafted, matchEnd: proposal.matchEnd)

                    // Tone PLD AIMD draft sizing + sliding-window cooldown & re-probe:
                    // - Fix stays at full `maxDraft` (exact MLX parity and 1-round recovery on typo fixes).
                    // - Tones start at `5`, grow aggressively on 100% full accepts (which skip Qwen 3.5
                    //   GDN checkpoint restore + replay completely), shrink on partial accepts/misses,
                    //   and pause for 32 single steps (rather than permanently dying) if the last 3
                    //   verify rounds accepted <25%, allowing recovery on later verbatim body paragraphs.
                    if isTonePLD {
                        let toneFloor = min(maxDraft, tonePLDInitialDraft)
                        if accepted == drafted {
                            currentDraftCap = min(maxDraft, max(currentDraftCap + 2, currentDraftCap * 2))
                        } else if accepted * 2 >= drafted {
                            currentDraftCap = max(toneFloor, min(maxDraft, accepted + 1))
                        } else {
                            currentDraftCap = toneFloor
                        }

                        if accepted > 0 && stats.pldPassthroughReason == "low_accept_cooldown" {
                            stats.pldPassthroughReason = nil
                        }
                        recentToneRounds.append((accepted, drafted))
                        if recentToneRounds.count > 3 {
                            recentToneRounds.removeFirst()
                        }
                        if recentToneRounds.count >= 3 {
                            let winAccepted = recentToneRounds.reduce(0) { $0 + $1.accepted }
                            let winDrafted = recentToneRounds.reduce(0) { $0 + $1.drafted }
                            if winDrafted > 0 && Double(winAccepted) / Double(winDrafted) < 0.25 {
                                tonePauseTokensRemaining = Self.tonePLDSlidingWindowCooldownTokens
                                recentToneRounds.removeAll()
                                currentDraftCap = toneFloor
                                if stats.pldDrafted > 0 && Double(stats.pldAccepted) / Double(stats.pldDrafted) < 0.25 {
                                    stats.pldPassthroughReason = "low_accept_cooldown"
                                }
                            }
                        }
                    }
                    y = verified.targets[accepted]
                    continue
                }
            }

            let next = try session.step(y)
            if tonePauseTokensRemaining > 0 {
                tonePauseTokensRemaining -= 1
                if tonePauseTokensRemaining == 0 {
                    recentToneRounds.removeAll()
                    currentDraftCap = min(maxDraft, tonePLDInitialDraft)
                }
            }
            matcher?.recordSingleStep()
            matcher?.recordEmitted(next)
            guard emit(next) else { return finish(truncated: false) }
            y = next
        }
    }

    /// The session's state, or nil when saving it failed but left the session usable: a missing
    /// saved state only costs time on the next request, so it must not fail this one.
    private static func captureIfPossible(_ session: any LlamaTokenSession) throws -> Data? {
        do {
            return try session.snapshot()
        } catch LlamaSessionError.cancelled {
            throw LlamaSessionError.cancelled
        } catch {
            if session.isDirty || session.isCancelled { throw error }
            return nil
        }
    }
}
