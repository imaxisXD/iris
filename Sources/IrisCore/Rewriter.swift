import Foundation
#if canImport(NaturalLanguage)
import NaturalLanguage
#endif

/// An event emitted by a streaming generator that also reports length-cap truncation.
public enum TextStreamEvent: Equatable, Sendable {
    case text(String)
    /// Generation stopped because it hit `maxTokens` rather than EOS.
    case truncated
}

/// Anything that can turn chat turns into streamed text. The MLX and llama.cpp engines conform;
/// tests use a fake.
public protocol TextGenerator: Sendable {
    /// Streams text deltas plus an explicit `.truncated` notification when generation hits
    /// `maxTokens`. `cacheKey` names the fixed part of the prompt so a generator can reuse its
    /// prefill across requests; `logitBiases` and `sectionTokenId` tune Hybrid Edit-only Fix.
    func stream(
        _ turns: [PromptTurn],
        temperature: Float,
        maxTokens: Int,
        cacheKey: String?,
        logitBiases: [(Int, Float)],
        sectionTokenId: Int?
    ) -> AsyncThrowingStream<TextStreamEvent, Error>
    /// Streams text deltas for a structured `GenerationRequest` carrying explicit decode hints
    /// and scheduling priority. Defaults to forwarding to the legacy `stream(_:temperature:...)`.
    func stream(_ request: GenerationRequest) -> AsyncThrowingStream<TextStreamEvent, Error>
    /// Gets the generator ready (loaded into memory) before the timed part of a request starts.
    func ensureReady() async throws
    /// Prefills the fixed part of a prompt ahead of time.
    func prewarm(_ turns: [PromptTurn], cacheKey: String) async
}

public extension TextGenerator {
    func stream(_ request: GenerationRequest) -> AsyncThrowingStream<TextStreamEvent, Error> {
        stream(
            request.turns,
            temperature: request.temperature,
            maxTokens: request.maxTokens,
            cacheKey: request.cacheKey,
            logitBiases: request.hints.logitBiases,
            sectionTokenId: request.hints.sectionTokenId
        )
    }

    /// Convenience stream of plain text deltas (used by evals and callers without logit biases).
    func stream(_ turns: [PromptTurn], temperature: Float, maxTokens: Int, cacheKey: String?) -> AsyncThrowingStream<String, Error> {
        let events = stream(turns, temperature: temperature, maxTokens: maxTokens, cacheKey: cacheKey, logitBiases: [], sectionTokenId: nil)
        return AsyncThrowingStream { continuation in
            let task = Task {
                do {
                    for try await event in events {
                        if case .text(let piece) = event {
                            continuation.yield(piece)
                        }
                    }
                    continuation.finish()
                } catch {
                    continuation.finish(throwing: error)
                }
            }
            continuation.onTermination = { _ in task.cancel() }
        }
    }
    func ensureReady() async throws {}
    func prewarm(_ turns: [PromptTurn], cacheKey: String) async {}
}

public struct RewriteResult: Equatable, Sendable {
    public let mode: Mode
    public let original: String
    public let text: String
    public let segments: [WordDiff.Segment]
    /// How much a proofread changed: set for Fix, nil for tones and for a translation (which
    /// has nothing in common with the draft to measure).
    public let verdict: FixGuard.Verdict.Kind?
    /// The draft was mostly another language: Fix translated it, and a tone wrote it in English.
    public let translated: Bool
    /// The lines of the draft's list that aren't in the answer, when that's most of them
    /// (`MissingList`), or a good part of its sentences (`MissingText`): worth a look before it's pasted.
    public let lostLines: LostLines?
    public let latencyMs: Int

    public init(mode: Mode, original: String, text: String, segments: [WordDiff.Segment],
                verdict: FixGuard.Verdict.Kind?, translated: Bool = false, lostLines: LostLines? = nil, latencyMs: Int) {
        self.mode = mode
        self.original = original
        self.text = text
        self.segments = segments
        self.verdict = verdict
        self.translated = translated
        self.lostLines = lostLines
        self.latencyMs = latencyMs
    }

    /// Words changed, counted the way `FixGuard` judges a fix ("fixed 3 words").
    public var changedWords: Int { FixGuard.changedWords(in: segments) }
}

/// Whatever answers a check: the model through `Rewriter`, or a stand-in that answers without
/// it (canned answers for the panel check, none at all for the self-check).
public protocol Checker: Sendable {
    /// Whether answers wait on the model loading, so the panel says it's waking up.
    var usesModel: Bool { get }
    /// `retry`: the user asked for another version, so sample more freely; a repeat of the
    /// deterministic answer would look like nothing happened.
    func run(_ text: String, mode: Mode, retry: Bool) -> AsyncThrowingStream<RewriteEvent, Error>
    /// Gets ready for a check in `mode` ahead of time (load, prefill). Nothing for stand-ins.
    func prewarm(mode: Mode) async
}

public extension Checker {
    var usesModel: Bool { false }
    func prewarm(mode: Mode) async {}

    /// The finished answer, without the text as it streams.
    func check(_ text: String, mode: Mode) async throws -> RewriteResult {
        for try await event in run(text, mode: mode, retry: false) {
            if case .finished(let result) = event { return result }
        }
        throw CancellationError()
    }
}

public enum RewriteEvent: Equatable, Sendable {
    /// Growing token stream update (tones, translations, unmarked Fix).
    case partial(String)
    /// Full-document in-place patch update (marked / windowed Hybrid Edit-only Fix).
    case partialPatch(String)
    case finished(RewriteResult)
}

public enum RewriteError: Error, Equatable, LocalizedError {
    case emptyInput
    case tooLong(limit: Int)
    case lostProtectedText
    /// The answer stopped before its end, or left out some of what the writer wrote.
    case incomplete
    case emptyOutput
    case timedOut
    /// The model answered something other than the message (reasoning, an explanation),
    /// typically because the input isn't a message at all ("sdsaiofsi").
    case offTask

    /// The words people see for it (`ProblemNote`), for anything that prints the error.
    public var errorDescription: String? { ProblemNote(self).detail }
}

/// Token timestamps and the watchdog must use the same time source.
protocol StreamClock: Clock where Instant == ContinuousClock.Instant {}
extension ContinuousClock: StreamClock {}

/// Protect -> generate -> restore -> guard. One pipeline for Fix and for tones;
/// only the prompt, temperature, and the guard differ.
public struct Rewriter: Checker {
    public let generator: any TextGenerator
    public let protector: Protector
    /// The writer's own style rules, followed by every tone (Fix only corrects mistakes).
    public let styleRules: [String]
    /// Decides whether a draft is mostly another language, so Fix translates it with
    /// `Prompts.translateTurns` instead of proofreading. Gets the masked text, so mentions,
    /// links and glossary words are placeholders. The app passes LanguageCheck.
    let isForeign: (@Sendable (String) async -> Bool)?
    /// Fix wire protocol: `.plain` for v0.7.0 / Gemma models; `.hybridEdit` for v0.8.0 Qwen models.
    public let fixProtocol: FixProtocol
    /// Scales the per-attempt time limit. Tests shrink it; CPU engines raise it.
    public var timeLimitScale: Double = 1
    var streamClock: any StreamClock = ContinuousClock()
    /// Minimum milliseconds between streamed partial callbacks (coalesces burst tokens).
    public var partialIntervalMs: Int = 16

