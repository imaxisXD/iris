// Iris: Drafter-less Prompt-Lookup Decoding (PLD) token iterator with hybrid
// GDN/attention speculative rewind.

import Foundation
import MLX

/// Iris: greedy Prompt-Lookup Decoding (PLD) iterator that proposes spans from
/// the user's input tokens (`promptLookupTokens`) and verifies up to
/// `promptLookupMaxDraft` tokens per batched forward pass, with zero drafter
/// model calls.
///
/// For hybrid recurrent/attention models (e.g. Qwen 3.5), multi-token verify
/// passes opt into ``speculativeReplayStashFlagKey`` so rejected tails rewind
/// in place via `rewindSpeculativePromptCache` (attention KV trim + GDN-only
/// `gatedDeltaUpdate` replay), while single-token fallback steps leave all
/// speculative flags off so compiled decode segments run at full speed.
public struct PromptLookupTokenIterator: TokenIteratorProtocol {

    var y: LMInput.Text
    let mainModel: any LanguageModel

    var mainState: LMOutput.State?
    let mainCacheStorage: KVCacheStorage
    var mainCache: [KVCache] { mainCacheStorage.cache }
    var kvCachePlan: KVCachePlan { mainCacheStorage.plan }

    var processor: LogitProcessor?
    let tokenLogitBias: TokenLogitBias?
    let skipFirstTokenId: Int?
    let chunkDelimiterTokenId: Int?
    let sampler: LogitSampler

    public var tokenCount: Int { telemetry.emittedTokenCount }
    public let maxTokens: Int?

    private let promptLookupTokens: [Int]
    private let promptLookupMaxDraft: Int
    private let adaptiveDraft: Bool
    private let allowUnrewoundCooldownPipeline: Bool
    private let usesReplayStash: Bool
    private let trigramIndex: [UInt64: [Int]]
    private let chunkDelimiterPositions: [Int]
    private var passthrough: Bool

    private var emittedHistory = [Int]()
    private var emittedHistoryCount = 0
    private var lookupCursor = 0
    private var lookupMissStreak = 0
    private var lookupCooldown = 0
    private var lookupLastAccepted = 0
    private var currentMaxDraft: Int
    private var consecutivePoorRounds = 0

    private var pendingTokens = [Int]()
    private var pendingIndex = 0
    /// Number of pending tokens already committed into `mainCache`.
    private var committedPendingTokenCount = 0

    public var promptPrefillTime: TimeInterval = 0.0
    private var telemetry = SpeculativeDecodingTelemetry()
    public var speculativeDecodingTelemetry: SpeculativeDecodingTelemetry? {
        telemetry.roundCount > 0 ? telemetry : nil
    }

    public var evictedTokenCount: Int {
        KVCacheTree.leaves(in: mainCache).map(\.cache.evictedTokenCount).max() ?? 0
    }

    public var reasoningTokenCount: Int? {
        (processor as? any GenerationReasoningTokenCounting)?.generationReasoningTokenCount
    }

    public var state: LMOutput.State? {
        guard var s = mainState else { return nil }
        s[speculativeReplayStashFlagKey] = nil
        return s.isEmpty ? nil : s
    }

    public private(set) var acceptedCount: Int = 0
    public private(set) var proposedCount: Int = 0
    public private(set) var passthroughReason: String?

    public mutating func recordEmittedToken(_ token: Int) {
        processor?.didEmit(token: token)
    }

    public mutating func discardGeneratedToken() {
        telemetry.discardGeneratedToken()
    }

