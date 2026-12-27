import Foundation

/// Where the fixed part of a prompt ends and the user's own words begin, in tokens.
///
/// Everything in `prefixTokens` is the same for every request with the same instructions, so
/// the model's state after reading it can be saved once and restored for each request.
public struct LlamaPrefixPlan: Equatable, Sendable {
    /// The tokens every request with these instructions starts with.
    public let prefixTokens: [Int32]
    /// How many tokens at the end of a prompt come from the template rather than the user
    /// (the closing tags and the start of the answer).
    public let suffixCount: Int
    /// SHA-256 of `prefixTokens` (`LlamaPrefixPlanner.tokensSHA256`): names a saved state.
    public let prefixSHA256: [UInt8]

    public init(prefixTokens: [Int32], suffixCount: Int) {
        self.prefixTokens = prefixTokens
        self.suffixCount = max(0, suffixCount)
        self.prefixSHA256 = LlamaPrefixPlanner.tokensSHA256(prefixTokens)
    }

    /// The user's own tokens inside a full prompt: what lies between the prefix and the
    /// template's ending. Prompt lookup guesses from these.
    ///
    /// Always a slice of the prompt as it was tokenized. Tokenizing the draft on its own would
    /// merge differently at the edges and give tokens the prompt doesn't contain.
    ///
    /// Nil when the prompt doesn't start with the prefix (the tokenizer merged the last prefix
    /// token with the user's first word) or is too short to hold both ends.
    public func extractDraftTokens(from fullTokens: [Int32]) -> [Int32]? {
        guard fullTokens.count >= prefixTokens.count + suffixCount,
              fullTokens.starts(with: prefixTokens)
        else { return nil }
        return Array(fullTokens[prefixTokens.count ..< fullTokens.count - suffixCount])
    }
}

/// Finds the fixed part of a prompt without knowing the chat template.
public enum LlamaPrefixPlanner {
    /// A shorter shared prefix isn't worth saving.
    public static let minimumPrefixLength = 16

    /// Renders the turns twice, with "alpha" and with "omega" in place of the user's words, and
    /// keeps the tokens the two share: the prefix from the front, the template's ending from the
    /// back. No word of the user's draft is in either render, so none can be in the plan.
    ///
    /// When the real last turn is a Fix draft between `<message>` tags, the stand-ins are
    /// wrapped the same way, so the opening tag is part of the prefix. `tokenize` must be the
    /// call the request itself uses (`add_special` and `parse_special` both on).
    ///
    /// Nil when there is no fixed part worth saving: fewer than two turns, a last turn that
    /// isn't the user's, or fewer than `minimumPrefixLength` shared tokens.
    public static func plan(
        turns: [PromptTurn],
        family: LlamaModelFamily,
        tokenize: (String) throws -> [Int32]
    ) rethrows -> LlamaPrefixPlan? {
        guard turns.count >= 2, let last = turns.last, last.role == .user else { return nil }
        let wrapped = last.content.hasPrefix("<message>\n") && last.content.hasSuffix("\n</message>")
        let head = Array(turns.dropLast())
        let alphaTurns = head + [PromptTurn(.user, wrapped ? "<message>\nalpha\n</message>" : "alpha")]
        let omegaTurns = head + [PromptTurn(.user, wrapped ? "<message>\nomega\n</message>" : "omega")]
        let a = try tokenize(LlamaChatTemplate.render(alphaTurns, family: family))
        let b = try tokenize(LlamaChatTemplate.render(omegaTurns, family: family))

        let shorter = min(a.count, b.count)
        var shared = 0
        while shared < shorter && a[shared] == b[shared] { shared += 1 }
        guard shared >= minimumPrefixLength else { return nil }

        var commonSuffix = 0
        while commonSuffix < shorter && a[a.count - 1 - commonSuffix] == b[b.count - 1 - commonSuffix] {
            commonSuffix += 1
        }
        // Leave at least one token between the two ends for the user's words.
        let suffixCount = max(0, min(commonSuffix, shorter - shared - 1))
        return LlamaPrefixPlan(prefixTokens: Array(a[..<shared]), suffixCount: suffixCount)
    }