    public init(generator: any TextGenerator, glossary: [String] = [], styleRules: [String] = [],
                isForeign: (@Sendable (String) async -> Bool)? = nil,
                fixProtocol: FixProtocol = .plain,
                timeLimitScale: Double = 1,
                partialIntervalMs: Int = 16) {
        self.generator = generator
        self.fixProtocol = fixProtocol
        self.protector = Protector(glossary: glossary)
        self.styleRules = styleRules
        self.isForeign = isForeign
        self.timeLimitScale = timeLimitScale
        self.partialIntervalMs = max(0, partialIntervalMs)
    }

    public var usesModel: Bool { true }

    public func run(_ text: String, mode: Mode, retry: Bool = false) -> AsyncThrowingStream<RewriteEvent, Error> {
        run(text, mode: mode, retry: retry, priority: .foreground)
    }

    public func run(
        _ text: String,
        mode: Mode,
        retry: Bool = false,
        priority: GenerationPriority
    ) -> AsyncThrowingStream<RewriteEvent, Error> {
        AsyncThrowingStream { continuation in
            let task = Task {
                do {
                    let result = try await performInternal(text, mode: mode, retry: retry, priority: priority) { partial, isPatch in
                        continuation.yield(isPatch ? .partialPatch(partial) : .partial(partial))
                    }
                    continuation.yield(.finished(result))
                    continuation.finish()
                } catch {
                    continuation.finish(throwing: error)
                }
            }
            continuation.onTermination = { _ in task.cancel() }
        }
    }

    /// Longest text checked in one go. Chat messages are far shorter; this keeps a pasted
    /// document from tying up the model for minutes.
    public static let maxInputCharacters = 6000
    /// Upper bound on Unicode scalars so combining-mark/Zalgo text can't smuggle far more
    /// scalars and tokens past the grapheme-cluster limit above.
    static let maxInputScalars = maxInputCharacters * 4

    /// Starts loading the model and prefilling this mode's fixed prompt, so the request
    /// that follows only pays for the user's own words.
    public func prewarm(mode: Mode) async {
        let editFix = mode.isFix && fixProtocol.editConfig != nil
        let turns = Self.turns(for: "x", mode: mode, styleRules: styleRules, editFix: editFix)
        let addon = editFix ? fixProtocol.addon(for: .editFix) : nil
        await generator.prewarm(turns, cacheKey: Self.cacheKey(for: turns, mode: mode, editFix: editFix, addon: addon))
    }

    static func turns(for body: String, mode: Mode, styleRules: [String] = [],
                      editFix: Bool = false, markedChunks: [FixChunk]? = nil) -> [PromptTurn] {
        mode.isFix
            ? Prompts.fixTurns(for: body, editFix: editFix, markedChunks: markedChunks)
            : Prompts.toneTurns(for: body, mode: mode, styleRules: styleRules)
    }

    /// Names the fixed part of the prompt: the mode (or `"translate"` when translating, `"fix-v2"`
    /// for Hybrid Edit-only Fix) plus a hash of every turn before the user's text, so editing a
    /// tone's instruction invalidates its cache, translations stay off verbatim Fix PLD, and
    /// v0.7.0 / v0.8.0 Fix slots never collide. `addon`: read with this add-on, which ends the
    /// name (`FixAddon.named(in:)` reads it back).
    public static func cacheKey(for turns: [PromptTurn], mode: Mode, translating: Bool = false, editFix: Bool = false,
                                addon: FixAddon? = nil) -> String {
        var hash: UInt64 = 0xcbf2_9ce4_8422_2325
        for turn in turns.dropLast() {
            for byte in (turn.role.rawValue + "\u{1}" + turn.content).utf8 {
                hash = (hash ^ UInt64(byte)) &* 0x100_0000_01b3
            }
        }
        let prefix: String
        if translating {
            prefix = "translate"
        } else if editFix && mode.isFix {
            prefix = "fix-v2"
        } else {
            prefix = mode.id
        }
        return "\(prefix):\(String(hash, radix: 16))\(addon?.mark ?? "")"
    }

    /// Time allowed for the first token once the model is loaded (covers prompt evaluation):
    /// a fixed allowance plus a per-token budget. Loading is never counted.
    static func deadline(maxTokens: Int, mode: Mode) -> Duration {
        .milliseconds((mode.isFix ? 4000 : 6000) + maxTokens * 45)
    }

    /// Maximum silence between streamed tokens once output has started: long enough for a
    /// slow CPU to finish a token, short enough that a hung model still fails promptly.
    static func stallTimeout(scale: Double) -> Duration {
        let raw = Duration.seconds(12) * scale
        return scale >= 1 ? min(raw, .seconds(20)) : raw
    }

    /// Outer cap on a single attempt even while tokens keep arriving, so a runaway stream
    /// never hangs forever.
    static func hardCap(maxTokens: Int, mode: Mode, scale: Double) -> Duration {
        deadline(maxTokens: maxTokens, mode: mode) * (scale * 4)
    }

    /// One go at an answer.
    struct Attempt {
        /// Fix only: the second go, without part numbers.
        var isFallback = false
        var temperature: Float
        /// Room for the answer: the usual (`Prompts.maxTokens`), or what a cut-off one is given instead.
        var limit: Int?
        /// UTF-8 bytes already on screen from the go that was cut off. Nothing is shown until this one
        /// is past them, so the text people are reading never starts over.
        var shown = 0

        /// What to try after this go was cut off at `limit`, having written `written`: the same with more
        /// room, then the `rest`. When more room can't bring the end (it had more already, or there's
        /// none), another go would stop in the same place and only keep the writer waiting, unless this
        /// one numbered its parts or was saying the same thing over and over.
        func afterCut(at limit: Int, marked: Bool = false, written: String, draft: String, rest: [Attempt]) -> [Attempt] {
            if Circles.end(written, draft: draft) { return rest }
            guard self.limit == nil, let more = Prompts.moreTokens(than: limit, for: draft) else { return marked ? rest : [] }
            var next = self
            (next.limit, next.shown) = (more, written.utf8.count)
            return [next] + rest
        }
    }

    /// Adapts partial emit cadence for long outputs: keeps 16 ms responsiveness on short drafts
    /// while easing to 33 ms once output exceeds 800 UTF-8 bytes; preserves larger intervals
    /// (e.g. Windows 90 ms / 120 ms light mode).
    static func effectivePartialInterval(base: Duration, currentUTF8Bytes: Int) -> Duration {
        if currentUTF8Bytes > 800 && base < .milliseconds(33) {
            return .milliseconds(33)
        }
        return base
    }

    /// Returns the largest valid UTF-8 scalar boundary byte offset `<= min(a.utf8.count, b.utf8.count)`
    /// where `a` and `b` have identical prefix bytes, guaranteeing `a[..<offset] + b[offset...] == b`.
    public static func commonPrefixUTF8Offset(_ a: String, _ b: String) -> Int {
        var aStr = a
        var bStr = b
        return aStr.withUTF8 { ab in
            bStr.withUTF8 { bb in
                let limit = min(ab.count, bb.count)
                var i = 0
                while i < limit && ab[i] == bb[i] {
                    i += 1
                }
                while i > 0
                    && ((i < ab.count && (ab[i] & 0xC0) == 0x80)
                        || (i < bb.count && (bb[i] & 0xC0) == 0x80))
                {
                    i -= 1
                }
                return i
            }
        }
    }

