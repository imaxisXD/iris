import Foundation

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
    /// Gets the generator ready (loaded into memory) before the timed part of a request starts.
    func ensureReady() async throws
    /// Prefills the fixed part of a prompt ahead of time.
    func prewarm(_ turns: [PromptTurn], cacheKey: String) async
}

public extension TextGenerator {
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
    public let latencyMs: Int

    public init(mode: Mode, original: String, text: String, segments: [WordDiff.Segment],
                verdict: FixGuard.Verdict.Kind?, translated: Bool = false, latencyMs: Int) {
        self.mode = mode
        self.original = original
        self.text = text
        self.segments = segments
        self.verdict = verdict
        self.translated = translated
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
    case partial(String)
    case finished(RewriteResult)
}

public enum RewriteError: Error, Equatable, LocalizedError {
    case emptyInput
    case tooLong(limit: Int)
    case lostProtectedText
    case emptyOutput
    case timedOut
    /// The model answered something other than the message (reasoning, an explanation),
    /// typically because the input isn't a message at all ("sdsaiofsi").
    case offTask

    /// The words people see for it (`ProblemNote`), for anything that prints the error.
    public var errorDescription: String? { ProblemNote(self).detail }
}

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
        AsyncThrowingStream { continuation in
            let task = Task {
                do {
                    let result = try await perform(text, mode: mode, retry: retry) { partial in
                        continuation.yield(.partial(partial))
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
        await generator.prewarm(turns, cacheKey: Self.cacheKey(for: turns, mode: mode, editFix: editFix))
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
    /// v0.7.0 / v0.8.0 Fix slots never collide.
    public static func cacheKey(for turns: [PromptTurn], mode: Mode, translating: Bool = false, editFix: Bool = false) -> String {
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
        return "\(prefix):\(String(hash, radix: 16))"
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

    public func perform(_ text: String, mode: Mode, retry: Bool = false,
                        onPartial: @escaping @Sendable (String) -> Void) async throws -> RewriteResult {
        guard !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { throw RewriteError.emptyInput }
        guard text.count <= Self.maxInputCharacters, text.unicodeScalars.count <= Self.maxInputScalars else {
            throw RewriteError.tooLong(limit: Self.maxInputCharacters)
        }

        let editCfg = mode.isFix ? fixProtocol.editConfig : nil
        let masked = protector.mask(text, maskEditMarkers: editCfg != nil)
        let body = masked.text.trimmingCharacters(in: .whitespacesAndNewlines)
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
        let maxTokens = Prompts.maxTokens(for: body, mode: mode)
        let cacheKey = Self.cacheKey(for: baseTurns, mode: mode, translating: translating, editFix: useEditFix)

        try await readyTask.value
        let started = Date()

        // Fix and trained tones start deterministic; a second attempt gets a little randomness so
        // it can differ. "Try again" samples more freely from the start.
        let temperatures: [Float] = switch (mode.isFix, retry) {
        case (true, false): [0, 0.3]
        case (true, true): [0.6, 0.6]
        case (false, false): [0, 0.3]
        case (false, true): [0.95, 0.95]
        }
        var restored: String?
        var offTask = false, lostText = false
        let editChunks: [FixChunk] = useEditFix ? FixChunker.split(body) : []
        let canMarkEdit = useEditFix && editChunks.count >= 2 && editChunks.count <= FixChunker.maxChunks

        for (attemptIndex, temperature) in temperatures.enumerated() {
            if let editCfg, useEditFix {
                // Attempt 0 uses Hybrid Edit-only Fix (1-chunk plain or >=2-chunk §1..§n);
                // Attempt 1 falls back to trained unmarked plain Fix on the exact same warm fix-v2 slot
                // with both ✓ (+ aliases) and § hard-banned.
                let isFallback = attemptIndex > 0
                let marked = !isFallback && canMarkEdit
                let overMaxChunks = editChunks.count > FixChunker.maxChunks
                let attemptTurns = Prompts.fixTurns(
                    for: body, editFix: true, markedChunks: marked ? editChunks : nil
                )
                let biases = editCfg.logitBiases(
                    marked: marked,
                    suppressCheck: retry || isFallback || overMaxChunks,
                    suppressSection: !marked
                )
                let restorerLock = NSLock()
                nonisolated(unsafe) var streamRestorer = Protector.StreamRestorer(masked: masked)
                let outcome = try await generateEditFixWithDeadline(
                    attemptTurns, temperature: temperature, maxTokens: maxTokens, cacheKey: cacheKey,
                    logitBiases: biases, sectionTokenId: marked ? editCfg.sectionTokenId : nil,
                    original: body, chunks: editChunks, marked: marked,
                    firstTokenTimeout: Self.deadline(maxTokens: maxTokens, mode: mode) * timeLimitScale,
                    stallTimeout: Self.stallTimeout(scale: timeLimitScale),
                    hardCap: Self.hardCap(maxTokens: maxTokens, mode: mode, scale: timeLimitScale)
                ) { partialMerged in
                    let partialCleaned = Self.answer(in: partialMerged, mode: mode, draft: text)
                    if !partialCleaned.isEmpty && !FixEditStreamParser.containsProtocolMarker(partialCleaned) {
                        let restoredPartial = restorerLock.withLock { streamRestorer.restore(partialCleaned) }
                        onPartial(restoredPartial)
                    }
                }
                var cleaned: String
                switch outcome {
                case .clean:
                    if isFallback || retry { continue }
                    cleaned = body
                case .edited(let merged, _):
                    cleaned = Self.answer(in: merged, mode: mode, draft: text)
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
                cleaned = FixGuard.capitalizingI(cleaned)
                guard !Self.isOffTask(cleaned, input: body, mode: mode) else {
                    offTask = true
                    continue
                }
                if let value = try? protector.restore(cleaned, from: masked) {
                    restored = value
                    break
                }
                lostText = true
                continue
            }

            let restorerLock = NSLock()
            nonisolated(unsafe) var streamRestorer = Protector.StreamRestorer(masked: masked)
            let output = try await generateWithDeadline(
                baseTurns, temperature: temperature, maxTokens: maxTokens, cacheKey: cacheKey,
                firstTokenTimeout: Self.deadline(maxTokens: maxTokens, mode: mode) * timeLimitScale,
                stallTimeout: Self.stallTimeout(scale: timeLimitScale),
                hardCap: Self.hardCap(maxTokens: maxTokens, mode: mode, scale: timeLimitScale)
            ) { partial in
                let cleanedPartial = Self.answer(in: partial, mode: mode, draft: text)
                let restoredPartial = restorerLock.withLock { streamRestorer.restore(cleanedPartial) }
                onPartial(restoredPartial)
            }
            var cleaned = Self.answer(in: output, mode: mode, draft: text)
            guard !cleaned.isEmpty else { continue }
            if mode.isFix, !translating { cleaned = FixGuard.capitalizingI(cleaned) }
            guard !Self.isOffTask(cleaned, input: body, mode: mode) else {
                offTask = true
                continue
            }
            if let value = try? protector.restore(cleaned, from: masked) {
                restored = value
                break
            }
            lostText = true
        }
        guard let finalText = restored else {
            if lostText { throw RewriteError.lostProtectedText }
            throw offTask ? RewriteError.offTask : RewriteError.emptyOutput
        }

        let latency = Int(Date().timeIntervalSince(started) * 1000)
        if mode.isFix, !translating {
            let verdict = FixGuard.evaluate(
                original: text, corrected: FixGuard.replacingAddedDashes(in: finalText, keeping: text))
            return RewriteResult(mode: mode, original: text, text: verdict.text, segments: verdict.segments,
                                 verdict: verdict.kind, latencyMs: latency)
        }
        // A tone, or a translation: no verdict, and none of the model's own dashes or emoji.
        let toned = FixGuard.preservingOuterWhitespace(
            of: text, in: FixGuard.replacingAddedDashes(
                in: FixGuard.removingAddedEmoji(from: finalText, keeping: text), keeping: text))
        let foreign = mode.isFix ? fixForeign : await (foreignTask?.value ?? false)
        return RewriteResult(mode: mode, original: text, text: toned, segments: WordDiff.diff(text, toned),
                             verdict: nil, translated: foreign, latencyMs: latency)
    }

    /// Tracks token arrival so an actively streaming check on a slow CPU isn't killed mid-sentence
    /// while a stuck or stalled stream still times out promptly.
    private final class StreamWatch: @unchecked Sendable {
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
        let watch = StreamWatch()
        return try await withThrowingTaskGroup(of: T?.self) { group in
            group.addTask {
                let result = try await body(watch)
                // A cancelled stream ends early without throwing: never hand back half an answer.
                try Task.checkCancellation()
                return result
            }
            group.addTask {
                while let wait = watch.remaining(now: .now, firstToken: firstTokenTimeout, stall: stallTimeout, hardCap: hardCap) {
                    try await Task.sleep(for: wait)
                }
                return nil
            }
            defer { group.cancelAll() }
            guard let first = try await group.next(), let result = first else { throw RewriteError.timedOut }
            try Task.checkCancellation()
            return result
        }
    }

    private func generateWithDeadline(
        _ turns: [PromptTurn], temperature: Float, maxTokens: Int, cacheKey: String,
        firstTokenTimeout: Duration, stallTimeout: Duration, hardCap: Duration,
        onPartial: @escaping @Sendable (String) -> Void
    ) async throws -> String {
        let generator = self.generator
        let minInterval: Duration = .milliseconds(self.partialIntervalMs)
        return try await runWithDeadline(firstTokenTimeout: firstTokenTimeout, stallTimeout: stallTimeout, hardCap: hardCap) { watch in
            var output = ""
            var lastEmit = ContinuousClock.Instant.now - .seconds(1)
            for try await event in generator.stream(
                turns, temperature: temperature, maxTokens: maxTokens, cacheKey: cacheKey,
                logitBiases: [], sectionTokenId: nil
            ) {
                try Task.checkCancellation()
                guard case .text(let delta) = event else { continue }
                let now = ContinuousClock.Instant.now
                watch.noteToken(at: now)
                output += delta
                // First delta fires immediately (TTFT); burst tokens within a single speculative
                // round coalesce so regex cleaning and JSON IPC don't run 16× per ms.
                if now - lastEmit >= minInterval {
                    lastEmit = now
                    onPartial(output)
                }
            }
            return output
        }
    }

    /// Streams Hybrid Edit-only Fix under the same stream-aware deadline, stopping immediately
    /// when Token 0 is `✓` or when the `§k` parser detects a loop/malformed line.
    private func generateEditFixWithDeadline(
        _ turns: [PromptTurn], temperature: Float, maxTokens: Int, cacheKey: String,
        logitBiases: [(Int, Float)], sectionTokenId: Int?,
        original: String, chunks: [FixChunk], marked: Bool,
        firstTokenTimeout: Duration, stallTimeout: Duration, hardCap: Duration,
        onPartial: @escaping @Sendable (String) -> Void
    ) async throws -> FixEditStreamParser.Outcome {
        let generator = self.generator
        let minInterval: Duration = .milliseconds(self.partialIntervalMs)
        return try await runWithDeadline(firstTokenTimeout: firstTokenTimeout, stallTimeout: stallTimeout, hardCap: hardCap) { watch in
            var parser = FixEditStreamParser(original: original, chunks: chunks, marked: marked)
            var wasTruncated = false
            var lastEmit = ContinuousClock.Instant.now - .seconds(1)
            for try await event in generator.stream(
                turns, temperature: temperature, maxTokens: maxTokens, cacheKey: cacheKey,
                logitBiases: logitBiases, sectionTokenId: sectionTokenId
            ) {
                try Task.checkCancellation()
                switch event {
                case .text(let delta):
                    let now = ContinuousClock.Instant.now
                    watch.noteToken(at: now)
                    if let partial = parser.append(delta) {
                        if marked || now - lastEmit >= minInterval {
                            lastEmit = now
                            onPartial(partial)
                        }
                    }
                case .truncated:
                    wasTruncated = true
                }
                if parser.shouldStopImmediately || parser.shouldAbort {
                    break
                }
            }
            return parser.finish(wasTruncated: wasTruncated)
        }
    }

    /// The message in what the model wrote, as it streams and when it's done: no reasoning,
    /// no wrappers, no tone label.
    static func answer(in output: String, mode: Mode, draft: String) -> String {
        FixGuard.removingLabel(FixGuard.clean(stripThinking(output), keeping: draft), label: mode.label, keeping: draft)
    }

    private static let controlTokenRegex = try! NSRegularExpression(
        pattern: #"<\|[a-z_]+\|?>|<[a-z_]+\|>|</?(start|end)_of_turn>"#
    )

    /// Some chat templates can emit a reasoning block; never show it as the answer.
    static func stripThinking(_ text: String) -> String {
        guard text.contains("<") else { return text }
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
        if t.contains("<") {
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
        let markers = ["thinking process", "**analyze", "**check for", "the input is", "the user wants", "the user is asking",
                       "no text provided", "nothing to correct", "please provide", "appears to be gibberish",
                       "not a complete sentence", "doesn't appear to be", "does not appear to be", "random letters",
                       // A refusal, or a reply to the writer, in place of the rewrite.
                       "i cannot fulfill", "i can't fulfill", "i cannot rewrite", "i can't rewrite", "i cannot help", "i can't help",
                       "i can only rewrite", "not sure how to respond", "not sure what you mean", "could you please clarify",
                       "i do not have information", "i don't have information", "i don't have any information", "as an ai"]
        // An answer that still carries the draft's own words is the draft, corrected: "user want
        // dark mode" comes back as "the user wants dark mode", which only looks like a marker.
        if !keepsTheDraft(output, input: input, mode: mode) {
            for marker in markers where lower.contains(marker) && !input.lowercased().contains(marker) {
                return true
            }
        }
        // "You're doing great" answered as "I'm doing great": the model took the writer's
        // message as said to it. The draft speaks to "you" and never of "I"; the answer does the reverse.
        if flipsYouToI(output, input: input) { return true }
        // A whole answer in parentheses or brackets is a note to the user, not the message.
        let trimmed = output.trimmingCharacters(in: .whitespacesAndNewlines)
        if let first = trimmed.first, let last = trimmed.last, (first, last) == ("(", ")") || (first, last) == ("[", "]"),
            !input.trimmingCharacters(in: .whitespacesAndNewlines).hasPrefix(String(first)) {
            return true
        }
        let inWords = max(effectiveInputWordCount(input), 1)
        let outWords = FixGuard.wordCount(output)
        let allowed = mode.isFix ? inWords * 2 + 6 : inWords * 3 + 12
        return outWords > allowed
    }

    /// Word count for length-ratio checks: counts each CJK/Kana ideograph as its own unit so
    /// unspaced Chinese/Japanese drafts aren't collapsed to `inWords == 1` during translation.
    private static func effectiveInputWordCount(_ input: String) -> Int {
        var total = 0
        for token in WordDiff.tokenize(input) {
            guard token.contains(where: { $0.isLetter || $0.isNumber }) else { continue }
            let cjkCount = token.unicodeScalars.reduce(into: 0) { count, s in
                let v = s.value
                if (0x3040...0x30FF).contains(v) || (0x3400...0x4DBF).contains(v)
                    || (0x4E00...0x9FFF).contains(v) || (0xF900...0xFAFF).contains(v)
                    || (0x20000...0x2FA1F).contains(v)
                {
                    count += 1
                }
            }
            total += max(1, cjkCount)
        }
        return total
    }

    static func flipsYouToI(_ output: String, input: String) -> Bool {
        func words(_ s: String) -> Set<String> {
            Set(s.lowercased().replacingOccurrences(of: "\u{2019}", with: "'")
                .split(whereSeparator: { !($0.isLetter || $0 == "'") }).map(String.init))
        }
        let you: Set<String> = ["you", "your", "you're", "youre", "yours", "u", "ur", "you've", "you'll", "you'd"]
        let me: Set<String> = ["i", "i'm", "im", "my", "me", "mine", "i've", "i'll", "i'd", "myself"]
        let inWords = words(input), outWords = words(output)
        return !inWords.isDisjoint(with: you) && inWords.isDisjoint(with: me)
            && !outWords.isDisjoint(with: me) && outWords.isDisjoint(with: you)
    }

    /// Whether enough of a draft's words are still in the answer for it to be that draft,
    /// fixed or reworded: most of them for Fix, some for a tone, which rewrites freely. A draft
    /// of a word or two is never enough to go by (an explanation quotes it back).
    static func keepsTheDraft(_ output: String, input: String, mode: Mode) -> Bool {
        func words(_ s: String) -> [String] {
            s.lowercased().split(whereSeparator: { !$0.isLetter && !$0.isNumber }).map(String.init)
        }
        let draft = words(input)
        guard draft.count >= 3 else { return false }
        let answer = Set(words(output))
        let kept = draft.filter(answer.contains).count
        return Double(kept) / Double(draft.count) >= (mode.isFix ? 0.6 : 0.3)
    }
}
