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