    public init(
        input: LMInput,
        mainModel: any LanguageModel,
        mainCache: [KVCache]? = nil,
        mainState: LMOutput.State? = nil,
        parameters: GenerateParameters,
        components: GenerationComponents = .init(),
        promptLookupTokens: [Int],
        promptLookupMaxDraft: Int = 31,
        promptLookupInitialDraft: Int? = nil,
        promptLookupAdaptiveDraft: Bool = false,
        skipFirstTokenId: Int? = nil,
        chunkDelimiterTokenId: Int? = nil,
        allowUnrewoundCooldownPipeline: Bool = false
    ) throws {
        let kvCachePlan = try parameters.kvCachePlan()
        let storage = try kvCachePlan.validated(
            KVCacheStorage(
                mainCache ?? (try mainModel.newCache(parameters: parameters)), plan: kvCachePlan))
        let cache = storage.cache

        self.y = input.text
        self.mainModel = mainModel
        self.mainCacheStorage = storage
        self.mainState = mainState
        self.sampler = parameters.sampler()
        try components.validate(parameters: parameters)
        self.processor = components.logitProcessor(parameters: parameters, model: mainModel)
        self.tokenLogitBias = TokenLogitBias(entries: parameters.tokenLogitBiases)
        self.skipFirstTokenId = skipFirstTokenId
        self.chunkDelimiterTokenId = chunkDelimiterTokenId
        self.maxTokens = parameters.maxTokens
        self.promptLookupTokens = promptLookupTokens
        self.trigramIndex = Self.buildTrigramIndex(for: promptLookupTokens)
        if let delim = chunkDelimiterTokenId {
            var positions: [Int] = []
            for i in 0 ..< promptLookupTokens.count where promptLookupTokens[i] == delim {
                positions.append(i)
            }
            self.chunkDelimiterPositions = positions
        } else {
            self.chunkDelimiterPositions = []
        }

        let windowMaxBlock = MTPSpeculativeTokenIterator.maximumBlockSize(for: cache)
        let cappedMaxDraft = Swift.max(0, Swift.min(promptLookupMaxDraft, windowMaxBlock - 1))
        self.promptLookupMaxDraft = cappedMaxDraft
        self.adaptiveDraft = promptLookupAdaptiveDraft
        self.allowUnrewoundCooldownPipeline = allowUnrewoundCooldownPipeline
        let requestedInitial = promptLookupInitialDraft ?? cappedMaxDraft
        self.currentMaxDraft =
            cappedMaxDraft >= 2
            ? Swift.max(2, Swift.min(cappedMaxDraft, requestedInitial))
            : cappedMaxDraft

        let supportsReplayStash =
            ((mainModel as? any SpeculativeCacheRewindModel)?.supportsSpeculativeReplayStash
                == true)
            && cache.contains { $0 is MambaCache }
            && cache.allSatisfy { $0.isTrimmable || $0 is MambaCache }
        // Exclude rotating / sliding-window caches from raw prompt-cache trim: once a rotating
        // layer wraps past `maxSize`, `maxTrimCount` becomes 0 and unstaged rollback cannot work.
        let hasRotatingLeaf = KVCacheTree.leaves(in: cache).contains { leaf in
            if case .rotating = leaf.kind { return true }
            return false
        }
        let allTrimmable = !hasRotatingLeaf && cache.allSatisfy { $0.isTrimmable }
        self.usesReplayStash = supportsReplayStash

        let isGreedyStateless =
            (self.sampler is ArgMaxSampler)
            && (self.processor == nil || self.processor is SuppressTokensProcessor)
        if isGreedyStateless && (supportsReplayStash || allTrimmable)
            && cappedMaxDraft >= 2 && promptLookupTokens.count >= 2
        {
            self.passthrough = false
        } else {
            self.passthrough = true
            self.passthroughReason = "PromptLookupTokenIterator falling back to single-token decode"
        }

        let prefillStart = Date.timeIntervalSinceReferenceDate
        try prepare(input: input, prefill: parameters.prefill)
        self.promptPrefillTime = Date.timeIntervalSinceReferenceDate - prefillStart
    }

