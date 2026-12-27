// Saved prefix states on disk: a tone's fixed prompt, read once, restored in milliseconds on
// every later launch. Only states taken at the exact end of a prompt's fixed part are saved
// (`LlamaGenerationDriver`), so a person's draft never reaches the disk.

import CIrisLlama
import Foundation
import IrisCore

/// The files under `<models>/prefix/v1-<model>-<sha8>-<kv>-<rollback>-<commit8>/`, one `IRS1`
/// envelope (`LlamaSnapshotEnvelope`) per cache key.
///
/// - Reads are synchronous (the inference worker needs the state now); writes, pruning and
///   cleanup run on a utility queue of their own, never on the worker. At most `maxWaiting`
///   states wait for the disk: with one that can't keep up, the next is simply not saved.
/// - A file that is damaged, cut short or written for another setup is deleted when read, and
///   the prefix is read fresh and saved again.
/// - At most `maxFiles` files and `maxBytes` bytes, least recently used out first (by mtime; a
///   read touches it).
final class PrefixSnapshotStore: @unchecked Sendable {
    static let maxFiles = 20
    static let maxBytes: Int64 = 500 * 1024 * 1024
    /// Each waiting state is 20-50 MB of memory, and quitting waits for them. Three is enough for a
    /// fast PC to read six tones ahead in a row, each quicker than the one before is written.
    static let maxWaiting = 3
    static let fileExtension = "irs"
    /// Bumped when the directory layout or file naming changes.
    static let layoutVersion = "v1"

    let modelsDirectory: URL
    /// `<models>/prefix`.
    let root: URL
    /// This model and setup's own folder.
    let directory: URL
    /// Every folder of this model starts with this; any other one is stale.
    let siblingPrefix: String

    /// Internal so the tests can stand in for a disk that has stopped answering.
    let queue = DispatchQueue(label: "iris.llama.prefix-store", qos: .utility)
    private let maxFiles: Int
    private let maxBytes: Int64
    private let waitingLock = NSLock()
    private var waiting = 0

    init(
        modelsDirectory: URL, model: String, modelSHA256: String, kvType: LlamaKVType,
        rollback: LlamaRollbackMode, llamaCommit: String, gpuOffload: Bool = false,
        maxFiles: Int = PrefixSnapshotStore.maxFiles, maxBytes: Int64 = PrefixSnapshotStore.maxBytes
    ) {
        self.modelsDirectory = modelsDirectory
        self.maxFiles = max(1, maxFiles)
        self.maxBytes = max(0, maxBytes)
        root = modelsDirectory.appendingPathComponent("prefix")
        siblingPrefix = Self.siblingPrefix(model: model)
        let name = Self.directoryName(
            model: model, modelSHA256: modelSHA256, kvType: kvType, rollback: rollback,
            llamaCommit: llamaCommit, gpuOffload: gpuOffload)
        directory = root.appendingPathComponent(name)
    }

    // MARK: Names

    static func siblingPrefix(model: String) -> String { "\(layoutVersion)-\(model)-" }

    static func directoryName(
        model: String, modelSHA256: String, kvType: LlamaKVType, rollback: LlamaRollbackMode,
        llamaCommit: String, gpuOffload: Bool = false
    ) -> String {
        let kv = kvType == .q8_0 ? "q8" : "f16"
        let back = switch rollback {
        case .attention: "attn"
        case .checkpointReplay: "ckpt"
        case .recurrentSnapshot: "rs"
        case .none: "none"
        }
        let suffix = gpuOffload ? "-vk" : ""
        return "\(siblingPrefix(model: model))\(safe(String(modelSHA256.prefix(8))))-\(kv)-\(back)-\(safe(String(llamaCommit.prefix(8))))\(suffix)"
    }

