import Foundation
#if canImport(CryptoKit)
import CryptoKit
#elseif os(Windows)
import WinSDK
#endif

/// SHA-256 (FIPS 180-4) in plain Swift.
///
/// `IrisCore` builds on Windows with nothing but Foundation, so it can't use CryptoKit or
/// CommonCrypto. The in-process llama runtime needs a digest in three places: the chat template
/// guard, the prefix token fingerprint, and the `IRS1` snapshot file. Feed it in pieces with
/// `update`, or use the one-shot `hash` helpers.
public struct IrisSHA256: Sendable {
    /// Bytes in a digest.
    public static let digestLength = 32

    private var state: [UInt32] = [
        0x6a09_e667, 0xbb67_ae85, 0x3c6e_f372, 0xa54f_f53a,
        0x510e_527f, 0x9b05_688c, 0x1f83_d9ab, 0x5be0_cd19,
    ]
    /// Bytes not yet hashed: always fewer than one 64-byte block.
    private var pending: [UInt8] = []
    private var byteCount: UInt64 = 0

    public init() {
        pending.reserveCapacity(64)
    }

    public mutating func update(_ bytes: UnsafeRawBufferPointer) {
        guard bytes.count > 0 else { return }
        byteCount &+= UInt64(bytes.count)
        var offset = 0
        if !pending.isEmpty {
            let take = min(64 - pending.count, bytes.count)
            pending.append(contentsOf: UnsafeRawBufferPointer(rebasing: bytes[0 ..< take]))
            offset = take
            if pending.count == 64 {
                var next = state
                pending.withUnsafeBytes { Self.compress(&next, $0, blocks: 1) }
                state = next
                pending.removeAll(keepingCapacity: true)
            }
        }
        let blocks = (bytes.count - offset) / 64
        if blocks > 0 {
            let whole = UnsafeRawBufferPointer(rebasing: bytes[offset ..< offset + blocks * 64])
            Self.compress(&state, whole, blocks: blocks)
            offset += blocks * 64
        }
        if offset < bytes.count {
            pending.append(contentsOf: UnsafeRawBufferPointer(rebasing: bytes[offset...]))
        }
    }

    public mutating func update(_ bytes: [UInt8]) {
        bytes.withUnsafeBytes { update($0) }
    }

    public mutating func update(_ data: Data) {
        data.withUnsafeBytes { update($0) }
    }

    /// The digest of everything fed so far. The hasher can keep taking bytes afterwards.
    public func finalize() -> [UInt8] {
        let bitCount = byteCount &* 8
        var tail = pending
        tail.append(0x80)
        while tail.count % 64 != 56 { tail.append(0) }
        for shift in stride(from: 56, through: 0, by: -8) {
            tail.append(UInt8(truncatingIfNeeded: bitCount >> UInt64(shift)))
        }
        var final = state
        tail.withUnsafeBytes { Self.compress(&final, $0, blocks: tail.count / 64) }
        var digest = [UInt8]()
        digest.reserveCapacity(Self.digestLength)
        for word in final {
            digest.append(UInt8(truncatingIfNeeded: word >> 24))
            digest.append(UInt8(truncatingIfNeeded: word >> 16))
            digest.append(UInt8(truncatingIfNeeded: word >> 8))
            digest.append(UInt8(truncatingIfNeeded: word))
        }
        return digest
    }

    public static func hash(_ buffer: UnsafeRawBufferPointer) -> [UInt8] {
        var hasher = IrisSHA256()
        hasher.update(buffer)
        return hasher.finalize()
    }

    public static func hash(_ bytes: [UInt8]) -> [UInt8] {
        bytes.withUnsafeBytes { hash($0) }
    }

    public static func hash(_ data: Data) -> [UInt8] {
        data.withUnsafeBytes { hash($0) }
    }

    /// Lowercase hex, two characters per byte.
    public static func hex(_ bytes: [UInt8]) -> String {
        let digits = Array("0123456789abcdef".utf8)
        var out = [UInt8]()
        out.reserveCapacity(bytes.count * 2)
        for byte in bytes {
            out.append(digits[Int(byte >> 4)])
            out.append(digits[Int(byte & 0x0f)])
        }
        return String(decoding: out, as: UTF8.self)
    }