    public func perform(
        _ text: String,
        mode: Mode,
        retry: Bool = false,
        priority: GenerationPriority = .foreground,
        onPartial: @escaping @Sendable (String) -> Void
    ) async throws -> RewriteResult {
        try await performInternal(text, mode: mode, retry: retry, priority: priority) { partial, _ in
            onPartial(partial)
        }
    }

    private func performInternal(
        _ text: String, mode: Mode, retry: Bool, priority: GenerationPriority,
        onPartial: @escaping @Sendable (_ text: String, _ isPatch: Bool) -> Void
    ) async throws -> RewriteResult {
        guard !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { throw RewriteError.emptyInput }
        guard text.count <= Self.maxInputCharacters, text.unicodeScalars.count <= Self.maxInputScalars else {
            throw RewriteError.tooLong(limit: Self.maxInputCharacters)
        }

        let editCfg = mode.isFix ? fixProtocol.editConfig : nil
        let masked = protector.mask(text, maskEditMarkers: editCfg != nil)
        // A pasted function, or only a link: there's no writing in it to fix or change the tone of.
        if masked.isAllProtected {
            return RewriteResult(mode: mode, original: text, text: text, segments: [.same(text)],
                                 verdict: mode.isFix ? .unchanged : nil, latencyMs: 0)
        }
        let body = FixGuard.fastTrimWhitespace(masked.text)
        let trimmedDraft = FixGuard.fastTrimWhitespace(text)
        // A tone writes English whatever it's given; Fix has to be told to translate.
        // Overlap the language check with generation for tones, and overlap it with `ensureReady()`
        // on Fix so `LanguageCheck` never serializes ahead of model load/warmup.
        let readyTask: Task<Void, Error> = Task { try await generator.ensureReady() }
        defer { readyTask.cancel() }
        let foreignTask: Task<Bool, Never>? = isForeign.map { check in Task { await check(body) } }
        defer { foreignTask?.cancel() }
        let fixForeign = mode.isFix ? await (foreignTask?.value ?? false) : false
        let translating = mode.isFix && fixForeign
        let useEditFix = mode.isFix && !translating && editCfg != nil
        let baseTurns = translating
            ? Prompts.translateTurns(for: body)
            : Self.turns(for: body, mode: mode, styleRules: styleRules, editFix: useEditFix)
        let addon = mode.isFix ? fixProtocol.addon(for: translating ? .translate : .editFix) : nil
        let cacheKey = Self.cacheKey(for: baseTurns, mode: mode, translating: translating, editFix: useEditFix, addon: addon)

        try await readyTask.value
        let started = Date()

        let editChunks: [FixChunk] = useEditFix ? FixChunker.split(body) : []
        if let editCfg, useEditFix {
            let shouldWindow = editChunks.count > FixChunker.maxChunks
                || (body.count > 3600 && FixChunker.splitRaw(body).count > FixChunker.maxChunks)
            if shouldWindow {
                let windows = FixChunker.splitWindows(body)
                if windows.count >= 2 {
                    return try await performWindowedEditFix(
                        windows: windows, masked: masked, originalText: text, retry: retry,
                        priority: priority, editCfg: editCfg, cacheKey: cacheKey, started: started,
                        onPartial: onPartial
                    )
                }
            }
        }

        // Fix and trained tones start deterministic; a second attempt gets a little randomness so
        // it can differ. "Try again" samples more freely from the start.
        let temperatures: [Float] = switch (mode.isFix, retry) {
        case (true, false): [0, 0.3]
        case (true, true): [0.6, 0.6]
        case (false, false): [0, 0.3]
        case (false, true): [0.95, 0.95]
        }
        var restored: String?
        var offTask = false, lostText = false, incomplete = false
        let canMarkEdit = useEditFix && editChunks.count >= 2 && editChunks.count <= FixChunker.maxChunks

        var attempts = temperatures.enumerated().map { Attempt(isFallback: $0 > 0, temperature: $1) }
        while !attempts.isEmpty {
            let attempt = attempts.removeFirst(), baseTemperature = attempt.temperature
            if let editCfg, useEditFix {
                // Attempt 0 uses Hybrid Edit-only Fix (1-chunk plain or >=2-chunk §1..§n);
                // Attempt 1 falls back to trained unmarked plain Fix on the exact same warm fix-v2 slot
                // with both ✓ (+ aliases) and § hard-banned. Keep temperature=0 when switching from
                // marked -> unmarked so Prompt Lookup Decoding (PLD) stays active on fallback!
                let isFallback = attempt.isFallback
                let marked = !isFallback && canMarkEdit
                let overMaxChunks = editChunks.count > FixChunker.maxChunks
                let temperature: Float = (isFallback && canMarkEdit && !retry) ? 0 : baseTemperature
                let attemptMaxTokens = attempt.limit ?? Prompts.maxTokens(for: body, mode: mode, markedEditFix: marked)
                let attemptTurns = Prompts.fixTurns(
                    for: body, editFix: true, markedChunks: marked ? editChunks : nil
                )
                let suppressCheck = retry || isFallback || overMaxChunks
                let biases = editCfg.logitBiases(
                    marked: marked,
                    suppressCheck: suppressCheck,
                    suppressSection: !marked
                )
                let request = GenerationRequest(
                    turns: attemptTurns,
                    temperature: temperature,
                    maxTokens: attemptMaxTokens,
                    cacheKey: cacheKey,
                    hints: DecodeHints(
                        modeKind: .editFix,
                        logitBiases: biases,
                        sectionTokenId: marked ? editCfg.sectionTokenId : nil,
                        stopOnFirstTokenId: suppressCheck ? nil : editCfg.checkTokenId,
                        addon: addon
                    ),
                    priority: priority
                )
                let restorerLock = NSLock()
                nonisolated(unsafe) var streamRestorer = Protector.StreamRestorer(masked: masked)
                let (outcome, written, wasCut) = try await generateEditFixWithDeadline(
                    request,
                    original: body, chunks: editChunks, marked: marked, shown: attempt.shown,
                    firstTokenTimeout: Self.deadline(maxTokens: attemptMaxTokens, mode: mode) * timeLimitScale,
                    stallTimeout: Self.stallTimeout(scale: timeLimitScale),
                    hardCap: Self.hardCap(maxTokens: attemptMaxTokens, mode: mode, scale: timeLimitScale)
                ) { partialMerged, isPatch in
                    let partialCleaned = Self.answer(in: partialMerged, mode: mode, trimmedDraft: trimmedDraft, originalDraft: text)
                    if !partialCleaned.isEmpty && !FixEditStreamParser.containsProtocolMarker(partialCleaned) {
                        let restoredPartial: String = masked.originals.isEmpty
                            ? partialCleaned
                            : (isPatch
                                ? protector.restoringWhatsThere(partialCleaned, from: masked)
                                : restorerLock.withLock { streamRestorer.restore(partialCleaned) })
                        onPartial(restoredPartial, isPatch)
                    }
                }
                if wasCut {
                    guard marked || !Self.isOffTask(written, input: body, mode: mode) else {
                        offTask = true
                        continue
                    }
                    incomplete = true
                    attempts = attempt.afterCut(
                        at: attemptMaxTokens, marked: marked, written: written, draft: body, rest: attempts)
                    continue
                }
                var cleaned: String
                switch outcome {
                case .clean:
                    if isFallback || retry { continue }
                    cleaned = body
                case .edited(let merged, _):
                    cleaned = Self.answer(in: merged, mode: mode, trimmedDraft: trimmedDraft, originalDraft: text)
                    if cleaned == "✓" {
                        if isFallback || retry { continue }
                        cleaned = body
                    } else if FixEditStreamParser.containsProtocolMarker(cleaned) {
                        // Protector masked every literal ✓/✔/✅/§ in the draft, so any marker
                        // surviving `Self.answer` (e.g. `<think>…</think>✓` leak or `§3 …` on a
                        // 24-chunk unmarked draft) is a protocol leak and must trigger fallback.
                        continue
                    }
                case .malformed:
                    continue
                }
                guard !cleaned.isEmpty else { continue }
                guard !Self.isOffTask(cleaned, input: body, mode: mode) else {
                    offTask = true
                    continue
                }
                guard let whole = WholeFix.keeping(body, in: cleaned) else {
                    incomplete = true
                    continue
                }
                cleaned = FixGuard.capitalizingI(whole)
                if let value = try? protector.restore(cleaned, from: masked) {
                    restored = value
                    break
                }
                lostText = true
                continue
            }

            let maxTokens = attempt.limit ?? Prompts.maxTokens(for: body, mode: mode)
            let modeKind: GenerationModeKind = translating ? .translate : (mode.isFix ? .fix : .tone)
            let request = GenerationRequest(
                turns: baseTurns,
                temperature: baseTemperature,
                maxTokens: maxTokens,
                cacheKey: cacheKey,
                hints: DecodeHints(modeKind: modeKind, addon: addon),
                priority: priority
            )
            let pipelineLock = NSLock()
            nonisolated(unsafe) var pipeline = StreamingPartialPipeline(
                mode: mode, trimmedDraft: trimmedDraft, originalDraft: text, masked: masked
            )
            let (output, wasCut) = try await generateWithDeadline(
                request, draft: body, shown: attempt.shown,
                firstTokenTimeout: Self.deadline(maxTokens: maxTokens, mode: mode) * timeLimitScale,
                stallTimeout: Self.stallTimeout(scale: timeLimitScale),
                hardCap: Self.hardCap(maxTokens: maxTokens, mode: mode, scale: timeLimitScale)
            ) { fullOutput, delta in
                let restoredPartial = pipelineLock.withLock {
                    pipeline.process(fullOutput: fullOutput, delta: delta)
                }
                onPartial(restoredPartial, false)
            }
            var cleaned = Self.answer(in: output, mode: mode, trimmedDraft: trimmedDraft, originalDraft: text)
            guard !cleaned.isEmpty else { continue }
            guard !Self.isOffTask(cleaned, input: body, mode: mode) else {
                offTask = true
                continue
            }
            // Half an answer is never one: it stops mid-sentence, and what came after is gone.
            if wasCut {
                incomplete = true
                attempts = attempt.afterCut(at: maxTokens, written: output, draft: body, rest: attempts)
                continue
            }
            if mode.isFix, !translating {
                guard let whole = WholeFix.keeping(body, in: cleaned) else {
                    incomplete = true
                    continue
                }
                cleaned = FixGuard.capitalizingI(whole)
            }
            if let value = try? protector.restore(cleaned, from: masked) {
                restored = value
                break
            }
            lostText = true
        }
        guard let finalText = restored else {
            if lostText { throw RewriteError.lostProtectedText }
            if incomplete { throw RewriteError.incomplete }
            throw offTask ? RewriteError.offTask : RewriteError.emptyOutput
        }

        let latency = Int(Date().timeIntervalSince(started) * 1000)
        if mode.isFix, !translating {
            let verdict = FixGuard.evaluate(original: text, corrected: Self.guarded(finalText, original: text))
            return RewriteResult(mode: mode, original: text, text: verdict.text, segments: verdict.segments,
                                 verdict: verdict.kind, latencyMs: latency)
        }
        // A tone, or a translation: no verdict, none of the model's own dashes or emoji, and the
        // writer's number where the model wrote another.
        let toned = FixGuard.preservingOuterWhitespace(
            of: text, in: ToneNumbers.keepingNumbers(of: text, in: FixGuard.replacingAddedDashes(
                in: FixGuard.removingAddedEmoji(from: finalText, keeping: text), keeping: text)))
        let foreign = mode.isFix ? fixForeign : await (foreignTask?.value ?? false)
        let lost = !foreign && MissingList.keepsEverything(mode) ? MissingList.lost(from: toned, of: text) ?? MissingText.lost(from: toned, of: text) : nil
        return RewriteResult(mode: mode, original: text, text: toned, segments: WordDiff.diff(text, toned),
                             verdict: nil, translated: foreign, lostLines: lost, latencyMs: latency)
    }

