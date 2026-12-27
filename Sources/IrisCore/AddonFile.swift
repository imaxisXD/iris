import Foundation

/// An add-on's file (`FixAddon`): where it's kept online, and exactly which file it has to be.
///
/// It lives in a place of its own online, beside no model. A version of Iris only ever asks for the
/// files it names itself, by commit and SHA-256, so one from before add-ons can't come across it.
/// That matters: with them, versions before 0.16.0 could lose a sentence of a long text.
public struct AddonFile: Equatable, Sendable {
    public let repo: String
    /// The commit it was uploaded in. Nil until it's public: nothing is ever fetched then.
    public let revision: String?
    public let name: String
    public let bytes: Int64
    public let sha256: String
    /// What it was trained on top of: the model file's SHA-256 (Windows) or the model's commit (Mac).
    /// With any other file of the same shape it would load, and write nonsense without an error.
    public let fits: String

    public init(repo: String, revision: String?, name: String, bytes: Int64, sha256: String, fits: String) {
        self.repo = repo
        self.revision = revision
        self.name = name
        self.bytes = bytes
        self.sha256 = sha256
        self.fits = fits
    }

    public var url: URL? {
        revision.flatMap { URL(string: "https://huggingface.co/\(repo)/resolve/\($0)/\(name)") }
    }

    /// Whether `file` is all of it, going by its size. (On the Mac it's a link, as all of a model's files
    /// are.) What's in it is asked before it's loaded: `isRight`.
    public func isWhole(at file: URL) -> Bool { CurlDownload.size(of: file.resolvingSymlinksInPath()) == bytes }

    /// Whether `file` is the very file Iris was tested with: another of the same shape would load, and
    /// make Fix worse without an error. Reading all of it takes a moment, so a yes is written in `note`,
    /// and the file is only read again once its size or its time has changed. Throws when it can't be
    /// read, or nobody waits for the answer any more.
    public func isRight(at file: URL, note: URL) throws -> Bool {
        // dropped: no note only means reading the file through
        if let stamp = stamp(of: file), (try? String(contentsOf: note, encoding: .utf8)) == stamp { return true }
        guard try IrisSHA256.hashFile(at: file) == sha256 else { return false }
        vouch(for: file, in: note)
        return true
    }

    /// Notes that `file`, as it is now, has just been read and is the right one.
    public func vouch(for file: URL, in note: URL) {
        guard let stamp = stamp(of: file) else { return }
        try? FileManager.default.createDirectory(at: note.deletingLastPathComponent(), withIntermediateDirectories: true) // dropped: as below
        try? Data(stamp.utf8).write(to: note, options: .atomic) // dropped: without the note it's only read again
    }

    private func stamp(of file: URL) -> String? {
        // dropped: a file that can't be looked at is read, which throws
        guard let found = try? FileManager.default.attributesOfItem(atPath: file.resolvingSymlinksInPath().path),
              let size = (found[.size] as? NSNumber)?.int64Value, let time = found[.modificationDate] as? Date
        else { return nil }
        return "\(sha256) \(size) \(Int64(time.timeIntervalSince1970 * 1000))\n"
    }
}
