import Foundation

/// Turns a stream of token bytes into text without ever cutting a character in half.
///
/// A model's tokens are byte strings, and one character often spans several tokens (a
/// Devanagari letter is three bytes, an emoji four). Decoding each token on its own drops or
/// mangles those characters: "मीटिंग" once came out as "मटग". This holds back only the bytes that
/// could still become a character and emits everything else at once.
///
/// - Emits the longest decodable prefix on every `push`.
/// - Holds at most 3 bytes between calls: an unfinished sequence that is still well-formed so far.
/// - Bytes that can never be valid UTF-8 (stray continuation bytes, overlong forms, surrogates,
///   values past U+10FFFF) become U+FFFD right away, one per maximal ill-formed run, exactly as
///   decoding the whole stream in one go would. It never stalls on bad input.
/// - `finish` turns a dangling unfinished sequence into one U+FFFD.
///
/// For any bytes and any way of splitting them, the pushes followed by `finish` give the same
/// text as `String(decoding: allBytes, as: UTF8.self)`.
public struct UTF8StreamAssembler: Sendable {
    /// An unfinished, so-far-valid sequence from the end of the last push: 0 to 3 bytes.
    private var pending: [UInt8] = []

    public init() {}

    /// Bytes held back, waiting for the rest of their character (0 to 3).
    public var pendingByteCount: Int { pending.count }

    public mutating func push(_ bytes: [UInt8]) -> String {
        bytes.withUnsafeBufferPointer { push($0) }
    }

    public mutating func push(_ bytes: ArraySlice<UInt8>) -> String {
        bytes.withUnsafeBufferPointer { push($0) }
    }

    public mutating func push(_ bytes: UnsafeBufferPointer<UInt8>) -> String {
        guard !bytes.isEmpty else { return "" }
        var buffer = pending
        buffer.append(contentsOf: bytes)
        let hold = Self.unfinishedTailLength(buffer)
        let cut = buffer.count - hold
        pending = Array(buffer[cut...])
        guard cut > 0 else { return "" }
        return String(decoding: buffer[..<cut], as: UTF8.self)
    }

    /// Ends the stream: an unfinished sequence can no longer complete, so it becomes U+FFFD.
    public mutating func finish() -> String {
        guard !pending.isEmpty else { return "" }
        pending.removeAll(keepingCapacity: true)
        return "\u{FFFD}"
    }

    /// Forgets any held bytes without emitting them.
    public mutating func reset() {
        pending.removeAll(keepingCapacity: true)
    }

    /// How many bytes at the end of `buffer` start a multi-byte sequence that is well-formed so
    /// far but not complete: 0 when the buffer ends on a boundary (or on bytes already known bad).
    static func unfinishedTailLength(_ buffer: [UInt8]) -> Int {
        let count = buffer.count
        var back = 1
        while back <= 3 && back <= count {
            let index = count - back
            let byte = buffer[index]
            if byte < 0x80 { return 0 }
            if byte >= 0xC0 {
                let needed = sequenceLength(lead: byte)
                // Not a lead byte at all, or the sequence is already complete (or already broken
                // by a byte this scan stepped over): nothing to wait for.
                guard needed > back else { return 0 }
                for offset in 1 ..< back {
                    let range = offset == 1 ? secondByteRange(lead: byte) : 0x80 ... 0xBF
                    if !range.contains(buffer[index + offset]) { return 0 }
                }
                return back
            }
            back += 1
        }
        // Three continuation bytes in a row, or nothing but continuation bytes: whatever
        // sequence they belong to is complete or was never valid.
        return 0
    }

    /// Bytes in the sequence a lead byte starts, or 0 for a byte that can never lead one
    /// (0xC0 and 0xC1 only make overlong forms; 0xF5 and up are past U+10FFFF).
    private static func sequenceLength(lead: UInt8) -> Int {
        switch lead {
        case 0xC2 ... 0xDF: 2
        case 0xE0 ... 0xEF: 3
        case 0xF0 ... 0xF4: 4
        default: 0
        }
    }

    /// What the byte after a lead may be. Narrower than 0x80...0xBF for four leads: E0 and F0
    /// (which would otherwise allow overlong forms), ED (surrogates) and F4 (past U+10FFFF).
    private static func secondByteRange(lead: UInt8) -> ClosedRange<UInt8> {
        switch lead {
        case 0xE0: 0xA0 ... 0xBF
        case 0xED: 0x80 ... 0x9F
        case 0xF0: 0x90 ... 0xBF
        case 0xF4: 0x80 ... 0x8F
        default: 0x80 ... 0xBF
        }
    }
}
