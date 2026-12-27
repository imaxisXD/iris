import Foundation
import Testing
@testable import IrisCore
#if canImport(CryptoKit)
import CryptoKit
#endif

// The pure rules of the in-process llama runtime: chat templates, UTF-8 assembly, prompt lookup,
// prefix planning, saved-state files, the context plan and the generation driver. No llama here:
// the driver runs against a scripted session. Only Foundation and IrisCore are imported, so the
// Windows core-tests job builds and runs this file too.

// MARK: - Helpers

/// A seeded generator, so a failing property reproduces.
private struct Phase3RNG {
    var state: UInt64
    init(seed: UInt64) { state = seed &* 0x9E37_79B9_7F4A_7C15 &+ 0x1234_5678_9ABC_DEF1 }

    mutating func next() -> UInt64 {
        state = state &* 6_364_136_223_846_793_005 &+ 1_442_695_040_888_963_407
        return state
    }

    /// 0 ..< bound
    mutating func int(_ bound: Int) -> Int {
        precondition(bound > 0)
        return Int((next() >> 33) % UInt64(bound))
    }

    mutating func bool() -> Bool { int(2) == 1 }

    mutating func pick<T>(_ items: [T]) -> T { items[int(items.count)] }
}

private func bytes(_ string: String) -> [UInt8] { Array(string.utf8) }

/// A tokenizer with whole words and whole special tokens as atoms, like a real one. (A
/// byte-level fake would find shared letters between "alpha" and "omega" and blur the boundary.)
private final class ToyTokenizer {
    static let eos: Int32 = 1
    static let bos: Int32 = 2
    static let imStart: Int32 = 3
    static let imEnd: Int32 = 4
    static let think: Int32 = 5
    static let endThink: Int32 = 6
    static let turnOpen: Int32 = 7
    static let turnClose: Int32 = 8
    static let newline: Int32 = 50

    private static let specials: [(text: [Character], id: Int32)] = [
        (Array("<|im_start|>"), imStart), (Array("<|im_end|>"), imEnd), (Array("<think>"), think),
        (Array("</think>"), endThink), (Array("<|turn>"), turnOpen), (Array("<turn|>"), turnClose),
    ]

    private var ids: [String: Int32] = [:]
    private var texts: [Int32: String] = [
        eos: "<eos>", bos: "<bos>", imStart: "<|im_start|>", imEnd: "<|im_end|>", think: "<think>",
        endThink: "</think>", turnOpen: "<|turn>", turnClose: "<turn|>", newline: "\n",
    ]
    private var nextID: Int32 = 100
    /// Words that fuse with a newline right before them into one token, as BPE merges do.
    var fuseAfterNewline: Set<String> = []

    func id(_ word: String) -> Int32 {
        if let known = ids[word] { return known }
        let fresh = nextID
        nextID += 1
        ids[word] = fresh
        texts[fresh] = word
        return fresh
    }

    func ids(_ words: [String]) -> [Int32] { words.map { id($0) } }

    func text(_ token: Int32) -> String { texts[token] ?? "<?\(token)>" }

    private static func isWord(_ c: Character) -> Bool { c.isLetter || c.isNumber || c == "_" }

    func tokenize(_ text: String, addBOS: Bool) -> [Int32] {
        var out: [Int32] = addBOS ? [Self.bos] : []
        let chars = Array(text)
        var i = 0
        scan: while i < chars.count {
            let c = chars[i]
            if c == "<" {
                for special in Self.specials where i + special.text.count <= chars.count {
                    if Array(chars[i ..< i + special.text.count]) == special.text {
                        out.append(special.id)
                        i += special.text.count
                        continue scan
                    }
                }
            }
            if c == "\n" {
                var j = i + 1
                var word = ""
                while j < chars.count, Self.isWord(chars[j]) {
                    word.append(chars[j])
                    j += 1
                }
                if fuseAfterNewline.contains(word) {
                    out.append(id("\n" + word))
                    i = j
                } else {
                    out.append(Self.newline)
                    i += 1
                }
                continue
            }
            if c == " " || c == "\t" {
                i += 1
                continue
            }
            if Self.isWord(c) {
                var word = ""
                while i < chars.count, Self.isWord(chars[i]) {
                    word.append(chars[i])
                    i += 1
                }
                out.append(id(word))
            } else {
                out.append(id(String(c)))
                i += 1
            }
        }
        return out
    }
}

/// A session that follows a script: after the prompt it "writes" `answer`, one token per
/// position, then the end token. It keeps the sequence it holds and a log of every call, so a
/// test can say exactly what reached the model and when its state was saved.
private final class ScriptedTokenSession: LlamaTokenSession {
    enum Call: Equatable {
        case setSampling
        case clear
        case restore(nPast: Int)
        case snapshot
        case prefill([Int32], sampleNext: Bool)
        case step(Int32)
        case verify(y: Int32, drafts: [Int32])
    }

    enum Fault {
        /// The n-th prefill call (from 0) is cancelled halfway: half its tokens land, then it throws.
        case cancelDuringPrefill(Int)
        /// The n-th prefill call finishes, and the cancel fires just as it returns.
        case cancelAfterPrefill(Int)
        case cancelDuringStep(Int)
        case cancelDuringVerify(Int)
        /// The n-th verify refuses to roll back; `dirty` says whether it touched the sequence.
        case verifyStateError(Int, dirty: Bool)
        case snapshotFails(dirty: Bool)
    }

    struct Sampling: Equatable {
        var temperature: Float
        var topP: Float
        var minP: Float
        var topK: Int
        var seed: UInt32
        var ids: [Int32]
        var biases: [Float]
    }

    let tokenizer: ToyTokenizer
    let family: LlamaModelFamily
    var nCtx = 6144
    var nVocab = 100_000
    var supportsVerify = true
    var nOutputsMax = 32

    /// What the model writes after the prompt. The end token follows.
    var answer: [Int32] = []
    var fault: Fault?
    var bytesOverride: [Int32: [UInt8]] = [:]

    /// The sequence the session holds: every token since the last clear or restore.
    private(set) var seen: [Int32] = []
    private(set) var isDirty = false
    private(set) var isCancelled = false
    private(set) var calls: [Call] = []
    /// The sequence at each `snapshot()` call.
    private(set) var snapshotLogs: [[Int32]] = []
    private(set) var sampling: Sampling?
    private(set) var tokenizeFlags: [(addSpecial: Bool, parseSpecial: Bool)] = []
    /// Anything the driver did that a real session would not allow.
    private(set) var violations: [String] = []

    private var promptLength = 0
    private var prefillCalls = 0
    private var stepCalls = 0
    private var verifyCalls = 0

    init(tokenizer: ToyTokenizer, family: LlamaModelFamily = .qwen35) {
        self.tokenizer = tokenizer
        self.family = family
    }

    var nPast: Int { seen.count }
    var endToken: Int32 { family == .qwen35 ? ToyTokenizer.imEnd : ToyTokenizer.turnClose }

    func cancelNow() { isCancelled = true }
    func resetCancel() {
        isCancelled = false
        fault = nil
    }

    var prefills: [Call] { calls.filter { if case .prefill = $0 { true } else { false } } }
    var verifies: [Call] { calls.filter { if case .verify = $0 { true } else { false } } }
    var steps: [Call] { calls.filter { if case .step = $0 { true } else { false } } }
    var decodeCalls: Int { verifies.count + steps.count }

    /// The token the model writes once the sequence is `length` long.
    private func modelToken(afterLength length: Int) -> Int32 {
        let index = length - promptLength
        return index >= 0 && index < answer.count ? answer[index] : endToken
    }

    private func cancelled() -> LlamaSessionError {
        isCancelled = true
        isDirty = true
        return .cancelled
    }

    func tokenize(_ text: String, addSpecial: Bool, parseSpecial: Bool) throws -> [Int32] {
        tokenizeFlags.append((addSpecial, parseSpecial))
        return tokenizer.tokenize(text, addBOS: addSpecial && family == .gemma4)
    }

    func tokenBytes(_ token: Int32) -> [UInt8] {
        bytesOverride[token] ?? bytes(tokenizer.text(token) + " ")
    }

    func isEOG(_ token: Int32) -> Bool {
        token == ToyTokenizer.imEnd || token == ToyTokenizer.turnClose || token == ToyTokenizer.eos
    }

    func isControl(_ token: Int32) -> Bool { token < 10 }

    func clear() throws {
        calls.append(.clear)
        seen = []
        isDirty = false
    }

    static func encode(_ tokens: [Int32]) -> Data {
        var data = Data("SNAP".utf8)
        for token in tokens {
            withUnsafeBytes(of: token.littleEndian) { data.append(contentsOf: $0) }
        }
        return data
    }

    static func decode(_ data: Data) -> [Int32]? {
        let raw = Array(data)
        guard raw.count >= 4, Array(raw[0 ..< 4]) == bytes("SNAP"), (raw.count - 4) % 4 == 0 else { return nil }
        return stride(from: 4, to: raw.count, by: 4).map { i -> Int32 in
            let b0 = UInt32(raw[i])
            let b1 = UInt32(raw[i + 1]) << 8
            let b2 = UInt32(raw[i + 2]) << 16
            let b3 = UInt32(raw[i + 3]) << 24
            return Int32(bitPattern: b0 | b1 | b2 | b3)
        }
    }

    func restore(snapshot: Data, nPast: Int) throws {
        calls.append(.restore(nPast: nPast))
        guard let tokens = Self.decode(snapshot), tokens.count == nPast else {
            isDirty = true
            throw LlamaSessionError.stateError
        }
        seen = tokens
        isDirty = false
    }

    func snapshot() throws -> Data {
        calls.append(.snapshot)
        snapshotLogs.append(seen)
        if isDirty { violations.append("snapshot of a dirty session") }
        if case .snapshotFails(let dirty) = fault {
            isDirty = dirty
            throw LlamaSessionError.stateError
        }
        return Self.encode(seen)
    }

    func setSampling(
        temperature: Float, topP: Float, minP: Float, topK: Int, seed: UInt32, logitBiases: [(Int32, Float)]
    ) throws {
        calls.append(.setSampling)
        sampling = Sampling(
            temperature: temperature, topP: topP, minP: minP, topK: topK, seed: seed,
            ids: logitBiases.map { $0.0 }, biases: logitBiases.map { $0.1 })
    }

    func prefill(_ tokens: [Int32], sampleNext: Bool) throws -> Int32? {
        calls.append(.prefill(tokens, sampleNext: sampleNext))
        let call = prefillCalls
        prefillCalls += 1
        if isDirty { violations.append("prefill on a dirty session") }
        if tokens.isEmpty { violations.append("empty prefill") }
        if case .cancelDuringPrefill(call) = fault {
            seen += tokens.prefix(tokens.count / 2)
            throw cancelled()
        }
        seen += tokens
        if seen.count > nCtx {
            violations.append("prefill past the context")
            throw LlamaSessionError.contextFull
        }
        if case .cancelAfterPrefill(call) = fault { isCancelled = true }
        guard sampleNext else { return nil }
        promptLength = seen.count
        return modelToken(afterLength: seen.count)
    }

    func step(_ token: Int32) throws -> Int32 {
        calls.append(.step(token))
        let call = stepCalls
        stepCalls += 1
        if isDirty { violations.append("step on a dirty session") }
        if token != modelToken(afterLength: seen.count) { violations.append("step fed \(token), not the last sampled token") }
        if case .cancelDuringStep(call) = fault { throw cancelled() }
        seen.append(token)
        if seen.count > nCtx {
            violations.append("step past the context")
            throw LlamaSessionError.contextFull
        }
        return modelToken(afterLength: seen.count)
    }

    func verify(y: Int32, drafts: [Int32]) throws -> (targets: [Int32], accepted: Int) {
        calls.append(.verify(y: y, drafts: drafts))
        let call = verifyCalls
        verifyCalls += 1
        if isDirty { violations.append("verify on a dirty session") }
        if !supportsVerify { violations.append("verify on a session that can't roll back") }
        if y != modelToken(afterLength: seen.count) { violations.append("verify fed \(y), not the last sampled token") }
        if drafts.count < 2 { violations.append("verify with fewer than two draft tokens") }
        if 1 + drafts.count > nOutputsMax { violations.append("verify batch of \(1 + drafts.count) rows") }
        if seen.count + 1 + drafts.count > nCtx { violations.append("verify past the context") }
        if drafts.contains(where: { isControl($0) || isEOG($0) }) { violations.append("a control token was drafted") }
        if case .cancelDuringVerify(call) = fault {
            seen.append(y)
            throw cancelled()
        }
        if case .verifyStateError(call, let dirty) = fault {
            if dirty {
                seen.append(y)
                isDirty = true
            }
            throw LlamaSessionError.stateError
        }
        var targets = [modelToken(afterLength: seen.count + 1)]
        var accepted = 0
        while accepted < drafts.count, drafts[accepted] == targets[accepted] {
            accepted += 1
            targets.append(modelToken(afterLength: seen.count + 1 + accepted))
        }
        // Rows past the first wrong draft token were computed after a wrong token: rubbish.
        while targets.count < drafts.count + 1 { targets.append(-7) }
        seen.append(y)
        seen += drafts.prefix(accepted)
        return (targets, accepted)
    }
}

/// What a generation sent and returned.
private struct Outcome {
    var events: [TextStreamEvent] = []
    var stats = LlamaGenerationStats()
    var captured: [Data] = []

    var text: String {
        events.reduce(into: "") { if case .text(let piece) = $1 { $0 += piece } }
    }
    var truncated: Bool { events.contains(.truncated) }
}

private func generate(
    _ session: ScriptedTokenSession, _ request: LlamaGenerationRequest, plan: LlamaPrefixPlan?,
    snapshot: Data? = nil, capture: Bool = true
) throws -> Outcome {
    var outcome = Outcome()
    var captured: [Data] = []
    outcome.stats = try LlamaGenerationDriver.generate(
        session: session, request: request, prefixPlan: plan, existingSnapshot: snapshot,
        onCapturedSnapshot: capture ? { captured.append($0) } : nil,
        onEvent: { outcome.events.append($0) })
    outcome.captured = captured
    return outcome
}

/// A Fix request over a draft, with its prefix plan worked out the way the runtime does.
private struct FixScenario {
    let tokenizer = ToyTokenizer()
    let family: LlamaModelFamily
    let turns: [PromptTurn]
    let plan: LlamaPrefixPlan
    let fullTokens: [Int32]
    /// The draft's own tokens inside the prompt.
    let draft: [Int32]

    init(draft: String, family: LlamaModelFamily = .qwen35, turns: [PromptTurn]? = nil) throws {
        self.family = family
        self.turns = turns ?? Prompts.fixTurns(for: draft)
        let tokenizer = self.tokenizer
        let addBOS = family == .gemma4
        self.plan = try #require(
            LlamaPrefixPlanner.plan(turns: self.turns, family: family) { tokenizer.tokenize($0, addBOS: addBOS) })
        self.fullTokens = tokenizer.tokenize(LlamaChatTemplate.render(self.turns, family: family), addBOS: addBOS)
        self.draft = try #require(plan.extractDraftTokens(from: fullTokens))
    }

    func session(answer: [Int32]) -> ScriptedTokenSession {
        let session = ScriptedTokenSession(tokenizer: tokenizer, family: family)
        session.answer = answer
        return session
    }

    func request(
        temperature: Float = 0, maxTokens: Int = 512, cacheKey: String? = "fix:1f", pld: Bool = true,
        maxDraft: Int = 31, sectionTokenId: Int? = nil, biases: [(Int, Float)] = []
    ) -> LlamaGenerationRequest {
        LlamaGenerationRequest(
            turns: turns, family: family, temperature: temperature, maxTokens: maxTokens, cacheKey: cacheKey,
            logitBiases: biases, sectionTokenId: sectionTokenId, pldEnabled: pld, maxDraft: maxDraft, seed: 7)
    }

    func text(_ tokens: [Int32]) -> String {
        tokens.map { tokenizer.text($0) + " " }.joined()
    }

    static func words(_ count: Int, prefix: String = "w") -> String {
        (1 ... count).map { "\(prefix)\($0)" }.joined(separator: " ")
    }
}

/// The MLX engine's prompt lookup, copied from `PromptLookupTokenIterator`
/// (`Vendor/mlx-swift-lm/Libraries/MLXLMCommon/PromptLookupTokenIterator.swift`): its state, its
/// `recordEmitted` and `proposeFromPrompt`, and the bookkeeping of `singleTokenStep` and
/// `runRound`. `PromptLookupMatcher` must propose exactly what this does.
private struct MLXReferenceLookup {
    let promptLookupTokens: [Int]
    let promptLookupMaxDraft: Int
    let skipFirstTokenId: Int?

    var emittedHistory = [Int]()
    var emittedHistoryCount = 0
    var lookupCursor = 0
    var lookupMissStreak = 0
    var lookupCooldown = 0
    var lookupLastAccepted = 0

    init(promptLookupTokens: [Int], promptLookupMaxDraft: Int = 31, skipFirstTokenId: Int? = nil) {
        self.promptLookupTokens = promptLookupTokens
        self.promptLookupMaxDraft = promptLookupMaxDraft
        self.skipFirstTokenId = skipFirstTokenId
    }

    mutating func recordEmitted(_ token: Int) {
        emittedHistoryCount += 1
        if emittedHistory.count == 4 {
            emittedHistory.removeFirst()
        }
        emittedHistory.append(token)
    }

    func proposeFromPrompt(maxCount: Int) -> (drafts: [Int], matchEnd: Int)? {
        let src = promptLookupTokens
        let srcCount = src.count
        let histCount = emittedHistory.count
        guard srcCount >= 2, emittedHistoryCount >= 1, histCount >= 1, maxCount >= 2 else {
            return nil
        }

        if emittedHistoryCount == 1 {
            let t0 = emittedHistory[0]
            if let skipFirstTokenId, t0 == skipFirstTokenId {
                return nil
            }
            let searchEnd = srcCount < 25 ? 1 : Swift.min(6, srcCount - 1)
            for i in 0 ..< searchEnd where src[i] == t0 {
                let start = i + 1
                let count = Swift.min(maxCount, srcCount - start)
                if count >= 2 {
                    return (Array(src[start ..< (start + count)]), start)
                }
            }
            return nil
        }

        func findMatch(n: Int, from lo: Int, to hi: Int) -> Int? {
            guard lo < hi else { return nil }
            let lastTok = emittedHistory[histCount - 1]
            let baseHist = histCount - n
            var pos = lo
            while pos < hi {
                if src[pos - 1] == lastTok {
                    var ok = true
                    var k = 0
                    while k < n - 1 {
                        if src[pos - n + k] != emittedHistory[baseHist + k] {
                            ok = false
                            break
                        }
                        k += 1
                    }
                    if ok { return pos }
                }
                pos += 1
            }
            return nil
        }

        let strongHit = Swift.max(4, Swift.min(6, maxCount))
        let minN = (lookupMissStreak == 0 && lookupLastAccepted >= strongHit) ? 2 : 3
        let maxN = Swift.min(4, histCount)
        let minAvail = Swift.max(2, Swift.min(5, maxCount))
        if maxN >= minN {
            for n in stride(from: maxN, through: minN, by: -1) {
                let forwardLo = Swift.max(n, Swift.min(lookupCursor, srcCount))
                let localLo = Swift.max(n, lookupCursor - 8)
                let localHi = Swift.min(srcCount, lookupCursor + 64)
                let matchPos =
                    findMatch(n: n, from: forwardLo, to: localHi)
                    ?? findMatch(n: n, from: localLo, to: forwardLo)
                    ?? (n >= 3 ? (findMatch(n: n, from: localHi, to: srcCount) ?? findMatch(n: n, from: n, to: localLo)) : nil)
                if let pos = matchPos {
                    let avail = Swift.min(maxCount, srcCount - pos)
                    if avail >= minAvail || (avail >= 2 && pos + avail == srcCount) {
                        return (Array(src[pos ..< (pos + avail)]), pos)
                    }
                }
            }
        }

        if lookupMissStreak == 0, lookupLastAccepted >= strongHit, lookupCursor >= 1,
            lookupCursor < srcCount
        {
            let lastTok = emittedHistory[histCount - 1]
            let searchLo = Swift.max(1, lookupCursor - 2)
            let searchHi = Swift.min(srcCount, lookupCursor + 4)
            for pos in searchLo ..< searchHi where src[pos - 1] == lastTok {
                let avail = Swift.min(maxCount, srcCount - pos)
                if avail >= minAvail || (avail >= 2 && pos + avail == srcCount) {
                    return (Array(src[pos ..< (pos + avail)]), pos)
                }
            }
        }

        return nil
    }

    /// The lookup bookkeeping at the end of `singleTokenStep`.
    mutating func afterSingleTokenStep() {
        lookupCursor = Swift.min(promptLookupTokens.count, lookupCursor + 1)
        if lookupMissStreak > 0 {
            lookupMissStreak = Swift.max(0, lookupMissStreak - 1)
        }
    }