    /// A cache key as a file name: letters and digits kept (at most 80, or 72 when suffixed with
    /// `-c<nCtx>`), anything else `-`, then optional `-c<nCtx>` (so stepped `2048`/`4096`/`6144`
    /// snapshots coexist without deleting each other), then 8 hex characters of the whole key's
    /// SHA-256, so keys that differ only in punctuation never share a file.
    static func fileName(_ key: String, nCtx: UInt32? = nil) -> String {
        let maxReadable = nCtx == nil ? 80 : 72
        let readable = safe(String(key.prefix(maxReadable)))
        let digest = IrisSHA256.hex(IrisSHA256.hash(Array(key.utf8))).prefix(8)
        if let nCtx {
            return "\(readable)-c\(nCtx)-\(digest).\(fileExtension)"
        }
        return "\(readable)-\(digest).\(fileExtension)"
    }

    private static func safe(_ s: String) -> String {
        String(s.map { $0.isASCII && ($0.isLetter || $0.isNumber) ? $0 : "-" })
    }

    func fileURL(for key: String, nCtx: UInt32? = nil) -> URL {
        directory.appendingPathComponent(Self.fileName(key, nCtx: nCtx))
    }

    // MARK: Setup and cleanup

    /// Creates this setup's folder, removes this model's folders for any other setup (another
    /// llama.cpp, KV type or model revision), the legacy llama-server `slots/` folder, and what a
    /// write that never finished left behind (Iris killed, the PC switched off).
    /// Asynchronous, on the store's queue; `flush()` waits for it.
    func prepare(removeLegacySlots: Bool = true) {
        queue.async { [self] in
            let fm = FileManager.default
            try? fm.createDirectory(at: directory, withIntermediateDirectories: true)
            if let siblings = try? fm.contentsOfDirectory(at: root, includingPropertiesForKeys: nil) {
                for dir in siblings
                where dir.lastPathComponent.hasPrefix(siblingPrefix) && dir.lastPathComponent != directory.lastPathComponent {
                    try? fm.removeItem(at: dir)
                }
            }
            if removeLegacySlots {
                // llama-server's saved slots (Phase 2): unreadable here, and up to 500 MB.
                try? fm.removeItem(at: modelsDirectory.appendingPathComponent("slots"))
            }
            pruneNow()
        }
    }

    /// Removes every saved state of `model`, any setup (Settings' Delete).
    static func removeAll(model: String, modelsDirectory: URL) {
        let fm = FileManager.default
        let root = modelsDirectory.appendingPathComponent("prefix")
        let prefix = siblingPrefix(model: model)
        guard let dirs = try? fm.contentsOfDirectory(at: root, includingPropertiesForKeys: nil) else { return }
        for dir in dirs where dir.lastPathComponent.hasPrefix(prefix) {
            try? fm.removeItem(at: dir)
        }
    }

    /// Native C SHA-256 via `iris_sha256` (3-5x faster than pure-Swift SHA-256 on 20-70 MB
    /// snapshots, with identical FIPS 180-4 output).
    static func fastSHA256(_ buffer: UnsafeRawBufferPointer) -> [UInt8] {
        var out = [UInt8](repeating: 0, count: IrisSHA256.digestLength)
        iris_sha256(buffer.baseAddress, buffer.count, &out)
        return out
    }

    // MARK: Reading

    /// The state saved under `key` for `expected.nCtx`, or nil. A file that isn't exactly what
    /// `expected` describes is deleted (snapshots for OTHER `nCtx` tiers live at separate filenames
    /// and remain untouched). A hit marks the file as just used. `anySlotCount`: see
    /// `LlamaSnapshotFiling.anySession`.
    func load(key: String, expected: LlamaSnapshotMetadata, anySlotCount: Bool = false) -> Data? {
        let url = fileURL(for: key, nCtx: expected.nCtx)
        // Use mmap on POSIX for zero-copy reading; on Windows read into a single buffer so a
        // cached zero-copy slice never holds a file-mapping handle open across delete/prune.
        #if os(Windows)
        let readOptions: Data.ReadingOptions = []
        #else
        let readOptions: Data.ReadingOptions = .mappedIfSafe
        #endif
        let decoded: Data? = {
            guard let data = try? Data(contentsOf: url, options: readOptions) else { return nil }
            return LlamaSnapshotEnvelope.decodeSlice(
                data, expected: expected, anySlotCount: anySlotCount, hash: Self.fastSHA256)
        }()
        guard let blob = decoded else {
            if FileManager.default.fileExists(atPath: url.path) {
                try? FileManager.default.removeItem(at: url)
            }
            return nil
        }
        queue.async {
            try? FileManager.default.setAttributes([.modificationDate: Date()], ofItemAtPath: url.path)
        }
        return blob
    }