    /// A Fix as the writer sees it: none of the model's own dashes, and every number the writer's.
    static func guarded(_ fixed: String, original: String) -> String {
        let answer = NumberGuard.keepingNumbers(of: original, in: FixGuard.replacingAddedDashes(in: fixed, keeping: original))
        #if canImport(NaturalLanguage)
        return keepingFrenchSpacing(of: original, in: answer)
        #else
        return answer
        #endif
    }

    #if canImport(NaturalLanguage)
    /// Only a mark shared by the draft and the fix can reclaim its original space.
    private static func keepingFrenchSpacing(of original: String, in answer: String) -> String {
        let spaces = " \u{00a0}\u{202f}"
        guard original != answer, original.contains("?") || original.contains("!"),
              spaces.contains(where: { original.contains("\($0)?") || original.contains("\($0)!") }) else { return answer }
        var draft = "", fixed = ""
        var inserted = Set<Character>()
        var restored = false
        for segment in WordDiff.diff(original, answer) {
            switch segment {
            case .removed(let text):
                draft += text
            case .added(let text):
                fixed += text
                inserted.formUnion(text.filter { $0 == "?" || $0 == "!" })
            case .same(let text):
                // With two questions in place of one, the diff can match the second
                // question mark to the first. Leave its spacing alone.
                if let mark = text.first, mark == "?" || mark == "!", !inserted.contains(mark),
                   let gap = draft.last, spaces.contains(gap),
                   let last = fixed.last, last != gap, last != "?", last != "!",
                   !last.isWhitespace || spaces.contains(last), endsInFrench(draft), endsInFrench(fixed) {
                    if spaces.contains(last) { fixed.removeLast() }
                    fixed.append(gap)
                    restored = true
                }
                if !inserted.isEmpty, text.contains(where: { ".!?".contains($0) || $0.isNewline }) {
                    inserted.removeAll()
                }
                draft += text
                fixed += text
            }
        }
        return restored ? fixed : answer
    }

    private static func endsInFrench(_ draft: String) -> Bool {
        let context = String(draft.suffix(256))
        let sentences = NLTokenizer(unit: .sentence)
        sentences.string = context
        let range = sentences.tokenRange(at: context.index(before: context.endIndex))
        let sentence = String(context[range])
        guard NLLanguageRecognizer.dominantLanguage(for: sentence) == .french else { return false }
        // A single word like “Impossible” can also end a message in English.
        return range.lowerBound == context.startIndex || FixGuard.wordCount(sentence) > 1
            || NLLanguageRecognizer.dominantLanguage(for: context) == .french
    }
    #endif