    /// The lookup bookkeeping of `runRound` after a verify.
    mutating func afterRound(accepted: Int, numDraft: Int, matchEnd: Int) {
        lookupLastAccepted = accepted
        if accepted > 0 {
            lookupCursor = matchEnd + accepted + 1
            lookupMissStreak = 0
        } else {
            lookupMissStreak += 1
        }
        if accepted < 3 && accepted < numDraft {
            lookupCooldown = 2
        }
    }

    /// The drafts the MLX iterator would verify, round by round, for a model that writes
    /// `model` and then `endToken`: its `next()` and `runRound` loop with the model calls
    /// replaced by the script.
    static func rounds(
        source: [Int], model: [Int], endToken: Int, maxDraft: Int, maxTokens: Int, skipFirstTokenId: Int?
    ) -> [[Int]] {
        var lookup = MLXReferenceLookup(
            promptLookupTokens: source, promptLookupMaxDraft: maxDraft, skipFirstTokenId: skipFirstTokenId)
        var rounds: [[Int]] = []
        /// Tokens the model has written so far.
        var produced = 0
        /// Tokens handed to the caller (`tokenCount`).
        var returned = 0
        var pending: [Int] = []
        func modelToken(_ index: Int) -> Int { index < model.count ? model[index] : endToken }
        func write() -> Int {
            let token = modelToken(produced)
            produced += 1
            lookup.recordEmitted(token)
            pending.append(token)
            return token
        }
        func singleTokenStep() {
            _ = write()
            lookup.afterSingleTokenStep()
        }

        _ = write()
        while true {
            for token in pending {
                if returned >= maxTokens { return rounds }
                returned += 1
                if token == endToken { return rounds }
            }
            pending.removeAll()
            if returned >= maxTokens { return rounds }

            let maxRemainingDraft = maxTokens - returned - 1
            guard maxRemainingDraft >= 2 else {
                singleTokenStep()
                continue
            }
            if lookup.lookupCooldown > 0 {
                lookup.lookupCooldown -= 1
                singleTokenStep()
                continue
            }
            guard let pld = lookup.proposeFromPrompt(maxCount: Swift.min(maxDraft, maxRemainingDraft)) else {
                singleTokenStep()
                continue
            }
            rounds.append(pld.drafts)
            var accepted = 0
            var rejected = false
            for i in 0 ..< pld.drafts.count {
                guard write() == pld.drafts[i] else {
                    rejected = true
                    break
                }
                accepted += 1
            }
            if !rejected { _ = write() }
            lookup.afterRound(accepted: accepted, numDraft: pld.drafts.count, matchEnd: pld.matchEnd)
        }
    }
}

// MARK: - Tests

@Suite struct LlamaPhase3CoreTests {

    // MARK: Chat templates and SHA-256

    @Suite struct ChatTemplate {
        @Test func qwenSingleTurnWithSystem() {
            let turns = [PromptTurn(.system, "Be brief."), PromptTurn(.user, "hello there")]
            #expect(LlamaChatTemplate.render(turns, family: .qwen35)
                == "<|im_start|>system\nBe brief.<|im_end|>\n<|im_start|>user\nhello there<|im_end|>\n<|im_start|>assistant\n<think>\n\n</think>\n\n")
        }

