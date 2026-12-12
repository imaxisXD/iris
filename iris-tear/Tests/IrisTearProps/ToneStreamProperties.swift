import Foundation
@testable import IrisCore
import TearPBT
import TearPBTSwiftTesting
import Testing

// A tone streams through `Rewriter`'s fast path (`StreamingPartialPipeline`): once the answer is
// past its first 64 bytes it appends each delta instead of cleaning the whole output again. Every
// partial a person sees must still be what the slow path gives for the output so far: clean it
// (`Rewriter.answer`), then put the protected pieces back. The generator here is a stand-in that
// streams pieces tear picks; the partials are checked against every prefix the stream passed.

/// A stand-in model that streams the same pieces on every attempt.
struct ScriptedGenerator: TextGenerator {
    let pieces: [String]
    func stream(_ turns: [PromptTurn], temperature: Float, maxTokens: Int, cacheKey: String?,
                logitBiases: [(Int, Float)], sectionTokenId: Int?) -> AsyncThrowingStream<TextStreamEvent, Error> {
        AsyncThrowingStream { c in
            for p in pieces { c.yield(.text(p)) }
            c.finish()
        }
    }
}

/// What a tone's output is made of: long plain runs (to pass 64 bytes), placeholders and their
/// halves, whitespace of every kind, wrappers the cleaner strips (labels, preambles, quotes,
/// fences, reasoning tags) and non-ASCII.
let tonePieces = [
    "Thanks for the quick update on the release plan for today", " ", "  ", "\n", "\t", "\u{00A0}", "\u{2003}", "\u{3000}", "x\u{00A0} ",
    "{{1}}", "{{2}}", "{{", "1}}", "Friendly:", "Output:", "\"", "“", "”", "```", "<", "think>", "</think>",
    "<end_of_turn>", "é", ".", "ok", "**Friendly:**",
]

@Test(.tearProperty())
func toneStreamPartialsMatchTheSlowPath() async throws {
    let draft = "thx @ann for the update on `make build` today"
    let mode = Mode.friendly
    let pieces = Gen.array(Gen.frequency([
        (weight: 3, gen: Gen.constantFrom(tonePieces)),
        (weight: 2, gen: Gen.constant(tonePieces[0])),
    ]), minLength: 1, maxLength: 10)
    try await checkPropertyAsync(pieces) { cx, pieces in
        let rewriter = Rewriter(generator: ScriptedGenerator(pieces: pieces), timeLimitScale: 1, partialIntervalMs: 0)
        let masked = rewriter.protector.mask(draft)
        var prefix = ""
        var allowed: [String] = []
        for p in pieces {
            prefix += p
            allowed.append(rewriter.protector.restoringWhatsThere(
                Rewriter.answer(in: prefix, mode: mode, draft: draft), from: masked))
        }
        var partials: [String] = []
        do {
            for try await event in rewriter.run(draft, mode: mode) {
                if case .partial(let s) = event { partials.append(s) }
            }
        } catch {}  // an answer the guard turns down still streamed its partials
        cx.collect(pieces.joined().utf8.count >= 64 ? "past 64 bytes" : "short")
        for s in partials {
            try cx.assert(allowed.contains(s),
                          "partial \(s.debugDescription) is no prefix's slow-path answer; stream \(pieces.map(\.debugDescription)); partial sizes \(partials.map(\.utf8.count)), allowed sizes \(allowed.map(\.utf8.count))")
        }
    }
}