    /// Runs sequential paragraph/line-aligned Hybrid Edit-only Fix windows on the same warm
    /// `fix-v2:<hash>` KV slot so 21+ line and long multi-paragraph drafts emit `✓` (1 token) on
    /// clean windows and only edited `§k` chunks on dirty windows, emitting `.partialPatch` updates.
    private func performWindowedEditFix(
        windows: [FixWindow],
        masked: Protector.Masked,
        originalText: String,
        retry: Bool,
        priority: GenerationPriority,
        editCfg: EditFixConfig,
        cacheKey: String,
        started: Date,
        onPartial: @escaping @Sendable (_ text: String, _ isPatch: Bool) -> Void
    ) async throws -> RewriteResult {
        let stateLock = NSLock()
        nonisolated(unsafe) var windowTexts = windows.map(\.raw)
        var anySucceeded = false
        var anyOffTask = false
        var anyLostText = false
        var anyIncomplete = false

        @Sendable func emitDocumentPatch(windowIndex: Int, windowRaw: String) {
            let joined: String = stateLock.withLock {
                var snap = windowTexts
                snap[windowIndex] = windowRaw
                return snap.joined()
            }
            let restoredDoc = masked.originals.isEmpty
                ? joined
                : protector.restoringWhatsThere(joined, from: masked)
            if !restoredDoc.isEmpty && !FixEditStreamParser.containsProtocolMarker(restoredDoc) {
                onPartial(restoredDoc, true)
            }
        }

        for (wIdx, win) in windows.enumerated() {
            try Task.checkCancellation()
            let winTrimmed = FixGuard.fastTrimWhitespace(win.raw)
            let winMarked0 = win.chunks.count >= 2 && win.chunks.count <= FixChunker.maxChunks
            let winShown = masked.originals.isEmpty
                ? Set<Int>()
                : Protector.placeholderIndices(in: win.raw, maxIndex: masked.originals.count)
            // Keep temperature=0 when falling back from marked -> unmarked so PLD stays active.
            var attempts = [
                Attempt(temperature: retry ? 0.6 : 0),
                Attempt(isFallback: true, temperature: retry ? 0.6 : (winMarked0 ? 0 : 0.3)),
            ]

            var accepted = false
            var winOffTask = false
            var winLostText = false
            var winIncomplete = false

            while !attempts.isEmpty {
                try Task.checkCancellation()
                let plan = attempts.removeFirst()
                let isFallback = plan.isFallback
                let marked = winMarked0 && !isFallback
                let winMaxTokens = plan.limit ?? Prompts.maxTokens(for: winTrimmed, mode: .fix, markedEditFix: marked)
                let turns = Prompts.fixTurns(
                    for: winTrimmed, editFix: true, markedChunks: marked ? win.chunks : nil
                )
                let suppressCheck = retry || isFallback
                let biases = editCfg.logitBiases(
                    marked: marked,
                    suppressCheck: suppressCheck,
                    suppressSection: !marked
                )
                let request = GenerationRequest(
                    turns: turns,
                    temperature: plan.temperature,
                    maxTokens: winMaxTokens,
                    cacheKey: cacheKey,
                    hints: DecodeHints(
                        modeKind: .editFix,
                        logitBiases: biases,
                        sectionTokenId: marked ? editCfg.sectionTokenId : nil,
                        stopOnFirstTokenId: suppressCheck ? nil : editCfg.checkTokenId,
                        addon: FixAddon.named(in: cacheKey)
                    ),
                    priority: priority
                )
                let (outcome, written, wasCut) = try await generateEditFixWithDeadline(
                    request,
                    original: win.raw, chunks: win.chunks, marked: marked, shown: plan.shown,
                    firstTokenTimeout: Self.deadline(maxTokens: winMaxTokens, mode: .fix) * timeLimitScale,
                    stallTimeout: Self.stallTimeout(scale: timeLimitScale),
                    hardCap: Self.hardCap(maxTokens: winMaxTokens, mode: .fix, scale: timeLimitScale)
                ) { partialWin, isPatch in
                    guard marked && isPatch else { return }
                    let partialCleaned = Self.answer(
                        in: partialWin, mode: .fix, trimmedDraft: winTrimmed, originalDraft: win.raw
                    )
                    guard !partialCleaned.isEmpty && !FixEditStreamParser.containsProtocolMarker(partialCleaned) else {
                        return
                    }
                    let preserved = FixGuard.preservingOuterWhitespace(of: win.raw, in: partialCleaned)
                    emitDocumentPatch(windowIndex: wIdx, windowRaw: preserved)
                }

                if wasCut {
                    guard marked || !Self.isOffTask(written, input: winTrimmed, mode: .fix) else {
                        winOffTask = true
                        continue
                    }
                    winIncomplete = true
                    attempts = plan.afterCut(
                        at: winMaxTokens, marked: marked, written: written, draft: winTrimmed, rest: attempts)
                    continue
                }
                var cleaned = ""
                switch outcome {
                case .clean:
                    if isFallback || retry { continue }
                    accepted = true
                case .edited(let merged, _):
                    cleaned = Self.answer(in: merged, mode: .fix, trimmedDraft: winTrimmed, originalDraft: win.raw)
                    if cleaned == "✓" {
                        if isFallback || retry { continue }
                        accepted = true
                    } else if FixEditStreamParser.containsProtocolMarker(cleaned) {
                        continue
                    }
                case .malformed:
                    continue
                }
                if accepted { break }
                guard !cleaned.isEmpty else { continue }
                guard !Self.isOffTask(cleaned, input: winTrimmed, mode: .fix) else {
                    winOffTask = true
                    continue
                }
                guard let whole = WholeFix.keeping(winTrimmed, in: cleaned) else {
                    winIncomplete = true
                    continue
                }
                cleaned = FixGuard.capitalizingI(whole)
                guard Protector.preservesPlaceholders(cleaned, expected: winShown, maxIndex: masked.originals.count) else {
                    winLostText = true
                    continue
                }
                let finalWin = FixGuard.preservingOuterWhitespace(of: win.raw, in: cleaned)
                let changed: Bool = stateLock.withLock {
                    let prev = windowTexts[wIdx]
                    windowTexts[wIdx] = finalWin
                    return finalWin != prev
                }
                if changed {
                    emitDocumentPatch(windowIndex: wIdx, windowRaw: finalWin)
                }
                accepted = true
                break
            }

            if accepted {
                anySucceeded = true
            } else {
                anyOffTask = anyOffTask || winOffTask
                anyLostText = anyLostText || winLostText
                anyIncomplete = anyIncomplete || winIncomplete
            }
        }

        guard anySucceeded else {
            if anyLostText { throw RewriteError.lostProtectedText }
            if anyIncomplete { throw RewriteError.incomplete }
            throw anyOffTask ? RewriteError.offTask : RewriteError.emptyOutput
        }
        let joined = stateLock.withLock { windowTexts.joined() }
        guard let finalText = try? protector.restore(joined, from: masked) else {
            throw RewriteError.lostProtectedText
        }
        let latency = Int(Date().timeIntervalSince(started) * 1000)
        let verdict = FixGuard.evaluate(
            original: originalText, corrected: Self.guarded(finalText, original: originalText))
        return RewriteResult(mode: .fix, original: originalText, text: verdict.text, segments: verdict.segments,
                             verdict: verdict.kind, latencyMs: latency)
    }