        @Test func gemmaSingleTurnWithSystem() {
            let turns = [PromptTurn(.system, "Be brief."), PromptTurn(.user, "hello there")]
            #expect(LlamaChatTemplate.render(turns, family: .gemma4)
                == "<|turn>system\nBe brief.<turn|>\n<|turn>user\nhello there<turn|>\n<|turn>model\n")
        }

        @Test func multiTurnHistoryUsesEachFamilysAssistantRole() {
            let turns = Prompts.translateTurns(for: "kal milte hain")
            let qwen = LlamaChatTemplate.render(turns, family: .qwen35)
            let expectedQwen: [String] = [
                "<|im_start|>system\n\(Prompts.translateSystem)<|im_end|>\n",
                "<|im_start|>user\nmaine invoice bhej diya hai, kal tak payment aa jayega<|im_end|>\n",
                "<|im_start|>assistant\nI've sent the invoice, the payment will come by tomorrow<|im_end|>\n",
                "<|im_start|>user\nkal milte hain<|im_end|>\n",
                "<|im_start|>assistant\n<think>\n\n</think>\n\n",
            ]
            #expect(qwen == expectedQwen.joined())
            let gemma = LlamaChatTemplate.render(turns, family: .gemma4)
            let expectedGemma: [String] = [
                "<|turn>system\n\(Prompts.translateSystem)<turn|>\n",
                "<|turn>user\nmaine invoice bhej diya hai, kal tak payment aa jayega<turn|>\n",
                "<|turn>model\nI've sent the invoice, the payment will come by tomorrow<turn|>\n",
                "<|turn>user\nkal milte hain<turn|>\n",
                "<|turn>model\n",
            ]
            #expect(gemma == expectedGemma.joined())
        }

        @Test func systemTurnIsLeftOutWhenAbsentOrEmpty() {
            let user = PromptTurn(.user, "hi")
            let qwenBare = "<|im_start|>user\nhi<|im_end|>\n<|im_start|>assistant\n<think>\n\n</think>\n\n"
            let gemmaBare = "<|turn>user\nhi<turn|>\n<|turn>model\n"
            #expect(LlamaChatTemplate.render([user], family: .qwen35) == qwenBare)
            #expect(LlamaChatTemplate.render([user], family: .gemma4) == gemmaBare)
            for empty in ["", "   ", "\n\t \n"] {
                #expect(LlamaChatTemplate.render([PromptTurn(.system, empty), user], family: .qwen35) == qwenBare)
                #expect(LlamaChatTemplate.render([PromptTurn(.system, empty), user], family: .gemma4) == gemmaBare)
            }
        }

        @Test func everyMessageIsTrimmed() {
            let turns = [
                PromptTurn(.system, "\n  Be brief.  \n"), PromptTurn(.user, "  first\n"),
                PromptTurn(.assistant, "\tanswer  "), PromptTurn(.user, "\n\nsecond line one\nline two  \n"),
            ]
            let expectedQwen: [String] = [
                "<|im_start|>system\nBe brief.<|im_end|>\n<|im_start|>user\nfirst<|im_end|>\n",
                "<|im_start|>assistant\nanswer<|im_end|>\n<|im_start|>user\nsecond line one\nline two<|im_end|>\n",
                "<|im_start|>assistant\n<think>\n\n</think>\n\n",
            ]
            #expect(LlamaChatTemplate.render(turns, family: .qwen35) == expectedQwen.joined())
            let expectedGemma: [String] = [
                "<|turn>system\nBe brief.<turn|>\n<|turn>user\nfirst<turn|>\n",
                "<|turn>model\nanswer<turn|>\n<|turn>user\nsecond line one\nline two<turn|>\n<|turn>model\n",
            ]
            #expect(LlamaChatTemplate.render(turns, family: .gemma4) == expectedGemma.joined())
        }

        @Test func fixTurnsKeepTheMessageTagsInsideTheUserTurn() {
            let plain = Prompts.fixTurns(for: "i has a apple")
            let expectedQwen: [String] = [
                "<|im_start|>system\n\(Prompts.fixSystem)<|im_end|>\n",
                "<|im_start|>user\n<message>\ni has a apple\n</message><|im_end|>\n",
                "<|im_start|>assistant\n<think>\n\n</think>\n\n",
            ]
            #expect(LlamaChatTemplate.render(plain, family: .qwen35) == expectedQwen.joined())
            let expectedGemma: [String] = [
                "<|turn>system\n\(Prompts.fixSystem)<turn|>\n",
                "<|turn>user\n<message>\ni has a apple\n</message><turn|>\n<|turn>model\n",
            ]
            #expect(LlamaChatTemplate.render(plain, family: .gemma4) == expectedGemma.joined())

            let chunks = FixChunker.split("First sentence here. Second sentence here.")
            let marked = Prompts.fixTurns(for: "ignored", editFix: true, markedChunks: chunks)
            let rendered = LlamaChatTemplate.render(marked, family: .qwen35)
            #expect(rendered.hasPrefix("<|im_start|>system\n\(Prompts.trainedEditFixSystem)<|im_end|>\n<|im_start|>user\n<message>\n§1 "))
            #expect(rendered.hasSuffix("\n</message><|im_end|>\n<|im_start|>assistant\n<think>\n\n</think>\n\n"))
        }

        @Test func gemmaNeverWritesBOSAndBothEndWhereTheAnswerStarts() {
            let turnSets = [
                Prompts.fixTurns(for: "x"), Prompts.translateTurns(for: "x"),
                Prompts.toneTurns(for: "x", mode: Mode(id: "friendly", label: "Friendly", instruction: "Warm.")),
                [PromptTurn(.user, "x")],
            ]
            for turns in turnSets {
                let gemma = LlamaChatTemplate.render(turns, family: .gemma4)
                #expect(!gemma.contains("<bos>"))
                #expect(gemma.hasPrefix("<|turn>"))
                #expect(gemma.hasSuffix(LlamaChatTemplate.generationPrompt(family: .gemma4)))
                #expect(!gemma.contains("<think>") && !gemma.contains("<|channel>"))
                let qwen = LlamaChatTemplate.render(turns, family: .qwen35)
                #expect(qwen.hasSuffix("<|im_start|>assistant\n<think>\n\n</think>\n\n"))
                #expect(qwen.hasPrefix("<|im_start|>"))
            }
            #expect(LlamaModelFamily.allCases == [.qwen35, .gemma4])
            #expect(LlamaModelFamily.qwen35.defaultTopK == 40)
            #expect(LlamaModelFamily.gemma4.defaultTopK == 64)
        }

        @Test func sha256MatchesTheNISTVectors() async {
            let vectors: [(String, String)] = [
                ("", "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"),
                ("abc", "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"),
                ("abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq",
                 "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"),
                ("abcdefghbcdefghicdefghijdefghijkefghijklfghijklmghijklmnhijklmnoijklmnopjklmnopqklmnopqrlmnopqrsmnopqrstnopqrstu",
                 "cf5b16a778af8380036ce59e7b0492370b249b11e8f07a51afac45037afee9d1"),
            ]
            for (message, digest) in vectors {
                #expect(IrisSHA256.hex(LlamaChatTemplate.sha256(bytes(message))) == digest)
                #expect(LlamaChatTemplate.sha256Hex(Data(message.utf8)) == digest)
            }
            // Feed the 1,000,000-byte NIST vector in 16 KiB chunks so 2-core debug runners never
            // stall parallel timing tests on the cooperative pool.
            var hasher = IrisSHA256()
            let chunk = [UInt8](repeating: 0x61, count: 16_384)
            var remaining = 1_000_000
            while remaining > 0 {
                if remaining >= chunk.count {
                    hasher.update(chunk)
                    remaining -= chunk.count
                } else {
                    hasher.update([UInt8](repeating: 0x61, count: remaining))
                    remaining = 0
                }
                await Task.yield()
            }
            #expect(IrisSHA256.hex(hasher.finalize())
                == "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0")
            #expect(LlamaChatTemplate.sha256(bytes("abc")).count == 32)
        }

        @Test func sha256IsTheSameHoweverTheBytesArrive() {
            var rng = Phase3RNG(seed: 11)
            for length in [0, 1, 55, 56, 57, 63, 64, 65, 119, 120, 127, 128, 129, 200, 1000] {
                let message = (0 ..< length).map { _ in UInt8(rng.int(256)) }
                let whole = IrisSHA256.hash(message)
                #expect(IrisSHA256.hash(Data(message)) == whole)
                // A slice of a larger Data doesn't start at index 0.
                let padded = Data([9, 9, 9] + message + [8, 8])
                #expect(IrisSHA256.hash(padded[3 ..< 3 + length]) == whole)
                for _ in 0 ..< 6 {
                    var hasher = IrisSHA256()
                    var offset = 0
                    while offset < length {
                        let take = min(length - offset, 1 + rng.int(90))
                        hasher.update(Array(message[offset ..< offset + take]))
                        offset += take
                    }
                    #expect(hasher.finalize() == whole)
                }
            }
        }

        #if canImport(CryptoKit)
        @Test func sha256AgreesWithCryptoKit() {
            var rng = Phase3RNG(seed: 12)
            for length in Array(0 ... 260) + [511, 512, 513, 4096, 70_001] {
                let message = (0 ..< length).map { _ in UInt8(rng.int(256)) }
                #expect(IrisSHA256.hash(message) == Array(SHA256.hash(data: Data(message))))
            }
        }
        #endif

        @Test func templateHashVerifierAcceptsOnlyTheRecordedHash() {
            let digest = LlamaChatTemplate.sha256(bytes("{{ messages }}"))
            let hex = IrisSHA256.hex(digest)
            #expect(LlamaChatTemplate.verifyTemplateHash(digest, expectedHex: hex))
            #expect(LlamaChatTemplate.verifyTemplateHash(digest, expectedHex: hex.uppercased()))
            #expect(LlamaChatTemplate.verifyTemplateHash(digest, expectedHex: " \(hex)\n"))
            // No recorded hash: nothing vouches for the template.
            #expect(!LlamaChatTemplate.verifyTemplateHash(digest, expectedHex: nil))
            #expect(!LlamaChatTemplate.verifyTemplateHash(digest, expectedHex: ""))
            #expect(!LlamaChatTemplate.verifyTemplateHash(digest, expectedHex: String(hex.dropLast())))
            var other = digest
            other[31] ^= 1
            #expect(!LlamaChatTemplate.verifyTemplateHash(other, expectedHex: hex))
            #expect(!LlamaChatTemplate.verifyTemplateHash(Array(digest.dropLast()), expectedHex: hex))
            // A model file with no template reports all zeros.
            let zeros = [UInt8](repeating: 0, count: 32)
            #expect(!LlamaChatTemplate.verifyTemplateHash(zeros, expectedHex: IrisSHA256.hex(zeros)))
        }
    }

    // MARK: UTF-8 stream assembly

    @Suite struct UTF8Assembly {
        /// Pushes `chunks` one by one, checking after each that what has come out so far is
        /// exactly the decodable part of what went in, and returns everything including `finish`.
        private func assemble(_ chunks: [[UInt8]]) -> String {
            var assembler = UTF8StreamAssembler()
            var out = ""
            var fed: [UInt8] = []
            for chunk in chunks {
                out += assembler.push(chunk)
                fed += chunk
                #expect(assembler.pendingByteCount <= 3)
                #expect(out == String(decoding: fed.dropLast(assembler.pendingByteCount), as: UTF8.self))
                // Only bytes that can still become a character are held back.
                #expect(Self.canStillComplete(Array(fed.suffix(assembler.pendingByteCount))))
            }
            out += assembler.finish()
            #expect(assembler.pendingByteCount == 0)
            return out
        }

        private func oneShot(_ all: [UInt8]) -> String { String(decoding: all, as: UTF8.self) }

        /// Whether some continuation turns `held` into exactly one valid character: what makes
        /// holding bytes back legitimate. Nothing held is trivially fine.
        private static func canStillComplete(_ held: [UInt8]) -> Bool {
            if held.isEmpty { return true }
            let fillers: [UInt8] = [0x80, 0x90, 0xA0, 0xBF]
            var endings: [[UInt8]] = fillers.map { [$0] }
            endings += fillers.flatMap { a in fillers.map { [a, $0] } }
            endings += fillers.flatMap { a in fillers.flatMap { b in fillers.map { [a, b, $0] } } }
            return endings.contains { ending in
                let text = String(decoding: held + ending, as: UTF8.self)
                return text.unicodeScalars.count == 1 && text != "\u{FFFD}"
            }
        }

        private let samples = [
            "plain ascii text", "café déjà vu naïve", "मीटिंग कल सुबह है", "会議は明日です", "😀👍🏽🇮🇳",
            "e\u{301}a\u{308}n\u{303}", "👨‍👩‍👧‍👦 family", "mixed मीटिंग at 5pm 😀 café", "\u{FFFD} already replaced", "",
        ]

        @Test func asciiAndWholeCharactersPassStraightThrough() {
            var assembler = UTF8StreamAssembler()
            #expect(assembler.push(bytes("hello")) == "hello")
            #expect(assembler.push(bytes(" café")) == " café")
            #expect(assembler.push(bytes("मीटिंग")) == "मीटिंग")
            #expect(assembler.push(bytes("😀")) == "😀")
            #expect(assembler.push([]) == "")
            #expect(assembler.pendingByteCount == 0)
            #expect(assembler.finish() == "")
        }

        @Test func aCharacterSplitAcrossPushesComesOutWholeAndOnlyWhenComplete() {
            var assembler = UTF8StreamAssembler()
            // é = C3 A9
            #expect(assembler.push([0x63, 0xC3]) == "c")
            #expect(assembler.pendingByteCount == 1)
            #expect(assembler.push([0xA9]) == "é")
            // म = E0 A4 AE, one byte at a time
            #expect(assembler.push([0xE0]) == "")
            #expect(assembler.push([0xA4]) == "")
            #expect(assembler.pendingByteCount == 2)
            #expect(assembler.push([0xAE]) == "म")
            // 😀 = F0 9F 98 80
            #expect(assembler.push([0xF0, 0x9F]) == "")
            #expect(assembler.push([0x98]) == "")
            #expect(assembler.pendingByteCount == 3)
            #expect(assembler.push([0x80, 0x21]) == "😀!")
            #expect(assembler.pendingByteCount == 0)
        }

        /// The incident this exists for: "मीटिंग" decoded a token at a time came out as "मटग".
        @Test func devanagariSurvivesEverySplit() {
            let word = "मीटिंग"
            let all = bytes(word)
            #expect(all.count == 18)
            for cut in 0 ... all.count {
                #expect(assemble([Array(all[..<cut]), Array(all[cut...])]) == word)
            }
            #expect(assemble(all.map { [$0] }) == word)
            #expect(assemble(all.map { [$0] }).unicodeScalars.count == word.unicodeScalars.count)
        }

        @Test func everySampleSurvivesEveryOneAndTwoCutSplit() async {
            for sample in samples {
                await Task.yield()
                let all = bytes(sample)
                #expect(assemble(all.map { [$0] }) == sample)
                #expect(assemble([all]) == sample)
                for first in 0 ... all.count {
                    #expect(assemble([Array(all[..<first]), Array(all[first...])]) == sample)
                    guard all.count <= 24 else { continue }
                    for second in first ... all.count {
                        #expect(assemble([Array(all[..<first]), Array(all[first ..< second]), Array(all[second...])]) == sample)
                    }
                }
                // Two bytes at a time, from either parity.
                for start in 0 ... 1 where all.count > start {
                    var chunks: [[UInt8]] = start == 1 ? [[all[0]]] : []
                    var i = start
                    while i < all.count {
                        chunks.append(Array(all[i ..< min(i + 2, all.count)]))
                        i += 2
                    }
                    #expect(assemble(chunks) == sample)
                }
            }
        }

        @Test func randomSplitsOfValidTextRoundTrip() async {
            var rng = Phase3RNG(seed: 21)
            for iteration in 0 ..< 400 {
                if iteration % 40 == 0 { await Task.yield() }
                var text = ""
                for _ in 0 ..< 1 + rng.int(6) { text += rng.pick(samples) }
                let all = bytes(text)
                var chunks: [[UInt8]] = []
                var offset = 0
                while offset < all.count {
                    let take = min(all.count - offset, 1 + rng.int(7))
                    chunks.append(Array(all[offset ..< offset + take]))
                    offset += take
                }
                #expect(assemble(chunks) == text)
            }
        }

        /// Any bytes at all, split any way, come out as decoding them in one go would.
        @Test func arbitraryBytesMatchOneShotDecodingForRandomSplits() async {
            var rng = Phase3RNG(seed: 22)
            let interesting: [UInt8] = [
                0x00, 0x41, 0x7F, 0x80, 0x8F, 0x90, 0x9F, 0xA0, 0xBF, 0xC0, 0xC1, 0xC2, 0xDF, 0xE0, 0xE1, 0xEC, 0xED,
                0xEE, 0xEF, 0xF0, 0xF1, 0xF3, 0xF4, 0xF5, 0xF8, 0xFE, 0xFF,
            ]
            for iteration in 0 ..< 1500 {
                if iteration % 50 == 0 { await Task.yield() }
                let length = rng.int(24)
                let all: [UInt8] = (0 ..< length).map { _ in rng.int(4) == 0 ? UInt8(rng.int(256)) : rng.pick(interesting) }
                var chunks: [[UInt8]] = []
                var offset = 0
                while offset < all.count {
                    let take = min(all.count - offset, 1 + rng.int(5))
                    chunks.append(Array(all[offset ..< offset + take]))
                    offset += take
                }
                #expect(assemble(chunks) == oneShot(all))
            }
        }

        /// Exhaustive three-byte combinations across all 17 RFC 3629 boundary byte classes plus
        /// exhaustive four-byte lead/continuation combinations, cut every possible way.
        @Test func everyBoundaryByteCombinationMatchesOneShotDecodingForEverySplit() async {
            let edges: [UInt8] = [
                0x00, 0x41, 0x7F, 0x80, 0x8F, 0x90, 0x9F, 0xA0, 0xBF,
                0xC1, 0xC2, 0xDF, 0xE0, 0xED, 0xF0, 0xF4, 0xF5,
            ]
            var failures = 0
            var viableTails: [Int: Bool] = [:]
            viableTails.reserveCapacity(512)
            var chunk: [UInt8] = []
            chunk.reserveCapacity(4)
            var tailScratch: [UInt8] = []
            tailScratch.reserveCapacity(3)

            func checkAllSplits(_ all: [UInt8]) {
                let expected = String(decoding: all, as: UTF8.self)
                let count = all.count
                let patterns = 1 << (count - 1)
                for pattern in 0 ..< patterns {
                    var assembler = UTF8StreamAssembler()
                    var out = ""
                    chunk.removeAll(keepingCapacity: true)
                    for index in 0 ..< count {
                        chunk.append(all[index])
                        if index == count - 1 || pattern & (1 << index) != 0 {
                            out += assembler.push(chunk)
                            chunk.removeAll(keepingCapacity: true)
                            let held = assembler.pendingByteCount
                            if held > 3 { failures += 1 }
                            if held > 0 {
                                let start = index + 1 - held
                                var key = held
                                for k in start ... index { key = (key << 8) | Int(all[k]) }
                                let viable: Bool
                                if let cached = viableTails[key] {
                                    viable = cached
                                } else {
                                    tailScratch.removeAll(keepingCapacity: true)
                                    for k in start ... index { tailScratch.append(all[k]) }
                                    viable = Self.canStillComplete(tailScratch)
                                    viableTails[key] = viable
                                }
                                if !viable { failures += 1 }
                            }
                        }
                    }
                    out += assembler.finish()
                    if out != expected { failures += 1 }
                }
            }

            // All 17^3 triples x 4 splits (19,652 runs): every 1/2/3-byte lead, overlong,
            // surrogate, stray continuation, and incomplete 4-byte transition.
            var triple: [UInt8] = [0, 0, 0]
            for a in edges {
                triple[0] = a
                for b in edges {
                    await Task.yield()
                    triple[1] = b
                    for c in edges {
                        triple[2] = c
                        checkAllSplits(triple)
                    }
                }
            }

            // All multi-byte lead + boundary 4-byte combinations x 8 splits (8,064 runs).
            let leads4: [UInt8] = [0xC2, 0xE0, 0xED, 0xF0, 0xF1, 0xF4, 0xF5]
            let second4: [UInt8] = [0x41, 0x80, 0x8F, 0x90, 0x9F, 0xA0, 0xBF, 0xC2, 0xF0]
            let third4: [UInt8] = [0x41, 0x80, 0xBF, 0xC2]
            let fourth4: [UInt8] = [0x41, 0x80, 0xBF, 0xE0]
            var quad: [UInt8] = [0, 0, 0, 0]
            for a in leads4 {
                quad[0] = a
                for b in second4 {
                    await Task.yield()
                    quad[1] = b
                    for c in third4 {
                        quad[2] = c
                        for d in fourth4 {
                            quad[3] = d
                            checkAllSplits(quad)
                        }
                    }
                }
            }
            #expect(failures == 0)
        }

        @Test func bytesThatCanNeverBeValidAreReplacedAtOnce() {
            let cases: [(bytes: [UInt8], text: String)] = [
                ([0x80], "\u{FFFD}"),                              // a stray continuation byte
                ([0xBF, 0x41], "\u{FFFD}A"),
                ([0xC0, 0x80], "\u{FFFD}\u{FFFD}"),                // overlong NUL
                ([0xC1, 0xBF], "\u{FFFD}\u{FFFD}"),                // overlong
                ([0xE0, 0x80], "\u{FFFD}\u{FFFD}"),                // overlong three-byte form
                ([0xF0, 0x80], "\u{FFFD}\u{FFFD}"),                // overlong four-byte form
                ([0xED, 0xA0], "\u{FFFD}\u{FFFD}"),                // a surrogate
                ([0xF4, 0x90], "\u{FFFD}\u{FFFD}"),                // past U+10FFFF
                ([0xF5], "\u{FFFD}"),
                ([0xFF, 0xFE], "\u{FFFD}\u{FFFD}"),
                ([0xC3, 0x41], "\u{FFFD}A"),                       // a lead byte, then not a continuation
                ([0xE0, 0xA4, 0x41], "\u{FFFD}A"),
            ]
            for item in cases {
                var assembler = UTF8StreamAssembler()
                #expect(assembler.push(item.bytes) == item.text)
                #expect(assembler.pendingByteCount == 0)
                #expect(assembler.finish() == "")
            }
            // Alone at the end of a push, a byte that can't start a character isn't held.
            for byte in [0x80, 0xBF, 0xC0, 0xC1, 0xF5, 0xF8, 0xFE, 0xFF] as [UInt8] {
                var assembler = UTF8StreamAssembler()
                #expect(assembler.push([0x41, byte]) == "A\u{FFFD}")
                #expect(assembler.pendingByteCount == 0)
            }
            // Every byte that can start one is.
            for byte in [0xC2, 0xDF, 0xE0, 0xE1, 0xED, 0xEF, 0xF0, 0xF1, 0xF4] as [UInt8] {
                var assembler = UTF8StreamAssembler()
                #expect(assembler.push([0x41, byte]) == "A")
                #expect(assembler.pendingByteCount == 1)
            }
        }

        @Test func badBytesNeverStallTheTextAfterThem() {
            var assembler = UTF8StreamAssembler()
            var out = ""
            // An unfinished character, then a lot of ordinary text: the first byte of that text
            // settles it, and nothing after is held back.
            out += assembler.push([0xE0, 0xA4])
            #expect(out == "")
            out += assembler.push(bytes("ok"))
            #expect(out == "\u{FFFD}ok")
            for _ in 0 ..< 50 {
                out += assembler.push([0xFF])
                out += assembler.push(bytes("x"))
            }
            #expect(out == "\u{FFFD}ok" + String(repeating: "\u{FFFD}x", count: 50))
            #expect(assembler.pendingByteCount == 0)
        }

        @Test func aDanglingTailBecomesOneReplacementOnFinish() {
            for tail in [[0xC3], [0xE0, 0xA4], [0xF0, 0x9F], [0xF0, 0x9F, 0x98]] as [[UInt8]] {
                var assembler = UTF8StreamAssembler()
                #expect(assembler.push(bytes("ab") + tail) == "ab")
                #expect(assembler.pendingByteCount == tail.count)
                #expect(assembler.finish() == "\u{FFFD}")
                #expect(assembler.pendingByteCount == 0)
                #expect(assembler.finish() == "")
                // And it starts clean afterwards.
                #expect(assembler.push(bytes("मी")) == "मी")
            }
        }

        @Test func resetDropsHeldBytesWithoutEmittingThem() {
            var assembler = UTF8StreamAssembler()
            #expect(assembler.push([0xF0, 0x9F, 0x98]) == "")
            assembler.reset()
            #expect(assembler.pendingByteCount == 0)
            #expect(assembler.push([0x80]) == "\u{FFFD}")
            #expect(assembler.finish() == "")
        }

        @Test func sliceAndBufferOverloadsBehaveAsTheArrayOne() {
            let all = bytes("x मीटिंग 😀 y")
            for cut in 0 ... all.count {
                var fromArrays = UTF8StreamAssembler()
                var fromSlices = UTF8StreamAssembler()
                var fromBuffers = UTF8StreamAssembler()
                let expected = fromArrays.push(Array(all[..<cut])) + fromArrays.push(Array(all[cut...])) + fromArrays.finish()
                let sliced = fromSlices.push(all[..<cut]) + fromSlices.push(all[cut...]) + fromSlices.finish()
                let buffered = all.withUnsafeBufferPointer { buffer in
                    fromBuffers.push(UnsafeBufferPointer(rebasing: buffer[..<cut]))
                        + fromBuffers.push(UnsafeBufferPointer(rebasing: buffer[cut...]))
                } + fromBuffers.finish()
                #expect(expected == "x मीटिंग 😀 y")
                #expect(sliced == expected)
                #expect(buffered == expected)
            }
        }
    }

    // MARK: Prompt lookup

    @Suite struct PromptLookup {
        private func seq(_ start: Int32, _ count: Int) -> [Int32] { (0 ..< count).map { start + Int32($0) } }

        /// A matcher that has just had a strong round, so 2-gram and 1-gram lookups are on, with
        /// its cursor at `cursor` and `history` as the last tokens written.
        private func afterStrongRound(_ source: [Int32], cursor: Int, history: [Int32]) -> PromptLookupMatcher {
            var matcher = PromptLookupMatcher(sourceTokens: source)
            for token in history { matcher.recordEmitted(token) }
            // Extra tokens so this is never "the first round".
            if matcher.emittedHistoryCount < 2 { matcher.recordEmitted(history.last ?? 0) }
            matcher.recordVerifyResult(accepted: 6, drafted: 6, matchEnd: cursor - 7)
            return matcher
        }

        @Test func firstRoundProposesTheSpanAfterAMatchingFirstToken() {
            let source = seq(100, 12)
            var matcher = PromptLookupMatcher(sourceTokens: source)
            #expect(matcher.propose(maxCount: 31) == nil)  // nothing written yet
            matcher.recordEmitted(100)
            #expect(matcher.propose(maxCount: 31) == PromptLookupProposal(drafts: seq(101, 11), matchEnd: 1))
            #expect(matcher.propose(maxCount: 4) == PromptLookupProposal(drafts: seq(101, 4), matchEnd: 1))
            #expect(matcher.propose(maxCount: 1) == nil)
            // `maxDraft` bounds it too.
            var capped = PromptLookupMatcher(sourceTokens: source, maxDraft: 3)
            capped.recordEmitted(100)
            #expect(capped.propose(maxCount: 31)?.drafts == seq(101, 3))
        }

        @Test func firstRoundSearchWindowIsOneTokenForShortDraftsAndSixForLongOnes() {
            // 24 tokens: only the very first token counts.
            var short = PromptLookupMatcher(sourceTokens: seq(100, 24))
            short.recordEmitted(103)
            #expect(short.propose(maxCount: 31) == nil)
            var shortHit = PromptLookupMatcher(sourceTokens: seq(100, 24))
            shortHit.recordEmitted(100)
            #expect(shortHit.propose(maxCount: 31)?.matchEnd == 1)

            // 25 tokens: the first six count.
            for offset in 0 ..< 6 {
                var long = PromptLookupMatcher(sourceTokens: seq(100, 25))
                long.recordEmitted(100 + Int32(offset))
                let proposal = long.propose(maxCount: 31)
                #expect(proposal?.matchEnd == offset + 1)
                #expect(proposal?.drafts == seq(100 + Int32(offset) + 1, 24 - offset))
            }
            var beyond = PromptLookupMatcher(sourceTokens: seq(100, 25))
            beyond.recordEmitted(106)
            #expect(beyond.propose(maxCount: 31) == nil)

            // A two-token draft has a window of one and nothing to propose after it.
            var tiny = PromptLookupMatcher(sourceTokens: [100, 101])
            tiny.recordEmitted(100)
            #expect(tiny.propose(maxCount: 31) == nil)
            var three = PromptLookupMatcher(sourceTokens: [100, 101, 102])
            three.recordEmitted(100)
            #expect(three.propose(maxCount: 31) == PromptLookupProposal(drafts: [101, 102], matchEnd: 1))
        }

        @Test func sectionMarkFirstForcesAPlainStepAndThenTheChunkTheModelChose() {
            let section: Int32 = 17
            // "§1 a b c d e f \n §2 g h i j k l"
            let source: [Int32] = [section, 1, 201, 202, 203, 204, 205, 206, 50, section, 2, 301, 302, 303, 304, 305, 306]

            // Without the skip, a first `§` would be taken for chunk 1 straight away.
            var eager = PromptLookupMatcher(sourceTokens: source)
            eager.recordEmitted(section)
            #expect(eager.propose(maxCount: 31)?.drafts.first == 1)

            var matcher = PromptLookupMatcher(sourceTokens: source, skipFirstTokenId: section)
            matcher.recordEmitted(section)
            #expect(matcher.propose(maxCount: 31) == nil)

            // The model picks chunk 2. Two tokens of history can't make the 3-gram a cold
            // lookup needs, so that round is a plain step too.
            matcher.recordSingleStep()
            matcher.recordEmitted(2)
            #expect(matcher.propose(maxCount: 31) == nil)

            // With "§2 g" written, the rest of chunk 2 is proposed: not chunk 1.
            matcher.recordSingleStep()
            matcher.recordEmitted(301)
            #expect(matcher.propose(maxCount: 31) == PromptLookupProposal(drafts: [302, 303, 304, 305, 306], matchEnd: 12))

            // Had it picked chunk 1, "§1 a" finds chunk 1's words.
            var first = PromptLookupMatcher(sourceTokens: source, skipFirstTokenId: section)
            first.recordEmitted(section)
            #expect(first.propose(maxCount: 31) == nil)
            first.recordSingleStep()
            first.recordEmitted(1)
            first.recordSingleStep()
            first.recordEmitted(201)
            #expect(first.propose(maxCount: 31)?.matchEnd == 3)
            #expect(first.propose(maxCount: 5)?.drafts == [202, 203, 204, 205, 206])

            // A first token that isn't the section mark is unaffected by the skip.
            var plain = PromptLookupMatcher(sourceTokens: seq(100, 10), skipFirstTokenId: section)
            plain.recordEmitted(100)
            #expect(plain.propose(maxCount: 31)?.matchEnd == 1)
        }

        @Test func longerNGramsWinOverShorterOnes() {
            // [1 2 3] is followed by 900… early on, and [0 1 2 3] by 700… later.
            let source: [Int32] = [1, 2, 3] + seq(900, 8) + [0, 1, 2, 3] + seq(700, 8)
            var fourGram = PromptLookupMatcher(sourceTokens: source)
            for token in [0, 1, 2, 3] as [Int32] { fourGram.recordEmitted(token) }
            #expect(fourGram.propose(maxCount: 31) == PromptLookupProposal(drafts: seq(700, 8), matchEnd: 15))

            // With only [1 2 3] in the history the 3-gram is the best there is: the first match
            // at or after the cursor.
            var threeGram = PromptLookupMatcher(sourceTokens: source)
            for token in [55, 1, 2, 3] as [Int32] { threeGram.recordEmitted(token) }
            #expect(threeGram.propose(maxCount: 31)?.matchEnd == 3)
            #expect(threeGram.propose(maxCount: 31)?.drafts.first == 900)

            // A 4-gram that matches at the very end (< 2 tokens after it) gives way to a 3-gram with room.
            let tail: [Int32] = [1, 2, 3] + seq(900, 8) + [0, 1, 2, 3, 700]
            var fallback = PromptLookupMatcher(sourceTokens: tail)
            for token in [0, 1, 2, 3] as [Int32] { fallback.recordEmitted(token) }
            // 4-gram at index 15 only has 1 token after it (< 2), so the 3-gram at index 3 wins.
            #expect(fallback.propose(maxCount: 4)?.matchEnd == 3)
            #expect(fallback.propose(maxCount: 5)?.matchEnd == 3)
        }

        @Test func twoGramsOnlyCountAfterAStrongRound() {
            let source = seq(100, 40)
            // Cold: a 2-gram is not enough.
            var cold = PromptLookupMatcher(sourceTokens: source)
            for token in [9, 9, 110, 111] as [Int32] { cold.recordEmitted(token) }
            #expect(cold.propose(maxCount: 31) == nil)

            // After a round that accepted six or more, it is.
            let warm = afterStrongRound(source, cursor: 12, history: [9, 9, 110, 111])
            #expect(warm.lookupLastAccepted == 6 && warm.lookupMissStreak == 0 && warm.lookupCursor == 12)
            #expect(warm.propose(maxCount: 31) == PromptLookupProposal(drafts: seq(112, 28), matchEnd: 12))

            // A miss since then turns 2-grams off again.
            var missed = warm
            missed.recordVerifyResult(accepted: 0, drafted: 5, matchEnd: 12)
            #expect(missed.lookupMissStreak == 1)
            _ = missed.consumeCooldownIfNeeded()
            _ = missed.consumeCooldownIfNeeded()
            #expect(missed.propose(maxCount: 31) == nil)
        }

        @Test func searchOrderIsAheadOfTheCursorThenJustBehindThenAnywhere() {
            // The 3-gram [1 2 3] appears three times: at 3 (→ 500…), 40 (→ 600…) and 80 (→ 700…).
            var source = [Int32](repeating: 0, count: 100)
            for i in 0 ..< 100 { source[i] = 1000 + Int32(i) }
            for (start, next) in [(0, 500), (37, 600), (77, 700)] as [(Int, Int32)] {
                source.replaceSubrange(start ..< start + 3, with: [1, 2, 3])
                source.replaceSubrange(start + 3 ..< start + 9, with: (0 ..< 6).map { next + Int32($0) })
            }
            func proposal(cursor: Int) -> PromptLookupProposal? {
                var matcher = PromptLookupMatcher(sourceTokens: source)
                for token in [9, 1, 2, 3] as [Int32] { matcher.recordEmitted(token) }
                // accepted 3 of 3: moves the cursor without a cooldown, and leaves 2-grams off.
                matcher.recordVerifyResult(accepted: 3, drafted: 3, matchEnd: cursor - 4)
                #expect(matcher.lookupCursor == cursor)
                return matcher.propose(maxCount: 6)
            }
            // Cursor before the middle one: the first match at or ahead of the cursor wins.
            #expect(proposal(cursor: 30)?.matchEnd == 40)
            #expect(proposal(cursor: 40)?.matchEnd == 40)
            // Just past the middle one, nothing ahead within 64: the one just behind (within 8).
            #expect(proposal(cursor: 41)?.matchEnd == 80)   // 80 is ahead and within 64
            #expect(proposal(cursor: 85)?.matchEnd == 80)   // nothing ahead; 80 is within 8 behind
            // Far from all of them locally: the whole draft is searched, first match first.
            #expect(proposal(cursor: 95)?.matchEnd == 3)
            // Ahead beats behind even when behind is closer.
            #expect(proposal(cursor: 44)?.matchEnd == 80)
        }

        @Test func theForwardWindowIsSixtyFourTokensAndTheBackwardOneEight() {
            // One 3-gram [1 2 3] just behind the cursor, another some way ahead.
            func matchEnd(ahead: Int, behind: Int, gram: [Int32] = [1, 2, 3]) -> Int? {
                let cursor = 100
                var source: [Int32] = (0 ..< 300).map { 1000 + Int32($0) }
                // A match "at" p means the n-gram ends at p - 1 and the proposal starts at p.
                source.replaceSubrange(cursor + ahead - gram.count ..< cursor + ahead, with: gram)
                source.replaceSubrange(cursor - behind - gram.count ..< cursor - behind, with: gram)
                var matcher = PromptLookupMatcher(sourceTokens: source)
                for token in [9] + gram { matcher.recordEmitted(token) }
                if gram.count == 2 {
                    matcher.recordVerifyResult(accepted: 6, drafted: 6, matchEnd: cursor - 7)
                } else {
                    matcher.recordVerifyResult(accepted: 3, drafted: 3, matchEnd: cursor - 4)
                }
                #expect(matcher.lookupCursor == cursor)
                return matcher.propose(maxCount: 8)?.matchEnd
            }
            // Ahead wins while it starts fewer than 64 tokens past the cursor.
            #expect(matchEnd(ahead: 0, behind: 5) == 100)
            #expect(matchEnd(ahead: 63, behind: 5) == 163)
            // At 64 it is out of the window, and the one just behind is taken.
            #expect(matchEnd(ahead: 64, behind: 5) == 95)
            // Behind counts up to eight tokens back; past that, a 3-gram falls to forward-first
            // global search (`[localHi, srcCount)` before wrapping to `[n, localLo)`).
            #expect(matchEnd(ahead: 64, behind: 8) == 92)
            #expect(matchEnd(ahead: 64, behind: 9) == 164)
            // 2-grams have no whole-draft search, so the windows are all there is.
            #expect(matchEnd(ahead: 63, behind: 50, gram: [1, 2]) == 163)
            #expect(matchEnd(ahead: 64, behind: 50, gram: [1, 2]) == nil)
            #expect(matchEnd(ahead: 64, behind: 8, gram: [1, 2]) == 92)
            #expect(matchEnd(ahead: 64, behind: 9, gram: [1, 2]) == nil)
        }

        @Test func oneTokenContinuationLooksTwoBackAndThreeAhead() {
            // After a strong round, the last token alone is matched near the cursor: a proposal
            // starting from two before the cursor up to three past it.
            func matchEnd(offset: Int) -> Int? {
                let cursor = 50
                var source: [Int32] = (0 ..< 120).map { 1000 + Int32($0) }
                source[cursor + offset - 1] = 7
                var matcher = PromptLookupMatcher(sourceTokens: source)
                for token in [3, 4, 5, 7] as [Int32] { matcher.recordEmitted(token) }
                matcher.recordVerifyResult(accepted: 6, drafted: 6, matchEnd: cursor - 7)
                return matcher.propose(maxCount: 8)?.matchEnd
            }
            #expect(matchEnd(offset: -3) == nil)
            #expect(matchEnd(offset: -2) == 48)
            #expect(matchEnd(offset: 0) == 50)
            #expect(matchEnd(offset: 3) == 53)
            #expect(matchEnd(offset: 4) == nil)
        }

        @Test func twoGramsAreNeverSearchedAcrossTheWholeDraft() {
            // The 2-gram [1 2] sits at the very start; the cursor is far away.
            let source: [Int32] = [1, 2] + seq(500, 10) + seq(1000, 100)
            let far = afterStrongRound(source, cursor: 90, history: [8, 9, 1, 2])
            #expect(far.propose(maxCount: 31) == nil)
            // Within eight tokens behind the cursor it is found.
            let near = afterStrongRound(source, cursor: 9, history: [8, 9, 1, 2])
            #expect(near.propose(maxCount: 31)?.matchEnd == 2)
            // A 3-gram at the same distance is found anywhere.
            let source3: [Int32] = [1, 2, 3] + seq(500, 10) + seq(1000, 100)
            let far3 = afterStrongRound(source3, cursor: 90, history: [9, 1, 2, 3])
            #expect(far3.propose(maxCount: 31)?.matchEnd == 3)
        }

        @Test func oneTokenFixResumesFromTheCursorOnTheNextRound() throws {
            // The model copied tokens 1…9 of the draft, then wrote its own word where the draft
            // has a typo.
            let source = seq(100, 30)
            var matcher = PromptLookupMatcher(sourceTokens: source)
            matcher.recordEmitted(100)
            let first = try #require(matcher.propose(maxCount: 31))
            #expect(first.matchEnd == 1)
            for token in seq(101, 8) + [999] { matcher.recordEmitted(token) }   // 8 accepted, then the fix
            matcher.recordVerifyResult(accepted: 8, drafted: first.drafts.count, matchEnd: first.matchEnd)
            #expect(matcher.lookupCursor == 10)
            #expect(matcher.lookupCooldown == 0)
            #expect(matcher.consumeCooldownIfNeeded() == false)
            // The fix isn't in the draft, so nothing matches yet.
            #expect(matcher.propose(maxCount: 31) == nil)

            // One plain step writes the draft's next word; a single token at the cursor is enough
            // to pick the draft up again.
            matcher.recordSingleStep()
            matcher.recordEmitted(110)
            #expect(matcher.lookupCursor == 11)
            #expect(matcher.propose(maxCount: 31) == PromptLookupProposal(drafts: seq(111, 19), matchEnd: 11))

            // Only near the cursor: the same token far from it is not picked up.
            var elsewhere = matcher
            elsewhere.recordEmitted(125)
            #expect(elsewhere.propose(maxCount: 31) == nil)
            // And only after a strong round.
            var weak = PromptLookupMatcher(sourceTokens: source)
            for token in [7, 8, 999, 110] as [Int32] { weak.recordEmitted(token) }
            weak.recordVerifyResult(accepted: 5, drafted: 5, matchEnd: 5)
            #expect(weak.propose(maxCount: 31) == nil)
        }

        @Test func aPoorRoundCostsTwoPlainSteps() {
            var matcher = PromptLookupMatcher(sourceTokens: seq(100, 30))
            #expect(matcher.consumeCooldownIfNeeded() == false)
            matcher.recordVerifyResult(accepted: 2, drafted: 10, matchEnd: 1)
            #expect(matcher.lookupCooldown == 2)
            #expect(matcher.consumeCooldownIfNeeded() == true)
            #expect(matcher.consumeCooldownIfNeeded() == true)
            #expect(matcher.consumeCooldownIfNeeded() == false)
            #expect(matcher.lookupCooldown == 0)

            // Three accepted is good enough.
            matcher.recordVerifyResult(accepted: 3, drafted: 10, matchEnd: 1)
            #expect(matcher.lookupCooldown == 0)
            // A short tail accepted whole is not a poor round.
            matcher.recordVerifyResult(accepted: 2, drafted: 2, matchEnd: 1)
            #expect(matcher.lookupCooldown == 0)
            // None accepted: cooldown, and the miss streak grows; plain steps wear it down.
            matcher.recordVerifyResult(accepted: 0, drafted: 4, matchEnd: 1)
            matcher.recordVerifyResult(accepted: 0, drafted: 4, matchEnd: 1)
            #expect(matcher.lookupCooldown == 2 && matcher.lookupMissStreak == 2 && matcher.lookupLastAccepted == 0)
            matcher.recordSingleStep()
            #expect(matcher.lookupMissStreak == 1)
            matcher.recordSingleStep()
            matcher.recordSingleStep()
            #expect(matcher.lookupMissStreak == 0)
            // An accept clears the streak and moves the cursor past the accepted span.
            matcher.recordVerifyResult(accepted: 0, drafted: 4, matchEnd: 1)
            matcher.recordVerifyResult(accepted: 4, drafted: 9, matchEnd: 12)
            #expect(matcher.lookupMissStreak == 0 && matcher.lookupCursor == 17 && matcher.lookupLastAccepted == 4)
        }

        @Test func plainStepsMoveTheCursorButNeverPastTheDraft() {
            var matcher = PromptLookupMatcher(sourceTokens: seq(100, 3))
            for expected in [1, 2, 3, 3, 3] {
                matcher.recordSingleStep()
                #expect(matcher.lookupCursor == expected)
            }
        }

        @Test func aMatchNeedsFiveTokensAfterItOrToReachTheEndOfTheDraft() {
            let source = seq(100, 20)
            func proposal(history: [Int32], maxCount: Int) -> PromptLookupProposal? {
                var matcher = PromptLookupMatcher(sourceTokens: source)
                for token in history { matcher.recordEmitted(token) }
                return matcher.propose(maxCount: maxCount)
            }
            // Plenty left: `minAvail` scales with `min(5, maxCount)` (matching MLX AIMD), so
            // maxCount 4/5 propose 4/5 tokens while maxCount < 2 returns nil.
            #expect(proposal(history: [100, 101, 102], maxCount: 5)?.drafts == seq(103, 5))
            #expect(proposal(history: [100, 101, 102], maxCount: 4)?.drafts == seq(103, 4))
            #expect(proposal(history: [100, 101, 102], maxCount: 1) == nil)
            // Four left, and they run to the end of the draft: taken.
            #expect(proposal(history: [113, 114, 115], maxCount: 31) == PromptLookupProposal(drafts: seq(116, 4), matchEnd: 16))
            // Two left at the end: taken. One left: not worth it.
            #expect(proposal(history: [115, 116, 117], maxCount: 31)?.drafts == [118, 119])
            #expect(proposal(history: [116, 117, 118], maxCount: 31) == nil)
            // Short AIMD probe `maxCount = 3` proposes 3 tokens when 4 remain.
            #expect(proposal(history: [113, 114, 115], maxCount: 3)?.drafts == seq(116, 3))
            // Nothing after the last token.
            #expect(proposal(history: [117, 118, 119], maxCount: 31) == nil)
        }

        @Test func historyKeepsOnlyTheLastFourTokens() {
            var matcher = PromptLookupMatcher(sourceTokens: seq(100, 10))
            for token in seq(1, 9) { matcher.recordEmitted(token) }
            #expect(matcher.emittedHistory == [6, 7, 8, 9])
            #expect(matcher.emittedHistoryCount == 9)
        }

        @Test func degenerateInputsProposeNothingAndNeverTrap() {
            for source in [[], [5], [5, 5]] as [[Int32]] {
                var matcher = PromptLookupMatcher(sourceTokens: source, maxDraft: -3)
                #expect(matcher.maxDraft == 0)
                matcher.recordEmitted(5)
                #expect(matcher.propose(maxCount: 31) == nil)
                matcher.recordSingleStep()
                matcher.recordEmitted(5)
                matcher.recordVerifyResult(accepted: 9, drafted: 9, matchEnd: 40)
                #expect(matcher.propose(maxCount: 31) == nil)
                #expect(matcher.propose(maxCount: -1) == nil)
            }
            // A cursor far past the end of the draft is harmless.
            var runaway = PromptLookupMatcher(sourceTokens: seq(100, 12))
            for token in [100, 101, 102] as [Int32] { runaway.recordEmitted(token) }
            runaway.recordVerifyResult(accepted: 9, drafted: 9, matchEnd: 500)
            #expect(runaway.lookupCursor == 510)
            #expect(runaway.propose(maxCount: 31)?.matchEnd == 3)
        }

        @Test func lookupSourceStopsAtTheFirstControlOrEndToken() {
            let isSpecial: (Int32) -> Bool = { $0 < 10 }
            #expect(PromptLookupMatcher.sanitizeLookupSource([100, 101, 102], isControlOrEOG: isSpecial) == [100, 101, 102])
            #expect(PromptLookupMatcher.sanitizeLookupSource([100, 101, 4, 102, 103], isControlOrEOG: isSpecial) == [100, 101])
            #expect(PromptLookupMatcher.sanitizeLookupSource([4, 100], isControlOrEOG: isSpecial) == [])
            #expect(PromptLookupMatcher.sanitizeLookupSource([], isControlOrEOG: isSpecial) == [])
        }

        /// Runs both matchers through the same answer, round by round, the way the MLX iterator
        /// drives its own. Returns how many rounds proposed something, or a description of the
        /// first difference.
        private func compare(
            source: [Int32], model: [Int32], maxDraft: Int, maxTokens: Int, skip: Int32?
        ) -> (proposals: Int, difference: String?) {
            var mine = PromptLookupMatcher(sourceTokens: source, maxDraft: maxDraft, skipFirstTokenId: skip)
            var reference = MLXReferenceLookup(
                promptLookupTokens: source.map(Int.init), promptLookupMaxDraft: maxDraft,
                skipFirstTokenId: skip.map(Int.init))
            var proposals = 0
            var emitted = 0

            func stateDifference(_ round: Int) -> String? {
                if mine.emittedHistory.map(Int.init) != reference.emittedHistory
                    || mine.emittedHistoryCount != reference.emittedHistoryCount
                    || mine.lookupCursor != reference.lookupCursor
                    || mine.lookupMissStreak != reference.lookupMissStreak
                    || mine.lookupCooldown != reference.lookupCooldown
                    || mine.lookupLastAccepted != reference.lookupLastAccepted
                {
                    return "state differs after round \(round)"
                }
                return nil
            }
            /// The model's token at a position; past its end it writes the end token.
            func modelToken(_ index: Int) -> Int32 { index < model.count ? model[index] : -1 }
            func record(_ token: Int32) {
                mine.recordEmitted(token)
                reference.recordEmitted(Int(token))
                emitted += 1
            }
            func singleStep() {
                record(modelToken(emitted))
                mine.recordSingleStep()
                reference.afterSingleTokenStep()
            }

            record(modelToken(0))
            var round = 0
            while emitted < maxTokens, emitted <= model.count, modelToken(emitted - 1) != -1 {
                round += 1
                let maxRemainingDraft = maxTokens - emitted - 1
                if maxRemainingDraft < 2 {
                    singleStep()
                } else {
                    let referenceCooling = reference.lookupCooldown > 0
                    if referenceCooling { reference.lookupCooldown -= 1 }
                    if mine.consumeCooldownIfNeeded() != referenceCooling { return (proposals, "cooldown differs in round \(round)") }
                    if referenceCooling {
                        singleStep()
                    } else {
                        let maxCount = min(maxDraft, maxRemainingDraft)
                        let expected = reference.proposeFromPrompt(maxCount: maxCount)
                        let actual = mine.propose(maxCount: maxCount)
                        if actual?.drafts.map(Int.init) != expected?.drafts || actual?.matchEnd != expected?.matchEnd {
                            return (proposals, "round \(round): proposed \(String(describing: actual)), MLX \(String(describing: expected))")
                        }
                        if let expected {
                            proposals += 1
                            var accepted = 0
                            var mismatched = false
                            for i in 0 ..< expected.drafts.count {
                                let target = modelToken(emitted)
                                record(target)
                                if Int(target) != expected.drafts[i] {
                                    mismatched = true
                                    break
                                }
                                accepted += 1
                            }
                            if !mismatched { record(modelToken(emitted)) }
                            mine.recordVerifyResult(accepted: accepted, drafted: expected.drafts.count, matchEnd: expected.matchEnd)
                            reference.afterRound(accepted: accepted, numDraft: expected.drafts.count, matchEnd: expected.matchEnd)
                        } else {
                            singleStep()
                        }
                    }
                }
                if let difference = stateDifference(round) { return (proposals, difference) }
            }
            return (proposals, nil)
        }

        /// The port against the MLX code it was ported from, over thousands of made-up fixes.
        @Test func proposesExactlyWhatTheMLXIteratorDoes() async {
            var rng = Phase3RNG(seed: 31)
            var totalProposals = 0
            var cases = 0
            for iteration in 0 ..< 4000 {
                if iteration % 100 == 0 { await Task.yield() }
                let vocabulary = rng.pick([3, 6, 20, 200])
                let length = rng.pick([0, 1, 2, 3, 5, 12, 24, 25, 26, 40, 40, 90, 90, 160, 160])
                var source: [Int32] = (0 ..< length).map { _ in Int32(10 + rng.int(vocabulary)) }
                // Repeat a phrase now and then, as real drafts do.
                if length > 12, rng.bool() {
                    let from = rng.int(length - 6)
                    let to = rng.int(length - 6)
                    source.replaceSubrange(to ..< to + 5, with: source[from ..< from + 5])
                }
                // The answer: the draft with edits, or sometimes something unrelated.
                var model: [Int32] = []
                if rng.int(10) == 0 {
                    model = (0 ..< rng.int(60)).map { _ in Int32(10 + rng.int(vocabulary)) }
                } else {
                    let editRate = rng.pick([0, 2, 5, 15, 40])
                    var i = rng.int(4) == 0 ? rng.int(max(1, min(8, length))) : 0
                    while i < source.count {
                        let roll = rng.int(100)
                        if roll < editRate {
                            switch rng.int(4) {
                            case 0: model.append(Int32(5000 + rng.int(4)))           // replace
                            case 1: break                                             // drop
                            case 2:                                                   // insert
                                model.append(Int32(5000 + rng.int(4)))
                                model.append(source[i])
                            default:                                                  // repeat
                                model.append(source[i])
                                model.append(source[i])
                            }
                        } else {
                            model.append(source[i])
                        }
                        i += 1
                    }
                }
                if model.isEmpty { model = [Int32(10 + rng.int(vocabulary))] }
                let skip: Int32? = rng.int(4) == 0 ? model[0] : (rng.int(4) == 0 ? source.first : nil)
                let maxDraft = rng.pick([2, 3, 4, 8, 31])
                let maxTokens = rng.pick([1, 2, 3, 4, 6, 20, 64, 400, 400, 400, 400])
                let result = compare(source: source, model: model, maxDraft: maxDraft, maxTokens: maxTokens, skip: skip)
                #expect(result.difference == nil, "source \(source) model \(model) maxDraft \(maxDraft) maxTokens \(maxTokens) skip \(String(describing: skip))")
                if result.difference != nil { return }
                totalProposals += result.proposals
                cases += 1
            }
            #expect(cases == 4000)
            // The comparison is only worth something if rounds really proposed.
            #expect(totalProposals > 4000)
        }
    }

    // MARK: Prefix planning, saved-state files, the in-memory cache

    @Suite struct PrefixAndSnapshots {
        private func tokenizer(_ toy: ToyTokenizer, bos: Bool = false) -> (String) -> [Int32] {
            { toy.tokenize($0, addBOS: bos) }
        }

        @Test func fixPlanEndsRightAfterTheOpeningMessageTag() throws {
            let toy = ToyTokenizer()
            let turns = Prompts.fixTurns(for: "i has a apple")
            let plan = try #require(LlamaPrefixPlanner.plan(turns: turns, family: .qwen35, tokenize: tokenizer(toy)))

            let head = toy.tokenize("<|im_start|>system\n\(Prompts.fixSystem)<|im_end|>\n<|im_start|>user\n<message>\n", addBOS: false)
            #expect(plan.prefixTokens == head)
            #expect(plan.prefixTokens.count >= LlamaPrefixPlanner.minimumPrefixLength)
            let tail = toy.tokenize("\n</message><|im_end|>\n<|im_start|>assistant\n<think>\n\n</think>\n\n", addBOS: false)
            #expect(plan.suffixCount == tail.count)
            #expect(plan.prefixSHA256 == LlamaPrefixPlanner.tokensSHA256(head))
            #expect(plan.prefixSHA256.count == 32)

            // The draft slice is the draft's own tokens, from the prompt as tokenized.
            let full = toy.tokenize(LlamaChatTemplate.render(turns, family: .qwen35), addBOS: false)
            #expect(plan.extractDraftTokens(from: full) == toy.ids(["i", "has", "a", "apple"]))
            #expect(full == head + toy.ids(["i", "has", "a", "apple"]) + tail)

            // The stand-in words never reach the plan.
            #expect(!plan.prefixTokens.contains(toy.id("alpha")))
            #expect(!plan.prefixTokens.contains(toy.id("omega")))
        }

        @Test func markedAndUnmarkedFixShareOnePlan() throws {
            let toy = ToyTokenizer()
            let chunks = FixChunker.split("First sentence here. Second sentence here.")
            #expect(chunks.count >= 2)
            let unmarked = Prompts.fixTurns(for: "First sentence here. Second sentence here.", editFix: true)
            let marked = Prompts.fixTurns(for: "ignored", editFix: true, markedChunks: chunks)
            let prewarm = Prompts.fixTurns(for: "x", editFix: true)
            let planA = try #require(LlamaPrefixPlanner.plan(turns: unmarked, family: .qwen35, tokenize: tokenizer(toy)))
            let planB = try #require(LlamaPrefixPlanner.plan(turns: marked, family: .qwen35, tokenize: tokenizer(toy)))
            let planC = try #require(LlamaPrefixPlanner.plan(turns: prewarm, family: .qwen35, tokenize: tokenizer(toy)))
            #expect(planA == planB)
            #expect(planA == planC)

            // The marked draft slice carries the section marks, so "§k" lines can be matched.
            let full = toy.tokenize(LlamaChatTemplate.render(marked, family: .qwen35), addBOS: false)
            let draft = try #require(planB.extractDraftTokens(from: full))
            #expect(draft.first == toy.id("§"))
            #expect(draft.filter { $0 == toy.id("§") }.count == chunks.count)
        }

        @Test func tonePlanEndsAtTheStartOfTheUsersTurn() throws {
            let toy = ToyTokenizer()
            let mode = Mode(id: "friendly", label: "Friendly", instruction: "Warm and relaxed.")
            let turns = Prompts.toneTurns(for: "send me the report", mode: mode)
            for family in LlamaModelFamily.allCases {
                let bos = family == .gemma4
                let plan = try #require(LlamaPrefixPlanner.plan(turns: turns, family: family, tokenize: tokenizer(toy, bos: bos)))
                let system = Prompts.toneSystem(mode)
                let headText = family == .qwen35
                    ? "<|im_start|>system\n\(system)<|im_end|>\n<|im_start|>user\n"
                    : "<|turn>system\n\(system)<turn|>\n<|turn>user\n"
                #expect(plan.prefixTokens == toy.tokenize(headText, addBOS: bos))
                if bos { #expect(plan.prefixTokens.first == ToyTokenizer.bos) }
                let full = toy.tokenize(LlamaChatTemplate.render(turns, family: family), addBOS: bos)
                #expect(plan.extractDraftTokens(from: full) == toy.ids(["send", "me", "the", "report"]))
            }
        }

        @Test func theUsersWordsNeverChangeThePlan() throws {
            let toy = ToyTokenizer()
            let first = try #require(LlamaPrefixPlanner.plan(
                turns: Prompts.fixTurns(for: "one draft"), family: .gemma4, tokenize: tokenizer(toy, bos: true)))
            let second = try #require(LlamaPrefixPlanner.plan(
                turns: Prompts.fixTurns(for: "something else entirely, with alpha and omega in it"),
                family: .gemma4, tokenize: tokenizer(toy, bos: true)))
            #expect(first == second)
        }

        @Test func noPlanWithoutAFixedPartWorthSaving() {
            let toy = ToyTokenizer()
            // Too few shared tokens.
            #expect(LlamaPrefixPlanner.plan(
                turns: [PromptTurn(.system, "Hi"), PromptTurn(.user, "hello")], family: .qwen35,
                tokenize: tokenizer(toy)) == nil)
            // One turn only, or a last turn that isn't the user's.
            #expect(LlamaPrefixPlanner.plan(turns: [PromptTurn(.user, "hello")], family: .qwen35, tokenize: tokenizer(toy)) == nil)
            #expect(LlamaPrefixPlanner.plan(turns: [], family: .qwen35, tokenize: tokenizer(toy)) == nil)
            #expect(LlamaPrefixPlanner.plan(
                turns: [PromptTurn(.system, Prompts.fixSystem), PromptTurn(.assistant, "hello")], family: .qwen35,
                tokenize: tokenizer(toy)) == nil)
            // Exactly at the limit: 15 shared tokens is no plan, 16 is.
            for shared in [15, 16] {
                let head = (0 ..< Int32(shared)).map { 100 + $0 }
                var call = 0
                let plan = LlamaPrefixPlanner.plan(turns: Prompts.fixTurns(for: "x"), family: .qwen35) { _ in
                    call += 1
                    return head + [call == 1 ? 900 : 901, 77]
                }
                #expect((plan != nil) == (shared == 16))
                if let plan {
                    #expect(plan.prefixTokens == head)
                    #expect(plan.suffixCount == 1)
                }
            }
        }

        @Test func suffixNeverOverlapsThePrefixAndOddTokenizersNeverTrap() {
            let head = (0 ..< Int32(20)).map { 100 + $0 }
            func plan(_ a: [Int32], _ b: [Int32]) -> LlamaPrefixPlan? {
                var call = 0
                return LlamaPrefixPlanner.plan(turns: Prompts.fixTurns(for: "x"), family: .qwen35) { _ in
                    call += 1
                    return call == 1 ? a : b
                }
            }
            // One render is a prefix of the other: no room for a suffix.
            #expect(plan(head + [5], head + [5, 5])?.suffixCount == 0)
            #expect(plan(head + [5], head + [5, 5])?.prefixTokens == head + [5])
            // Identical renders: everything is prefix.
            #expect(plan(head, head)?.suffixCount == 0)
            // The suffix leaves at least one token for the user's words.
            #expect(plan(head + [9, 9, 9], head + [8, 9, 9])?.suffixCount == 2)
            #expect(plan(head + [9, 7], head + [8, 7])?.suffixCount == 1)
            #expect(plan(head + [9], head + [8])?.suffixCount == 0)
            // Even when the shorter render is nothing but prefix and suffix.
            #expect(plan(head + [7, 5], head + [5])?.suffixCount == 0)
            #expect(plan(head + [7, 5, 6], head + [5, 6])?.suffixCount == 1)
            #expect(plan([], []) == nil)
        }

        @Test func planRethrowsATokenizerError() {
            struct Boom: Error {}
            #expect(throws: Boom.self) {
                _ = try LlamaPrefixPlanner.plan(turns: Prompts.fixTurns(for: "x"), family: .qwen35) { _ in throw Boom() }
            }
        }

        @Test func draftSliceIsNilWhenTheTokenizerMergesAcrossTheBoundary() throws {
            let toy = ToyTokenizer()
            toy.fuseAfterNewline = ["zzfoo"]
            let turns = Prompts.fixTurns(for: "zzfoo bar baz")
            let plan = try #require(LlamaPrefixPlanner.plan(turns: turns, family: .qwen35, tokenize: tokenizer(toy)))
            let full = toy.tokenize(LlamaChatTemplate.render(turns, family: .qwen35), addBOS: false)
            // The newline that ends the prefix fused with the draft's first word.
            #expect(full.contains(toy.id("\nzzfoo")))
            #expect(!full.starts(with: plan.prefixTokens))
            #expect(plan.extractDraftTokens(from: full) == nil)
        }

        @Test func draftSliceChecksBothEnds() {
            let plan = LlamaPrefixPlan(prefixTokens: [1, 2, 3], suffixCount: 2)
            #expect(plan.extractDraftTokens(from: [1, 2, 3, 10, 11, 8, 9]) == [10, 11])
            #expect(plan.extractDraftTokens(from: [1, 2, 3, 8, 9]) == [])
            #expect(plan.extractDraftTokens(from: [1, 2, 3, 8]) == nil)
            #expect(plan.extractDraftTokens(from: [1, 2]) == nil)
            #expect(plan.extractDraftTokens(from: [1, 2, 4, 10, 11, 8, 9]) == nil)
            #expect(plan.extractDraftTokens(from: []) == nil)
            #expect(LlamaPrefixPlan(prefixTokens: [1], suffixCount: -5).suffixCount == 0)
        }

        @Test func tokenFingerprintIsLittleEndianAndOrderSensitive() {
            #expect(LlamaPrefixPlanner.tokensSHA256([]) == IrisSHA256.hash([UInt8]()))
            #expect(LlamaPrefixPlanner.tokensSHA256([1, 0x0102_0304, -1])
                == IrisSHA256.hash([1, 0, 0, 0, 4, 3, 2, 1, 0xFF, 0xFF, 0xFF, 0xFF] as [UInt8]))
            #expect(LlamaPrefixPlanner.tokensSHA256([1, 2]) != LlamaPrefixPlanner.tokensSHA256([2, 1]))
            #expect(LlamaPrefixPlanner.tokensSHA256([1, 2]) != LlamaPrefixPlanner.tokensSHA256([1, 2, 0]))
        }

        // MARK: IRS1

        private var metadata: LlamaSnapshotMetadata {
            LlamaSnapshotMetadata(
                abiVersion: 1, llamaCommit: "cd959bae99ff4bed22bef2604f45241c09bbb8c8",
                modelSHA256: String(repeating: "ab", count: 32), nCtx: 6144, kvType: 1, nRsSeq: 0, swaFull: false,
                nSeqMax: 1, prefixTokenCount: 215, prefixTokensSHA256: LlamaPrefixPlanner.tokensSHA256([3, 1, 4, 1, 5]))
        }

        private func blob(_ count: Int, seed: UInt64 = 5) -> Data {
            var rng = Phase3RNG(seed: seed)
            return Data((0 ..< count).map { _ in UInt8(rng.int(256)) })
        }

        @Test func envelopeRoundTrips() async {
            for size in [0, 1, 63, 64, 65, 4096, 100_000] {
                await Task.yield()
                let state = blob(size)
                let file = LlamaSnapshotEnvelope.encode(metadata: metadata, blob: state)
                #expect(Array(file.prefix(4)) == bytes("IRS1"))
                #expect(LlamaSnapshotEnvelope.decode(file, expected: metadata) == state)
                // Read from the middle of a larger buffer, where indices don't start at 0.
                let padded = Data([1, 2, 3, 4, 5]) + file
                let slice = padded[5...]
                #expect(slice.startIndex == 5)
                let decoded = LlamaSnapshotEnvelope.decode(slice, expected: metadata)
                #expect(decoded == state)
                #expect(decoded?.startIndex == 0)
                let zeroCopy = LlamaSnapshotEnvelope.decodeSlice(slice, expected: metadata)
                #expect(zeroCopy == state)
                #expect((zeroCopy?.startIndex ?? 0) > 5)
            }
        }

        @Test func envelopeBuildsFromThePlans() {
            let context = LlamaContextPlan.make(budget: .forMachine(memoryGB: 8, lightMode: true), family: .qwen35)
            let prefix = LlamaPrefixPlan(prefixTokens: [3, 1, 4, 1, 5], suffixCount: 2)
            let built = LlamaSnapshotMetadata(abiVersion: 1, llamaCommit: "cd959bae", modelSHA256: "aa", context: context, prefix: prefix)
            #expect(built == LlamaSnapshotMetadata(
                abiVersion: 1, llamaCommit: "cd959bae", modelSHA256: "aa", nCtx: 6144, kvType: 1, nRsSeq: 0,
                swaFull: false, nSeqMax: 1, prefixTokenCount: 5, prefixTokensSHA256: prefix.prefixSHA256))
        }

        @Test func envelopeRejectsEveryMismatchedField() {
            let state = blob(300)
            let file = LlamaSnapshotEnvelope.encode(metadata: metadata, blob: state)
            let changes: [(String, (inout LlamaSnapshotMetadata) -> Void)] = [
                ("abi", { $0.abiVersion = 2 }),
                ("commit", { $0.llamaCommit = "0000000000000000000000000000000000000000" }),
                ("commit length", { $0.llamaCommit = "cd959bae" }),
                ("model", { $0.modelSHA256 = String(repeating: "ac", count: 32) }),
                ("nCtx", { $0.nCtx = 4096 }),
                ("kvType", { $0.kvType = 0 }),
                ("nRsSeq", { $0.nRsSeq = 8 }),
                ("swaFull", { $0.swaFull = true }),
                ("nSeqMax", { $0.nSeqMax = 2 }),
                ("prefix count", { $0.prefixTokenCount = 216 }),
                ("prefix hash", { $0.prefixTokensSHA256 = LlamaPrefixPlanner.tokensSHA256([3, 1, 4, 1, 6]) }),
                ("short prefix hash", { $0.prefixTokensSHA256 = [1, 2, 3] }),
                ("empty prefix hash", { $0.prefixTokensSHA256 = [] }),
            ]
            for (name, change) in changes {
                var other = metadata
                change(&other)
                #expect(LlamaSnapshotEnvelope.decode(file, expected: other) == nil, "\(name) as expected")
                // And the other way round: a file written for the other setup.
                let otherFile = LlamaSnapshotEnvelope.encode(metadata: other, blob: state)
                #expect(LlamaSnapshotEnvelope.decode(otherFile, expected: metadata) == nil, "\(name) as written")
            }
            // Fields can't trade places: a commit that borrows the model's first byte.
            var shifted = metadata
            shifted.llamaCommit += "a"
            shifted.modelSHA256 = String(metadata.modelSHA256.dropFirst())
            #expect(LlamaSnapshotEnvelope.decode(file, expected: shifted) == nil)
        }

        /// Qwen on the processor files a prompt once, under the session it started with, so a long
        /// draft or a machine short of memory finds it. A graphics card and Gemma keep today's key.
        @Test func onlyQwenOnTheProcessorIsFiledOnceForEverySession() {
            let sessions = [(2048, 4), (4096, 2), (6144, 2), (6144, 0), (2048, 0)]
            let qwen = LlamaSnapshotFiling(family: .qwen35, usingGPU: false, startingNCtx: 2048, startingSlots: 4)
            #expect(qwen.anySession)
            for (nCtx, slots) in sessions {
                // What today's version wrote at the start: read here, and written so it reads it back.
                #expect(qwen.nCtx(active: nCtx) == 2048)
                #expect(qwen.nSeqMax(activeSlots: slots) == 5)
            }
            for (family, gpu) in [(LlamaModelFamily.gemma4, false), (.gemma4, true), (.qwen35, true)] {
                let own = LlamaSnapshotFiling(family: family, usingGPU: gpu, startingNCtx: 2048, startingSlots: 4)
                #expect(!own.anySession)
                for (nCtx, slots) in sessions {
                    #expect(own.nCtx(active: nCtx) == UInt32(nCtx))
                    #expect(own.nSeqMax(activeSlots: slots) == UInt32(1 + slots))
                }
            }
        }

        @Test func anySlotCountLetsNothingElseThrough() async {
            let state = blob(40)
            var other = metadata
            other.nSeqMax = 7
            let file = LlamaSnapshotEnvelope.encode(metadata: other, blob: state)
            #expect(LlamaSnapshotEnvelope.decodeSlice(file, expected: metadata) == nil)
            #expect(LlamaSnapshotEnvelope.decodeSlice(file, expected: metadata, anySlotCount: true) == state)
            #expect(LlamaSnapshotEnvelope.decodeSlice(Data([1, 2, 3]) + file, expected: metadata, anySlotCount: true) == nil)
            #expect(LlamaSnapshotEnvelope.decodeSlice((Data([1, 2, 3]) + file)[3...], expected: metadata, anySlotCount: true) == state)
            // Every other bit still counts: only the four bytes that hold the slot count may differ.
            var survivors = Set<Int>()
            for index in 0 ..< file.count {
                if index % 16 == 0 { await Task.yield() }
                for bit in 0 ..< 8 {
                    var damaged = file
                    damaged[index] ^= UInt8(1 << bit)
                    if LlamaSnapshotEnvelope.decodeSlice(damaged, expected: metadata, anySlotCount: true) != nil { survivors.insert(index) }
                }
            }
            let differing = zip(file, LlamaSnapshotEnvelope.encode(metadata: metadata, blob: state)).enumerated()
                .filter { $0.element.0 != $0.element.1 }.map(\.offset)
            #expect(survivors.count == 4)
            #expect(survivors.isSuperset(of: differing))
            for length in 0 ..< file.count {
                #expect(LlamaSnapshotEnvelope.decodeSlice(file.prefix(length), expected: metadata, anySlotCount: true) == nil)
            }
        }

        @Test func envelopeRejectsEveryFlippedBit() async {
            let state = blob(40)
            let file = LlamaSnapshotEnvelope.encode(metadata: metadata, blob: state)
            var survivors = 0
            for index in 0 ..< file.count {
                if index % 16 == 0 { await Task.yield() }
                for bit in 0 ..< 8 {
                    var damaged = file
                    damaged[index] ^= UInt8(1 << bit)
                    if LlamaSnapshotEnvelope.decode(damaged, expected: metadata) != nil { survivors += 1 }
                }
            }
            #expect(survivors == 0)
            var magic = file
            magic.replaceSubrange(0 ..< 4, with: bytes("IRS2"))
            #expect(LlamaSnapshotEnvelope.decode(magic, expected: metadata) == nil)
        }

        @Test func envelopeRejectsTruncationPaddingAndRubbish() async {
            let state = blob(50)
            let file = LlamaSnapshotEnvelope.encode(metadata: metadata, blob: state)
            for length in 0 ..< file.count {
                if length % 32 == 0 { await Task.yield() }
                #expect(LlamaSnapshotEnvelope.decode(file.prefix(length), expected: metadata) == nil)
            }
            #expect(LlamaSnapshotEnvelope.decode(file + Data([0]), expected: metadata) == nil)
            #expect(LlamaSnapshotEnvelope.decode(Data(), expected: metadata) == nil)
            #expect(LlamaSnapshotEnvelope.decode(state, expected: metadata) == nil)

            var rng = Phase3RNG(seed: 41)
            for iteration in 0 ..< 500 {
                if iteration % 50 == 0 { await Task.yield() }
                var rubbish = Data((0 ..< rng.int(400)).map { _ in UInt8(rng.int(256)) })
                // Half of them start like a real file, with a wild length field.
                if rng.bool() {
                    let keep = min(rubbish.count, rng.int(file.count))
                    rubbish.replaceSubrange(0 ..< keep, with: file.prefix(keep))
                }
                #expect(LlamaSnapshotEnvelope.decode(rubbish, expected: metadata) == nil)
            }
            // A length field claiming far more than is there.
            var huge = file
            let lengthOffset = file.count - state.count - 32 - 8
            huge.replaceSubrange(lengthOffset ..< lengthOffset + 8, with: [UInt8](repeating: 0xFF, count: 8))
            #expect(LlamaSnapshotEnvelope.decode(huge, expected: metadata) == nil)
        }

        // MARK: LRU

        @Test func cacheEvictsLeastRecentlyUsedFirst() {
            var cache = SnapshotLRUCache<String>(maxBytes: 100)
            #expect(cache.count == 0 && cache.totalBytes == 0)
            #expect(cache.put("a", blob(40)) == true)
            #expect(cache.put("b", blob(40)) == true)
            #expect(cache.totalBytes == 80 && cache.keysByRecency == ["a", "b"])
            // "c" doesn't fit beside both: the oldest goes.
            #expect(cache.put("c", blob(40)) == true)
            #expect(cache.keysByRecency == ["b", "c"])
            #expect(cache.totalBytes == 80 && cache.count == 2)
            #expect(cache.get("a") == nil)
            // A big one pushes out as many as it needs.
            #expect(cache.put("d", blob(90)) == true)
            #expect(cache.keysByRecency == ["d"])
            #expect(cache.totalBytes == 90)
            // Exactly full is allowed.
            #expect(cache.put("e", blob(10)) == true)
            #expect(cache.totalBytes == 100 && cache.keysByRecency == ["d", "e"])
        }

        @Test func aHitMakesAStateTheMostRecentlyUsed() {
            var cache = SnapshotLRUCache<String>(maxBytes: 100)
            let a = blob(40, seed: 1)
            cache.put("a", a)
            cache.put("b", blob(40, seed: 2))
            #expect(cache.get("a") == a)
            #expect(cache.keysByRecency == ["b", "a"])
            cache.put("c", blob(40, seed: 3))
            // "b" went, not "a".
            #expect(cache.keysByRecency == ["a", "c"])
            #expect(cache.get("b") == nil)
            // A miss changes nothing.
            #expect(cache.get("zzz") == nil)
            #expect(cache.keysByRecency == ["a", "c"])
        }

        @Test func anOversizedStateIsRefusedWithoutDroppingAnything() {
            var cache = SnapshotLRUCache<String>(maxBytes: 100)
            let a = blob(40, seed: 1)
            let b = blob(50, seed: 2)
            cache.put("a", a)
            cache.put("b", b)
            #expect(cache.put("huge", blob(101)) == false)
            #expect(cache.keysByRecency == ["a", "b"])
            #expect(cache.totalBytes == 90)
            #expect(cache.get("huge") == nil)
            // Also when the key is already there: the old state stays.
            #expect(cache.put("a", blob(500)) == false)
            #expect(cache.get("a") == a)
            #expect(cache.totalBytes == 90)

            var none = SnapshotLRUCache<Int>(maxBytes: 0)
            #expect(none.put(1, blob(1)) == false)
            #expect(none.put(2, Data()) == true)
            #expect(none.count == 1 && none.totalBytes == 0)
            #expect(SnapshotLRUCache<Int>(maxBytes: -5).maxBytes == 0)
        }

        @Test func replacingRemovingAndClearingKeepTheByteCountRight() {
            var cache = SnapshotLRUCache<String>(maxBytes: 100)
            cache.put("a", blob(40))
            cache.put("b", blob(30))
            // A new state under an old key replaces it and becomes the newest.
            let replacement = blob(60, seed: 9)
            #expect(cache.put("a", replacement) == true)
            #expect(cache.totalBytes == 90)
            #expect(cache.keysByRecency == ["b", "a"])
            #expect(cache.get("a") == replacement)
            #expect(cache.remove("b")?.count == 30)
            #expect(cache.remove("b") == nil)
            #expect(cache.totalBytes == 60 && cache.count == 1)
            cache.clear()
            #expect(cache.totalBytes == 0 && cache.count == 0 && cache.keysByRecency.isEmpty)
            #expect(cache.get("a") == nil)
        }

        @Test func cacheNeverExceedsItsCapWhateverTheOrderOfCalls() {
            var rng = Phase3RNG(seed: 51)
            var cache = SnapshotLRUCache<Int>(maxBytes: 1000)
            var sizes: [Int: Int] = [:]
            for _ in 0 ..< 3000 {
                let key = rng.int(12)
                switch rng.int(4) {
                case 0:
                    let had = cache.get(key) != nil
                    #expect(had == (sizes[key] != nil))
                case 1:
                    cache.remove(key)
                    sizes[key] = nil
                default:
                    let size = rng.int(1300)
                    let stored = cache.put(key, Data(count: size))
                    #expect(stored == (size <= 1000))
                    if stored { sizes[key] = size }
                }
                sizes = sizes.filter { cache.keysByRecency.contains($0.key) }
                #expect(cache.totalBytes <= 1000)
                #expect(cache.totalBytes == sizes.values.reduce(0, +))
                #expect(cache.count == sizes.count)
                #expect(Set(cache.keysByRecency).count == cache.count)
            }
        }
    }

    // MARK: Context plan

    @Suite struct ContextPlan {
        @Test func qwenAndGemmaUseUniversalQ8KVAcrossAllTiers() {
            let tinyBytes: Int64 = 900_000_000
            let bestBytes: Int64 = 5_000_000_000

            // 4 GB: the leanest setup.
            let four = LlamaContextPlan.make(budget: .forMachine(memoryGB: 4, lightMode: false), family: .qwen35)
            #expect(four.kvType == .q8_0 && !four.repack && four.snapshotRamBytes == 64 * 1024 * 1024)

            // 8 GB in light mode.
            let light = LlamaContextPlan.make(budget: .forMachine(memoryGB: 8, lightMode: true, modelBytes: bestBytes), family: .qwen35)
            #expect(light.kvType == .q8_0 && !light.repack && light.snapshotRamBytes == 64 * 1024 * 1024)
            let lightCompact = LlamaContextPlan.make(budget: .forMachine(memoryGB: 8, lightMode: true, modelBytes: tinyBytes), family: .qwen35)
            #expect(lightCompact.kvType == .q8_0 && lightCompact.snapshotRamBytes == 128 * 1024 * 1024)

            // 8 GB, light mode off.
            let eight = LlamaContextPlan.make(budget: .forMachine(memoryGB: 8, lightMode: false), family: .qwen35)
            #expect(eight.kvType == .q8_0 && eight.snapshotRamBytes == 128 * 1024 * 1024)

            // 12 GB and up: still universal Q8_0 KV (with Flash Attention enabled) for 2x bandwidth + VRAM savings.
            for memory in [12, 16, 32, 64] {
                for family in LlamaModelFamily.allCases {
                    let plan = LlamaContextPlan.make(budget: .forMachine(memoryGB: memory, lightMode: false), family: family)
                    #expect(plan.kvType == .q8_0)
                    #expect(plan.snapshotRamBytes == 512 * 1024 * 1024)
                }
            }
            #expect(LlamaContextPlan.make(budget: .forMachine(memoryGB: 16, lightMode: true), family: .qwen35).kvType == .q8_0)
        }

        @Test func repackFollowsTheBudget() {
            let tinyBytes: Int64 = 900_000_000
            // Tiny on x86 above 4 GB repacks, even in light mode.
            let tiny = LlamaContextPlan.make(
                budget: .forMachine(memoryGB: 8, lightMode: true, modelBytes: tinyBytes, allowLightRepack: true, isARM64: false),
                family: .qwen35)
            #expect(tiny.repack && tiny.kvType == .q8_0)
            // The same on ARM64 does not.
            let arm = LlamaContextPlan.make(
                budget: .forMachine(memoryGB: 8, lightMode: true, modelBytes: tinyBytes, allowLightRepack: true, isARM64: true),
                family: .qwen35)
            #expect(!arm.repack)
            // Never on 4 GB.
            #expect(!LlamaContextPlan.make(
                budget: .forMachine(memoryGB: 4, lightMode: false, modelBytes: tinyBytes, allowLightRepack: true), family: .qwen35).repack)
            // 16 GB x86 repacks every model; 10 GB only the ones that opt in.
            #expect(LlamaContextPlan.make(budget: .forMachine(memoryGB: 16, lightMode: false), family: .gemma4).repack)
            #expect(!LlamaContextPlan.make(budget: .forMachine(memoryGB: 10, lightMode: false), family: .gemma4).repack)
            #expect(LlamaContextPlan.make(
                budget: .forMachine(memoryGB: 10, lightMode: false, allowLightRepack: true), family: .qwen35).repack)
            #expect(!LlamaContextPlan.make(budget: .forMachine(memoryGB: 16, lightMode: false, isARM64: true), family: .gemma4).repack)
        }

        @Test func everyTierKeepsTheFixedShapeAndUniversalQ8KV() {
            for memory in [2, 4, 6, 8, 10, 12, 16, 24, 32, 64, 128] {
                for lightMode in [false, true] {
                    for modelBytes in [nil, 900_000_000, 5_000_000_000] as [Int64?] {
                        for repackOptIn in [false, true] {
                            for arm in [false, true] {
                                let budget = LlamaBudget.forMachine(
                                    memoryGB: memory, lightMode: lightMode, modelBytes: modelBytes,
                                    allowLightRepack: repackOptIn, isARM64: arm)
                                for family in LlamaModelFamily.allCases {
                                    for pld in [true, false] {
                                        let plan = LlamaContextPlan.make(budget: budget, family: family, pldEnabled: pld)
                                        #expect(plan.nCtx == 6144)
                                        #expect(plan.initialNCtx == 2048)
                                        #expect(plan.nCtx == budget.contextPerSlot)
                                        // Gemma 4 decodes 128 tokens a chunk on CPU for better SIMD occupancy.
                                        #expect(plan.nUBatch == (family == .gemma4 ? 128 : 256))
                                        #expect(plan.nUBatch >= plan.nRsSeq + 2)
                                        #expect(plan.maxDraftCap == 31)
                                        #expect(plan.nOutputsMax == 32)
                                        #expect(plan.nOutputsMax <= plan.nUBatch)
                                        #expect(plan.nSeqMax == 1)
                                        #expect(!plan.swaFull)
                                        #expect(plan.nRsSeq == 0)
                                        #expect(plan.repack == !budget.noRepack)
                                        #expect(plan.snapshotRamBytes == budget.cacheRamMB * 1024 * 1024)
                                        #expect(plan.pldEnabled == pld)
                                        #expect(plan.kvType == .q8_0)
                                        switch family {
                                        case .gemma4:
                                            #expect(plan.rollback == .attention)
                                        case .qwen35:
                                            #expect(plan.rollback == .checkpointReplay)
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            #expect(LlamaContextPlan.make(budget: .forMachine(memoryGB: 8, lightMode: true), family: .qwen35).pldEnabled)
            #expect(LlamaContextPlan.initialContextTokens(maxContext: 6144) == 2048)
            #expect(LlamaContextPlan.initialContextTokens(maxContext: 1024) == 1024)
            #expect(LlamaContextPlan.initialMaxDraft(usingGPU: true) == 16)
            #expect(LlamaContextPlan.initialMaxDraft(usingGPU: false) == 6)
            // A cache size no machine has can't overflow the byte count.
            let absurd = LlamaBudget(slots: 1, cacheRamMB: Int.max, noRepack: true)
            #expect(LlamaContextPlan.make(budget: absurd, family: .gemma4).snapshotRamBytes == Int.max)
        }

        @Test func rawValuesMatchTheShim() {
            #expect(LlamaKVType.f16.rawValue == 0 && LlamaKVType.q8_0.rawValue == 1)
            #expect(LlamaRollbackMode.attention.rawValue == 0 && LlamaRollbackMode.checkpointReplay.rawValue == 1)
            #expect(LlamaRollbackMode.recurrentSnapshot.rawValue == 2 && LlamaRollbackMode.none.rawValue == 3)
        }

        @Test func adaptiveMaxDraftScalesWithTheSpeedRatio() {
            // 294 tok/s prefill against 46 tok/s decode: half the ratio is 3, raised to the floor of 4.
            #expect(LlamaContextPlan.adaptiveMaxDraft(prefillTokPerSec: 294, decodeTokPerSec: 46) == 4)
            #expect(LlamaContextPlan.adaptiveMaxDraft(prefillTokPerSec: 1000, decodeTokPerSec: 50) == 10)
            #expect(LlamaContextPlan.adaptiveMaxDraft(prefillTokPerSec: 1000, decodeTokPerSec: 50, alpha: 1) == 20)
            // Rounded down, never to nearest.
            #expect(LlamaContextPlan.adaptiveMaxDraft(prefillTokPerSec: 1049, decodeTokPerSec: 50) == 10)
            #expect(LlamaContextPlan.adaptiveMaxDraft(prefillTokPerSec: 1099, decodeTokPerSec: 50) == 10)
            #expect(LlamaContextPlan.adaptiveMaxDraft(prefillTokPerSec: 1100, decodeTokPerSec: 50) == 11)
            #expect(LlamaContextPlan.adaptiveMaxDraft(prefillTokPerSec: 10_000, decodeTokPerSec: 10) == 31)
            #expect(LlamaContextPlan.adaptiveMaxDraft(prefillTokPerSec: 1e300, decodeTokPerSec: 1e-300) == 31)
            #expect(LlamaContextPlan.adaptiveMaxDraft(prefillTokPerSec: 1, decodeTokPerSec: 1000) == 4)
            #expect(LlamaContextPlan.adaptiveMaxDraft(prefillTokPerSec: 1000, decodeTokPerSec: 50, minDraft: 12, maxDraft: 16) == 12)
            #expect(LlamaContextPlan.adaptiveMaxDraft(prefillTokPerSec: 1000, decodeTokPerSec: 50, minDraft: 2, maxDraft: 8) == 8)
            // A floor above the cap can't raise the cap.
            #expect(LlamaContextPlan.adaptiveMaxDraft(prefillTokPerSec: 1, decodeTokPerSec: 1000, minDraft: 40, maxDraft: 31) == 31)

            // GPU ridge-point curve (`usingGPU: true`): 16...31 across realistic Vulkan speed ratios.
            #expect(LlamaContextPlan.adaptiveMaxDraft(prefillTokPerSec: 400, decodeTokPerSec: 100, usingGPU: true) == 16)
            #expect(LlamaContextPlan.adaptiveMaxDraft(prefillTokPerSec: 800, decodeTokPerSec: 100, usingGPU: true) == 20)
            #expect(LlamaContextPlan.adaptiveMaxDraft(prefillTokPerSec: 1600, decodeTokPerSec: 100, usingGPU: true) == 28)
            #expect(LlamaContextPlan.adaptiveMaxDraft(prefillTokPerSec: 2500, decodeTokPerSec: 100, usingGPU: true) == 31)
            #expect(LlamaContextPlan.adaptiveMaxDraft(prefillTokPerSec: 200, decodeTokPerSec: 100, usingGPU: true) == 8)
            #expect(LlamaContextPlan.adaptiveMaxDraft(prefillTokPerSec: 50, decodeTokPerSec: 100, usingGPU: true) == 4)
        }

        @Test func adaptiveMaxDraftFallsBackToTheCapWithoutAMeasurement() {
            let unusable: [(Double, Double)] = [
                (0, 46), (294, 0), (0, 0), (-1, 46), (294, -1), (.nan, 46), (294, .nan),
                (.infinity, 46), (294, .infinity), (-.infinity, 46),
            ]
            for (prefill, decode) in unusable {
                #expect(LlamaContextPlan.adaptiveMaxDraft(prefillTokPerSec: prefill, decodeTokPerSec: decode) == 31)
                #expect(LlamaContextPlan.adaptiveMaxDraft(prefillTokPerSec: prefill, decodeTokPerSec: decode, maxDraft: 12) == 12)
            }
            #expect(LlamaContextPlan.adaptiveMaxDraft(prefillTokPerSec: 294, decodeTokPerSec: 46, alpha: .nan) == 31)

            // Always within the bounds, and never lower for a faster prefill.
            var rng = Phase3RNG(seed: 61)
            for _ in 0 ..< 2000 {
                let decode = Double(1 + rng.int(500))
                let slow = Double(1 + rng.int(5000))
                let fast = slow + Double(rng.int(5000))
                let a = LlamaContextPlan.adaptiveMaxDraft(prefillTokPerSec: slow, decodeTokPerSec: decode)
                let b = LlamaContextPlan.adaptiveMaxDraft(prefillTokPerSec: fast, decodeTokPerSec: decode)
                #expect((4 ... 31).contains(a) && (4 ... 31).contains(b))
                #expect(a <= b)
            }
        }

        private func normalized(_ biases: [(Int, Float)], vocabSize: Int = 1000) -> [String] {
            LlamaContextPlan.normalizeLogitBiases(biases, vocabSize: vocabSize).map { "\($0.0):\($0.1)" }
        }

        @Test func logitBiasesAreSortedMergedAndCleaned() {
            #expect(normalized([]) == [])
            #expect(normalized([(7, -2.5), (3, 1)]) == ["3:1.0", "7:-2.5"])
            // Duplicates add up.
            #expect(normalized([(5, -1), (9, 4), (5, -2), (5, 0.5)]) == ["5:-2.5", "9:4.0"])
            // A sum of zero drops the token.
            #expect(normalized([(5, 1.5), (6, 2), (5, -1.5)]) == ["6:2.0"])
            // Zero, infinite and not-a-number biases are dropped before summing.
            #expect(normalized([(1, 0), (2, .infinity), (3, -.infinity), (4, .nan), (2, 1)]) == ["2:1.0"])
            // A sum that overflows is dropped.
            #expect(normalized([(8, .greatestFiniteMagnitude), (8, .greatestFiniteMagnitude), (9, 1)]) == ["9:1.0"])
            // Tokens outside the vocabulary are dropped.
            #expect(normalized([(-1, 5), (1000, 5), (999, 5), (0, 5), (Int.max, 5), (Int.min, 5)]) == ["0:5.0", "999:5.0"])
            #expect(normalized([(5, 1)], vocabSize: 0) == [])
            #expect(normalized([(5, 1)], vocabSize: -4) == [])
            // A vocabulary size past Int32 can't produce a token past Int32.
            #expect(normalized([(Int(Int32.max), 1), (Int(Int32.max) - 1, 2)], vocabSize: Int.max) == ["2147483646:2.0"])
            // The Hybrid Edit-only Fix biases come through whole.
            let edit = EditFixConfig.qwen35Fast.logitBiases(marked: false, suppressCheck: true, suppressSection: true)
            let cleaned = LlamaContextPlan.normalizeLogitBiases(edit, vocabSize: 300_000)
            #expect(cleaned.map { $0.0 } == Set(edit.map { Int32($0.0) }).sorted())
            #expect(cleaned.allSatisfy { $0.1 < 0 })
        }

        @Test func logitBiasNormalizingIsStableUnderReordering() {
            var rng = Phase3RNG(seed: 62)
            for _ in 0 ..< 500 {
                // Halves and quarters add exactly, whatever the order.
                let biases: [(Int, Float)] = (0 ..< rng.int(20)).map { _ in (rng.int(12) - 2, Float(rng.int(17) - 8) / 4) }
                let once = normalized(biases, vocabSize: 8)
                var shuffled = biases
                for i in shuffled.indices { shuffled.swapAt(i, rng.int(shuffled.count)) }
                #expect(normalized(shuffled, vocabSize: 8) == once)
                let again = LlamaContextPlan.normalizeLogitBiases(biases, vocabSize: 8)
                // Already clean: a second pass changes nothing.
                #expect(normalized(again.map { (Int($0.0), $0.1) }, vocabSize: 8) == once)
                #expect(again.map { $0.0 } == again.map { $0.0 }.sorted())
                #expect(Set(again.map { $0.0 }).count == again.count)
                #expect(again.allSatisfy { $0.0 >= 0 && $0.0 < 8 && $0.1 != 0 && $0.1.isFinite })
            }
        }
    }

    // MARK: Generation driver

    @Suite struct GenerationDriver {
        // MARK: Reading the prompt

        @Test func plainGenerationStreamsTheAnswerAndStopsAtTheEndToken() throws {
            let scenario = try FixScenario(draft: "i has a apple")
            let answer = scenario.tokenizer.ids(["I", "have", "an", "apple"])
            let session = scenario.session(answer: answer)
            let outcome = try generate(session, scenario.request(pld: false), plan: nil)

            #expect(outcome.text == "I have an apple ")
            #expect(!outcome.text.contains("<|im_end|>"))
            #expect(!outcome.truncated)
            #expect(outcome.stats.promptTokens == scenario.fullTokens.count)
            #expect(outcome.stats.emittedTokens == 4)
            #expect(outcome.stats.prefixTokens == 0 && !outcome.stats.snapshotHit && !outcome.stats.snapshotCaptured)
            #expect(outcome.captured.isEmpty)
            // The prompt is tokenized once, special tokens on.
            #expect(session.tokenizeFlags.count == 1)
            #expect(session.tokenizeFlags[0].addSpecial && session.tokenizeFlags[0].parseSpecial)
            #expect(session.calls == [
                .setSampling, .clear, .prefill(scenario.fullTokens, sampleNext: true),
                .step(answer[0]), .step(answer[1]), .step(answer[2]), .step(answer[3]),
            ])
            #expect(session.violations.isEmpty)
        }

        @Test func anAnswerThatIsOnlyTheEndTokenSendsNothing() throws {
            let scenario = try FixScenario(draft: "fine as it is")
            let session = scenario.session(answer: [])
            let outcome = try generate(session, scenario.request(), plan: scenario.plan)
            #expect(outcome.events.isEmpty)
            #expect(outcome.stats.emittedTokens == 0)
            #expect(session.decodeCalls == 0)
        }

        /// Miss, hit and a damaged saved state all read the prompt in the same two parts.
        @Test func promptIsReadInTheSameTwoPartsWithOrWithoutASavedState() throws {
            let scenario = try FixScenario(draft: FixScenario.words(12))
            let answer = scenario.tokenizer.ids(["w1", "w2", "changed", "w4"])
            let prefix = scenario.plan.prefixTokens
            let rest = Array(scenario.fullTokens[prefix.count...])
            #expect(prefix + rest == scenario.fullTokens)
            #expect(scenario.plan.extractDraftTokens(from: scenario.fullTokens) == scenario.draft)

            // Miss: the prefix is read, saved, and then the rest.
            let miss = scenario.session(answer: answer)
            let missed = try generate(miss, scenario.request(pld: false), plan: scenario.plan)
            #expect(Array(miss.calls.prefix(5)) == [
                .setSampling, .clear, .prefill(prefix, sampleNext: false), .snapshot, .prefill(rest, sampleNext: true),
            ])
            #expect(missed.stats.snapshotCaptured && !missed.stats.snapshotHit)
            #expect(missed.stats.prefixTokens == prefix.count)
            #expect(missed.captured.count == 1)
            #expect(ScriptedTokenSession.decode(missed.captured[0]) == prefix)

            // Hit: the saved state stands in for the first part.
            let hit = scenario.session(answer: answer)
            let hitOutcome = try generate(hit, scenario.request(pld: false), plan: scenario.plan, snapshot: missed.captured[0])
            #expect(Array(hit.calls.prefix(3)) == [.setSampling, .restore(nPast: prefix.count), .prefill(rest, sampleNext: true)])
            #expect(hitOutcome.stats.snapshotHit && !hitOutcome.stats.snapshotCaptured)
            #expect(hitOutcome.captured.isEmpty)
            #expect(hit.snapshotLogs.isEmpty)

            // A damaged saved state: cleared, read again, and a fresh state handed back.
            let corrupt = scenario.session(answer: answer)
            let healed = try generate(corrupt, scenario.request(pld: false), plan: scenario.plan, snapshot: Data([1, 2, 3]))
            #expect(Array(corrupt.calls.prefix(6)) == [
                .setSampling, .restore(nPast: prefix.count), .clear, .prefill(prefix, sampleNext: false), .snapshot,
                .prefill(rest, sampleNext: true),
            ])
            #expect(!healed.stats.snapshotHit && healed.stats.snapshotCaptured)
            #expect(healed.captured == missed.captured)

            // A saved state for a different prefix length is treated the same way.
            let wrongLength = scenario.session(answer: answer)
            let other = try generate(
                wrongLength, scenario.request(pld: false), plan: scenario.plan,
                snapshot: ScriptedTokenSession.encode(Array(prefix.dropLast())))
            #expect(!other.stats.snapshotHit && other.stats.snapshotCaptured)

            // The same parts, the same sequence in the session, the same answer.
            for (session, outcome) in [(miss, missed), (hit, hitOutcome), (corrupt, healed), (wrongLength, other)] {
                #expect(session.prefills.last == .prefill(rest, sampleNext: true))
                #expect(session.prefills.allSatisfy { $0 == .prefill(prefix, sampleNext: false) || $0 == .prefill(rest, sampleNext: true) })
                #expect(outcome.text == missed.text)
                #expect(outcome.events == missed.events)
                #expect(outcome.stats.prefixTokens == prefix.count)
                #expect(Array(session.seen.prefix(scenario.fullTokens.count)) == scenario.fullTokens)
                #expect(session.violations.isEmpty)
            }
            #expect(missed.text == scenario.text(answer))
        }

        @Test func noCallbackMeansNoStateIsTaken() throws {
            let scenario = try FixScenario(draft: FixScenario.words(6))
            let session = scenario.session(answer: scenario.draft)
            let outcome = try generate(session, scenario.request(pld: false), plan: scenario.plan, capture: false)
            #expect(session.snapshotLogs.isEmpty)
            #expect(!outcome.stats.snapshotCaptured)
            #expect(outcome.stats.prefixTokens == scenario.plan.prefixTokens.count)
            #expect(outcome.text == scenario.text(scenario.draft))
        }

        @Test func aFailedSaveDoesNotFailTheAnswerUnlessItBrokeTheSession() throws {
            let scenario = try FixScenario(draft: FixScenario.words(6))
            let harmless = scenario.session(answer: scenario.draft)
            harmless.fault = .snapshotFails(dirty: false)
            let outcome = try generate(harmless, scenario.request(pld: false), plan: scenario.plan)
            #expect(outcome.text == scenario.text(scenario.draft))
            #expect(!outcome.stats.snapshotCaptured && outcome.captured.isEmpty)

            let broken = scenario.session(answer: scenario.draft)
            broken.fault = .snapshotFails(dirty: true)
            #expect(throws: LlamaSessionError.stateError) {
                _ = try generate(broken, scenario.request(pld: false), plan: scenario.plan)
            }
            #expect(broken.prefills.count == 1)
        }

        @Test func aBoundaryMergeFallsBackToReadingThePromptWhole() throws {
            let scenario = try FixScenario(draft: "zzfoo bar baz qux")
            // The plan was made before this draft's first word was known to fuse with the newline.
            scenario.tokenizer.fuseAfterNewline = ["zzfoo"]
            let session = scenario.session(answer: scenario.tokenizer.ids(["zzfoo", "bar"]))
            let outcome = try generate(session, scenario.request(), plan: scenario.plan, snapshot: ScriptedTokenSession.encode(scenario.plan.prefixTokens))
            let full = scenario.tokenizer.tokenize(LlamaChatTemplate.render(scenario.turns, family: .qwen35), addBOS: false)
            #expect(!full.starts(with: scenario.plan.prefixTokens))
            #expect(Array(session.calls.prefix(3)) == [.setSampling, .clear, .prefill(full, sampleNext: true)])
            #expect(session.snapshotLogs.isEmpty && outcome.captured.isEmpty)
            #expect(outcome.stats.prefixTokens == 0 && !outcome.stats.snapshotHit && !outcome.stats.snapshotCaptured)
            #expect(outcome.stats.pldPassthroughReason == "no_prefix")
            #expect(session.verifies.isEmpty)
            #expect(outcome.text == "zzfoo bar ")
        }

        @Test func aPlanAsLongAsThePromptIsNotUsed() throws {
            let scenario = try FixScenario(draft: "a b c")
            let whole = LlamaPrefixPlan(prefixTokens: scenario.fullTokens, suffixCount: 0)
            let session = scenario.session(answer: scenario.tokenizer.ids(["a"]))
            let outcome = try generate(session, scenario.request(pld: false), plan: whole)
            #expect(Array(session.calls.prefix(3)) == [.setSampling, .clear, .prefill(scenario.fullTokens, sampleNext: true)])
            #expect(session.snapshotLogs.isEmpty)
            #expect(session.violations.isEmpty)
            #expect(outcome.text == "a ")
        }

        @Test func gemmaPromptsCarryOneBOSFromTheTokenizer() throws {
            let scenario = try FixScenario(draft: FixScenario.words(8), family: .gemma4)
            #expect(scenario.fullTokens.first == ToyTokenizer.bos)
            #expect(scenario.fullTokens.filter { $0 == ToyTokenizer.bos }.count == 1)
            #expect(scenario.plan.prefixTokens.first == ToyTokenizer.bos)
            let session = scenario.session(answer: scenario.draft)
            let outcome = try generate(session, scenario.request(), plan: scenario.plan)
            #expect(outcome.text == scenario.text(scenario.draft))
            #expect(session.sampling?.topK == 64)
            #expect(session.violations.isEmpty)
        }

        // MARK: Privacy

        /// A saved state may only ever hold the fixed prefix: never a token of anyone's draft.
        @Test func stateIsOnlyEverSavedWhenTheSessionHoldsExactlyThePrefix() async throws {
            var rng = Phase3RNG(seed: 71)
            var snapshotsSeen = 0
            for round in 0 ..< 300 {
                if round % 15 == 0 { await Task.yield() }
                let wordCount = 2 + rng.int(40)
                // Words no prompt contains, so a leaked draft token is recognisable.
                let draftWords = (0 ..< wordCount).map { _ in "secret\(rng.int(30))" }
                let scenario = try FixScenario(draft: draftWords.joined(separator: " "), family: rng.pick(LlamaModelFamily.allCases))
                let draftOnly = Set(scenario.draft)
                let prefix = scenario.plan.prefixTokens
                #expect(draftOnly.isDisjoint(with: prefix))

                var answer = scenario.draft
                for _ in 0 ..< rng.int(4) where !answer.isEmpty {
                    answer[rng.int(answer.count)] = scenario.tokenizer.id("fix\(rng.int(5))")
                }
                let session = scenario.session(answer: answer)
                session.supportsVerify = rng.int(5) != 0
                switch rng.int(9) {
                case 0: session.fault = .cancelDuringPrefill(rng.int(2))
                case 1: session.fault = .cancelAfterPrefill(rng.int(2))
                case 2: session.fault = .cancelDuringStep(rng.int(4))
                case 3: session.fault = .cancelDuringVerify(rng.int(2))
                case 4: session.fault = .verifyStateError(rng.int(2), dirty: rng.bool())
                default: break
                }
                let snapshot: Data? = switch rng.int(4) {
                case 0: ScriptedTokenSession.encode(prefix)
                case 1: Data([0xBA, 0xD0])
                default: nil
                }
                let request = scenario.request(
                    temperature: rng.int(4) == 0 ? 0.3 : 0, maxTokens: 1 + rng.int(60),
                    cacheKey: rng.int(4) == 0 ? "professional:9" : "fix-v2:9", pld: rng.int(4) != 0, maxDraft: 2 + rng.int(30))
                let outcome = try? generate(session, request, plan: scenario.plan, snapshot: snapshot)

                for log in session.snapshotLogs {
                    snapshotsSeen += 1
                    #expect(log == prefix, "round \(round)")
                    #expect(draftOnly.isDisjoint(with: log), "round \(round)")
                }
                for data in outcome?.captured ?? [] {
                    #expect(ScriptedTokenSession.decode(data) == prefix)
                }
                // A hit never takes a state at all.
                if outcome?.stats.snapshotHit == true { #expect(session.snapshotLogs.isEmpty) }
            }
            #expect(snapshotsSeen > 100)
        }

        @Test func prewarmSavesExactlyThePrefixAndRefusesAnythingElse() throws {
            let scenario = try FixScenario(draft: FixScenario.words(10))
            let prefix = scenario.plan.prefixTokens

            // Prewarm turns carry "x" for the user; the plan is the same one.
            let prewarmTurns = Prompts.fixTurns(for: "x")
            let session = scenario.session(answer: [])
            let data = try LlamaGenerationDriver.prewarmPrefix(session: session, turns: prewarmTurns, family: .qwen35, plan: scenario.plan)
            #expect(ScriptedTokenSession.decode(data) == prefix)
            #expect(session.calls == [.clear, .prefill(prefix, sampleNext: false), .snapshot])
            #expect(session.snapshotLogs == [prefix])
            #expect(!session.seen.contains(scenario.tokenizer.id("x")))

            // The state it made is a hit for the real request.
            let answer = scenario.tokenizer.ids(["w1", "w2", "new"])
            let real = scenario.session(answer: answer)
            let outcome = try generate(real, scenario.request(pld: false), plan: scenario.plan, snapshot: data)
            #expect(outcome.stats.snapshotHit)
            #expect(outcome.text == scenario.text(answer))

            // A plan whose prefix runs into the draft is refused before anything reaches the model.
            let leaky = LlamaPrefixPlan(prefixTokens: prefix + [scenario.draft[0]], suffixCount: scenario.plan.suffixCount)
            let guarded = scenario.session(answer: [])
            #expect(throws: LlamaSessionError.self) {
                _ = try LlamaGenerationDriver.prewarmPrefix(session: guarded, turns: scenario.turns, family: .qwen35, plan: leaky)
            }
            #expect(guarded.calls.isEmpty)
            // So is one for other instructions.
            let other = scenario.session(answer: [])
            let toneTurns = Prompts.toneTurns(for: "x", mode: Mode(id: "friendly", label: "Friendly", instruction: "Warm."))
            #expect(throws: LlamaSessionError.self) {
                _ = try LlamaGenerationDriver.prewarmPrefix(session: other, turns: toneTurns, family: .qwen35, plan: scenario.plan)
            }
            #expect(other.snapshotLogs.isEmpty)
        }

        @Test func prewarmCancelledTakesNoState() throws {
            let scenario = try FixScenario(draft: FixScenario.words(10))
            let before = scenario.session(answer: [])
            before.cancelNow()
            #expect(throws: LlamaSessionError.cancelled) {
                _ = try LlamaGenerationDriver.prewarmPrefix(session: before, turns: scenario.turns, family: .qwen35, plan: scenario.plan)
            }
            #expect(before.calls.isEmpty)

            for fault in [ScriptedTokenSession.Fault.cancelDuringPrefill(0), .cancelAfterPrefill(0)] {
                let session = scenario.session(answer: [])
                session.fault = fault
                #expect(throws: LlamaSessionError.cancelled) {
                    _ = try LlamaGenerationDriver.prewarmPrefix(session: session, turns: scenario.turns, family: .qwen35, plan: scenario.plan)
                }
                #expect(session.snapshotLogs.isEmpty)
            }
        }

        // MARK: Prompt lookup

        @Test func aCleanDraftIsVerifiedInOneRoundWithTheBonusToken() throws {
            let scenario = try FixScenario(draft: FixScenario.words(30))
            #expect(scenario.draft.count == 30)
            let session = scenario.session(answer: scenario.draft)
            let outcome = try generate(session, scenario.request(), plan: scenario.plan)

            #expect(outcome.text == scenario.text(scenario.draft))
            #expect(!outcome.truncated)
            // One verify of the 29 tokens after the first; its bonus row is the end token.
            #expect(session.verifies == [.verify(y: scenario.draft[0], drafts: Array(scenario.draft[1...]))])
            #expect(session.steps.isEmpty)
            #expect(outcome.stats.pldRounds == 1 && outcome.stats.pldDrafted == 29 && outcome.stats.pldAccepted == 29)
            #expect(outcome.stats.emittedTokens == 30)
            #expect(outcome.stats.pldPassthroughReason == nil)
            #expect(session.violations.isEmpty)
        }

        @Test func aFullAcceptEmitsTheBonusTokenAndCarriesOn() throws {
            let scenario = try FixScenario(draft: FixScenario.words(30))
            let extra = scenario.tokenizer.ids(["and", "thanks"])
            let answer = scenario.draft + extra
            let session = scenario.session(answer: answer)
            let outcome = try generate(session, scenario.request(), plan: scenario.plan)
            #expect(outcome.text == scenario.text(answer))
            // The bonus row ("and") is emitted from the verify; "thanks" needs a step, and the end one more.
            #expect(session.verifies.count == 1)
            #expect(session.steps == [.step(extra[0]), .step(extra[1])])
            #expect(outcome.stats.pldAccepted == 29 && outcome.stats.emittedTokens == 32)
            #expect(session.violations.isEmpty)
        }

        @Test func aRejectedGuessCostsOneTokenAndTwoPlainSteps() throws {
            let scenario = try FixScenario(draft: FixScenario.words(30))
            // Same first word, then a complete rewrite.
            let rewrite = scenario.tokenizer.ids((1 ... 8).map { "new\($0)" })
            let answer = [scenario.draft[0]] + rewrite
            let session = scenario.session(answer: answer)
            let outcome = try generate(session, scenario.request(), plan: scenario.plan)

            #expect(outcome.text == scenario.text(answer))
            #expect(outcome.stats.pldRounds == 1 && outcome.stats.pldAccepted == 0 && outcome.stats.pldDrafted == 29)
            // The verify's first row gives new1; nothing else of it is used.
            #expect(session.calls.contains(.verify(y: scenario.draft[0], drafts: Array(scenario.draft[1...]))))
            // Every later token is a plain step: two owed by the cooldown, the rest because
            // nothing in the draft matches a rewrite.
            #expect(session.steps == rewrite.map { .step($0) })
            #expect(!outcome.text.contains("-7"))
            #expect(session.violations.isEmpty)
        }

        @Test func aOneWordFixIsAcceptedUpToTheFixAndPickedUpAgainAfterIt() throws {
            let scenario = try FixScenario(draft: FixScenario.words(30))
            var answer = scenario.draft
            let fixed = scenario.tokenizer.id("corrected")
            answer[9] = fixed     // w10 → corrected
            let session = scenario.session(answer: answer)
            let outcome = try generate(session, scenario.request(), plan: scenario.plan)

            #expect(outcome.text == scenario.text(answer))
            // Round 1 drafts w2…w30: w2…w9 accepted, then the model's own word.
            // One plain step writes w11; one token at the cursor resumes with w12…w30.
            #expect(session.calls.suffix(3) == [
                .verify(y: scenario.draft[0], drafts: Array(scenario.draft[1...])),
                .step(fixed),
                .verify(y: scenario.draft[10], drafts: Array(scenario.draft[11...])),
            ])
            #expect(outcome.stats.pldRounds == 2)
            #expect(outcome.stats.pldDrafted == 29 + 19)
            #expect(outcome.stats.pldAccepted == 8 + 19)
            #expect(outcome.stats.emittedTokens == 30)
            #expect(session.violations.isEmpty)
        }

        @Test func theEndTokenInsideARoundStopsCleanly() throws {
            let scenario = try FixScenario(draft: FixScenario.words(30))
            // The model stops after five words; the draft goes on.
            let answer = Array(scenario.draft.prefix(5))
            let session = scenario.session(answer: answer)
            let outcome = try generate(session, scenario.request(), plan: scenario.plan)
            #expect(outcome.text == scenario.text(answer))
            #expect(outcome.events.allSatisfy { $0 != .truncated })
            #expect(!outcome.text.contains("im_end"))
            #expect(session.verifies.count == 1 && session.steps.isEmpty)
            #expect(outcome.stats.pldAccepted == 4 && outcome.stats.emittedTokens == 5)
            #expect(session.violations.isEmpty)
        }

        @Test func theTokenCapInsideARoundTruncates() throws {
            let scenario = try FixScenario(draft: FixScenario.words(30))
            let session = scenario.session(answer: scenario.draft)
            let outcome = try generate(session, scenario.request(maxTokens: 10), plan: scenario.plan)
            // One token is already out, so at most eight are drafted: eight accepted plus the bonus is ten.
            #expect(session.verifies == [.verify(y: scenario.draft[0], drafts: Array(scenario.draft[1 ... 8]))])
            #expect(session.steps.isEmpty)
            #expect(outcome.text == scenario.text(Array(scenario.draft.prefix(10))))
            #expect(outcome.events.last == .truncated)
            #expect(outcome.events.filter { $0 == .truncated }.count == 1)
            #expect(outcome.stats.emittedTokens == 10)
            #expect(session.violations.isEmpty)
        }

        @Test func tooLittleRoomLeftMeansPlainSteps() throws {
            let scenario = try FixScenario(draft: FixScenario.words(30))
            for maxTokens in 1 ... 3 {
                let session = scenario.session(answer: scenario.draft)
                let outcome = try generate(session, scenario.request(maxTokens: maxTokens), plan: scenario.plan)
                // With three or fewer tokens allowed there is never room for two draft tokens.
                #expect(session.verifies.isEmpty)
                #expect(session.steps.count == maxTokens - 1)
                #expect(outcome.stats.emittedTokens == maxTokens)
                #expect(outcome.events.last == .truncated)
                #expect(outcome.text == scenario.text(Array(scenario.draft.prefix(maxTokens))))
            }
            // A tight draft cap is honoured.
            let capped = scenario.session(answer: scenario.draft)
            _ = try generate(capped, scenario.request(maxDraft: 4), plan: scenario.plan)
            #expect(capped.verifies.allSatisfy { if case .verify(_, let drafts) = $0 { drafts.count <= 4 } else { false } })
            #expect(!capped.verifies.isEmpty)
            #expect(capped.violations.isEmpty)
            // A cap past what a session can verify is brought down to 31.
            let long = try FixScenario(draft: FixScenario.words(80))
            let wide = long.session(answer: long.draft)
            _ = try generate(wide, long.request(maxDraft: 500), plan: long.plan)
            #expect(wide.violations.isEmpty)
            #expect(wide.verifies.first == .verify(y: long.draft[0], drafts: Array(long.draft[1 ... 31])))
        }

        @Test func aSectionMarkFirstTakesPlainStepsUntilTheChunkIsKnown() throws {
            let text = "First sentence goes right here today. Second sentence comes after it now."
            let chunks = FixChunker.split(text)
            #expect(chunks.count == 2)
            let turns = Prompts.fixTurns(for: text, editFix: true, markedChunks: chunks)
            let scenario = try FixScenario(draft: text, turns: turns)
            let toy = scenario.tokenizer
            let section = toy.id("§")
            #expect(scenario.draft.first == section)

            // The model answers with chunk 2 only, one word changed.
            let secondStart = try #require(scenario.draft.lastIndex(of: section))
            var chunkTwo = Array(scenario.draft[secondStart...])
            chunkTwo[4] = toy.id("arrives")
            let session = scenario.session(answer: chunkTwo)
            let outcome = try generate(
                session, scenario.request(cacheKey: "fix-v2:77", sectionTokenId: Int(section)), plan: scenario.plan)

            #expect(outcome.text == scenario.text(chunkTwo))
            // § and the chunk number are plain steps; with "§ 2 Second" written, the rest of
            // chunk 2 is drafted. Chunk 1 is never guessed.
            let firstVerify = try #require(session.verifies.first)
            #expect(Array(session.calls.dropFirst(5).prefix(3)) == [.step(section), .step(chunkTwo[1]), firstVerify])
            if case .verify(let y, let drafts) = firstVerify {
                #expect(y == chunkTwo[2])
                #expect(drafts == Array(scenario.draft[(secondStart + 3)...]))
            }
            #expect(session.violations.isEmpty)

            // Without the section token, the first `§` is taken for the start of chunk 1.
            let eager = scenario.session(answer: chunkTwo)
            let eagerOutcome = try generate(eager, scenario.request(cacheKey: "fix-v2:77"), plan: scenario.plan)
            #expect(eager.verifies.first == .verify(y: section, drafts: Array(scenario.draft[1...].prefix(31))))
            #expect(eagerOutcome.text == outcome.text)
        }

        @Test func lookupOnlyRunsForTemperatureZeroFixes() throws {
            let scenario = try FixScenario(draft: FixScenario.words(30))
            let baseline = try generate(scenario.session(answer: scenario.draft), scenario.request(pld: false), plan: scenario.plan)

            let off: [(LlamaGenerationRequest, String)] = [
                (scenario.request(cacheKey: "plain:1f"), "not_fix"),
                (scenario.request(cacheKey: "translate:1f"), "not_fix"),
                (scenario.request(cacheKey: "custom-fix:1f"), "not_fix"),
                (scenario.request(cacheKey: nil), "not_fix"),
                (scenario.request(temperature: 0.3), "sampling"),
                (scenario.request(temperature: 0.6, cacheKey: "fix-v2:1f"), "sampling"),
                (scenario.request(pld: false), "disabled"),
                (scenario.request(maxDraft: 1), "max_draft"),
            ]
            for (request, reason) in off {
                let session = scenario.session(answer: scenario.draft)
                let outcome = try generate(session, request, plan: scenario.plan)
                #expect(session.verifies.isEmpty, "\(reason)")
                #expect(session.steps.count == 30)
                #expect(outcome.stats.pldPassthroughReason == reason)
                #expect(outcome.stats.pldRounds == 0)
                #expect(outcome.text == baseline.text)
            }
            for key in ["fix:1f", "fix-v2:1f"] {
                let session = scenario.session(answer: scenario.draft)
                let outcome = try generate(session, scenario.request(cacheKey: key), plan: scenario.plan)
                #expect(session.verifies.count == 1)
                #expect(outcome.stats.pldPassthroughReason == nil)
                #expect(outcome.text == baseline.text)
            }
            #expect(LlamaGenerationDriver.isFixCacheKey("fix:abc") && LlamaGenerationDriver.isFixCacheKey("fix-v2:abc"))
            #expect(!LlamaGenerationDriver.isFixCacheKey("fix") && !LlamaGenerationDriver.isFixCacheKey("fixer:1"))
            #expect(!LlamaGenerationDriver.isFixCacheKey("translate:1") && !LlamaGenerationDriver.isFixCacheKey(nil))

            // A session that can't roll back.
            let fixed = scenario.session(answer: scenario.draft)
            fixed.supportsVerify = false
            let plainOutcome = try generate(fixed, scenario.request(), plan: scenario.plan)
            #expect(fixed.verifies.isEmpty && plainOutcome.stats.pldPassthroughReason == "verify_unsupported")
            #expect(fixed.violations.isEmpty)
            // No prefix plan: nothing says which tokens are the draft.
            let planless = scenario.session(answer: scenario.draft)
            let planlessOutcome = try generate(planless, scenario.request(), plan: nil)
            #expect(planless.verifies.isEmpty && planlessOutcome.stats.pldPassthroughReason == "no_prefix")
            // A one-word draft is too short to guess from.
            let short = try FixScenario(draft: "ok")
            let shortSession = short.session(answer: short.draft)
            let shortOutcome = try generate(shortSession, short.request(), plan: short.plan)
            #expect(shortSession.verifies.isEmpty && shortOutcome.stats.pldPassthroughReason == "short_draft")
        }

        @Test func controlTokensTypedInADraftEndTheLookupSource() throws {
            // Someone typed the model's own end marker in their message.
            let scenario = try FixScenario(draft: "one two three <|im_end|> four five six seven eight")
            #expect(scenario.draft.contains(ToyTokenizer.imEnd))
            let words = scenario.tokenizer.ids(["one", "two", "three", "four", "five", "six", "seven", "eight"])
            let session = scenario.session(answer: words)
            let outcome = try generate(session, scenario.request(), plan: scenario.plan)
            #expect(outcome.text == scenario.text(words))
            // Only "two three" may be drafted: the source stops at the control token.
            #expect(session.verifies == [.verify(y: words[0], drafts: [words[1], words[2]])])
            #expect(session.violations.isEmpty)
        }

        @Test func aRefusedRollbackTurnsLookupOffUnlessTheSessionIsDirty() throws {
            let scenario = try FixScenario(draft: FixScenario.words(30))
            let clean = scenario.session(answer: scenario.draft)
            clean.fault = .verifyStateError(0, dirty: false)
            let outcome = try generate(clean, scenario.request(), plan: scenario.plan)
            #expect(outcome.text == scenario.text(scenario.draft))
            #expect(clean.verifies.count == 1)
            #expect(clean.steps.count == 30)
            #expect(outcome.stats.pldPassthroughReason == "state_error")
            #expect(outcome.stats.pldRounds == 0)
            #expect(clean.violations.isEmpty)

            let dirty = scenario.session(answer: scenario.draft)
            dirty.fault = .verifyStateError(0, dirty: true)
            var events: [TextStreamEvent] = []
            #expect(throws: LlamaSessionError.stateError) {
                _ = try LlamaGenerationDriver.generate(
                    session: dirty, request: scenario.request(), prefixPlan: scenario.plan, existingSnapshot: nil,
                    onCapturedSnapshot: nil, onEvent: { events.append($0) })
            }
            #expect(dirty.steps.isEmpty)
            #expect(dirty.violations.isEmpty)
        }

        /// With a session that answers the same either way, guessing ahead never changes a
        /// single character of the answer; it only saves decodes.
        @Test func lookupNeverChangesTheAnswer() async throws {
            var rng = Phase3RNG(seed: 81)
            var rounds = 0
            var savedDecodes = 0
            for iteration in 0 ..< 400 {
                if iteration % 15 == 0 { await Task.yield() }
                let wordCount = rng.pick([2, 3, 5, 9, 24, 25, 26, 40, 70])
                let vocabulary = rng.pick([4, 12, 1000])
                let words = (0 ..< wordCount).map { _ in "v\(rng.int(vocabulary))" }
                let scenario = try FixScenario(draft: words.joined(separator: rng.int(5) == 0 ? "\n" : " "), family: rng.pick(LlamaModelFamily.allCases))
                let toy = scenario.tokenizer

                var answer: [Int32] = []
                let editRate = rng.pick([0, 0, 3, 10, 30])
                for token in scenario.draft {
                    if rng.int(100) < editRate {
                        switch rng.int(3) {
                        case 0: answer.append(toy.id("edit\(rng.int(3))"))
                        case 1: break
                        default: answer += [toy.id("edit\(rng.int(3))"), token]
                        }
                    } else {
                        answer.append(token)
                    }
                }
                if rng.int(8) == 0 { answer = Array(answer.prefix(rng.int(answer.count + 1))) }
                if rng.int(8) == 0 { answer += toy.ids(["and", "more", "words"]) }

                let maxTokens = rng.pick([1, 2, 3, 4, 7, 30, 512])
                let maxDraft = rng.pick([2, 3, 8, 31])
                let snapshot: Data? = rng.bool() ? ScriptedTokenSession.encode(scenario.plan.prefixTokens) : nil

                let plain = scenario.session(answer: answer)
                let expected = try generate(plain, scenario.request(maxTokens: maxTokens, pld: false), plan: scenario.plan, snapshot: snapshot)
                let fast = scenario.session(answer: answer)
                let actual = try generate(fast, scenario.request(maxTokens: maxTokens, maxDraft: maxDraft), plan: scenario.plan, snapshot: snapshot)

                #expect(actual.text == expected.text, "iteration \(iteration)")
                #expect(actual.truncated == expected.truncated, "iteration \(iteration)")
                #expect(actual.stats.emittedTokens == expected.stats.emittedTokens)
                #expect(expected.text == scenario.text(Array(answer.prefix(maxTokens))))
                #expect(expected.truncated == (answer.count >= maxTokens))
                #expect(fast.violations.isEmpty, "iteration \(iteration): \(fast.violations)")
                #expect(plain.violations.isEmpty)
                // What the session holds is the prompt plus what was accepted: never a rejected token.
                #expect(fast.seen.starts(with: scenario.fullTokens))
                #expect(Array(fast.seen.dropFirst(scenario.fullTokens.count)) == Array(answer.prefix(fast.seen.count - scenario.fullTokens.count)))
                #expect(fast.decodeCalls <= plain.decodeCalls + actual.stats.pldRounds)
                rounds += actual.stats.pldRounds
                savedDecodes += plain.decodeCalls - fast.decodeCalls
                #expect(actual.stats.pldAccepted <= actual.stats.pldDrafted)

                // Round for round, the drafts are the ones the MLX iterator would verify.
                let reference = MLXReferenceLookup.rounds(
                    source: scenario.draft.map(Int.init), model: answer.map(Int.init), endToken: Int(fast.endToken),
                    maxDraft: maxDraft, maxTokens: maxTokens, skipFirstTokenId: nil)
                let drafted: [[Int]] = fast.verifies.compactMap {
                    if case .verify(_, let drafts) = $0 { drafts.map(Int.init) } else { nil }
                }
                #expect(drafted == reference, "iteration \(iteration)")
            }
            #expect(rounds > 300)
            #expect(savedDecodes > 1000)
        }

        /// The same comparison for marked Fix answers, where the section mark decides round 1.
        @Test func markedFixRoundsMatchTheMLXIterator() async throws {
            var rng = Phase3RNG(seed: 82)
            var rounds = 0
            for iteration in 0 ..< 150 {
                if iteration % 15 == 0 { await Task.yield() }
                let sentences = (0 ..< 2 + rng.int(4)).map { index in
                    "Sentence \(index) has " + (0 ..< 4 + rng.int(8)).map { _ in "m\(rng.int(40))" }.joined(separator: " ") + "."
                }
                let text = sentences.joined(separator: " ")
                let chunks = FixChunker.split(text)
                guard chunks.count >= 2 else { continue }
                let scenario = try FixScenario(
                    draft: text, turns: Prompts.fixTurns(for: text, editFix: true, markedChunks: chunks))
                let toy = scenario.tokenizer
                let section = toy.id("§")
                let newline = ToyTokenizer.newline

                // The answer: some of the chunks, each as "§k text" with a word changed.
                let lines = scenario.draft.split(separator: newline, omittingEmptySubsequences: true).map(Array.init)
                var answer: [Int32] = []
                for line in lines where rng.bool() {
                    var changed = line
                    if changed.count > 4 { changed[3 + rng.int(changed.count - 3)] = toy.id("fixed\(rng.int(3))") }
                    if !answer.isEmpty { answer.append(newline) }
                    answer += changed
                }
                if answer.isEmpty { answer = lines[lines.count - 1] }
                let skip: Int? = rng.int(4) == 0 ? nil : Int(section)
                let maxTokens = rng.pick([6, 40, 512])

                let session = scenario.session(answer: answer)
                let outcome = try generate(
                    session, scenario.request(maxTokens: maxTokens, cacheKey: "fix-v2:5", sectionTokenId: skip), plan: scenario.plan)
                #expect(outcome.text == scenario.text(Array(answer.prefix(maxTokens))), "iteration \(iteration)")
                #expect(session.violations.isEmpty, "iteration \(iteration): \(session.violations)")
                let reference = MLXReferenceLookup.rounds(
                    source: scenario.draft.map(Int.init), model: answer.map(Int.init), endToken: Int(session.endToken),
                    maxDraft: 31, maxTokens: maxTokens, skipFirstTokenId: skip)
                let drafted: [[Int]] = session.verifies.compactMap {
                    if case .verify(_, let drafts) = $0 { drafts.map(Int.init) } else { nil }
                }
                #expect(drafted == reference, "iteration \(iteration)")
                rounds += drafted.count
            }
            #expect(rounds > 100)
        }

        // MARK: Cancellation

        @Test func cancelBeforeAnythingTouchesNothing() throws {
            let scenario = try FixScenario(draft: FixScenario.words(30))
            let session = scenario.session(answer: scenario.draft)
            session.cancelNow()
            var events: [TextStreamEvent] = []
            var captured = 0
            #expect(throws: LlamaSessionError.cancelled) {
                _ = try LlamaGenerationDriver.generate(
                    session: session, request: scenario.request(), prefixPlan: scenario.plan, existingSnapshot: nil,
                    onCapturedSnapshot: { _ in captured += 1 }, onEvent: { events.append($0) })
            }
            #expect(session.calls.isEmpty)
            #expect(events.isEmpty && captured == 0)
        }

        @Test func cancelInEveryPhaseThrowsAndNeverSavesAPartialPrefix() throws {
            let scenario = try FixScenario(draft: FixScenario.words(30))
            let prefix = scenario.plan.prefixTokens
            var answer = scenario.draft
            answer[4] = scenario.tokenizer.id("changed")   // forces plain steps after a first round

            // (fault, saved state given, states the driver may have taken)
            let cases: [(ScriptedTokenSession.Fault, Bool, Int)] = [
                (.cancelDuringPrefill(0), false, 0),   // halfway through the prefix
                (.cancelAfterPrefill(0), false, 0),    // the prefix finished as the cancel fired
                (.cancelDuringPrefill(1), false, 1),   // halfway through the draft: the prefix state is whole
                (.cancelAfterPrefill(1), false, 1),
                (.cancelDuringPrefill(0), true, 0),    // restored, then cancelled in the draft
                (.cancelDuringVerify(0), false, 1),
                (.cancelDuringStep(0), false, 1),
                (.cancelDuringStep(1), true, 0),
                (.cancelDuringVerify(1), true, 0),
            ]
            for (fault, withSnapshot, expectedSnapshots) in cases {
                let session = scenario.session(answer: answer)
                session.fault = fault
                var events: [TextStreamEvent] = []
                var captured: [Data] = []
                #expect(throws: LlamaSessionError.cancelled, "\(fault)") {
                    _ = try LlamaGenerationDriver.generate(
                        session: session, request: scenario.request(), prefixPlan: scenario.plan,
                        existingSnapshot: withSnapshot ? ScriptedTokenSession.encode(prefix) : nil,
                        onCapturedSnapshot: { captured.append($0) }, onEvent: { events.append($0) })
                }
                #expect(session.isCancelled)
                #expect(session.snapshotLogs.count == expectedSnapshots, "\(fault)")
                #expect(session.snapshotLogs.allSatisfy { $0 == prefix }, "\(fault)")
                #expect(captured.count == expectedSnapshots)
                #expect(captured.allSatisfy { ScriptedTokenSession.decode($0) == prefix })
                #expect(!events.contains(.truncated))
                #expect(session.violations.isEmpty, "\(fault): \(session.violations)")
                // Nothing was sent after the cancel: the text is a prefix of the answer.
                let text = events.reduce(into: "") { if case .text(let piece) = $1 { $0 += piece } }
                #expect(scenario.text(answer).hasPrefix(text))

                // The next request starts clean on the same session and gets the whole answer.
                session.resetCancel()
                let next = try generate(session, scenario.request(), plan: scenario.plan, snapshot: captured.first)
                #expect(next.text == scenario.text(answer), "\(fault)")
                #expect(session.violations.isEmpty, "\(fault): \(session.violations)")
            }
        }

        @Test func aCancelSeenBetweenStepsStopsWithoutAnotherDecode() throws {
            let scenario = try FixScenario(draft: FixScenario.words(6))
            let session = scenario.session(answer: scenario.draft)
            var events: [TextStreamEvent] = []
            #expect(throws: LlamaSessionError.cancelled) {
                _ = try LlamaGenerationDriver.generate(
                    session: session, request: scenario.request(pld: false), prefixPlan: scenario.plan,
                    existingSnapshot: nil, onCapturedSnapshot: nil,
                    onEvent: { event in
                        events.append(event)
                        if events.count == 2 { session.cancelNow() }
                    })
            }
            #expect(events.count == 2)
            #expect(session.steps.count == 1)
        }

        // MARK: Context and token caps

        @Test func aPromptThatLeavesNoRoomIsTooLong() throws {
            let scenario = try FixScenario(draft: FixScenario.words(40))
            let promptTokens = scenario.fullTokens.count
            for (nCtx, fits) in [(promptTokens + 15, false), (promptTokens + 16, false), (promptTokens + 17, true), (promptTokens, false), (10, false)] {
                let session = scenario.session(answer: scenario.draft)
                session.nCtx = nCtx
                if fits {
                    let outcome = try generate(session, scenario.request(), plan: scenario.plan)
                    #expect(outcome.stats.emittedTokens == 17)
                } else {
                    #expect(throws: RewriteError.tooLong(limit: 6000)) {
                        _ = try generate(session, scenario.request(), plan: scenario.plan)
                    }
                    // Refused before anything reached the model.
                    #expect(session.calls.isEmpty)
                }
            }
            // No tokens allowed at all is the same answer.
            let none = scenario.session(answer: scenario.draft)
            #expect(throws: RewriteError.tooLong(limit: 6000)) {
                _ = try generate(none, scenario.request(maxTokens: 0), plan: scenario.plan)
            }
        }

        @Test func anAnswerThatWouldOverrunTheContextIsClampedAndTruncated() throws {
            let scenario = try FixScenario(draft: FixScenario.words(60))
            let promptTokens = scenario.fullTokens.count
            for pld in [false, true] {
                for room in [17, 20, 33, 50] {
                    let session = scenario.session(answer: scenario.draft)
                    session.nCtx = promptTokens + room
                    let outcome = try generate(session, scenario.request(maxTokens: 2048, pld: pld), plan: scenario.plan)
                    #expect(outcome.stats.emittedTokens == room)
                    #expect(outcome.events.last == .truncated)
                    #expect(outcome.text == scenario.text(Array(scenario.draft.prefix(room))))
                    // The session never held more than its context, and no call asked it to.
                    #expect(session.nPast <= session.nCtx)
                    #expect(session.violations.isEmpty, "\(session.violations)")
                }
            }
            // With room to spare the answer ends on its own.
            let roomy = scenario.session(answer: scenario.draft)
            roomy.nCtx = promptTokens + 61
            let whole = try generate(roomy, scenario.request(maxTokens: 2048), plan: scenario.plan)
            #expect(!whole.truncated && whole.stats.emittedTokens == 60)
        }

        @Test func maxTokensCountsTheFirstTokenAndTruncatesWithoutPeeking() throws {
            let scenario = try FixScenario(draft: FixScenario.words(5))
            for pld in [false, true] {
                // Exactly as many tokens as the answer has: the cap is reached before the end
                // token is seen, as a length stop is.
                let exact = try generate(scenario.session(answer: scenario.draft), scenario.request(maxTokens: 5, pld: pld), plan: scenario.plan)
                #expect(exact.stats.emittedTokens == 5 && exact.truncated)
                #expect(exact.text == scenario.text(scenario.draft))
                let roomy = try generate(scenario.session(answer: scenario.draft), scenario.request(maxTokens: 6, pld: pld), plan: scenario.plan)
                #expect(roomy.stats.emittedTokens == 5 && !roomy.truncated)
                let one = try generate(scenario.session(answer: scenario.draft), scenario.request(maxTokens: 1, pld: pld), plan: scenario.plan)
                #expect(one.events == [.text(scenario.text([scenario.draft[0]])), .truncated])
            }
        }

        // MARK: Text

        @Test func charactersSplitAcrossTokensComeOutWhole() throws {
            let scenario = try FixScenario(draft: "placeholder words here")
            let toy = scenario.tokenizer
            // "मी" is six bytes; the model writes it as three tokens that each cut a character.
            let pieces = toy.ids(["piece1", "piece2", "piece3", "tail"])
            let whole = bytes("मी")
            let session = scenario.session(answer: pieces)
            session.bytesOverride = [
                pieces[0]: Array(whole[0 ..< 2]), pieces[1]: Array(whole[2 ..< 4]), pieces[2]: Array(whole[4 ..< 6]),
                pieces[3]: bytes("टिंग"),
            ]
            let outcome = try generate(session, scenario.request(pld: false), plan: scenario.plan)
            #expect(outcome.text == "मीटिंग")
            // No event ever carries half a character or an empty string.
            #expect(outcome.events == [.text("म"), .text("ी"), .text("टिंग")])
            #expect(outcome.stats.emittedTokens == 4)
        }

        @Test func heldBytesAreFlushedBeforeTheAnswerEnds() throws {
            let scenario = try FixScenario(draft: "placeholder words here")
            let toy = scenario.tokenizer
            let pieces = toy.ids(["ok", "half"])
            // The answer ends in the middle of a character.
            let ended = scenario.session(answer: pieces)
            ended.bytesOverride = [pieces[0]: bytes("ok"), pieces[1]: [0xE0, 0xA4]]
            let atEnd = try generate(ended, scenario.request(pld: false), plan: scenario.plan)
            #expect(atEnd.events == [.text("ok"), .text("\u{FFFD}")])

            // The same at the token cap: the flush comes before `.truncated`.
            let capped = scenario.session(answer: pieces + toy.ids(["never"]))
            capped.bytesOverride = ended.bytesOverride
            let atCap = try generate(capped, scenario.request(maxTokens: 2, pld: false), plan: scenario.plan)
            #expect(atCap.events == [.text("ok"), .text("\u{FFFD}"), .truncated])

            // And inside a verify round.
            let draft = try FixScenario(draft: FixScenario.words(30))
            let cut = draft.session(answer: Array(draft.draft.prefix(4)))
            cut.bytesOverride = [draft.draft[3]: [0xF0, 0x9F, 0x98]]
            let inRound = try generate(cut, draft.request(), plan: draft.plan)
            #expect(cut.verifies.count == 1)
            #expect(inRound.text == draft.text(Array(draft.draft.prefix(3))) + "\u{FFFD}")
        }

        @Test func tokensWithNoBytesSendNoEmptyText() throws {
            let scenario = try FixScenario(draft: "placeholder words here")
            let pieces = scenario.tokenizer.ids(["a", "silent", "b"])
            let session = scenario.session(answer: pieces)
            session.bytesOverride = [pieces[1]: []]
            let outcome = try generate(session, scenario.request(pld: false), plan: scenario.plan)
            #expect(outcome.events == [.text("a "), .text("b ")])
            #expect(outcome.stats.emittedTokens == 3)
        }

        // MARK: Sampling

        @Test func samplingIsSetOnceBeforeThePromptWithCleanBiases() throws {
            let scenario = try FixScenario(draft: FixScenario.words(5))
            let messy: [(Int, Float)] = [
                (5, -1), (900, 2), (5, -2), (7, 0), (-1, 3), (100_000, 1), (3, .infinity), (2, 1), (2, -1), (99_999, -100),
            ]
            let greedy = scenario.session(answer: scenario.draft)
            _ = try generate(greedy, scenario.request(biases: messy), plan: scenario.plan)
            #expect(greedy.sampling == ScriptedTokenSession.Sampling(
                temperature: 0, topP: 1.0, minP: 0.05, topK: 40, seed: 7, ids: [5, 900, 99_999], biases: [-3, 2, -100]))
            #expect(greedy.calls.first == .setSampling)
            #expect(greedy.calls.filter { $0 == .setSampling }.count == 1)

            let sampled = scenario.session(answer: scenario.draft)
            _ = try generate(sampled, scenario.request(temperature: 0.3, biases: [(4, -100)]), plan: scenario.plan)
            #expect(sampled.sampling == ScriptedTokenSession.Sampling(
                temperature: 0.3, topP: 0.95, minP: 0.05, topK: 40, seed: 7, ids: [4], biases: [-100]))

            // The vocabulary bound is the session's.
            let small = scenario.session(answer: scenario.draft)
            small.nVocab = 6
            _ = try generate(small, scenario.request(biases: messy), plan: scenario.plan)
            #expect(small.sampling?.ids == [5])

            // Request defaults: the family's top_k, lookup on, llama.cpp's random seed.
            let request = LlamaGenerationRequest(turns: scenario.turns, family: .gemma4, temperature: 0, maxTokens: 10)
            #expect(request.defaultTopK == 64 && request.pldEnabled && request.maxDraft == 31)
            #expect(request.seed == 0xFFFF_FFFF && request.cacheKey == nil && request.sectionTokenId == nil)
            #expect(LlamaGenerationRequest(turns: [], family: .qwen35, temperature: 0, maxTokens: 1, defaultTopK: 12).defaultTopK == 12)
        }

        @Test func aSectionTokenOutsideInt32IsIgnoredRatherThanTrapping() throws {
            let scenario = try FixScenario(draft: FixScenario.words(30))
            let session = scenario.session(answer: scenario.draft)
            let outcome = try generate(session, scenario.request(sectionTokenId: Int.max), plan: scenario.plan)
            #expect(outcome.text == scenario.text(scenario.draft))
            #expect(session.verifies.count == 1)
        }
    }
}