    /// Streams a regular file (following symlinks) in 8 MB chunks and returns its lowercase
    /// SHA-256 hex digest. Uses CryptoKit on Apple platforms, bcrypt.dll on Windows (falling
    /// back to plain Swift), and plain Swift on Linux. Throws on missing/unreadable paths,
    /// directories, or task cancellation.
    public static func hashFile(at url: URL) throws -> String {
        let resolved = url.resolvingSymlinksInPath()
        let attrs = try FileManager.default.attributesOfItem(atPath: resolved.path)
        guard (attrs[.type] as? FileAttributeType) == .typeRegular else {
            throw CocoaError(.fileReadUnknown)
        }
        let handle = try FileHandle(forReadingFrom: resolved)
        defer { try? handle.close() }

        #if canImport(CryptoKit)
        var hasher = SHA256()
        while true {
            try Task.checkCancellation()
            let more = try autoreleasepool { () -> Bool in
                guard let chunk = try handle.read(upToCount: 8 << 20), !chunk.isEmpty else { return false }
                hasher.update(data: chunk)
                return true
            }
            if !more { break }
        }
        return hex(Array(hasher.finalize()))
        #elseif os(Windows)
        if let digest = try? hashFileWindowsBCrypt(handle: handle) {
            return hex(digest)
        }
        try handle.seek(toOffset: 0)
        return try hashFilePureSwift(handle: handle)
        #else
        return try hashFilePureSwift(handle: handle)
        #endif
    }

    private static func hashFilePureSwift(handle: FileHandle) throws -> String {
        var hasher = IrisSHA256()
        while true {
            try Task.checkCancellation()
            guard let chunk = try handle.read(upToCount: 8 << 20), !chunk.isEmpty else { break }
            hasher.update(chunk)
        }
        return hex(hasher.finalize())
    }

    #if os(Windows)
    /// Uses Windows CNG (`bcrypt.dll`) for hardware-accelerated SHA-256 without spawning a
    /// subprocess (unlike `certutil`, which also fails on 0-byte files).
    private static func hashFileWindowsBCrypt(handle: FileHandle) throws -> [UInt8]? {
        guard let mod = LoadLibraryA("bcrypt.dll") else { return nil }
        defer { FreeLibrary(mod) }
        typealias OpenAlgFn = @convention(c) (
            UnsafeMutablePointer<UnsafeMutableRawPointer?>?,
            UnsafePointer<UInt16>?,
            UnsafePointer<UInt16>?,
            UInt32
        ) -> Int32
        typealias CloseAlgFn = @convention(c) (UnsafeMutableRawPointer?, UInt32) -> Int32
        typealias CreateHashFn = @convention(c) (
            UnsafeMutableRawPointer?,
            UnsafeMutablePointer<UnsafeMutableRawPointer?>?,
            UnsafeMutablePointer<UInt8>?,
            UInt32,
            UnsafeMutablePointer<UInt8>?,
            UInt32,
            UInt32
        ) -> Int32
        typealias HashDataFn = @convention(c) (
            UnsafeMutableRawPointer?,
            UnsafePointer<UInt8>?,
            UInt32,
            UInt32
        ) -> Int32
        typealias FinishHashFn = @convention(c) (
            UnsafeMutableRawPointer?,
            UnsafeMutablePointer<UInt8>?,
            UInt32,
            UInt32
        ) -> Int32
        typealias DestroyHashFn = @convention(c) (UnsafeMutableRawPointer?) -> Int32

        guard let sOpen = GetProcAddress(mod, "BCryptOpenAlgorithmProvider"),
              let sClose = GetProcAddress(mod, "BCryptCloseAlgorithmProvider"),
              let sCreate = GetProcAddress(mod, "BCryptCreateHash"),
              let sHash = GetProcAddress(mod, "BCryptHashData"),
              let sFinish = GetProcAddress(mod, "BCryptFinishHash"),
              let sDestroy = GetProcAddress(mod, "BCryptDestroyHash")
        else { return nil }

        let openAlg = unsafeBitCast(sOpen, to: OpenAlgFn.self)
        let closeAlg = unsafeBitCast(sClose, to: CloseAlgFn.self)
        let createHash = unsafeBitCast(sCreate, to: CreateHashFn.self)
        let hashData = unsafeBitCast(sHash, to: HashDataFn.self)
        let finishHash = unsafeBitCast(sFinish, to: FinishHashFn.self)
        let destroyHash = unsafeBitCast(sDestroy, to: DestroyHashFn.self)

        var alg: UnsafeMutableRawPointer?
        let algName: [UInt16] = Array("SHA256".utf16) + [0]
        guard openAlg(&alg, algName, nil, 0) >= 0, let algHandle = alg else { return nil }
        defer { _ = closeAlg(algHandle, 0) }

        var hash: UnsafeMutableRawPointer?
        guard createHash(algHandle, &hash, nil, 0, nil, 0, 0) >= 0, let hashHandle = hash else { return nil }
        defer { _ = destroyHash(hashHandle) }

        while true {
            try Task.checkCancellation()
            guard let chunk = try handle.read(upToCount: 8 << 20), !chunk.isEmpty else { break }
            let status: Int32 = chunk.withUnsafeBytes { raw in
                guard let base = raw.bindMemory(to: UInt8.self).baseAddress else { return 0 }
                return hashData(hashHandle, base, UInt32(raw.count), 0)
            }
            guard status >= 0 else { return nil }
        }
        var out = [UInt8](repeating: 0, count: digestLength)
        let status = out.withUnsafeMutableBufferPointer { buf in
            finishHash(hashHandle, buf.baseAddress, UInt32(digestLength), 0)
        }
        guard status >= 0 else { return nil }
        return out
    }
    #endif