    private mutating func prepare(input: LMInput, prefill: PrefillParameters) throws {
        processor?.prompt(input.text.tokens)
        prefill.prefix?(mainCacheStorage.processedTokenCount)
        let inputLength = input.text.cacheSequenceLength

        switch try mainModel.prepare(input, cache: mainCache, state: mainState, prefill: prefill) {
        case .tokens(let tokens):
            let remainingLength = tokens.cacheSequenceLength
            precondition(
                remainingLength <= inputLength,
                "Main model prepare returned more tokens than it received")
            mainCacheStorage.commitProcessedTokens(inputLength - remainingLength)
            y = tokens
            let result = mainModel.nextTokenLogits(
                y[text: .newAxis], cache: mainCache, state: mainState)
            mainCacheStorage.commitProcessedTokens(remainingLength)
            var logits = result.logits[0..., -1, 0...]
            logits = processor?.process(logits: logits) ?? logits
            if let tokenLogitBias { logits = tokenLogitBias.apply(to: logits) }
            let token = sampler.sample(logits: logits)
            processor?.didSample(token: token)
            y = .init(tokens: token)
            mainState = result.state
            let firstTok = token.item(Int.self)
            pendingTokens.append(firstTok)
            recordEmitted(firstTok)
            let total = input.text.tokens.size
            prefill.progress?(total, total)

        case .logits(let prefillResult):
            mainCacheStorage.commitProcessedTokens(inputLength)
            var logits = prefillResult.logits[0..., -1, 0...]
            logits = processor?.process(logits: logits) ?? logits
            if let tokenLogitBias { logits = tokenLogitBias.apply(to: logits) }
            let token = sampler.sample(logits: logits)
            processor?.didSample(token: token)
            y = .init(tokens: token)
            mainState = prefillResult.state
            let firstTok = token.item(Int.self)
            pendingTokens.append(firstTok)
            recordEmitted(firstTok)
        }

        try kvCachePlan.applyAndValidate(to: mainCacheStorage)
    }

    private mutating func singleTokenStep() -> Int? {
        if let maxTokens, tokenCount >= maxTokens { return nil }
        // Keep speculative flags off so single-token steps stay on Qwen's compiled decode segments.
        mainState?[speculativeReplayStashFlagKey] = nil
        let result = mainModel.nextTokenLogits(
            y[text: .newAxis], cache: mainCache, state: mainState)
        mainState = result.state
        mainCacheStorage.commitProcessedTokens(y.cacheSequenceLength)
        var logits = result.logits[0..., -1, 0...]
        logits = processor?.process(logits: logits) ?? logits
        if let tokenLogitBias { logits = tokenLogitBias.apply(to: logits) }
        let token = sampler.sample(logits: logits)
        processor?.didSample(token: token)
        eval(token)
        let tokenInt = token.item(Int.self)
        y = .init(tokens: token)
        kvCachePlan.apply(to: mainCacheStorage)
        recordEmitted(tokenInt)
        lookupCursor = Swift.min(promptLookupTokens.count, lookupCursor + 1)
        if lookupMissStreak > 0 {
            lookupMissStreak = Swift.max(0, lookupMissStreak - 1)
        }
        return tokenInt
    }

