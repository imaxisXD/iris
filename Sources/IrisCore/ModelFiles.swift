import Foundation

/// Whether a downloaded model is all there, read from its Hugging Face cache folder
/// (`models--org--name`: `snapshots/<commit>/` holds links to `blobs/`).
///
/// A download in progress, or one that stopped, writes `blobs/<etag>.incomplete` and links
/// the file into the snapshot only once it's whole. So the model counts as on disk only when
/// a snapshot has every weight file: `model.safetensors`, or every file its
/// `model.safetensors.index.json` names, each non-empty. Counting bytes in the folder, as
/// before, called a download that stopped past halfway "downloaded".
public enum ModelFiles {
    /// Returns true once every required weight file for `revision` (or any snapshot when
    /// `revision` is nil) is linked and non-empty on disk.
    public static func complete(in repoFolder: URL, revision: String? = nil) -> Bool {
        let fm = FileManager.default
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
        return candidates.contains { snapshot in
            weightFiles(in: snapshot).map { names in
                !names.isEmpty && names.allSatisfy { name in
                    // Follows the link into blobs/; a dangling link has no size.
                    let size = (try? fm.attributesOfItem(atPath: snapshot.appendingPathComponent(name).resolvingSymlinksInPath().path))?[.size] as? Int64
                    return (size ?? 0) > 0
                }
            } ?? false
        }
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
        let blobsDir = repoFolder.appendingPathComponent("blobs").standardizedFileURL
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

    /// The weight files a snapshot needs, or nil when it has no weights at all.
    static func weightFiles(in snapshot: URL) -> [String]? {
        let index = snapshot.appendingPathComponent("model.safetensors.index.json")
        if let data = try? Data(contentsOf: index),
            let json = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
            let map = json["weight_map"] as? [String: String]
        {
            return Array(Set(map.values)).sorted()
        }
        let single = snapshot.appendingPathComponent("model.safetensors")
        return FileManager.default.fileExists(atPath: single.path) ? ["model.safetensors"] : nil
    }
}
