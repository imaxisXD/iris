import Foundation
import IrisCore
import TearHost

// MARK: - UTF8StreamAssembler

// Its doc promises: for any bytes and any way of splitting them, the pushes followed by `finish`
// give the same text as `String(decoding: allBytes, as: UTF8.self)`, holding at most 3 bytes.
// Bytes come from a small set rich in lead bytes, the narrowed second-byte ranges and bad bytes.
let utf8Bytes: [Int] = [0x41, 0x80, 0x8F, 0x90, 0x9F, 0xA0, 0xBF, 0xC0, 0xC2, 0xDF, 0xE0, 0xED, 0xEF, 0xF0, 0xF4, 0xF5, 0xFF]

public struct UTF8Action: Codable, Sendable {
    public var op: String  // "push" | "finish"
    public var bytes: [Int]?
}

public struct UTF8Reply: Codable, Sendable {
    public var pending: Int
    /// Set on finish: the stream's text and the one-shot decode of all its bytes.
    public var got: String?
    public var want: String?
    public var bytes: [Int]?
}

public final class UTF8App: TearHostApp, @unchecked Sendable {
    public typealias Snap = String
    var assembler = UTF8StreamAssembler()
    var all: [UInt8] = []
    var out = ""

    public required init(ctx: HostCtx) throws {}

    public func act(_ a: UTF8Action, ctx: HostCtx) throws -> UTF8Reply {
        if a.op == "finish" {
            out += assembler.finish()
            let reply = UTF8Reply(pending: assembler.pendingByteCount, got: out,
                                  want: String(decoding: all, as: UTF8.self), bytes: all.map(Int.init))
            all = []
            out = ""
            return reply
        }
        let bytes = (a.bytes ?? []).map { UInt8($0) }
        all += bytes
        out += assembler.push(bytes)
        return UTF8Reply(pending: assembler.pendingByteCount)
    }
}

public struct UTF8StreamModel: TearTest {
    public typealias State = Void
    public typealias Action = UTF8Action
    public init() {}

    public func info() -> TestInfo {
        TestInfo(id: "utf8-stream", description: "streamed UTF-8 decodes like the whole buffer", maxSteps: 12)
    }

    public func hosts() -> [String: AnyTearHost] { ["utf8": AnyTearHost(UTF8App.self)] }

    public func choices(_ w: World<Void>) -> [Choice<UTF8Action>] {
        [
            .generated(name: "push", gen: g.object([
                "op": g.constant("push"), "bytes": g.array(g.element(utf8Bytes), minLen: 0, maxLen: 4),
            ]), weight: 5),
            .exact(UTF8Action(op: "finish")),
        ]
    }

    public func act(_ w: inout World<Void>, _ action: UTF8Action) throws {
        _ = w.send("utf8", action)
    }

    public func reply(_ w: inout World<Void>, _ sent: Sent, _ reply: JSONValue) throws {
        let r = try decodeJSON(reply, as: UTF8Reply.self)
        try assert(r.pending <= 3, "holds-at-most-3", "holding \(r.pending) bytes")
        if let got = r.got, let want = r.want, got != want {
            throw TestFailure.mismatch("stream-equals-one-shot",
                                       expected: Array(want.unicodeScalars).map { String($0.value, radix: 16) },
                                       observed: Array(got.unicodeScalars).map { String($0.value, radix: 16) })
        }
    }
}

// MARK: - SnapshotLRUCache

// Saved prefix states in memory, least recently used out first, never more than maxBytes. The
// test checks what the cache itself shows: its byte total against the blobs it says it holds, the
// cap, that a fitting put is held and most recent, that get moves a key to the end.
public struct CacheAction: Codable, Sendable {
    public var op: String  // put | get | remove
    public var key: Int
    public var size: Int?
}

public struct CacheReply: Codable, Sendable {
    public var op: String
    public var key: Int
    public var ok: Bool
    public var keys: [Int]
    public var total: Int
    public var heldSum: Int
    public var max: Int
}

public final class CacheApp: TearHostApp, @unchecked Sendable {
    public typealias Snap = String
    static let maxBytes = 10
    var cache = SnapshotLRUCache<Int>(maxBytes: CacheApp.maxBytes)

    public required init(ctx: HostCtx) throws {}

    public func act(_ a: CacheAction, ctx: HostCtx) throws -> CacheReply {
        var ok = false
        switch a.op {
        case "put": ok = cache.put(a.key, Data(repeating: UInt8(a.key), count: a.size ?? 0))
        case "get": ok = cache.get(a.key) != nil
        default: ok = cache.remove(a.key) != nil
        }
        // Read every held blob without touching recency: copy the cache first.
        var probe = cache
        let held = cache.keysByRecency.map { probe.get($0)?.count ?? -1 }
        return CacheReply(op: a.op, key: a.key, ok: ok, keys: cache.keysByRecency, total: cache.totalBytes,
                          heldSum: held.reduce(0, +), max: cache.maxBytes)
    }
}

public struct SnapshotCacheModel: TearTest {
    public typealias State = Void
    public typealias Action = CacheAction
    public init() {}

    public func info() -> TestInfo {
        TestInfo(id: "snapshot-lru", description: "SnapshotLRUCache keeps its byte budget and recency", maxSteps: 14)
    }

    public func hosts() -> [String: AnyTearHost] { ["cache": AnyTearHost(CacheApp.self)] }

    public func choices(_ w: World<Void>) -> [Choice<CacheAction>] {
        [
            .generated(name: "put", gen: g.object(["op": g.constant("put"), "key": g.int(0, 3), "size": g.int(0, 12)]), weight: 3),
            .generated(name: "get", gen: g.object(["op": g.constant("get"), "key": g.int(0, 3)])),
            .generated(name: "remove", gen: g.object(["op": g.constant("remove"), "key": g.int(0, 3)])),
        ]
    }

    public func act(_ w: inout World<Void>, _ action: CacheAction) throws {
        _ = w.send("cache", action)
    }

    public func reply(_ w: inout World<Void>, _ sent: Sent, _ reply: JSONValue) throws {
        let action = try sent.decode(CacheAction.self)
        let r = try decodeJSON(reply, as: CacheReply.self)
        try assert(r.total == r.heldSum, "total-is-sum-of-held", "total \(r.total), held blobs sum to \(r.heldSum)")
        try assert(r.total <= r.max, "within-budget", "total \(r.total) > \(r.max)")
        try assert(Set(r.keys).count == r.keys.count, "keys-unique", "\(r.keys)")
        if action.op == "put" {
            let fits = (action.size ?? 0) <= r.max
            try assert(r.ok == fits, "put-answer", "put size \(action.size ?? 0) answered \(r.ok)")
            if fits { try assert(r.keys.last == action.key, "put-is-most-recent", "\(r.keys)") }
        }
        if action.op == "get", r.ok { try assert(r.keys.last == action.key, "get-touches", "\(r.keys)") }
        if action.op == "remove" { try assert(!r.keys.contains(action.key), "remove-drops", "\(r.keys)") }
    }
}
