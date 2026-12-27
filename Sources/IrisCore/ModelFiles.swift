import Foundation

/// Whether a downloaded model is all there, read from its Hugging Face cache folder
/// (`models--org--name`: `snapshots/<commit>/` holds links to `blobs/`).
///
/// A download in progress, or one that stopped, writes `blobs/<etag>.incomplete` and links
/// each file into the snapshot only once it's whole. Because Hugging Face downloads files
/// concurrently (largest first), a weight file can finish and link while `tokenizer.json`,
/// `config.json`, or another snapshot file is still downloading or failed. So the model
/// counts as on disk only when a snapshot has:
/// - every required weight file (`model.safetensors`, or every shard in a valid
///   `model.safetensors.index.json`), each resolving to a non-empty file;
/// - valid `config.json`, `tokenizer_config.json`, and a tokenizer vocabulary/model file; and
/// - when Hugging Face's snapshot manifest (`.metadata/<repo>/<commit>.json`) is present,
///   every matching model/config/template file (`*.safetensors`, `*.json`, `*.jinja`) linked
///   and matching its recorded size.
public enum ModelFiles {
    /// One file belonging to a model inside the models folder, for `hello.models[].files`.
    public struct KnownFile: Equatable, Sendable {
        public let path: String
        public let bytes: Int64
        public let sha256: String?

        public init(path: String, bytes: Int64, sha256: String?) {
            self.path = path
            self.bytes = bytes
            self.sha256 = sha256
        }
    }

    private struct SnapshotMetadata: Decodable {
        struct Entry: Decodable {
            struct LFS: Decodable { let oid: String?; let size: Int64? }
            let path: String
            let type: String?
            let size: Int64?
            let oid: String?
            let lfs: LFS?
        }
        let entries: [Entry]
    }

    private static let tokenizerModelCandidates = [
        "tokenizer.json",
        "tokenizer.model",
        "vocab.json",
        "sentencepiece.bpe.model",
    ]

    private struct CacheKey: Hashable {
        let repoPath: String
        let revision: String?
    }

    private struct FileFingerprint: Equatable {
        let queryPath: String
        let followSymlinks: Bool
        let resolvedPath: String
        let exists: Bool
        let size: Int64
        let mtime: TimeInterval
        let fileNumber: UInt64
    }

    private struct CacheEntry {
        let fingerprints: [FileFingerprint]
    }

    private static let cacheLock = NSLock()
    private static let cacheLimit = 32
    private nonisolated(unsafe) static var completeCache: [CacheKey: CacheEntry] = [:]

    /// Clears the in-memory completion cache (called on `refresh` and `setPlace`).
    public static func invalidateCache() {
        cacheLock.lock()
        completeCache.removeAll(keepingCapacity: true)
        cacheLock.unlock()
    }

    /// Files known for a pinned Hugging Face snapshot (relative to `hubDirectory`, native
    /// separators), read from `.metadata/<repo>/<revision>.json` when present (carrying LFS
    /// SHA-256 digests for weights) or from the snapshot directory on disk otherwise.
    public static func knownFiles(in hubDirectory: URL, repoFolderName: String, revision: String) -> [KnownFile] {
        let fm = FileManager.default
        let snapshot = hubDirectory
            .appendingPathComponent(repoFolderName)
            .appendingPathComponent("snapshots")
            .appendingPathComponent(revision)
        let manifestURL = hubDirectory
            .appendingPathComponent(".metadata")
            .appendingPathComponent(repoFolderName)
            .appendingPathComponent("\(revision).json")
        if let data = try? Data(contentsOf: manifestURL),
           let metadata = try? JSONDecoder().decode(SnapshotMetadata.self, from: data)
        {
            var out: [KnownFile] = []
            for entry in metadata.entries {
                guard (entry.type ?? "file") == "file",
                      !entry.path.hasPrefix("/"),
                      !entry.path.split(separator: "/").contains(".."),
                      matchesModelDownloadPattern(entry.path)
                else { continue }
                let fileURL = snapshot.appendingPathComponent(entry.path)
                let bytes = entry.lfs?.size ?? entry.size ?? resolvedFileSize(fileURL, fm: fm) ?? 0
                let oid = entry.lfs?.oid?.lowercased()
                let sha256: String? = (oid?.count == 64 && oid!.allSatisfy(\.isHexDigit)) ? oid : nil
                let rel = "\(repoFolderName)/snapshots/\(revision)/\(entry.path)"
                out.append(KnownFile(path: ModelPlace.nativeRelativePath(rel), bytes: bytes, sha256: sha256))
            }
            if !out.isEmpty { return out }
        }
        guard fm.fileExists(atPath: snapshot.path),
              let enumerator = fm.enumerator(at: snapshot, includingPropertiesForKeys: nil)
        else { return [] }
        let basePath = snapshot.standardizedFileURL.path
        var out: [KnownFile] = []
        for case let url as URL in enumerator {
            let full = url.standardizedFileURL.path
            guard full.hasPrefix(basePath + "/") else { continue }
            let sub = String(full.dropFirst(basePath.count + 1))
            guard matchesModelDownloadPattern(sub),
                  let bytes = resolvedFileSize(url, fm: fm)
            else { continue }
            let rel = "\(repoFolderName)/snapshots/\(revision)/\(sub)"
            out.append(KnownFile(path: ModelPlace.nativeRelativePath(rel), bytes: bytes, sha256: nil))
        }
        return out.sorted { $0.path < $1.path }
    }

