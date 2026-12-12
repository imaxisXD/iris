import Foundation
import IrisCore
import TearPBT
import TearPBTSwiftTesting
import Testing

// PromptLookupMatcher guesses the model's next tokens by copying a span of the draft. Whatever
// the history of writes, guesses and verifies, a guess must be a real span of the draft that
// starts right after the last token written, be 2...maxCount long, and (in marked Fix) stop
// before the next `§` chunk mark. Drafts straddle 32 tokens, where an index replaces the scan.

enum LookupOp: Sendable, CustomStringConvertible {
    case emit(Int32)
    case propose(maxCount: Int, accepted: Int)  // verify the guess, accepting up to `accepted`
    case single
    case copy(Int)  // write the draft's next n tokens, as a Fix mostly does

    var description: String {
        switch self {
        case .emit(let t): "emit(\(t))"
        case .propose(let m, let a): "propose(max \(m), accept \(a))"
        case .single: "single"
        case .copy(let n): "copy(\(n))"
        }
    }
}

let delimiter: Int32 = 9

@Test(.tearProperty())
func lookupGuessesAreDraftSpansAfterTheLastToken() throws {
    let token = Gen.frequency([(weight: 6, gen: Gen.int(in: 0...3)), (weight: 1, gen: Gen.constant(9))]).map { Int32($0) }
    let source = Gen.frequency([
        (weight: 1, gen: Gen.array(token, maxLength: 31)),
        (weight: 1, gen: Gen.array(token, minLength: 32, maxLength: 60)),
    ])
    let op = Gen.frequency([
        (weight: 2, gen: token.map { LookupOp.emit($0) }),
        (weight: 4, gen: Gen.int(in: 1...6).map { LookupOp.copy($0) }),
        (weight: 3, gen: Gen.tuple(Gen.int(in: 0...8), Gen.int(in: 0...8)).map { LookupOp.propose(maxCount: $0.0, accepted: $0.1) }),
        (weight: 1, gen: Gen.constant(LookupOp.single)),
    ])
    try checkProperty(Gen.tuple(source, Gen.array(op, maxLength: 24), Gen.bool(), Gen.int(in: 2...6))) { cx, input in
        let (src, ops, marked, maxDraft) = input
        var m = PromptLookupMatcher(sourceTokens: src, maxDraft: maxDraft,
                                    skipFirstTokenId: marked ? delimiter : nil,
                                    chunkDelimiterTokenId: marked ? delimiter : nil)
        var last: Int32?
        var copyAt = 0
        cx.collect(src.count >= 32 ? "indexed" : "scanned")
        for o in ops {
            switch o {
            case .emit(let t):
                m.recordEmitted(t)
                last = t
            case .copy(let n):
                for _ in 0 ..< n where copyAt < src.count {
                    m.recordEmitted(src[copyAt])
                    last = src[copyAt]
                    copyAt += 1
                }
            case .single:
                m.recordSingleStep()
            case .propose(let maxCount, let accepted):
                guard let p = m.propose(maxCount: maxCount) else { continue }
                cx.collect("proposed")
                let end = p.matchEnd + p.drafts.count
                try cx.assert(p.matchEnd >= 1 && end <= src.count, "span \(p.matchEnd)..<\(end) outside a \(src.count)-token draft")
                try cx.assert(Array(src[p.matchEnd ..< end]) == p.drafts, "drafts aren't the draft's tokens at \(p.matchEnd)")
                try cx.assert(src[p.matchEnd - 1] == last, "guess at \(p.matchEnd) doesn't follow the last token \(String(describing: last))")
                try cx.assert(p.drafts.count >= 2 && p.drafts.count <= min(maxCount, maxDraft), "\(p.drafts.count) tokens, cap \(min(maxCount, maxDraft))")
                if marked { try cx.assert(!p.drafts.contains(delimiter), "guess crosses a § mark: \(p.drafts)") }
                m.recordVerifyResult(accepted: min(accepted, p.drafts.count), drafted: p.drafts.count, matchEnd: p.matchEnd)
            }
        }
    }
}