    private mutating func runRound() {
        discardSpeculativePromptCacheCheckpoints(mainCache)

        let maxRemainingDraft: Int
        if let maxTokens {
            let remaining = maxTokens - tokenCount
            guard remaining > 0 else { return }
            maxRemainingDraft = remaining - 1
            guard maxRemainingDraft >= 2 else {
                if let tok = singleTokenStep() {
                    pendingTokens.append(tok)
                }
                return
            }
        } else {
            maxRemainingDraft = promptLookupMaxDraft
        }

        if lookupCooldown > 0 {
            let isStateless = (processor == nil) || (processor is SuppressTokensProcessor)
            // Pipeline 2 cooldown steps into one GPU sync when caches are trimmable (or on
            // one-shot Qwen streams where post-EOS cache rewind is unused), overlapping GPU
            // execution of step 1 with CPU graph construction of step 2.
            let canPipelineCooldown =
                (!usesReplayStash && mainCache.allSatisfy(\.isTrimmable))
                || (usesReplayStash && allowUnrewoundCooldownPipeline)
            if lookupCooldown >= 2, canPipelineCooldown, isStateless,
                (maxTokens == nil || (maxTokens! - tokenCount) >= 2)
            {
                lookupCooldown -= 2
                mainState?[speculativeReplayStashFlagKey] = nil
                let r1 = mainModel.nextTokenLogits(
                    y[text: .newAxis], cache: mainCache, state: mainState)
                mainState = r1.state
                mainCacheStorage.commitProcessedTokens(y.cacheSequenceLength)
                var l1 = r1.logits[0..., -1, 0...]
                l1 = processor?.process(logits: l1) ?? l1
                if let tokenLogitBias { l1 = tokenLogitBias.apply(to: l1) }
                let tok1 = sampler.sample(logits: l1)
                processor?.didSample(token: tok1)
                kvCachePlan.apply(to: mainCacheStorage)
                asyncEval([tok1] + mainCache.flatMap { $0.state })

                let y1 = LMInput.Text(tokens: tok1)
                let r2 = mainModel.nextTokenLogits(
                    y1[text: .newAxis], cache: mainCache, state: mainState)
                mainState = r2.state
                mainCacheStorage.commitProcessedTokens(y1.cacheSequenceLength)
                var l2 = r2.logits[0..., -1, 0...]
                l2 = processor?.process(logits: l2) ?? l2
                if let tokenLogitBias { l2 = tokenLogitBias.apply(to: l2) }
                let tok2 = sampler.sample(logits: l2)
                processor?.didSample(token: tok2)
                kvCachePlan.apply(to: mainCacheStorage)

                eval(tok1, tok2)
                let t1 = tok1.item(Int.self)
                let t2 = tok2.item(Int.self)
                y = .init(tokens: tok2)
                recordEmitted(t1)
                recordEmitted(t2)
                lookupCursor = Swift.min(promptLookupTokens.count, lookupCursor + 2)
                if lookupMissStreak > 0 {
                    lookupMissStreak = Swift.max(0, lookupMissStreak - 2)
                }
                pendingTokens.append(t1)
                pendingTokens.append(t2)
                committedPendingTokenCount = usesReplayStash ? 0 : 1
                return
            }
            lookupCooldown -= 1
            if let tok = singleTokenStep() {
                pendingTokens.append(tok)
            }
            return
        }

        let roundBudget = adaptiveDraft ? currentMaxDraft : promptLookupMaxDraft
        guard
            let pld = proposeFromPrompt(
                maxCount: Swift.min(roundBudget, maxRemainingDraft))
        else {
            if let tok = singleTokenStep() {
                pendingTokens.append(tok)
            }
            return
        }

        let numDraft = pld.drafts.count
        // Re-verify every non-Mamba cache layer can still trim `numDraft` tokens after adding
        // `numDraft + 1` positions (guards against mid-stream rotation or maxKVSize eviction).
        let canRewindRound = mainCache.allSatisfy { entry in
            if entry is MambaCache {
                return usesReplayStash
            }
            return entry.isTrimmable(after: numDraft + 1)
        }
        guard canRewindRound else {
            passthrough = true
            passthroughReason = "PromptLookupTokenIterator cache can no longer rewind"
            if let tok = singleTokenStep() {
                pendingTokens.append(tok)
            }
            return
        }

        let verifyTokens = concatenated([y.tokens, MLXArray(pld.drafts.map(Int32.init))])
        let verifyInput = LMInput.Text(tokens: verifyTokens)
        var verifyState = mainState ?? LMOutput.State()
        if usesReplayStash {
            verifyState[speculativeReplayStashFlagKey] = true
        }
        let mainResult = mainModel(
            verifyInput[text: .newAxis], cache: mainCache, state: verifyState)
        mainState = mainResult.state
        mainState?[speculativeReplayStashFlagKey] = nil

        var verifyLogits = mainResult.logits[0..., 0 ..< (numDraft + 1), 0...]
            .reshaped([numDraft + 1, -1])
        if let suppressor = processor as? SuppressTokensProcessor {
            verifyLogits = suppressor.process(logits: verifyLogits)
        }
        if let tokenLogitBias {
            verifyLogits = tokenLogitBias.apply(to: verifyLogits)
        }
        let sampledAll = argMax(verifyLogits, axis: -1)
        eval(sampledAll)
        let sampledList = sampledAll.asArray(Int.self)

        var accepted = 0
        var finalToken: MLXArray?
        for i in 0 ..< numDraft {
            let targetTokenValue = sampledList[i]
            pendingTokens.append(targetTokenValue)
            recordEmitted(targetTokenValue)
            guard targetTokenValue == pld.drafts[i] else {
                finalToken = sampledAll[i ..< (i + 1)]
                break
            }
            accepted += 1
        }
        if finalToken == nil {
            let bonusVal = sampledList[accepted]
            pendingTokens.append(bonusVal)
            recordEmitted(bonusVal)
            finalToken = sampledAll[accepted ..< (accepted + 1)]
        }

        lookupLastAccepted = accepted
        if accepted > 0 {
            lookupCursor = pld.matchEnd + accepted + 1
            lookupMissStreak = 0
        } else {
            lookupMissStreak += 1
        }
        // Adaptive AIMD draft sizing (aligned to NAX tile widths 4/8/16/32 via 3/7/15/31)
        // + sliding-window cooldown (never permanently kills PLD on heavy-rewrite openings).
        if adaptiveDraft {
            if accepted == numDraft {
                if !pld.clampedToEnd || numDraft >= currentMaxDraft {
                    currentMaxDraft = Swift.min(promptLookupMaxDraft, currentMaxDraft * 2 + 1)
                }
            } else if accepted < 3 {
                // Keep replay-stash models (Qwen 3.5 GDN) at S>=8 (draft>=7) so we don't pay full
                // 24-layer uncompiled verify + 18-layer GDN replay for at most 3 tokens.
                let minDraft = usesReplayStash ? 7 : 3
                currentMaxDraft = Swift.max(minDraft, (currentMaxDraft - 1) / 2)
            } else if accepted < numDraft / 2 {
                currentMaxDraft = Swift.max(7, (currentMaxDraft - 1) / 2)
            }
        }
        if accepted < 3 && accepted < numDraft {
            consecutivePoorRounds += 1
            lookupCooldown = adaptiveDraft ? Swift.min(8, 2 * consecutivePoorRounds) : 2
        } else if accepted >= 3 || accepted == numDraft {
            consecutivePoorRounds = 0
        }

        committedPendingTokenCount = accepted
        proposedCount += numDraft
        acceptedCount += accepted
        telemetry.recordRound(
            drafted: numDraft,
            accepted: accepted,
            targetVerified: numDraft + 1,
            draftModelCalls: 0)

        let rejected = numDraft - accepted
        if rejected == 0 {
            mainCacheStorage.commitProcessedTokens(verifyInput.cacheSequenceLength)
        } else {
            if usesReplayStash {
                let rewound = rewindSpeculativePromptCache(mainCache, numTokens: rejected)
                precondition(
                    rewound == rejected,
                    "Expected hybrid replay rewind of \(rejected), got \(rewound)")
                // When nothing beyond the bonus token was committed (`accepted == 0`),
                // `finalizeGeneration` can never need a second rewind; release the ~33 MB
                // verify stash immediately so MLX can reclaim those buffers during asyncEval.
                if committedPendingTokenCount == 0 {
                    discardSpeculativePromptCacheCheckpoints(mainCache)
                }
                // Start the lightweight GDN-only replay on GPU while CPU detokenizes & streams.
                let replayArrays = mainCache.compactMap { $0 as? MambaCache }.flatMap { $0.state }
                if !replayArrays.isEmpty {
                    asyncEval(replayArrays)
                }
            } else {
                let trimmed = trimPromptCache(mainCache, numTokens: rejected)
                precondition(
                    trimmed == rejected,
                    "Expected prompt cache trim of \(rejected), got \(trimmed)")
            }
            mainCacheStorage.commitProcessedTokens(accepted + 1)
        }

        kvCachePlan.apply(to: mainCacheStorage)
        y = .init(tokens: finalToken!)
    }