    /// O(delta) streaming cleaner + placeholder restorer for monotonic tone/unmarked-fix streams.
    /// Falls back cleanly to full-string `Rewriter.answer` + `StreamRestorer.reset` whenever `<`
    /// or wrapper-stripping punctuation appears.
    private struct StreamingPartialPipeline {
        let mode: Mode
        let trimmedDraft: String
        let originalDraft: String
        let masked: Protector.Masked
        private var restorer: Protector.StreamRestorer
        private var settled = false
        private var pendingTrailingWS = ""
        private var plainAccumulated = ""

        init(mode: Mode, trimmedDraft: String, originalDraft: String, masked: Protector.Masked) {
            self.mode = mode
            self.trimmedDraft = trimmedDraft
            self.originalDraft = originalDraft
            self.masked = masked
            self.restorer = Protector.StreamRestorer(masked: masked)
        }

        private static func isASCIIWS(_ b: UInt8) -> Bool {
            b == 0x20 || b == 0x09 || b == 0x0A || b == 0x0D || b == 0x0B || b == 0x0C
        }

        private static func canStayFastPath(delta: String) -> Bool {
            let utf8 = delta.utf8
            // `<` may introduce a thinking/control/message tag.
            if utf8.contains(0x3C) { return false }
            // Trailing `'`, `"`, or non-ASCII (e.g. closing `”` or Unicode WS) falls back for 1 tick.
            if let last = utf8.last, last == 0x60 || last == 0x22 || last >= 0x80 {
                return false
            }
            return true
        }

        private static func splitTrailingASCIIWS(_ s: String) -> (body: String, trailingWS: String) {
            let utf8 = s.utf8
            var end = utf8.endIndex
            while end > utf8.startIndex {
                let prev = utf8.index(before: end)
                if isASCIIWS(utf8[prev]) {
                    end = prev
                } else {
                    break
                }
            }
            if end == utf8.endIndex { return (s, "") }
            if end == utf8.startIndex { return ("", s) }
            return (String(s[..<end]), String(s[end...]))
        }

        /// True when `s` ends in whitespace past ASCII (a no-break or ideographic space), which
        /// the slow path's trim drops but the fast path only holds back for ASCII.
        private static func endsInNonASCIIWhitespace(_ s: String) -> Bool {
            guard let last = s.unicodeScalars.last, last.value >= 0x80 else { return false }
            return CharacterSet.whitespacesAndNewlines.contains(last)
        }

        mutating func process(fullOutput: String, delta: String) -> String {
            if settled, Self.canStayFastPath(delta: delta),
               case let (body, trail) = Self.splitTrailingASCIIWS(delta), !Self.endsInNonASCIIWhitespace(body)
            {
                if body.isEmpty {
                    pendingTrailingWS += trail
                    return masked.originals.isEmpty ? plainAccumulated : restorer.appendDelta("")
                }
                let toAppend = pendingTrailingWS.isEmpty ? body : (pendingTrailingWS + body)
                pendingTrailingWS = trail
                if masked.originals.isEmpty {
                    plainAccumulated += toAppend
                    return plainAccumulated
                }
                return restorer.appendDelta(toAppend)
            }

            let cleaned = Rewriter.answer(in: fullOutput, mode: mode, trimmedDraft: trimmedDraft, originalDraft: originalDraft)
            let restored: String
            if masked.originals.isEmpty {
                plainAccumulated = cleaned
                restored = cleaned
            } else {
                restored = restorer.reset(to: cleaned)
            }

            // Lock into O(delta) fast path once past leading preamble/label/quote wrappers.
            let (rawBody, rawTrail) = Self.splitTrailingASCIIWS(fullOutput)
            let safeStart: Bool = {
                guard let first = cleaned.utf8.first else { return false }
                if first == 0x22 || first == 0x60 || first == 0x3C || first >= 0x80 {
                    return false
                }
                return true
            }()
            if fullOutput.utf8.count >= 64, safeStart,
               !fullOutput.utf8.contains(0x3C),
               (fullOutput.utf8.last.map { $0 < 0x80 } ?? true),
               // "today\u{3000}\n": the trim took the ideographic space too, so holding back only
               // the "\n" would lose it once the next words arrive.
               !Self.endsInNonASCIIWhitespace(rawBody),
               // Cleaning took nothing off the end but those spaces: a closing fence, quote or tag it
               // stripped as a wrapper ("```…```") stops being one when more words follow it.
               rawBody.utf8.count >= cleaned.utf8.count,
               rawBody.utf8.suffix(cleaned.utf8.count).elementsEqual(cleaned.utf8)
            {
                pendingTrailingWS = rawTrail
                settled = true
            } else {
                pendingTrailingWS = ""
                settled = false
            }
            return restored
        }
    }

    /// Tracks token arrival so an actively streaming check on a slow CPU isn't killed mid-sentence
    /// while a stuck or stalled stream still times out promptly.
    final class StreamWatch: @unchecked Sendable {
        private let lock = NSLock()
        private let started: ContinuousClock.Instant
        private var lastActivity: ContinuousClock.Instant
        private var hasToken = false

        init(now: ContinuousClock.Instant = .now) {
            self.started = now
            self.lastActivity = now
        }

        func noteToken(at now: ContinuousClock.Instant = .now) {
            lock.withLock {
                hasToken = true
                lastActivity = now
            }
        }

        /// Time left before the current deadline (first-token, inter-token stall, or outer cap)
        /// expires, or `nil` if already past it.
        func remaining(now: ContinuousClock.Instant, firstToken: Duration, stall: Duration, hardCap: Duration) -> Duration? {
            lock.withLock {
                let capAt = started.advanced(by: hardCap)
                let idleAt = hasToken ? lastActivity.advanced(by: stall) : started.advanced(by: firstToken)
                let limit = idleAt < capAt ? idleAt : capAt
                guard now < limit else { return nil }
                return limit - now
            }
        }
    }

    /// Races a streaming generation task against a stream-aware deadline: waits up to
    /// `firstTokenTimeout` for the first piece, resets a `stallTimeout` whenever tokens arrive,
    /// and enforces `hardCap` overall. On timeout the generation is cancelled and the caller gets
    /// `.timedOut`.
    private func runWithDeadline<T: Sendable>(
        firstTokenTimeout: Duration, stallTimeout: Duration, hardCap: Duration,
        body: @escaping @Sendable (StreamWatch) async throws -> T
    ) async throws -> T {
        let watch = StreamWatch(now: streamClock.now)
        return try await withThrowingTaskGroup(of: T?.self) { group in
            group.addTask {
                let result = try await body(watch)
                // A cancelled stream ends early without throwing: never hand back half an answer.
                try Task.checkCancellation()
                return result
            }
            group.addTask {
                while let wait = watch.remaining(now: streamClock.now, firstToken: firstTokenTimeout, stall: stallTimeout, hardCap: hardCap) {
                    try await streamClock.sleep(for: wait)
                }
                return nil
            }
            defer { group.cancelAll() }
            guard let first = try await group.next(), let result = first else { throw RewriteError.timedOut }
            try Task.checkCancellation()
            return result
        }
    }