    /// Forgets the state saved under `key` (optionally scoped to `nCtx`, or removing the legacy
    /// un-suffixed file when `nCtx` is nil).
    func remove(key: String, nCtx: UInt32? = nil) {
        let url = fileURL(for: key, nCtx: nCtx)
        queue.async { try? FileManager.default.removeItem(at: url) }
    }

    // MARK: Writing

    /// Saves `blob` under `key` + `metadata.nCtx`, on the store's queue: the envelope goes to a
    /// temporary file that is then renamed over the old one (`Data.write(options: .atomic)`), so
    /// a reader sees the old file or the new one, never half of one. Then the folder is pruned,
    /// whether or not that worked.
    /// Not saved (the prompt is read again next time) while `maxWaiting` others still wait.
    func save(key: String, metadata: LlamaSnapshotMetadata, blob: Data) {
        let url = fileURL(for: key, nCtx: metadata.nCtx)
        waitingLock.lock()
        let full = waiting >= Self.maxWaiting
        if !full { waiting += 1 }
        waitingLock.unlock()
        guard !full else { return }
        queue.async { [self] in
            defer {
                waitingLock.lock()
                waiting -= 1
                waitingLock.unlock()
            }
            do {
                try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
                let encoded = LlamaSnapshotEnvelope.encode(metadata: metadata, blob: blob, hash: Self.fastSHA256)
                try encoded.write(to: url, options: .atomic)
            } catch {
                try? FileManager.default.removeItem(at: url)
            }
            pruneNow()
        }
    }

    /// Waits for every write and cleanup queued so far.
    func flush() { queue.sync {} }

    /// `flush()` without blocking a Swift task's thread.
    func drain() async {
        await withCheckedContinuation { (done: CheckedContinuation<Void, Never>) in
            queue.async { done.resume() }
        }
    }

    // MARK: Pruning

    /// Keeps the most recently used files within `maxFiles` and `maxBytes` (the newest one always),
    /// and nothing that isn't a whole state: a write that was killed, or met a full disk on
    /// Windows, leaves its unfinished file. Every write of ours is on this queue, so none is going on.
    private func pruneNow() {
        let fm = FileManager.default
        let keys: [URLResourceKey] = [.contentModificationDateKey, .fileSizeKey, .isRegularFileKey]
        guard let urls = try? fm.contentsOfDirectory(at: directory, includingPropertiesForKeys: keys) else { return }
        for url in urls where url.pathExtension != Self.fileExtension { try? fm.removeItem(at: url) }
        let files = urls.compactMap { url -> (url: URL, modified: Date, bytes: Int64)? in
            guard url.pathExtension == Self.fileExtension,
                  let values = try? url.resourceValues(forKeys: Set(keys)), values.isRegularFile == true
            else { return nil }
            return (url, values.contentModificationDate ?? .distantPast, Int64(values.fileSize ?? 0))
        }.sorted { $0.modified > $1.modified }
        var keptCount = 0
        var keptBytes: Int64 = 0
        for file in files {
            if keptCount < maxFiles && (keptCount == 0 || keptBytes + file.bytes <= maxBytes) {
                keptCount += 1
                keptBytes += file.bytes
            } else {
                try? fm.removeItem(at: file.url)
            }
        }
    }
}