    /// SHA-256 of a token list, each token as four little-endian bytes.
    public static func tokensSHA256(_ tokens: [Int32]) -> [UInt8] {
        var bytes = [UInt8]()
        bytes.reserveCapacity(tokens.count * 4)
        for token in tokens {
            let value = UInt32(bitPattern: token)
            bytes.append(UInt8(truncatingIfNeeded: value))
            bytes.append(UInt8(truncatingIfNeeded: value >> 8))
            bytes.append(UInt8(truncatingIfNeeded: value >> 16))
            bytes.append(UInt8(truncatingIfNeeded: value >> 24))
        }
        return IrisSHA256.hash(bytes)
    }
}

/// Everything a saved prefix state depends on. A state only restores into a session set up the
/// same way, with the same model and the same llama.cpp, after the same prefix tokens: llama.cpp
/// refuses some mismatches and silently misreads others, so every one of these is checked.
public struct LlamaSnapshotMetadata: Equatable, Sendable {
    /// `IRIS_LLAMA_ABI` of the shim that wrote the state.
    public var abiVersion: UInt32
    /// The pinned llama.cpp commit.
    public var llamaCommit: String
    /// SHA-256 of the model file, in hex.
    public var modelSHA256: String
    public var nCtx: UInt32
    /// `LlamaKVType` raw value.
    public var kvType: UInt32
    public var nRsSeq: UInt32
    public var swaFull: Bool
    public var nSeqMax: UInt32
    public var prefixTokenCount: UInt32
    /// `LlamaPrefixPlan.prefixSHA256`: 32 bytes.
    public var prefixTokensSHA256: [UInt8]

    public init(
        abiVersion: UInt32, llamaCommit: String, modelSHA256: String, nCtx: UInt32, kvType: UInt32,
        nRsSeq: UInt32, swaFull: Bool, nSeqMax: UInt32, prefixTokenCount: UInt32, prefixTokensSHA256: [UInt8]
    ) {
        self.abiVersion = abiVersion
        self.llamaCommit = llamaCommit
        self.modelSHA256 = modelSHA256
        self.nCtx = nCtx
        self.kvType = kvType
        self.nRsSeq = nRsSeq
        self.swaFull = swaFull
        self.nSeqMax = nSeqMax
        self.prefixTokenCount = prefixTokenCount
        self.prefixTokensSHA256 = prefixTokensSHA256
    }

    /// The metadata for `prefix` saved from a session built to `context`.
    public init(
        abiVersion: UInt32, llamaCommit: String, modelSHA256: String,
        context: LlamaContextPlan, prefix: LlamaPrefixPlan
    ) {
        self.init(
            abiVersion: abiVersion, llamaCommit: llamaCommit, modelSHA256: modelSHA256,
            nCtx: UInt32(clamping: context.nCtx), kvType: UInt32(clamping: context.kvType.rawValue),
            nRsSeq: UInt32(clamping: context.nRsSeq), swaFull: context.swaFull,
            nSeqMax: UInt32(clamping: context.nSeqMax),
            prefixTokenCount: UInt32(clamping: prefix.prefixTokens.count),
            prefixTokensSHA256: prefix.prefixSHA256)
    }
}

/// How saved prefix states are filed on this machine.
///
/// On the processor, Qwen 3.5's state after a prompt is the same bytes whatever the session's
/// context size and slot count. So it is always filed under the size and slots the session started
/// with: a long draft, the shrink after it, or a machine that gave up slots for lack of memory
/// finds the same file. Files older versions saved at the starting size are those same files, in
/// both directions. It is saved during the first answer that read it, before the next tone can
/// take its slot.
///
/// A graphics card (reading a state back crosses the bus) and Gemma 4 (its sliding window depends
/// on the session) keep one file per context size, for that exact slot count, saved once quiet.
public struct LlamaSnapshotFiling: Equatable, Sendable {
    /// Saved during its first answer, and good for every context size and slot count.
    public let anySession: Bool
    private let startingNCtx: Int
    private let startingSlots: Int

    public init(family: LlamaModelFamily, usingGPU: Bool, startingNCtx: Int, startingSlots: Int) {
        anySession = family == .qwen35 && !usingGPU
        self.startingNCtx = startingNCtx
        self.startingSlots = startingSlots
    }