    /// What the model wrote, and whether it was cut off before its end: by the engine, or here when
    /// it goes in circles.
    private func generateWithDeadline(
        _ request: GenerationRequest, draft: String, shown: Int,
        firstTokenTimeout: Duration, stallTimeout: Duration, hardCap: Duration,
        onPartial: @escaping @Sendable (_ fullOutput: String, _ deltaSinceEmit: String) -> Void
    ) async throws -> (output: String, wasCut: Bool) {
        let generator = self.generator
        let minInterval: Duration = .milliseconds(self.partialIntervalMs)
        return try await runWithDeadline(firstTokenTimeout: firstTokenTimeout, stallTimeout: stallTimeout, hardCap: hardCap) { watch in
            var output = ""
            var wasCut = false
            var circles = Circles(draft: draft)
            var pendingDelta = ""
            var lastEmit = streamClock.now - .seconds(1)
            for try await event in generator.stream(request) {
                try Task.checkCancellation()
                // Only noted: the last letters can still come after it.
                guard case .text(let delta) = event else { wasCut = true; continue }
                let now = streamClock.now
                watch.noteToken(at: now)
                output += delta
                pendingDelta += delta
                if circles.started(in: output) { return (output, true) }
                guard output.utf8.count > shown else { continue }
                // First delta fires immediately (TTFT); burst tokens coalesce and adapt to 33 ms
                // on long (>800 B) outputs. When caller asks for a larger interval (Windows 90/120 ms),
                // flush early at >=30 ms on clause-ending punctuation for crisp phrase landing.
                let interval = Self.effectivePartialInterval(base: minInterval, currentUTF8Bytes: output.utf8.count)
                let elapsed = now - lastEmit
                let clauseEarly = minInterval > .milliseconds(30)
                    && elapsed >= .milliseconds(30)
                    && (delta.last.map { ".!?,;:\n\u{0964}\u{0965}".contains($0) } ?? false)
                if elapsed >= interval || clauseEarly {
                    lastEmit = now
                    onPartial(output, pendingDelta)
                    pendingDelta = ""
                }
            }
            return (output, wasCut)
        }
    }

    /// Streams Hybrid Edit-only Fix under the same stream-aware deadline, stopping immediately
    /// when Token 0 is `✓` or when the `§k` parser detects a loop/malformed line.
    private func generateEditFixWithDeadline(
        _ request: GenerationRequest,
        original: String, chunks: [FixChunk], marked: Bool, shown: Int,
        firstTokenTimeout: Duration, stallTimeout: Duration, hardCap: Duration,
        onPartial: @escaping @Sendable (_ partial: String, _ isPatch: Bool) -> Void
    ) async throws -> (outcome: FixEditStreamParser.Outcome, written: String, wasCut: Bool) {
        let generator = self.generator
        let minInterval: Duration = .milliseconds(self.partialIntervalMs)
        return try await runWithDeadline(firstTokenTimeout: firstTokenTimeout, stallTimeout: stallTimeout, hardCap: hardCap) { watch in
            var parser = FixEditStreamParser(original: original, chunks: chunks, marked: marked)
            var wasTruncated = false
            var circles = Circles(draft: original)
            var lastEmit = streamClock.now - .seconds(1)
            writing: for try await event in generator.stream(request) {
                try Task.checkCancellation()
                switch event {
                case .text(let delta):
                    let now = streamClock.now
                    watch.noteToken(at: now)
                    let isNew = parser.ingest(delta)
                    if circles.started(in: parser.written) {
                        wasTruncated = true
                        break writing
                    }
                    if isNew, parser.rawUTF8Count > shown {
                        let interval = Self.effectivePartialInterval(base: minInterval, currentUTF8Bytes: parser.rawUTF8Count)
                        let elapsed = now - lastEmit
                        let isPatch = marked && !parser.isSectionZero
                        let clauseEarly = !isPatch
                            && minInterval > .milliseconds(30)
                            && elapsed >= .milliseconds(30)
                            && (delta.last.map { ".!?,;:\n\u{0964}\u{0965}".contains($0) } ?? false)
                        if isPatch || elapsed >= interval || clauseEarly {
                            if let partial = parser.currentPartial() {
                                lastEmit = now
                                onPartial(partial, isPatch)
                            }
                        }
                    }
                case .truncated:
                    wasTruncated = true
                }
                if parser.shouldStopImmediately || parser.shouldAbort {
                    break
                }
            }
            return (parser.finish(wasTruncated: wasTruncated), parser.written, wasTruncated)
        }
    }

    /// The message in what the model wrote, as it streams and when it's done: no reasoning,
    /// no wrappers, no tone label.
    static func answer(in output: String, mode: Mode, draft: String) -> String {
        answer(in: output, mode: mode, trimmedDraft: FixGuard.fastTrimWhitespace(draft), originalDraft: draft)
    }

    static func answer(in output: String, mode: Mode, trimmedDraft: String, originalDraft: String) -> String {
        FixGuard.removingLabel(
            FixGuard.clean(stripThinking(output), keepingTrimmedDraft: trimmedDraft),
            label: mode.label,
            keeping: originalDraft
        )
    }

    private static let controlTokenRegex = try! NSRegularExpression(
        pattern: #"<\|[a-z_]+\|?>|<[a-z_]+\|>|</?(start|end)_of_turn>"#
    )

    /// Fast UTF-8 precheck so drafts containing plain `<` (e.g. `x < 5`, `<-`) skip ICU regex.
    private static func mightContainControlToken(_ s: String) -> Bool {
        let utf8 = s.utf8
        var i = utf8.startIndex
        while i < utf8.endIndex {
            if utf8[i] == 0x3C {  // '<'
                let next = utf8.index(after: i)
                if next < utf8.endIndex {
                    let b = utf8[next]
                    if b == 0x7C || b == 0x2F || (b >= 0x61 && b <= 0x7A) || b == 0x5F {
                        return true
                    }
                }
            }
            i = utf8.index(after: i)
        }
        return false
    }

    /// Some chat templates can emit a reasoning block; never show it as the answer.
    static func stripThinking(_ text: String) -> String {
        guard text.utf8.contains(0x3C) else { return text }
        guard mightContainControlToken(text) else { return text }
        var t = text
        for (open, close) in [("<think>", "</think>"), ("<thought>", "</thought>"), ("<|channel>", "<channel|>")] {
            while let start = t.range(of: open), let end = t.range(of: close, range: start.upperBound..<t.endIndex) {
                t.removeSubrange(start.lowerBound..<end.upperBound)
            }
            // A closing tag with no opening one ("reasoning</think>answer"): keep the answer.
            if t.range(of: open) == nil, let end = t.range(of: close, options: .backwards) {
                t = String(t[end.upperBound...])
            }
            // An opening tag that never closed (the answer ran out of room mid-thought, or
            // it's still streaming): everything after it is reasoning.
            if let start = t.range(of: open) {
                t = String(t[..<start.lowerBound])
            }
        }
        // Any other control token the template leaks ("<|turn>", "<end_of_turn>").
        // Only the model's own tokens: they carry a pipe, or are Gemma's turn markers, so a
        // user's "<Product>" survives.
        if t.utf8.contains(0x3C), mightContainControlToken(t) {
            let ns = t as NSString
            t = controlTokenRegex.stringByReplacingMatches(
                in: t, range: NSRange(location: 0, length: ns.length), withTemplate: "")
        }
        return t
    }