    /// How much of a pinned snapshot is here, by its saved file list: whole files, and what there
    /// is of ones that broke off (`blobs/<name>.incomplete` in Hugging Face's cache, `<file>.part`
    /// on a chosen drive). Nil without a list, when there's no telling which version bytes are of.
    public static func onDisk(in hubDirectory: URL, repoFolderName: String, revision: String) -> (have: Int64, total: Int64)? {
        let fm = FileManager.default
        let repo = hubDirectory.appendingPathComponent(repoFolderName)
        let snapshot = repo.appendingPathComponent("snapshots").appendingPathComponent(revision)
        let manifest = hubDirectory.appendingPathComponent(".metadata").appendingPathComponent(repoFolderName)
            .appendingPathComponent("\(revision).json")
        guard let data = try? Data(contentsOf: manifest),
              let metadata = try? JSONDecoder().decode(SnapshotMetadata.self, from: data)
        else { return nil }
        var have: Int64 = 0, total: Int64 = 0
        for entry in metadata.entries {
            guard (entry.type ?? "file") == "file", !entry.path.split(separator: "/").contains(".."),
                  matchesModelDownloadPattern(entry.path), let bytes = entry.lfs?.size ?? entry.size, bytes > 0
            else { continue }
            total += bytes
            let file = snapshot.appendingPathComponent(entry.path)
            var found = [file, file.appendingPathExtension("part")]
            if let name = blobName(oid: entry.oid, lfs: entry.lfs?.oid) {
                let blob = repo.appendingPathComponent("blobs").appendingPathComponent(name)
                found += [blob, blob.appendingPathExtension("incomplete")]
            }
            have += found.compactMap { resolvedFileSize($0, fm: fm) }.map { min($0, bytes) }.max() ?? 0
        }
        return total > 0 ? (have, total) : nil
    }

    /// What Hugging Face's cache calls a file in `blobs/`: the SHA-256 of a big one, git's own
    /// name for a small one. Nil for anything that isn't one of those, so a file list can't name
    /// a path.
    public static func blobName(oid: String?, lfs: String?) -> String? {
        guard let name = (lfs ?? oid)?.lowercased(), name.count == (lfs == nil ? 40 : 64), isBlobName(name)
        else { return nil }
        return name
    }

    /// Whether this is all of a name `blobName` gives, and nothing more.
    public static func isBlobName(_ name: String) -> Bool {
        (name.count == 40 || name.count == 64) && name.allSatisfy { $0.isASCII && $0.isHexDigit }
    }

    private static func fingerprint(for url: URL, followSymlinks: Bool, fm: FileManager) -> FileFingerprint {
        let target = followSymlinks ? url.resolvingSymlinksInPath() : url
        guard let attrs = try? fm.attributesOfItem(atPath: target.path),
            let type = attrs[.type] as? FileAttributeType,
            type == .typeRegular || type == .typeDirectory
        else {
            return FileFingerprint(
                queryPath: url.path, followSymlinks: followSymlinks,
                resolvedPath: target.path, exists: false, size: -1, mtime: 0, fileNumber: 0)
        }
        let size = (attrs[.size] as? NSNumber)?.int64Value ?? 0
        let mtime = (attrs[.modificationDate] as? Date)?.timeIntervalSinceReferenceDate ?? 0
        let fileNumber = (attrs[.systemFileNumber] as? NSNumber)?.uint64Value ?? 0
        return FileFingerprint(
            queryPath: url.path, followSymlinks: followSymlinks,
            resolvedPath: target.path, exists: true, size: size, mtime: mtime, fileNumber: fileNumber)
    }