    private mutating func recordEmitted(_ token: Int) {
        emittedHistoryCount += 1
        if emittedHistory.count == 4 {
            emittedHistory.removeFirst()
        }
        emittedHistory.append(token)
        if let delim = chunkDelimiterTokenId, token == delim {
            lookupCooldown = 0
            consecutivePoorRounds = 0
            currentMaxDraft = promptLookupMaxDraft
        }
    }

    private static func trigramKey(_ a: Int, _ b: Int, _ c: Int) -> UInt64 {
        let ua = UInt64(UInt32(truncatingIfNeeded: a))
        let ub = UInt64(UInt32(truncatingIfNeeded: b))
        let uc = UInt64(UInt32(truncatingIfNeeded: c))
        return (ua &* 0x9E37_79B9_7F4A_7C15) ^ (ub &* 0xBF58_476D_1CE4_E5B9) ^ (uc &* 0x94D0_49BB_1331_11EB)
    }

    private static func buildTrigramIndex(for src: [Int]) -> [UInt64: [Int]] {
        guard src.count >= 32 else { return [:] }
        var index: [UInt64: [Int]] = [:]
        index.reserveCapacity(src.count)
        for pos in 3 ... src.count {
            let key = trigramKey(src[pos - 3], src[pos - 2], src[pos - 1])
            index[key, default: []].append(pos)
        }
        return index
    }

