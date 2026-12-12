import Foundation
import IrisCore
import TearHost

// `Protector.StreamRestorer` turns the model's streaming output, which holds `{{n}}` placeholders,
// back into the user's text while it streams. Its promise: whatever it returns for the text so far
// is what `Protector.restoringWhatsThere` gives for that same text in one go. The two models below
// drive it the two ways the app does (Rewriter.swift): `restore(current)` with the whole text each
// tick (Fix), and `reset(to:)` + `appendDelta` (tones). The one-shot function is the oracle, so no
// state is kept in the test.

/// Pieces a model's tokens are cut into: whole placeholders, halves of them, digits (including
/// zero-padded forms, which `restore` accepts), braces and plain text.
let restorerPieces = ["{{1}}", "{{2}}", "{{", "{", "}", "}}", "1", "2", "0", "a", " ", "é", "{{0", "0000000000000000"]

/// Mostly the fragments a placeholder is cut into, so splits land inside placeholders often.
let restorerPiece = g.frequency(
    (4, g.element(["{", "{{", "}", "}}", "1", "2"])),
    (1, g.element(restorerPieces))
)

/// One action: `op` is "grow" (append `pieces`), "rewrite" (drop the first `n` characters, as when
/// a preamble is stripped) or, for the delta model, "delta" and "reset".
public struct RestorerAction: Codable, Sendable {
    public var op: String
    public var pieces: [String]?
    public var n: Int?
}

public struct RestorerReply: Codable, Sendable, Equatable {
    public var source: String
    public var got: String
    public var want: String
    /// The text has been rewritten (not only grown) at some point in this stream.
    public var rewritten: Bool?
}

/// The masked draft both models restore against: three protected pieces, {{1}}..{{3}}.
func fixtureMasked() -> (Protector, Protector.Masked) {
    let protector = Protector()
    let masked = protector.mask("ask @ann about `make build` in #dev today")
    return (protector, masked)
}

func applySource(_ source: inout String, _ a: RestorerAction) {
    switch a.op {
    case "rewrite":
        source = String(source.dropFirst(a.n ?? 1))
    case "chop":
        source = String(source.dropLast(a.n ?? 1))
    default:
        source += (a.pieces ?? []).joined()
    }
}

// MARK: - restore(current) — the Fix stream

public final class RestoreApp: TearHostApp, @unchecked Sendable {
    public typealias Snap = String
    let protector: Protector
    let masked: Protector.Masked
    var restorer: Protector.StreamRestorer
    var source = ""
    var rewritten = false

    public required init(ctx: HostCtx) throws {
        (protector, masked) = fixtureMasked()
        restorer = Protector.StreamRestorer(masked: masked)
    }

    public func act(_ a: RestorerAction, ctx: HostCtx) throws -> RestorerReply {
        applySource(&source, a)
        if a.op != "grow" { rewritten = true }
        let got = restorer.restore(source)
        return RestorerReply(source: source, got: got, want: protector.restoringWhatsThere(source, from: masked),
                             rewritten: rewritten)
    }
}

public struct StreamRestoreModel: TearTest {
    public typealias State = Void
    public typealias Action = RestorerAction
    public init() {}

    public func info() -> TestInfo {
        TestInfo(id: "stream-restore", description: "StreamRestorer.restore(current) matches the one-shot restore", maxSteps: 12)
    }

    public func hosts() -> [String: AnyTearHost] { ["restorer": AnyTearHost(RestoreApp.self)] }

    public func choices(_ w: World<Void>) -> [Choice<RestorerAction>] {
        [
            .generated(name: "grow", gen: g.object([
                "op": g.constant("grow"),
                "pieces": g.array(restorerPiece, minLen: 1, maxLen: 4),
            ]), weight: 4),
            .generated(name: "rewrite", gen: g.object([
                "op": g.constant("rewrite"), "n": g.int(1, 3),
            ])),
            .generated(name: "chop", gen: g.object([
                "op": g.constant("chop"), "n": g.int(1, 3),
            ])),
        ]
    }

    public func act(_ w: inout World<Void>, _ action: RestorerAction) throws {
        _ = w.send("restorer", action)
    }

    public func reply(_ w: inout World<Void>, _ sent: Sent, _ reply: JSONValue) throws {
        let r = try decodeJSON(reply, as: RestorerReply.self)
        if r.got != r.want {
            throw TestFailure.mismatch("restore-matches-one-shot", expected: r.want, observed: r.got)
        }
    }
}

// MARK: - reset(to:) + appendDelta — the tone stream

public final class DeltaApp: TearHostApp, @unchecked Sendable {
    public typealias Snap = String
    let protector: Protector
    let masked: Protector.Masked
    var restorer: Protector.StreamRestorer
    var source = ""

    public required init(ctx: HostCtx) throws {
        (protector, masked) = fixtureMasked()
        restorer = Protector.StreamRestorer(masked: masked)
    }

    public func act(_ a: RestorerAction, ctx: HostCtx) throws -> RestorerReply {
        let got: String
        switch a.op {
        case "reset":
            source = String(source.dropFirst(a.n ?? 0))
            got = restorer.reset(to: source)
        default:
            let delta = (a.pieces ?? []).joined()
            source += delta
            got = restorer.appendDelta(delta)
        }
        return RestorerReply(source: source, got: got, want: protector.restoringWhatsThere(source, from: masked))
    }
}

public struct StreamDeltaModel: TearTest {
    public typealias State = Void
    public typealias Action = RestorerAction
    public init() {}

    public func info() -> TestInfo {
        TestInfo(id: "stream-delta", description: "StreamRestorer.reset/appendDelta matches the one-shot restore", maxSteps: 12)
    }

    public func hosts() -> [String: AnyTearHost] { ["restorer": AnyTearHost(DeltaApp.self)] }

    public func choices(_ w: World<Void>) -> [Choice<RestorerAction>] {
        [
            .generated(name: "delta", gen: g.object([
                "op": g.constant("delta"),
                "pieces": g.array(restorerPiece, minLen: 0, maxLen: 4),
            ]), weight: 4),
            .generated(name: "reset", gen: g.object([
                "op": g.constant("reset"), "n": g.int(0, 2),
            ])),
        ]
    }

    public func act(_ w: inout World<Void>, _ action: RestorerAction) throws {
        _ = w.send("restorer", action)
    }

    public func reply(_ w: inout World<Void>, _ sent: Sent, _ reply: JSONValue) throws {
        let r = try decodeJSON(reply, as: RestorerReply.self)
        if r.got != r.want {
            throw TestFailure.mismatch("delta-matches-one-shot", expected: r.want, observed: r.got)
        }
    }
}

