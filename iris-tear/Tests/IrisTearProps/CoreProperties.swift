import Foundation
import IrisCore
import TearPBT
import TearPBTSwiftTesting
import Testing

// History-free rules of Iris's pure Swift code, checked for every generated input. Inputs are
// built from small alphabets of the things each rule cares about, so collisions happen often.

/// Builds text from tokens drawn from `alphabet`.
func text(_ alphabet: [String], maxLength: Int = 12) -> Gen<String> {
    Gen.array(Gen.constantFrom(alphabet), maxLength: maxLength).map { $0.joined() }
}

/// Things the Protector masks, things that look like its placeholders, and plain text around them.
let protectAlphabet = [
    "@ann", "#dev", "`make`", "```\nx\n```", "https://a.io/x", ":tada:", "bo@x.io", "<@U1>",
    "{{1}}", "{{2}}", "{{", "}}", "{", "}", "1", " ", "hi", "é", ".", ",", "§", "Iris", "\n",
]

@Test(.tearProperty())
func maskThenRestoreGivesTheDraftBack() throws {
    try checkProperty(Gen.tuple(text(protectAlphabet), Gen.bool())) { cx, input in
        let (draft, glossary) = input
        let protector = Protector(glossary: glossary ? ["Iris", "1"] : [])
        let masked = protector.mask(draft)
        cx.collect(masked.originals.isEmpty ? "nothing masked" : "masked")
        let back = try protector.restore(masked.text, from: masked)
        try cx.assert(back == draft, "restore(mask(d)) = \(back.debugDescription), draft \(draft.debugDescription), masked \(masked.text.debugDescription) \(masked.originals)")
        try cx.assert(protector.restoringWhatsThere(masked.text, from: masked) == draft, "restoringWhatsThere differs")
    }
}

/// Sentence ends, closers, abbreviations, line breaks and spaces: what the chunker splits on.
let chunkAlphabet = [
    "Hi", "there", " ", "  ", "\t", ".", "!", "?", "…", "।", "\"", ")", "’", "\n", "\r\n", "\n\n",
    "Dr.", "e.g.", "a", "OK", "x",
]

@Test(.tearProperty())
func chunkerIsLossless() throws {
    try checkProperty(text(chunkAlphabet, maxLength: 30)) { cx, draft in
        let chunks = FixChunker.split(draft)
        cx.collect(chunks.count >= 2 ? "several chunks" : "one chunk")
        try cx.assert(FixChunker.reconstruct(chunks) == draft, "split is lossy")
        try cx.assert(chunks.count <= FixChunker.maxChunks, "\(chunks.count) chunks")
        for c in chunks {
            let core = c.core.unicodeScalars
            try cx.assert(!core.contains { $0 == "\n" || $0 == "\r" }, "core has a line break: \(c.core.debugDescription)")
            try cx.assert(core.first.map { $0 != " " && $0 != "\t" } ?? true, "core starts with space: \(c.core.debugDescription)")
            try cx.assert(core.last.map { $0 != " " && $0 != "\t" } ?? true, "core ends with space: \(c.core.debugDescription)")
        }
        let windows = FixChunker.splitWindows(draft, maxChunks: 2, maxChars: 0)
        try cx.assert(windows.map(\.raw).joined() == draft, "windows are lossy")
        for w in windows { try cx.assert(FixChunker.reconstruct(w.chunks) == w.raw, "window chunks don't rebuild its raw") }
    }
}

let diffAlphabet = ["it's", "its", "the", "cat", " ", "  ", "\n", ".", ",", "{{1}}", "é", "e\u{301}", "👍🏽", "don’t"]

@Test(.tearProperty())
func diffSidesRejoinToTheirTexts() throws {
    try checkProperty(Gen.tuple(text(diffAlphabet), text(diffAlphabet))) { cx, pair in
        let (old, new) = pair
        let segs = WordDiff.diff(old, new)
        var oldSide = "", newSide = ""
        for s in segs {
            switch s {
            case .same(let t): oldSide += t; newSide += t
            case .removed(let t): oldSide += t
            case .added(let t): newSide += t
            }
        }
        cx.collect(old == new ? "equal" : "different")
        try cx.assert(oldSide == old, "old side \(oldSide.debugDescription) != \(old.debugDescription)")
        try cx.assert(newSide == new, "new side \(newSide.debugDescription) != \(new.debugDescription)")
    }
}

@Test(.tearProperty())
func snapshotEnvelopeRoundTripsAndRejectsDamage() throws {
    let meta = Gen.record { d in
        LlamaSnapshotMetadata(
            abiVersion: UInt32(try d.draw(.int(in: 0...3))), llamaCommit: try d.draw(.string(maxLength: 4)),
            modelSHA256: try d.draw(.string(maxLength: 4, charset: .alphanumeric)), nCtx: UInt32(try d.draw(.int(in: 0...3))),
            kvType: 1, nRsSeq: 1, swaFull: try d.draw(.bool()), nSeqMax: 1,
            prefixTokenCount: UInt32(try d.draw(.int(in: 0...3))),
            prefixTokensSHA256: [UInt8](repeating: UInt8(try d.draw(.int(in: 0...2))), count: 32))
    }
    try checkProperty(Gen.tuple(meta, Gen.bytes(maxLength: 12), Gen.int(in: 0...200), Gen.int(in: 1...255))) { cx, input in
        let (m, blob, at, xor) = input
        let file = LlamaSnapshotEnvelope.encode(metadata: m, blob: blob)
        try cx.assert(LlamaSnapshotEnvelope.decode(file, expected: m) == blob, "round trip failed")
        // A sliced Data (startIndex != 0) must decode the same.
        let sliced = (Data([0xAA]) + file).dropFirst()
        try cx.assert(LlamaSnapshotEnvelope.decode(sliced, expected: m) == blob, "sliced decode failed")
        // Any flipped byte or cut makes it unreadable, never a wrong blob or a trap.
        var damaged = file
        let i = at % file.count
        damaged[i] ^= UInt8(xor)
        try cx.assert(LlamaSnapshotEnvelope.decode(damaged, expected: m) == nil, "flipped byte \(i) still decodes")
        try cx.assert(LlamaSnapshotEnvelope.decode(file.prefix(i), expected: m) == nil, "cut at \(i) still decodes")
    }
}