    /// The context size in the file's name and header, for a session that has `active` now.
    public func nCtx(active: Int) -> UInt32 { UInt32(clamping: anySession ? startingNCtx : active) }

    /// The sequence count in the file's header, for a session that has `activeSlots` now.
    public func nSeqMax(activeSlots: Int) -> UInt32 { UInt32(clamping: 1 + (anySession ? startingSlots : activeSlots)) }
}

/// The `IRS1` file a saved prefix state is kept in on disk: a header naming everything the
/// state depends on, then the state itself, with a checksum.
///
/// Layout, every integer little-endian:
///
///     "IRS1"
///     u32 abiVersion
///     u32 length, bytes   llamaCommit (UTF-8)
///     u32 length, bytes   modelSHA256 (UTF-8)
///     u32 nCtx   u32 kvType   u32 nRsSeq   u8 swaFull   u32 nSeqMax
///     u32 prefixTokenCount
///     32 bytes            prefixTokensSHA256
///     u64 blobLength
///     32 bytes            SHA-256 of the blob
///     blob
public enum LlamaSnapshotEnvelope {
    public static let magic: [UInt8] = [0x49, 0x52, 0x53, 0x31]  // "IRS1"

    /// The file's bytes for `blob` saved under `metadata`.
    /// Callers with a native C SHA-256 implementation (e.g. `iris_sha256`) may pass `hash` to
    /// accelerate checksum computation without changing the `IRS1` wire format.
    public static func encode(
        metadata: LlamaSnapshotMetadata,
        blob: Data,
        hash: (UnsafeRawBufferPointer) -> [UInt8] = IrisSHA256.hash
    ) -> Data {
        var out = Data(header(metadata))
        out.reserveCapacity(out.count + 8 + IrisSHA256.digestLength + blob.count)
        appendLE(UInt64(blob.count), to: &out)
        out.append(contentsOf: blob.withUnsafeBytes { hash($0) })
        out.append(blob)
        return out
    }

    /// Zero-copy decode: verifies the header, length, and checksum in place and returns a `Data`
    /// slice pointing directly into `data` (preserving `data`'s backing storage with zero copy;
    /// callers must use `withUnsafeBytes` / `startIndex` rather than assuming `startIndex == 0`).
    /// With `anySlotCount` the file may come from a session with any `nSeqMax`
    /// (`LlamaSnapshotFiling.anySession`); everything else must still match.
    public static func decodeSlice(
        _ data: Data,
        expected: LlamaSnapshotMetadata,
        anySlotCount: Bool = false,
        hash: (UnsafeRawBufferPointer) -> [UInt8] = IrisSHA256.hash
    ) -> Data? {
        guard expected.prefixTokensSHA256.count == IrisSHA256.digestLength else { return nil }
        var want = header(expected)
        let fixed = want.count + 8 + IrisSHA256.digestLength
        guard data.count >= fixed else { return nil }
        let start = data.startIndex
        if anySlotCount {
            // nSeqMax is the u32 before the header's last two fields (prefixTokenCount, its hash).
            let slots = want.count - IrisSHA256.digestLength - 8 ..< want.count - IrisSHA256.digestLength - 4
            want.replaceSubrange(slots, with: data[start + slots.lowerBound ..< start + slots.upperBound])
        }
        guard data[start ..< start + want.count].elementsEqual(want) else { return nil }

        var blobLength: UInt64 = 0
        for offset in 0 ..< 8 {
            blobLength |= UInt64(data[start + want.count + offset]) << UInt64(8 * offset)
        }
        guard blobLength == UInt64(data.count - fixed) else { return nil }

        let digestStart = start + want.count + 8
        let blobStart = digestStart + IrisSHA256.digestLength
        let blobSlice = data[blobStart ..< data.endIndex]
        let actualDigest = blobSlice.withUnsafeBytes { hash($0) }
        guard data[digestStart ..< blobStart].elementsEqual(actualDigest) else { return nil }
        return blobSlice
    }

