import Foundation
import Testing
@testable import IrisCore
@testable import IrisLlama

/// Tests for LlamaEngine's custom model folder, hold/refresh, hash-before-rename, and GPU
/// breadcrumb cleanup after a pulled drive.
@Suite(.serialized)
struct ModelPlaceLlamaTests {
    private func tempDir() throws -> URL {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("iris-llama-place-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        return dir
    }

    @Test func loadAtLaunchWithDriveAwaySetsFailedAwayAndSamePathSetPlaceClearsIt() async throws {
        let engine = LlamaEngine()
        let prevPlace = ModelPlace.chosen
        defer { ModelPlace.chosen = prevPlace }

        let dir = try tempDir()
        defer { try? FileManager.default.removeItem(at: dir) }
        let missing = dir.appendingPathComponent("Iris Models")
        let awayPlace = ModelPlace(folder: missing, drive: "drive D:")

        await engine.setPlace(awayPlace)
        // Load with allowDownload: false (launch path) must surface .failed(.away).
        await #expect(throws: ModelPlaceError.away(drive: "drive D:")) {
            try await engine.load(.tiny, allowDownload: false)
        }
        #expect(await engine.state == .failed(.away(drive: "drive D:")))

        // Drive comes back at the EXACT same path: setPlace must clear .failed(.away)!
        try FileManager.default.createDirectory(at: missing, withIntermediateDirectories: true)
        await engine.setPlace(awayPlace)
        #expect(await engine.state == .idle)
    }

    @Test func refreshClearsFailedAwayOnceDriveReturns() async throws {
        let engine = LlamaEngine()
        let prevPlace = ModelPlace.chosen
        defer { ModelPlace.chosen = prevPlace }

        let dir = try tempDir()
        defer { try? FileManager.default.removeItem(at: dir) }
        let missing = dir.appendingPathComponent("Iris Models")
        let place = ModelPlace(folder: missing, drive: "drive E:")

        await engine.setPlace(place)
        _ = try? await engine.load(.tiny, allowDownload: false)
        #expect(await engine.state == .failed(.away(drive: "drive E:")))

        // Still away: refresh leaves state as failed(away).
        await engine.refreshPlace()
        #expect(await engine.state == .failed(.away(drive: "drive E:")))

        // Back: refresh clears failed(away).
        try FileManager.default.createDirectory(at: missing, withIntermediateDirectories: true)
        await engine.refreshPlace()
        #expect(await engine.state == .idle)
    }

    @Test func holdRefusesLoadAndConfigureEndsHold() async throws {
        let engine = LlamaEngine()
        let prevPlace = ModelPlace.chosen
        defer { ModelPlace.chosen = prevPlace }

        let dir = try tempDir()
        defer { try? FileManager.default.removeItem(at: dir) }
        await engine.setPlace(ModelPlace(folder: dir, drive: "drive D:"))

        await engine.setHeld(true)
        #expect(await engine.isHeld)
        await #expect(throws: CancellationError.self) {
            try await engine.load(.tiny, allowDownload: false)
        }

        // Calling setPlace ends the hold (as configure does).
        await engine.setPlace(ModelPlace(folder: dir, drive: "drive D:"))
        #expect(!(await engine.isHeld))
    }

    @Test func pulledDriveClearsStaleLoadingBreadcrumb() async throws {
        let engine = LlamaEngine()
        let prevPlace = ModelPlace.chosen
        defer { ModelPlace.chosen = prevPlace }

        let breadcrumb = LlamaEngine.modelsDirectory.appendingPathComponent("loading.breadcrumb")
        let existedBefore = FileManager.default.fileExists(atPath: breadcrumb.path)
        let priorData = existedBefore ? try? Data(contentsOf: breadcrumb) : nil
        defer {
            if let priorData {
                try? priorData.write(to: breadcrumb)
            } else {
                try? FileManager.default.removeItem(at: breadcrumb)
            }
        }

        try FileManager.default.createDirectory(at: LlamaEngine.modelsDirectory, withIntermediateDirectories: true)
        try Data("model=tiny\nrepack=0\ngpu=1\n".utf8).write(to: breadcrumb)
        #expect(FileManager.default.fileExists(atPath: breadcrumb.path))

        // Setting a place whose drive is away clears the stale breadcrumb so GPU isn't disabled.
        let away = ModelPlace(folder: URL(fileURLWithPath: "/nowhere-\(UUID().uuidString)/Iris Models"), drive: "drive F:")
        await engine.setPlace(away)
        #expect(!FileManager.default.fileExists(atPath: breadcrumb.path))
    }

    @Test func checkHashVerifiesPartBeforeRenameAndRemovesBadPart() throws {
        let dir = try tempDir()
        defer { try? FileManager.default.removeItem(at: dir) }
        let part = dir.appendingPathComponent("model.gguf.part")
        let content = Data("good model bytes".utf8)
        try content.write(to: part)
        let goodHash = IrisSHA256.hex(IrisSHA256.hash(content))

        try Download.checkHash(part, expected: goodHash)
        #expect(FileManager.default.fileExists(atPath: part.path))

        #expect(throws: LlamaError.badDownload) {
            try Download.checkHash(part, expected: String(repeating: "0", count: 64))
        }
        #expect(!FileManager.default.fileExists(atPath: part.path))
    }

    @Test func knownFilesCarriesExactSizeAndSha256() {
        for model in LlamaModel.allCases {
            let files = model.knownFiles
            // Not its add-on: a damaged one would keep a good model from moving.
            #expect(files.count == 1)
            #expect(model.addonPaths.allSatisfy(model.movedPaths.contains))
            #expect(files[0].path == model.fileName)
            #expect(files[0].bytes == model.downloadBytes)
            #expect(files[0].sha256 == model.sha256)
        }
    }
}
