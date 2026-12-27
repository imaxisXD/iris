import Foundation
import Testing
@testable import IrisCore
@testable import IrisEngine

/// Mac-only tests for `DriveDownload` URL percent-encoding, resume room accounting, and `Engine`
/// hold/setPlace/refresh semantics.
struct DriveDownloadTests {
    private func folder() throws -> URL {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("iris-drive-dl-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: url, withIntermediateDirectories: true)
        return url
    }

    @Test func driveDownloadPercentEncodesEntryPaths() {
        let u = DriveDownload.resolveURL(
            host: "https://huggingface.co",
            repo: "org/model",
            revision: "abc123",
            entryPath: "sub dir/file #1?v=2.json"
        )
        #expect(u != nil)
        #expect(u?.absoluteString == "https://huggingface.co/org/model/resolve/abc123/sub%20dir/file%20%231%3Fv=2.json")
    }

    /// The right size isn't enough for a file without a SHA-256: a page that broke off, with the rest of
    /// the real file behind it, has that too.
    @Test func aSmallFileIsCheckedByGitsNameForIt() throws {
        let dir = try folder()
        defer { try? FileManager.default.removeItem(at: dir) }
        let real = Data(#"{"model_type":"made_up"}"#.utf8), file = dir.appendingPathComponent("config.json.part")
        let entry = DriveDownload.Listing.Entry(path: "config.json", type: "file", size: Int64(real.count), oid: "8a4a87ebb191f8f785ca2b41c95fdf4e36cf9939", lfs: nil)
        try real.write(to: file)
        #expect(try DriveDownload.isAsListed(file, entry))
        try (Data("<html>".utf8) + real.dropFirst(6)).write(to: file)
        #expect(try !DriveDownload.isAsListed(file, entry))
    }

    @Test func macResumeRoomCheckCountsPartialBytesOnDisk() throws {
        let dir = try folder()
        defer { try? FileManager.default.removeItem(at: dir) }
        guard let rev = ModelChoice.tiny.pinnedRevision else { return }
        let repo = ModelChoice.cacheFolderName(for: ModelChoice.tiny.configuration.name)
        let snap = dir.appendingPathComponent("\(repo)/snapshots/\(rev)")
        try FileManager.default.createDirectory(at: snap, withIntermediateDirectories: true)
        try Data(repeating: 7, count: 12_345).write(to: snap.appendingPathComponent("model.safetensors.part"))
        #expect(ModelChoice.tiny.downloadedBytesOnDisk(in: dir) == 12_345)
    }
}
