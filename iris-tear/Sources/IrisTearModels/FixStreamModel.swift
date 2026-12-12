import Foundation
import IrisCore
import TearHost

// `FixEditStreamParser` reads the Fix model's stream (`✓`, `§k <text>` lines, or one plain chunk).
// Its doc promises the outcome doesn't depend on where the tokens split, and that a partial shown
// while streaming never flashes a raw `§` or `✓`. The oracle is the same parser fed the whole
// stream in one piece; no state is kept in the test.

/// The drafts a stream is about: several chunks (marked `§k` mode) and one chunk (plain mode).
let fixDrafts = ["I has a cat. He go home.\nOk then.", "i has a cat"]

/// Fragments the Fix model's tokens are made of.
let fixPieces = [
    "§1 ", "§2 ", "§3 ", "§0 ", "§", "1", "2", " ", "\n", "\r\n", "✓",
    "I have a cat.", "He goes home.", "Ok then.", "i have a cat", "x",
]

public struct FixAction: Codable, Sendable {
    public var op: String  // "feed" | "finish"
    public var pieces: [String]?
    public var truncated: Bool?
    /// On finish: which draft the next stream is about.
    public var next: Int?
}

public struct FixReply: Codable, Sendable {
    public var draft: String
    public var partial: String?
    public var raw: String
    /// On finish: the outcome streamed piece by piece, and fed whole.
    public var got: String?
    public var want: String?
}

func describe(_ o: FixEditStreamParser.Outcome) -> String {
    switch o {
    case .clean: "clean"
    case .malformed: "malformed"
    case .edited(let s, let n): "edited(\(n)): \(s)"
    }
}

public final class FixStreamApp: TearHostApp, @unchecked Sendable {
    public typealias Snap = String
    var draft = fixDrafts[0]
    var parser: FixEditStreamParser
    var raw = ""

    static func parser(for draft: String) -> FixEditStreamParser {
        let chunks = FixChunker.split(draft)
        return FixEditStreamParser(original: draft, chunks: chunks, marked: chunks.count >= 2)
    }

    public required init(ctx: HostCtx) throws {
        parser = Self.parser(for: draft)
    }

    public func act(_ a: FixAction, ctx: HostCtx) throws -> FixReply {
        if a.op == "finish" {
            let truncated = a.truncated ?? false
            let got = parser.finish(wasTruncated: truncated)
            var whole = Self.parser(for: draft)
            _ = whole.append(raw)
            let want = whole.finish(wasTruncated: truncated)
            let reply = FixReply(draft: draft, partial: nil, raw: raw, got: describe(got), want: describe(want))
            draft = fixDrafts[(a.next ?? 0) % fixDrafts.count]
            parser = Self.parser(for: draft)
            raw = ""
            return reply
        }
        var partial: String?
        for piece in a.pieces ?? [] {
            raw += piece
            if let p = parser.append(piece) { partial = p }
        }
        return FixReply(draft: draft, partial: partial, raw: raw)
    }
}

public struct FixStreamModel: TearTest {
    public typealias State = Void
    public typealias Action = FixAction
    public init() {}

    public func info() -> TestInfo {
        TestInfo(id: "fix-stream", description: "the Fix stream parser doesn't depend on token splits", maxSteps: 12)
    }

    public func hosts() -> [String: AnyTearHost] { ["fix": AnyTearHost(FixStreamApp.self)] }

    public func choices(_ w: World<Void>) -> [Choice<FixAction>] {
        [
            .generated(name: "feed", gen: g.object([
                "op": g.constant("feed"), "pieces": g.array(g.element(fixPieces), minLen: 1, maxLen: 3),
            ]), weight: 4),
            .generated(name: "finish", gen: g.object([
                "op": g.constant("finish"), "truncated": g.bool(), "next": g.int(0, 1),
            ])),
        ]
    }

    public func act(_ w: inout World<Void>, _ action: FixAction) throws {
        _ = w.send("fix", action)
    }

    public func reply(_ w: inout World<Void>, _ sent: Sent, _ reply: JSONValue) throws {
        let r = try decodeJSON(reply, as: FixReply.self)
        if let p = r.partial {
            try assert(!FixEditStreamParser.containsProtocolMarker(p), "partial-has-no-markers",
                       "partial \(p.debugDescription) for stream \(r.raw.debugDescription)")
        }
        if let got = r.got, let want = r.want, got != want {
            throw TestFailure.mismatch("split-invariant", expected: want, observed: got)
        }
    }
}