    /// A proofread or rewrite is about as long as the message. Many more words, or the
    /// shape of an explanation ("Thinking Process:", "**Analyze"), means the model talked
    /// about the text instead of returning it.
    static func isOffTask(_ output: String, input: String, mode: Mode) -> Bool {
        let lower = output.lowercased()
        let inputLower = input.lowercased()
        let markers = ["thinking process", "**analyze", "**check for", "the input is", "the user wants", "the user is asking",
                       "no text provided", "nothing to correct", "please provide", "appears to be gibberish",
                       "not a complete sentence", "doesn't appear to be", "does not appear to be", "random letters",
                       // A refusal, or a reply to the writer, in place of the rewrite.
                       "i cannot fulfill", "i can't fulfill", "i cannot rewrite", "i can't rewrite", "i cannot help", "i can't help",
                       "i can only rewrite", "not sure how to respond", "not sure what you mean", "could you please clarify",
                       "i do not have information", "i don't have information", "i don't have any information", "as an ai"]
        // An answer that still carries the draft's own words is the draft, corrected: "user want
        // dark mode" comes back as "the user wants dark mode", which only looks like a marker.
        if !keepsTheDraftLower(lower, inputLower: inputLower, mode: mode) {
            for marker in markers where lower.contains(marker) && !inputLower.contains(marker) {
                return true
            }
        }
        // "You're doing great" answered as "I'm doing great": the model took the writer's
        // message as said to it. The draft speaks to "you" and never of "I"; the answer does the reverse.
        if flipsYouToILower(lower, inputLower: inputLower) { return true }
        // A whole answer in parentheses or brackets is a note to the user, not the message.
        let trimmed = FixGuard.fastTrimWhitespace(output)
        if let first = trimmed.first, let last = trimmed.last, (first, last) == ("(", ")") || (first, last) == ("[", "]"),
            !FixGuard.fastTrimWhitespace(input).hasPrefix(String(first)) {
            return true
        }
        let inWords = max(effectiveInputWordCount(input), 1)
        let outWords = FixGuard.wordCount(output)
        let allowed = mode.isFix ? inWords * 2 + 6 : inWords * 3 + 12
        return outWords > allowed
    }

    /// Zero-allocation word count for length-ratio checks: matches `FixGuard.wordCount` while
    /// counting each CJK/Kana ideograph as its own unit so unspaced Chinese/Japanese drafts
    /// aren't collapsed to `inWords == 1` during translation.
    private static func effectiveInputWordCount(_ input: String) -> Int {
        // Fast path: pure ASCII contains zero CJK/Kana ideographs.
        if input.utf8.allSatisfy({ $0 < 0x80 }) {
            return FixGuard.wordCount(input)
        }
        @inline(__always)
        func isCJK(_ v: UInt32) -> Bool {
            (v >= 0x3040 && v <= 0x30FF) || (v >= 0x3400 && v <= 0x4DBF)
                || (v >= 0x4E00 && v <= 0x9FFF) || (v >= 0xF900 && v <= 0xFAFF)
                || (v >= 0x20000 && v <= 0x2FA1F)
        }
        @inline(__always)
        func classify(_ scalar: UnicodeScalar) -> (word: Bool, alnum: Bool, cjk: Bool) {
            let v = scalar.value
            if v < 0x80 {
                if (v >= 0x41 && v <= 0x5A) || (v >= 0x61 && v <= 0x7A) || (v >= 0x30 && v <= 0x39) {
                    return (true, true, false)
                }
                return (v == 0x5F, false, false)
            }
            if isCJK(v) {
                return (true, true, true)
            }
            switch scalar.properties.generalCategory {
            case .uppercaseLetter, .lowercaseLetter, .titlecaseLetter, .modifierLetter, .otherLetter,
                .decimalNumber, .letterNumber, .otherNumber:
                return (true, true, false)
            case .nonspacingMark, .spacingMark, .enclosingMark:
                return (true, false, false)
            default:
                return (false, false, false)
            }
        }

        let scalars = input.unicodeScalars
        let end = scalars.endIndex
        var i = scalars.startIndex
        var total = 0
        while i < end {
            let c = classify(scalars[i])
            if c.word {
                var hasAlnum = c.alnum
                var cjkCount = c.cjk ? 1 : 0
                i = scalars.index(after: i)
                while i < end {
                    let sCur = scalars[i]
                    let nextClass = classify(sCur)
                    if nextClass.word {
                        if nextClass.alnum { hasAlnum = true }
                        if nextClass.cjk { cjkCount += 1 }
                        i = scalars.index(after: i)
                    } else if sCur.value == 0x27 || sCur.value == 0x2019 {
                        let afterApos = scalars.index(after: i)
                        if afterApos < end {
                            let afterClass = classify(scalars[afterApos])
                            if afterClass.word {
                                if afterClass.alnum { hasAlnum = true }
                                if afterClass.cjk { cjkCount += 1 }
                                i = scalars.index(after: afterApos)
                                continue
                            }
                        }
                        break
                    } else {
                        break
                    }
                }
                if hasAlnum { total += max(1, cjkCount) }
                continue
            }
            if scalars[i].value == 0x7B {
                let i1 = scalars.index(after: i)
                if i1 < end && scalars[i1].value == 0x7B {
                    var j = scalars.index(after: i1)
                    let digitStart = j
                    while j < end {
                        let v = scalars[j].value
                        if (v >= 0x30 && v <= 0x39) || (v >= 0x80 && scalars[j].properties.generalCategory == .decimalNumber) {
                            j = scalars.index(after: j)
                        } else {
                            break
                        }
                    }
                    if j > digitStart && j < end && scalars[j].value == 0x7D {
                        let close2 = scalars.index(after: j)
                        if close2 < end && scalars[close2].value == 0x7D {
                            total += 1
                            i = scalars.index(after: close2)
                            continue
                        }
                    }
                }
            }
            i = scalars.index(after: i)
        }
        return total
    }

    static func flipsYouToI(_ output: String, input: String) -> Bool {
        flipsYouToILower(output.lowercased(), inputLower: input.lowercased())
    }

    private static func flipsYouToILower(_ outLower: String, inputLower: String) -> Bool {
        func words(_ s: String) -> Set<String> {
            let norm = s.contains("\u{2019}") ? s.replacingOccurrences(of: "\u{2019}", with: "'") : s
            return Set(norm.split(whereSeparator: { !($0.isLetter || $0 == "'") }).map(String.init))
        }
        let you: Set<String> = ["you", "your", "you're", "youre", "yours", "u", "ur", "you've", "you'll", "you'd"]
        let me: Set<String> = ["i", "i'm", "im", "my", "me", "mine", "i've", "i'll", "i'd", "myself"]
        let inWords = words(inputLower), outWords = words(outLower)
        return !inWords.isDisjoint(with: you) && inWords.isDisjoint(with: me)
            && !outWords.isDisjoint(with: me) && outWords.isDisjoint(with: you)
    }

    /// Whether enough of a draft's words are still in the answer for it to be that draft,
    /// fixed or reworded: most of them for Fix, some for a tone, which rewrites freely. A draft
    /// of a word or two is never enough to go by (an explanation quotes it back).
    static func keepsTheDraft(_ output: String, input: String, mode: Mode) -> Bool {
        keepsTheDraftLower(output.lowercased(), inputLower: input.lowercased(), mode: mode)
    }

    private static func keepsTheDraftLower(_ outLower: String, inputLower: String, mode: Mode) -> Bool {
        func words(_ s: String) -> [String] {
            s.split(whereSeparator: { !$0.isLetter && !$0.isNumber }).map(String.init)
        }
        let draft = words(inputLower)
        guard draft.count >= 3 else { return false }
        let answer = Set(words(outLower))
        let kept = draft.filter(answer.contains).count
        return Double(kept) / Double(draft.count) >= (mode.isFix ? 0.6 : 0.3)
    }
}