    /// Returns true once every required model, config, and tokenizer file for `revision` (or
    /// any snapshot when `revision` is nil) is linked, non-empty, and matches any recorded
    /// Hugging Face snapshot manifest on disk.
    public static func complete(in repoFolder: URL, revision: String? = nil) -> Bool {
        let fm = FileManager.default
        let key = CacheKey(repoPath: repoFolder.standardizedFileURL.path, revision: revision)
        cacheLock.lock()
        let cached = completeCache[key]
        cacheLock.unlock()
        if let cached,
            cached.fingerprints.allSatisfy({ fp in
                fingerprint(for: URL(fileURLWithPath: fp.queryPath), followSymlinks: fp.followSymlinks, fm: fm) == fp
            })
        {
            return true
        }

        let snapshots = repoFolder.appendingPathComponent("snapshots")
        let candidates: [URL]
        if let revision {
            let pinned = snapshots.appendingPathComponent(revision)
            guard fm.fileExists(atPath: pinned.path) else { return false }
            candidates = [pinned]
        } else {
            guard let commits = try? fm.contentsOfDirectory(at: snapshots, includingPropertiesForKeys: nil) else {
                return false
            }
            candidates = commits
        }
        for snapshot in candidates {
            if let fps = completeSnapshotFingerprints(snapshot, in: repoFolder, fm: fm) {
                var all = [fingerprint(for: snapshots, followSymlinks: false, fm: fm)]
                all.append(contentsOf: fps)
                cacheLock.lock()
                if completeCache.count >= cacheLimit {
                    completeCache.removeAll(keepingCapacity: true)
                }
                completeCache[key] = CacheEntry(fingerprints: all)
                cacheLock.unlock()
                return true
            }
        }
        cacheLock.lock()
        completeCache.removeValue(forKey: key)
        cacheLock.unlock()
        return false
    }

    private static func completeSnapshotFingerprints(
        _ snapshot: URL, in repoFolder: URL, fm: FileManager
    ) -> [FileFingerprint]? {
        guard let weights = weightFiles(in: snapshot, fm: fm), !weights.isEmpty else { return nil }
        var tracked: [FileFingerprint] = [
            fingerprint(for: snapshot, followSymlinks: false, fm: fm),
            fingerprint(for: snapshot.appendingPathComponent("model.safetensors.index.json"), followSymlinks: true, fm: fm),
        ]
        for weight in weights {
            let url = snapshot.appendingPathComponent(weight)
            guard let size = resolvedFileSize(url, fm: fm), size > 0 else { return nil }
            tracked.append(fingerprint(for: url, followSymlinks: true, fm: fm))
        }
        let configURL = snapshot.appendingPathComponent("config.json")
        let tokCfgURL = snapshot.appendingPathComponent("tokenizer_config.json")
        guard validJSONObject(at: configURL, fm: fm),
            validJSONObject(at: tokCfgURL, fm: fm)
        else { return nil }
        tracked.append(fingerprint(for: configURL, followSymlinks: true, fm: fm))
        tracked.append(fingerprint(for: tokCfgURL, followSymlinks: true, fm: fm))

        guard let tokName = tokenizerModelCandidates.first(where: {
            resolvedFileSize(snapshot.appendingPathComponent($0), fm: fm).map { $0 > 0 } ?? false
        }) else {
            return nil
        }
        tracked.append(fingerprint(for: snapshot.appendingPathComponent(tokName), followSymlinks: true, fm: fm))

        guard let manifestFps = manifestCompleteFingerprints(for: snapshot, in: repoFolder, fm: fm) else {
            return nil
        }
        tracked.append(contentsOf: manifestFps)
        return tracked
    }

    /// Follows symlinks into `blobs/` and returns the resolved regular file's byte size,
    /// or `nil` for missing files, dangling symlinks, or directories.
    private static func resolvedFileSize(_ url: URL, fm: FileManager) -> Int64? {
        let resolved = url.resolvingSymlinksInPath()
        guard let attrs = try? fm.attributesOfItem(atPath: resolved.path),
              (attrs[.type] as? FileAttributeType) == .typeRegular
        else { return nil }
        return (attrs[.size] as? NSNumber)?.int64Value
    }

    private static func validJSONObject(at url: URL, fm: FileManager) -> Bool {
        guard let size = resolvedFileSize(url, fm: fm), size > 0,
              let data = try? Data(contentsOf: url.resolvingSymlinksInPath()),
              (try? JSONSerialization.jsonObject(with: data)) is [String: Any]
        else { return false }
        return true
    }

    /// Mirrors `MLXLMCommon.modelDownloadPatterns` (`["*.safetensors", "*.json", "*.jinja"]`).
    private static func matchesModelDownloadPattern(_ path: String) -> Bool {
        path.hasSuffix(".safetensors") || path.hasSuffix(".json") || path.hasSuffix(".jinja")
    }

