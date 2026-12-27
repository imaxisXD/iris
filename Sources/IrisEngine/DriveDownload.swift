import CryptoKit
import Foundation
import IrisCore

/// Gets a model straight onto the drive the person chose, laid out as Hugging Face's own cache
/// (`models--org--name/snapshots/<commit>/`, the file list in `.metadata/`) so it loads, checks
/// and moves like one in the usual place. The usual place keeps Hugging Face's client; that one
/// stages every file on the startup disk first (macOS does, whatever TMPDIR says), which is the
/// disk somebody choosing another drive has no room on.
///
/// Files here are plain ones, with no `blobs/` behind links: nothing else shares this folder,
/// and not every drive's format has links.
enum DriveDownload {
    struct Listing: Codable {
        struct Entry: Codable {
            struct LFS: Codable { let oid: String?; let size: Int64? }
            let path: String
            let type: String?
            let size: Int64?
            let oid: String?
            let lfs: LFS?

            var bytes: Int64 { lfs?.size ?? size ?? 0 }
            /// What the engines read (`modelDownloadPatterns`), and never a path out of the folder.
            var isWanted: Bool {
                (type ?? "file") == "file" && !path.hasPrefix("/") && !path.split(separator: "/").contains("..")
                    && [".safetensors", ".json", ".jinja"].contains { path.hasSuffix($0) }
            }
        }
        let entries: [Entry]
    }

    static var host: String {
        ProcessInfo.processInfo.environment["HF_ENDPOINT"].flatMap { $0.isEmpty ? nil : $0 } ?? "https://huggingface.co"
    }

    /// Builds a properly percent-encoded Hugging Face resolve URL for an entry path that may
    /// contain spaces, `#`, `?`, `%`, or non-ASCII characters.
    static func resolveURL(host: String, repo: String, revision: String, entryPath: String) -> URL? {
        guard var base = URL(string: "\(host)/\(repo)/resolve/\(revision)") else { return nil }
        let parts = entryPath.split(separator: "/", omittingEmptySubsequences: true)
        guard !parts.isEmpty else { return nil }
        for part in parts {
            base.appendPathComponent(String(part), isDirectory: false)
        }
        return base
    }

    /// The files of one pinned commit, saved in `folder` where Hugging Face's client saves its own.
    /// It's for one commit, so a saved one is as good as a fresh one.
    static func listing(repo: String, revision: String, in folder: URL, session: URLSession = .shared) async throws -> Listing {
        let file = folder.appendingPathComponent(".metadata/\(ModelChoice.cacheFolderName(for: repo))/\(revision).json")
        if let saved = try? JSONDecoder().decode(Listing.self, from: Data(contentsOf: file)), !saved.entries.isEmpty {
            return saved
        }
        guard let url = URL(string: "\(host)/api/models/\(repo)/tree/\(revision)?recursive=true") else {
            throw CurlDownload.Failure.wrongSize
        }
        let (data, response) = try await session.data(from: url)
        try Task.checkCancellation()
        guard (response as? HTTPURLResponse)?.statusCode == 200 else { throw URLError(.badServerResponse) }
        let listing = Listing(entries: try JSONDecoder().decode([Listing.Entry].self, from: data))
        try FileManager.default.createDirectory(at: file.deletingLastPathComponent(), withIntermediateDirectories: true)
        try JSONEncoder().encode(listing).write(to: file, options: .atomic)
        return listing
    }

    /// Whether `file` is the one the list promised: the weights by their SHA-256, a small file, which
    /// comes without one, by git's name for it. A page to sign in on that broke off, with the rest of
    /// the real file put behind it, has the right size too.
    static func isAsListed(_ file: URL, _ entry: Listing.Entry) throws -> Bool {
        if let sha = entry.lfs?.oid?.lowercased() { return try IrisSHA256.hashFile(at: file) == sha }
        guard let name = ModelFiles.blobName(oid: entry.oid, lfs: nil) else { return true }
        return try gitName(of: file) == name
    }

    /// The name git gives a file with these bytes. Only for the small ones: it's read whole.
    static func gitName(of file: URL) throws -> String {
        let bytes = try Data(contentsOf: file)
        var sha = Insecure.SHA1()
        sha.update(data: Data("blob \(bytes.count)\0".utf8))
        sha.update(data: bytes)
        return IrisSHA256.hex(Array(sha.finalize()))
    }

    static func fetch(repo: String, revision: String, to place: ModelPlace,
                      progress: @escaping @Sendable (Double) -> Void) async throws {
        try Task.checkCancellation()
        try place.checkThere()
        let fm = FileManager.default
        let folderName = ModelChoice.cacheFolderName(for: repo)
        let snapshot = place.folder.appendingPathComponent("\(folderName)/snapshots/\(revision)")
        try fm.createDirectory(at: snapshot, withIntermediateDirectories: true)
        let listing = try await listing(repo: repo, revision: revision, in: place.folder)

        // Biggest first, as it's what the wait is for.
        let wanted = listing.entries.filter(\.isWanted).sorted { $0.bytes > $1.bytes }
        guard !wanted.isEmpty else { throw CurlDownload.Failure.wrongSize }
        let total = Double(max(1, wanted.reduce(0) { $0 + $1.bytes }))
        var done: Int64 = 0
        for entry in wanted {
            try Task.checkCancellation()
            let file = snapshot.appendingPathComponent(entry.path)
            if CurlDownload.size(of: file) != entry.bytes {
                guard let url = resolveURL(host: host, repo: repo, revision: revision, entryPath: entry.path) else {
                    throw CurlDownload.Failure.wrongSize
                }
                try fm.createDirectory(at: file.deletingLastPathComponent(), withIntermediateDirectories: true)
                let before = done
                let part = try await CurlDownload.fetch(url, toPartOf: file, bytes: entry.bytes) { have in
                    progress(Double(before + have) / total)
                }
                // A file that isn't the one in the list is thrown away.
                if try !isAsListed(part, entry) {
                    try? fm.removeItem(at: part)
                    throw CurlDownload.Failure.wrongSize
                }
                try CurlDownload.finish(part, as: file)
            }
            done += entry.bytes
            progress(Double(done) / total)
        }
    }
}