    private func proposeFromPrompt(maxCount: Int) -> (drafts: [Int], matchEnd: Int, clampedToEnd: Bool)? {
        let src = promptLookupTokens
        let srcCount = src.count
        let histCount = emittedHistory.count
        guard srcCount >= 2, emittedHistoryCount >= 1, histCount >= 1, maxCount >= 2 else {
            return nil
        }

        /// Upper bound (`<= srcCount`) for a proposed span starting at `start`, clamping right
        /// before the next `§` chunk delimiter when `chunkDelimiterTokenId` is active.
        func spanEnd(from start: Int) -> (end: Int, hitsEnd: Bool) {
            let naturalEnd = Swift.min(srcCount, start + maxCount)
            guard !chunkDelimiterPositions.isEmpty else {
                return (naturalEnd, naturalEnd == srcCount)
            }
            var lo = 0
            var hi = chunkDelimiterPositions.count
            while lo < hi {
                let mid = (lo + hi) >> 1
                if chunkDelimiterPositions[mid] < start {
                    lo = mid + 1
                } else {
                    hi = mid
                }
            }
            if lo < chunkDelimiterPositions.count {
                let delimIdx = chunkDelimiterPositions[lo]
                if delimIdx <= naturalEnd {
                    return (delimIdx, true)
                }
            }
            return (naturalEnd, naturalEnd == srcCount)
        }

        // First round right after prefill: if token 0 matches near the start of the draft,
        // verify the following verbatim span immediately — unless token 0 is a chunk prefix
        // (`§`) where step 1 needs the chunk index digit before jumping straight to `§k`.
        if emittedHistoryCount == 1 {
            let t0 = emittedHistory[0]
            if let skipFirstTokenId, t0 == skipFirstTokenId {
                return nil
            }
            let searchEnd = srcCount < 25 ? 1 : Swift.min(6, srcCount - 1)
            for i in 0 ..< searchEnd where src[i] == t0 {
                let start = i + 1
                let (end, hitsEnd) = spanEnd(from: start)
                if end - start >= 2 {
                    return (Array(src[start ..< end]), start, hitsEnd)
                }
            }
            return nil
        }

        // Chunk-header anchor match for marked Fix: once the model emits a unique `§k` (or `§kk`)
        // header, jump straight to that chunk's body without waiting for a 3-gram inside the text.
        if let delim = chunkDelimiterTokenId, !chunkDelimiterPositions.isEmpty {
            for headerLen in [3, 2]
            where histCount >= headerLen && emittedHistory[histCount - headerLen] == delim {
                let baseHist = histCount - headerLen
                var uniqueEnd: Int?
                var matches = 0
                for idx in chunkDelimiterPositions {
                    guard idx + headerLen < srcCount else { continue }
                    var ok = true
                    var k = 1
                    while k < headerLen {
                        if src[idx + k] != emittedHistory[baseHist + k] {
                            ok = false
                            break
                        }
                        k += 1
                    }
                    if ok {
                        matches += 1
                        if matches > 1 { break }
                        uniqueEnd = idx + headerLen
                    }
                }
                if matches == 1, let pos = uniqueEnd {
                    let (end, hitsEnd) = spanEnd(from: pos)
                    if end - pos >= 2 {
                        return (Array(src[pos ..< end]), pos, hitsEnd)
                    }
                }
            }
        }

        func findMatch(n: Int, from lo: Int, to hi: Int) -> Int? {
            guard lo < hi else { return nil }
            if n >= 3 && !trigramIndex.isEmpty {
                let key = Self.trigramKey(
                    emittedHistory[histCount - 3],
                    emittedHistory[histCount - 2],
                    emittedHistory[histCount - 1]
                )
                guard let candidates = trigramIndex[key] else { return nil }
                var l = 0
                var r = candidates.count
                while l < r {
                    let mid = (l + r) >> 1
                    if candidates[mid] < lo {
                        l = mid + 1
                    } else {
                        r = mid
                    }
                }
                let baseHist = histCount - n
                var idx = l
                while idx < candidates.count {
                    let pos = candidates[idx]
                    if pos >= hi { break }
                    if pos >= n {
                        var ok = true
                        var k = 0
                        while k < n {
                            if src[pos - n + k] != emittedHistory[baseHist + k] {
                                ok = false
                                break
                            }
                            k += 1
                        }
                        if ok { return pos }
                    }
                    idx += 1
                }
                return nil
            }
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
                // Forward-first search: near-ahead -> far-ahead -> near-behind -> far-behind.
                // Prevents `Shorter`/`Clearer`/marked Fix skips from pulling `lookupCursor` backward;
                // restrict 2-gram lookups to the local window so unrelated bigrams don't misfire.
                let matchPos =
                    findMatch(n: n, from: forwardLo, to: localHi)
                    ?? (n >= 3 ? findMatch(n: n, from: localHi, to: srcCount) : nil)
                    ?? findMatch(n: n, from: localLo, to: forwardLo)
                    ?? (n >= 3 ? findMatch(n: n, from: n, to: localLo) : nil)
                if let pos = matchPos {
                    let (end, hitsEnd) = spanEnd(from: pos)
                    let avail = end - pos
                    if avail >= minAvail || (avail >= 2 && hitsEnd) {
                        return (Array(src[pos ..< end]), pos, hitsEnd)
                    }
                }
            }
        }