    /// If `swift-huggingface` saved a commit manifest under `<hub>/.metadata/<repo>/<commit>.json`,
    /// verify every downloaded model/config/template entry is linked and matches its recorded size.
    private static func manifestCompleteFingerprints(
        for snapshot: URL, in repoFolder: URL, fm: FileManager
    ) -> [FileFingerprint]? {
        let commit = snapshot.lastPathComponent
        let manifestURL = repoFolder.deletingLastPathComponent()
            .appendingPathComponent(".metadata")
            .appendingPathComponent(repoFolder.lastPathComponent)
            .appendingPathComponent("\(commit).json")
        let manifestFp = fingerprint(for: manifestURL, followSymlinks: true, fm: fm)
        guard manifestFp.exists else { return [manifestFp] }
        guard let data = try? Data(contentsOf: manifestURL),
              let metadata = try? JSONDecoder().decode(SnapshotMetadata.self, from: data)
        else { return nil }
        let required = metadata.entries.filter { entry in
            (entry.type ?? "file") == "file"
                && !entry.path.split(separator: "/").contains("..")
                && matchesModelDownloadPattern(entry.path)
        }
        guard !required.isEmpty else { return nil }
        var fps: [FileFingerprint] = [manifestFp]
        fps.reserveCapacity(required.count + 1)
        for entry in required {
            let entryURL = snapshot.appendingPathComponent(entry.path)
            guard let actual = resolvedFileSize(entryURL, fm: fm) else {
                return nil
            }
            if let expected = entry.lfs?.size ?? entry.size, expected > 0 {
                guard actual == expected else { return nil }
            } else {
                guard actual > 0 else { return nil }
            }
            fps.append(fingerprint(for: entryURL, followSymlinks: true, fm: fm))
        }
        return fps
    }

    /// Removes superseded Hugging Face snapshots and unreferenced blobs once `revision` is
    /// verified complete on disk, so upgrading to a new pinned commit doesn't strand gigabytes
    /// of dead weights.
    public static func pruneSupersededSnapshots(in repoFolder: URL, keeping revision: String) {
        guard complete(in: repoFolder, revision: revision) else { return }
        let fm = FileManager.default
        let snapshots = repoFolder.appendingPathComponent("snapshots")
        guard let commits = try? fm.contentsOfDirectory(at: snapshots, includingPropertiesForKeys: nil) else { return }
        let oldCommits = commits.filter { $0.lastPathComponent != revision }
        guard !oldCommits.isEmpty else { return }
        for old in oldCommits {
            try? fm.removeItem(at: old)
        }
        // Collect every blob filename still referenced by the kept snapshot.
        let kept = snapshots.appendingPathComponent(revision)
        let blobsDir = repoFolder.appendingPathComponent("blobs").resolvingSymlinksInPath().standardizedFileURL
        var referencedBlobs: Set<String> = []
        if let items = fm.enumerator(at: kept, includingPropertiesForKeys: nil) {
            for case let url as URL in items {
                let resolved = url.resolvingSymlinksInPath().standardizedFileURL
                if resolved.deletingLastPathComponent().path == blobsDir.path {
                    referencedBlobs.insert(resolved.lastPathComponent)
                }
            }
        }
        guard !referencedBlobs.isEmpty,
              let blobs = try? fm.contentsOfDirectory(at: blobsDir, includingPropertiesForKeys: nil)
        else { return }
        for blob in blobs {
            let name = blob.lastPathComponent
            if name.hasSuffix(".incomplete") || name.hasSuffix(".lock") { continue }
            if !referencedBlobs.contains(name) {
                try? fm.removeItem(at: blob)
            }
        }
    }

    /// The weight files a snapshot needs, or nil when it has no weights at all (or its shard
    /// index exists on disk but is corrupt/unreadable).
    static func weightFiles(in snapshot: URL, fm: FileManager = .default) -> [String]? {
        let index = snapshot.appendingPathComponent("model.safetensors.index.json")
        let indexExists = fm.fileExists(atPath: index.path) || (try? fm.attributesOfItem(atPath: index.path)) != nil
        if indexExists {
            guard let data = try? Data(contentsOf: index.resolvingSymlinksInPath()),
                  let json = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
                  let map = json["weight_map"] as? [String: String],
                  !map.isEmpty
            else { return nil }
            return Array(Set(map.values)).sorted()
        }
        let single = snapshot.appendingPathComponent("model.safetensors")
        return fm.fileExists(atPath: single.path) ? ["model.safetensors"] : nil
    }
}