    /// The state inside a file, or nil unless every part of it is what `expected` asks for: the
    /// magic, each field, the prefix fingerprint, the length and the checksum. Nil means the file
    /// is damaged, cut short, or was written for a different setup; the caller deletes it and
    /// fills the prefix again. Never traps, whatever the bytes are.
    ///
    /// Validates the checksum in place before copying into a zero-based `Data` (`startIndex == 0`).
    /// Callers that only read via `withUnsafeBytes` (such as `PrefixSnapshotStore`) can call
    /// `decodeSlice` to avoid the copy completely.
    public static func decode(
        _ data: Data,
        expected: LlamaSnapshotMetadata,
        hash: (UnsafeRawBufferPointer) -> [UInt8] = IrisSHA256.hash
    ) -> Data? {
        decodeSlice(data, expected: expected, hash: hash).map { Data($0) }
    }

    /// Everything before the blob's length: fully determined by the metadata, so reading a file
    /// is comparing its first bytes with these.
    private static func header(_ metadata: LlamaSnapshotMetadata) -> [UInt8] {
        var out = Data(magic)
        appendLE(metadata.abiVersion, to: &out)
        appendString(metadata.llamaCommit, to: &out)
        appendString(metadata.modelSHA256, to: &out)
        appendLE(metadata.nCtx, to: &out)
        appendLE(metadata.kvType, to: &out)
        appendLE(metadata.nRsSeq, to: &out)
        out.append(metadata.swaFull ? 1 : 0)
        appendLE(metadata.nSeqMax, to: &out)
        appendLE(metadata.prefixTokenCount, to: &out)
        // Always 32 bytes on disk; a fingerprint of any other length can't match on read.
        var digest = Array(metadata.prefixTokensSHA256.prefix(IrisSHA256.digestLength))
        digest.append(contentsOf: [UInt8](repeating: 0, count: IrisSHA256.digestLength - digest.count))
        out.append(contentsOf: digest)
        return Array(out)
    }

    private static func appendLE<T: FixedWidthInteger>(_ value: T, to out: inout Data) {
        var remaining = value
        for _ in 0 ..< MemoryLayout<T>.size {
            out.append(UInt8(truncatingIfNeeded: remaining))
            remaining >>= 8
        }
    }

    private static func appendString(_ string: String, to out: inout Data) {
        let bytes = Array(string.utf8)
        appendLE(UInt32(clamping: bytes.count), to: &out)
        out.append(contentsOf: bytes)
    }
}

/// Saved prefix states kept in memory, least recently used out first, never more than
/// `maxBytes` in total.
public struct SnapshotLRUCache<Key: Hashable & Sendable>: Sendable {
    /// The most bytes held at once (`LlamaContextPlan.snapshotRamBytes`).
    public let maxBytes: Int
    /// Bytes held now.
    public private(set) var totalBytes = 0
    private var blobs: [Key: Data] = [:]
    /// Least recently used first.
    private var order: [Key] = []

    public init(maxBytes: Int) {
        self.maxBytes = max(0, maxBytes)
    }

    public var count: Int { blobs.count }

    /// The keys held, least recently used first.
    public var keysByRecency: [Key] { order }

    /// The state saved under `key`, which becomes the most recently used.
    public mutating func get(_ key: Key) -> Data? {
        guard let blob = blobs[key] else { return nil }
        touch(key)
        return blob
    }

    /// Saves `blob` under `key` as the most recently used, dropping the least recently used
    /// states until it fits. A blob bigger than the whole cache is not kept (it lives on disk
    /// only): nothing is dropped for it, and the answer is false.
    @discardableResult
    public mutating func put(_ key: Key, _ blob: Data) -> Bool {
        guard blob.count <= maxBytes else { return false }
        remove(key)
        while totalBytes + blob.count > maxBytes, let oldest = order.first {
            remove(oldest)
        }
        blobs[key] = blob
        order.append(key)
        totalBytes += blob.count
        return true
    }

    /// Drops the state saved under `key`, returning it if there was one.
    @discardableResult
    public mutating func remove(_ key: Key) -> Data? {
        guard let blob = blobs.removeValue(forKey: key) else { return nil }
        if let index = order.firstIndex(of: key) { order.remove(at: index) }
        totalBytes -= blob.count
        return blob
    }

    public mutating func clear() {
        blobs.removeAll()
        order.removeAll()
        totalBytes = 0
    }

    private mutating func touch(_ key: Key) {
        guard order.last != key, let index = order.firstIndex(of: key) else { return }
        order.remove(at: index)
        order.append(key)
    }
}