        // 1-gram continuation right at the expected cursor immediately after a strong PLD hit
        // so a single-token typo fix resumes full-speed PLD on the very next round.
        if lookupMissStreak == 0, lookupLastAccepted >= strongHit, lookupCursor >= 1,
            lookupCursor < srcCount
        {
            let lastTok = emittedHistory[histCount - 1]
            let searchLo = Swift.max(1, lookupCursor - 2)
            let searchHi = Swift.min(srcCount, lookupCursor + 4)
            for pos in searchLo ..< searchHi where src[pos - 1] == lastTok {
                let (end, hitsEnd) = spanEnd(from: pos)
                let avail = end - pos
                if avail >= minAvail || (avail >= 2 && hitsEnd) {
                    return (Array(src[pos ..< end]), pos, hitsEnd)
                }
            }
        }

        return nil
    }

    public mutating func next() -> Int? {
        if let maxTokens, tokenCount >= maxTokens {
            return nil
        }

        if pendingIndex < pendingTokens.count {
            let token = pendingTokens[pendingIndex]
            pendingIndex += 1
            telemetry.recordGeneratedToken()
            return token
        }

        if passthrough {
            if let token = singleTokenStep() {
                telemetry.recordGeneratedToken()
                return token
            }
            return nil
        }

        pendingTokens.removeAll(keepingCapacity: true)
        pendingIndex = 0
        committedPendingTokenCount = 0
        autoreleasepool { runRound() }

        guard pendingIndex < pendingTokens.count else { return nil }
        let token = pendingTokens[pendingIndex]
        pendingIndex += 1
        telemetry.recordGeneratedToken()
        return token
    }
}

extension PromptLookupTokenIterator: GenerationFinalizingTokenIterator {
    mutating func finalizeGeneration() {
        defer {
            processor?.finalizeGeneration()
            discardSpeculativePromptCacheCheckpoints(mainCache)
        }
        let consumed = Swift.min(pendingIndex, committedPendingTokenCount)
        let lookahead = committedPendingTokenCount - consumed
        guard lookahead > 0 else { return }
        if usesReplayStash {
            _ = mainCacheStorage.rewindSpeculative(lookahead)
        } else {
            _ = mainCacheStorage.trim(lookahead)
        }
    }
}

extension PromptLookupTokenIterator: MTPStatsCollecting {
    public var proposedDraftTokens: Int { proposedCount }
    public var acceptedDraftTokens: Int { acceptedCount }
}

extension PromptLookupTokenIterator: BufferedTokenIterator {
    public var hasBufferedTokens: Bool {
        pendingIndex < pendingTokens.count
    }
}