    private static let roundConstants: [UInt32] = [
        0x428a_2f98, 0x7137_4491, 0xb5c0_fbcf, 0xe9b5_dba5, 0x3956_c25b, 0x59f1_11f1, 0x923f_82a4, 0xab1c_5ed5,
        0xd807_aa98, 0x1283_5b01, 0x2431_85be, 0x550c_7dc3, 0x72be_5d74, 0x80de_b1fe, 0x9bdc_06a7, 0xc19b_f174,
        0xe49b_69c1, 0xefbe_4786, 0x0fc1_9dc6, 0x240c_a1cc, 0x2de9_2c6f, 0x4a74_84aa, 0x5cb0_a9dc, 0x76f9_88da,
        0x983e_5152, 0xa831_c66d, 0xb003_27c8, 0xbf59_7fc7, 0xc6e0_0bf3, 0xd5a7_9147, 0x06ca_6351, 0x1429_2967,
        0x27b7_0a85, 0x2e1b_2138, 0x4d2c_6dfc, 0x5338_0d13, 0x650a_7354, 0x766a_0abb, 0x81c2_c92e, 0x9272_2c85,
        0xa2bf_e8a1, 0xa81a_664b, 0xc24b_8b70, 0xc76c_51a3, 0xd192_e819, 0xd699_0624, 0xf40e_3585, 0x106a_a070,
        0x19a4_c116, 0x1e37_6c08, 0x2748_774c, 0x34b0_bcb5, 0x391c_0cb3, 0x4ed8_aa4a, 0x5b9c_ca4f, 0x682e_6ff3,
        0x748f_82ee, 0x78a5_636f, 0x84c8_7814, 0x8cc7_0208, 0x90be_fffa, 0xa450_6ceb, 0xbef9_a3f7, 0xc671_78f2,
    ]

    @inline(__always)
    private static func rotr(_ value: UInt32, _ count: UInt32) -> UInt32 {
        (value >> count) | (value << (32 - count))
    }

    /// Folds `blocks` whole 64-byte blocks of `input` into `state`.
    private static func compress(_ state: inout [UInt32], _ input: UnsafeRawBufferPointer, blocks: Int) {
        guard blocks > 0, let raw = input.baseAddress else { return }
        var h0 = state[0], h1 = state[1], h2 = state[2], h3 = state[3]
        var h4 = state[4], h5 = state[5], h6 = state[6], h7 = state[7]
        withUnsafeTemporaryAllocation(of: UInt32.self, capacity: 64) { wBuf in
            guard let w = wBuf.baseAddress else { return }
            roundConstants.withUnsafeBufferPointer { kBuf in
                guard let k = kBuf.baseAddress else { return }
                for block in 0 ..< blocks {
                    let base = block &* 64
                    for i in 0 ..< 16 {
                        let word = raw.loadUnaligned(fromByteOffset: base &+ (i &* 4), as: UInt32.self)
                        w[i] = UInt32(bigEndian: word)
                    }
                    for i in 16 ..< 64 {
                        let x = w[i &- 15]
                        let y = w[i &- 2]
                        let s0 = rotr(x, 7) ^ rotr(x, 18) ^ (x >> 3)
                        let s1 = rotr(y, 17) ^ rotr(y, 19) ^ (y >> 10)
                        w[i] = w[i &- 16] &+ s0 &+ w[i &- 7] &+ s1
                    }
                    var a = h0, b = h1, c = h2, d = h3
                    var e = h4, f = h5, g = h6, h = h7
                    for i in 0 ..< 64 {
                        let big1 = rotr(e, 6) ^ rotr(e, 11) ^ rotr(e, 25)
                        let choose = (e & f) ^ (~e & g)
                        let t1 = h &+ big1 &+ choose &+ k[i] &+ w[i]
                        let big0 = rotr(a, 2) ^ rotr(a, 13) ^ rotr(a, 22)
                        let majority = (a & b) ^ (a & c) ^ (b & c)
                        let t2 = big0 &+ majority
                        h = g
                        g = f
                        f = e
                        e = d &+ t1
                        d = c
                        c = b
                        b = a
                        a = t1 &+ t2
                    }
                    h0 = h0 &+ a
                    h1 = h1 &+ b
                    h2 = h2 &+ c
                    h3 = h3 &+ d
                    h4 = h4 &+ e
                    h5 = h5 &+ f
                    h6 = h6 &+ g
                    h7 = h7 &+ h
                }
            }
        }
        state[0] = h0
        state[1] = h1
        state[2] = h2
        state[3] = h3
        state[4] = h4
        state[5] = h5
        state[6] = h6
        state[7] = h7
    }
}
